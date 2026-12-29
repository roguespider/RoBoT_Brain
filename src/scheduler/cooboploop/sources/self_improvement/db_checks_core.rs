//! Self-improvement database checks — core subsystem checks (CoObOpLoop.md §3.5).
//!
//! Covers: reasoning workflows, planning, tool usage, memory retrieval,
//! memory organization, execution reliability.

use crate::scheduler::cooboploop::queue::{AgentGoal, GoalStatus};
use crate::scheduler::cooboploop::sources::{ImprovementTarget, ObjectiveSource};

// ---------------------------------------------------------------------------
// 1. Reasoning workflows — low-efficiency learning updates
// ---------------------------------------------------------------------------

pub(super) fn check_reasoning_workflows(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let sql = "\
        SELECT id, topic, confidence, timestamp \
        FROM learning_updates \
        WHERE confidence < 0.5 \
        ORDER BY confidence ASC, timestamp DESC \
        LIMIT 10";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_reasoning_workflows: prepare failed: {e}");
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
            tracing::debug!("check_reasoning_workflows: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (id, topic, confidence, timestamp) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("check_reasoning_workflows: row error: {e}");
                continue;
            }
        };
        goals.push(AgentGoal {
            id: format!("reasoning_workflow_{id}"),
            probability_of_success: 0.0,
            title: format!("Improve reasoning workflow: {topic}"),
            description: format!(
                "Low-confidence learning update on topic \"{topic}\" (confidence: {confidence:.2}, recorded: {timestamp}).\nSelf-improvement analysis suggests the reasoning workflow used to learn this topic needs refinement."
            ),
            status: GoalStatus::Discovered,
            priority: (0.6 + (0.5 - confidence) * 0.4) as f32,
            source: ObjectiveSource::ImprovementTarget,
            improvement_target: Some(ImprovementTarget::ReasoningWorkflow),
            expected_value: 1.0,
            risk: 0.3,
            learning_value: 0.9,
            required_capabilities: vec![
                "reasoning".to_string(),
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
// 2. Planning — high failure-rate goals in the objective queue
// ---------------------------------------------------------------------------

pub(super) fn check_planning(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    // The live objective queue persists to the `objectives` table
    // (ObjectiveQueue::open / enqueue); the migration-013 `objective_queue`
    // table is vestigial and never written, so read the real table.
    let sql = "\
        SELECT id, title, status, priority, expected_value, last_evaluation \
        FROM objectives \
        WHERE status IN ('Failed', 'Rejected', 'Cancelled') \
           OR expected_value < 0.3 \
        ORDER BY \
            CASE status WHEN 'Failed' THEN 0 WHEN 'Rejected' THEN 1 WHEN 'Cancelled' THEN 2 ELSE 3 END, \
            expected_value ASC, \
            last_evaluation DESC \
        LIMIT 10";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_planning: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let id: String = row.get(0)?;
        let title: String = row.get(1)?;
        let status: String = row.get(2)?;
        let priority: f64 = row.get(3)?;
        let expected_value: f64 = row.get(4)?;
        let last_evaluated: String = row.get(5)?;
        Ok((id, title, status, priority, expected_value, last_evaluated))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("check_planning: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (id, title, status, priority, expected_value, last_evaluated) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("check_planning: row error: {e}");
                continue;
            }
        };
        let priority_boost = if status == "Failed" { 0.2 } else { 0.1 };
        goals.push(AgentGoal {
            id: format!("planning_{id}"),
            probability_of_success: 0.0,
            title: format!("Improve planning: {title}"),
            description: format!(
                "Goal \"{title}\" ended with status={status}, expected_value={expected_value:.2}, last evaluated: {last_evaluated}.\nSelf-improvement analysis suggests the planning approach for this goal needs refinement."
            ),
            status: GoalStatus::Discovered,
            priority: (priority + priority_boost) as f32,
            source: ObjectiveSource::ImprovementTarget,
            improvement_target: Some(ImprovementTarget::Planning),
            expected_value: 1.0,
            risk: 0.3,
            learning_value: 0.8,
            required_capabilities: vec![
                "planning".to_string(),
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
// 3. Tool usage — low-success-rate capabilities (expanded)
// ---------------------------------------------------------------------------

pub(super) fn check_tool_usage(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    // CapabilityRegistry persists (id, name, level, last_assessed,
    // success_rate); success_rate is the tracked success measure, so read the
    // real columns instead of the nonexistent success_count/total_count.
    let sql = "\
        SELECT name, level, CAST(success_rate AS FLOAT) as rate \
        FROM capabilities \
        ORDER BY rate ASC \
        LIMIT 10";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_tool_usage: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let name: String = row.get(0)?;
        let level: String = row.get(1)?;
        let rate: f64 = row.get(2)?;
        Ok((name, level, rate))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("check_tool_usage: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (name, level, rate) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("check_tool_usage: row error: {e}");
                continue;
            }
        };
        if rate < 0.7 {
            goals.push(AgentGoal {
                id: format!("tool_usage_{name}"),
                probability_of_success: 0.0,
                title: format!("Improve tool usage: {name}"),
                description: format!(
                    "Capability \"{name}\" has low success rate ({:.1}%, assessed level: {level}).\nSelf-improvement analysis suggests this tool-related capability needs optimization.",
                    rate * 100.0
                ),
                status: GoalStatus::Discovered,
                priority: (0.6 + (0.7 - rate) * 0.5) as f32,
                source: ObjectiveSource::ImprovementTarget,
                improvement_target: Some(ImprovementTarget::ToolUsage),
                expected_value: 1.0,
                risk: 0.3,
                learning_value: 0.8,
                required_capabilities: vec![
                    "self_improvement".to_string(),
                    "analysis".to_string(),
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

// ---------------------------------------------------------------------------
// 4. Memory retrieval — low-confidence experience records
// ---------------------------------------------------------------------------

pub(super) fn check_memory_retrieval(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let sql = "\
        SELECT id, objective, confidence, recorded_at \
        FROM experience_records \
        WHERE confidence < 0.4 \
        ORDER BY confidence ASC, recorded_at DESC \
        LIMIT 10";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_memory_retrieval: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let objective: String = row.get(1)?;
        let confidence: f64 = row.get(2)?;
        let recorded_at: String = row.get(3)?;
        Ok((id, objective, confidence, recorded_at))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("check_memory_retrieval: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (id, objective, confidence, recorded_at) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("check_memory_retrieval: row error: {e}");
                continue;
            }
        };
        goals.push(AgentGoal {
            id: format!("memory_retrieval_{id}"),
            probability_of_success: 0.0,
            title: format!("Improve memory retrieval: {objective}"),
            description: format!(
                "Experience record (id={id}) for objective \"{objective}\" has low confidence ({confidence:.2}, recorded: {recorded_at}).\nSelf-improvement analysis suggests the memory retrieval or recording process needs improvement."
            ),
            status: GoalStatus::Discovered,
            priority: (0.5 + (0.4 - confidence) * 0.5) as f32,
            source: ObjectiveSource::ImprovementTarget,
            improvement_target: Some(ImprovementTarget::MemoryRetrieval),
            expected_value: 1.0,
            risk: 0.2,
            learning_value: 0.8,
            required_capabilities: vec![
                "memory_manager".to_string(),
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
// 5. Memory organization — orphaned knowledge items (no relations)
// ---------------------------------------------------------------------------

pub(super) fn check_memory_organization(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let sql = "\
        SELECT kn.id, kn.label, kn.kind, kn.confidence, kn.updated_at \
        FROM knowledge_nodes kn \
        WHERE kn.id NOT IN (\
            SELECT source_id FROM knowledge_edges \
            UNION SELECT target_id FROM knowledge_edges\
        ) \
        ORDER BY kn.updated_at ASC \
        LIMIT 10";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_memory_organization: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let id: String = row.get(0)?;
        let label: String = row.get(1)?;
        let kind: String = row.get(2)?;
        let confidence: f64 = row.get(3)?;
        let updated_at: String = row.get(4)?;
        Ok((id, label, kind, confidence, updated_at))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("check_memory_organization: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (id, label, kind, confidence, updated_at) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("check_memory_organization: row error: {e}");
                continue;
            }
        };
        goals.push(AgentGoal {
            id: format!("memory_org_{id}"),
            probability_of_success: 0.0,
            title: format!("Organize orphaned knowledge: {label}"),
            description: format!(
                "Knowledge node (id={id}, kind={kind}, confidence={confidence:.2}) has no relations in the knowledge graph. Last updated: {updated_at}.\nSelf-improvement analysis suggests this knowledge item should be connected or pruned."
            ),
            status: GoalStatus::Discovered,
            priority: (0.4 + confidence * 0.3) as f32,
            source: ObjectiveSource::ImprovementTarget,
            improvement_target: Some(ImprovementTarget::MemoryOrganization),
            expected_value: 1.0,
            risk: 0.1,
            learning_value: 0.6,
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

// ---------------------------------------------------------------------------
// 6. Execution reliability — low-efficiency post-task evaluations
// ---------------------------------------------------------------------------

pub(super) fn check_execution_reliability(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let sql = "\
        SELECT id, goal_id, efficiency_score, capability_limitation, evaluated_at \
        FROM post_task_evaluations \
        WHERE efficiency_score < 0.5 \
          AND efficiency_score > 0.0 \
        ORDER BY efficiency_score ASC, evaluated_at DESC \
        LIMIT 10";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("check_execution_reliability: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let goal_id: String = row.get(1)?;
        let efficiency_score: f64 = row.get(2)?;
        let capability_limitation: String = row.get(3)?;
        let evaluated_at: String = row.get(4)?;
        Ok((
            id,
            goal_id,
            efficiency_score,
            capability_limitation,
            evaluated_at,
        ))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("check_execution_reliability: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (id, goal_id, efficiency_score, capability_limitation, evaluated_at) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("check_execution_reliability: row error: {e}");
                continue;
            }
        };
        let limitation_info = if !capability_limitation.is_empty() {
            format!("Limitation: {capability_limitation}\n")
        } else {
            String::new()
        };
        goals.push(AgentGoal {
            id: format!("execution_reliability_{id}"),
            probability_of_success: 0.0,
            title: format!(
                "Improve execution reliability (efficiency: {efficiency_score:.2})"
            ),
            description: format!(
                "Post-task evaluation (id={id}, goal_id={goal_id}) has low efficiency score ({efficiency_score:.2}, evaluated: {evaluated_at}).\n{limitation_info}Self-improvement analysis suggests the execution process needs optimization."
            ),
            status: GoalStatus::Discovered,
            priority: (0.6 + (0.5 - efficiency_score) * 0.4) as f32,
            source: ObjectiveSource::ImprovementTarget,
            improvement_target: Some(ImprovementTarget::ExecutionReliability),
            expected_value: 1.0,
            risk: 0.4,
            learning_value: 0.9,
            required_capabilities: vec![
                "execution".to_string(),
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
