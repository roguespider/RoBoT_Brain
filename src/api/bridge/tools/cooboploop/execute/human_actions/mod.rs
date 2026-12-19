// src/api/bridge/tools/cooboploop/execute/human_actions/mod.rs
//! Execute implementations for Fix 17 human-interaction tools:
//! approve_action, reject_proposal, review_opportunity, modify_priority,
//! interrupt_execution, set_strategic_status.

use std::sync::{Arc, Mutex};

use crate::api::bridge::tools::ToolOutput;
use crate::scheduler::cooboploop::queue::{GoalStatus, ObjectiveQueue};
use crate::scheduler::cooboploop::strategic::StrategicObjectiveRegistry;

/// Approve a previously proposed action (Deferred->Accepted).
pub async fn execute_approve_action(
    action_id: &str,
    queue: &Arc<Mutex<ObjectiveQueue>>,
) -> ToolOutput {
    // Transition the goal from Deferred to Accepted via the state machine.
    let result = {
        let mut guard = match queue.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        match guard.get(action_id) {
            Some(_) => match guard.transition(action_id, GoalStatus::Accepted) {
                Ok(()) => format!("action_approved: {action_id} transitioned to Accepted"),
                Err(e) => format!("action_approval_failed: {action_id}: {e}"),
            },
            None => format!("action_not_found: goal {action_id} not in queue"),
        }
    };
    ToolOutput::success(serde_json::json!({
        "message": result,
        "action_id": action_id,
        "status": "approved",
    }))
}

/// Reject a proposal (->Cancelled).
pub async fn execute_reject_proposal(
    proposal_id: &str,
    queue: &Arc<Mutex<ObjectiveQueue>>,
) -> ToolOutput {
    // Transition the goal to Cancelled via the state machine.
    let result = {
        let mut guard = match queue.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        match guard.get(proposal_id) {
            Some(_) => {
                // Every non-terminal status now permits Cancelled
                // (Fix 17b: reject -> Cancelled via the state machine).
                match guard.transition(proposal_id, GoalStatus::Cancelled) {
                    Ok(()) => format!("proposal_rejected: {proposal_id} transitioned to Cancelled"),
                    Err(e) => format!("proposal_rejection_failed: {proposal_id}: {e}"),
                }
            }
            None => format!("proposal_not_found: goal {proposal_id} not in queue"),
        }
    };
    ToolOutput::success(serde_json::json!({
        "message": result,
        "proposal_id": proposal_id,
        "status": "rejected",
    }))
}

/// Modify the priority of a specific goal in the queue.
pub async fn execute_modify_priority(
    goal_id: &str,
    new_priority: f32,
    queue: &Arc<Mutex<ObjectiveQueue>>,
) -> ToolOutput {
    let clamped = new_priority.clamp(0.0, 1.0);
    let result = {
        let mut guard = match queue.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        match guard.get(goal_id) {
            Some(mut goal) => {
                goal.priority = clamped;
                match guard.update(goal_id, goal) {
                    Ok(()) => format!("priority_modified: {goal_id}={clamped:.2}"),
                    Err(e) => format!("priority_modification_persist_failed: {goal_id}: {e}"),
                }
            }
            None => format!("goal_not_found: {goal_id} not in queue"),
        }
    };
    ToolOutput::success(serde_json::json!({
        "message": result,
        "goal_id": goal_id,
        "new_priority": clamped,
    }))
}

/// Request interruption of the current execution (Fix 17e).
///
/// Cancels the currently selected goal through the queue state machine and
/// sets the process-wide stop flag so the continuous loop halts between
/// stages instead of starting another cycle.
pub async fn execute_interrupt_execution(
    reason: &str,
    queue: &Arc<Mutex<ObjectiveQueue>>,
    runner: &Arc<Mutex<crate::scheduler::cooboploop::loop_runner_engine::LoopRunner>>,
) -> ToolOutput {
    // Resolve the selected goal id before signalling the stop.
    let selected_id = {
        let guard = match runner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.selected_goal.as_ref().map(|goal| goal.id.clone())
    };
    let mut message = format!("execution_interrupt_requested: {reason}");
    if let Some(goal_id) = selected_id {
        let transition = {
            let mut guard = match queue.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard.transition(&goal_id, GoalStatus::Cancelled)
        };
        match transition {
            Ok(()) => {
                message = format!("execution_interrupted: goal {goal_id} cancelled ({reason})");
                tracing::info!(goal_id = %goal_id, reason = %reason, "Interrupt cancelled selected goal");
            }
            Err(e) => {
                message = format!(
                    "execution_interrupt_requested: {reason} (cancel {goal_id} failed: {e})"
                );
                tracing::warn!(goal_id = %goal_id, error = %e, "Interrupt cancel transition rejected");
            }
        }
    }
    // Set the process-wide stop flag to interrupt the loop between stages.
    crate::scheduler::cooboploop::loop_runner_engine::loop_stop_flag()
        .store(true, std::sync::atomic::Ordering::SeqCst);
    ToolOutput::success(serde_json::json!({
        "message": message,
        "reason": reason,
        "status": "interrupted",
    }))
}

/// Set the status of a strategic objective (pause/resume/etc.).
pub async fn execute_set_strategic_status(
    objective_id: &str,
    new_status: &str,
    registry: &Arc<Mutex<StrategicObjectiveRegistry>>,
) -> ToolOutput {
    let result = {
        let mut guard = match registry.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        match guard.get(objective_id) {
            Ok(Some(mut objective)) => {
                objective.status = new_status.to_string();
                objective.updated_at = chrono::Utc::now();
                match guard.add(objective) {
                    Ok(()) => format!("strategic_status_changed: {objective_id}={new_status}"),
                    Err(e) => format!("strategic_status_persist_failed: {objective_id}: {e}"),
                }
            }
            Ok(None) | Err(_) => {
                format!("strategic_objective_not_found: {objective_id}")
            }
        }
    };
    ToolOutput::success(serde_json::json!({
        "message": result,
        "objective_id": objective_id,
        "new_status": new_status,
    }))
}
