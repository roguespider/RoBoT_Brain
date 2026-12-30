//! Helper functions for objective source providers.
//!
//! Shared utilities: database path resolution, SQL query functions
//! for active objectives, inspection issues, pending conversations,
//! and knowledge corrections.

use super::super::queue::{AgentGoal, GoalStatus};
use crate::deployment::paths::MAIN_DB_FILE_NAME;
use crate::knowledge::types::KnowledgeStatus;
use std::path::PathBuf;
use std::sync::Arc;

/// Resolve the database path from multiple sources, in priority order:
/// 1. `ROBOT_BRAIN_DB` environment variable
/// 2. Default: `{exe_dir}/{MAIN_DB_FILE_NAME}` (same path as SqliteDatabase)
pub fn resolve_db_path() -> PathBuf {
    // Priority 1: explicit environment variable
    if let Ok(env_path) = std::env::var("ROBOT_BRAIN_DB") {
        return PathBuf::from(env_path);
    }

    // Priority 2: derive from executable directory (matches SqliteDatabase::initialize)
    if let Ok(exe_path) = std::env::current_exe()
        && let Some(parent) = exe_path.parent()
    {
        return parent.join(MAIN_DB_FILE_NAME);
    }

    // Priority 3: working directory fallback
    PathBuf::from(MAIN_DB_FILE_NAME)
}

/// Query active strategic objectives from the database.
/// Returns AgentGoals for objectives with status 'active', 'awaiting_approval', or 'needs_human_input'.
pub fn query_active_objectives(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let sql = "SELECT id, name, category, status, priority \
               FROM strategic_objectives \
               WHERE status IN ('active', 'awaiting_approval', 'needs_human_input') \
               ORDER BY priority DESC, id LIMIT 50";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("query_active_objectives: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let id: String = row.get(0)?;
        let name: String = row.get(1)?;
        let category: String = row.get(2)?;
        let status: String = row.get(3)?;
        let priority: f32 = row.get(4)?;
        Ok((id, name, category, status, priority))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("query_active_objectives: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (id, name, category, status, priority) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("query_active_objectives: row error: {e}");
                continue;
            }
        };
        let origin_label = match status.as_str() {
            "awaiting_approval" => "Human objective awaiting approval",
            "needs_human_input" => "Human objective needs input",
            _ => "Active human strategic objective",
        };
        goals.push(AgentGoal {
            id: id.clone(),
            title: format!("Strategic goal: {}", name),
            description: format!(
                "{} [{}]: {} (priority: {:.2})",
                origin_label, category, name, priority
            ),
            status: GoalStatus::Discovered,
            priority: priority.max(0.8),
            source: super::ObjectiveSource::HumanOrigin,
            expected_value: 1.0,
            risk: 0.2,
            learning_value: 0.0,
            required_capabilities: vec!["planning".to_string(), "execution".to_string()],
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: Some(chrono::Utc::now()),
            last_evaluation: None,
            ..Default::default()
        });
    }
    goals
}

/// Query inspection issues with high/medium severity.
/// Per CoObOpLoop.md §3.1 — maintenance requests from system inspection.
pub fn query_inspection_issues(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let sql = "SELECT id, target, severity, description, recommended_action, detected_at \
               FROM inspection_issues \
               WHERE severity IN ('high', 'medium') \
               ORDER BY \
                   CASE severity WHEN 'high' THEN 0 WHEN 'medium' THEN 1 END, \
                   detected_at DESC \
               LIMIT 50";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("query_inspection_issues: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let target: String = row.get(1)?;
        let severity: String = row.get(2)?;
        let description: String = row.get(3)?;
        let recommended_action: String = row.get(4)?;
        let detected_at: String = row.get(5)?;
        Ok((
            id,
            target,
            severity,
            description,
            recommended_action,
            detected_at,
        ))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("query_inspection_issues: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (id, target, severity, description, recommended_action, detected_at) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("query_inspection_issues: row error: {e}");
                continue;
            }
        };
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
            id: format!("inspection_{}", id),
            title: format!("Inspection issue: {}", target),
            description: format!(
                "{} maintenance request [{}]: {}\nRecommended: {}\nDetected: {}",
                severity, target, description, recommended_action, detected_at
            ),
            status: GoalStatus::Discovered,
            priority,
            source: super::ObjectiveSource::HumanOrigin,
            expected_value: 1.0,
            risk,
            learning_value: 0.1,
            required_capabilities: vec!["inspection_handler".to_string()],
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: Some(chrono::Utc::now()),
            last_evaluation: None,
            ..Default::default()
        });
    }
    goals
}

