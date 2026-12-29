//! Deep research mode (research_engine.md R7).
//!
//! Derives genuinely distinct sub-questions from the query, searches each
//! within a shared deadline, merges the results, and compares findings across
//! iterations so contradictions between rounds surface.
//!
//! The sub-question machinery is exposed as free functions (`generate_sub_questions`,
//! `run_deep`, `merge_rounds`) so both entry points — [`DeepMode::run`] and the
//! pipeline's `Mode::Auto` resolution — share one implementation.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::research::errors::ResearchError;
use crate::research::pipeline::{Mode, ResearchPipeline};

/// Overall budget for a deep research run (R7: up to 60 seconds).
pub const DEEP_TIMEOUT: Duration = Duration::from_secs(60);

/// Maximum sub-questions derived from one query (R7: 2-5 iterations).
pub const MAX_SUB_QUESTIONS: usize = 5;

/// Minimum sub-questions derived from one query (R7: 2-5 iterations).
///
/// Dedupe can collapse a query to fewer distinct questions (repeated conjuncts,
/// for example); generation supplements the list back up to this floor so a deep
/// run always performs at least two research rounds.
pub const MIN_SUB_QUESTIONS: usize = 2;

/// Question forms used to decompose a query into distinct angles.
///
/// Each form is a genuine, different question about the same subject — a
/// definition, a mechanism, an evaluation, a comparison, and a current-state
/// view. They are applied only when the base query is a bare topic or a single
/// question, so a conjunctive query is decomposed by its own clauses instead.
const QUESTION_FORMS: [&str; 5] = [
    "definition and core properties of {subject}",
    "how {subject} works and why it behaves as it does",
    "evidence and limitations concerning {subject}",
    "comparison of {subject} against related approaches",
    "current state and recent developments concerning {subject}",
];

pub struct DeepMode {
    pipeline: Arc<ResearchPipeline>,
}

impl DeepMode {
    pub fn new(pipeline: Arc<ResearchPipeline>) -> Self {
        Self { pipeline }
    }

    /// Run deep research over the derived sub-questions.
    ///
    /// Delegates to the free [`run_deep`] function so this mode and the
    /// pipeline's Auto resolution merge rounds identically.
    pub async fn run(&self, query: &str) -> Result<crate::research::ResearchResult, ResearchError> {
        run_deep(&self.pipeline, query).await
    }
}

/// Derive distinct sub-questions from a query.
///
/// Two strategies, chosen by the shape of the input:
///
/// * A query that is already one or more questions is split on its
///   conjunctions, so each part is researched on its own.
/// * A bare topic or a single question is expanded through the question forms
///   above, producing genuinely different angles rather than a restatement.
///
/// Duplicates are removed, so a sub-question is never searched twice, and the
/// result is bounded to the spec's 2-5 iteration range (R7).
pub fn generate_sub_questions(query: &str) -> Vec<String> {
    let base = query.trim();
    if base.is_empty() {
        return Vec::new();
    }

    let clauses: Vec<&str> = base
        .split(" and ")
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .collect();

    let mut questions: Vec<String> = if clauses.len() > 1 {
        // A conjunctive multi-part query yields its parts directly: they are
        // already distinct questions.
        dedupe(clauses.iter().map(|c| c.to_string()).collect())
    } else if base.ends_with('?') {
        // A query that is already a question is decomposed into distinct
        // sub-questions about its subject rather than re-searching the same
        // question (which would add no new angles).
        let subject = extract_subject(base);
        dedupe(
            QUESTION_FORMS
                .iter()
                .map(|form| form.replace("{subject}", subject))
                .collect(),
        )
    } else {
        dedupe(
            QUESTION_FORMS
                .iter()
                .map(|form| form.replace("{subject}", base))
                .collect(),
        )
    };

    // R7 requires 2-5 deep iterations. Dedupe can collapse the list below the
    // floor (repeated conjuncts produce one distinct question), so supplement
    // with distinct question-form angles until the floor is met.
    let subject = extract_subject(base);
    for form in &QUESTION_FORMS {
        if questions.len() >= MIN_SUB_QUESTIONS {
            break;
        }
        let candidate = form.replace("{subject}", subject);
        let duplicate = questions
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&candidate));
        if !duplicate {
            questions.push(candidate);
        }
    }

    questions.truncate(MAX_SUB_QUESTIONS);
    questions
}

/// Extract the subject from a question by stripping common question
/// prefixes and a trailing question mark, so sub-questions are generated
/// about the topic rather than restating the full question.
fn extract_subject(query: &str) -> &str {
    let q = query.trim().trim_end_matches('?').trim();
    let lower = q.to_lowercase();
    const PREFIXES: [&str; 10] = [
        "what is ",
        "who is ",
        "where is ",
        "when is ",
        "how is ",
        "how does ",
        "how do ",
        "what are ",
        "who are ",
        "where are ",
    ];
    for prefix in PREFIXES {
        if lower.starts_with(prefix) {
            return q[prefix.len()..].trim();
        }
    }
    q
}

