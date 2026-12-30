// \src\experience\encounter_recorder.rs
//! Experience recording with observation tracking per Architecture §07
//!
//! NOTE: This module is implemented but not yet integrated into the coordinator.
//! It provides structured experience recording with observation tracking.

use std::sync::Arc;

use anyhow::Result;
use uuid::Uuid;

use crate::database::models::MemoryCard;
use crate::database::queries;
use crate::database::sqlite::SqliteDatabase;
use crate::experience::types::{
    Experience, ExperienceContext, ExperienceOutcome, ExperienceType, OutcomeKind,
};

/// Records experiences to storage
pub struct ExperienceRecorder {
    database: Arc<SqliteDatabase>,
}

impl ExperienceRecorder {
    pub fn new(database: Arc<SqliteDatabase>) -> Self {
        Self { database }
    }

    /// Record a completed experience with observation origins (Architecture §07)
    pub fn record(
        &self,
        experience_type: ExperienceType,
        title: impl Into<String>,
        description: impl Into<String>,
        context: ExperienceContext,
        outcome: ExperienceOutcome,
        observation_ids: Vec<Uuid>, // Required per Architecture §07 invariant
    ) -> Result<String> {
        // Create experience with observation origins (Architecture §07 invariant)
        let mut experience = Experience::new(
            title.into(),
            description.into(),
            experience_type,
            observation_ids,
        );
        experience.context = context;
        experience.outcome = outcome;

        let id = experience.id;

        // Store in database
        let conn = self.database.connection()?;
        let memory = MemoryCard::from_experience(&experience);
        queries::insert_memory(&conn, &memory)?;

        // Persist to experience_records for LearningObjectiveSource (§15 / T-COO-15).
        // This table is read by check_repeated_failures to detect failure patterns.
        let actions_json = serde_json::to_string(&experience.actions).unwrap_or_else(|e| {
            tracing::debug!("failed to serialize experience actions: {e}");
            "[]".to_string()
        });
        let results_json = serde_json::to_string(&experience.results).unwrap_or_else(|e| {
            tracing::debug!("failed to serialize experience results: {e}");
            "[]".to_string()
        });
        let lessons_json = serde_json::to_string(&experience.lessons_learned).unwrap_or_else(|e| {
            tracing::debug!("failed to serialize experience lessons: {e}");
            "[]".to_string()
        });
        let outcome_text = serde_json::to_string(&experience.outcome.kind).unwrap_or_else(|e| {
            tracing::debug!("failed to serialize outcome kind: {e}");
            "Unknown".to_string()
        });
        // Canonical lowercase OutcomeKind name for every kind, so readers
        // that filter on this column (check_repeated_failures uses
        // WHERE final_outcome = 'failure') match real rows instead of the
        // message-or-JSON-quoted fallback.
        let final_outcome_text = match experience.outcome.kind {
            OutcomeKind::Success => "success",
            OutcomeKind::Failure => "failure",
            OutcomeKind::Partial => "partial",
            OutcomeKind::Timeout => "timeout",
            OutcomeKind::Interrupted => "interrupted",
            OutcomeKind::Unknown => "unknown",
        }
        .to_string();
        conn.execute(
            "INSERT INTO experience_records \
             (objective, experience_type, outcome, confidence, actions, results, final_outcome, lessons_learned) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                experience.title,
                serde_json::to_string(&experience.experience_type).unwrap_or_else(|e| {
                    tracing::debug!("failed to serialize experience type: {e}");
                    "unknown".to_string()
                }),
                outcome_text,
                experience.confidence,
                actions_json,
                results_json,
                final_outcome_text,
                lessons_json,
            ],
        )?;

        tracing::info!("Recorded experience: {}", id);

        Ok(id.to_string())
    }

    /// Convenience helper for successful actions.
    pub fn success(
        &self,
        experience_type: ExperienceType,
        title: impl Into<String>,
        description: impl Into<String>,
    ) -> Result<String> {
        self.record(
            experience_type,
            title,
            description,
            ExperienceContext::default(),
            ExperienceOutcome::success(),
            vec![], // No observations tracked by default
        )
    }

    /// Convenience helper for failed actions.
    pub fn failure(
        &self,
        experience_type: ExperienceType,
        title: impl Into<String>,
        description: impl Into<String>,
        reason: impl Into<String>,
    ) -> Result<String> {
        self.record(
            experience_type,
            title,
            description,
            ExperienceContext::default(),
            ExperienceOutcome::failure(reason),
            vec![],
        )
    }
}
