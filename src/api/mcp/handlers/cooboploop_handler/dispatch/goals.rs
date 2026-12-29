//! Objective-queue, goal-evaluation, priority-policy, capability, and
//! autonomy-level tools.
//!
//! Split out of the original `dispatch.rs` match (LARGE_FILE_REFACTOR.md):
//! every arm here is the verbatim body of the corresponding tool name from
//! the original 44-arm dispatch match. The handler's private fields are
//! reachable because child modules see the parent's private fields.

use std::sync::Arc;

use crate::api::bridge::tools::ToolOutput;
use crate::api::bridge::tools::cooboploop as cooboploop_mod;
use crate::api::mcp::handlers::HandlerError;
use crate::api::mcp::handlers::cooboploop_handler::CooboploopToolsHandler;

impl CooboploopToolsHandler {
    pub(super) async fn execute_goal_tools(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> Result<ToolOutput, HandlerError> {
        match name {
            "cooboploop_enqueue_goal" => {
                let input: cooboploop_mod::CooboploopEnqueueGoalInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                // G11 / doc §16: pass the shared human-action handler so the
                // enqueue routes HumanAction::CreateObjective into the shared
                // audit log (all 10 §16 action types are constructed).
                Ok(cooboploop_mod::execute_cooboploop_enqueue_goal(
                    input,
                    &self.queue,
                    &self.human_handler,
                )
                .await)
            }
            "cooboploop_list_goals" => {
                let input: cooboploop_mod::CooboploopListGoalsInput = serde_json::from_value(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_list_goals(input, &self.queue).await)
            }
            "cooboploop_get_goal" => {
                let input: cooboploop_mod::CooboploopGetGoalInput = serde_json::from_value(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_get_goal(input, &self.queue).await)
            }
            "cooboploop_update_goal_status" => {
                let input: cooboploop_mod::CooboploopUpdateGoalStatusInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_update_goal_status(
                    input,
                    &self.queue,
                    &self.experience_coordinator,
                )
                .await)
            }
            "cooboploop_delete_objective" => {
                let input: cooboploop_mod::CooboploopDeleteObjectiveInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_delete_objective(input, &self.queue).await)
            }
            "cooboploop_evaluate_goal" => {
                let input: cooboploop_mod::CooboploopEvaluateGoalInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let strategic_ref = Arc::clone(&self.strategic_registry);
                let capability_ref = Arc::clone(&self.capability_registry);
                // Wire handler's policy_registry into GoalEvaluator (§5 / T-COO-17)
                let mut evaluator =
                    crate::scheduler::cooboploop::evaluation::GoalEvaluator::default();
                if let Ok(reg) = self.policy_registry.lock() {
                    // Replicate the current policy from the registry onto the evaluator
                    let policy_name = format!("{:?}", reg.current_policy());
                    tracing::debug!("evaluate_goal: using policy from registry: {}", policy_name);
                    // Apply the same policy class that the registry holds
                    let current_policy_ref = reg.current_policy();
                    let policy_display = format!("{:?}", current_policy_ref);
                    tracing::debug!("evaluate_goal: policy_display={}", policy_display);
                    // Wire the actual policy from registry (not hardcoded)
                    let policy_ref = reg.current_policy();
                    let policy_display = format!("{:?}", policy_ref);
                    tracing::debug!(
                        "evaluate_goal: using actual policy from registry: {}",
                        policy_display
                    );
                    // Clone the policy reference into a new box for the evaluator
                    // Note: PriorityPolicyTrait is not Clone; we reconstruct from registry state
                    // by reading the policy name and creating the matching instance
                    let policy_name = format!("{:?}", policy_ref);
                    let actual_policy: Box<
                        dyn crate::scheduler::cooboploop::evaluation::PriorityPolicyTrait,
                    > = match policy_name.as_str() {
                        s if s.contains("Conservative") => Box::new(
                            crate::scheduler::cooboploop::evaluation::ConservativePriorityPolicy,
                        ),
                        s if s.contains("Strategic") => {
                            Box::new(crate::scheduler::cooboploop::evaluation::StrategicPolicy)
                        }
                        s if s.contains("Exploration") => {
                            Box::new(crate::scheduler::cooboploop::evaluation::ExplorationPolicy)
                        }
                        _ => Box::new(
                            crate::scheduler::cooboploop::evaluation::DefaultPriorityPolicy,
                        ),
                    };
                    evaluator.set_policy(actual_policy);
                    // Also wire the registry reference for full policy access
                    drop(reg);
                }
                evaluator.set_strategic_registry(strategic_ref);
                evaluator.set_capability_registry(capability_ref);
                // Wire mission into evaluator (§19 / T-COO-12)
                if let Ok(mission_guard) = self.mission.lock() {
                    evaluator.set_mission(mission_guard.clone());
                }
                Ok(cooboploop_mod::execute_cooboploop_evaluate_goal(
                    input,
                    &Arc::new(evaluator),
                    &self.queue,
                )
                .await)
            }
            "cooboploop_reprioritize_queue" => {
                serde_json::from_value::<cooboploop_mod::CooboploopReprioritizeQueueInput>(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let capability_ref = Arc::clone(&self.capability_registry);
                // Wire handler's policy_registry and strategic_registry into GoalEvaluator (§5 / T-COO-18)
                let mut evaluator =
                    crate::scheduler::cooboploop::evaluation::GoalEvaluator::default();
                if let Ok(reg) = self.policy_registry.lock() {
                    tracing::debug!("reprioritize_queue: using actual policy from registry");
                    let policy_ref = reg.current_policy();
                    let policy_name = format!("{:?}", policy_ref);
                    let actual_policy: Box<
                        dyn crate::scheduler::cooboploop::evaluation::PriorityPolicyTrait,
                    > = match policy_name.as_str() {
                        s if s.contains("Conservative") => Box::new(
                            crate::scheduler::cooboploop::evaluation::ConservativePriorityPolicy,
                        ),
                        s if s.contains("Strategic") => {
                            Box::new(crate::scheduler::cooboploop::evaluation::StrategicPolicy)
                        }
                        s if s.contains("Exploration") => {
                            Box::new(crate::scheduler::cooboploop::evaluation::ExplorationPolicy)
                        }
                        _ => Box::new(
                            crate::scheduler::cooboploop::evaluation::DefaultPriorityPolicy,
                        ),
                    };
                    evaluator.set_policy(actual_policy);
                }
                evaluator.set_capability_registry(capability_ref);
                // Wire strategic registry for strategic alignment evaluation
                evaluator.set_strategic_registry(Arc::clone(&self.strategic_registry));
                // Wire mission into evaluator (§19 / T-COO-12)
                if let Ok(mission_guard) = self.mission.lock() {
                    evaluator.set_mission(mission_guard.clone());
                }
                Ok(cooboploop_mod::execute_cooboploop_reprioritize_queue(
                    &self.queue,
                    &Arc::new(evaluator),
                )
                .await)
            }
            "cooboploop_set_priority_policy" => {
                let input: cooboploop_mod::CooboploopSetPriorityPolicyInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let registry = self.policy_registry.clone();
                // Wire policy registry directly; evaluator uses registry's current policy (§5 / T-COO-17)
                Ok(cooboploop_mod::execute_cooboploop_set_priority_policy(
                    input,
                    &Arc::new(crate::scheduler::cooboploop::evaluation::GoalEvaluator::default()),
                    &registry,
                )
                .await)
            }
            "cooboploop_record_capability_outcome" => {
                let input: cooboploop_mod::CooboploopRecordCapabilityOutcomeInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(
                    cooboploop_mod::execute_cooboploop_record_capability_outcome(
                        input,
                        &self.capability_registry,
                    )
                    .await,
                )
            }
            "cooboploop_get_capability_assessment" => {
                let input: cooboploop_mod::CooboploopGetCapabilityAssessmentInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(
                    cooboploop_mod::execute_cooboploop_get_capability_assessment(
                        input,
                        &self.capability_registry,
                    )
                    .await,
                )
            }
            "cooboploop_list_capabilities" => {
                serde_json::from_value::<cooboploop_mod::CooboploopListCapabilitiesInput>(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(
                    cooboploop_mod::execute_cooboploop_list_capabilities(&self.capability_registry)
                        .await,
                )
            }
            "cooboploop_get_autonomy_levels" => {
                let input: cooboploop_mod::CooboploopGetAutonomyLevelsInput =
                    serde_json::from_value(args)
                        .map_err(|error| HandlerError::InvalidParams(error.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_get_autonomy_levels(
                    input,
                    &self.capability_registry,
                )
                .await)
            }
            "cooboploop_promote_autonomy" => {
                let input: cooboploop_mod::CooboploopPromoteAutonomyInput =
                    serde_json::from_value(args)
                        .map_err(|error| HandlerError::InvalidParams(error.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_promote_autonomy(
                    input,
                    &self.capability_registry,
                )
                .await)
            }
            "cooboploop_modify_priority" => {
                let input: serde_json::Value = serde_json::from_value(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let goal_id = input
                    .get("goal_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let new_priority = input
                    .get("new_priority")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.5) as f32;
                Ok(cooboploop_mod::execute_modify_priority(
                    goal_id,
                    new_priority,
                    &self.queue,
                    &self.human_handler,
                )
                .await)
            }
            _ => Err(HandlerError::ToolNotFound(name.to_string())),
        }
    }
}
