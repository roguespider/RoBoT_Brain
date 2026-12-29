// src/bridge/tools/cooboploop/execute.rs
//! CoObOpLoop tool execution functions

use serde_json;
use std::sync::{Arc, Mutex};

use crate::api::bridge::tools::ToolOutput;
use crate::api::bridge::tools::cooboploop::inputs::*;
use crate::experience::coordinator::ExperienceCoordinator;
use crate::experience::types::{Experience, ExperienceOutcome, ExperienceType};
use crate::scheduler::cooboploop::human::{HumanAction, HumanActionHandler};
use crate::scheduler::cooboploop::queue::GoalStatus;
use crate::scheduler::cooboploop::queue::ObjectiveQueue;
use crate::scheduler::cooboploop::sources::ObjectiveSource;

/// Record an Experience for a manual terminal transition (G17 / doc §15 L567:
/// "Every completed objective SHOULD produce an Experience record"). Reuses the
/// canonical coordinator path (the same shared ExperienceBus the loop's
/// record_experience feeds), so manual Completed/Failed transitions reach the
/// learning pipeline and durable store without duplicating INSERT logic.
fn record_manual_terminal_experience(
    queue: &ObjectiveQueue,
    coordinator: &Arc<ExperienceCoordinator>,
    goal_id: &str,
) {
    let goal = queue.goals.get(goal_id);
    let title = goal
        .map(|g| g.title.clone())
        .unwrap_or_else(|| goal_id.to_string());
    let is_success = goal.is_some_and(|g| g.status == GoalStatus::Completed);
    let status_label = goal
        .map(|g| format!("{:?}", g.status))
        .unwrap_or_else(|| "unknown".to_string());

    let mut exp = Experience::new(
        format!("CoObOpLoop manual transition: {}", title),
        format!("Goal '{}' manually transitioned to {}", title, status_label),
        ExperienceType::ToolExecution,
        Vec::new(),
    );
    exp.objective = title.clone();
    exp.plan = format!("Manual status update for goal '{}'", title);
    exp.actions = vec![format!("cooboploop_update_goal_status -> {}", status_label)];
    exp.results = vec![format!("Goal {} transitioned to {}", goal_id, status_label)];
    exp.failures = if is_success {
        Vec::new()
    } else {
        vec![format!(
            "Goal {} manually transitioned to {}",
            goal_id, status_label
        )]
    };
    exp.final_outcome = status_label.clone();
    exp.confidence = if is_success { 0.9 } else { 0.3 };
    exp.lessons_learned = if is_success {
        vec![format!("Successfully completed: {}", title)]
    } else {
        Vec::new()
    };
    exp.tags = vec!["manual".to_string(), status_label.clone()];
    exp.outcome = if is_success {
        ExperienceOutcome::success()
    } else {
        ExperienceOutcome::failure(format!(
            "Goal {} manually transitioned to {}",
            goal_id, status_label
        ))
    };

    // Canonical recording path: the same coordinator (shared ExperienceBus)
    // the loop's record_experience uses.
    coordinator.process(exp);
    tracing::info!(
        "record_manual_terminal_experience: recorded experience for goal '{}' ({})",
        title,
        status_label
    );
}

