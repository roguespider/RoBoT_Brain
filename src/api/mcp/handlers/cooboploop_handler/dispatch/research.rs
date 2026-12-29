//! Source-discovery, research-objective, inspection, and hardware tools.
//!
//! Split out of the original `dispatch.rs` match (LARGE_FILE_REFACTOR.md):
//! every arm here is the verbatim body of the corresponding tool name from
//! the original 44-arm dispatch match. The handler's private fields are
//! reachable because child modules see the parent's private fields.

use std::sync::Arc;

use crate::api::bridge::tools::cooboploop as cooboploop_mod;
use crate::api::bridge::tools::ToolOutput;
use crate::api::mcp::handlers::cooboploop_handler::CooboploopToolsHandler;
use crate::api::mcp::handlers::HandlerError;

impl CooboploopToolsHandler {
    pub(super) async fn execute_research_tools(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> Result<ToolOutput, HandlerError> {
        match name {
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
            _ => Err(HandlerError::ToolNotFound(name.to_string())),
        }
    }
}
