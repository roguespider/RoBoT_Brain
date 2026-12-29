//! System-generated source provider (§3.3).
//!
//! Monitors for unresolved errors, failed tests, detected bugs, degraded performance,
//! memory inconsistencies, hardware problems, software dependency problems, stale components,
//! missing documentation, security issues, reliability issues, incomplete implementations,
//! failed experiments.
//!
//! Per CoObOpLoop.md §3.3, system objectives are triggered by:
//! - unresolved error, failed test, detected bug, degraded performance,
//! - memory inconsistency, hardware problem, software dependency problem,
//! - stale component, missing documentation, security/reliability issue,
//! - incomplete implementation, failed previous experiment.

pub mod checks;
pub mod db_checks;
pub mod file_checks;
pub mod helpers;

use super::super::queue::{AgentGoal, GoalStatus};
use super::types::{ObjectiveSource, SystemTrigger};
use std::sync::Arc;

/// System-generated source provider.
#[derive(Default)]
pub struct SystemGeneratedSource {
    /// Shared knowledge store reference used for memory-inconsistency
    /// detection (CoObOpLoop.md §3.3): Contradicts relations recorded via
    /// the add_knowledge_relation tool surface as SystemTrigger objectives.
    pub knowledge_store: Option<Arc<crate::knowledge::store::KnowledgeStore>>,
}

impl SystemGeneratedSource {
    pub fn new() -> Self {
        Self {
            knowledge_store: None,
        }
    }
}

impl super::ObjectiveSourceProvider for SystemGeneratedSource {
    fn source_type(&self) -> ObjectiveSource {
        ObjectiveSource::SystemTrigger
    }

    fn discover(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<AgentGoal>> + Send + '_>> {
        Box::pin(async move { checks::discover(self.knowledge_store.as_deref()) })
    }

    fn name(&self) -> &str {
        "system"
    }

    /// Retain the shared knowledge store so discover() can detect memory
    /// inconsistencies (Contradicts relations, §3.3). The capability registry
    /// and objective queue are signature-conformant parameters this provider
    /// holds no state for; they are logged so the injection stays observable.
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
            "SystemGeneratedSource: shared-reference injection observed; knowledge store retained"
        );
        self.knowledge_store = knowledge_store;
    }
}

impl SystemGeneratedSource {
    pub fn sample_goal(detail: SystemTrigger, title: &str) -> AgentGoal {
        AgentGoal {
            id: uuid::Uuid::new_v4().to_string(),
            title: title.to_string(),
            description: format!("System goal: {:?}", detail),
            status: GoalStatus::Discovered,
            priority: 0.5,
            source: ObjectiveSource::SystemTrigger,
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
