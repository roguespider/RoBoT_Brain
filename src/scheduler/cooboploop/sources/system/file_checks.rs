//! File-based checks for system-generated objectives.
//! Checks: detected bugs, dependency problems, missing docs,
//! security/reliability issues, incomplete implementations.

use super::super::super::queue::{AgentGoal, GoalStatus};
use super::super::types::ObjectiveSource;
use super::helpers::{count_pattern_in_file, find_public_items_without_docs, scan_source_files};
use std::path::PathBuf;

/// Replace path separators with underscore.
fn replace_path_seps(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    for c in s.chars() {
        if c == '/' || c == '\\' {
            result.push('_');
        } else {
            result.push(c);
        }
    }
    result
}

// ----------------------------------------------------------------
// Check 4: Detected bugs — scan src/ for panic!(), todo!(), unimplemented!()
// ----------------------------------------------------------------

pub fn check_detected_bugs() -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let src_dir = PathBuf::from("src");
    if !src_dir.exists() {
        return goals;
    }
    let issues = scan_source_files(&src_dir, &["panic!", "unimplemented!", "unreachable!"]);
    for (file, line_num, line_content, trigger) in issues {
        let trimmed = line_content.trim();
        let normalized_file = replace_path_seps(&file);
        goals.push(AgentGoal {
            id: format!("detected_bug_{normalized_file}_{line_num}"),
            probability_of_success: 0.0,
            title: format!("Detected bug: {trigger} in {file}"),
            description: format!("Found '{trigger}' at {file}:{line_num}:\n  {trimmed}"),
            status: GoalStatus::Discovered,
            priority: 0.85,
            source: ObjectiveSource::SystemTrigger,
            improvement_target: None,
            expected_value: 1.0,
            risk: 0.3,
            learning_value: 0.2,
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
    }
    goals
}

// ----------------------------------------------------------------
// Check 7: Software dependency problems — Cargo.toml TODO comments
// ----------------------------------------------------------------

pub fn check_dependency_problems() -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let cargo_toml = PathBuf::from("Cargo.toml");
    if !cargo_toml.exists() {
        return goals;
    }
    if let Ok(content) = std::fs::read_to_string(&cargo_toml) {
        for (line_num, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("# TODO") || trimmed.starts_with("#FIXME") {
                goals.push(AgentGoal {
                    id: format!("dep_problem_{line_num}"),
                    probability_of_success: 0.0,
                    title: format!("Dependency issue in Cargo.toml line {line_num}"),
                    description: format!(
                        "Outdated dependency marker in {}: {trimmed}",
                        cargo_toml.display()
                    ),
                    status: GoalStatus::Discovered,
                    priority: 0.65,
                    source: ObjectiveSource::SystemTrigger,
                    improvement_target: None,
                    expected_value: 1.0,
                    risk: 0.1,
                    learning_value: 0.1,
                    required_capabilities: vec!["dependency_management".to_string()],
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
    }
    goals
}

// ----------------------------------------------------------------
// Check 9: Missing documentation — public functions without doc comments
// ----------------------------------------------------------------

pub fn check_missing_documentation() -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let src_dir = PathBuf::from("src");
    if !src_dir.exists() {
        return goals;
    }
    let public_items = find_public_items_without_docs(&src_dir);
    if !public_items.is_empty() {
        let sample = public_items
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("; ");
        goals.push(AgentGoal {
            id: "missing_docs_aggregate".to_string(),
            probability_of_success: 0.0,
            title: format!("{} public items missing documentation", public_items.len()),
            description: format!(
                "Found {} public functions/types without doc comments.\nSample: {sample}",
                public_items.len()
            ),
            status: GoalStatus::Discovered,
            priority: 0.4,
            source: ObjectiveSource::SystemTrigger,
            improvement_target: None,
            expected_value: 1.0,
            risk: 0.1,
            learning_value: 0.1,
            required_capabilities: vec!["documentation".to_string()],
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
    goals
}

// ----------------------------------------------------------------
// Check 10: Security/reliability issues — unsafe {}, unwrap(), expect()
// ----------------------------------------------------------------

pub fn check_security_reliability() -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let src_dir = PathBuf::from("src");
    if !src_dir.exists() {
        return goals;
    }

    // Check for unsafe blocks - collect unique files first
    let unsafe_issues = scan_source_files(&src_dir, &["unsafe {"]);
    let mut file_set: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (file_path, ..) in unsafe_issues {
        file_set.insert(file_path);
    }
    for file_path in &file_set {
        let unsafe_count = count_pattern_in_file(&src_dir, file_path, "unsafe {");
        if unsafe_count > 0 {
            let file_display = replace_path_seps(file_path);
            goals.push(AgentGoal {
                id: format!("security_unsafe_{file_display}"),
                probability_of_success: 0.0,
                title: format!("{unsafe_count} unsafe block(s) in {file_path}"),
                description: format!(
                    "Found {unsafe_count} unsafe block(s) in {file_path} (relative path).\n\
                     Review for correctness and safety guarantees.",
                ),
                status: GoalStatus::Discovered,
                priority: 0.8,
                source: ObjectiveSource::SystemTrigger,
                improvement_target: None,
                expected_value: 1.0,
                risk: 0.5,
                learning_value: 0.2,
                required_capabilities: vec![
                    "code_review".to_string(),
                    "security_audit".to_string(),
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

    // Check for unwrap() calls
    let unwrap_issues = scan_source_files(&src_dir, &[".unwrap()"]);
    for (file, line_num, line_content, trigger) in unwrap_issues {
        let trimmed = line_content.trim();
        let normalized_file = replace_path_seps(&file);
        goals.push(AgentGoal {
            id: format!("reliability_unwrap_{normalized_file}_{line_num}"),
            probability_of_success: 0.0,
            title: format!("Reliability issue: {trigger} in {file}"),
            description: format!("Found '{trigger}' at {file}:{line_num}:\n  {trimmed}"),
            status: GoalStatus::Discovered,
            priority: 0.75,
            source: ObjectiveSource::SystemTrigger,
            improvement_target: None,
            expected_value: 1.0,
            risk: 0.4,
            learning_value: 0.2,
            required_capabilities: vec!["code_review".to_string(), "error_handling".to_string()],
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

    // Check for expect() calls
    let expect_issues = scan_source_files(&src_dir, &[".expect("]);
    for (file, line_num, line_content, trigger) in expect_issues {
        let trimmed = line_content.trim();
        let normalized_file = replace_path_seps(&file);
        goals.push(AgentGoal {
            id: format!("reliability_expect_{normalized_file}_{line_num}"),
            probability_of_success: 0.0,
            title: format!("Reliability issue: {trigger} in {file}"),
            description: format!("Found '{trigger}' at {file}:{line_num}:\n  {trimmed}"),
            status: GoalStatus::Discovered,
            priority: 0.75,
            source: ObjectiveSource::SystemTrigger,
            improvement_target: None,
            expected_value: 1.0,
            risk: 0.4,
            learning_value: 0.2,
            required_capabilities: vec!["code_review".to_string(), "error_handling".to_string()],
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

    goals
}

// ----------------------------------------------------------------
// Check 11: Incomplete implementations — unimplemented!(), todo!()
// ----------------------------------------------------------------

pub fn check_incomplete_implementations() -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let src_dir = PathBuf::from("src");
    if !src_dir.exists() {
        return goals;
    }
    let issues = scan_source_files(&src_dir, &["unimplemented!", "todo!"]);
    for (file, line_num, line_content, trigger) in issues {
        let trimmed = line_content.trim();
        let normalized_file = replace_path_seps(&file);
        goals.push(AgentGoal {
            id: format!("incomplete_{normalized_file}_{line_num}"),
            probability_of_success: 0.0,
            title: format!("Incomplete implementation: {trigger} in {file}"),
            description: format!("Found '{trigger}' at {file}:{line_num}:\n  {trimmed}"),
            status: GoalStatus::Discovered,
            priority: 0.7,
            source: ObjectiveSource::SystemTrigger,
            improvement_target: None,
            expected_value: 1.0,
            risk: 0.2,
            learning_value: 0.15,
            required_capabilities: vec!["rust".to_string(), "implementation".to_string()],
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
    goals
}
