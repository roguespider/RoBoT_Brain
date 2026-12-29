//! src/research/chains.rs
//! Use-case routing chains (research_engine.md L163-186).
//!
//! The spec documents seven ordered tool sequences that route a research intent
//! across the per-source adapters: market intelligence, academic workflow,
//! financial research, social listening, link rescue, research assistant, and
//! location research. This module implements each chain as data (an ordered
//! list of MCP tool names) and executes them by calling the bridge execute
//! functions directly, so a single `research(query, chain=...)` call runs the
//! documented sequence end-to-end.
//!
//! Why the bridge functions are called directly instead of routing back through
//! `SearchToolsHandler::execute_tool`: the handler dispatches "research" to
//! `search::execute_research`, which routes chains here; if a chain step
//! re-entered the handler, the handler's hidden future type would contain
//! itself (execute_tool -> execute_research -> execute_chain -> execute_tool),
//! and rustc rejects that recursive async type with E0391 ("cycle detected
//! when computing type"). The bridge functions are leaves - they never dispatch
//! back into the handler - so calling them directly keeps the async type graph
//! acyclic while performing exactly the argument parsing and error mapping the
//! handler arms perform.
//!
//! Steps whose required parameters cannot be derived from the request (for
//! example `search_telegram` needs a channel name the research request does
//! not carry) are reported as skipped with an explicit reason rather than
//! being fabricated (Rule 6: graceful degradation, Rule 9: no invented data).
//! Every chain run records a Rule 7 research experience and persists it.

use std::sync::Arc;
use std::time::Instant;

use crate::api::bridge::tools::ToolOutput;
use crate::api::bridge::tools::search;
use crate::api::mcp::McpContext;
use crate::experience::{
    ResearchEvidenceCounts, ResearchExperienceOptions, ResearchOutcome,
    record_research_with_evidence,
};

/// The seven documented chains, in spec order (research_engine.md L163-186).
/// Each entry is (canonical id, ordered MCP tool names). The spec's
/// "extract_content" step is the `web_extract` tool.
const CHAINS: &[(&str, &[&str])] = &[
    (
        "market_intelligence",
        &[
            "detect_trends",
            "search_reddit",
            "search_hackernews",
            "search_news",
        ],
    ),
    (
        "academic_workflow",
        &[
            "search_preprints",
            "search_datasets",
            "find_counter_arguments",
            "validate_bibliography",
        ],
    ),
    (
        "financial_research",
        &["search_sec_filings", "web_extract", "score_reliability"],
    ),
    (
        "social_listening",
        &[
            "search_bluesky",
            "search_telegram",
            "search_mastodon",
            "search_vk",
        ],
    ),
    ("link_rescue", &["resurrect_dead_link", "web_extract"]),
    (
        "research_assistant",
        &[
            "web_search",
            "web_extract",
            "score_reliability",
            "find_counter_arguments",
            "verify_citations",
            "format_citations",
        ],
    ),
    ("location_research", &["search_osm", "web_extract"]),
];

/// Normalize a user-supplied chain name: lowercase, alphanumeric runs joined by
/// single underscores, no leading/trailing underscores. This makes "Market
/// intelligence", "market-intelligence", "MARKET_INTELLIGENCE" and
/// "market_intelligence" all resolve to the same canonical chain.
fn normalize_chain_name(name: &str) -> String {
    let mut normalized = String::new();
    let mut pending_separator = true;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            normalized.push(ch.to_ascii_lowercase());
            pending_separator = false;
        } else if !pending_separator {
            normalized.push('_');
            pending_separator = true;
        }
    }
    while normalized.ends_with('_') {
        normalized.pop();
    }
    normalized
}

/// Resolve a user-supplied chain name to its canonical id.
fn resolve_chain(name: &str) -> Option<&'static str> {
    let normalized = normalize_chain_name(name);
    CHAINS
        .iter()
        .find(|(id, _)| *id == normalized)
        .map(|(id, _)| *id)
}

/// The ordered tool sequence of a resolved chain.
fn chain_steps(chain_id: &str) -> &'static [&'static str] {
    CHAINS
        .iter()
        .find(|(id, _)| *id == chain_id)
        .map(|(_, steps)| *steps)
        .unwrap_or(&[])
}

