//! MCP tool dispatch for `CooboploopToolsHandler`.
//!
//! Extracted from `mod.rs` during the large-file split: this module owns the
//! `ToolHandler` implementation (tool listing, health check, and the
//! 44-arm dispatch match), while `mod.rs` keeps the handler struct and its
//! constructor. Child modules see the parent's private fields, so dispatch
//! reaches queue/registries/runner directly without visibility widening.

use std::sync::Arc;

use super::CooboploopToolsHandler;
use crate::api::bridge::tools::ToolOutput;
use crate::api::mcp::handlers::{HandlerError, ToolHandler};

impl ToolHandler for CooboploopToolsHandler {
    fn category(&self) -> &str {
        "cooboploop"
    }

    fn tool_names(&self) -> Vec<String> {
        vec![
            "cooboploop_enqueue_goal".to_string(),
            "cooboploop_list_goals".to_string(),
            "cooboploop_get_goal".to_string(),
            "cooboploop_update_goal_status".to_string(),
            "cooboploop_delete_objective".to_string(),
            "cooboploop_run_source_discovery".to_string(),
            "cooboploop_evaluate_goal".to_string(),
            "cooboploop_reprioritize_queue".to_string(),
            "cooboploop_set_priority_policy".to_string(),
            "cooboploop_record_capability_outcome".to_string(),
            "cooboploop_get_capability_assessment".to_string(),
            "cooboploop_list_capabilities".to_string(),
            "cooboploop_start_loop".to_string(),
            "cooboploop_stop_loop".to_string(),
            "cooboploop_get_loop_status".to_string(),
            "cooboploop_run_single_cycle".to_string(),
            "cooboploop_step_loop".to_string(),
            "cooboploop_run_post_task_evaluation".to_string(),
            "cooboploop_get_idle_state".to_string(),
            "cooboploop_configure_idle_reevaluation_interval".to_string(),
            "cooboploop_create_research_objective".to_string(),
            "cooboploop_get_hardware_profile".to_string(),
            "cooboploop_detect_hardware_changes".to_string(),
            "cooboploop_run_inspection".to_string(),
            "cooboploop_get_modification_boundary".to_string(),
            "cooboploop_set_modification_boundary".to_string(),
            "cooboploop_run_opportunity_intake".to_string(),
            "cooboploop_get_pending_external_opportunities".to_string(),
            "cooboploop_set_autonomous_mode".to_string(),
            "cooboploop_get_autonomous_mode".to_string(),
            "cooboploop_list_strategic_objectives".to_string(),
            "cooboploop_add_strategic_objective".to_string(),
            "cooboploop_remove_strategic_objective".to_string(),
            "cooboploop_get_objective_hierarchy".to_string(),
            "cooboploop_set_mission".to_string(),
            "cooboploop_get_autonomy_levels".to_string(),
            "cooboploop_promote_autonomy".to_string(),
            "cooboploop_approve_action".to_string(),
            "cooboploop_reject_proposal".to_string(),
            "cooboploop_review_opportunity".to_string(),
            "cooboploop_modify_priority".to_string(),
            "cooboploop_interrupt_execution".to_string(),
            "cooboploop_set_strategic_status".to_string(),
            "cooboploop_provide_knowledge".to_string(),
        ]
    }

    fn is_healthy(&self) -> bool {
        let registry = match self.capability_registry.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let rust_autonomy =
            registry.get_autonomy(&crate::scheduler::cooboploop::capability::CapabilityId::Rust);
        self.runtime_adapters.is_complete()
            && crate::scheduler::cooboploop::capability::AutonomyLevel::ALL.len() == 4
            && crate::scheduler::cooboploop::capability::AutonomyLevel::ALL.contains(&rust_autonomy)
            && registry.autonomy_levels().len() >= registry.list().len()
    }

    fn get_tools(&self) -> Vec<rmcp::model::Tool> {
        use crate::api::bridge::tools::cooboploop::definitions;
        use crate::api::mcp::handlers::json_to_schema;
        definitions::all()
            .into_iter()
            .map(|t| rmcp::model::Tool::new(t.name, t.description, json_to_schema(t.input_schema)))
            .collect()
    }

