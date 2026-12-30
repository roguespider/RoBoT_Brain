// src/bridge/rmcp/helpers.rs
// Helper functions for RMCP

use rmcp::model::{ContentBlock, TextContent};

use crate::api::bridge::tools::ToolOutput;
use crate::execution::workflows::enforcement::WorkflowEnforcementError;

/// Convert ToolOutput to MCP-compliant ContentBlock
pub fn tool_output_to_content(output: ToolOutput) -> ContentBlock {
    let text = if output.success {
        // Merge success flag into data so the top-level response includes
        // 'success' alongside the actual tool fields (id, found, tool, etc).
        let mut merged = output.data.clone();
        if let Some(obj) = merged.as_object_mut() {
            obj.insert("success".to_string(), serde_json::json!(true));
        }
        // Use compact format for line-based protocol
        serde_json::to_string(&merged).unwrap_or_else(|e| {
            tracing::warn!("failed to serialize tool output data: {e}");
            r#"{"success": true}"#.to_string()
        })
    } else {
        let error_msg = output
            .error
            .clone()
            .unwrap_or_else(|| "Unknown error".to_string());
        eprintln!("[RoBoT] Tool error: {}", error_msg);
        tracing::warn!("Tool execution error: {}", error_msg);
        // Use compact format for line-based protocol
        serde_json::to_string(&serde_json::json!({
            "success": false,
            "error": error_msg
        }))
        .unwrap_or_else(|e| {
            tracing::warn!("failed to serialize tool error payload: {e}");
            r#"{"success": false, "error": "Failed to serialize error"}"#.to_string()
        })
    };
    ContentBlock::Text(TextContent::new(text))
}

/// Helper function to convert enforcement error to ContentBlock
pub fn enforcement_error_to_content(error: WorkflowEnforcementError) -> ContentBlock {
    let text = serde_json::to_string(&serde_json::json!({
        "success": false,
        "error": {
            "code": error.error_code,
            "message": error.message,
            "required_action": error.required_action,
            "blocked_tools": error.tools_blocked
        },
        "hint": "Call get_workflow first, then search_memory before using other tools."
    }))
    .unwrap_or_else(|e| {
        tracing::warn!("failed to serialize enforcement error payload: {e}");
        r#"{"success": false, "error": "Enforcement error"}"#.to_string()
    });
    ContentBlock::Text(TextContent::new(text))
}
