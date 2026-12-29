// src/experience/mod.rs
//! Experience System - Per Architecture §2.1, §5, §07, §22
//!
//! The Experience System is the foundation of learning.
//! It records events, observations, actions, outcomes, and environmental changes.

use crate::experience::types::ExperienceScore;
use crate::experience::types::context::ExperienceContext;
use crate::experience::types::experience::{Experience, ExperienceType};
use crate::experience::types::maturity::KnowledgeMaturity;
use crate::experience::types::outcome::{ExperienceOutcome, OutcomeKind};
use std::collections::HashMap;
use uuid::Uuid;

pub mod bus;
pub mod coordinator;
pub mod encounter_recorder;
pub mod event_handler;

pub mod events;

pub mod evolution;
pub mod exploration;
pub mod hypothesis;

pub mod integration;

pub mod layout;
pub mod metrics;
pub mod observer; // Observer trait + concrete implementations
pub mod pattern_discovery;
pub mod queue;

pub mod reflection;
pub mod repository;

pub mod reputation;

pub mod scheduler;
pub mod scorer;
pub mod types;
pub mod worker;
pub mod worker_manager;

// Re-export the async persistence function so callers can save experiences
// to the database without reaching into the repository module directly.
pub use repository::save_experience;

/// Tri-state outcome of a research operation (research_engine.md Rule 7,
/// L362: outcome is "solved" | "partial" | "failed").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResearchOutcome {
    /// Research answered the query with sufficient confidence to promote.
    Solved,
    /// Research produced findings but did not fully answer the query.
    Partial,
    /// Research produced no usable answer.
    Failed,
}

impl ResearchOutcome {
    /// The canonical lowercase wire spelling of this outcome.
    pub fn as_str(&self) -> &'static str {
        match self {
            ResearchOutcome::Solved => "solved",
            ResearchOutcome::Partial => "partial",
            ResearchOutcome::Failed => "failed",
        }
    }

    /// The experience-system outcome kind this research outcome maps to.
    /// Solved is a full success, Partial stays distinguishable from Failed,
    /// so the experience engine no longer collapses research to binary.
    pub fn outcome_kind(&self) -> OutcomeKind {
        match self {
            ResearchOutcome::Solved => OutcomeKind::Success,
            ResearchOutcome::Partial => OutcomeKind::Partial,
            ResearchOutcome::Failed => OutcomeKind::Failure,
        }
    }
}

impl std::fmt::Display for ResearchOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<&str> for ResearchOutcome {
    fn from(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "solved" | "success" | "found" => ResearchOutcome::Solved,
            "partial" => ResearchOutcome::Partial,
            _ => ResearchOutcome::Failed,
        }
    }
}

impl From<String> for ResearchOutcome {
    fn from(value: String) -> Self {
        ResearchOutcome::from(value.as_str())
    }
}

/// Evidence-packet counts carried by a research experience (Rule 7).
#[derive(Debug, Clone, Copy, Default)]
pub struct ResearchEvidenceCounts {
    /// Number of validated findings in the evidence packet.
    pub findings: usize,
    /// Number of sources in the evidence packet.
    pub sources: usize,
    /// Number of detected contradictions.
    pub contradictions: usize,
}

/// Full field set for recording a research experience (research_engine.md
/// L358-366: context {query, sources_used[], mode, duration}, tri-state
/// outcome, score/confidence from the evidence packet). `Default` reproduces
/// the legacy recording behavior, so callers that only know
/// query/sources/mode/duration/outcome keep working unchanged.
#[derive(Debug, Clone)]
pub struct ResearchExperienceOptions {
    /// The research query.
    pub query: String,
    /// Source URLs actually used (Rule 7 "sources used").
    pub source_urls: Vec<String>,
    /// Research mode (quick/deep/auto, or a routing-chain name).
    pub mode: String,
    /// Wall-clock duration of the research operation.
    pub duration: std::time::Duration,
    /// Tri-state outcome of the operation.
    pub outcome: ResearchOutcome,
    /// Confidence from the evidence packet; `None` keeps the legacy 0.5.
    pub confidence: Option<f32>,
    /// Evidence-packet counts; `None` keeps the legacy source-count behavior.
    pub evidence_counts: Option<ResearchEvidenceCounts>,
}

impl Default for ResearchExperienceOptions {
    fn default() -> Self {
        Self {
            query: String::new(),
            source_urls: Vec::new(),
            mode: String::new(),
            duration: std::time::Duration::ZERO,
            outcome: ResearchOutcome::Failed,
            confidence: None,
            evidence_counts: None,
        }
    }
}

/// Maximum title length for research experiences (spec L363: truncated query).
const TITLE_MAX_CHARS: usize = 80;

/// Legacy default confidence kept when no evidence packet is supplied.
const DEFAULT_RESEARCH_CONFIDENCE: f32 = 0.5;

