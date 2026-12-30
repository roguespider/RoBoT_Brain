// src/testing/failure_injection.rs
//! Failure testing (Chapter 30, section 30.20).
//!
//! Each scenario deliberately injects a fault and verifies the system
//! responds with a clean error (never a panic):
//!
//! - `invalid_tool_response`: malformed JSON must be rejected by the
//!   serde parser for the real `ToolOutput` type, and
//!   `ToolOutput::error` must round-trip through serde.
//! - `corrupted_data`: a row with an invalid `status` string is
//!   inserted into `test_results`; the real query layer must still
//!   read the row and the summary queries must not error. The fixture
//!   row is deleted afterwards.
//! - `database_unavailable`: a temporary database file is removed and
//!   a read-only (no-create) open must return a clean error.
//! - `invalid_tool_payload`: an unknown tool name must not be a
//!   member of the live `registered_tools_snapshot()`.
//!
//! A scenario PASSES when the system behaved correctly (clean error,
//! no panic). Any misbehaving scenario is recorded in the `failures`
//! table (category "failure_testing") and every scenario is recorded
//! in `test_runs` / `test_results` under the "failure-testing" suite.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Result, anyhow};
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::bridge::tools::{self, ToolOutput};
use crate::database::queries::validation;
use crate::database::sqlite::SqliteDatabase;
use crate::testing::{RunResultParams, ValidationEngine};

/// A failure-injection scenario: a display name paired with the function
/// that runs the scenario against a [`FailureTester`].
type FailureScenario = (
    &'static str,
    fn(&FailureTester) -> Result<FailureScenarioReport>,
);

/// Report of one failure-injection scenario.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FailureScenarioReport {
    /// Scenario name.
    pub scenario: String,
    /// True when the system behaved correctly (clean error, no panic).
    pub passed: bool,
    /// Error observed (empty when the fault produced none).
    pub error_message: String,
    /// True when the system recovered cleanly from the fault.
    pub recovered: bool,
    /// Scenario details.
    pub details: String,
}

/// Aggregate report of a failure-testing suite run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FailureSuiteReport {
    /// Test run id in `test_runs`.
    pub run_id: String,
    /// Total number of scenarios executed.
    pub total: u32,
    /// Number of scenarios that behaved correctly.
    pub passed: u32,
    /// Number of scenarios that misbehaved.
    pub failed: u32,
    /// Per-scenario reports in execution order.
    pub reports: Vec<FailureScenarioReport>,
}

/// Injects controlled faults and verifies clean error behavior.
pub struct FailureTester {
    engine: Arc<ValidationEngine>,
}

impl FailureTester {
    /// Create a tester for the given engine.
    pub fn new(engine: Arc<ValidationEngine>) -> Self {
        Self { engine }
    }

    /// Malformed tool response: the serde parser must return an error
    /// for truncated/invalid JSON, and `ToolOutput::error` must
    /// round-trip through serde unchanged.
    pub fn invalid_tool_response(&self) -> Result<FailureScenarioReport> {
        const SCENARIO: &str = "invalid_tool_response";
        let malformed = "{\"success\": ";
        let parse_result: Result<ToolOutput, serde_json::Error> = serde_json::from_str(malformed);
        let err_path = parse_result.is_err();
        let err_message = match &parse_result {
            Err(err) => err.to_string(),
            Ok(_) => String::new(),
        };

        let rendered = serde_json::to_string(&ToolOutput::error("failure-injection probe"))
            .map_err(|err| anyhow!("cannot serialize ToolOutput: {err}"))?;
        let decoded: ToolOutput = serde_json::from_str(&rendered)
            .map_err(|err| anyhow!("ToolOutput error round-trip failed: {err}"))?;
        let roundtrip_ok =
            !decoded.success && decoded.error.as_deref() == Some("failure-injection probe");

        let passed = err_path && roundtrip_ok;
        Ok(FailureScenarioReport {
            scenario: SCENARIO.to_string(),
            passed,
            error_message: err_message,
            recovered: passed,
            details: format!(
                "malformed JSON rejected with Err: {err_path}; ToolOutput::error round-trips through serde: {roundtrip_ok}"
            ),
        })
    }

