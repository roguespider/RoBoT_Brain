// /src/experience/reputation/mod.rs
//! Reputation system — Per Architecture §12.
//!
//! One reputation store ([`store::ReputationStore`]) sits behind one API:
//! outcome recording, score lookup, and time-based decay all persist to the
//! SQLite `reputations` table through it.

pub mod analytics;
pub mod decay;
pub mod factors;
pub mod score;
pub mod store;

use factors::ReputationFactor;
use store::ReputationStore;

/// Record an execution outcome for a tool and return its persisted reputation.
///
/// Per Architecture §12, reputation is a single DB-backed store: the outcome
/// is applied as a clamped delta (+0.03 success / -0.05 failure) to the
/// target's row in the `reputations` table via [`ReputationStore`]. When the
/// database is unavailable the neutral prior (0.5) is returned so callers keep
/// working (graceful degradation per Architecture §6.11).
pub fn update_reputation(tool_name: &str, success: bool) -> f32 {
    let impact = if success { 0.03 } else { -0.05 };
    let reason = if success {
        "tool outcome: success".to_string()
    } else {
        "tool outcome: failure".to_string()
    };
    match crate::database::sqlite::SqliteDatabase::initialize() {
        Ok(db) => {
            let store = ReputationStore::new(std::sync::Arc::new(db));
            match store.record_outcome(tool_name, ReputationFactor::Accuracy, impact, reason) {
                Ok(score) => score as f32,
                Err(e) => {
                    tracing::warn!(
                        "Failed to record reputation for tool '{}': {}",
                        tool_name,
                        e
                    );
                    0.5
                }
            }
        }
        Err(e) => {
            tracing::warn!("Failed to open database for reputation update: {}", e);
            0.5
        }
    }
}
