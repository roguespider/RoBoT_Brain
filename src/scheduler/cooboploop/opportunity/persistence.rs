// src/scheduler/cooboploop/opportunity/persistence.rs
// Durable backing for opportunity intake results (Fix 17 item c).
//
// The `opportunity_intake_results` table (migration 013) becomes the
// persistent store for external opportunities: intake writes one row per
// result, rows with decision IS NULL form the pending human-review backlog,
// and handler construction restores that backlog into the in-memory pending
// list so it survives restarts. The table schema is used exactly as the
// migration defines it; no schema change is made.

use rusqlite::Connection;

use super::types::{
    ExternalSource, IntakeDecision, IntakeResult, Opportunity, ResourceAssessment, RiskAssessment,
    ValueAssessment,
};
use crate::scheduler::cooboploop::capability::CapabilityComparison;

/// Map a persisted source_type string back to its `ExternalSource` variant.
fn parse_source_type(value: &str) -> ExternalSource {
    match value {
        "fiverr" => ExternalSource::Fiverr,
        "upwork" => ExternalSource::Upwork,
        "github_issues" => ExternalSource::GitHubIssues,
        other => ExternalSource::Other(other.to_string()),
    }
}

/// Map an intake decision to its persisted decision string. Deferred results
/// stay NULL in the table: that is the pending human-review marker.
fn decision_label(decision: &IntakeDecision) -> Option<&'static str> {
    match decision {
        IntakeDecision::Accept => Some("accepted"),
        IntakeDecision::Reject => Some("rejected"),
        IntakeDecision::Defer => None,
    }
}

/// SQLite-backed repository for the `opportunity_intake_results` table.
///
/// Mirrors the `ObjectiveQueue` persistence pattern: one owned connection,
/// prepared statements with numbered parameters, and `Result<_, String>`
/// errors that callers surface honestly.
pub struct OpportunityResultStore {
    conn: Connection,
}