    /// Corrupted data: a `test_results` row with an invalid status
    /// string must stay readable through the real query layer, and the
    /// GROUP BY summary must not error. The fixture row is deleted
    /// afterwards.
    pub fn corrupted_data(&self) -> Result<FailureScenarioReport> {
        const SCENARIO: &str = "corrupted_data";
        let conn = self.engine.connection()?;
        let fixture_run = Uuid::new_v4().to_string();
        let fixture_result = Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO test_results \
             (id, run_id, test_name, category, status, duration_ms, error_message, details) \
             VALUES (?1, ?2, 'corruption_probe', ?3, 'invalid_status', 5, \
                     'corruption fixture', 'chapter 30 failure test')",
            params![fixture_result, fixture_run, SCENARIO],
        )?;

        // The real query layer must survive a row whose status the
        // validator never writes.
        let runs = validation::list_test_runs(&conn, 10)?;
        let summaries = validation::run_summary(&conn, SCENARIO, 10)?;
        let mut stmt = conn.prepare(
            "SELECT test_name, status, COUNT(*) FROM test_results \
             WHERE run_id = ?1 GROUP BY test_name, status",
        )?;
        let rows = stmt.query_map(params![fixture_run], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?;
        let mut readable = false;
        let mut summary_rows: Vec<String> = Vec::new();
        for row in rows {
            let (name, status, count) = row?;
            summary_rows.push(format!("{name}/{status}={count}"));
            if name == "corruption_probe" && status == "invalid_status" {
                readable = true;
            }
        }

        // Clean up the fixture row created above.
        let deleted = conn.execute(
            "DELETE FROM test_results WHERE id = ?1",
            params![fixture_result],
        )?;
        let cleaned = deleted == 1;

        let passed = readable && cleaned;
        Ok(FailureScenarioReport {
            scenario: SCENARIO.to_string(),
            passed,
            error_message: String::new(),
            recovered: passed,
            details: format!(
                "list_test_runs rows: {}; run_summary groups: {}; GROUP BY rows: {}; \
                 corrupted row still readable: {readable}; fixture cleaned up: {cleaned}",
                runs.len(),
                summaries
                    .iter()
                    .map(|s| format!("{}:{}:{}={}", s.suite, s.category, s.status, s.run_count))
                    .collect::<Vec<_>>()
                    .join(", "),
                summary_rows.join(", ")
            ),
        })
    }

    /// Database unavailable: a temporary database file is removed and a
    /// read-only, no-create open must return a clean error.
    pub fn database_unavailable(&self) -> Result<FailureScenarioReport> {
        const SCENARIO: &str = "database_unavailable";
        let dir = std::env::temp_dir().join(format!("robot_brain_dbfail_{}", Uuid::new_v4()));
        let db = SqliteDatabase::initialize_at(&dir)?;
        let db_file = db.path().to_path_buf();

        let removed = match std::fs::remove_file(&db_file) {
            Ok(()) => true,
            Err(err) => {
                // OS-level removal failed (e.g. an open handle still
                // holds the file): unavailability cannot be simulated
                // honestly, so report the scenario as not passed with
                // the real error.
                self.cleanup_dir(&dir);
                return Ok(FailureScenarioReport {
                    scenario: SCENARIO.to_string(),
                    passed: false,
                    error_message: format!("cannot remove database file: {err}"),
                    recovered: false,
                    details:
                        "database file still held by an open handle; unavailability could not be simulated"
                            .to_string(),
                });
            }
        };
        for side_file in [
            db_file.with_extension("db-wal"),
            db_file.with_extension("db-shm"),
        ] {
            if side_file.exists()
                && let Err(err) = std::fs::remove_file(&side_file)
            {
                tracing::warn!(
                    path = %side_file.display(),
                    error = %err,
                    "could not remove database side file after unavailability simulation"
                );
            }
        }

        // A read-only open (no create flag) of the removed file must
        // fail cleanly instead of panicking or recreating the file.
        let open = Connection::open_with_flags(&db_file, OpenFlags::SQLITE_OPEN_READ_ONLY);
        match open {
            Ok(connection) => {
                // close() returns the connection again when it fails;
                // it is dropped here along with this match arm.
                let close_note = match connection.close() {
                    Ok(()) => "connection closed".to_string(),
                    Err((returned, err)) => {
                        drop(returned);
                        format!("connection close failed: {err}")
                    }
                };
                self.cleanup_dir(&dir);
                Ok(FailureScenarioReport {
                    scenario: SCENARIO.to_string(),
                    passed: false,
                    error_message: "database unexpectedly openable after file removal".to_string(),
                    recovered: false,
                    details: format!("removed={removed}; {close_note}"),
                })
            }
            Err(err) => {
                self.cleanup_dir(&dir);
                Ok(FailureScenarioReport {
                    scenario: SCENARIO.to_string(),
                    passed: true,
                    error_message: err.to_string(),
                    recovered: true,
                    details: format!("removed={removed}; open returned a clean error as expected"),
                })
            }
        }
    }

