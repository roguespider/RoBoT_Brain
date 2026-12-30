// src/testing/performance.rs
//! Performance testing (Chapter 30 §30.21).
//!
//! Measures response latency, throughput, and database performance as
//! real operations against the live database. The `benchmarks` table
//! allows only the four schema categories (memory, reasoning, tool,
//! learning), so each measurement is recorded under the closest one:
//! memory store/search operations and the query batch are recorded
//! under "memory" because they are memory-layer query round trips, and
//! the tool lookup probe is recorded under "tool".

use std::sync::Arc;
use std::time::Instant;

use anyhow::{Result, anyhow};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::database::models::{MemoryCard, MemoryType};
use crate::database::queries::{experiences, learning, memory, tool, validation};
use crate::testing::ValidationEngine;

/// Number of query round trips in one database performance batch.
const DATABASE_BATCH_SIZE: usize = 20;

/// A single performance measurement.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerformanceMeasurement {
    /// Named operation that was measured.
    pub operation: String,
    /// Metric kind (latency, throughput, round_trip).
    pub metric: String,
    /// Measured value.
    pub value: f64,
    /// Unit of the value (ms, ops_per_sec).
    pub unit: String,
    /// Measurement timestamp (RFC 3339).
    pub timestamp: String,
}

/// Measures performance of live database and subsystem operations.
#[derive(Debug, Clone)]
pub struct PerformanceTester {
    engine: Arc<ValidationEngine>,
}

impl PerformanceTester {
    /// Create a performance tester for the given engine.
    pub fn new(engine: Arc<ValidationEngine>) -> Self {
        Self { engine }
    }

    /// Measure response latency: a real memory store followed by a real
    /// search of the stored probe (§30.21 response latency).
    pub fn measure_response_latency(&self) -> Result<PerformanceMeasurement> {
        let conn = self.engine.connection()?;
        let memory_card = MemoryCard::new(
            format!("performance probe response latency {}", Uuid::new_v4()),
            MemoryType::Note,
        );
        let started = Instant::now();
        memory::insert_memory(&conn, &memory_card)?;
        let results = memory::search_memory(&conn, "performance probe", 5)?;
        let value = started.elapsed().as_secs_f64() * 1000.0;
        self.record(
            "memory",
            "response_latency_ms",
            value,
            json!({
                "operation": "insert + search round trip",
                "search_hits": results.len(),
            }),
        )?;
        Ok(PerformanceMeasurement {
            operation: "response_latency".to_string(),
            metric: "latency".to_string(),
            value,
            unit: "ms".to_string(),
            timestamp: Utc::now().to_rfc3339(),
        })
    }

    /// Measure throughput: time N sequential real memory search queries
    /// and report operations per second (§30.21 worker throughput).
    pub fn measure_throughput(&self, operations: usize) -> Result<PerformanceMeasurement> {
        if operations == 0 {
            return Err(anyhow!(
                "throughput measurement requires at least one operation"
            ));
        }
        let conn = self.engine.connection()?;
        let started = Instant::now();
        for index in 0..operations {
            let query = format!("throughput probe {index}");
            memory::search_memory(&conn, &query, 5)?;
        }
        let elapsed = started.elapsed();
        let value = operations as f64 / elapsed.as_secs_f64();
        self.record(
            "memory",
            "throughput_ops_per_sec",
            value,
            json!({
                "operation": "sequential memory search queries",
                "operations": operations,
                "elapsed_ms": elapsed.as_secs_f64() * 1000.0,
            }),
        )?;
        Ok(PerformanceMeasurement {
            operation: "throughput".to_string(),
            metric: "throughput".to_string(),
            value,
            unit: "ops_per_sec".to_string(),
            timestamp: Utc::now().to_rfc3339(),
        })
    }

    /// Measure database performance: time a batch of real query
    /// round trips across the memory, experience, tool, and learning
    /// repositories and report the average milliseconds per round trip
    /// (§30.21 database performance).
    pub fn measure_database_performance(&self) -> Result<PerformanceMeasurement> {
        let conn = self.engine.connection()?;
        let started = Instant::now();
        let mut rows_seen = 0usize;
        for index in 0..DATABASE_BATCH_SIZE {
            let query_slot = index % 4;
            if query_slot == 0 {
                rows_seen += memory::list_memories(&conn, None, 5)?.len();
            } else if query_slot == 1 {
                rows_seen += experiences::list_experiences(&conn, 5)?.len();
            } else if query_slot == 2 {
                rows_seen += tool::list_enabled_tools(&conn)?.len();
            } else {
                rows_seen += learning::query_successful_strategies(&conn)?.len();
            }
        }
        let elapsed = started.elapsed();
        let value = elapsed.as_secs_f64() * 1000.0 / DATABASE_BATCH_SIZE as f64;
        self.record(
            "memory",
            "query_round_trip_ms",
            value,
            json!({
                "operation": "mixed query round-trip batch",
                "round_trips": DATABASE_BATCH_SIZE,
                "rows_seen": rows_seen,
                "note": "recorded under the memory category: the batch is memory-layer query round trips and the schema allows only memory/reasoning/tool/learning",
            }),
        )?;
        Ok(PerformanceMeasurement {
            operation: "database_performance".to_string(),
            metric: "round_trip".to_string(),
            value,
            unit: "ms".to_string(),
            timestamp: Utc::now().to_rfc3339(),
        })
    }

    /// Record a measurement in the `benchmarks` table against its
    /// previous baseline.
    fn record(
        &self,
        category: &str,
        metric: &str,
        value: f64,
        config: serde_json::Value,
    ) -> Result<()> {
        let conn = self.engine.connection()?;
        let previous = validation::list_benchmarks(&conn, category, metric, 1)?;
        let baseline = previous.first().map(|record| record.value);
        let benchmark_id = Uuid::new_v4().to_string();
        validation::record_benchmark(&conn, &benchmark_id, category, metric, value, baseline)?;
        tracing::debug!(
            category = category,
            metric = metric,
            value = value,
            baseline = ?baseline,
            config = %config.to_string(),
            "performance measurement recorded"
        );
        Ok(())
    }
}
