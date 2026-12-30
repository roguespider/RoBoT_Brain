//! Self-Improvement and Evolution (Architecture Chapter 26).
//!
//! Splits: types, records, candidates, managers modules.

pub mod candidates;
pub mod managers;
pub mod records;
pub mod types;

pub use candidates::ControlledExperiment;
pub use candidates::ImprovementCandidate;
pub use managers::{EvolutionManager, FullEvolutionManager};
pub use records::{
    ArchitectureEvolutionRecord, EvolutionMemoryRecord, GraphEvolutionRecord,
    MemoryEvolutionRecord, SkillEvolutionRecord, WorkflowEvolutionRecord,
};
pub use types::{EvolutionLadder, EvolutionStage, ImprovementPipeline};

use std::collections::HashMap;

/// Run the evolution loop over experiences.
///
/// Analyzes experiences for patterns, creates improvement candidates,
/// and generates LearningUpdate objects based on the analysis.
///
/// Per Architecture §26: Evolution processes experiences through the
/// Improvement Pipeline (Observation → CandidateGeneration → HypothesisTesting
/// → Experimentation → SkillEvolution → WorkflowEvolution → MemoryEvolution
/// → GraphEvolution → ArchitectureEvolution → Consolidation).
pub fn run_evolution_loop(
    experiences: &[crate::common::data_contracts::experience_record::ExperienceRecord],
) -> Vec<crate::common::data_contracts::learning_update::LearningUpdate> {
    if experiences.is_empty() {
        tracing::debug!("No experiences to process");
        return Vec::new();
    }

    let mut updates = Vec::new();

    // Group experiences by context signature for pattern analysis
    let mut context_groups: HashMap<
        &str,
        Vec<&crate::common::data_contracts::experience_record::ExperienceRecord>,
    > = HashMap::new();
    for exp in experiences {
        context_groups
            .entry(exp.context_signature.as_str())
            .or_default()
            .push(exp);
    }

    // Analyze each context group for patterns
    for (context, group_exps) in &context_groups {
        let success_count = group_exps.iter().filter(|e| e.success).count();
        let total_failure_count = group_exps.len() - success_count;
        let success_rate = if group_exps.is_empty() {
            0.0
        } else {
            success_count as f64 / group_exps.len() as f64
        };

        // Generate learning updates based on pattern analysis
        updates.extend(generate_success_updates(context, group_exps, success_rate));
        updates.extend(generate_failure_updates(
            context,
            group_exps,
            total_failure_count,
        ));
        updates.extend(generate_efficiency_updates(context, group_exps));
        updates.extend(generate_confidence_updates(
            context,
            group_exps,
            success_rate,
        ));
    }

    // Generate general learning updates
    let total_success = experiences.iter().filter(|e| e.success).count();
    let total_failure_count = experiences.len() - total_success;
    let overall_success_rate = if experiences.is_empty() {
        0.0
    } else {
        total_success as f64 / experiences.len() as f64
    };

    if overall_success_rate > 0.7 {
        updates.push(learning_update(
            crate::common::data_contracts::learning_update::LearningAction::StrengthenRelationship,
            "system",
            "overall_success",
            &format!(
                "High overall success rate: {:.1}%",
                overall_success_rate * 100.0
            ),
        ));
    } else if overall_success_rate < 0.3 {
        updates.push(learning_update(
            crate::common::data_contracts::learning_update::LearningAction::RefineWorkflow,
            "system",
            "overall_failure",
            &format!(
                "Low overall success rate: {:.1}%, {} failures detected, workflow refinement needed",
                overall_success_rate * 100.0,
                total_failure_count
            ),
        ));
    }

    tracing::debug!(update_count = updates.len(), "Evolution loop complete");

    updates
}

/// Generate learning updates for successful experiences.
fn generate_success_updates(
    context: &str,
    experiences: &[&crate::common::data_contracts::experience_record::ExperienceRecord],
    success_rate: f64,
) -> Vec<crate::common::data_contracts::learning_update::LearningUpdate> {
    let mut updates = Vec::new();

    // Strengthen successful strategies
    updates.push(learning_update(
        crate::common::data_contracts::learning_update::LearningAction::StrengthenRelationship,
        "context",
        context,
        &format!(
            "Successful pattern in context '{}', success rate: {:.1}%",
            context,
            success_rate * 100.0
        ),
    ));

    // Archive successful lessons
    for exp in experiences {
        for lesson in &exp.lessons_learned {
            updates.push(learning_update(
                crate::common::data_contracts::learning_update::LearningAction::CreateMemory,
                "lesson",
                &format!("lesson_{}", exp.id),
                &format!("Successful lesson from context '{}': {}", context, lesson),
            ));
        }
    }

    updates
}

