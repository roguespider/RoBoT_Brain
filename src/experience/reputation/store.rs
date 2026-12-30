// /src/experience/reputation/store.rs
//! Single reputation store — one DB-backed API over the `reputations` table.
//!
//! Per Architecture §12 ("Reputation determines how much each source of
//! knowledge should be trusted"), all reputation state flows through this
//! store: outcome recording, score lookup, and time-based decay. This
//! consolidates the reputation logic that was previously fragmented across
//! hardcoded returns and inline scheduler SQL.

use std::sync::Arc;

use crate::database::queries::{insert_reputation, list_reputations};
use crate::database::sqlite::SqliteDatabase;
use crate::experience::reputation::decay::ReputationDecay;
use crate::experience::reputation::factors::ReputationFactor;
use crate::experience::reputation::score::Reputation;

/// DB-backed reputation store — the single reputation API for the system.
pub struct ReputationStore {
    database: Arc<SqliteDatabase>,
}

impl ReputationStore {
    /// Create a store backed by the application database.
    pub fn new(database: Arc<SqliteDatabase>) -> Self {
        Self { database }
    }

    /// Record an outcome for a target (tool, agent, or knowledge source),
    /// applying the clamped impact delta, updating the observation counters,
    /// appending the history event, and persisting the row.
    ///
    /// Returns the persisted overall score (0.0-1.0).
    pub fn record_outcome(
        &self,
        target: &str,
        factor: ReputationFactor,
        impact: f64,
        reason: String,
    ) -> anyhow::Result<f64> {
        let mut reputation = match self.load_reputation(target)? {
            Some(existing) => existing,
            None => Reputation::new(target.to_string()),
        };
        reputation.apply(
            format!("reputation-update:{}", target),
            factor,
            impact,
            reason,
        );
        let conn = self.database.connection()?;
        insert_reputation(&conn, &reputation)?;
        Ok(reputation.score)
    }

    /// Load a target's persisted reputation, if any.
    pub fn load_reputation(&self, target: &str) -> anyhow::Result<Option<Reputation>> {
        let conn = self.database.connection()?;
        let reputations = list_reputations(&conn)?;
        Ok(reputations
            .into_iter()
            .find(|row| row.id.as_str() == target))
    }

    /// Apply time-based decay (0.001/day) to every tracked reputation and
    /// persist the changed rows. Returns the number of rows changed.
    ///
    /// Per Architecture §12: stale trust loses weight over time.
    pub fn decay_all(&self) -> anyhow::Result<usize> {
        let conn = self.database.connection()?;
        let reputations = list_reputations(&conn)?;
        let mut changed = 0;
        for mut reputation in reputations {
            let original = reputation.score;
            reputation.score = ReputationDecay::apply(original, reputation.updated_at);
            if (original - reputation.score).abs() > f64::EPSILON {
                insert_reputation(&conn, &reputation)?;
                changed += 1;
            }
        }
        Ok(changed)
    }
}
