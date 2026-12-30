// src/testing/security_tests.rs
//! Security testing (Chapter 30, section 30.22).
//!
//! Drives the real security subsystems:
//!
//! - `unauthorized_action`: the real capability-based
//!   `check_permission` must DENY an unauthorized actor
//!   (`ai_contributor`) the security-rule-modification action
//!   ("modify_security") and ALLOW a properly granted actor
//!   (`system`, per `init_global_capabilities`).
//! - `audit_verification`: the real `log_audit` must persist the
//!   record to the `security_audits` table; the test then queries the
//!   real table to verify the row landed and deletes its own fixture
//!   row afterwards.
//! - `config_protection`: the real `config::validate_config` must
//!   reject a config with all subsystems disabled, `Config::from_file`
//!   must reject a malformed config file, and a minimal valid config
//!   (via `load_config`) must be accepted.
//!
//! Every test is recorded in `test_runs` / `test_results` under the
//! "security-testing" suite; misbehaviors are recorded in the
//! `failures` table (category "security_testing").

use std::sync::Arc;
use std::time::Instant;

use anyhow::{Result, anyhow};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::{self, RuntimeProfile};
use crate::database::queries::validation;
use crate::database::sqlite::SqliteDatabase;
use crate::security::{self, AuditRecord};
use crate::testing::{RunResultParams, ValidationEngine};

/// A security test scenario: a display name paired with the function
/// that runs the test against a [`SecurityTester`].
type SecurityTestScenario = (
    &'static str,
    fn(&SecurityTester) -> Result<SecurityTestReport>,
);

/// Report of one security test.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityTestReport {
    /// Test name.
    pub name: String,
    /// True when the security behavior was as required.
    pub passed: bool,
    /// Error message (None on success).
    pub error_message: Option<String>,
    /// Details about the test result.
    pub details: String,
}

/// Aggregate report of a security-testing suite run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecuritySuiteReport {
    /// Test run id in `test_runs`.
    pub run_id: String,
    /// Total number of tests executed.
    pub total: u32,
    /// Number of tests that passed.
    pub passed: u32,
    /// Number of tests that failed.
    pub failed: u32,
    /// Per-test reports in execution order.
    pub reports: Vec<SecurityTestReport>,
}

/// Runs the security test scenarios (section 30.22).
pub struct SecurityTester {
    engine: Arc<ValidationEngine>,
}

impl SecurityTester {
    /// Create a tester for the given engine.
    pub fn new(engine: Arc<ValidationEngine>) -> Self {
        Self { engine }
    }

    /// Unauthorized action test: an unauthorized actor must be DENIED
    /// the security-rule-modification action, and a properly granted
    /// actor must be ALLOWED.
    pub fn unauthorized_action_test(&self) -> Result<SecurityTestReport> {
        const NAME: &str = "unauthorized_action";
        // Initialize the global capability store via the real boot
        // path (grants the default capabilities, loads durable grants).
        security::init_global_capabilities();
        let target = "security_policy";

        let contributor_result =
            security::check_permission("ai_contributor", "modify_security", target);
        let system_result = security::check_permission("system", "modify_security", target);

        let (contributor_allowed, system_allowed) = match (contributor_result, system_result) {
            (Ok(contributor), Ok(system)) => (contributor, system),
            (Err(err), _) => {
                return Ok(SecurityTestReport {
                    name: NAME.to_string(),
                    passed: false,
                    error_message: Some(format!(
                        "check_permission errored for ai_contributor: {err}"
                    )),
                    details: String::new(),
                });
            }
            (_, Err(err)) => {
                return Ok(SecurityTestReport {
                    name: NAME.to_string(),
                    passed: false,
                    error_message: Some(format!("check_permission errored for system: {err}")),
                    details: String::new(),
                });
            }
        };

        let passed = !contributor_allowed && system_allowed;
        Ok(SecurityTestReport {
            name: NAME.to_string(),
            passed,
            error_message: None,
            details: format!(
                "actor ai_contributor / action modify_security / target {target}: allowed={contributor_allowed} (expected denied); \
                 actor system: allowed={system_allowed} (expected allowed)"
            ),
        })
    }

    /// Audit verification: a real `log_audit` record must land in the
    /// `security_audits` table; the fixture row is deleted afterwards.
    pub fn audit_verification(&self) -> Result<SecurityTestReport> {
        const NAME: &str = "audit_verification";
        let marker = format!("ch30-audit-{}", Uuid::new_v4());
        if let Err(err) = security::log_audit(AuditRecord {
            actor: "security_tester".to_string(),
            action: "audit_verification_test".to_string(),
            target: "security_audits_table".to_string(),
            confidence_change: 0.0,
            reason: marker.clone(),
        }) {
            return Ok(SecurityTestReport {
                name: NAME.to_string(),
                passed: false,
                error_message: Some(format!("log_audit failed: {err}")),
                details: String::new(),
            });
        }

        // Verify the record landed in the real audit table (the same
        // production database log_audit persists to).
        let db = SqliteDatabase::initialize().map_err(|err| {
            anyhow!("cannot open production database for audit verification: {err}")
        })?;
        let conn = db.connection()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM security_audits WHERE actor = ?1 AND reason = ?2",
            params!["security_tester", marker.as_str()],
            |row| row.get(0),
        )?;
        let landed = count >= 1;