impl OpportunityResultStore {
    /// Open the store at the given database path, creating the table if it
    /// does not exist (same convention as `ObjectiveQueue::open`).
    pub fn open(path: &str) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| format!("open db {path}: {e}"))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS opportunity_intake_results (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                opportunity_id TEXT NOT NULL,
                source_url TEXT,
                source_type TEXT,
                decision TEXT,
                reason TEXT,
                value_ratio REAL,
                risk_score REAL,
                processed_at TEXT DEFAULT (datetime('now'))
            );",
        )
        .map_err(|e| format!("create opportunity_intake_results table: {e}"))?;
        Ok(Self { conn })
    }

    /// Record one intake result row.
    ///
    /// Deferred results are stored with decision = NULL (the pending
    /// human-review backlog restored at handler construction); accepted and
    /// rejected results are stored with their final decision string. Stale
    /// unreviewed rows for the same opportunity are replaced first so
    /// re-intake cannot accumulate duplicate pending rows.
    pub fn record_result(
        &self,
        result: &IntakeResult,
        source_url: &str,
        source_type: &str,
    ) -> Result<(), String> {
        let decision = decision_label(&result.decision);
        self.conn
            .execute(
                "DELETE FROM opportunity_intake_results
                 WHERE opportunity_id = ?1 AND decision IS NULL",
                rusqlite::params![&result.opportunity_id],
            )
            .map_err(|e| format!("clear stale pending row for {}: {e}", result.opportunity_id))?;
        self.conn
            .execute(
                "INSERT INTO opportunity_intake_results (
                    opportunity_id, source_url, source_type, decision, reason,
                    value_ratio, risk_score
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![
                    &result.opportunity_id,
                    source_url,
                    source_type,
                    decision,
                    &result.reason,
                    f64::from(result.value_assessment.value_ratio),
                    f64::from(result.risk_assessment.score),
                ],
            )
            .map_err(|e| format!("insert intake result for {}: {e}", result.opportunity_id))?;
        Ok(())
    }

    /// Mark the pending row(s) for an opportunity as reviewed.
    ///
    /// Only rows still awaiting review (decision IS NULL) are updated, so a
    /// row that already carries a decision is left untouched (idempotent
    /// re-review).
    pub fn mark_reviewed(&self, opportunity_id: &str, decision: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE opportunity_intake_results
                 SET decision = ?2
                 WHERE opportunity_id = ?1 AND decision IS NULL",
                rusqlite::params![opportunity_id, decision],
            )
            .map_err(|e| format!("update decision for {opportunity_id}: {e}"))?;
        Ok(())
    }

    /// Whether any row exists for the given opportunity. Used by the review
    /// tool to detect an already-reviewed opportunity idempotently.
    pub fn has_record(&self, opportunity_id: &str) -> Result<bool, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT COUNT(*) FROM opportunity_intake_results
                 WHERE opportunity_id = ?1",
            )
            .map_err(|e| format!("prepare record lookup: {e}"))?;
        let count: i64 = stmt
            .query_row(rusqlite::params![opportunity_id], |row| row.get(0))
            .map_err(|e| format!("lookup record for {opportunity_id}: {e}"))?;
        Ok(count > 0)
    }

    /// Load the pending (unreviewed) backlog as `IntakeResult` values.
    ///
    /// The table persists only the intake audit columns, so restored results
    /// carry the persisted fields (opportunity id, source type, reason,
    /// value ratio, risk score) with `IntakeDecision::Defer` (pending rows
    /// are deferred by construction). Fields the table does not persist
    /// (title, required capabilities, full assessments) fall back to empty
    /// values, and the opportunity title falls back to the id. The
    /// non-persisted evaluation columns are restored as honest non-zero
    /// floors so an opportunity approved after a restart cannot starve in
    /// select_objective's priority gate.
    pub fn load_pending(&self) -> Result<Vec<IntakeResult>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT opportunity_id, source_type, reason, value_ratio, risk_score
                 FROM opportunity_intake_results
                 WHERE decision IS NULL",
            )
            .map_err(|e| format!("prepare pending query: {e}"))?;
        let rows = stmt
            .query_map([], |row| {
                let opportunity_id: String = row.get(0)?;
                let source_type: Option<String> = row.get(1)?;
                let reason: Option<String> = row.get(2)?;
                let value_ratio: Option<f64> = row.get(3)?;
                let risk_score: Option<f64> = row.get(4)?;
                // The audit table does not persist expected_value or
                // learning_value; restoring zeros would starve approved goals
                // (compute_priority multiplies both into the raw score, and
                // select_objective requires adjusted_priority > best_priority
                // starting at 0.0). Restore honest floors: expected_value
                // derived from the persisted value_ratio (1.0 fallback,
                // matching estimate()'s floor for a requirement-free
                // opportunity), learning_value at the 0.1 floor documented
                // in intake.rs.
                let restored_expected_value = value_ratio
                    .filter(|ratio| *ratio > 0.0)
                    .map_or(1.0, |ratio| ratio as f32);
                Ok(IntakeResult {
                    opportunity: Opportunity {
                        id: opportunity_id.clone(),
                        title: opportunity_id.clone(),
                        source_type: parse_source_type(source_type.as_deref().unwrap_or_default()),
                        requirements: Vec::new(),
                        expected_effort: 0.0,
                        required_capabilities: Vec::new(),
                        expected_value: restored_expected_value,
                        deadline: None,
                    },
                    capability_comparison: CapabilityComparison {
                        sufficient: Vec::new(),
                        uncertain: Vec::new(),
                        insufficient: Vec::new(),
                        unavailable: Vec::new(),
                        overall_outcome: String::new(),
                    },
                    resource_assessment: ResourceAssessment {
                        required_memory_mb: 0,
                        available_memory_mb: 0,
                        required_storage_gb: 0.0,
                        available_storage_gb: 0.0,
                        sufficient: false,
                        reason: String::new(),
                    },
                    risk_assessment: RiskAssessment {
                        score: risk_score.unwrap_or_default() as f32,
                        factors: Vec::new(),
                        acceptable: false,
                    },
                    value_assessment: ValueAssessment {
                        expected_value: restored_expected_value,
                        expected_effort: 0.0,
                        value_ratio: value_ratio.unwrap_or_default() as f32,
                        worthwhile: false,
                    },
                    decision: IntakeDecision::Defer,
                    reason: reason.unwrap_or_default(),
                    compatibility: 1.0,
                    // The intake audit table does not persist the evaluation
                    // columns; probability_of_success stays zero because
                    // compute_priority derives success from risk and capability
                    // readiness rather than this field, while learning_value
                    // uses the 0.1 starvation floor documented in intake.rs.
                    probability_of_success: 0.0,
                    learning_value: 0.1,
                    opportunity_id,
                })
            })
            .map_err(|e| format!("query pending rows: {e}"))?;
        let mut restored = Vec::new();
        for row in rows {
            let result = row.map_err(|e| format!("parse pending row: {e}"))?;
            restored.push(result);
        }
        Ok(restored)
    }
}
