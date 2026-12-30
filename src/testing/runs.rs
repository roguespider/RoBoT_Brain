// src/testing/runs.rs
//! Test run management (Chapter 30 §30.3/§30.4).
//!
//! Wraps the run lifecycle on top of [`ValidationEngine`]: start a run,
//! execute a suite of named validation checks against a live database
//! connection, record every result with its measured duration, and
//! finish the run with a derived status. Runs and results are stored in
//! the Chapter 30 `test_runs` / `test_results` tables.

use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::testing::{RunResultParams, ValidationEngine};

/// A named, non-async validation check executed within a test run.
///
/// The check receives a live database connection, performs real queries
/// or validations, and returns its [`CheckOutcome`].
pub type ValidationCheck = fn(&Connection) -> Result<CheckOutcome>;

/// Outcome of one validation check.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckOutcome {
    /// Check name.
    pub name: String,
    /// Check category.
    pub category: String,
    /// Whether the check passed.
    pub passed: bool,
    /// Wall-clock duration in milliseconds.
    pub duration_ms: i64,
    /// Error message when the check failed.
    pub error: Option<String>,
    /// Free-form details about the check result.
    pub details: Option<String>,
}

impl CheckOutcome {
    /// Construct a passing outcome (duration is set by the runner).
    pub fn passed(name: &str, category: &str, details: Option<String>) -> Self {
        Self {
            name: name.to_string(),
            category: category.to_string(),
            passed: true,
            duration_ms: 0,
            error: None,
            details,
        }
    }

    /// Construct a failing outcome (duration is set by the runner).
    pub fn failed(
        name: &str,
        category: &str,
        error: Option<String>,
        details: Option<String>,
    ) -> Self {
        Self {
            name: name.to_string(),
            category: category.to_string(),
            passed: false,
            duration_ms: 0,
            error,
            details,
        }
    }
}

/// Report of a completed test run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestRunReport {
    /// Run identifier.
    pub run_id: String,
    /// Suite name.
    pub suite: String,
    /// Total number of checks executed.
    pub total: i64,
    /// Number of checks that passed.
    pub passed: i64,
    /// Number of checks that failed.
    pub failed: i64,
    /// Wall-clock duration of the whole run in milliseconds.
    pub duration_ms: i64,
    /// Per-check outcomes in execution order.
    pub results: Vec<CheckOutcome>,
}

/// Manages the test run lifecycle on top of the validation engine.
#[derive(Debug, Clone)]
pub struct TestRunManager {
    engine: Arc<ValidationEngine>,
}

impl TestRunManager {
    /// Create a run manager for the given engine.
    pub fn new(engine: Arc<ValidationEngine>) -> Self {
        Self { engine }
    }

    /// Open a fresh database connection for a validation operation.
    pub fn connection(&self) -> Result<Connection> {
        self.engine.connection()
    }

    /// Record the start of a test run and return the new run id.
    pub fn record_run_start(
        &self,
        suite: &str,
        category: &str,
        trigger_source: &str,
    ) -> Result<String> {
        self.engine
            .record_run_start(suite, category, trigger_source)
    }

    /// Record an individual test case result within a run.
    pub fn record_run_result(&self, run_id: &str, p: &RunResultParams) -> Result<()> {
        self.engine.record_run_result(run_id, p)
    }

    /// Finish a test run with its final counters and duration.
    pub fn finish_run(
        &self,
        run_id: &str,
        total: i64,
        passed: i64,
        failed: i64,
        duration_ms: i64,
        metadata: Option<String>,
    ) -> Result<()> {
        self.engine
            .finish_run(run_id, total, passed, failed, duration_ms, metadata)
    }

    /// Run a suite of validation checks and record the full lifecycle.
    ///
    /// Creates a run, executes each check sequentially against a fresh
    /// connection, records every result with its measured duration,
    /// finishes the run, and returns the assembled [`TestRunReport`].
    pub fn run_suite(
        engine: Arc<ValidationEngine>,
        suite: &str,
        category: &str,
        trigger_source: &str,
        checks: Vec<ValidationCheck>,
    ) -> Result<TestRunReport> {
        let run_id = engine.record_run_start(suite, category, trigger_source)?;
        let started = Instant::now();
        let mut results: Vec<CheckOutcome> = Vec::with_capacity(checks.len());
        let mut passed_count = 0i64;
        let mut failed_count = 0i64;

        for (index, check) in checks.iter().enumerate() {
            let conn = engine.connection()?;
            let check_started = Instant::now();
            let mut outcome = match check(&conn) {
                Ok(result) => result,
                Err(err) => CheckOutcome::failed(
                    &format!("check_{index}"),
                    category,
                    Some(err.to_string()),
                    None,
                ),
            };
            outcome.duration_ms = check_started.elapsed().as_millis() as i64;
            if outcome.passed {
                passed_count += 1;
            } else {
                failed_count += 1;
            }
            engine.record_run_result(
                &run_id,
                &RunResultParams {
                    test_name: outcome.name.clone(),
                    category: outcome.category.clone(),
                    passed: outcome.passed,
                    duration_ms: Some(outcome.duration_ms),
                    error_message: outcome.error.clone(),
                    details: outcome.details.clone(),
                },
            )?;
            results.push(outcome);
        }

        let duration_ms = started.elapsed().as_millis() as i64;
        let total = results.len() as i64;
        engine.finish_run(
            &run_id,
            total,
            passed_count,
            failed_count,
            duration_ms,
            None,
        )?;

        Ok(TestRunReport {
            run_id,
            suite: suite.to_string(),
            total,
            passed: passed_count,
            failed: failed_count,
            duration_ms,
            results,
        })
    }

    /// Run a suite using this manager's engine.
    pub fn run(
        &self,
        suite: &str,
        category: &str,
        trigger_source: &str,
        checks: Vec<ValidationCheck>,
    ) -> Result<TestRunReport> {
        Self::run_suite(self.engine.clone(), suite, category, trigger_source, checks)
    }
}
