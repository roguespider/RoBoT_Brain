//! Evidence assessment: confidence scoring, contradiction detection between
//! findings, and research-outcome derivation (research_engine.md Rule 8).

use crate::experience::ResearchOutcome;

/// Derive overall confidence from the evidence actually gathered.
///
/// Confidence rises with independent sources that carry content and falls when
/// sources disagree, so a single weak source cannot clear the promotion gate.
pub fn confidence_for_packet(
    sources: &[crate::research::Source],
    findings: &[crate::research::Finding],
    contradictions: &[crate::research::Contradiction],
) -> f32 {
    if sources.is_empty() {
        return 0.0;
    }
    let distinct_urls = sources
        .iter()
        .map(|s| s.url.as_str())
        .collect::<std::collections::HashSet<_>>()
        .len();
    let with_content = findings.len();

    // Agreement ratio across independently-sourced findings.
    let pairs = if findings.is_empty() {
        0
    } else {
        findings.len() * findings.len().saturating_sub(1) / 2
    };
    let conflicts = contradictions.len();
    let agreement = if pairs == 0 {
        1.0
    } else {
        1.0 - (conflicts as f32 / pairs as f32)
    };

    // Corroboration: more distinct sources with content means more support.
    let corroboration = (distinct_urls.min(5) as f32 / 5.0).clamp(0.0, 1.0);
    let content_ratio = if sources.is_empty() {
        0.0
    } else {
        with_content as f32 / sources.len() as f32
    };

    let score = 0.5 * corroboration + 0.3 * agreement + 0.2 * content_ratio;
    score.clamp(0.0, 1.0)
}

/// Detect genuine contradictions between high-confidence findings.
///
/// Two findings contradict only when they make opposing claims about the same
/// subject. Requiring an explicit opposition signal — a shared subject plus a
/// negation or a stance marker — is what stops two agreeing sources phrased
/// differently from being reported as a conflict (DoD 8).
///
/// Exposed so deep mode can run the same detection across its merged rounds
/// instead of applying a second, weaker rule.
pub fn detect_contradictions_for_packet(
    findings: &[crate::research::Finding],
) -> Vec<crate::research::Contradiction> {
    let mut contradictions = Vec::new();
    for (i, a) in findings.iter().enumerate() {
        for b in findings.iter().skip(i + 1) {
            if a.source_url == b.source_url {
                continue;
            }
            if a.confidence < 0.7 || b.confidence < 0.7 {
                continue;
            }
            let Some(subject) = shared_subject(&a.statement, &b.statement) else {
                continue;
            };
            let Some(opposition) = detect_opposition(&a.statement, &b.statement, &subject) else {
                continue;
            };
            contradictions.push(crate::research::Contradiction {
                claim_a: a.statement.clone(),
                claim_b: b.statement.clone(),
                source_a_url: a.source_url.clone(),
                source_b_url: b.source_url.clone(),
                resolution: Some(opposition),
            });
        }
    }
    contradictions
}

/// The longest run of shared significant words between two statements.
///
/// A shared subject is the precondition for a contradiction: two claims can only
/// disagree if they are about the same thing.
fn shared_subject(a: &str, b: &str) -> Option<String> {
    let a_words = significant_words(a);
    let b_words = significant_words(b);
    let mut best: Option<String> = None;
    for word in &a_words {
        if b_words.iter().any(|w| w == word) && word.chars().count() >= 5 {
            let candidate = word.clone();
            if best.as_ref().is_none_or(|b| candidate.len() > b.len()) {
                best = Some(candidate);
            }
        }
    }
    best
}

/// Lowercase content words of at least four characters, minus stop words.
fn significant_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 4)
        .filter(|w| !STOP_WORDS.contains(w))
        .map(|w| w.to_string())
        .collect()
}

/// Words that carry no topical information.
const STOP_WORDS: [&str; 24] = [
    "about", "after", "again", "against", "along", "also", "been", "being", "between", "both",
    "could", "does", "from", "have", "into", "more", "most", "other", "over", "same", "should",
    "such", "than", "there",
];

/// Negation and stance markers that indicate opposing claims.
const OPPOSITION_MARKERS: [&str; 6] = [
    "not",
    "never",
    "no evidence",
    "contradicts",
    "disproves",
    "refutes",
];

/// Decide whether two statements about a shared subject actually disagree.
///
/// Returns a human-readable description of the opposition, or `None` when the
/// statements do not conflict. The comparison is deliberately conservative:
/// reporting no contradiction is correct, whereas a false contradiction hides
/// agreement and misleads the reasoning step.
fn detect_opposition(a: &str, b: &str, subject: &str) -> Option<String> {
    let a_lower = a.to_lowercase();
    let b_lower = b.to_lowercase();
    let a_negated = has_negation(&a_lower);
    let b_negated = has_negation(&b_lower);
    let a_numeric = numbers_in(&a_lower);
    let b_numeric = numbers_in(&b_lower);

    // Opposing polarity on the same subject: one affirms, one denies.
    if a_negated != b_negated {
        return Some(format!(
            "Sources disagree on whether '{subject}' holds; the claims use opposing polarity and require manual review."
        ));
    }

    // The same subject with different measured values is a real conflict.
    if let (Some(a_num), Some(b_num)) = (a_numeric, b_numeric)
        && a_num != b_num
    {
        return Some(format!(
            "Sources report different values for '{subject}' ({a_num} vs {b_num}); the figures require manual reconciliation."
        ));
    }

    None
}

/// Whether a statement contains an explicit negation or stance marker.
fn has_negation(text: &str) -> bool {
    OPPOSITION_MARKERS
        .iter()
        .any(|marker| text.contains(marker))
}

/// The first numeric token in a statement, if any.
fn numbers_in(text: &str) -> Option<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '.')
        .find(|token| !token.is_empty() && token.chars().any(|c| c.is_ascii_digit()))
        .map(|t| t.to_string())
}

/// Derive the research outcome from signals independent of the confidence score.
///
/// research_engine.md Rule 8 gates promotion on confidence >= 0.7 AND outcome =
/// solved. Deriving the outcome from the same confidence value would make that
/// gate tautological, so the outcome measures resolution instead of strength:
/// contradictions among the results, and whether distinct sources corroborate.
pub(super) fn derive_outcome(
    contradictions: &[crate::research::Contradiction],
    sources: &[crate::research::Source],
) -> ResearchOutcome {
    if sources.is_empty() {
        return ResearchOutcome::Failed;
    }
    if !contradictions.is_empty() {
        return ResearchOutcome::Partial;
    }
    let distinct_sources = sources
        .iter()
        .map(|s| s.url.as_str())
        .collect::<std::collections::HashSet<_>>()
        .len();
    if distinct_sources >= 2 {
        ResearchOutcome::Solved
    } else {
        ResearchOutcome::Partial
    }
}

/// The string form of a research outcome, for the experience log and the
/// memory-side promotion gate.
pub(super) fn outcome_label_for(outcome: &ResearchOutcome) -> &'static str {
    match outcome {
        ResearchOutcome::Solved => "solved",
        ResearchOutcome::Partial => "partial",
        ResearchOutcome::Failed => "failed",
    }
}
