//! Database-based checks for system-generated objectives.
//! Checks: unresolved errors, degraded performance, hardware problems,
//! stale components, failed experiments.

use super::super::super::queue::{AgentGoal, GoalStatus};
use super::super::types::ObjectiveSource;

// ----------------------------------------------------------------
// Check 3: Unresolved errors — high/medium inspection issues
// ----------------------------------------------------------------

pub fn check_unresolved_errors(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let sql = "SELECT id, target, severity, description, detected_at \
               FROM inspection_issues \
               WHERE severity IN ('high', 'medium') \
               ORDER BY \
                   CASE severity WHEN 'high' THEN 0 WHEN 'medium' THEN 1 END, \
                   detected_at DESC \
               LIMIT 20";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_unresolved_errors: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let target: String = row.get(1)?;
        let severity: String = row.get(2)?;
        let description: String = row.get(3)?;
        let detected_at: String = row.get(4)?;
        Ok((id, target, severity, description, detected_at))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("check_unresolved_errors: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (id, target, severity, description, detected_at) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("check_unresolved_errors: row error: {e}");
                continue;
            }
        };
        let priority = if severity == "high" { 0.95 } else { 0.75 };
        goals.push(AgentGoal {
            id: format!("unresolved_error_{id}"),
            probability_of_success: 0.0,
            title: format!("Unresolved error: {target}"),
            description: format!(
                "Unresolved [{severity}] issue [{target}]: {description}\nDetected: {detected_at}"
            ),
            status: GoalStatus::Discovered,
            priority,
            source: ObjectiveSource::SystemTrigger,
            improvement_target: None,
            expected_value: 1.0,
            risk: if severity == "high" { 0.6 } else { 0.4 },
            learning_value: 0.2,
            required_capabilities: vec!["inspection_handler".to_string(), "debugging".to_string()],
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
// Check 5: Degraded performance — compare latest hardware snapshots
// ----------------------------------------------------------------

pub fn check_degraded_performance(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();

    let sql = "SELECT id, memory_available_mb, memory_total_mb, storage_available_gb, \
                      storage_total_gb, thermal_state \
               FROM hardware_snapshots \
               ORDER BY snapshot_at DESC LIMIT 2";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_degraded_performance: prepare failed: {e}");
            return goals;
        }
    };
    let snapshots: Vec<(i64, i64, i64, f64, i64, String)> = match stmt.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let mem_avail: i64 = row.get(1)?;
        let mem_total: i64 = row.get(2)?;
        let stor_avail: f64 = row.get(3)?;
        let stor_total: i64 = row.get(4)?;
        let thermal: String = row.get(5)?;
        Ok((id, mem_avail, mem_total, stor_avail, stor_total, thermal))
    }) {
        Ok(r) => r.filter_map(|r| r.ok()).collect(),
        Err(e) => {
            tracing::debug!("check_degraded_performance: query_map failed: {e}");
            return goals;
        }
    };

    if snapshots.len() < 2 {
        return goals;
    }

    let current = &snapshots[0];
    let previous = &snapshots[1];

    // Check memory degradation
    if current.1 > 0 && previous.1 > 0 {
        let current_pct = (current.1 as f64 / current.2 as f64) * 100.0;
        let previous_pct = (previous.1 as f64 / previous.2 as f64) * 100.0;
        if current_pct < previous_pct - 15.0 {
            let drop = previous_pct - current_pct;
            goals.push(AgentGoal {
                id: "degraded_memory".to_string(),
                probability_of_success: 0.0,
                title: "Degraded memory availability detected".to_string(),
                description: format!(
                    "Memory availability dropped {:.1}% -> {:.1}% (delta: {:.1}%).\n\
                     Previous: {} MB / {} MB ({:.1}% free).\n\
                     Current:  {} MB / {} MB ({:.1}% free).",
                    current_pct,
                    previous_pct,
                    drop,
                    previous.1,
                    previous.2,
                    previous_pct,
                    current.1,
                    current.2,
                    current_pct
                ),
                status: GoalStatus::Discovered,
                priority: 0.8,
                source: ObjectiveSource::SystemTrigger,
                improvement_target: None,
                expected_value: 1.0,
                risk: 0.3,
                learning_value: 0.3,
                required_capabilities: vec![
                    "performance_monitoring".to_string(),
                    "memory_analysis".to_string(),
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

    // Check storage degradation
    if current.3 > 0.0 && previous.3 > 0.0 && current.4 > 0 {
        let current_stor_pct = (current.3 / current.4 as f64) * 100.0;
        let previous_stor_pct = (previous.3 / previous.4 as f64) * 100.0;
        if current_stor_pct < previous_stor_pct - 10.0 {
            let drop = previous_stor_pct - current_stor_pct;
            goals.push(AgentGoal {
                id: "degraded_storage".to_string(),
                probability_of_success: 0.0,
                title: "Degraded storage availability detected".to_string(),
                description: format!(
                    "Storage available dropped {:.1}% -> {:.1}% (delta: {:.1}%).\n\
                     Previous: {:.2} GB / {} GB ({:.1}% free).\n\
                     Current:  {:.2} GB / {} GB ({:.1}% free).",
                    current_stor_pct,
                    previous_stor_pct,
                    drop,
                    previous.3,
                    previous.4,
                    previous_stor_pct,
                    current.3,
                    current.4,
                    current_stor_pct
                ),
                status: GoalStatus::Discovered,
                priority: 0.75,
                source: ObjectiveSource::SystemTrigger,
                improvement_target: None,
                expected_value: 1.0,
                risk: 0.3,
                learning_value: 0.2,
                required_capabilities: vec!["performance_monitoring".to_string()],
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

    // Check thermal degradation
    let current_thermal = &current.5;
    let previous_thermal = &previous.5;
    if current_thermal != previous_thermal && current_thermal.contains("high") {
        goals.push(AgentGoal {
            id: "degraded_thermal".to_string(),
            probability_of_success: 0.0,
            title: "Degraded thermal state detected".to_string(),
            description: format!(
                "Thermal state changed from '{previous_thermal}' to '{current_thermal}'.\n\
                 System may be throttling due to heat.",
            ),
            status: GoalStatus::Discovered,
            priority: 0.7,
            source: ObjectiveSource::SystemTrigger,
            improvement_target: None,
            expected_value: 1.0,
            risk: 0.5,
            learning_value: 0.2,
            required_capabilities: vec!["hardware_monitoring".to_string()],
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
// Check 6: Hardware problems — inspection issues targeting hardware
// ----------------------------------------------------------------

pub fn check_hardware_problems(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let hardware_keywords = [
        "cpu",
        "memory",
        "ram",
        "disk",
        "storage",
        "gpu",
        "thermal",
        "fan",
        "network",
        "usb",
        "power",
        "battery",
        "hardware",
        "temperature",
        "voltage",
        "fan_speed",
    ];
    let sql = "SELECT id, target, severity, description, detected_at \
               FROM inspection_issues \
               WHERE severity IN ('high', 'medium', 'low')";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_hardware_problems: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let target: String = row.get(1)?;
        let severity: String = row.get(2)?;
        let description: String = row.get(3)?;
        let detected_at: String = row.get(4)?;
        Ok((id, target, severity, description, detected_at))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("check_hardware_problems: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (id, target, severity, description, detected_at) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("check_hardware_problems: row error: {e}");
                continue;
            }
        };
        let target_lower = target.to_lowercase();
        let description_lower = description.to_lowercase();
        let is_hardware = hardware_keywords
            .iter()
            .any(|kw| target_lower.contains(kw) || description_lower.contains(kw));
        if is_hardware {
            let priority = match severity.as_str() {
                "high" => 0.9,
                "medium" => 0.75,
                _ => 0.6,
            };
            let risk = match severity.as_str() {
                "high" => 0.6,
                "medium" => 0.4,
                _ => 0.3,
            };
            goals.push(AgentGoal {
                id: format!("hardware_{id}"),
                probability_of_success: 0.0,
                title: format!("Hardware problem: {target}"),
                description: format!(
                    "Hardware issue [{severity}]: {description}\nDetected: {detected_at}"
                ),
                status: GoalStatus::Discovered,
                priority,
                source: ObjectiveSource::SystemTrigger,
                improvement_target: None,
                expected_value: 1.0,
                risk,
                learning_value: 0.2,
                required_capabilities: vec![
                    "hardware_monitoring".to_string(),
                    "diagnostics".to_string(),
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

// ----------------------------------------------------------------
// Check 8: Stale components — experience_records older than 30 days
// ----------------------------------------------------------------

pub fn check_stale_components(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let sql = "SELECT id, objective, experience_type, outcome, recorded_at \
               FROM experience_records \
               WHERE recorded_at <= datetime('now', '-30 days') \
               ORDER BY recorded_at ASC LIMIT 10";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_stale_components: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let objective: String = row.get(1)?;
        let experience_type: String = row.get(2)?;
        let outcome: String = row.get(3)?;
        let recorded_at: String = row.get(4)?;
        Ok((id, objective, experience_type, outcome, recorded_at))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("check_stale_components: query_map failed: {e}");
            return goals;
        }
    };
    let mut count = 0u32;
    for row in rows {
        let (id, objective, experience_type, outcome, recorded_at) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("check_stale_components: row error: {e}");
                continue;
            }
        };
        count += 1;
        let stale_type = match experience_type.as_str() {
            "task" => "Task execution",
            "learning" => "Learning session",
            "debugging" => "Debugging attempt",
            "exploration" => "Exploration",
            _ => "General experience",
        };
        goals.push(AgentGoal {
            id: format!("stale_{id}_{count}"),
            probability_of_success: 0.0,
            title: format!("Stale {stale_type} record from {recorded_at}"),
            description: format!(
                "Stale {stale_type} record [id={id}] from {recorded_at}:\n\
                 Objective: {objective}\nOutcome: {outcome}"
            ),
            status: GoalStatus::Discovered,
            priority: 0.5,
            source: ObjectiveSource::SystemTrigger,
            improvement_target: None,
            expected_value: 1.0,
            risk: 0.1,
            learning_value: 0.3,
            required_capabilities: vec![
                "experience_manager".to_string(),
                "data_cleanup".to_string(),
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
    // Aggregate goal for many stale records
    if count > 5 {
        goals.push(AgentGoal {
            id: "stale_components_aggregate".to_string(),
            probability_of_success: 0.0,
            title: format!("{count} stale experience records need cleanup"),
            description: format!(
                "Found {count} experience records older than 30 days.\n\
                 Consider archiving or consolidating stale data."
            ),
            status: GoalStatus::Discovered,
            priority: 0.6,
            source: ObjectiveSource::SystemTrigger,
            improvement_target: None,
            expected_value: 1.0,
            risk: 0.1,
            learning_value: 0.2,
            required_capabilities: vec!["data_management".to_string()],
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
// Check 12: Failed experiments — post_task_evaluations with did_succeed=0
// ----------------------------------------------------------------

pub fn check_failed_experiments(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let sql = "SELECT id, goal_id, did_succeed, unexpected_problems, \
                      knowledge_gaps, new_bugs, evaluated_at \
               FROM post_task_evaluations \
               WHERE did_succeed = 0 \
               ORDER BY evaluated_at DESC LIMIT 10";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_failed_experiments: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let goal_id: String = row.get(1)?;
        let did_succeed: i64 = row.get(2)?;
        let unexpected_problems: String = row.get(3)?;
        let knowledge_gaps: String = row.get(4)?;
        let new_bugs: String = row.get(5)?;
        let evaluated_at: String = row.get(6)?;
        Ok((
            id,
            goal_id,
            did_succeed,
            unexpected_problems,
            knowledge_gaps,
            new_bugs,
            evaluated_at,
        ))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("check_failed_experiments: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (id, goal_id, did_succeed, unexpected_problems, knowledge_gaps, new_bugs, evaluated_at) =
            match row {
                Ok(r) => r,
                Err(e) => {
                    tracing::debug!("check_failed_experiments: row error: {e}");
                    continue;
                }
            };
        if did_succeed == 0 {
            tracing::debug!("check_failed_experiments: confirmed failure for goal {goal_id}");
        }
        goals.push(AgentGoal {
            id: format!("failed_exp_{id}"),
            probability_of_success: 0.0,
            title: format!("Failed experiment: goal {goal_id}"),
            description: format!(
                "Post-task evaluation [id={id}] failed [{goal_id}]:\n\
                 Unexpected problems: {unexpected_problems}\n\
                 Knowledge gaps: {knowledge_gaps}\n\
                 New bugs: {new_bugs}\n\
                 Evaluated: {evaluated_at}"
            ),
            status: GoalStatus::Discovered,
            priority: 0.85,
            source: ObjectiveSource::SystemTrigger,
            improvement_target: None,
            expected_value: 1.0,
            risk: 0.3,
            learning_value: 0.5,
            required_capabilities: vec!["experiment_analysis".to_string(), "debugging".to_string()],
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
// Check 13: Memory inconsistency — Contradicts relations between
// knowledge items (CoObOpLoop.md §3.3). Relations recorded via the
// add_knowledge_relation tool with relation_type "contradicts" mean
// the memory system holds conflicting knowledge; each affected item
// raises a SystemTrigger objective so the loop can reconcile it.
// ----------------------------------------------------------------

pub fn check_memory_inconsistency(
    knowledge_store: Option<&crate::knowledge::KnowledgeStore>,
) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let Some(store) = knowledge_store else {
        tracing::debug!("check_memory_inconsistency: no knowledge store wired; skipped");
        return goals;
    };
    for item in store.get_all() {
        let contradicts_targets: Vec<uuid::Uuid> = item
            .relations
            .iter()
            .filter(|relation| {
                matches!(
                    relation.relation_type,
                    crate::knowledge::types::RelationType::Contradicts
                )
            })
            .map(|relation| relation.target_id)
            .collect();
        if contradicts_targets.is_empty() {
            continue;
        }
        let target_preview = contradicts_targets
            .iter()
            .take(5)
            .map(|target| target.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        goals.push(AgentGoal {
            id: format!("memory_inconsistency_{}", item.id),
            probability_of_success: 0.0,
            title: format!(
                "Memory inconsistency: {} contradicted relation(s) on \"{}\"",
                contradicts_targets.len(),
                item.statement
            ),
            description: format!(
                "Knowledge item {} holds {} Contradicts relation(s){}. The memory system contains conflicting knowledge that needs reconciliation.",
                item.id,
                contradicts_targets.len(),
                if contradicts_targets.len() > 5 {
                    format!(" (first 5 targets: {target_preview}, ...)")
                } else {
                    format!(" (targets: {target_preview})")
                }
            ),
            status: GoalStatus::Discovered,
            priority: 0.85,
            source: ObjectiveSource::SystemTrigger,
            improvement_target: None,
            expected_value: 1.0,
            risk: 0.3,
            learning_value: 0.5,
            required_capabilities: vec![
                "knowledge_manager".to_string(),
                "self_improvement".to_string(),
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
    goals
}
