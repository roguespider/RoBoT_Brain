//! PlanningState — the planner's continuously updated state.
//!
//! Per Architecture v0.0.2 (Planning chapter, "Planner State"):
//! `{ active_goals, active_tasks, task_graph, constraints, assumptions, risks,
//! priorities, selected_tools, selected_agents, checkpoints, progress }` —
//! "This state is continuously updated and shared with the Execution Engine."
//!
//! Persistence: [`crate::database::repositories::upsert_planning_state`] writes
//! the serialized state to the `planning_state` table (migration 35) on every
//! plan lifecycle mutation; [`crate::database::repositories::load_planning_state`]
//! restores it at startup so long-running objectives survive across sessions.

use serde::{Deserialize, Serialize};

use crate::execution::graph::{ActionGraphNode, ExecutionGraph};
use crate::planning::Goal;
use crate::planning::engine::types::{Plan, PlanStep};

/// A durable checkpoint of a plan, saved on the live plan-execution path
/// (`Planner::start_plan`) and restored at startup from the `planning_state`
/// table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanCheckpoint {
    /// The plan this checkpoint belongs to.
    pub plan_id: String,
    /// Full plan snapshot at checkpoint time.
    pub plan: Plan,
    /// Index of the first not-yet-completed step at checkpoint time.
    pub step_index: usize,
    /// Checkpoint timestamp (epoch seconds).
    pub timestamp: i64,
}

/// The planner state defined by the spec (Planning chapter, "Planner State").
///
/// Field-for-field mapping to the spec list:
/// - `active_goals` / `active_tasks` / `task_graph` / `priorities` /
///   `selected_tools` / `progress`: derived by
///   [`crate::planning::engine::Planner`]'s lifecycle refresh from the live
///   in-memory plans on every mutation.
/// - `checkpoints`: durable [`PlanCheckpoint`] log saved by `start_plan`.
/// - `constraints` / `assumptions` / `risks` / `selected_agents`: spec-defined
///   state slots retained for schema completeness; they round-trip through
///   persistence and stay empty until a producer subsystem exists.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlanningState {
    /// Goals the planner is actively tracking (spec: active_goals).
    pub active_goals: Vec<Goal>,
    /// Plan steps of in-flight plans (spec: active_tasks).
    pub active_tasks: Vec<PlanStep>,
    /// Action dependency graph shared with the Execution Engine (spec:
    /// task_graph). Reuses [`ExecutionGraph`] — no duplicate graph type.
    pub task_graph: ExecutionGraph,
    /// Planning constraints in effect (spec: constraints).
    pub constraints: Vec<String>,
    /// Assumptions the plans rely on (spec: assumptions).
    pub assumptions: Vec<String>,
    /// Known risks (spec: risks).
    pub risks: Vec<String>,
    /// Priority ordering of active goals as "goal_id:priority" (spec:
    /// priorities).
    pub priorities: Vec<String>,
    /// Tool actions selected for plan steps (spec: selected_tools).
    pub selected_tools: Vec<String>,
    /// Agents selected for execution (spec: selected_agents).
    pub selected_agents: Vec<String>,
    /// Durable plan checkpoints (spec: checkpoints).
    pub checkpoints: Vec<PlanCheckpoint>,
    /// Completion fraction across in-flight plan steps (spec: progress).
    pub progress: f32,
}

impl PlanningState {
    /// Rebuild the derived views (active_goals, active_tasks, task_graph,
    /// selected_tools, priorities, progress) from the live in-memory plan
    /// snapshots. Completed/cancelled plans contribute goals and tool actions
    /// but not active tasks; only in-flight plans (Pending/InProgress)
    /// contribute active tasks and drive `progress`.
    ///
    /// Live caller: `Planner::refresh_planning_state` in
    /// `src/planning/engine/planner/mod.rs` (every lifecycle mutation).
    pub fn refresh_derived_views(&mut self, plans: &std::collections::HashMap<String, Plan>) {
        use crate::planning::engine::types::{PlanStatus, StepStatus};

        let mut active_goals = Vec::new();
        let mut active_tasks = Vec::new();
        let mut task_graph = ExecutionGraph::new();
        let mut selected_tools: Vec<String> = Vec::new();
        let mut priorities = Vec::new();
        let mut total_steps = 0usize;
        let mut completed_steps = 0usize;

        for plan in plans.values() {
            let mut goal = Goal::new(plan.id.clone(), plan.goal.clone());
            goal.confidence = plan.confidence;
            goal.status = format!("{:?}", plan.status);
            goal.completed = plan.status == PlanStatus::Completed;
            active_goals.push(goal.clone());
            priorities.push(format!("{}:{}", goal.id, goal.priority));

            let in_flight = matches!(plan.status, PlanStatus::Pending | PlanStatus::InProgress);
            if !in_flight {
                continue;
            }
            for step in &plan.steps {
                total_steps += 1;
                if step.status == StepStatus::Completed {
                    completed_steps += 1;
                }
                let mut node = ActionGraphNode::new(&step.id, &step.action);
                for dependency in &step.dependencies {
                    node.add_dependency(dependency);
                }
                if step.status == StepStatus::Completed {
                    node.complete();
                }
                task_graph.add_node(node);
                active_tasks.push(step.clone());
                if !selected_tools.contains(&step.action) {
                    selected_tools.push(step.action.clone());
                }
            }
        }

        self.active_goals = active_goals;
        self.active_tasks = active_tasks;
        self.task_graph = task_graph;
        self.selected_tools = selected_tools;
        self.priorities = priorities;
        self.progress = if total_steps == 0 {
            0.0
        } else {
            completed_steps as f32 / total_steps as f32
        };
    }
}
