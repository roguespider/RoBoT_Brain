//! Check dispatcher for system-generated objectives (§3.3).
//!
//! Delegates to db_checks.rs and file_checks.rs for implementation.

use super::super::super::queue::{AgentGoal, GoalStatus};
use super::super::types::ObjectiveSource;
use super::db_checks;
use super::file_checks;
use super::helpers::resolve_db_path;

/// Main discovery function — runs all 13 checks.
pub fn discover(knowledge_store: Option<&crate::knowledge::KnowledgeStore>) -> Vec<AgentGoal> {
    let mut goals = Vec::new();

    // ---- Check 1: Failed tests (existing) ----
    if let Ok(output) = std::fs::read_to_string(".agents/scripts/test_output.txt")
        && (output.contains("[FAIL]") || output.contains("FAILED") || output.contains("error"))
    {
        goals.push(AgentGoal {
            id: uuid::Uuid::new_v4().to_string(),
            probability_of_success: 0.0,
            title: "Failed tests detected in test suite".to_string(),
            description: format!(
                "Test suite has failures: {}",
                output
                    .lines()
                    .filter(|l| l.contains("[FAIL]") || l.contains("FAILED"))
                    .take(5)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            status: GoalStatus::Discovered,
            priority: 0.9,
            source: ObjectiveSource::SystemTrigger,
            improvement_target: None,
            expected_value: 1.0,
            risk: 0.1,
            learning_value: 0.5,
            required_capabilities: vec!["testing".to_string(), "debugging".to_string()],
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: Some(chrono::Utc::now()),
            last_evaluation: None,
            estimated_cost: None,
            resource_requirements: Vec::new(),
        });
    }

    // ---- Check 2: Compilation warnings/errors (existing) ----
    if let Ok(output) = std::process::Command::new("cargo")
        .args(["check", "--message-format", "json"])
        .output()
    {
        let output_str = String::from_utf8_lossy(&output.stdout);
        for line in output_str.lines() {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(line)
                && (line.contains("warning") || line.contains("error"))
            {
                let level = parsed.get("level").and_then(|v| v.as_str());
                if let Some("error") = level {
                    let message = parsed
                        .get("message")
                        .and_then(|m| m.get("message"))
                        .and_then(|m| m.as_str())
                        .unwrap_or("Unknown error");
                    goals.push(AgentGoal {
                        id: uuid::Uuid::new_v4().to_string(),
                        probability_of_success: 0.0,
                        title: format!(
                            "Compilation error detected: {}",
                            &message[..message.len().min(80)]
                        ),
                        description: message.to_string(),
                        status: GoalStatus::Discovered,
                        priority: 1.0,
                        source: ObjectiveSource::SystemTrigger,
                        improvement_target: None,
                        expected_value: 1.0,
                        risk: 0.1,
                        learning_value: 0.3,
                        required_capabilities: vec!["rust".to_string(), "debugging".to_string()],
                        dependencies: Vec::new(),
                        deadline: None,
                        execution_history: Vec::new(),
                        completion_state: None,
                        creation_timestamp: Some(chrono::Utc::now()),
                        last_evaluation: None,
                        estimated_cost: None,
                        resource_requirements: Vec::new(),
                    });
                    break;
                }
            }
        }
    }

    // ---- Checks 3-12: Database + filesystem checks ----
    let db_path = resolve_db_path();
    match rusqlite::Connection::open(&db_path) {
        Ok(conn) => {
            // Check 3: Unresolved errors
            goals.extend(db_checks::check_unresolved_errors(&conn));

            // Check 4: Detected bugs
            goals.extend(file_checks::check_detected_bugs());

            // Check 5: Degraded performance
            goals.extend(db_checks::check_degraded_performance(&conn));

            // Check 6: Hardware problems
            goals.extend(db_checks::check_hardware_problems(&conn));

            // Check 7: Dependency problems
            goals.extend(file_checks::check_dependency_problems());

            // Check 8: Stale components
            goals.extend(db_checks::check_stale_components(&conn));

            // Check 9: Missing documentation
            goals.extend(file_checks::check_missing_documentation());

            // Check 10: Security/reliability
            goals.extend(file_checks::check_security_reliability());

            // Check 11: Incomplete implementations
            goals.extend(file_checks::check_incomplete_implementations());

            // Check 12: Failed experiments
            goals.extend(db_checks::check_failed_experiments(&conn));
        }
        Err(open_err) => {
            tracing::debug!(
                "SystemGeneratedSource: DB open failed at '{}': {open_err}",
                db_path.display()
            );
        }
    }

    // ---- Check 13: Memory inconsistency (Contradicts relations, §3.3) ----
    goals.extend(db_checks::check_memory_inconsistency(knowledge_store));

    goals
}
