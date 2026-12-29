//! Research mode selection: the `Mode` enum, its stage budget and source cap,
//! and the complexity heuristic that resolves `Mode::Auto` (research_engine.md
//! "Auto-selection").

use std::time::Duration;

/// Research mode, which selects the stage budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 1-3 sources, under 5 seconds (R6).
    Quick,
    /// Sub-questions, multi-iteration, up to 60 seconds (R7).
    Deep,
    /// Heuristic selection between quick and deep.
    Auto,
}

impl Mode {
    /// The name recorded in the research experience.
    pub fn as_str(&self) -> &'static str {
        match self {
            Mode::Quick => "quick",
            Mode::Deep => "deep",
            Mode::Auto => "auto",
        }
    }

    /// The overall wall-clock budget for this mode.
    ///
    /// `Mode::Auto` is resolved to `Quick` or `Deep` before this is consulted
    /// (see `resolve_auto_mode`); the `Auto` arm exists for exhaustiveness
    /// and is not reached through `ResearchPipeline::run_pipeline`.
    pub(super) fn budget(&self) -> Duration {
        match self {
            // R6 requires quick mode to stay strictly under 5 seconds.
            Mode::Quick => Duration::from_secs(4),
            Mode::Deep => Duration::from_secs(60),
            Mode::Auto => Duration::from_secs(15),
        }
    }

    /// The source cap for this mode (R6 caps quick mode at 3).
    ///
    /// The quick ceiling is the strictest applicable limit; a deployment that
    /// configures a lower global cap gets that lower cap.
    pub(super) fn source_cap(&self) -> usize {
        let configured = crate::research::get_config().max_sources;
        match self {
            Mode::Quick => configured.min(crate::research::quick_research::QUICK_MAX_SOURCES),
            _ => configured,
        }
    }
}

/// Conjunctions that join clauses in a complex query.
const CONJUNCTIONS: [&str; 7] = [
    "and", "or", "but", "because", "while", "whereas", "although",
];

/// Complexity thresholds that resolve `Mode::Auto` to deep research
/// (research_engine.md "Auto-selection").
const AUTO_DEEP_WORD_COUNT: usize = 20;
const AUTO_DEEP_CONJUNCTIONS: usize = 2;
const AUTO_DEEP_QUESTION_MARKS: usize = 2;
const AUTO_DEEP_CLAUSES: usize = 2;

/// Resolve `Mode::Auto` to `Mode::Quick` or `Mode::Deep` from query complexity.
///
/// research_engine.md "Auto-selection": a simple factual query runs quick, a
/// complex/multi-part query runs deep. The signals are word count, conjunction
/// count, question-mark count, and multi-clause structure; any signal at or
/// above its threshold resolves Auto to Deep, otherwise Quick.
pub(super) fn resolve_auto_mode(query: &str) -> Mode {
    let lowered = query.to_lowercase();
    let words = lowered.split_whitespace().count();
    let conjunctions = lowered
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| CONJUNCTIONS.contains(token))
        .count();
    let question_marks = lowered.matches('?').count();
    let clauses = lowered
        .split(" and ")
        .filter(|clause| !clause.trim().is_empty())
        .count();
    let complex = words >= AUTO_DEEP_WORD_COUNT
        || conjunctions >= AUTO_DEEP_CONJUNCTIONS
        || question_marks >= AUTO_DEEP_QUESTION_MARKS
        || clauses >= AUTO_DEEP_CLAUSES;
    if complex { Mode::Deep } else { Mode::Quick }
}
