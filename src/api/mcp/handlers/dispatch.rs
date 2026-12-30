// src/api/mcp/handlers/dispatch.rs
//! Tool-call dispatch choke point, split out of `handlers/mod.rs`
//! (LARGE_FILE_REFACTOR.md directory-module pattern): the cognitive-trace
//! emission and security authorization gate around every invocation,
//! handler routing, and the persistent event-store trace writer.

use crate::common::data_contracts::context_packet::ContextPacket;
use crate::common::data_contracts::contract_validator::ContractValidator;
use crate::common::data_contracts::learning_update::{LearningAction, LearningUpdate};
use crate::common::data_contracts::observation::Observation;
use crate::common::data_contracts::reflection::Reflection;
use crate::common::data_contracts::result_contract::ResultRecord;

use super::collection::ToolHandlerCollection;
use super::types::{HandlerError, ToolHandler};

impl ToolHandlerCollection {
    /// Call a tool by name with arguments.
    ///
    /// Every invocation is traced as a cognitive event (Architecture §27.10
    /// Trace Storage): a `tool.called` event is recorded before dispatch and a
    /// `tool.completed` / `tool.failed` event after, all sharing one
    /// correlation ID so `replay_trace` can reconstruct the invocation.
    pub async fn call_tool(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> Result<crate::api::bridge::tools::ToolOutput, HandlerError> {
        let correlation_id = uuid::Uuid::new_v4().to_string();
        // Chapter 5 data contracts on the live request path (Chapter 5.3 core
        // cognitive object chain). The Observation contract is produced for
        // every tool invocation (Chapter 5.4, lifecycle step 1) and consumed
        // by the ContextPacket assembled for this request (Chapter 5.5,
        // lifecycle step 2).
        let observation =
            Observation::new("mcp_dispatch", "tool_call", format!("tool_call:{name}"));
        let context_packet = ContextPacket::new(&correlation_id, format!("mcp tool call: {name}"))
            .with_observation(observation.id.clone());
        record_tool_trace(
            crate::tracing::events::CognitiveEventType::ToolCalled,
            name,
            &correlation_id,
            serde_json::json!({
                "tool": name,
                "args_size": args.to_string().len(),
                "observation_id": observation.id.clone(),
                "context_observations": context_packet.observations.len(),
            }),
        );
        // Actor identity + permission gate (Architecture §25.5/§25.6/§25.7):
        // every tool call is authorized against the caller identity registered
        // by MCP `initialize`. Unauthenticated or under-privileged callers get
        // a structured error result; the denial is trace-recorded below.
        let actor = crate::security::identity::current_actor();
        if let Err(reason) = crate::security::authorize_tool_call(&actor, name) {
            tracing::warn!(
                actor = %actor,
                tool = name,
                reason = %reason,
                "Security gate denied MCP tool call"
            );
            record_tool_trace(
                crate::tracing::events::CognitiveEventType::ToolFailed,
                name,
                &correlation_id,
                serde_json::json!({
                    "tool": name,
                    "success": false,
                    "error": reason,
                    "denied": true,
                }),
            );
            let denied: Result<crate::api::bridge::tools::ToolOutput, HandlerError> =
                Ok(crate::api::bridge::tools::ToolOutput::error(reason));
            emit_request_contracts(
                &observation,
                &context_packet,
                name,
                &correlation_id,
                &denied,
            );
            return denied;
        }
        let result = self.dispatch_tool(name, args).await;
        emit_request_contracts(
            &observation,
            &context_packet,
            name,
            &correlation_id,
            &result,
        );
        let (event_type, payload) = match &result {
            Ok(output) if output.success => (
                crate::tracing::events::CognitiveEventType::ToolCompleted,
                serde_json::json!({
                    "tool": name,
                    "success": true,
                }),
            ),
            Ok(output) => (
                crate::tracing::events::CognitiveEventType::ToolFailed,
                serde_json::json!({
                    "tool": name,
                    "success": false,
                    "error": output.error,
                }),
            ),
            Err(err) => (
                crate::tracing::events::CognitiveEventType::ToolFailed,
                serde_json::json!({
                    "tool": name,
                    "success": false,
                    "error": err.to_string(),
                }),
            ),
        };
        record_tool_trace(event_type, name, &correlation_id, payload);
        result
    }

    /// Try each handler in order. Each handler's category() identifies
    /// which subsystem processed the tool (useful for debugging).
    async fn dispatch_tool(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> Result<crate::api::bridge::tools::ToolOutput, HandlerError> {
        macro_rules! try_handler {
            ($handler:expr) => {
                if let Some(ref h) = $handler {
                    if h.tool_names().contains(&name.to_string()) {
                        tracing::debug!(
                            tool = name,
                            category = h.category(),
                            "Dispatching tool to handler"
                        );
                        return h.execute_tool(name, args).await;
                    }
                }
            };
        }

        try_handler!(self.acp);
        try_handler!(self.cooboploop);
        try_handler!(self.agent);
        try_handler!(self.experience);
        try_handler!(self.exploration);
        try_handler!(self.hypothesis);
        try_handler!(self.ingestor);
        try_handler!(self.knowledge);
        try_handler!(self.memory);
        try_handler!(self.personality);
        try_handler!(self.planner);
        try_handler!(self.reflection);
        try_handler!(self.search);
        try_handler!(self.skills);
        try_handler!(self.workflow);
        try_handler!(self.world_model);
        try_handler!(self.conversation);
        try_handler!(self.developer_interface);
        try_handler!(self.testing);

        tracing::warn!(tool = name, "Tool not found in any handler category");
        Err(HandlerError::ToolNotFound(name.to_string()))
    }
}

/// Produce the response-side Chapter 5 data contracts for one MCP tool
/// invocation and consume them on the request path:
///
/// - `ResultRecord` (Chapter 5.23) is produced from the tool outcome.
/// - `Reflection` (Chapter 5.11, lifecycle step 9) consumes the result's
///   success flag as `objective_achieved`.
/// - `LearningUpdate` (Chapter 5.12, lifecycle step 10) consumes the
///   reflection outcome as its reason.
/// - `ContractValidator` consumes every contract's metadata (version,
///   correlation id, source, confidence) and the validation outcome is
///   logged.
/// - The contract identifiers are persisted through `record_tool_trace`
///   (the existing cognitive event-store writer).
fn emit_request_contracts(
    observation: &Observation,
    context_packet: &ContextPacket,
    name: &str,
    correlation_id: &str,
    outcome: &Result<crate::api::bridge::tools::ToolOutput, HandlerError>,
) {
    let result_record = match outcome {
        Ok(output) if output.success => ResultRecord::new(
            name,
            vec![serde_json::json!({ "success": true, "data": output.data })],
        ),
        Ok(output) => ResultRecord::new(
            name,
            vec![serde_json::json!({ "success": false, "error": output.error })],
        )
        .with_error(
            output
                .error
                .clone()
                .unwrap_or_else(|| "tool reported failure".to_string()),
        ),
        Err(err) => ResultRecord::new(
            name,
            vec![serde_json::json!({ "success": false, "error": err.to_string() })],
        )
        .with_error(err.to_string()),
    };
    let reflection = Reflection::new(correlation_id, result_record.success)
        .with_tool_evaluation(format!("tool {name} success={}", result_record.success));
    let learning_update = LearningUpdate::new(
        LearningAction::UpdateConfidence,
        "mcp_tool",
        name,
        format!(
            "mcp tool invocation reflection: objective_achieved={}",
            reflection.objective_achieved
        ),
    );
    // Consume every produced contract's metadata through the validator
    // (Chapter 5.2: versioned, self-describing contracts).
    let metadatas = [
        &observation.metadata,
        &context_packet.metadata,
        &result_record.metadata,
        &reflection.metadata,
        &learning_update.metadata,
    ];
    let all_valid = metadatas.iter().all(|metadata| {
        ContractValidator::all_valid(&ContractValidator::validate_contract(
            &metadata.version,
            &metadata.correlation_id,
            &metadata.source,
            metadata.confidence,
        ))
    });
    if all_valid {
        tracing::debug!(
            observation_id = %observation.id,
            context_session = %context_packet.session_id,
            result_total = result_record.total_available,
            reflection_achieved = reflection.objective_achieved,
            learning_target = %learning_update.target_id,
            "MCP request contracts produced and validated"
        );
    } else {
        tracing::warn!(
            tool = name,
            "MCP request contract validation reported an issue"
        );
    }
}

/// Record a tool-invocation cognitive event to the persistent event store.
///
/// Best-effort: a tracing failure is logged and never fails the tool call
/// (Architecture §6.11 — observability must not break the interaction).
fn record_tool_trace(
    event_type: crate::tracing::events::CognitiveEventType,
    tool_name: &str,
    correlation_id: &str,
    payload: serde_json::Value,
) {
    let tracer = crate::tracing::events::EventTracer::new("mcp_dispatch");
    let event = crate::tracing::events::CognitiveEvent::new(
        event_type,
        "mcp_dispatch",
        "mcp",
        correlation_id,
        payload,
    );
    if let Err(e) = tracer.trace(event) {
        tracing::warn!(
            tool = tool_name,
            error = %e,
            "Failed to persist tool cognitive event"
        );
    }
}
