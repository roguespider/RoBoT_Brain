// src/testing/mod.rs
//! Testing and Validation Architecture (Chapter 30).
//!
//! Per RoBoT Architecture v0.0.2, Chapter 30, this module provides the
//! live Rust validation subsystem that records evidence for every test
//! activity against the Chapter 30 database tables (migration 019):
//!
//! - `runs` — test run lifecycle and suite execution on top of
//!   `test_runs` / `test_results` (§30.3 validation layers, §30.4 unit
//!   testing: each check is a unit-level validation that is executed
//!   against a live connection and recorded with its duration).
//! - `benchmarks` — the §30.19 benchmark system: memory, reasoning,
//!   tool, and learning benchmarks measured against the live database
//!   and recorded in `benchmarks`.
//! - `performance` — §30.21 performance testing: response latency,
//!   throughput, and database performance, recorded in `benchmarks`
//!   under the closest allowed category.
//! - `data_management` — §30.23 test data management: synthetic
//!   scenarios, recorded sessions, and sensitive-data sanitization.
//! - `continuous` — §30.24 continuous validation pipeline: metrics
//!   collection, validation checks, issue detection, and improvement
//!   candidates, recorded in `failures` and `experiments`.
//! - `cognitive` — §30.8-§30.14 cognitive behavioral validation: memory
//!   retrieval, confidence calibration, knowledge graph integrity,
//!   experience, planning, and tool selection, recorded under the
//!   "cognitive" suite.
//! - `regression` — §30.17 regression detection between test runs,
//!   recorded in `regressions`.
//! - `replay` — §30.18 deterministic replay of cognitive traces on
//!   fresh temporary databases (production data is never mutated).
//! - `failure_injection` — §30.20 failure testing: malformed tool
//!   responses, corrupted rows, unavailable databases, and unknown
//!   tool payloads, recorded under the "failure-testing" suite.
//! - `security_tests` — §30.22 security testing: permission denial,
//!   audit persistence, and configuration protection, recorded under
//!   the "security-testing" suite.
//!
//! `architecture_validation` validates architecture alignment against
//! the live database schema (schema version + required-table checks
//! per chapter, §30.6).

pub mod architecture_validation;
pub mod benchmarks;
pub mod cognitive;
pub mod continuous;
pub mod data_management;
pub mod failure_injection;
pub mod performance;
pub mod regression;
pub mod replay;
pub mod runs;
pub mod security_tests;

use std::sync::Arc;

use anyhow::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::database::queries::validation;
use crate::database::sqlite::SqliteDatabase;

pub use benchmarks::{BenchmarkResult, BenchmarkRunner};
pub use cognitive::{CognitiveReport, CognitiveSuiteReport, CognitiveTestRunner};
pub use continuous::{ContinuousValidationReport, ContinuousValidator};
pub use data_management::TestDataManager;
pub use failure_injection::{FailureScenarioReport, FailureSuiteReport, FailureTester};
pub use performance::{PerformanceMeasurement, PerformanceTester};
pub use regression::{RegressionDetector, RegressionReport};
pub use replay::{ReplayReport, ReplayTester, TraceStep};
pub use runs::{CheckOutcome, TestRunManager, TestRunReport, ValidationCheck};
pub use security_tests::{SecuritySuiteReport, SecurityTestReport, SecurityTester};

/// Parameters for recording an individual test case result within a run
/// (see [`ValidationEngine::record_run_result`] and
/// [`runs::TestRunManager::record_run_result`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunResultParams {
    /// Test case name.
    pub test_name: String,
    /// Test case category.
    pub category: String,
    /// Whether the test case passed.
    pub passed: bool,
    /// Wall-clock duration of the test case in milliseconds (None when
    /// not measured).
    pub duration_ms: Option<i64>,
    /// Error message when the test case failed.
    pub error_message: Option<String>,
    /// Free-form details about the result.
    pub details: Option<String>,
}

/// Central engine for Chapter 30 validation evidence.
///
/// Owns the database handle and provides the low-level recording
/// operations (runs, results) that the higher-level managers in this
/// module build on.
#[derive(Debug, Clone)]
pub struct ValidationEngine {
    db: Arc<SqliteDatabase>,
}

impl ValidationEngine {
    /// Create a validation engine backed by the given database.
    pub fn new(db: Arc<SqliteDatabase>) -> Self {
        Self { db }
    }

    /// Open a fresh database connection for a validation operation.
    pub fn connection(&self) -> Result<Connection> {
        self.db.connection()
    }

    /// Record the start of a test run and return the new run id.
    pub fn record_run_start(
        &self,
        suite: &str,
        category: &str,
        trigger_source: &str,
    ) -> Result<String> {
        let conn = self.connection()?;
        let run_id = Uuid::new_v4().to_string();
        validation::record_test_run(&conn, &run_id, suite, category, trigger_source)?;
        Ok(run_id)
    }

    /// Record an individual test case result within a run.
    pub fn record_run_result(&self, run_id: &str, p: &RunResultParams) -> Result<()> {
        let conn = self.connection()?;
        let result_id = Uuid::new_v4().to_string();
        let status = if p.passed { "passed" } else { "failed" };
        validation::record_test_result(
            &conn,
            &validation::TestResultParams {
                result_id,
                run_id: run_id.to_string(),
                test_name: p.test_name.clone(),
                category: p.category.clone(),
                status: status.to_string(),
                duration_ms: p.duration_ms,
                error_message: p.error_message.clone(),
                details: p.details.clone(),
            },
        )?;
        Ok(())
    }

    /// Finish a test run with its final counters and duration.
    ///
    /// The status is derived from the counters: `passed` when nothing
    /// failed, `failed` otherwise.
    pub fn finish_run(
        &self,
        run_id: &str,
        total: i64,
        passed: i64,
        failed: i64,
        duration_ms: i64,
        metadata: Option<String>,
    ) -> Result<()> {
        let conn = self.connection()?;
        let status = if failed == 0 { "passed" } else { "failed" };
        validation::finish_test_run(
            &conn,
            &validation::FinishTestRunParams {
                run_id: run_id.to_string(),
                status: status.to_string(),
                total,
                passed,
                failed,
                duration_ms,
                metadata: metadata.unwrap_or_default(),
            },
        )?;
        Ok(())
    }
}