    async fn execute_tool(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> Result<ToolOutput, HandlerError> {
        use crate::api::bridge::tools::cooboploop as cooboploop_mod;
        match name {
            "cooboploop_enqueue_goal" => {
                let input: cooboploop_mod::CooboploopEnqueueGoalInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_enqueue_goal(input, &self.queue).await)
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
            "cooboploop_run_source_discovery" => {
                let input: cooboploop_mod::CooboploopRunSourceDiscoveryInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let registry_ref = Arc::clone(&self.objective_source_registry);
                Ok(
                    cooboploop_mod::execute_cooboploop_run_source_discovery(input, &registry_ref)
                        .await,
                )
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
            "cooboploop_start_loop" => {
                let input: cooboploop_mod::CooboploopStartLoopInput = serde_json::from_value(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let runner = self.loop_runner.clone();
                Ok(cooboploop_mod::execute_cooboploop_start_loop(input, &runner).await)
            }
            "cooboploop_stop_loop" => {
                serde_json::from_value::<cooboploop_mod::CooboploopStopLoopInput>(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let runner = self.loop_runner.clone();
                Ok(cooboploop_mod::execute_cooboploop_stop_loop(
                    cooboploop_mod::CooboploopStopLoopInput {},
                    &runner,
                )
                .await)
            }
            "cooboploop_get_loop_status" => {
                serde_json::from_value::<cooboploop_mod::CooboploopGetLoopStatusInput>(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let runner = self.loop_runner.clone();
                // G11: report the REAL audit/state summaries from the shared
                // human-action handler instead of a throwaway instance.
                Ok(
                    cooboploop_mod::execute_cooboploop_get_loop_status(
                        &runner,
                        &self.human_handler,
                    )
                    .await,
                )
            }
            "cooboploop_run_single_cycle" => {
                serde_json::from_value::<cooboploop_mod::CooboploopRunSingleCycleInput>(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let runner = self.loop_runner.clone();
                Ok(cooboploop_mod::execute_cooboploop_run_single_cycle(&runner).await)
            }
            "cooboploop_step_loop" => {
                serde_json::from_value::<cooboploop_mod::CooboploopStepLoopInput>(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let runner = self.loop_runner.clone();
                Ok(cooboploop_mod::execute_cooboploop_step_loop(&runner).await)
            }
            "cooboploop_run_post_task_evaluation" => {
                let input: cooboploop_mod::CooboploopRunPostTaskEvaluationInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let runner = self.loop_runner.clone();
                let queue = self.queue.clone();
                Ok(cooboploop_mod::execute_cooboploop_run_post_task_evaluation(
                    input, &runner, &queue,
                )
                .await)
            }
            "cooboploop_get_idle_state" => {
                serde_json::from_value::<cooboploop_mod::CooboploopGetIdleStateInput>(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_get_idle_state(
                    &self.loop_runner,
                    &self.strategic_registry,
                )
                .await)
            }
            "cooboploop_configure_idle_reevaluation_interval" => {
                let input: cooboploop_mod::CooboploopConfigureIdleReevaluationIntervalInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(
                    cooboploop_mod::execute_cooboploop_configure_idle_reevaluation_interval(
                        input,
                        &self.loop_runner,
                    )
                    .await,
                )
            }
            "cooboploop_create_research_objective" => {
                let input: cooboploop_mod::CooboploopCreateResearchObjectiveInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(
                    cooboploop_mod::execute_cooboploop_create_research_objective(
                        input,
                        &self.research_manager,
                        &self.queue,
                    )
                    .await,
                )
            }
            "cooboploop_get_hardware_profile" => {
                serde_json::from_value::<cooboploop_mod::CooboploopGetHardwareProfileInput>(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_get_hardware_profile(
                    &self.hardware_discovery,
                    &self.hardware_registry,
                )
                .await)
            }
            "cooboploop_detect_hardware_changes" => {
                serde_json::from_value::<cooboploop_mod::CooboploopDetectHardwareChangesInput>(
                    args,
                )
                .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_detect_hardware_changes(
                    &self.hardware_discovery,
                    &self.hardware_registry,
                    &self.queue,
                )
                .await)
            }
            "cooboploop_run_inspection" => {
                let input: cooboploop_mod::CooboploopRunInspectionInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_run_inspection(input, &self.queue).await)
            }
            "cooboploop_get_modification_boundary" => {
                serde_json::from_value::<cooboploop_mod::CooboploopGetModificationBoundaryInput>(
                    args,
                )
                .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(
                    cooboploop_mod::execute_cooboploop_get_modification_boundary(
                        &self.self_improvement_pipeline,
                    )
                    .await,
                )
            }
            "cooboploop_set_modification_boundary" => {
                let input: cooboploop_mod::CooboploopSetModificationBoundaryInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(
                    cooboploop_mod::execute_cooboploop_set_modification_boundary(
                        input,
                        &self.self_improvement_pipeline,
                    )
                    .await,
                )
            }
            "cooboploop_run_opportunity_intake" => {
                let input: cooboploop_mod::CooboploopRunOpportunityIntakeInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_run_opportunity_intake(
                    input,
                    &self.capability_registry,
                    &self.pending_opportunities,
                    &self.opportunity_store,
                    &self.queue,
                    &self.research_manager,
                )
                .await)
            }
            "cooboploop_get_pending_external_opportunities" => {
                serde_json::from_value::<
                    cooboploop_mod::CooboploopGetPendingExternalOpportunitiesInput,
                >(args)
                .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(
                    cooboploop_mod::execute_cooboploop_get_pending_external_opportunities(
                        &self.pending_opportunities,
                    )
                    .await,
                )
            }
            "cooboploop_set_autonomous_mode" => {
                let input: cooboploop_mod::CooboploopSetAutonomousModeInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(
                    cooboploop_mod::execute_cooboploop_set_autonomous_mode(
                        input,
                        &self.loop_runner,
                    )
                    .await,
                )
            }
            "cooboploop_get_autonomous_mode" => {
                serde_json::from_value::<cooboploop_mod::CooboploopGetAutonomousModeInput>(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_get_autonomous_mode(&self.loop_runner).await)
            }
            "cooboploop_list_strategic_objectives" => {
                serde_json::from_value::<cooboploop_mod::CooboploopListStrategicObjectivesInput>(
                    args,
                )
                .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(
                    cooboploop_mod::execute_cooboploop_list_strategic_objectives(
                        &self.strategic_registry,
                    )
                    .await,
                )
            }
            "cooboploop_add_strategic_objective" => {
                let input: cooboploop_mod::CooboploopAddStrategicObjectiveInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_add_strategic_objective(
                    input,
                    &self.strategic_registry,
                )
                .await)
            }
            "cooboploop_remove_strategic_objective" => {
                let input: cooboploop_mod::CooboploopRemoveStrategicObjectiveInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(
                    cooboploop_mod::execute_cooboploop_remove_strategic_objective(
                        input,
                        &self.strategic_registry,
                    )
                    .await,
                )
            }
            "cooboploop_get_objective_hierarchy" => {
                serde_json::from_value::<cooboploop_mod::CooboploopGetObjectiveHierarchyInput>(
                    args,
                )
                .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let queue = self.queue.clone();
                let runner_ref = self.loop_runner.clone();
                Ok(cooboploop_mod::execute_cooboploop_get_objective_hierarchy(
                    &self.strategic_registry,
                    &self.mission,
                    &queue,
                    &runner_ref,
                )
                .await)
            }
            "cooboploop_set_mission" => {
                let input: cooboploop_mod::CooboploopSetMissionInput = serde_json::from_value(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let mission_name = input.mission.trim().to_string();
                // Wire mission into loop runner (§19 / T-COO-12)
                if let Ok(mut runner) = self.loop_runner.lock() {
                    runner.set_mission(input.mission.clone());
                }
                let output =
                    cooboploop_mod::execute_cooboploop_set_mission(input, &self.mission).await;
                // Persist durably (Fix 13): the mission survives restarts only
                // if the store write succeeds; surface storage failures honestly.
                let persisted = if mission_name.is_empty() {
                    Ok(())
                } else {
                    self.mission_store.save(&mission_name)
                };
                if let Err(error) = persisted {
                    return Ok(ToolOutput::error(format!(
                        "Mission set in memory but persistence failed: {error}"
                    )));
                }
                Ok(output)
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
            "cooboploop_approve_action" => {
                let input: serde_json::Value = serde_json::from_value(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let action_id = input
                    .get("action_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                Ok(cooboploop_mod::execute_approve_action(
                    action_id,
                    &self.queue,
                    &self.human_handler,
                )
                .await)
            }
            "cooboploop_reject_proposal" => {
                let input: serde_json::Value = serde_json::from_value(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let proposal_id = input
                    .get("proposal_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                Ok(cooboploop_mod::execute_reject_proposal(
                    proposal_id,
                    &self.queue,
                    &self.human_handler,
                )
                .await)
            }
            "cooboploop_review_opportunity" => {
                use crate::scheduler::cooboploop::opportunity::{
                    IntakeDecision, OpportunityIntake,
                };
                let input: serde_json::Value = serde_json::from_value(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let opportunity_id = input
                    .get("opportunity_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                let approve = input
                    .get("approve")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                // G11: record the review decision in the shared human-action
                // handler so the audit log accumulates real history.
                let dispatch_result = {
                    let mut handler = match self.human_handler.lock() {
                        Ok(guard) => guard,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    handler.dispatch(
                        crate::scheduler::cooboploop::human::HumanAction::ReviewOpportunity {
                            opportunity_id: opportunity_id.clone(),
                            approved: approve,
                        },
                        "human",
                        None,
                        None,
                    )
                };
                tracing::debug!(
                    dispatch_result = %dispatch_result,
                    "review_opportunity recorded in shared human action handler"
                );
                // Review opportunity (Fix 17c): approve enqueues the derived
                // goal, reject drops it; both paths record the decision in
                // opportunity_intake_results so the state is durable.
                let removed = {
                    let mut pending = match self.pending_opportunities.lock() {
                        Ok(guard) => guard,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    pending
                        .iter()
                        .position(|result| result.opportunity_id == opportunity_id)
                        .map(|index| pending.remove(index))
                };
                let message = match removed {
                    Some(result) => {
                        let decision_label = match result.decision {
                            IntakeDecision::Accept => "accepted",
                            IntakeDecision::Defer => "deferred",
                            IntakeDecision::Reject => "rejected",
                        };
                        let persisted_decision = if approve { decision_label } else { "rejected" };
                        let mut message = if approve {
                            // Convert the approved intake result into a queue
                            // goal against a snapshot of the current queue
                            // (same pattern as the intake wiring in autonomy.rs).
                            let current_goals: Vec<crate::scheduler::cooboploop::queue::AgentGoal> = {
                                let queue_guard = match self.queue.lock() {
                                    Ok(guard) => guard,
                                    Err(poisoned) => poisoned.into_inner(),
                                };
                                queue_guard.iter().cloned().collect()
                            };
                            match OpportunityIntake::intake_result_to_goal(&result, &current_goals)
                            {
                                Some(goal) => {
                                    let mut queue_guard = match self.queue.lock() {
                                        Ok(guard) => guard,
                                        Err(poisoned) => poisoned.into_inner(),
                                    };
                                    match queue_guard.enqueue(&goal) {
                                        Ok(()) => format!(
                                            "opportunity_approved: {opportunity_id} enqueued (decision {decision_label})"
                                        ),
                                        Err(error) => format!(
                                            "opportunity_approval_failed: {opportunity_id}: {error}"
                                        ),
                                    }
                                }
                                None => format!(
                                    "opportunity_approval_failed: {opportunity_id}: intake decision produced no goal"
                                ),
                            }
                        } else {
                            format!("opportunity_rejected: {opportunity_id} recorded as rejected")
                        };
                        // Persist the review decision; surface failures honestly.
                        if let Err(error) = {
                            let store = match self.opportunity_store.lock() {
                                Ok(guard) => guard,
                                Err(poisoned) => poisoned.into_inner(),
                            };
                            store.mark_reviewed(&opportunity_id, persisted_decision)
                        } {
                            message = format!("{message}; persistence failed: {error}");
                        }
                        message
                    }
                    None => {
                        // Not pending in memory: check the persisted table so a
                        // repeat review is reported idempotently instead of
                        // silently changing state.
                        let lookup = {
                            let store = match self.opportunity_store.lock() {
                                Ok(guard) => guard,
                                Err(poisoned) => poisoned.into_inner(),
                            };
                            store.has_record(&opportunity_id)
                        };
                        match lookup {
                            Ok(true) => format!(
                                "opportunity_already_reviewed: {opportunity_id} has a recorded decision; no state change"
                            ),
                            Ok(false) => format!(
                                "opportunity_not_found: opportunity {opportunity_id} is not pending review"
                            ),
                            Err(error) => {
                                format!("opportunity_review_failed: {opportunity_id}: {error}")
                            }
                        }
                    }
                };
                Ok(ToolOutput::success(serde_json::json!({
                    "message": message,
                    "opportunity_id": opportunity_id,
                    "approved": approve,
                })))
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
            "cooboploop_interrupt_execution" => {
                let input: serde_json::Value = serde_json::from_value(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let reason = input
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unspecified");
                Ok(cooboploop_mod::execute_interrupt_execution(
                    reason,
                    &self.queue,
                    &self.loop_runner,
                    &self.human_handler,
                )
                .await)
            }
            "cooboploop_set_strategic_status" => {
                let input: serde_json::Value = serde_json::from_value(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let objective_id = input
                    .get("objective_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let status = input
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("active");
                Ok(cooboploop_mod::execute_set_strategic_status(
                    objective_id,
                    status,
                    &self.strategic_registry,
                    &self.human_handler,
                    &self.loop_runner,
                )
                .await)
            }
            "cooboploop_provide_knowledge" => {
                let input: serde_json::Value = serde_json::from_value(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                let content = input
                    .get("content")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                Ok(cooboploop_mod::execute_provide_knowledge(content, &self.human_handler).await)
            }
            _ => Err(HandlerError::ToolNotFound(name.to_string())),
        }
    }
}
