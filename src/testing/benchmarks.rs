// src/testing/benchmarks.rs
//! Benchmark system (Chapter 30 §30.19).
//!
//! Implements the four benchmark categories from §30.19 — memory,
//! reasoning, tool, and learning — as real measurements against the
//! live database. Every benchmark times actual query calls from the
//! database query layer with `std::time::Instant`, compares the value
//! against the last recorded baseline for the same category and metric,
//! and records the measurement in the `benchmarks` table.
//!
//! When the database tables a benchmark depends on are empty, the
//! benchmark returns a value of 0.0 with an explanation in its config
//! JSON instead of an error: there is no data to measure, and 0.0 is
//! the honest recorded value for that state.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::database::queries::{experiences, knowledge_graph, learning, memory, tool, validation};
use crate::testing::ValidationEngine;

/// Number of query iterations each benchmark performs.
const BENCHMARK_ITERATIONS: u32 = 10;

/// Result of one benchmark measurement.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkResult {
    /// Benchmark category (memory, reasoning, tool, learning).
    pub category: String,
    /// Metric name being measured.
    pub metric: String,
    /// Measured value.
    pub value: f64,
    /// Last previously recorded value for the same category and metric.
    pub baseline: Option<f64>,
    /// Percentage difference from the baseline, when computable.
    pub delta_pct: Option<f64>,
    /// JSON configuration notes: iterations, row counts, and the
    /// empty-database explanation when applicable.
    pub config: serde_json::Value,
}

/// Runs real benchmarks against the live database.
#[derive(Debug, Clone)]
pub struct BenchmarkRunner {
    engine: Arc<ValidationEngine>,
}

impl BenchmarkRunner {
    /// Create a benchmark runner for the given engine.
    pub fn new(engine: Arc<ValidationEngine>) -> Self {
        Self { engine }
    }

    /// Memory benchmark (§30.19): average latency of real memory
    /// search queries via the memory query repository.
    pub fn run_memory_benchmark(&self) -> Result<BenchmarkResult> {
        self.record_measurement(
            "memory",
            "search_latency_ms",
            json!({ "iterations": BENCHMARK_ITERATIONS }),
            |conn| {
                let count = table_count(conn, "memories")?;
                if count == 0 {
                    return Ok((
                        0.0,
                        json!({
                            "empty_database": true,
                            "note": "the memories table is empty; no retrieval to measure, value recorded as 0.0",
                            "memory_count": 0,
                        }),
                    ));
                }
                let mut total = Duration::ZERO;
                let mut hits = 0usize;
                for iteration in 0..BENCHMARK_ITERATIONS {
                    let query = format!("memory benchmark probe {iteration}");
                    let started = Instant::now();
                    let results = memory::search_memory(conn, &query, 5)?;
                    total += started.elapsed();
                    hits += results.len();
                }
                let avg_ms = total.as_secs_f64() * 1000.0 / f64::from(BENCHMARK_ITERATIONS);
                Ok((
                    avg_ms,
                    json!({
                        "empty_database": false,
                        "memory_count": count,
                        "hits": hits,
                    }),
                ))
            },
        )
    }

