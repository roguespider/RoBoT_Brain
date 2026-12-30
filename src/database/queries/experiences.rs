// src/database/queries/experiences.rs
//! Experience and reputation database operations

use anyhow::Result;
use rusqlite::{Connection, params};

use crate::experience::layout::parse_experience_layout;
use crate::experience::reputation::score::Reputation;
use crate::experience::types::Experience;
use crate::experience::types::maturity::KnowledgeMaturity;
use crate::experience::types::{ExperienceContext, ExperienceOutcome};

use super::helpers::parse_time;

/// List recent experiences from the database.
///
/// Experiences live in the `memories` table under the structured content
/// layout owned by [`crate::experience::layout`]; there is no dedicated
/// experiences table. Cards whose content does not carry the "Experience: "
/// layout are skipped.
pub fn list_experiences(conn: &Connection, limit: usize) -> Result<Vec<Experience>> {
    let cards = super::memory::search_memory(conn, "Experience:", limit)?;

    let mut experiences = Vec::new();
    for card in cards {
        let Some(layout) = parse_experience_layout(&card.content) else {
            continue;
        };
        experiences.push(Experience {
            id: card.id,
            timestamp: card.created_at,
            observation_ids: Vec::new(),
            experience_type: serde_json::from_str(&layout.experience_type)
                .unwrap_or(crate::experience::types::ExperienceType::ToolExecution),
            title: layout.title,
            description: layout.description,
            context: ExperienceContext::default(),
            outcome: layout_outcome_to_experience_outcome(&layout.outcome),
            score: None,
            encounter_ids: Vec::new(),
            maturity: KnowledgeMaturity::Emerging,
            confidence: card.confidence,
            lessons_learned: Vec::new(),
            objective: String::new(),
            // §15 / T10.2 + T10.8 provenance: the persisted memory layout
            // (experience::layout) stores title/description/outcome/type/
            // committed/archived/evidence_count only — initial assumptions and
            // corrections are producer-populated in memory and are not part of
            // the persisted bytes, so they are re-defaulted here on read.
            // Writer-side producers populate them before persistence
            // (loop record_experience, execution_result_to_experience, the
            // learning skill's caller-supplied channel).
            initial_assumptions: Vec::new(),
            plan: String::new(),
            actions: Vec::new(),
            tools_used: Vec::new(),
            results: Vec::new(),
            failures: Vec::new(),
            corrections: Vec::new(),
            successful_strategies: Vec::new(),
            unsuccessful_strategies: Vec::new(),
            discovered_constraints: Vec::new(),
            discovered_capabilities: Vec::new(),
            final_outcome: String::new(),
            evidence_count: layout.evidence_count,
            evidence_ids: Vec::new(),
            tags: Vec::new(),
            committed: layout.committed,
            archived: layout.archived,
            archived_at: None,
            metadata: std::collections::HashMap::new(),
        });
    }

    Ok(experiences)
}

/// Count experiences stored in the database.
///
/// Uses the same storage-level predicate as [`list_experiences`] (the
/// "Experience:" content layout owned by [`crate::experience::layout`]) so
/// the count is a true total rather than a capped listing length.
pub fn count_experiences(conn: &Connection) -> Result<usize> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM memories WHERE content LIKE '%Experience:%'",
        [],
        |row| row.get(0),
    )?;
    Ok(count as usize)
}

/// Map a stored outcome label back to an [`ExperienceOutcome`].
///
/// The layout stores the outcome as a free-form label (the caller's outcome
/// message when supplied, otherwise the outcome kind). Labels are matched on
/// the kind keywords; anything unrecognized falls back to success, the same
/// default the previous JSON parsing path used.
fn layout_outcome_to_experience_outcome(label: &str) -> ExperienceOutcome {
    let normalized = label.to_lowercase();
    if normalized.contains("failure") {
        ExperienceOutcome::failure(label.to_string())
    } else if normalized.contains("partial") {
        ExperienceOutcome::partial(label.to_string())
    } else if normalized.contains("timeout") {
        ExperienceOutcome::timeout()
    } else if normalized.contains("interrupted") {
        ExperienceOutcome::interrupted()
    } else {
        ExperienceOutcome::success()
    }
}

/// List all reputations from the database
pub fn list_reputations(conn: &Connection) -> Result<Vec<Reputation>> {
    let mut stmt = conn.prepare(
        "SELECT id, score, factors, observations, successes, failures, updated_at, history
         FROM reputations",
    )?;

    let mut reputations = Vec::new();
    let mut rows = stmt.query([])?;

    while let Some(row) = rows.next()? {
        reputations.push(Reputation {
            id: row.get(0)?,
            score: row.get(1)?,
            factors: serde_json::from_str(&row.get::<_, String>(2)?).unwrap_or_default(),
            observations: row.get(3)?,
            successes: row.get(4)?,
            failures: row.get(5)?,
            updated_at: parse_time(&row.get::<_, String>(6)?),
            history: serde_json::from_str(&row.get::<_, String>(7)?).unwrap_or_default(),
        });
    }

    Ok(reputations)
}

/// Insert or replace a reputation
pub fn insert_reputation(conn: &Connection, reputation: &Reputation) -> Result<()> {
    conn.execute(
        "
        INSERT OR REPLACE INTO reputations
        (
            id,
            score,
            factors,
            observations,
            successes,
            failures,
            updated_at,
            history
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
        ",
        params![
            reputation.id,
            reputation.score,
            serde_json::to_string(&reputation.factors)?,
            reputation.observations,
            reputation.successes,
            reputation.failures,
            reputation.updated_at.to_rfc3339(),
            serde_json::to_string(&reputation.history)?
        ],
    )?;

    Ok(())
}
