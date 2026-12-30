// src/experience/pattern_discovery/mod.rs
//! Pattern discovery from recorded experiences.
//!
//! Groups experiences by type and outcome to identify recurring patterns
//! that can inform future planning and capability assessment (spec Chapter 9
//! experience engine and Chapter 10 learning engine: pattern recognition).
//!
//! [`discover_patterns`] is the pure grouping core. [`discover_patterns_from_memories`]`
//! is the DB-backed entry point: it loads experience memories from the
//! database and groups them. Live caller: `task_pattern_learning` in
//! `src/workers/maintenance_worker.rs` (the scheduled PatternLearning
//! maintenance task).

use crate::experience::types::outcome::OutcomeKind;

/// A discovered pattern from experience analysis.
#[derive(Debug, Clone, PartialEq)]
pub struct DiscoveredPattern {
    /// Pattern identifier.
    pub id: String,
    /// Category of pattern (e.g., "tool_failure", "success_pattern").
    pub category: String,
    /// Description of the pattern.
    pub description: String,
    /// Number of experiences matching this pattern.
    pub count: usize,
    /// Average confidence across matching experiences.
    pub avg_confidence: f32,
}

/// Stable lowercase wire label for an outcome kind.
///
/// `OutcomeKind` has no `Display` implementation, so pattern grouping maps
/// the variants explicitly instead of formatting them.
fn outcome_kind_label(kind: OutcomeKind) -> &'static str {
    match kind {
        OutcomeKind::Success => "success",
        OutcomeKind::Failure => "failure",
        OutcomeKind::Partial => "partial",
        OutcomeKind::Timeout => "timeout",
        OutcomeKind::Interrupted => "interrupted",
        OutcomeKind::Unknown => "unknown",
    }
}

/// Discover patterns from a list of experiences.
///
/// Groups experiences by `experience_type` and outcome kind, then returns
/// aggregated pattern summaries for each group that has at least two
/// instances (a single instance is not a pattern). Patterns are ordered by
/// occurrence count, descending.
///
/// Live caller: [`discover_patterns_from_memories`] (DB-backed entry point).
pub fn discover_patterns(
    experiences: &[crate::experience::types::experience::Experience],
) -> Vec<DiscoveredPattern> {
    if experiences.is_empty() {
        return Vec::new();
    }

    // Group by experience type and outcome kind
    let mut groups: std::collections::HashMap<
        (String, String),
        Vec<&crate::experience::types::experience::Experience>,
    > = std::collections::HashMap::new();

    for exp in experiences {
        let key = (
            exp.experience_type.to_string(),
            outcome_kind_label(exp.outcome.kind).to_string(),
        );
        groups.entry(key).or_default().push(exp);
    }

    // Build pattern summaries
    let mut patterns = Vec::new();
    for ((exp_type, outcome_kind), group) in &groups {
        if group.len() < 2 {
            // Skip patterns with fewer than 2 instances (not a pattern)
            continue;
        }
        let avg_confidence = group.iter().map(|e| e.confidence).sum::<f32>() / group.len() as f32;

        patterns.push(DiscoveredPattern {
            id: format!("{exp_type}_{outcome_kind}"),
            category: format!("{exp_type}/{}", outcome_kind.to_lowercase()),
            description: format!("{exp_type} experiences with outcome {outcome_kind}"),
            count: group.len(),
            avg_confidence,
        });
    }

    patterns.sort_by_key(|p| std::cmp::Reverse(p.count));
    patterns
}

/// Discover patterns from the experience memories persisted in the database.
///
/// Loads the experience-type memories (up to `limit`, newest first per the
/// query layer), converts each back into an [`crate::experience::types::experience::Experience`],
/// and groups them with [`discover_patterns`].
///
/// Live caller: `task_pattern_learning` in
/// `src/workers/maintenance_worker.rs` (the scheduled PatternLearning
/// maintenance task), which persists the discovered patterns into the
/// `learning_patterns` table.
pub fn discover_patterns_from_memories(
    conn: &rusqlite::Connection,
    limit: usize,
) -> anyhow::Result<Vec<DiscoveredPattern>> {
    let memory_type = crate::database::models::MemoryType::Experience.to_string();
    let memories = crate::database::queries::list_memories(conn, Some(&memory_type), limit)?;
    let experiences: Vec<crate::experience::types::experience::Experience> = memories
        .into_iter()
        .map(|memory| memory.into_experience())
        .collect();
    Ok(discover_patterns(&experiences))
}
