//! Opportunity-intake, pending-backlog, and review tools.
//!
//! Split out of the original `dispatch.rs` match (LARGE_FILE_REFACTOR.md):
//! every arm here is the verbatim body of the corresponding tool name from
//! the original 44-arm dispatch match. The handler's private fields are
//! reachable because child modules see the parent's private fields.

use crate::api::bridge::tools::cooboploop as cooboploop_mod;
use crate::api::bridge::tools::ToolOutput;
use crate::api::mcp::handlers::cooboploop_handler::CooboploopToolsHandler;
use crate::api::mcp::handlers::HandlerError;

impl CooboploopToolsHandler {
    pub(super) async fn execute_opportunity_tools(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> Result<ToolOutput, HandlerError> {
        match name {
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
                    Some(mut result) => {
                        // CoObOpLoop.md §17: human approval must produce
                        // executable work. A removed intake result can carry a
                        // non-accept decision (pending rows are Defer by
                        // construction), which intake_result_to_goal maps to
                        // GoalStatus::Deferred; select_objective skips Deferred
                        // goals forever, so approval would yield no executable
                        // work. Convert to an accepted decision on approval so
                        // the derived goal enters the queue as Queued.
                        if approve {
                            result.decision = IntakeDecision::Accept;
                        }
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
            _ => Err(HandlerError::ToolNotFound(name.to_string())),
        }
    }
}