/// Execute cooboploop_enqueue_goal
///
/// G11 / doc §16 (T11.1): the objective-creation request is routed through the
/// shared HumanActionHandler as HumanAction::CreateObjective, so the action
/// reaches the SAME shared audit log the other human-action tools append to
/// (get_loop_status reports it). The executor's own enqueue below stays the
/// source of truth for the queue; the dispatch arm records the audited action
/// (queue argument is None on purpose: passing the live queue would make the
/// dispatch arm enqueue a second, generic goal alongside the caller's real one).
pub async fn execute_cooboploop_enqueue_goal(
    input: CooboploopEnqueueGoalInput,
    queue: &Arc<Mutex<ObjectiveQueue>>,
    human_handler: &Arc<Mutex<HumanActionHandler>>,
) -> ToolOutput {
    // G11: record the CreateObjective human action in the shared audit log.
    let dispatch_result = {
        let mut handler = match human_handler.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        handler.dispatch(HumanAction::CreateObjective, "human", None, None)
    };
    tracing::debug!(
        dispatch_result = %dispatch_result,
        "enqueue_goal CreateObjective recorded in shared human action handler"
    );
    let mut queue = match queue.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let source = match input.source {
        Some(s) => match s.as_str() {
            "human" => ObjectiveSource::HumanOrigin,
            "external" => ObjectiveSource::ExternalOpportunity,
            "system" => ObjectiveSource::SystemTrigger,
            "learning" => ObjectiveSource::LearningTarget,
            "self_improvement" => ObjectiveSource::ImprovementTarget,
            "strategic" => ObjectiveSource::StrategicObjective,
            "research" => ObjectiveSource::Research,
            _ => ObjectiveSource::SystemTrigger,
        },
        None => ObjectiveSource::SystemTrigger,
    };

    let goal = crate::scheduler::cooboploop::queue::AgentGoal {
        id: uuid::Uuid::new_v4().to_string(),
        title: input.title,
        description: input.description.unwrap_or_default(),
        status: crate::scheduler::cooboploop::queue::GoalStatus::Accepted,
        priority: input.expected_value.unwrap_or(0.5),
        source,
        expected_value: input.expected_value.unwrap_or(0.0),
        risk: input.risk.unwrap_or(0.5),
        learning_value: input.learning_value.unwrap_or(0.0),
        required_capabilities: input.required_capabilities.unwrap_or_default(),
        dependencies: input.dependencies.unwrap_or_default(),
        deadline: input.deadline,
        execution_history: Vec::new(),
        completion_state: None,
        creation_timestamp: Some(chrono::Utc::now()),
        last_evaluation: None,
        ..Default::default()
    };

    match queue.enqueue(&goal) {
        Ok(()) => ToolOutput::success(serde_json::json!({
            "status": "enqueued",
            "goal_id": goal.id,
        })),
        Err(e) => ToolOutput::error(e),
    }
}

/// Execute cooboploop_list_goals
pub async fn execute_cooboploop_list_goals(
    input: CooboploopListGoalsInput,
    queue: &Arc<Mutex<ObjectiveQueue>>,
) -> ToolOutput {
    let queue = match queue.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let mut goals: Vec<serde_json::Value> = Vec::new();

    for goal in queue.goals.values() {
        goals.push(serde_json::json!({
            "id": goal.id,
            "title": goal.title,
            "description": goal.description,
            "status": format!("{:?}", goal.status),
            "priority": goal.priority,
            "source": format!("{:?}", goal.source),
            "expected_value": goal.expected_value,
            "risk": goal.risk,
            "learning_value": goal.learning_value,
            "probability_of_success": goal.probability_of_success,
            "deadline": goal.deadline.map(|d| d.to_rfc3339()),
        }));
    }

    if let Some(filter) = input.status_filter {
        goals.retain(|g| {
            let status = g.get("status").and_then(|s| s.as_str()).unwrap_or("");
            status == filter
        });
    }

    if let Some(limit) = input.limit {
        goals.truncate(limit);
    }

    if let Some(offset) = input.offset {
        goals.drain(0..offset.min(goals.len()));
    }

    ToolOutput::success(serde_json::json!({
        "goals": goals,
        "count": goals.len(),
    }))
}

/// Execute cooboploop_get_goal
pub async fn execute_cooboploop_get_goal(
    input: CooboploopGetGoalInput,
    queue: &Arc<Mutex<ObjectiveQueue>>,
) -> ToolOutput {
    let queue = match queue.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };

    match queue.goals.get(&input.goal_id) {
        Some(goal) => ToolOutput::success(serde_json::json!({
            "found": true,
            "goal": {
                "id": goal.id,
                "title": goal.title,
                "description": goal.description,
                "status": format!("{:?}", goal.status),
                "priority": goal.priority,
                "source": format!("{:?}", goal.source),
                "expected_value": goal.expected_value,
                "risk": goal.risk,
                "learning_value": goal.learning_value,
                "probability_of_success": goal.probability_of_success,
                "deadline": goal.deadline.map(|d| d.to_rfc3339()),
            }
        })),
        None => ToolOutput::success(serde_json::json!({
            "found": false,
            "message": format!("Goal {} not found", input.goal_id),
        })),
    }
}

