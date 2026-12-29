//! Strategic-objective, mission, modification-boundary, and strategic-status
//! tools.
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
    pub(super) async fn execute_strategic_tools(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> Result<ToolOutput, HandlerError> {
        match name {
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
            _ => Err(HandlerError::ToolNotFound(name.to_string())),
        }
    }
}