/// Generate learning updates for failed experiences.
fn generate_failure_updates(
    context: &str,
    experience_list: &[&crate::common::data_contracts::experience_record::ExperienceRecord],
    failure_count: usize,
) -> Vec<crate::common::data_contracts::learning_update::LearningUpdate> {
    let mut updates = Vec::new();

    if failure_count > 0 {
        // Use experience_list to get the first failure's goal for context
        let first_failure = experience_list
            .iter()
            .find(|e| !e.success)
            .map(|e| e.goal.as_str())
            .unwrap_or("unknown");

        updates.push(learning_update(
            crate::common::data_contracts::learning_update::LearningAction::WeakenRelationship,
            "context",
            context,
            &format!(
                "Failed pattern in context '{}', {} failures detected, goal: '{}'",
                context, failure_count, first_failure
            ),
        ));

        // Recommend workflow refinement for repeated failures
        if failure_count >= 2 {
            updates.push(learning_update(
                crate::common::data_contracts::learning_update::LearningAction::RefineWorkflow,
                "workflow",
                &format!("workflow_{}", context),
                &format!(
                    "Repeated failures in context '{}', workflow refinement recommended",
                    context
                ),
            ));
        }
    }

    updates
}

/// Generate learning updates based on execution efficiency.
fn generate_efficiency_updates(
    context: &str,
    experiences: &[&crate::common::data_contracts::experience_record::ExperienceRecord],
) -> Vec<crate::common::data_contracts::learning_update::LearningUpdate> {
    let mut updates = Vec::new();

    // Calculate average execution time
    let total_time: u64 = experiences.iter().map(|e| e.execution_time_ms).sum();
    let avg_time = if experiences.is_empty() {
        0
    } else {
        total_time / experiences.len() as u64
    };

    // Fast execution suggests good performance
    if avg_time < 100 {
        updates.push(learning_update(
            crate::common::data_contracts::learning_update::LearningAction::StrengthenRelationship,
            "efficiency",
            context,
            &format!(
                "Fast average execution ({:.0}ms) in context '{}'",
                avg_time as f64, context
            ),
        ));
    } else if avg_time > 1000 {
        updates.push(learning_update(
            crate::common::data_contracts::learning_update::LearningAction::RefineWorkflow,
            "performance",
            context,
            &format!(
                "Slow average execution ({:.0}ms) in context '{}', optimization needed",
                avg_time as f64, context
            ),
        ));
    }

    updates
}

/// Generate learning updates based on confidence changes.
fn generate_confidence_updates(
    context: &str,
    experiences: &[&crate::common::data_contracts::experience_record::ExperienceRecord],
    success_rate: f64,
) -> Vec<crate::common::data_contracts::learning_update::LearningUpdate> {
    let mut updates = Vec::new();

    // Calculate average confidence change
    let total_confidence: f32 = experiences.iter().map(|e| e.confidence_change).sum();
    let avg_confidence = if experiences.is_empty() {
        0.0
    } else {
        total_confidence / experiences.len() as f32
    };

    // Positive confidence change suggests learning
    if avg_confidence > 0.1 {
        updates.push(learning_update(
            crate::common::data_contracts::learning_update::LearningAction::UpdateConfidence,
            "confidence",
            context,
            &format!(
                "Positive confidence growth ({:.2}) in context '{}', success rate: {:.1}%",
                avg_confidence,
                context,
                success_rate * 100.0
            ),
        ));
    }

    updates
}

/// Create a LearningUpdate with standard metadata.
fn learning_update(
    action: crate::common::data_contracts::learning_update::LearningAction,
    target_kind: &str,
    target_id: &str,
    reason: &str,
) -> crate::common::data_contracts::learning_update::LearningUpdate {
    crate::common::data_contracts::learning_update::LearningUpdate::new(
        action,
        target_kind,
        target_id,
        reason,
    )
}
