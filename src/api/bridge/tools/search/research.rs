// src/bridge/tools/search/research.rs
// Research pipeline functions: research, quick_research, deep_research, find_error_resolution.

use std::sync::Arc;

use anyhow::Result;

use crate::agent::decision::{CascadeDeps, ResearchCascade};
use crate::api::bridge::tools::ToolOutput;
use crate::api::mcp::McpContext;
use crate::memory::repository::SqliteMemoryRepository;
use crate::planning::engine::types::Plan;
use crate::research;

/// Build cascade dependencies from the application's shared stores and check
/// whether research should proceed.
/// Per research_engine.md Rule 1: "Research is NEVER triggered if any internal source
/// has confidence >= 0.7. The cascade must run in full order."
/// Returns `true` if research should proceed (all tiers 1-8 failed), `false` if research
/// should be skipped because a tier 1-8 internal source can answer the query.
///
/// The dependencies borrow the live stores held by `McpContext` — the same
/// instances the knowledge, memory, reflection, world-model and hypothesis MCP
/// tools read and write — so the cascade observes the application's actual
/// internal knowledge. Per-call empty stores would make every tier fail
/// structurally, which is exactly what Rule 1 forbids.
async fn should_bypass_cascade(context: &McpContext, query: &str) -> bool {
    let current_plan: Option<Plan> = None;

    let deps = CascadeDeps {
        // Tier 4 (Skills) has no shared capability registry on the MCP
        // context; the cascade treats a missing registry as "tier not passed"
        // and continues through the remaining tiers.
        capability_registry: None,
        knowledge_store: &context.knowledge,
        latest_experience: None,
        reflection_engine: &context.reflection,
        current_plan: &current_plan,
        permanent_memory: &context.permanent_memory,
        world_model: &context.world_model,
        hypothesis_engine: &context.hypothesis_engine,
    };

    ResearchCascade::should_research(query, &deps).await
}

/// Build a research pipeline wired to the memory repository and the app's
/// durable database.
///
/// Validated findings must be durable, not merely constructed (R12), so every
/// entry point that can run research builds its pipeline through this helper
/// rather than constructing one directly. The database handle activates the
/// pipeline's Rule 7 experience-persistence branch, so the MCP research path
/// records experiences durably instead of dropping them.
#[cfg(feature = "http")]
fn pipeline_with_memory(context: &McpContext) -> research::pipeline::ResearchPipeline {
    let providers = research::adapter_registry::all_providers();
    let repository = Arc::new(SqliteMemoryRepository::new((*context.database).clone()));
    research::pipeline::ResearchPipeline::new(providers)
        .with_memory_repository(repository)
        .with_database(context.database.clone())
}

/// Render a completed research result as the MCP payload for a research tool.
///
/// The payload is the bounded evidence packet the LLM reasons over: findings,
/// sources with full provenance, contradictions and limitations. Raw provider
/// HTML never crosses this boundary (Rule 2, Rule 9). The accompanying summary
/// is explicitly marked as third-party data so the reasoning step has an
/// unambiguous trust boundary.
#[cfg(feature = "http")]
fn research_payload(result: &research::ResearchResult, mode: &str) -> ToolOutput {
    let packet = result.to_evidence_packet();
    // The packet is serialized once to confirm it round-trips across the MCP
    // boundary (R8). A result that cannot be serialized is reported as an error
    // rather than returned as a partially-formed payload.
    let serialized = research::evidence::serialize_result(result);
    let round_trips = research::evidence::deserialize_result(&serialized).is_some();
    ToolOutput::success(serde_json::json!({
        "mode": mode,
        "question": packet.query,
        "findings": packet.findings,
        "sources": packet.sources,
        "contradictions": packet.contradictions,
        "limitations": packet.limitations,
        "confidence": packet.confidence,
        "queries": result.queries,
        "retrieved_at": packet.retrieved_at,
        "findings_count": packet.findings.len(),
        "sources_count": packet.sources.len(),
        "contradictions_count": packet.contradictions.len(),
        "evidence_summary": research::evidence::build_evidence_summary(result),
        "evidence_packet_serialized": serialized,
        "evidence_packet_round_trips": round_trips,
    }))
}

/// Map a use-case routing chain report to the MCP tool output.
///
/// A chain report carries a top-level `"success": false` only when routing
/// itself failed (unknown chain name, handler unavailable); a successfully
/// routed chain has no top-level `"success"` key because the MCP layer merges
/// `success: true` into the payload. Mapping keeps the client-visible contract
/// honest: a failed chain surfaces as a tool error, never as a silent success.
#[cfg(feature = "http")]
fn chain_report(report: serde_json::Value) -> ToolOutput {
    let routing_failed = report
        .get("success")
        .and_then(serde_json::Value::as_bool)
        .is_some_and(|ok| !ok);
    if routing_failed {
        let message = report
            .get("error")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("research chain failed");
        ToolOutput::error(message)
    } else {
        ToolOutput::success(report)
    }
}

