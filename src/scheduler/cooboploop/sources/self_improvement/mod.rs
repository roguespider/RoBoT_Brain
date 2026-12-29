//! Self-improvement source provider (CoObOpLoop.md §3.5).
//!
//! Assesses 13 self-improvement targets by querying the database and file
//! system for signals: reasoning workflows, planning, tool usage, memory
//! retrieval, memory organization, execution reliability, testing, hardware
//! utilization, inference performance, software architecture, resource
//! utilization, error detection, recovery procedures.

pub mod db_checks_core;
pub mod db_checks_sys;
pub mod file_checks;

use super::super::queue::{AgentGoal, GoalStatus};
use super::helpers::resolve_db_path;
use super::types::{ImprovementTarget, ObjectiveSource};
use std::sync::Arc;

/// Self-improvement source provider (CoObOpLoop.md §3.5).
#[derive(Default)]
pub struct SelfImprovementSource {
    /// Optional reference to knowledge store for detecting outdated knowledge.
    pub knowledge_store: Option<Arc<crate::knowledge::store::KnowledgeStore>>,
}

impl SelfImprovementSource {
    /// Create a new SelfImprovementSource with empty store references.
    pub fn new() -> Self {
        Self {
            knowledge_store: None,
        }
    }

    /// Inject a reference to the knowledge store for enhanced discovery.
    pub fn with_knowledge_store(
        mut self,
        knowledge_store: Arc<crate::knowledge::store::KnowledgeStore>,
    ) -> Self {
        self.knowledge_store = Some(knowledge_store);
        self
    }
}

impl super::ObjectiveSourceProvider for SelfImprovementSource {
    fn source_type(&self) -> ObjectiveSource {
        ObjectiveSource::ImprovementTarget
    }

    fn discover(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<AgentGoal>> + Send + '_>> {
        Box::pin(async move {
            let mut goals = Vec::new();

            let db_path = resolve_db_path();
            let conn_guard = match rusqlite::Connection::open(&db_path) {
                Ok(conn) => Some(conn),
                Err(e) => {
                    tracing::debug!(
                        "self_improvement: cannot open database at {}: {e}",
                        db_path.display()
                    );
                    None
                }
            };

            if let Some(ref conn) = conn_guard {
                goals.extend(db_checks_core::check_reasoning_workflows(conn));
                goals.extend(db_checks_core::check_planning(conn));
                goals.extend(db_checks_core::check_tool_usage(conn));
                goals.extend(db_checks_core::check_memory_retrieval(conn));
                goals.extend(db_checks_core::check_memory_organization(conn));
                goals.extend(db_checks_core::check_execution_reliability(conn));
                goals.extend(db_checks_sys::check_hardware_utilization(conn));
                goals.extend(db_checks_sys::check_inference_performance(conn));
                goals.extend(db_checks_sys::check_resource_utilization(conn));
                goals.extend(db_checks_sys::check_error_detection(conn));
                goals.extend(db_checks_sys::check_recovery_procedures(conn));
            }

            goals.extend(file_checks::check_testing());
            goals.extend(file_checks::check_software_architecture());
            goals.extend(db_checks_sys::check_stale_knowledge(self));

            goals
        })
    }

    fn name(&self) -> &str {
        "self_improvement"
    }

    /// Retain the shared knowledge store so check_stale_knowledge can detect
    /// outdated knowledge (§3.5). The capability registry and objective queue
    /// are signature-conformant parameters this provider holds no state for;
    /// they are logged so the injection stays observable.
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
            "SelfImprovementSource: shared-reference injection observed; knowledge store retained"
        );
        self.knowledge_store = knowledge_store;
    }
}

impl SelfImprovementSource {
    /// Create a sample goal for a given improvement target detail.
    pub fn sample_goal(detail: ImprovementTarget, title: &str) -> AgentGoal {
        AgentGoal {
            id: uuid::Uuid::new_v4().to_string(),
            probability_of_success: 0.0,
            title: title.to_string(),
            description: format!("Improvement goal: {:?}", detail),
            status: GoalStatus::Discovered,
            priority: 0.5,
            source: ObjectiveSource::ImprovementTarget,
            improvement_target: Some(detail),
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
            estimated_cost: None,
            resource_requirements: Vec::new(),
        }
    }
}
