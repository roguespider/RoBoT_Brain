//! Planning logic for the CoObOpLoop.

use crate::planning::engine::types::{Plan, PlanStep, StepStatus};
use crate::scheduler::cooboploop::loop_runner_engine::{LoopRunner, LoopStage};

/// Generate a plan for the selected objective.
///
/// Populates supporting_knowledge and past_experiences from the knowledge store
/// and strategy tracker so planning for repeat goal types includes prior experience
/// (Fix 12 / CoObOpLoop.md §15 "Better Planning").
pub fn plan(runner: &mut LoopRunner) {
    runner.current_stage = LoopStage::Plan;

    if let Some(ref goal) = runner.selected_goal {
        // Gather supporting knowledge IDs from the shared knowledge store (Fix 12).
        let supporting_knowledge: Vec<uuid::Uuid> = {
            let kstore = runner.knowledge_store();
            let items = kstore.search(&goal.title);
            items.into_iter().take(5).map(|item| item.id).collect()
        };

        // Past experiences (Fix 12): reference real durable experiences by
        // UUID (the PlanStep contract) so planning steps cite prior outcomes,
        // and surface learned strategy recommendations as textual guidance.
        let past_experiences: Vec<uuid::Uuid> = match runner.experience_database.as_ref() {
            Some(database) => match database.connection() {
                Ok(conn) => {
                    let recent =
                        crate::database::queries::list_experiences(&conn, 50).unwrap_or_default();
                    recent.iter().take(5).map(|exp| exp.id).collect()
                }
                Err(error) => {
                    tracing::warn!("plan: failed to query recent experiences: {error}");
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        let strategy_hints = runner.get_strategy_recommendations(&goal.title);
        let mut execute_description = format!("Execute: {}", goal.title);
        if !strategy_hints.is_empty() {
            let bounded_hints: Vec<&str> =
                strategy_hints.iter().take(3).map(String::as_str).collect();
            execute_description.push_str(&format!(
                " (learned strategies: {})",
                bounded_hints.join("; ")
            ));
        }

        // Build a real plan from the goal's description and required capabilities.
        let mut steps: Vec<PlanStep> = Vec::new();

        if goal.required_capabilities.is_empty() {
            steps.push(PlanStep {
                id: uuid::Uuid::new_v4().to_string(),
                description: execute_description.clone(),
                action: goal.title.clone(),
                dependencies: Vec::new(),
                status: StepStatus::Pending,
                result: None,
                supporting_knowledge: supporting_knowledge.clone(),
                past_experiences: past_experiences.clone(),
            });
        } else {
            for (i, cap) in goal.required_capabilities.iter().enumerate() {
                steps.push(PlanStep {
                    id: uuid::Uuid::new_v4().to_string(),
                    description: format!("Verify capability: {}", cap),
                    action: format!("Verify_{}", cap),
                    dependencies: if i == 0 {
                        Vec::new()
                    } else {
                        vec![steps[i - 1].id.clone()]
                    },
                    status: StepStatus::Pending,
                    result: None,
                    supporting_knowledge: supporting_knowledge.clone(),
                    past_experiences: past_experiences.clone(),
                });
            }
            // Add the main execution step
            steps.push(PlanStep {
                id: uuid::Uuid::new_v4().to_string(),
                description: execute_description,
                action: goal.title.clone(),
                dependencies: steps.last().map(|s| vec![s.id.clone()]).unwrap_or_default(),
                status: StepStatus::Pending,
                result: None,
                supporting_knowledge: supporting_knowledge.clone(),
                past_experiences: past_experiences.clone(),
            });
        }

        // Fix 16: Delegate to the replaceable planning adapter when available.
        // Swapping the adapter changes loop behavior without modifying loop code.
        let plan = if let Some(ref adapters) = runner.runtime_adapters {
            adapters.planning.plan(goal)
        } else {
            Plan {
                id: uuid::Uuid::new_v4().to_string(),
                goal: goal.title.clone(),
                steps,
                status: crate::planning::engine::types::PlanStatus::InProgress,
                created_at: chrono::Utc::now(),
                completed_at: None,
                knowledge_used: Vec::new(),
                experiences_used: Vec::new(),
                confidence: 0.7,
            }
        };

        runner.current_plan = Some(plan);
        // Keep the research cascade's tier-6 workflow input in sync
        // (research_engine.md §2: tier 6 checks existing plans).
        if let Ok(mut manager) = runner.research_manager.lock() {
            manager.set_current_plan(runner.current_plan.clone());
        }
        let step_count = runner.current_plan.as_ref().map_or(0, |p| p.steps.len());
        tracing::info!(
            "plan: generated plan with {step_count} steps for goal '{}'",
            goal.title
        );
    } else {
        tracing::debug!("plan: no selected goal to generate plan for");
    }
}