/// Canonical chain ids, for error messages.
fn chain_names() -> Vec<&'static str> {
    CHAINS.iter().map(|(id, _)| *id).collect()
}

/// Whether a string is an HTTP(S) URL.
fn looks_like_url(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.starts_with("http://") || trimmed.starts_with("https://")
}

/// Whether a string is a DOI-shaped identifier (starts with "10." and contains
/// a slash, the Crossref/NPM DOI syntax).
fn looks_like_doi(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.starts_with("10.") && trimmed.contains('/')
}

/// Accumulated state threaded through a chain run: the source URLs collected
/// from step outputs and the per-step result records for the report.
#[derive(Default)]
struct ChainState {
    urls: Vec<String>,
    steps: Vec<serde_json::Value>,
}

impl ChainState {
    /// Record one step outcome.
    fn push_step(&mut self, index: usize, tool: &str, status: &str, detail: serde_json::Value) {
        self.steps.push(serde_json::json!({
            "index": index,
            "tool": tool,
            "status": status,
            "detail": detail,
        }));
    }

    /// Whether a step ran without an execution error.
    fn has_ok_step(&self) -> bool {
        self.steps
            .iter()
            .any(|step| step.get("status").and_then(|s| s.as_str()) == Some("ok"))
    }

    /// Whether any step ended in an execution error.
    fn has_error_step(&self) -> bool {
        self.steps
            .iter()
            .any(|step| step.get("status").and_then(|s| s.as_str()) == Some("error"))
    }

    /// Whether every planned step was skipped for lack of derivable parameters.
    fn all_steps_skipped(&self) -> bool {
        !self.steps.is_empty()
            && self
                .steps
                .iter()
                .all(|step| step.get("status").and_then(|s| s.as_str()) == Some("skipped"))
    }
}

/// Recursively collect every "url"/"source_url" string value in a JSON payload,
/// de-duplicated, so later steps (web_extract, score_reliability) can consume
/// what earlier steps produced.
fn collect_urls(value: &serde_json::Value, collected: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, child) in map {
                if (key == "url" || key == "source_url") && let Some(text) = child.as_str() {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() && !collected.iter().any(|u| u == trimmed) {
                        collected.push(trimmed.to_string());
                    }
                }
                collect_urls(child, collected);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                collect_urls(item, collected);
            }
        }
        _ => {}
    }
}

/// Build the JSON arguments for one chain step. `None` means the step's
/// required parameters cannot be derived from the request or the outputs of
/// preceding steps; the executor then records the step as skipped instead of
/// inventing parameter values.
fn step_args(tool: &str, query: &str, state: &ChainState) -> Option<serde_json::Value> {
    let query_args = serde_json::json!({ "query": query });
    match tool {
        // Tools whose only required input is the research query.
        "web_search"
        | "search_hackernews"
        | "search_news"
        | "search_mastodon"
        | "search_vk"
        | "search_preprints"
        | "search_datasets"
        | "find_counter_arguments" => Some(query_args),
        // Adapter inputs carrying an optional filter field: the chain has no
        // value for the filter, so it passes an explicit JSON null (which
        // deserializes to None) rather than omitting the field or inventing a
        // value (Rule 9: no invented data).
        "search_reddit" => Some(serde_json::json!({ "query": query, "subreddit": null })),
        "search_bluesky" => Some(serde_json::json!({ "query": query, "sort": null })),
        "search_osm" => Some(serde_json::json!({ "query": query, "location": null })),
        "search_sec_filings" => Some(serde_json::json!({ "query": query, "filing_type": null })),
        // detect_trends selects platforms, not a query. The chain has no
        // client-supplied platform selection, so it uses every platform the
        // tool documents as supported (hackernews, reddit).
        "detect_trends" => Some(serde_json::json!({ "platforms": ["hackernews", "reddit"] })),
        // Tools that consume a URL: derive it from the request when the request
        // itself carries one, otherwise from the URLs earlier steps produced.
        "web_extract" | "resurrect_dead_link" => {
            if looks_like_url(query) {
                Some(serde_json::json!({ "url": query.trim() }))
            } else {
                state
                    .urls
                    .first()
                    .map(|url| serde_json::json!({ "url": url }))
            }
        }
        // score_reliability consumes the URLs collected so far.
        "score_reliability" => {
            if state.urls.is_empty() {
                None
            } else {
                Some(serde_json::json!({ "urls": state.urls }))
            }
        }
        // verify_citations / validate_bibliography / format_citations need a
        // DOI. The only DOI the chain can honestly derive is one the request
        // itself carries; URLs are not DOIs and are never passed as such.
        "verify_citations" => {
            if looks_like_doi(query) {
                Some(serde_json::json!({ "references": [query.trim()] }))
            } else {
                None
            }
        }
        "validate_bibliography" => {
            if looks_like_doi(query) {
                Some(serde_json::json!({ "bibliography": [query.trim()] }))
            } else {
                None
            }
        }
        "format_citations" => {
            if looks_like_doi(query) {
                Some(serde_json::json!({ "doi": query.trim(), "format": "apa" }))
            } else {
                None
            }
        }
        // search_telegram requires a channel name; a research request carries
        // none, so the step is reported skipped rather than guessing one.
        "search_telegram" => None,
        _ => None,
    }
}

