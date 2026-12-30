//! Knowledge Graph Worker — Per Architecture Chapter 23.6.4.
//!
//! Handles knowledge-graph-related background tasks: graph construction,
//! relationship updates, and contradiction detection (Architecture §8.5:
//! detect contradictions between stored facts, trigger confidence updates,
//! and record resolutions using confidence-weighted voting).

/// Knowledge graph worker type marker (Architecture Chapter 23.6.4).
///
/// The worker's contradiction-detection duty is implemented by
/// [`KnowledgeGraphWorker::sweep_contradictions`], which runs on the
/// scheduled memory-consolidation cycle (see
/// `crate::api::bridge::app::scheduler`).
#[derive(Debug, Clone, Default)]
pub struct KnowledgeGraphWorker {
    /// Whether the worker is enabled.
    pub enabled: bool,
    /// Current priority.
    pub priority: String,
}

impl KnowledgeGraphWorker {
    /// Detect contradictions among active permanent memories, resolve each one
    /// with confidence-weighted voting, and penalize the losing items in the
    /// confidence system (Architecture §8.5).
    ///
    /// Returns the number of resolved contradictions whose losers were
    /// penalized.
    pub async fn sweep_contradictions(
        retrieval: &crate::memory::retrieval::MemoryRetrieval,
        confidence: &std::sync::Mutex<crate::memory::ConfidenceSystem>,
    ) -> usize {
        let detector = crate::memory::contradiction::ContradictionDetector::new();
        let mut contradictions = retrieval.detect_contradictions(&detector).await;
        let detected = contradictions.len();
        if detected == 0 {
            return 0;
        }

        // Confidence-weighted voting (Architecture §8.5): each contradiction
        // resolves to a winner; losers get their confidence reduced.
        let loser_ids = detector.resolve_all(&mut contradictions);

        let mut resolved = 0;
        if let Ok(mut confidence_system) = confidence.lock() {
            for loser_id in &loser_ids {
                confidence_system.penalize(loser_id);
                resolved += 1;
            }
        } else {
            tracing::warn!(target: "runtime", "Confidence system lock poisoned during contradiction sweep");
        }

        tracing::debug!(target: "runtime", detected, resolved, "Contradiction sweep completed");
        resolved
    }
}