/// Run deep research over the derived sub-questions.
///
/// Shared by [`DeepMode::run`] and the pipeline's `Mode::Auto` resolution so
/// both deep paths merge rounds identically (R7).
pub async fn run_deep(
    pipeline: &ResearchPipeline,
    query: &str,
) -> Result<crate::research::ResearchResult, ResearchError> {
    let started = Instant::now();
    let sub_questions = generate_sub_questions(query);
    if sub_questions.is_empty() {
        return Err(ResearchError::NoResults {
            query: "<empty query>".to_string(),
        });
    }

    let mut merged: Vec<crate::research::ResearchResult> = Vec::new();
    let mut limitations: Vec<String> = Vec::new();
    let mut failed_sub_questions = 0usize;
    let mut cancelled = false;

    for sub in &sub_questions {
        let remaining = DEEP_TIMEOUT.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            limitations.push(format!(
                "The 60-second deep-research budget was exhausted after {} of {} sub-questions.",
                merged.len(),
                sub_questions.len()
            ));
            break;
        }
        match tokio::time::timeout(remaining, pipeline.run_pipeline(sub, Mode::Deep)).await {
            Ok(Ok(result)) => merged.push(result),
            Ok(Err(ResearchError::Cancelled)) => {
                // A cancelled sub-question ends the run: returning the rounds
                // completed so far as a finished packet would misrepresent a
                // partial search as a complete one (R9, Rule 5).
                cancelled = true;
                limitations.push(
                    "Deep research was cancelled before all sub-questions completed.".to_string(),
                );
                break;
            }
            Ok(Err(e)) => {
                // One failed sub-question must not discard the rounds that
                // succeeded; the gap is reported as a limitation.
                tracing::debug!(sub_question = %sub, error = %e, "Deep research sub-question failed");
                failed_sub_questions += 1;
                limitations.push(format!("Sub-question '{sub}' could not be researched: {e}"));
            }
            Err(_) => {
                failed_sub_questions += 1;
                limitations.push(format!(
                    "Sub-question '{sub}' exceeded the remaining deep-research budget."
                ));
                break;
            }
        }
    }

    if merged.is_empty() {
        return Err(ResearchError::NoResults {
            query: format!("deep:{query}"),
        });
    }
    if cancelled {
        return Err(ResearchError::Cancelled);
    }

    let result = merge_rounds(query, &sub_questions, merged);
    let mut result = result;
    result.limitations.extend(limitations);
    if failed_sub_questions == sub_questions.len() {
        result.limitations.push(
            "No sub-question returned evidence; this packet reflects no usable sources."
                .to_string(),
        );
    }
    tracing::debug!(
        sources = result.sources.len(),
        findings = result.findings.len(),
        contradictions = result.contradictions.len(),
        elapsed_ms = started.elapsed().as_millis(),
        "Deep research completed"
    );
    Ok(result)
}

/// Merge per-sub-question results into one bounded packet.
///
/// Sources are de-duplicated by URL and re-capped, so a multi-round run
/// cannot exceed the context cap just because it ran several searches.
fn merge_rounds(
    query: &str,
    sub_questions: &[String],
    rounds: Vec<crate::research::ResearchResult>,
) -> crate::research::ResearchResult {
    // Preserve the strongest sources across rounds, bounded by the cap.
    let mut sources: Vec<crate::research::Source> = Vec::new();
    let mut findings: Vec<crate::research::Finding> = Vec::new();
    let mut seen_urls: BTreeSet<String> = BTreeSet::new();
    let mut seen_findings: BTreeSet<String> = BTreeSet::new();

    for round in &rounds {
        for source in &round.sources {
            if seen_urls.insert(source.url.clone()) {
                sources.push(source.clone());
            }
        }
        for finding in &round.findings {
            if seen_findings.insert(finding.statement.clone()) {
                findings.push(finding.clone());
            }
        }
    }

    sources.sort_by(|a, b| {
        b.relevance
            .partial_cmp(&a.relevance)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let dropped = sources
        .len()
        .saturating_sub(crate::research::sanitize::MAX_SOURCES);
    sources.truncate(crate::research::sanitize::MAX_SOURCES);
    findings.truncate(crate::research::sanitize::MAX_SOURCES);

    let mut limitations: Vec<String> = Vec::new();
    if dropped > 0 {
        limitations.push(format!(
            "Deep research merged sources from {} sub-questions; {dropped} lower-ranked sources were dropped by the context cap.",
            sub_questions.len()
        ));
    }

    let contradictions = crate::research::pipeline::detect_contradictions_for_packet(&findings);
    let confidence =
        crate::research::pipeline::confidence_for_packet(&sources, &findings, &contradictions);

    crate::research::ResearchResult {
        question: query.to_string(),
        queries: sub_questions.to_vec(),
        sources,
        findings,
        contradictions,
        limitations,
        confidence,
        retrieved_at: chrono::Utc::now(),
    }
}

/// Remove duplicates while preserving order.
fn dedupe(items: Vec<String>) -> Vec<String> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut out: Vec<String> = Vec::new();
    for item in items {
        let normalized = item.trim().to_string();
        if normalized.is_empty() {
            continue;
        }
        if seen.insert(normalized.to_lowercase()) {
            out.push(normalized);
        }
    }
    out.truncate(MAX_SUB_QUESTIONS);
    out
}