/// The skip reason recorded for a step whose parameters could not be derived.
fn skip_reason(tool: &str) -> serde_json::Value {
    serde_json::json!({
        "reason": format!(
            "step '{tool}' requires parameters (channel, DOI or URL) that the research request does not carry; call the tool directly to supply them"
        )
    })
}

/// Deserialize one chain step's JSON arguments into the bridge function's input
/// type and run it, mapping both deserialization and execution failures to a
/// plain string error. The generic shape lets every arm of `execute_step`
/// share one execution path while each bridge function's concrete input type
/// is inferred from the function pointer.
async fn run_step<I, F, Fut>(
    tool: &str,
    args: serde_json::Value,
    run: F,
) -> Result<ToolOutput, String>
where
    I: serde::de::DeserializeOwned,
    F: FnOnce(I) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<ToolOutput>>,
{
    let input: I = serde_json::from_value(args)
        .map_err(|err| format!("invalid arguments for chain step '{tool}': {err}"))?;
    run(input)
        .await
        .map_err(|err| format!("chain step '{tool}' failed: {err}"))
}

/// Execute one chain step by calling the bridge function registered for its
/// tool name. Every tool referenced by a documented chain has a bridge function
/// here; `search_telegram` is the one chain step whose required parameters (a
/// channel name) cannot be derived from a research request, so `step_args`
/// skips it before this dispatcher is reached. The fallback arm keeps an
/// unresolvable tool name an explicit error instead of silent success.
async fn execute_step(tool: &str, args: serde_json::Value) -> Result<ToolOutput, String> {
    match tool {
        "web_search" => run_step(tool, args, search::execute_web_search).await,
        "web_extract" => run_step(tool, args, search::execute_web_extract).await,
        "search_reddit" => run_step(tool, args, search::execute_search_reddit).await,
        "search_hackernews" => run_step(tool, args, search::execute_search_hackernews).await,
        "search_news" => run_step(tool, args, search::execute_search_news).await,
        "search_bluesky" => run_step(tool, args, search::execute_search_bluesky).await,
        "search_mastodon" => run_step(tool, args, search::execute_search_mastodon).await,
        "search_vk" => run_step(tool, args, search::execute_search_vk).await,
        "search_preprints" => run_step(tool, args, search::execute_search_preprints).await,
        "search_datasets" => run_step(tool, args, search::execute_search_datasets).await,
        "search_osm" => run_step(tool, args, search::execute_search_osm).await,
        "search_sec_filings" => run_step(tool, args, search::execute_search_sec_filings).await,
        "find_counter_arguments" => {
            run_step(tool, args, search::execute_find_counter_arguments).await
        }
        "detect_trends" => run_step(tool, args, search::execute_detect_trends).await,
        "resurrect_dead_link" => run_step(tool, args, search::execute_resurrect_dead_link).await,
        "verify_citations" => run_step(tool, args, search::execute_verify_citations).await,
        "validate_bibliography" => {
            run_step(tool, args, search::execute_validate_bibliography).await
        }
        "format_citations" => run_step(tool, args, search::execute_format_citations).await,
        "score_reliability" => run_step(tool, args, search::execute_score_reliability).await,
        _ => Err(format!(
            "no bridge function is registered for chain step '{tool}'"
        )),
    }
}

