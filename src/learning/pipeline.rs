// src/learning/pipeline.rs

//! Learning Pipeline - Per Architecture §9 / §3.4 Request Lifecycle
//!
//! The learning pipeline transforms raw input into learned knowledge through
//! the canonical [`LifecycleStep`] stages (Architecture Chapter 3.4):
//! Observation → ContextConstruction → MemoryRetrieval →
//! ExperienceRetrieval → Planning → Reasoning → SkillSelection →
//! Execution → Reflection → Learning
//!
//! This module orchestrates the flow of information through these stages.
//! The stage enum is the single canonical [`crate::execution::pipeline::LifecycleStep`];
//! the former duplicate stage enum was consolidated into it.

use crate::execution::pipeline::LifecycleStep;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A record of an item passing through the learning pipeline
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineRecord {
    /// Unique identifier for this record
    pub id: Uuid,

    /// Source input that started this pipeline
    pub source_id: Uuid,

    /// Current stage in the pipeline
    pub current_stage: LifecycleStep,

    /// Stages that have been completed
    pub completed_stages: Vec<LifecycleStep>,

    /// When the pipeline started
    pub started_at: DateTime<Utc>,

    /// When the current stage was entered
    pub stage_entered_at: DateTime<Utc>,

    /// Metadata from each stage
    pub stage_data: Vec<StageData>,
}

/// Data captured at each stage
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageData {
    pub stage: LifecycleStep,
    pub timestamp: DateTime<Utc>,
    pub summary: String,
    pub confidence: Option<f32>,
}

/// The learning pipeline coordinator
pub struct LearningPipeline {
    /// Maximum items in the pipeline
    max_items: usize,

    /// Active pipeline records
    records: std::collections::HashMap<Uuid, PipelineRecord>,
}

impl LearningPipeline {
    /// Create a new learning pipeline
    pub fn new(max_items: usize) -> Self {
        Self {
            max_items,
            records: std::collections::HashMap::new(),
        }
    }

    /// Start a new pipeline record from input
    pub fn start_from_input(&mut self, source_id: Uuid, summary: &str) -> Uuid {
        let id = Uuid::new_v4();
        let now = Utc::now();

        let record = PipelineRecord {
            id,
            source_id,
            current_stage: LifecycleStep::Observation,
            completed_stages: Vec::new(),
            started_at: now,
            stage_entered_at: now,
            stage_data: vec![StageData {
                stage: LifecycleStep::Observation,
                timestamp: now,
                summary: summary.to_string(),
                confidence: None,
            }],
        };

        self.records.insert(id, record);

        // Enforce the max_items cap (Architecture §9): when the pipeline
        // exceeds its configured capacity, evict the oldest records first
        // so max_items is a live bound rather than dead configuration.
        while self.records.len() > self.max_items {
            let oldest_id = self
                .records
                .iter()
                .min_by_key(|(_, r)| r.started_at)
                .map(|(id, _)| *id);
            match oldest_id {
                Some(oid) => {
                    self.records.remove(&oid);
                }
                None => break,
            }
        }

        id
    }

    /// Advance to the next stage
    pub fn advance_stage(
        &mut self,
        record_id: &Uuid,
        stage: LifecycleStep,
        summary: &str,
        confidence: Option<f32>,
    ) -> bool {
        if let Some(record) = self.records.get_mut(record_id) {
            // Mark current stage as completed
            record.completed_stages.push(record.current_stage);

            // Update to new stage
            record.current_stage = stage;
            record.stage_entered_at = Utc::now();

            // Add stage data
            record.stage_data.push(StageData {
                stage,
                timestamp: Utc::now(),
                summary: summary.to_string(),
                confidence,
            });

            true
        } else {
            false
        }
    }

    /// Get a pipeline record
    pub fn get(&self, record_id: &Uuid) -> Option<&PipelineRecord> {
        self.records.get(record_id)
    }

    /// Get all records in a specific stage
    pub fn get_by_stage(&self, stage: LifecycleStep) -> Vec<&PipelineRecord> {
        self.records
            .values()
            .filter(|r| r.current_stage == stage)
            .collect()
    }

    /// Get pipeline statistics
    pub fn stats(&self) -> PipelineStats {
        let mut stage_counts = std::collections::HashMap::new();
        for record in self.records.values() {
            *stage_counts.entry(record.current_stage).or_insert(0) += 1;
        }

        PipelineStats {
            total_records: self.records.len(),
            stage_counts,
        }
    }

    /// Clean up old records
    pub fn cleanup(&mut self, max_age: chrono::Duration) {
        let cutoff = Utc::now() - max_age;
        self.records.retain(|_, record| record.started_at > cutoff);
    }
}

/// Pipeline statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineStats {
    pub total_records: usize,
    pub stage_counts: std::collections::HashMap<LifecycleStep, usize>,
}

impl Default for LearningPipeline {
    fn default() -> Self {
        Self::new(1000)
    }
}
