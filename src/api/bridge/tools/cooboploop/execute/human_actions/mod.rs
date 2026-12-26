// src/api/bridge/tools/cooboploop/execute/human_actions/mod.rs
//! Execute implementations for Fix 17 human-interaction tools:
//! approve_action, reject_proposal, review_opportunity, modify_priority,
//! interrupt_execution, set_strategic_status, provide_knowledge.
//!
//! G11 (doc §16 L621): every tool routes its HumanAction through the shared
//! HumanActionHandler (Arc<Mutex<>>) owned by the MCP handler struct, so the
//! audit log accumulates real history and get_loop_status reports it.

use std::sync::{Arc, Mutex};

use crate::api::bridge::tools::ToolOutput;
use crate::scheduler::cooboploop::human::{HumanAction, HumanActionHandler};
use crate::scheduler::cooboploop::queue::{GoalStatus, ObjectiveQueue};
use crate::scheduler::cooboploop::strategic::StrategicObjectiveRegistry;

/// Approve a previously proposed action (Deferred->Accepted).
pub async fn execute_approve_action(
    action_id: &str,
    queue: &Arc<Mutex<ObjectiveQueue>>,
    human_handler: &Arc<Mutex<HumanActionHandler>>,
) -> ToolOutput {
    // G11: record the action in the shared audit log (format-only dispatch
    // arm; the queue state machine below remains the source of truth).
    let dispatch_result = {
        let mut handler = match human_handler.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        handler.dispatch(
            HumanAction::ApproveAction {
                action_id: action_id.to_string(),
            },
            "human",
            None,
            None,
        )
    };
    tracing::debug!(
        dispatch_result = %dispatch_result,
        "approve_action recorded in shared human action handler"
    );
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
    human_handler: &Arc<Mutex<HumanActionHandler>>,
) -> ToolOutput {
    // G11: record the action in the shared audit log.
    let dispatch_result = {
        let mut handler = match human_handler.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        handler.dispatch(
            HumanAction::RejectProposal {
                proposal_id: proposal_id.to_string(),
            },
            "human",
            None,
            None,
        )
    };
    tracing::debug!(
        dispatch_result = %dispatch_result,
        "reject_proposal recorded in shared human action handler"
    );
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
    human_handler: &Arc<Mutex<HumanActionHandler>>,
) -> ToolOutput {
    let clamped = new_priority.clamp(0.0, 1.0);
    let result = {
        let mut guard = match queue.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        // G11: record the action in the shared audit log with the real queue
        // attached (the dispatch arm applies the same clamped priority).
        let dispatch_result = {
            let mut handler = match human_handler.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            handler.dispatch(
                HumanAction::ModifyPriority {
                    goal_id: goal_id.to_string(),
                    new_priority: clamped,
                },
                "human",
                Some(&mut guard),
                None,
            )
        };
        tracing::debug!(
            dispatch_result = %dispatch_result,
            "modify_priority recorded in shared human action handler"
        );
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
    human_handler: &Arc<Mutex<HumanActionHandler>>,
) -> ToolOutput {
    // G11: record the interruption request in the shared audit log.
    let dispatch_result = {
        let mut handler = match human_handler.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        handler.dispatch(
            HumanAction::InterruptExecution {
                reason: reason.to_string(),
            },
            "human",
            None,
            None,
        )
    };
    tracing::debug!(
        dispatch_result = %dispatch_result,
        "interrupt_execution recorded in shared human action handler"
    );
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
    human_handler: &Arc<Mutex<HumanActionHandler>>,
    loop_runner: &Arc<Mutex<crate::scheduler::cooboploop::loop_runner_engine::LoopRunner>>,
) -> ToolOutput {
    let result = {
        let mut guard = match registry.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        // G11: record the action in the shared audit log with the real
        // strategic registry attached (the dispatch arm applies the same
        // status change idempotently via INSERT OR REPLACE).
        let dispatch_result = {
            let mut handler = match human_handler.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            handler.dispatch(
                HumanAction::AlterStrategicGoal {
                    objective_id: objective_id.to_string(),
                    new_status: new_status.to_string(),
                },
                "human",
                None,
                Some(&mut guard),
            )
        };
        tracing::debug!(
            dispatch_result = %dispatch_result,
            "set_strategic_status recorded in shared human action handler"
        );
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
    // §18.3 / dual-store consistency: the human status change also drives the
    // learning engine's objective lifecycle (complete/suspend) and is recorded
    // as a strategic update so it flows through the pending-update pipeline
    // that wire_strategic_learning applies each cycle.
    {
        let mut runner = match loop_runner.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        match new_status.trim().to_ascii_lowercase().as_str() {
            "completed" | "complete" | "done" => runner.complete_strategic_objective(objective_id),
            "suspended" | "suspend" | "paused" | "pause" => {
                runner.suspend_strategic_objective(objective_id);
            }
            other => {
                tracing::debug!(
                    "Strategic status '{other}' recorded as update only (no engine lifecycle change)"
                );
            }
        }
        runner.create_strategic_update(
            &format!("human_status_{}", uuid::Uuid::new_v4()),
            objective_id,
            "set_status",
            objective_id,
            &format!("human set strategic status to {new_status}"),
        );
    }
    ToolOutput::success(serde_json::json!({
        "message": result,
        "objective_id": objective_id,
        "new_status": new_status,
    }))
}

/// Submit human-provided knowledge to the system (G12 / doc §16 L619
/// "provide knowledge").
///
/// Routes through the shared HumanActionHandler: its dispatch effect persists
/// the content to the app knowledge store (wired from McpContext::knowledge)
/// and appends to the audit log, so the content is retrievable via the
/// query_knowledge MCP tool and the action history is real.
pub async fn execute_provide_knowledge(
    content: &str,
    human_handler: &Arc<Mutex<HumanActionHandler>>,
) -> ToolOutput {
    let content_length = content.len();
    let dispatch_result = {
        let mut handler = match human_handler.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        handler.dispatch(
            HumanAction::ProvideKnowledge {
                content: content.to_string(),
            },
            "human",
            None,
            None,
        )
    };
    tracing::debug!(
        dispatch_result = %dispatch_result,
        content_length,
        "provide_knowledge routed through shared human action handler"
    );
    ToolOutput::success(serde_json::json!({
        "message": dispatch_result,
        "status": if content.is_empty() { "rejected" } else { "submitted" },
        "content_length": content_length,
    }))
}