/// Execute a use-case routing chain end-to-end by calling the bridge functions
/// for each step directly (see the module header for why the handler dispatch
/// is not re-entered) and return the JSON report described in the module header.
pub async fn execute_chain(
    context: Arc<McpContext>,
    chain: &str,
    query: &str,
) -> serde_json::Value {
    let Some(chain_id) = resolve_chain(chain) else {
        return serde_json::json!({
            "success": false,
            "error": format!(
                "unknown chain '{chain}'; available chains: {}",
                chain_names().join(", ")
            ),
        });
    };
    let started = Instant::now();
    let steps = chain_steps(chain_id);
    let mut state = ChainState::default();

    for (index, tool) in steps.iter().enumerate() {
        match step_args(tool, query, &state) {
            Some(args) => match execute_step(tool, args).await {
                Ok(output) => {
                    collect_urls(&output.data, &mut state.urls);
                    let status = if output.success { "ok" } else { "error" };
                    let detail = if output.success {
                        serde_json::json!({ "payload": output.data })
                    } else {
                        serde_json::json!({ "error": output.error.unwrap_or_else(|| "tool reported failure".to_string()) })
                    };
                    state.push_step(index, tool, status, detail);
                }
                Err(err) => {
                    state.push_step(index, tool, "error", serde_json::json!({ "error": err }));
                }
            },
            None => {
                state.push_step(index, tool, "skipped", skip_reason(tool));
            }
        }
    }

    // Rule 7 (research_engine.md L212-215): every research operation records an
    // experience. A chain run is a research operation; its outcome is derived
    // from the step statuses.
    let outcome = if state.all_steps_skipped() || !state.has_ok_step() {
        ResearchOutcome::Failed
    } else if state.has_error_step()
        || state
            .steps
            .iter()
            .any(|step| step.get("status").and_then(|s| s.as_str()) == Some("skipped"))
    {
        ResearchOutcome::Partial
    } else {
        ResearchOutcome::Solved
    };
    // Evidence-derived confidence and counts (RE FIX 6): the chain's own step
    // statuses are the evidence signal — the fraction of executed (non-skipped)
    // steps that returned data without error grades confidence, the collected
    // URLs are the packet's sources, and error steps are the failures. Nothing
    // is invented: a chain with no executed step records confidence 0.0 rather
    // than the neutral default.
    let ran_steps = state
        .steps
        .iter()
        .filter(|step| {
            matches!(
                step.get("status").and_then(|s| s.as_str()),
                Some("ok") | Some("error")
            )
        })
        .count();
    let ok_steps = state
        .steps
        .iter()
        .filter(|step| step.get("status").and_then(|s| s.as_str()) == Some("ok"))
        .count();
    let error_steps = state
        .steps
        .iter()
        .filter(|step| step.get("status").and_then(|s| s.as_str()) == Some("error"))
        .count();
    let confidence = if ran_steps > 0 {
        (ok_steps as f32 / ran_steps as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let evidence_counts = Some(ResearchEvidenceCounts {
        findings: ok_steps,
        sources: state.urls.len(),
        contradictions: error_steps,
    });
    let experience = record_research_with_evidence(ResearchExperienceOptions {
        query: query.to_string(),
        source_urls: state.urls.clone(),
        mode: format!("chain:{chain_id}"),
        duration: started.elapsed(),
        outcome,
        confidence: Some(confidence),
        evidence_counts,
    });
    if let Err(err) =
        crate::experience::save_experience(context.database.clone(), &experience).await
    {
        tracing::warn!(
            experience_id = %experience.id,
            error = %err,
            "Failed to persist chain research experience"
        );
    }

    let executed = state
        .steps
        .iter()
        .filter(|step| step.get("status").and_then(|s| s.as_str()) != Some("skipped"))
        .count();
    serde_json::json!({
        "chain": chain_id,
        "query": query,
        "planned_steps": steps.len(),
        "executed_steps": executed,
        "all_steps_succeeded": state.has_ok_step() && !state.has_error_step(),
        "outcome": outcome.as_str(),
        "steps": state.steps,
        "urls_collected": state.urls.len(),
        "sources": state.urls,
        "experience_id": experience.id.to_string(),
        "duration_ms": started.elapsed().as_millis(),
    })
}
