//! Human input source provider (§3.1).
//!
//! Discovers objectives from user requests, instructions, corrections,
//! projects, maintenance requests, and strategic goals.

use super::super::queue::{AgentGoal, GoalStatus};
use super::helpers::{
    query_active_objectives, query_inspection_issues, query_knowledge_corrections,
    query_pending_conversations, resolve_db_path,
};
use super::types::{HumanOrigin, ObjectiveSource};
use std::sync::Arc;

/// Human input source provider.
#[derive(Default)]
pub struct HumanInputSource {
    /// Optional reference to knowledge store for discovering objectives from existing data.
    pub knowledge_store: Option<Arc<crate::knowledge::store::KnowledgeStore>>,
}

impl HumanInputSource {
    pub fn new() -> Self {
        Self {
            knowledge_store: None,
        }
    }
}

impl super::ObjectiveSourceProvider for HumanInputSource {
    fn source_type(&self) -> ObjectiveSource {
        ObjectiveSource::HumanOrigin
    }

    fn discover(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<AgentGoal>> + Send + '_>> {
        // Discover human objectives per CoObOpLoop.md §3.1:
        // - user requests (via conversation records)
        // - instructions (via conversation records)
        // - corrections (via knowledge_store updates)
        // - projects (via strategic_objectives)
        // - maintenance requests (via inspection_issues)
        // - strategic goals (via strategic_objectives)
        // Human objectives receive appropriate priority (0.7-0.9) per system policy.
        Box::pin(async move {
            let mut goals = Vec::new();
            let db_path = resolve_db_path();

            // Query 1: Active strategic objectives (projects, strategic goals)
            let conn_opt = rusqlite::Connection::open(&db_path);
            match conn_opt {
                Ok(conn) => {
                    // Query active/awaiting strategic objectives (§3.1 — strategic goals, projects)
                    let objectives = query_active_objectives(&conn);
                    goals.extend(objectives);

                    // Query high/medium inspection issues (§3.1 — maintenance requests)
                    let issues = query_inspection_issues(&conn);
                    goals.extend(issues);

                    // Query conversation records for pending human inputs (§3.1 — user requests, instructions)
                    let conversations = query_pending_conversations(&conn);
                    goals.extend(conversations);
                }
                Err(open_err) => {
                    tracing::debug!(
                        "HumanInputSource: DB open failed at '{}': {open_err}",
                        db_path.display()
                    );
                }
            }

            // Query 2: Knowledge store corrections/updates (if provided)
            // §3.1 — corrections from human feedback on existing knowledge
            if let Some(kstore) = &self.knowledge_store {
                let corrections = query_knowledge_corrections(kstore);
                goals.extend(corrections);
            }

            goals
        })
    }

    fn name(&self) -> &str {
        "human_input"
    }

    /// Retain the shared knowledge store so discover() can surface knowledge
    /// items needing human review/correction (§3.1 — corrections). The
    /// capability registry and objective queue are signature-conformant
    /// parameters this provider holds no state for; they are logged so the
    /// injection stays observable.
    fn inject_shared_refs(
        &mut self,
        capability_registry: Option<
            Arc<std::sync::Mutex<crate::scheduler::cooboploop::capability::CapabilityRegistry>>,
        >,
        knowledge_store: Option<Arc<crate::knowledge::store::KnowledgeStore>>,
        objective_queue: Option<
            Arc<std::sync::Mutex<crate::scheduler::cooboploop::queue::ObjectiveQueue>>,
        >,
    ) {
        tracing::trace!(
            capability_registry_shared = capability_registry.is_some(),
            objective_queue_shared = objective_queue.is_some(),
            knowledge_store_shared = knowledge_store.is_some(),
            "HumanInputSource: shared-reference injection observed; knowledge store retained"
        );
        self.knowledge_store = knowledge_store;
    }
}

impl HumanInputSource {
    pub fn sample_goal(detail: HumanOrigin, title: &str) -> AgentGoal {
        AgentGoal {
            id: uuid::Uuid::new_v4().to_string(),
            title: title.to_string(),
            description: format!("Human goal: {:?}", detail),
            status: GoalStatus::Discovered,
            priority: 0.5,
            source: ObjectiveSource::HumanOrigin,
            expected_value: 1.0,
            risk: 0.3,
            learning_value: 0.0,
            required_capabilities: Vec::new(),
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: Some(chrono::Utc::now()),
            last_evaluation: None,
            ..Default::default()
        }
    }
}
