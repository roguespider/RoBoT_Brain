//! Loop-lifecycle, idle-reevaluation, autonomous-mode, interrupt, and
//! post-task-evaluation tools.
//!
//! Split out of the original `dispatch.rs` match (LARGE_FILE_REFACTOR.md):
//! every arm here is the verbatim body of the corresponding tool name from
//! the original 44-arm dispatch match. The handler's private fields are
//! reachable because child modules see the parent's private fields.

use crate::api::bridge::tools::ToolOutput;
use crate::api::bridge::tools::cooboploop as cooboploop_mod;
use crate::api::mcp::handlers::HandlerError;
use crate::api::mcp::handlers::cooboploop_handler::CooboploopToolsHandler;

impl CooboploopToolsHandler {
    pub(super) async fn execute_loop_control_tools(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> Result<ToolOutput, HandlerError> {
        match name {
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
            "cooboploop_set_autonomous_mode" => {
                let input: cooboploop_mod::CooboploopSetAutonomousModeInput =
                    serde_json::from_value(args)
                        .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                // G11 / doc §16: pass the shared human-action handler so the
                // PauseAutonomous audit entry reaches the shared audit log
                // instead of a throwaway local handler.
                Ok(cooboploop_mod::execute_cooboploop_set_autonomous_mode(
                    input,
                    &self.loop_runner,
                    &self.human_handler,
                )
                .await)
            }
            "cooboploop_get_autonomous_mode" => {
                serde_json::from_value::<cooboploop_mod::CooboploopGetAutonomousModeInput>(args)
                    .map_err(|e| HandlerError::InvalidParams(e.to_string()))?;
                Ok(cooboploop_mod::execute_cooboploop_get_autonomous_mode(&self.loop_runner).await)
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
            _ => Err(HandlerError::ToolNotFound(name.to_string())),
        }
    }
}