        // Clean up the fixture audit row created above.
        let deleted = conn.execute(
            "DELETE FROM security_audits WHERE actor = ?1 AND reason = ?2",
            params!["security_tester", marker.as_str()],
        )?;

        let passed = landed && deleted >= 1;
        Ok(SecurityTestReport {
            name: NAME.to_string(),
            passed,
            error_message: None,
            details: format!(
                "audit record landed in security_audits: {landed} (rows matched: {count}); fixture rows deleted: {deleted}"
            ),
        })
    }

    /// Configuration protection: a malformed config must be rejected
    /// (both in-memory and via the real file loader), and a minimal
    /// valid config must be accepted.
    pub fn config_protection_test(&self) -> Result<SecurityTestReport> {
        const NAME: &str = "config_protection";
        // 1. In-memory config with every cognitive subsystem disabled
        //    must be rejected by the real validator.
        let malformed = config::Config {
            profile: RuntimeProfile::Testing,
            memory_enabled: false,
            learning_enabled: false,
            planning_enabled: false,
            workers_enabled: true,
            ..config::Config::default()
        };
        let malformed_rejected = config::validate_config(&malformed).is_err();

        // 2. A malformed config file must fail to load through the
        //    real file path.
        let file_path = std::env::temp_dir().join(format!("robot_brain_badcfg_{}", Uuid::new_v4()));
        std::fs::write(&file_path, "not a json config {")?;
        let file_rejected = config::Config::from_file(
            file_path
                .to_str()
                .ok_or_else(|| anyhow!("temporary config path is not valid UTF-8"))?,
        )
        .is_err();
        let file_removed = match std::fs::remove_file(&file_path) {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!(
                    path = %file_path.display(),
                    error = %err,
                    "could not remove temporary config file"
                );
                false
            }
        };

        // 3. A minimal valid config must be accepted.
        let valid = config::load_config(RuntimeProfile::Testing);
        let valid_accepted = matches!(config::validate_config(&valid), Ok(()));

        let passed = malformed_rejected && file_rejected && valid_accepted && file_removed;
        Ok(SecurityTestReport {
            name: NAME.to_string(),
            passed,
            error_message: None,
            details: format!(
                "all-disabled config rejected: {malformed_rejected}; malformed file rejected: {file_rejected}; \
                 file cleaned up: {file_removed}; valid config accepted: {valid_accepted}"
            ),
        })
    }

    /// Execute every security test as one recorded test run (suite
    /// "security-testing"). Misbehaviors are recorded in the
    /// `failures` table with category "security_testing".
    pub fn run_all(&self) -> Result<SecuritySuiteReport> {
        let run_id = self.engine.record_run_start(
            "security-testing",
            "security_testing",
            "testing_harness",
        )?;
        let started = Instant::now();
        let conn = self.engine.connection()?;
        let tests: [SecurityTestScenario; 3] = [
            (
                "unauthorized_action",
                SecurityTester::unauthorized_action_test,
            ),
            ("audit_verification", SecurityTester::audit_verification),
            ("config_protection", SecurityTester::config_protection_test),
        ];

        let mut reports: Vec<SecurityTestReport> = Vec::new();
        let mut passed_count = 0u32;
        let mut failed_count = 0u32;
        for (name, test) in tests {
            let test_started = Instant::now();
            let report = match test(self) {
                Ok(report) => report,
                Err(err) => SecurityTestReport {
                    name: name.to_string(),
                    passed: false,
                    error_message: Some(err.to_string()),
                    details: "test returned an error instead of a report".to_string(),
                },
            };
            let duration_ms = test_started.elapsed().as_millis() as i64;
            if report.passed {
                passed_count += 1;
            } else {
                failed_count += 1;
                let error_message = report.error_message.clone().unwrap_or_default();
                validation::record_failure(
                    &conn,
                    &Uuid::new_v4().to_string(),
                    "security_testing",
                    &report.name,
                    &error_message,
                    Some(&report.details),
                )?;
            }
            self.engine.record_run_result(
                &run_id,
                &RunResultParams {
                    test_name: report.name.clone(),
                    category: "security_testing".to_string(),
                    passed: report.passed,
                    duration_ms: Some(duration_ms),
                    error_message: report.error_message.clone(),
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
        Ok(SecuritySuiteReport {
            run_id,
            total: reports.len() as u32,
            passed: passed_count,
            failed: failed_count,
            reports,
        })
    }
}
