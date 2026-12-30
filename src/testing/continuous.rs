// src/testing/continuous.rs
//! Continuous validation (Chapter 30 §30.24).
//!
//! Implements the §30.24 pipeline against the live database:
//! system activity -> metrics collection -> validation checks -> issue
//! detection -> improvement candidate.
//!
//! - Metrics collection: a real benchmark probe plus run-history
//!   summaries.
//! - Validation checks: invariants on failed runs, unresolved failures,
//!   and benchmark deltas (|delta| above 25% marks a regression
//!   candidate).
//! - Issue detection: breached invariants are recorded in `failures`
//!   (category "continuous"), deduplicated by (category, subsystem)
//!   against the currently open failures so repeated cycles do not
//!   create duplicate rows.
//! - Improvement candidate: every newly recorded failure spawns a
//!   pending experiment in `experiments` describing the fix candidate.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Result;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::database::queries::validation::{self, FailureRecord};
use crate::testing::ValidationEngine;
use crate::testing::benchmarks::BenchmarkRunner;

/// Maximum benchmark records inspected for delta breaches.
const BENCHMARK_REVIEW_LIMIT: i64 = 100;

/// Maximum recent test runs inspected for failed status.
const RECENT_RUNS_LIMIT: i64 = 50;

/// Open-failure rows inspected for deduplication.
const OPEN_FAILURE_LIMIT: i64 = 500;

/// Benchmark delta percentage beyond which a change is a regression
/// candidate.
const REGRESSION_DELTA_THRESHOLD: f64 = 25.0;

/// Suite name used when summarizing continuous validation runs.
const CONTINUOUS_SUITE: &str = "continuous-validation";

/// Report of one continuous validation cycle.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContinuousValidationReport {
    /// Cycle ordinal for this validator (1-based).
    pub cycles_since_start: u64,
    /// Number of invariants evaluated in this cycle.
    pub checks_run: u64,
    /// Number of invariants that were breached.
    pub issues_detected: u64,
    /// Number of improvement-candidate experiments created.
    pub candidates_created: u64,
    /// Failure rows newly recorded in this cycle.
    pub failures: Vec<FailureRecord>,
}

/// Runs the §30.24 continuous validation pipeline.
///
/// Safe to call repeatedly: failures are deduplicated against the open
/// failure rows before new rows are recorded.
pub struct ContinuousValidator {
    engine: Arc<ValidationEngine>,
    cycles: AtomicU64,
}

impl ContinuousValidator {
    /// Create a validator for the given engine.
    pub fn new(engine: Arc<ValidationEngine>) -> Self {
        Self {
            engine,
            cycles: AtomicU64::new(0),
        }
    }