    /// Reasoning benchmark (§30.19): average latency per knowledge-graph
    /// traversal hop via the knowledge graph query repository.
    pub fn run_reasoning_benchmark(&self) -> Result<BenchmarkResult> {
        self.record_measurement(
            "reasoning",
            "traversal_latency_ms",
            json!({ "iterations": BENCHMARK_ITERATIONS }),
            |conn| {
                let count = table_count(conn, "knowledge_nodes")?;
                if count == 0 {
                    return Ok((
                        0.0,
                        json!({
                            "empty_database": true,
                            "note": "the knowledge_nodes table is empty; no graph to traverse, value recorded as 0.0",
                            "node_count": 0,
                        }),
                    ));
                }
                let mut stmt = conn.prepare("SELECT id FROM knowledge_nodes LIMIT ?1")?;
                let ids: Vec<String> = stmt
                    .query_map([BENCHMARK_ITERATIONS], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()?;
                let mut total = Duration::ZERO;
                let mut edges_seen = 0usize;
                for node_id in &ids {
                    let started = Instant::now();
                    let edges = knowledge_graph::query_edges_by_source(conn, node_id)?;
                    total += started.elapsed();
                    edges_seen += edges.len();
                }
                let avg_ms = total.as_secs_f64() * 1000.0 / ids.len() as f64;
                Ok((
                    avg_ms,
                    json!({
                        "empty_database": false,
                        "node_count": count,
                        "hops": ids.len(),
                        "edges_seen": edges_seen,
                    }),
                ))
            },
        )
    }

    /// Tool benchmark (§30.19): average latency of real tool registry
    /// lookups via the tool query repository.
    pub fn run_tool_benchmark(&self) -> Result<BenchmarkResult> {
        self.record_measurement(
            "tool",
            "lookup_latency_ms",
            json!({ "iterations": BENCHMARK_ITERATIONS }),
            |conn| {
                let count = table_count(conn, "tool")?;
                let snapshot_size = crate::api::bridge::tools::registered_tools_snapshot().len();
                if count == 0 {
                    return Ok((
                        0.0,
                        json!({
                            "empty_database": true,
                            "note": "the tool table is empty; no tools to look up, value recorded as 0.0",
                            "snapshot_size": snapshot_size,
                        }),
                    ));
                }
                let enabled = tool::list_enabled_tools(conn)?;
                let names: Vec<String> = if enabled.is_empty() {
                    let mut stmt = conn.prepare("SELECT name FROM tool LIMIT ?1")?;
                    stmt.query_map([BENCHMARK_ITERATIONS], |row| row.get(0))?
                        .collect::<rusqlite::Result<Vec<String>>>()?
                } else {
                    enabled.iter().map(|record| record.0.clone()).collect()
                };
                let mut total = Duration::ZERO;
                let mut hits = 0usize;
                for iteration in 0..BENCHMARK_ITERATIONS {
                    let name = &names[iteration as usize % names.len()];
                    let started = Instant::now();
                    let found = tool::query_tool_by_name(conn, name)?;
                    total += started.elapsed();
                    if found.is_some() {
                        hits += 1;
                    }
                }
                let avg_ms = total.as_secs_f64() * 1000.0 / f64::from(BENCHMARK_ITERATIONS);
                Ok((
                    avg_ms,
                    json!({
                        "empty_database": false,
                        "tool_count": count,
                        "snapshot_size": snapshot_size,
                        "hits": hits,
                    }),
                ))
            },
        )
    }

    /// Learning benchmark (§30.19): average latency of real learning
    /// and experience query calls via the learning/experience query
    /// repositories.
    pub fn run_learning_benchmark(&self) -> Result<BenchmarkResult> {
        self.record_measurement(
            "learning",
            "query_latency_ms",
            json!({ "iterations": BENCHMARK_ITERATIONS }),
            |conn| {
                let learning_count = table_count(conn, "learning")?;
                let experience_count = table_count(conn, "experiences")?;
                if learning_count == 0 && experience_count == 0 {
                    return Ok((
                        0.0,
                        json!({
                            "empty_database": true,
                            "note": "the learning and experiences tables are empty; no learning data to measure, value recorded as 0.0",
                            "learning_count": 0,
                            "experience_count": 0,
                        }),
                    ));
                }
                let mut total = Duration::ZERO;
                let mut rows_seen = 0usize;
                for iteration in 0..BENCHMARK_ITERATIONS {
                    let started = Instant::now();
                    if iteration % 2 == 0 {
                        let strategies = learning::query_successful_strategies(conn)?;
                        rows_seen += strategies.len();
                    } else {
                        let failed = learning::query_failed_strategies(conn)?;
                        let recent = experiences::list_experiences(conn, 5)?;
                        rows_seen += failed.len() + recent.len();
                    }
                    total += started.elapsed();
                }
                let avg_ms = total.as_secs_f64() * 1000.0 / f64::from(BENCHMARK_ITERATIONS);
                Ok((
                    avg_ms,
                    json!({
                        "empty_database": false,
                        "learning_count": learning_count,
                        "experience_count": experience_count,
                        "rows_seen": rows_seen,
                    }),
                ))
            },
        )
    }

    /// List recorded benchmark measurements for a category and metric.
    pub fn list_benchmarks(
        &self,
        category: &str,
        metric: &str,
        limit: i64,
    ) -> Result<Vec<validation::BenchmarkRecord>> {
        let conn = self.engine.connection()?;
        validation::list_benchmarks(&conn, category, metric, limit)
    }

    /// Time a measurement closure, resolve its baseline, record it in
    /// the `benchmarks` table, and assemble the result.
    fn record_measurement(
        &self,
        category: &str,
        metric: &str,
        base_config: serde_json::Value,
        measure: impl FnOnce(&Connection) -> Result<(f64, serde_json::Value)>,
    ) -> Result<BenchmarkResult> {
        let conn = self.engine.connection()?;
        let previous = validation::list_benchmarks(&conn, category, metric, 1)?;
        let baseline = previous.first().map(|record| record.value);
        let (value, notes) = measure(&conn)?;
        let benchmark_id = Uuid::new_v4().to_string();
        validation::record_benchmark(&conn, &benchmark_id, category, metric, value, baseline)?;
        let delta_pct = if let Some(base) = baseline {
            if base.abs() > f64::EPSILON {
                Some((value - base) / base * 100.0)
            } else {
                None
            }
        } else {
            None
        };
        let mut config = base_config;
        if let (Some(object), Some(notes_object)) = (config.as_object_mut(), notes.as_object()) {
            for (key, note_value) in notes_object {
                object.insert(key.clone(), note_value.clone());
            }
        }
        Ok(BenchmarkResult {
            category: category.to_string(),
            metric: metric.to_string(),
            value,
            baseline,
            delta_pct,
            config,
        })
    }
}

/// Count rows in a table using a real round-trip query.
fn table_count(conn: &Connection, table: &str) -> Result<i64> {
    let sql = format!("SELECT COUNT(*) FROM {table}");
    let count: i64 = conn
        .query_row(&sql, [], |row| row.get(0))
        .with_context(|| format!("cannot count rows in table {table}"))?;
    Ok(count)
}