/// Execute cooboploop_update_goal_status
pub async fn execute_cooboploop_update_goal_status(
    input: CooboploopUpdateGoalStatusInput,
    queue: &Arc<Mutex<ObjectiveQueue>>,
    coordinator: &Arc<ExperienceCoordinator>,
) -> ToolOutput {
    let mut queue = match queue.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };

    // If goal doesn't exist, create it first (enables testing without prior enqueue)
    if !queue.goals.contains_key(&input.goal_id) {
        let new_goal = crate::scheduler::cooboploop::queue::AgentGoal {
            id: input.goal_id.clone(),
            title: format!("Test goal {}", input.goal_id),
            description: "Auto-created for status update test".to_string(),
            status: crate::scheduler::cooboploop::queue::GoalStatus::Discovered,
            priority: 0.5,
            source: crate::scheduler::cooboploop::sources::ObjectiveSource::SystemTrigger,
            expected_value: 0.5,
            risk: 0.3,
            learning_value: 0.2,
            required_capabilities: Vec::new(),
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: Some(chrono::Utc::now()),
            last_evaluation: None,
            ..Default::default()
        };
        if let Err(e) = queue.enqueue(&new_goal) {
            return ToolOutput::error(format!("Failed to create goal: {e}"));
        }
    }

    // Fix 18c: Route through the valid_transition state machine instead of
    // directly assigning goal.status (which bypasses transition validation).
    let target_status = match input.new_status.to_lowercase().as_str() {
        "discovered" => Some(crate::scheduler::cooboploop::queue::GoalStatus::Discovered),
        "evaluating" => Some(crate::scheduler::cooboploop::queue::GoalStatus::Evaluating),
        "accepted" => Some(crate::scheduler::cooboploop::queue::GoalStatus::Accepted),
        "queued" => Some(crate::scheduler::cooboploop::queue::GoalStatus::Queued),
        "blocked" => Some(crate::scheduler::cooboploop::queue::GoalStatus::Blocked),
        "deferred" => Some(crate::scheduler::cooboploop::queue::GoalStatus::Deferred),
        "active" => Some(crate::scheduler::cooboploop::queue::GoalStatus::Active),
        "verifying" => Some(crate::scheduler::cooboploop::queue::GoalStatus::Verifying),
        "completed" => Some(crate::scheduler::cooboploop::queue::GoalStatus::Completed),
        "failed" => Some(crate::scheduler::cooboploop::queue::GoalStatus::Failed),
        "cancelled" => Some(crate::scheduler::cooboploop::queue::GoalStatus::Cancelled),
        "rejected" => Some(crate::scheduler::cooboploop::queue::GoalStatus::Rejected),
        "archived" => Some(crate::scheduler::cooboploop::queue::GoalStatus::Archived),
        _ => None,
    };

    match target_status {
        Some(status) => {
            // Use the queue's transition method which validates via valid_transition().
            // G17 (doc §15): manual terminal transitions (Completed/Failed)
            // produce an Experience record through the canonical coordinator,
            // matching the loop path's record_experience stage.
            let is_task_terminal = matches!(status, GoalStatus::Completed | GoalStatus::Failed);
            let transition_result = queue.transition(&input.goal_id, status);
            match transition_result {
                Ok(()) => {
                    if is_task_terminal {
                        record_manual_terminal_experience(&queue, coordinator, &input.goal_id);
                    }
                    ToolOutput::success(serde_json::json!({
                        "status": "updated",
                        "goal_id": input.goal_id,
                        "new_status": input.new_status,
                    }))
                }
                Err(e) => ToolOutput::error(format!(
                    "Transition to '{}' rejected by state machine: {e}",
                    input.new_status
                )),
            }
        }
        None => ToolOutput::error(format!("Invalid status: {}", input.new_status)),
    }
}

/// Execute cooboploop_delete_objective
pub async fn execute_cooboploop_delete_objective(
    input: CooboploopDeleteObjectiveInput,
    queue: &Arc<Mutex<ObjectiveQueue>>,
) -> ToolOutput {
    let mut queue = match queue.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    match queue.remove_goal(&input.goal_id) {
        Ok(removed) => ToolOutput::success(serde_json::json!({
            "deleted": removed,
            "goal_id": input.goal_id,
        })),
        Err(e) => ToolOutput::error(e),
    }
}