    /// Run one full cycle of the continuous validation pipeline.
    pub fn run_cycle(&self) -> Result<ContinuousValidationReport> {
        let cycle = self.cycles.fetch_add(1, Ordering::SeqCst) + 1;
        let conn = self.engine.connection()?;

        // (1) Metrics collection: a real benchmark probe plus run history.
        let benchmarks = BenchmarkRunner::new(self.engine.clone());
        let memory_probe = benchmarks.run_memory_benchmark()?;
        let run_stats = validation::run_summary(&conn, CONTINUOUS_SUITE, 10)?;

        // (2) Validation checks: evaluate the invariants.
        let mut checks_run: u64 = 0;
        let mut breached: Vec<(String, String, String)> = Vec::new();

        // Invariant 1: recent test runs must not be failing.
        checks_run += 1;
        let recent_runs = validation::list_test_runs(&conn, RECENT_RUNS_LIMIT)?;
        let failed_runs = recent_runs
            .iter()
            .filter(|run| run.status == "failed")
            .count();
        if failed_runs > 0 {
            breached.push((
                "test_runs".to_string(),
                format!(
                    "{failed_runs} of the most recent {RECENT_RUNS_LIMIT} test runs finished with status failed"
                ),
                serde_json::json!({
                    "failed_runs": failed_runs,
                    "recent_runs": recent_runs.len(),
                })
                .to_string(),
            ));
        }

        // Invariant 2: no unresolved failures should remain open.
        checks_run += 1;
        let open_failures = validation::list_failures(&conn, OPEN_FAILURE_LIMIT, true)?;
        if !open_failures.is_empty() {
            breached.push((
                "failures".to_string(),
                format!(
                    "{} unresolved failures remain open from previous cycles",
                    open_failures.len()
                ),
                serde_json::json!({ "open_failures": open_failures.len() }).to_string(),
            ));
        }

        // Invariant 3: benchmark deltas must stay within the threshold.
        checks_run += 1;
        let mut stmt = conn.prepare(
            "SELECT category, metric, delta_pct FROM benchmarks \
             WHERE delta_pct IS NOT NULL ORDER BY recorded_at DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([BENCHMARK_REVIEW_LIMIT], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, f64>(2)?,
            ))
        })?;
        let mut latest_per_category: Vec<(String, String, f64)> = Vec::new();
        for row in rows {
            let (category, metric, delta_pct) = row?;
            if !latest_per_category
                .iter()
                .any(|(existing, _, _)| existing == &category)
            {
                latest_per_category.push((category, metric, delta_pct));
            }
        }
        for (category, metric, delta_pct) in &latest_per_category {
            if delta_pct.abs() > REGRESSION_DELTA_THRESHOLD {
                breached.push((
                    format!("benchmark_{category}"),
                    format!(
                        "benchmark delta {delta_pct:.1}% for {category}/{metric} exceeds the {REGRESSION_DELTA_THRESHOLD}% regression threshold"
                    ),
                    serde_json::json!({
                        "category": category,
                        "metric": metric,
                        "delta_pct": delta_pct,
                        "threshold": REGRESSION_DELTA_THRESHOLD,
                    })
                    .to_string(),
                ));
            }
        }

        // (3) Issue detection: record new failures, deduped against the
        // currently open rows by (category, subsystem).
        let open_keys: HashSet<(String, String)> = open_failures
            .iter()
            .map(|failure| (failure.category.clone(), failure.subsystem.clone()))
            .collect();
        let mut new_failures: Vec<FailureRecord> = Vec::new();
        for (subsystem, message, context) in &breached {
            let already_open = open_keys.contains(&("continuous".to_string(), subsystem.clone()));
            if already_open {
                continue;
            }
            let failure_id = Uuid::new_v4().to_string();
            validation::record_failure(
                &conn,
                &failure_id,
                "continuous",
                subsystem,
                message,
                Some(context),
            )?;

            // (4) Improvement candidate: a pending experiment per new failure.
            let experiment_id = Uuid::new_v4().to_string();
            validation::record_experiment(
                &conn,
                &experiment_id,
                &format!("fix candidate for {subsystem}: {message}"),
                Some(&format!(
                    "created automatically by continuous validation cycle {cycle}; context: {context}"
                )),
            )?;

            new_failures.push(FailureRecord {
                id: failure_id,
                category: "continuous".to_string(),
                subsystem: subsystem.clone(),
                error_message: message.clone(),
                context: Some(context.clone()),
                resolved: 0,
                resolved_at: None,
                created_at: Utc::now().to_rfc3339(),
            });
        }

        tracing::info!(
            cycle = cycle,
            memory_probe_ms = memory_probe.value,
            continuous_run_groups = run_stats.len(),
            checks_run = checks_run,
            issues_detected = breached.len(),
            candidates_created = new_failures.len(),
            "continuous validation cycle complete"
        );

        Ok(ContinuousValidationReport {
            cycles_since_start: cycle,
            checks_run,
            issues_detected: breached.len() as u64,
            candidates_created: new_failures.len() as u64,
            failures: new_failures,
        })
    }
}
