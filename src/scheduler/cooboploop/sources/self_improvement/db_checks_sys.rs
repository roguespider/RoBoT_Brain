//! Self-improvement database checks — system checks (CoObOpLoop.md §3.5).
//!
//! Covers: hardware utilization, inference performance, resource utilization,
//! error detection, recovery procedures, stale knowledge.

use crate::scheduler::cooboploop::queue::{AgentGoal, GoalStatus};
use crate::scheduler::cooboploop::sources::{ImprovementTarget, ObjectiveSource};

// ---------------------------------------------------------------------------
// 8. Hardware utilization — compare latest hardware snapshots
// ---------------------------------------------------------------------------

pub(super) fn check_hardware_utilization(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();

    let sql = "\
        SELECT id, memory_total_mb, memory_available_mb, \
               storage_total_gb, storage_available_gb, \
               snapshot_at \
        FROM hardware_snapshots \
        ORDER BY id DESC \
        LIMIT 2";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_hardware_utilization: prepare failed: {e}");
            return goals;
        }
    };
    let snapshots: Vec<(i64, i64, i64, f64, f64, String)> = match stmt.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let mem_total: i64 = row.get(1)?;
        let mem_avail: i64 = row.get(2)?;
        let sto_total: f64 = row.get(3)?;
        let sto_avail: f64 = row.get(4)?;
        let snap_at: String = row.get(5)?;
        Ok((id, mem_total, mem_avail, sto_total, sto_avail, snap_at))
    }) {
        Ok(r) => r.filter_map(|r| r.ok()).collect(),
        Err(e) => {
            tracing::debug!("check_hardware_utilization: query_map failed: {e}");
            return goals;
        }
    };

    let [new_snap, old_snap] = snapshots.as_slice() else {
        return goals;
    };

    if new_snap.1 > 0 {
        let mem_used_pct = (new_snap.1 as f64 - new_snap.2 as f64) / new_snap.1 as f64;
        if mem_used_pct < 0.1 {
            goals.push(AgentGoal {
                id: format!("hw_mem_{}", new_snap.0),
                probability_of_success: 0.0,
                title: "Improve memory utilization".to_string(),
                description: format!(
                    "Memory underutilized: {} MB total, only {:.1}% used (available: {} MB).\nSnapshot at {} vs previous at {}.\nSelf-improvement: consider running more background tasks to utilize available memory.",
                    new_snap.1,
                    mem_used_pct * 100.0,
                    new_snap.2,
                    new_snap.5.as_str(),
                    old_snap.5.as_str()
                ),
                status: GoalStatus::Discovered,
                priority: 0.4,
                source: ObjectiveSource::HardwareUtilization,
                improvement_target: Some(ImprovementTarget::HardwareUtilization),
                expected_value: 1.0,
                risk: 0.1,
                learning_value: 0.3,
                required_capabilities: vec![
                    "hardware_manager".to_string(),
                    "resource_scheduling".to_string(),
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

    if new_snap.3 > 0.0 {
        let sto_used_pct = (new_snap.3 - new_snap.4) / new_snap.3;
        if sto_used_pct < 0.05 {
            goals.push(AgentGoal {
                id: format!("hw_sto_{}", new_snap.0),
                probability_of_success: 0.0,
                title: "Improve storage utilization".to_string(),
                description: format!(
                    "Storage underutilized: {:.1} GB total, only {:.1}% used.\nSnapshot at {} vs previous at {}.\nSelf-improvement: consider archiving old data or expanding work items.",
                    new_snap.3,
                    sto_used_pct * 100.0,
                    new_snap.5.as_str(),
                    old_snap.5.as_str()
                ),
                status: GoalStatus::Discovered,
                priority: 0.3,
                source: ObjectiveSource::HardwareUtilization,
                improvement_target: Some(ImprovementTarget::HardwareUtilization),
                expected_value: 1.0,
                risk: 0.1,
                learning_value: 0.2,
                required_capabilities: vec!["hardware_manager".to_string()],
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

// ---------------------------------------------------------------------------
// 9. Inference performance — slow learning updates
// ---------------------------------------------------------------------------

pub(super) fn check_inference_performance(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let sql = "\
        SELECT id, topic, confidence, timestamp \
        FROM learning_updates \
        WHERE (topic LIKE '%inference%' \
           OR topic LIKE '%llm%' \
           OR topic LIKE '%model%') \
           AND confidence < 0.6 \
        ORDER BY confidence ASC, timestamp DESC \
        LIMIT 10";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_inference_performance: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let topic: String = row.get(1)?;
        let confidence: f64 = row.get(2)?;
        let timestamp: String = row.get(3)?;
        Ok((id, topic, confidence, timestamp))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("check_inference_performance: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (id, topic, confidence, timestamp) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("check_inference_performance: row error: {e}");
                continue;
            }
        };
        goals.push(AgentGoal {
            id: format!("inference_perf_{id}"),
            probability_of_success: 0.0,
            title: format!("Improve inference performance: {topic}"),
            description: format!(
                "Inference-related learning update (id={id}) on topic \"{topic}\" has low confidence ({confidence:.2}, recorded: {timestamp}).\nSelf-improvement analysis suggests the inference pipeline needs optimization."
            ),
            status: GoalStatus::Discovered,
            priority: (0.6 + (0.6 - confidence) * 0.4) as f32,
            source: ObjectiveSource::InferencePerformance,
            improvement_target: Some(ImprovementTarget::InferencePerformance),
            expected_value: 1.0,
            risk: 0.4,
            learning_value: 0.9,
            required_capabilities: vec![
                "inference".to_string(),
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

// ---------------------------------------------------------------------------
// 11. Resource utilization — check latest hardware snapshots for waste
// ---------------------------------------------------------------------------

pub(super) fn check_resource_utilization(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();

    let sql = "\
        SELECT id, cpu_model, cpu_cores, memory_total_mb, memory_available_mb, \
               storage_total_gb, storage_available_gb, \
               thermal_state, snapshot_at \
        FROM hardware_snapshots \
        ORDER BY id DESC \
        LIMIT 1";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_resource_utilization: prepare failed: {e}");
            return goals;
        }
    };
    let result = match stmt.query_row([], |row| {
        let id: i64 = row.get(0)?;
        let cpu_model: String = row.get(1)?;
        let cpu_cores: i64 = row.get(2)?;
        let mem_total: i64 = row.get(3)?;
        let mem_avail: i64 = row.get(4)?;
        let sto_total: f64 = row.get(5)?;
        let sto_avail: f64 = row.get(6)?;
        let thermal: String = row.get(7)?;
        let snap_at: String = row.get(8)?;
        Ok((
            id, cpu_model, cpu_cores, mem_total, mem_avail, sto_total, sto_avail, thermal, snap_at,
        ))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("check_resource_utilization: query_row failed: {e}");
            return goals;
        }
    };

    let (id, cpu_model, cpu_cores, mem_total, mem_avail, sto_total, sto_avail, thermal, snap_at) =
        result;

    if mem_total > 0 {
        let mem_used_pct = ((mem_total - mem_avail) as f64) / (mem_total as f64);
        if mem_used_pct > 0.9 {
            goals.push(AgentGoal {
                id: format!("resource_mem_{id}"),
                probability_of_success: 0.0,
                title: "Address high memory utilization".to_string(),
                description: format!(
                    "Memory pressure detected: {mem_total} MB total, only {mem_avail} MB available ({mem_used_pct:.0}% used).\nSnapshot at {snap_at}. Thermal state: {thermal}.\nSelf-improvement: consider memory optimization, garbage collection, or workload redistribution."
                ),
                status: GoalStatus::Discovered,
                priority: 0.8,
                source: ObjectiveSource::ImprovementTarget,
                improvement_target: Some(ImprovementTarget::ResourceUtilization),
                expected_value: 1.0,
                risk: 0.5,
                learning_value: 0.6,
                required_capabilities: vec![
                    "resource_manager".to_string(),
                    "memory_management".to_string(),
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

    if sto_total > 0.0 {
        let sto_used_pct = (sto_total - sto_avail) / sto_total;
        if sto_used_pct > 0.9 {
            goals.push(AgentGoal {
                id: format!("resource_sto_{id}"),
                probability_of_success: 0.0,
                title: "Address high storage utilization".to_string(),
                description: format!(
                    "Storage pressure detected: {sto_total:.1} GB total, {sto_avail:.1} GB available ({sto_used_pct:.0}% used).\nSnapshot at {snap_at}.\nSelf-improvement: consider archiving old data, cleaning caches, or expanding storage."
                ),
                status: GoalStatus::Discovered,
                priority: 0.75,
                source: ObjectiveSource::ImprovementTarget,
                improvement_target: Some(ImprovementTarget::ResourceUtilization),
                expected_value: 1.0,
                risk: 0.4,
                learning_value: 0.4,
                required_capabilities: vec!["resource_manager".to_string()],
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

    if thermal.to_lowercase().contains("throttl") {
        goals.push(AgentGoal {
            id: format!("resource_thermal_{id}"),
            probability_of_success: 0.0,
            title: "Address thermal throttling".to_string(),
            description: format!(
                "CPU thermal throttling detected on {cpu_model} ({cpu_cores} cores).\nSnapshot at {snap_at}.\nSelf-improvement: reduce computational load, improve cooling, or distribute workloads."
            ),
            status: GoalStatus::Discovered,
            priority: 0.85,
            source: ObjectiveSource::ImprovementTarget,
            improvement_target: Some(ImprovementTarget::ResourceUtilization),
            expected_value: 1.0,
            risk: 0.6,
            learning_value: 0.5,
            required_capabilities: vec![
                "hardware_manager".to_string(),
                "scheduling".to_string(),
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

// ---------------------------------------------------------------------------
// 12. Error detection — recurring inspection issues
// ---------------------------------------------------------------------------

pub(super) fn check_error_detection(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();

    let sql = "\
        SELECT target, COUNT(*) as cnt, severity, \
               GROUP_CONCAT(id) as issue_ids \
        FROM inspection_issues \
        WHERE severity IN ('high', 'medium') \
        GROUP BY target \
        HAVING cnt >= 2 \
        ORDER BY cnt DESC, \
                 CASE severity WHEN 'high' THEN 0 WHEN 'medium' THEN 1 END \
        LIMIT 10";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_error_detection: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let target: String = row.get(0)?;
        let cnt: i64 = row.get(1)?;
        let severity: String = row.get(2)?;
        let issue_ids: String = row.get(3)?;
        Ok((target, cnt, severity, issue_ids))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("check_error_detection: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (target, cnt, severity, issue_ids) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("check_error_detection: row error: {e}");
                continue;
            }
        };
        goals.push(AgentGoal {
            id: format!("error_detect_{target}"),
            probability_of_success: 0.0,
            title: format!("Improve error detection for: {target}"),
            description: format!(
                "Recurring inspection issue on target \"{target}\" ({cnt} occurrences, severity: {severity}). Issue IDs: {issue_ids}.\nSelf-improvement analysis suggests the error detection or resolution process for this target needs improvement."
            ),
            status: GoalStatus::Discovered,
            priority: (if severity == "high" {
                0.8 + (cnt as f64) * 0.05
            } else {
                0.6 + (cnt as f64) * 0.03
            }) as f32,
            source: ObjectiveSource::ImprovementTarget,
            improvement_target: Some(ImprovementTarget::ErrorDetection),
            expected_value: 1.0,
            risk: if severity == "high" { 0.5 } else { 0.3 },
            learning_value: 0.7,
            required_capabilities: vec![
                "inspection_handler".to_string(),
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

// ---------------------------------------------------------------------------
// 13. Recovery procedures — tasks that succeeded but needed recovery
// ---------------------------------------------------------------------------

pub(super) fn check_recovery_procedures(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let sql = "\
        SELECT id, goal_id, unexpected_problems, efficiency_score, \
              evaluated_at \
        FROM post_task_evaluations \
        WHERE did_succeed = 1 \
          AND unexpected_problems IS NOT NULL \
          AND unexpected_problems != '[]' \
          AND unexpected_problems != '' \
        ORDER BY efficiency_score ASC, evaluated_at DESC \
        LIMIT 10";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_recovery_procedures: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let goal_id: String = row.get(1)?;
        let unexpected_problems: String = row.get(2)?;
        let efficiency_score: f64 = row.get(3)?;
        let evaluated_at: String = row.get(4)?;
        Ok((
            id,
            goal_id,
            unexpected_problems,
            efficiency_score,
            evaluated_at,
        ))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("check_recovery_procedures: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (id, goal_id, unexpected_problems, efficiency_score, evaluated_at) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("check_recovery_procedures: row error: {e}");
                continue;
            }
        };
        goals.push(AgentGoal {
            id: format!("recovery_{id}"),
            probability_of_success: 0.0,
            title: format!("Improve recovery procedures (goal: {goal_id})"),
            description: format!(
                "Task succeeded but encountered unexpected problems (id={id}, goal_id={goal_id}).\nUnexpected problems: {unexpected_problems}\nEfficiency: {efficiency_score:.2}, evaluated: {evaluated_at}.\nSelf-improvement analysis suggests recovery procedures need to be more robust."
            ),
            status: GoalStatus::Discovered,
            priority: (0.5 + (1.0 - efficiency_score) * 0.4) as f32,
            source: ObjectiveSource::ImprovementTarget,
            improvement_target: Some(ImprovementTarget::RecoveryProcedure),
            expected_value: 1.0,
            risk: 0.3,
            learning_value: 0.8,
            required_capabilities: vec![
                "recovery".to_string(),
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

// ---------------------------------------------------------------------------
// Stale knowledge — existing check using knowledge store (if available)
// ---------------------------------------------------------------------------

pub(super) fn check_stale_knowledge(source: &super::SelfImprovementSource) -> Vec<AgentGoal> {
    let mut goals = Vec::new();

    let Some(knowledge_store) = &source.knowledge_store else {
        return goals;
    };

    let all_items = knowledge_store.get_all();
    let now = chrono::Utc::now();
    for item in all_items {
        let age_secs = (now - item.updated_at).num_seconds();
        let days = age_secs / 86400;
        if days > 30 {
            goals.push(AgentGoal {
                id: format!("stale_knowledge_{}", item.id),
                probability_of_success: 0.0,
                title: format!(
                    "Stale knowledge: '{}' ({} days old)",
                    item.statement[..item.statement.char_indices().take(60).map(|(i, _)| i).next().unwrap_or(60)]
                        .replace(['\n', '\r'], " "),
                    days
                ),
                description: format!(
                    "Knowledge item '{}' (type: {:?}, status: {:?}) has not been updated in {} days.\nSelf-improvement: review and potentially update or remove stale knowledge.",
                    item.statement[..item.statement.char_indices().take(80).map(|(i, _)| i).next().unwrap_or(80)].replace(['\n', '\r'], " "),
                    item.knowledge_type,
                    item.status,
                    days
                ),
                status: GoalStatus::Discovered,
                priority: (0.5 + (days as f64 / 365.0) * 0.3) as f32,
                source: ObjectiveSource::ImprovementTarget,
                improvement_target: None,
                expected_value: 1.0,
                risk: 0.2,
                learning_value: 0.6,
                required_capabilities: vec!["knowledge_review".to_string()],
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
