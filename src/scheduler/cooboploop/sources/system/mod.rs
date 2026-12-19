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
    /// Optional reference to knowledge store.
    pub knowledge_store: Option<Arc<crate::knowledge::store::KnowledgeStore>>,
    /// Optional reference to world model.
    pub world_model: Option<Arc<crate::knowledge::world_model::store::WorldModel>>,
}

impl SystemGeneratedSource {
    pub fn new() -> Self {
        Self {
            knowledge_store: None,
            world_model: None,
        }
    }
}

impl super::ObjectiveSourceProvider for SystemGeneratedSource {
    fn source_type(&self) -> ObjectiveSource {
        ObjectiveSource::SystemTrigger
    }

    fn discover(&self) -> Vec<AgentGoal> {
        checks::discover()
    }

    fn name(&self) -> &str {
        "system"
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
