//! Security Trust — Per Architecture Chapter 25.3 (Trust Model).
//!
//! Trust in RoBoT is a collection of independent measurements: knowledge
//! confidence, skill confidence, relationship confidence, and action confidence.

use std::sync::{LazyLock, RwLock};

use crate::security::{read_guard, write_guard};

/// Process-wide trust registry (Architecture §25.3): actor trust scores live
/// here until the maintenance worker decays and persists them.
static GLOBAL_TRUST: LazyLock<RwLock<TrustSystem>> =
    LazyLock::new(|| RwLock::new(TrustSystem::new()));

/// Neutral trust score seeded for a newly identified actor (§25.3). Matches
/// the `trust_scores` table default and [`crate::security::full::evaluate_trust`].
pub const DEFAULT_ACTOR_TRUST: f32 = 0.5;

/// Trust decay rate applied per maintenance cycle (§25.18): 1/168 per cycle,
/// matching the confidence-decay convention documented in
/// `src/learning/confidence.rs` (weekly halving of an unrefreshed score).
pub const TRUST_DECAY_RATE: f32 = 1.0 / 168.0;

/// Domain label for actor trust scores in the global registry.
const ACTOR_TRUST_DOMAIN: &str = "actor";

/// Seed or replace the trust score of an identified actor (§25.3).
///
/// Live caller: [`crate::security::register_mcp_caller_identity`].
pub fn seed_actor_trust(actor: &str, score: f32) {
    let mut system = write_guard(&GLOBAL_TRUST);
    system.set_score(ACTOR_TRUST_DOMAIN.to_string(), actor.to_string(), score);
}

/// Current trust score for an actor; the neutral default applies to actors
/// that have never been seeded.
///
/// Live caller: [`crate::security::full::enforce_memory_protection`].
pub fn actor_trust(actor: &str) -> f32 {
    let system = read_guard(&GLOBAL_TRUST);
    system
        .get(ACTOR_TRUST_DOMAIN, actor)
        .unwrap_or(DEFAULT_ACTOR_TRUST)
}

/// Apply multiplicative decay to every registered actor trust score (§25.18:
/// trust decreases without evidence) and return the updated snapshot so the
/// caller can persist it durably.
///
/// Live caller: the maintenance worker's `TrustDecay` task.
pub fn decay_all_trust(rate: f32) -> Vec<TrustScore> {
    let mut system = write_guard(&GLOBAL_TRUST);
    system.apply_decay(rate)
}

/// A trust score for a specific domain.
#[derive(Debug, Clone)]
pub struct TrustScore {
    /// Domain being scored (e.g., "knowledge", "skill", "relationship", "action").
    pub domain: String,
    /// Target identifier within the domain.
    pub target_id: String,
    /// Trust score (0.0-1.0).
    pub score: f32,
    /// Evidence supporting the score.
    pub evidence: Vec<String>,
}

/// Trust system managing scores across domains.
#[derive(Debug, Clone, Default)]
pub struct TrustSystem {
    /// All trust scores.
    scores: Vec<TrustScore>,
}

impl TrustSystem {
    /// Create a new empty trust system.
    pub fn new() -> Self {
        Self { scores: Vec::new() }
    }

    /// Set a trust score for a target.
    pub fn set_score(&mut self, domain: String, target_id: String, score: f32) {
        let score = score.clamp(0.0, 1.0);
        if let Some(existing) = self
            .scores
            .iter_mut()
            .find(|s| s.domain == domain && s.target_id == target_id)
        {
            existing.score = score;
        } else {
            self.scores.push(TrustScore {
                domain,
                target_id,
                score,
                evidence: Vec::new(),
            });
        }
    }

    /// Get a trust score.
    pub fn get(&self, domain: &str, target_id: &str) -> Option<f32> {
        self.scores
            .iter()
            .find(|s| s.domain == domain && s.target_id == target_id)
            .map(|s| s.score)
    }

    /// Count total trust scores.
    pub fn count(&self) -> usize {
        self.scores.len()
    }

    /// Apply multiplicative decay (§25.18) to every score and return the
    /// updated snapshot for durable persistence.
    pub fn apply_decay(&mut self, rate: f32) -> Vec<TrustScore> {
        for score in &mut self.scores {
            score.score = crate::security::full::apply_trust_decay(score.score, rate);
        }
        self.scores.clone()
    }
}
