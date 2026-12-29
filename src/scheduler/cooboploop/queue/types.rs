//! Objective queue type definitions — `GoalStatus`, `AgentGoal`,
//! `ExecutionRecord`, and the `ObjectiveQueue` struct.
//!
//! Split out of the original `queue.rs` (LARGE_FILE_REFACTOR.md), following
//! the `cognitive_cycle/` and `loop_runner/` directory-module convention:
//! type definitions live here; the A.1 transition logic lives in
//! `state_machine`, SQLite persistence in `persistence`, and the read
//! accessors in `access`. All types are re-exported from `queue/mod.rs`
//! so existing import paths keep working.

use crate::scheduler::cooboploop::sources::{ImprovementTarget, ObjectiveSource};

/// Status of a goal in the queue.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum GoalStatus {
    /// Goal discovered but not yet evaluated.
    Discovered,

    /// Goal is being evaluated.
    Evaluating,

    /// Goal accepted and queued for execution.
    Accepted,

    /// Goal queued for execution.
    Queued,

    /// Goal blocked by dependencies.
    Blocked,

    /// Goal deferred to later.
    Deferred,

    /// Goal is actively being executed.
    Active,

    /// Goal is being verified.
    Verifying,

    /// Goal completed successfully.
    Completed,

    /// Goal failed.
    Failed,

    /// Goal cancelled.
    Cancelled,

    /// Goal rejected.
    Rejected,

    /// Goal archived.
    Archived,
}

/// Agent goal definition.
#[derive(Debug, Clone)]
pub struct AgentGoal {
    /// Unique identifier.
    pub id: String,

    /// Title of the goal.
    pub title: String,

    /// Description of the goal.
    pub description: String,

    /// Current status.
    pub status: GoalStatus,

    /// Priority score (0.0-1.0).
    pub priority: f32,

    /// Source of the goal.
    pub source: ObjectiveSource,

    /// Self-improvement area this goal targets (CoObOpLoop.md §3.5).
    /// None for goals whose source is not a self-improvement area.
    pub improvement_target: Option<ImprovementTarget>,

    /// Expected value.
    pub expected_value: f32,

    /// Risk level (0.0-1.0).
    pub risk: f32,

    /// Learning value.
    pub learning_value: f32,

    /// Probability of successful completion (§3.2 SHOULD-list, doc L88-100):
    /// for opportunity-derived goals, computed from the intake risk assessment
    /// and capability readiness; 0.0 for goals whose source does not assess it.
    pub probability_of_success: f32,

    /// Required capabilities.
    pub required_capabilities: Vec<String>,

    /// Dependencies (goal IDs).
    pub dependencies: Vec<String>,

    /// Deadline (optional).
    pub deadline: Option<chrono::DateTime<chrono::Utc>>,

    /// Execution history.
    pub execution_history: Vec<ExecutionRecord>,

    /// Completion state.
    pub completion_state: Option<String>,

    /// Creation timestamp (§4 — persistent queue requirement).
    pub creation_timestamp: Option<chrono::DateTime<chrono::Utc>>,

    /// Last evaluation timestamp (§4 — persistent queue requirement).
    pub last_evaluation: Option<chrono::DateTime<chrono::Utc>>,

    /// Estimated cost (§4 — objective queue requirement).
    pub estimated_cost: Option<f32>,

    /// Resource requirements (§4 — objective queue requirement).
    pub resource_requirements: Vec<String>,
}

impl Default for AgentGoal {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            description: String::new(),
            status: GoalStatus::Discovered,
            priority: 0.0,
            source: ObjectiveSource::SystemTrigger,
            improvement_target: None,
            expected_value: 0.0,
            risk: 0.5,
            learning_value: 0.0,
            probability_of_success: 0.0,
            required_capabilities: Vec::new(),
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: None,
            last_evaluation: None,
            estimated_cost: None,
            resource_requirements: Vec::new(),
        }
    }
}

/// Record of a status transition.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ExecutionRecord {
    /// Timestamp of the transition.
    pub timestamp: chrono::DateTime<chrono::Utc>,

    /// Previous status.
    pub from_status: GoalStatus,

    /// New status.
    pub to_status: GoalStatus,
}

/// Objective queue.
pub struct ObjectiveQueue {
    /// Goals in the queue.
    pub goals: std::collections::HashMap<String, AgentGoal>,
    /// SQLite database connection (for durable persistence).
    pub db: Option<rusqlite::Connection>,
    /// Count of real terminal task transitions (Completed or Failed) routed
    /// through `transition()` — the single state-machine choke point shared
    /// by the loop path (verify) and the MCP path (update_goal_status).
    /// (doc §21: task completion is distinct from cognitive completion.)
    pub terminal_transition_count: u32,
}

impl Default for ObjectiveQueue {
    fn default() -> Self {
        Self::new()
    }
}
