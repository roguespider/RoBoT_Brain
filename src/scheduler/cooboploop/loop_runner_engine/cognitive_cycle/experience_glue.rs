//! Experience glue — learning-pipeline wiring for the cycle's latest
//! experience record.
//!
//! Split out of the original `cognitive_cycle.rs` (LARGE_FILE_REFACTOR.md):
//! processes the latest experience into a LearningUpdate, applies learning
//! feedback to the capability registry and strategy tracker, feeds the
//! post-task evaluation, and persists the learning update.

use crate::scheduler::cooboploop::learning_feedback::apply_learning_feedback;
use crate::scheduler::cooboploop::loop_runner_engine::LoopRunner;

/// Maximum number of learning updates retained in the runner's recent-update
/// buffer (LoopRunner::learning_history). Capability deltas are applied
/// exactly once, at production time, by apply_learning_feedback; the buffer
/// itself is observability-only (cycle tracking, prompt-quality signals), so
/// capping it keeps memory flat across unbounded autonomous runs. Bounding
/// scheme: push-then-drain to the cap — the buffer always holds the most
/// recent MAX_LEARNING_HISTORY entries (a bounded tail ring).
const MAX_LEARNING_HISTORY: usize = 64;

impl LoopRunner {
    /// Wire the learning pipeline into the cycle (Section 15 / v0.0.2
    /// Chapter 26): process the latest experience into a LearningUpdate,
    /// feed the capability registry and strategy tracker, wire risk
    /// adjustments and post-task evaluation, and persist the row.
    pub(crate) fn wire_learning_feedback(&mut self) {
        if let Some(ref exp) = self.latest_experience {
            // Fix 16: Delegate to the replaceable learning adapter when available.
            let learning_update = if let Some(ref adapters) = self.runtime_adapters {
                adapters.learning.learn(exp)
            } else {
                crate::scheduler::cooboploop::learning_pipeline::LearningPipeline::process(exp)
            };
            // Apply learning feedback: knowledge store, capability registry, strategy tracker (§15).
            let mut cap_guard = match self.capability_registry.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            let mut strategy_guard = match self.strategy_tracker.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            apply_learning_feedback(
                self.knowledge_store.as_ref(),
                &mut cap_guard,
                &mut strategy_guard,
                &learning_update,
                exp,
            );
            // Wire risk_adjustments into evaluation system (Section 15: Risk Adjustment).
            for risk_adj in &learning_update.risk_adjustments {
                if risk_adj.adjustment == "increase_trust" {
                    self.post_task_evaluation
                        .increase_trust(&risk_adj.domain, risk_adj.confidence_impact);
                } else if risk_adj.adjustment == "decrease_trust" {
                    self.post_task_evaluation
                        .decrease_trust(&risk_adj.domain, risk_adj.confidence_impact);
                }
            }
            // Wire post-task evaluation with actual cycle data from experience
            for lesson in &exp.lessons_learned {
                self.post_task_evaluation.add_knowledge_gap(lesson.clone());
            }
            for failure in &exp.failures {
                self.post_task_evaluation.add_new_bug(failure.clone());
            }
            if let Some(ref constraint) = exp.discovered_constraints.first() {
                self.post_task_evaluation
                    .set_capability_limitation(constraint.to_string());
            }
            if let Some(ref score) = exp.score {
                self.post_task_evaluation
                    .set_efficiency_score(score.importance);
            }
            if let Some(ref refinement) = learning_update.strategy_refinements.first() {
                self.post_task_evaluation
                    .set_future_planning_adjustment(refinement.to_string());
            }
            if let Some(ref strategy) = exp.successful_strategies.first() {
                self.post_task_evaluation
                    .set_improvement_opportunity(strategy.to_string());
            }
            // Append to learning_history for cycle tracking, draining the
            // oldest entries so the buffer stays bounded (see
            // MAX_LEARNING_HISTORY above).
            self.learning_history.push(learning_update.clone());
            if self.learning_history.len() > MAX_LEARNING_HISTORY {
                let excess = self.learning_history.len() - MAX_LEARNING_HISTORY;
                self.learning_history.drain(..excess);
            }
            // Persist the learning update so the self-improvement readers
            // (check_reasoning_workflows, check_inference_performance) observe
            // real rows instead of an always-empty learning_updates table.
            if let Err(e) = self.persist_learning_update(exp, &learning_update) {
                tracing::warn!("Failed to persist learning update: {e}");
            }
        }
    }

    /// Persist a processed learning update to the learning_updates table
    /// (CoObOpLoop.md §15). The self-improvement checks
    /// check_reasoning_workflows and check_inference_performance query this
    /// table; without these rows they always observe an empty table and never
    /// raise objectives. Uses the same database path resolution as the readers
    /// (sources::helpers::resolve_db_path).
    fn persist_learning_update(
        &self,
        experience: &crate::experience::types::experience::Experience,
        update: &crate::scheduler::cooboploop::learning_pipeline::LearningUpdate,
    ) -> Result<(), String> {
        let db_path = crate::scheduler::cooboploop::sources::helpers::resolve_db_path();
        let conn = rusqlite::Connection::open(&db_path)
            .map_err(|e| format!("Failed to open database for learning update: {e}"))?;
        let serialize_updates = |value: serde_json::Value| -> String {
            serde_json::to_string(&value).unwrap_or_else(|error| {
                tracing::warn!("Failed to serialize learning update field: {error}");
                "[]".to_string()
            })
        };
        let capability_json =
            serialize_updates(serde_json::to_value(&update.capability_updates).unwrap_or_default());
        let knowledge_json = serialize_updates(
            serde_json::to_value(&update.knowledge_additions).unwrap_or_default(),
        );
        let strategy_json = serialize_updates(
            serde_json::to_value(&update.strategy_refinements).unwrap_or_default(),
        );
        let risk_json =
            serialize_updates(serde_json::to_value(&update.risk_adjustments).unwrap_or_default());
        let success = i64::from(matches!(
            experience.outcome.kind,
            crate::experience::types::outcome::OutcomeKind::Success
        ));
        conn.execute(
            "INSERT INTO learning_updates (
                topic, success, confidence, capability_updates,
                knowledge_additions, strategy_refinements, risk_adjustments
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                experience.title,
                success,
                f64::from(experience.confidence),
                capability_json,
                knowledge_json,
                strategy_json,
                risk_json,
            ],
        )
        .map_err(|e| format!("Failed to insert learning update row: {e}"))?;
        Ok(())
    }
}
