//! Self-improvement file-system-based checks (CoObOpLoop.md §3.5).
//!
//! Covers: testing (recurring test failure patterns),
//! software architecture (large files as code smell indicator).

use crate::scheduler::cooboploop::queue::{AgentGoal, GoalStatus};
use crate::scheduler::cooboploop::sources::{ImprovementTarget, ObjectiveSource};

/// Scan the test output report for recurring failure patterns.
pub(super) fn check_testing() -> Vec<AgentGoal> {
    let mut goals = Vec::new();

    let test_output_path = resolve_repo_path(".agents/scripts/test_output.txt");
    let content = match std::fs::read_to_string(&test_output_path) {
        Ok(c) => c,
        Err(e) => {
            tracing::debug!(
                "check_testing: cannot read test output at {}: {e}",
                test_output_path.display()
            );
            return goals;
        }
    };

    // Look for lines containing "FAIL" or "FAILED" patterns.
    let mut seen_failures: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for line in content.lines() {
        let lower = line.to_lowercase();
        if lower.contains("fail") || lower.contains("error") {
            let key = line
                .chars()
                .take(120)
                .filter(|c| !c.is_whitespace())
                .collect::<String>();
            if !key.is_empty() {
                *seen_failures.entry(key).or_default() += 1;
            }
        }
    }

    for (pattern, count) in seen_failures {
        if count >= 2 {
            goals.push(AgentGoal {
                id: format!("testing_recurring_{count}"),
                probability_of_success: 0.0,
                title: format!("Investigate recurring test failure pattern ({count} occurrences)"),
                description: format!(
                    "Recurring test failure pattern detected ({count} times): {pattern}\nSelf-improvement analysis suggests the testing process or underlying code needs attention."
                ),
                status: GoalStatus::Discovered,
                priority: (0.5 + (count as f64) * 0.1) as f32,
                source: ObjectiveSource::ImprovementTarget,
                improvement_target: Some(ImprovementTarget::Testing),
                expected_value: 1.0,
                risk: 0.2,
                learning_value: 0.7,
                required_capabilities: vec![
                    "testing".to_string(),
                    "debugging".to_string(),
                ],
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
    }

    goals
}

/// Scan the `src/` directory for potential code smell indicators.
pub(super) fn check_software_architecture() -> Vec<AgentGoal> {
    let mut goals = Vec::new();

    let src_dir = resolve_repo_path("src");
    let entries = match std::fs::read_dir(&src_dir) {
        Ok(e) => e,
        Err(e) => {
            tracing::debug!(
                "check_software_architecture: cannot read src/ at {}: {e}",
                src_dir.display()
            );
            return goals;
        }
    };

    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                tracing::debug!("check_software_architecture: read_dir error: {e}");
                continue;
            }
        };

        let path = entry.path();
        let metadata = match std::fs::metadata(&path) {
            Ok(m) => m,
            Err(e) => {
                tracing::debug!(
                    "check_software_architecture: metadata error for {}: {e}",
                    path.display()
                );
                continue;
            }
        };

        if !metadata.is_file() {
            continue;
        }

        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if extension != "rs" {
            continue;
        }

        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if file_name == "main.rs" || file_name == "mod.rs" {
            continue;
        }

        let content = match std::fs::read_to_string(&path) {
            Ok(c) => c,
            Err(e) => {
                tracing::debug!(
                    "check_software_architecture: read file error for {}: {e}",
                    path.display()
                );
                continue;
            }
        };

        let line_count = content.lines().count();
        if line_count > 1500 {
            goals.push(AgentGoal {
                id: format!(
                    "arch_file_size_{}",
                    path.file_name()
                        .map(|n| n.to_string_lossy())
                        .unwrap_or_else(|| "unknown".into())
                ),
                probability_of_success: 0.0,
                title: format!(
                    "Refactor large file: {} ({} lines)",
                    file_name, line_count
                ),
                description: format!(
                    "Source file {} has {line_count} lines, which may indicate multiple responsibilities.\nPath: {}\nSelf-improvement: consider splitting into smaller modules per the Large File Refactor pattern.",
                    file_name,
                    path.display()
                ),
                status: GoalStatus::Discovered,
                priority: (0.5 + (line_count as f64 - 1500.0) / 5000.0) as f32,
                source: ObjectiveSource::SoftwareArchitecture,
                improvement_target: Some(ImprovementTarget::SoftwareArchitecture),
                expected_value: 1.0,
                risk: 0.3,
                learning_value: 0.5,
                required_capabilities: vec![
                    "software_engineering".to_string(),
                    "refactoring".to_string(),
                ],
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
    }

    goals
}

/// Resolve a path relative to the repository root.
fn resolve_repo_path(rel: &str) -> std::path::PathBuf {
    let exe_path = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return std::path::PathBuf::from(rel),
    };
    let root = match exe_path.parent().and_then(|p| p.parent()) {
        Some(r) => r.to_path_buf(),
        None => return std::path::PathBuf::from(rel),
    };
    root.join(rel)
}