    /// Invalid tool payload: an unknown tool name must not be a member
    /// of the live tool registry snapshot (real lookup).
    pub fn invalid_tool_payload(&self) -> Result<FailureScenarioReport> {
        const SCENARIO: &str = "invalid_tool_payload";
        let unknown = format!("nonexistent_tool_{}", Uuid::new_v4());
        let tools = tools::registered_tools_snapshot();
        let registry_size = tools.len();
        let unknown_present = tools.iter().any(|tool| tool.name == unknown);
        let registry_populated = tools.iter().any(|tool| tool.name == "get_workflow");
        let passed = !unknown_present && registry_populated;
        Ok(FailureScenarioReport {
            scenario: SCENARIO.to_string(),
            passed,
            error_message: if registry_populated {
                String::new()
            } else {
                "tool registry not populated in this process; register_tools() must run first"
                    .to_string()
            },
            recovered: !unknown_present,
            details: format!(
                "registry size: {registry_size}; unknown tool {unknown} present: {unknown_present}; \
                 reference tool get_workflow present: {registry_populated}"
            ),
        })
    }

    /// Execute every failure scenario as one recorded test run
    /// (suite "failure-testing"). Misbehaving scenarios are recorded
    /// in the `failures` table with category "failure_testing".
    pub fn run_all(&self) -> Result<FailureSuiteReport> {
        let run_id = self.engine.record_run_start(
            "failure-testing",
            "failure_testing",
            "testing_harness",
        )?;
        let started = Instant::now();
        let conn = self.engine.connection()?;
        let scenarios: [FailureScenario; 4] = [
            (
                "invalid_tool_response",
                FailureTester::invalid_tool_response,
            ),
            ("corrupted_data", FailureTester::corrupted_data),
            ("database_unavailable", FailureTester::database_unavailable),
            ("invalid_tool_payload", FailureTester::invalid_tool_payload),
        ];

        let mut reports: Vec<FailureScenarioReport> = Vec::new();
        let mut passed_count = 0u32;
        let mut failed_count = 0u32;
        for (name, scenario) in scenarios {
            let scenario_started = Instant::now();
            let report = match scenario(self) {
                Ok(report) => report,
                Err(err) => FailureScenarioReport {
                    scenario: name.to_string(),
                    passed: false,
                    error_message: err.to_string(),
                    recovered: false,
                    details: "scenario returned an error instead of a report".to_string(),
                },
            };
            let duration_ms = scenario_started.elapsed().as_millis() as i64;
            if report.passed {
                passed_count += 1;
            } else {
                failed_count += 1;
                validation::record_failure(
                    &conn,
                    &Uuid::new_v4().to_string(),
                    "failure_testing",
                    &report.scenario,
                    &report.error_message,
                    Some(&report.details),
                )?;
            }
            self.engine.record_run_result(
                &run_id,
                &RunResultParams {
                    test_name: report.scenario.clone(),
                    category: "failure_testing".to_string(),
                    passed: report.passed,
                    duration_ms: Some(duration_ms),
                    error_message: if report.passed {
                        None
                    } else {
                        Some(report.error_message.clone())
                    },
                    details: Some(report.details.clone()),
                },
            )?;
            reports.push(report);
        }

        let duration_ms = started.elapsed().as_millis() as i64;
        let total = reports.len() as i64;
        self.engine.finish_run(
            &run_id,
            total,
            passed_count as i64,
            failed_count as i64,
            duration_ms,
            None,
        )?;
        Ok(FailureSuiteReport {
            run_id,
            total: reports.len() as u32,
            passed: passed_count,
            failed: failed_count,
            reports,
        })
    }

    /// Best-effort removal of a temporary database directory.
    fn cleanup_dir(&self, dir: &Path) {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => {}
            Err(err) => {
                tracing::warn!(
                    path = %dir.display(),
                    error = %err,
                    "could not remove temporary database directory"
                );
            }
        }
    }
}
