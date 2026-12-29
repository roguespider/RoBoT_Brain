//! Human-gated action tools: approve, reject, and provide knowledge.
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
    pub(super) async fn execute_human_action_tools(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> Result<ToolOutput, HandlerError> {
        match name {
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