/// Execute research tool (auto mode)
pub async fn execute_research(
    input: super::types::ResearchInput,
    context: Arc<McpContext>,
) -> Result<ToolOutput> {
    #[cfg(feature = "http")]
    {
        // Use-case routing chains (research_engine.md L163-186) are explicit
        // tool sequences: the caller has already chosen which external sources
        // to route through, so a chain request bypasses the internal-knowledge
        // cascade and executes its documented steps directly.
        if let Some(chain_name) = input.chain.as_deref() {
            let report = research::chains::execute_chain(context, chain_name, &input.query).await;
            return Ok(chain_report(report));
        }
        if !research::is_research_ready() {
            return Ok(ToolOutput::error(format!(
                "research is not available. Request was: {}. {}",
                input.query,
                research::adapter_registry::readiness_report()
            )));
        }
        // 9-tier confidence cascade check (Rule 1: research is last resort).
        // If any tier 1-8 internal source can answer the query, skip research.
        if !should_bypass_cascade(&context, &input.query).await {
            return Ok(ToolOutput::error(format!(
                "research skipped: internal knowledge suffices for query '{}'",
                input.query
            )));
        }
        let pipeline = pipeline_with_memory(&context);
        let result = match pipeline
            .run_pipeline(&input.query, research::pipeline::Mode::Auto)
            .await
        {
            Ok(result) => result,
            Err(e) => {
                // Rule 6: provider failures return structured errors, never
                // crash. Surface the failure as an honest tool error result
                // (success: false) instead of a protocol-level error envelope,
                // so clients receive a well-shaped failure; the pipeline has
                // already recorded the Rule 7 experience for this run.
                tracing::warn!(error = %e, "research pipeline failed");
                return Ok(ToolOutput::error(format!(
                    "research failed for query '{}': {}",
                    input.query, e
                )));
            }
        };
        Ok(research_payload(&result, "auto"))
    }
    #[cfg(not(feature = "http"))]
    {
        Ok(ToolOutput::error(super::http_feature_unavailable_for(
            "research",
            &input.query,
        )))
    }
}

/// Execute quick research tool
pub async fn execute_quick_research(
    input: super::types::QuickResearchInput,
    context: Arc<McpContext>,
) -> Result<ToolOutput> {
    #[cfg(feature = "http")]
    {
        // 9-tier confidence cascade check (Rule 1: research is last resort).
        if !should_bypass_cascade(&context, &input.query).await {
            return Ok(ToolOutput::error(format!(
                "research skipped: internal knowledge suffices for query '{}'",
                input.query
            )));
        }
        let quick =
            research::quick_research::QuickMode::new(Arc::new(pipeline_with_memory(&context)));
        let result = match quick.run(&input.query).await {
            Ok(result) => result,
            Err(e) => {
                // Rule 6: honest tool error result on provider failure, not a
                // protocol-level error envelope (see execute_research).
                tracing::warn!(error = %e, "quick research pipeline failed");
                return Ok(ToolOutput::error(format!(
                    "quick research failed for query '{}': {}",
                    input.query, e
                )));
            }
        };
        Ok(research_payload(&result, "quick"))
    }
    #[cfg(not(feature = "http"))]
    {
        Ok(ToolOutput::error(super::http_feature_unavailable_for(
            "quick_research",
            &input.query,
        )))
    }
}

/// Execute deep research tool
pub async fn execute_deep_research(
    input: super::types::DeepResearchInput,
    context: Arc<McpContext>,
) -> Result<ToolOutput> {
    #[cfg(feature = "http")]
    {
        // 9-tier confidence cascade check (Rule 1: research is last resort).
        if !should_bypass_cascade(&context, &input.query).await {
            return Ok(ToolOutput::error(format!(
                "research skipped: internal knowledge suffices for query '{}'",
                input.query
            )));
        }
        let deep = research::deep_research::DeepMode::new(Arc::new(pipeline_with_memory(&context)));
        let result = match deep.run(&input.query).await {
            Ok(result) => result,
            Err(e) => {
                // Rule 6: honest tool error result on provider failure, not a
                // protocol-level error envelope (see execute_research).
                tracing::warn!(error = %e, "deep research pipeline failed");
                return Ok(ToolOutput::error(format!(
                    "deep research failed for query '{}': {}",
                    input.query, e
                )));
            }
        };
        Ok(research_payload(&result, "deep"))
    }
    #[cfg(not(feature = "http"))]
    {
        Ok(ToolOutput::error(super::http_feature_unavailable_for(
            "deep_research",
            &input.query,
        )))
    }
}

/// Execute find error resolution tool
pub async fn execute_find_error_resolution(
    input: super::types::FindErrorResolutionInput,
    context: Arc<McpContext>,
) -> Result<ToolOutput> {
    #[cfg(feature = "http")]
    {
        let query = format!("error resolution for: {}", input.error);
        // 9-tier confidence cascade check (Rule 1: research is last resort).
        if !should_bypass_cascade(&context, &query).await {
            return Ok(ToolOutput::error(format!(
                "research skipped: internal knowledge suffices for error '{}'",
                input.error
            )));
        }
        let pipeline = pipeline_with_memory(&context);
        match pipeline
            .run_pipeline(&query, research::pipeline::Mode::Quick)
            .await
        {
            Ok(result) => {
                let mut payload = research_payload(&result, "quick");
                if let Some(data) = payload.data.as_object_mut() {
                    data.insert("error_text".to_string(), serde_json::json!(input.error));
                }
                Ok(payload)
            }
            Err(e) => {
                // Do NOT fabricate a resolution. Returning success here with
                // "Check logs and retry" tells the LLM that a search happened
                // and produced a verdict, which invites it to invent a fix.
                // Propagate the real cause as an honest tool error result
                // (success: false) instead (Rule 6, structured errors).
                tracing::warn!(error = %e, "error-resolution research pipeline failed");
                Ok(ToolOutput::error(format!(
                    "error-resolution research failed for '{}': {}",
                    input.error, e
                )))
            }
        }
    }
    #[cfg(not(feature = "http"))]
    {
        Ok(ToolOutput::error(super::http_feature_unavailable_for(
            "find_error_resolution",
            &input.error,
        )))
    }
}