/// Query pending conversation records for user requests and instructions.
/// Queries the 'conversation' table (not 'conversations') which is the actual schema.
pub fn query_pending_conversations(conn: &rusqlite::Connection) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    let sql = "SELECT id, session_id, user_message, assistant_message, timestamp \
               FROM conversation \
               ORDER BY timestamp DESC LIMIT 20";
    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("query_pending_conversations: prepare failed: {e}");
            return goals;
        }
    };
    let rows = match stmt.query_map([], |row| {
        let conv_id: String = row.get(0)?;
        let session_id: String = row.get(1)?;
        let user_message: String = row.get(2)?;
        let assistant_message: String = row.get(3)?;
        let timestamp: String = row.get(4)?;
        Ok((
            conv_id,
            session_id,
            user_message,
            assistant_message,
            timestamp,
        ))
    }) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("query_pending_conversations: query_map failed: {e}");
            return goals;
        }
    };
    for row in rows {
        let (conv_id, session_id, user_message, assistant_message, timestamp) = match row {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("query_pending_conversations: row error: {e}");
                continue;
            }
        };
        goals.push(AgentGoal {
            id: format!("conv_{}", conv_id),
            title: format!("Pending conversation: {}", conv_id),
            description: format!(
                "User conversation [{}] (session: {})\nUser: {}\nAssistant: {}\nTime: {}",
                conv_id, session_id, user_message, assistant_message, timestamp
            ),
            status: GoalStatus::Discovered,
            priority: 0.8,
            source: super::ObjectiveSource::HumanOrigin,
            expected_value: 1.0,
            risk: 0.2,
            learning_value: 0.1,
            required_capabilities: vec!["conversation_handler".to_string()],
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: Some(chrono::Utc::now()),
            last_evaluation: None,
            ..Default::default()
        });
    }
    goals
}

/// Query knowledge store for items needing human review/correction.
/// Per CoObOpLoop.md §3.1 — corrections from human feedback.
pub fn query_knowledge_corrections(
    kstore: &Arc<crate::knowledge::store::KnowledgeStore>,
) -> Vec<AgentGoal> {
    let mut goals = Vec::new();
    // Access knowledge items that need human review
    let items = kstore.get_all();
    for item in items {
        // Look for knowledge items with non-default status (Validating, Suspended, etc.)
        // or items with contradicting evidence suggesting human correction is needed
        let needs_review =
            item.status != KnowledgeStatus::Active || !item.contradicting_evidence.is_empty();
        if needs_review {
            let id_str = item.id.to_string();
            let stmt = &item.statement;
            goals.push(AgentGoal {
                id: format!("knowledge_{}", id_str),
                title: format!("Knowledge needs review: {}", stmt),
                description: format!(
                    "Knowledge item [{}] [{:?}] needs human attention: {} (status: {:?}, contradicting_evidence: {})",
                    id_str,
                    item.knowledge_type,
                    stmt,
                    item.status,
                    item.contradicting_evidence.len()
                ),
                status: GoalStatus::Discovered,
                priority: 0.85,
                source: super::ObjectiveSource::HumanOrigin,
                expected_value: 1.0,
                risk: 0.1,
                learning_value: 0.3,
                required_capabilities: vec!["knowledge_manager".to_string()],
                dependencies: Vec::new(),
                deadline: None,
                execution_history: Vec::new(),
                completion_state: None,
                creation_timestamp: Some(chrono::Utc::now()),
                last_evaluation: None,
                ..Default::default()
            });
        }
    }
    goals
}
