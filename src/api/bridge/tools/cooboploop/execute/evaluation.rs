use serde_json;
use std::sync::{Arc, Mutex};

use crate::api::bridge::tools::ToolOutput;
use crate::api::bridge::tools::cooboploop::inputs::*;
use crate::scheduler::cooboploop::evaluation::{GoalEvaluator, PriorityPolicyRegistry};
use crate::scheduler::cooboploop::queue::{AgentGoal, ObjectiveQueue};

/// Execute cooboploop_run_source_discovery
pub async fn execute_cooboploop_run_source_discovery(
    input: CooboploopRunSourceDiscoveryInput,
    objective_source_registry: &std::sync::Arc<
        tokio::sync::Mutex<crate::scheduler::cooboploop::sources::ObjectiveSourceRegistry>,
    >,
) -> ToolOutput {
    // The async lock's guard is Send, so holding it across the discovery await
    // keeps this tool's future Send (the MCP server spawns tool futures).
    let registry = objective_source_registry.lock().await;
    let discovered = registry.discover_all().await;
    let filtered: Vec<AgentGoal> = if let Some(ref filter) = input.source_type {
        discovered
            .into_iter()
            .filter(|g| {
                let s = format!("{:?}", g.source);
                let filter_lower = filter.to_lowercase();
                s.to_lowercase().contains(&filter_lower)
            })
            .collect()
    } else {
        discovered
    };
    let results: Vec<serde_json::Value> = filtered
        .iter()
        .map(|g| {
            serde_json::json!({
                "id": g.id,
                "title": g.title,
                "source": format!("{:?}", g.source),
                "status": format!("{:?}", g.status),
            })
        })
        .collect();
    ToolOutput::success(serde_json::json!({
        "status": "discovered",
        "count": results.len(),
        "results": results,
        "requested_source_type": input.source_type,
    }))
}

/// Execute cooboploop_evaluate_goal
///
/// G3b: `goal_id` selects a queued goal; when it is absent, the optional
/// `source` samples an example goal from that source type via
/// `sources::sample_goal` (which dispatches to every provider's
/// `sample_goal`) and evaluates the sample instead.
pub async fn execute_cooboploop_evaluate_goal(
    input: CooboploopEvaluateGoalInput,
    evaluator: &Arc<GoalEvaluator>,
    queue: &Arc<Mutex<ObjectiveQueue>>,
) -> ToolOutput {
    let sampled = input.goal_id.is_none();
    let goal = match input.goal_id.clone() {
        Some(goal_id) => {
            let queue = match queue.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            queue.goals.get(&goal_id).cloned()
        }
        None => input.source.clone().and_then(|source| {
            crate::scheduler::cooboploop::sources::sample_goal(&source, "Sample")
        }),
    };
    match goal {
        Some(g) => {
            let criteria = evaluator.evaluate(&g);
            let priority_score = evaluator.compute_priority(&g);
            tracing::trace!("Goal evaluated: priority={priority_score}");
            ToolOutput::success(serde_json::json!({
                "status": "evaluated",
                "goal_id": criteria.goal_id,
                "sampled": sampled,
                "expected_value": criteria.expected_value,
                "probability_of_success": criteria.probability_of_success,
                "urgency": criteria.urgency,
                "risk": criteria.risk,
                "learning_value": criteria.learning_value,
                "strategic_value": criteria.strategic_value,
                "priority_score": criteria.priority_score,
                "required_capabilities": criteria.required_capabilities,
                "deadline": criteria.deadline,
                "resource_cost": criteria.resource_cost.total(),
                "time_cost": criteria.time_cost,
            }))
        }
        None => {
            if input.goal_id.is_none() && input.source.is_none() {
                ToolOutput::error(
                    "Provide goal_id to evaluate a queued goal, or source (human, external, system, learning, self_improvement) to sample an example goal",
                )
            } else {
                ToolOutput::success(serde_json::json!({
                    "status": "not_found",
                    "goal_id": input.goal_id,
                    "source": input.source,
                }))
            }
        }
    }
}

/// Execute cooboploop_reprioritize_queue
pub async fn execute_cooboploop_reprioritize_queue(
    queue: &Arc<Mutex<ObjectiveQueue>>,
    evaluator: &Arc<GoalEvaluator>,
) -> ToolOutput {
    let queue = match queue.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let mut updated = Vec::new();
    for goal in queue.goals.values() {
        let score = evaluator.compute_priority(goal);
        updated.push(serde_json::json!({
            "id": goal.id,
            "title": goal.title,
            "priority_score": score,
        }));
    }
    ToolOutput::success(serde_json::json!({
        "status": "reprioritized",
        "count": updated.len(),
        "updated": updated,
    }))
}

/// Execute cooboploop_set_priority_policy
pub async fn execute_cooboploop_set_priority_policy(
    input: CooboploopSetPriorityPolicyInput,
    evaluator: &Arc<GoalEvaluator>,
    registry: &Arc<Mutex<PriorityPolicyRegistry>>,
) -> ToolOutput {
    let policy_name = input.policy.to_lowercase();
    let new_policy: Box<dyn crate::scheduler::cooboploop::evaluation::PriorityPolicyTrait> =
        match policy_name.as_str() {
            "conservative" => {
                Box::new(crate::scheduler::cooboploop::evaluation::ConservativePriorityPolicy)
            }
            "strategic" => Box::new(crate::scheduler::cooboploop::evaluation::StrategicPolicy),
            "exploration" => Box::new(crate::scheduler::cooboploop::evaluation::ExplorationPolicy),
            _ => Box::new(crate::scheduler::cooboploop::evaluation::DefaultPriorityPolicy),
        };
    let sample_goal = crate::scheduler::cooboploop::sources::HumanInputSource::sample_goal(
        crate::scheduler::cooboploop::sources::HumanOrigin::UserRequest,
        "Sample",
    );
    let sample_score = new_policy.compute(1.0, &sample_goal);
    let baseline_score = evaluator.compute_priority(&sample_goal);
    let mut reg = match registry.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    reg.set_policy(new_policy);
    let current_policy_name = "policy_active".to_string();
    ToolOutput::success(serde_json::json!({
        "status": "policy_set",
        "requested_policy": input.policy,
        "current_policy": current_policy_name,
        "baseline_score": baseline_score,
        "sample_adjusted_score": sample_score,
    }))
}