/// Truncate a title to at most `max_chars` characters, marking the cut with
/// an ASCII ellipsis so the result never splits a multi-byte character.
fn truncate_title(title: &str, max_chars: usize) -> String {
    if title.chars().count() <= max_chars {
        return title.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let truncated: String = title.chars().take(keep).collect();
    format!("{truncated}...")
}

/// Record a research experience (legacy five-argument form).
///
/// Backward-compatible entry point kept for callers that predate the
/// evidence-packet API (research_engine.md Rule 7). The outcome string is
/// mapped to the tri-state [`ResearchOutcome`], the title is truncated,
/// source URLs are embedded, and the Rule 7 context/metadata fields are
/// populated. Confidence stays at the legacy 0.5 default because this form
/// receives no evidence packet; callers that have one use
/// [`record_research_with_evidence`].
pub fn record_research(
    query: String,
    sources: Vec<String>,
    mode: String,
    duration: std::time::Duration,
    outcome: String,
) -> Experience {
    let outcome = ResearchOutcome::from(outcome.as_str());
    let options = ResearchExperienceOptions {
        query,
        source_urls: sources,
        mode,
        duration,
        outcome,
        confidence: None,
        evidence_counts: None,
    };
    record_research_with_evidence(options)
}

/// Record a research experience with the full Rule 7 field set.
///
/// Unlike [`record_research`], this form receives the evidence-packet derived
/// confidence and counts, so the recorded experience carries a real score and
/// confidence instead of the legacy constants.
pub fn record_research_with_evidence(options: ResearchExperienceOptions) -> Experience {
    let ResearchExperienceOptions {
        query,
        source_urls,
        mode,
        duration,
        outcome,
        confidence,
        evidence_counts,
    } = options;
    let experience_id = Uuid::new_v4();
    let title = truncate_title(&format!("Research: {query}"), TITLE_MAX_CHARS);
    let outcome_label = outcome.as_str();
    let confidence_value = confidence.unwrap_or(DEFAULT_RESEARCH_CONFIDENCE);
    let evidence_count = evidence_counts
        .map(|counts| counts.findings)
        .unwrap_or(source_urls.len());
    let duration_ms = duration.as_millis();

    // Rule 7 context fields: the spec asks for {query, sources_used[], mode,
    // duration}. ExperienceContext has typed slots for the query and the
    // result count; sources_used, mode and duration ride in the metadata map,
    // which survives the storage round-trip alongside the layout fields.
    let mut metadata: HashMap<String, String> = HashMap::new();
    metadata.insert("query".to_string(), query.clone());
    metadata.insert("mode".to_string(), mode.clone());
    metadata.insert("outcome".to_string(), outcome_label.to_string());
    metadata.insert("duration_ms".to_string(), duration_ms.to_string());
    metadata.insert("confidence".to_string(), confidence_value.to_string());
    metadata.insert(
        "sources_used".to_string(),
        serde_json::to_string(&source_urls).unwrap_or_else(|e| {
            tracing::debug!("failed to serialize source URLs for research metadata: {e}");
            "[]".to_string()
        }),
    );

    // Source URLs are embedded as first-class results, not just a count.
    let results = if source_urls.is_empty() {
        vec!["0 sources found".to_string()]
    } else {
        source_urls.clone()
    };

    let description = format!(
        "Research query='{}' mode='{}' sources={} duration={}ms outcome='{}'",
        query,
        mode,
        source_urls.len(),
        duration_ms,
        outcome_label
    );

    let experience = Experience {
        id: experience_id,
        timestamp: chrono::Utc::now(),
        observation_ids: Vec::new(),
        experience_type: ExperienceType::Custom("research".to_string()),
        title,
        description,
        context: ExperienceContext {
            user_query: Some(query.clone()),
            search_query: Some(query.clone()),
            results_count: Some(source_urls.len()),
            source: Some(format!("research:{mode}")),
            ..Default::default()
        },
        outcome: ExperienceOutcome {
            kind: outcome.outcome_kind(),
            message: Some(outcome_label.to_string()),
            error: None,
            duration_ms: Some(duration_ms as u64),
        },
        // The evidence packet's confidence drives both the experience
        // confidence and the score; novelty has no signal on this path and
        // stays 0.0 rather than being invented.
        score: confidence.map(|value| ExperienceScore {
            importance: value,
            confidence: value,
            novelty: 0.0,
            reliability: value,
        }),
        encounter_ids: Vec::new(),
        maturity: KnowledgeMaturity::Emerging,
        confidence: confidence_value,
        lessons_learned: Vec::new(),
        objective: query.clone(),
        // §15 / T10.2: the research premise the call operates under — the
        // query is posed in a mode that assumes answerable sources exist.
        // Derived from the function's real inputs (query, mode).
        initial_assumptions: vec![format!(
            "premise: query '{query}' posed in '{mode}' mode assumes answerable sources exist"
        )],
        plan: format!("Research mode: {mode}"),
        actions: vec!["query_sources".to_string()],
        tools_used: vec!["research_pipeline".to_string()],
        results,
        failures: Vec::new(),
        // §15 / T10.8 provenance: the research path receives no correction
        // data and cannot take a caller-supplied channel without changing its
        // signature for out-of-scope callers. Corrections are recorded by the
        // execution and loop paths: execution_result_to_experience (confidence
        // correction), the loop's record_experience (evaluation corrections),
        // and the learning skill's caller-supplied "corrections" parameter.
        corrections: Vec::new(),
        successful_strategies: Vec::new(),
        unsuccessful_strategies: Vec::new(),
        discovered_constraints: Vec::new(),
        discovered_capabilities: Vec::new(),
        final_outcome: outcome_label.to_string(),
        evidence_count,
        evidence_ids: Vec::new(),
        tags: vec![
            "research".to_string(),
            mode.clone(),
            outcome_label.to_string(),
        ],
        committed: true,
        archived: false,
        archived_at: None,
        metadata,
    };
    tracing::info!(
        experience_id = %experience_id,
        experience_type = ?experience.experience_type,
        "Research experience recorded"
    );
    experience
}
