//! Experience recording for the CoObOpLoop.

use crate::experience::types::{ExperienceOutcome, ExperienceType};
use crate::scheduler::cooboploop::loop_runner_engine::{LoopRunner, LoopStage};
use crate::scheduler::cooboploop::post_task::PostTaskEvaluation;
use crate::scheduler::cooboploop::queue::AgentGoal;

/// Derive the initial assumptions (§15 / T10.2) a goal carries into execution:
/// the goal's OWN stated expectations and preconditions — what the executor
/// believed before acting. Only values the goal actually declares are recorded
/// (same honest-data policy as the proven-capabilities derivation above):
/// probability_of_success is skipped at 0.0 because the queue documents 0.0 as
/// "source does not assess it", and capability/dependency/cost lists are only
/// recorded when non-empty.
fn goal_initial_assumptions(goal: &AgentGoal) -> Vec<String> {
    let mut assumptions = Vec::new();
    assumptions.push(format!(
        "goal '{}' expects value {:.2}",
        goal.title, goal.expected_value
    ));
    assumptions.push(format!(
        "goal '{}' declares risk {:.2}",
        goal.title, goal.risk
    ));
    if goal.probability_of_success > 0.0 {
        assumptions.push(format!(
            "goal '{}' probability of success assessed at {:.2}",
            goal.title, goal.probability_of_success
        ));
    }
    if !goal.required_capabilities.is_empty() {
        assumptions.push(format!(
            "goal '{}' requires capabilities: {}",
            goal.title,
            goal.required_capabilities.join(", ")
        ));
    }
    if !goal.dependencies.is_empty() {
        assumptions.push(format!(
            "goal '{}' depends on: {}",
            goal.title,
            goal.dependencies.join(", ")
        ));
    }
    if let Some(deadline) = goal.deadline {
        assumptions.push(format!(
            "goal '{}' deadline {}",
            goal.title,
            deadline.to_rfc3339()
        ));
    }
    if let Some(cost) = goal.estimated_cost {
        assumptions.push(format!("goal '{}' estimated cost {:.2}", goal.title, cost));
    }
    if !goal.resource_requirements.is_empty() {
        assumptions.push(format!(
            "goal '{}' resource requirements: {}",
            goal.title,
            goal.resource_requirements.join(", ")
        ));
    }
    assumptions
}

/// Derive the corrections (§15 / T10.8) the post-task evaluation recorded for
/// future work: the evaluation's future-planning adjustment and its risk
/// adjustments (learning feedback). These are the evaluation's own recorded
/// corrections — no invented entries.
fn evaluation_corrections(evaluation: &PostTaskEvaluation) -> Vec<String> {
    let mut corrections = Vec::new();
    if let Some(ref adjustment) = evaluation.future_planning_adjustment {
        corrections.push(format!("future planning adjustment: {adjustment}"));
    }
    for adjustment in &evaluation.risk_adjustments {
        corrections.push(format!(
            "risk adjustment: {} {} (confidence impact {:.2})",
            adjustment.domain, adjustment.direction, adjustment.confidence_impact
        ));
    }
    corrections
}

/// Record experience after each cycle completion.
pub fn record_experience(runner: &mut LoopRunner) {
    runner.current_stage = LoopStage::RecordExperience;

    // Build an Experience record from the cycle state.
    if let Some(ref goal) = runner.selected_goal {
        let execution = runner.execution_result.as_deref().unwrap_or("unknown");
        let is_success = execution == "completed";

        // Capabilities the registry proves available (level >= 0.5), read
        // from the live registry. Honest data only: empty when the goal
        // declares no required capabilities instead of inventing entries.
        let proven_capabilities: Vec<String> = {
            let registry = match runner.capability_registry.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            goal.required_capabilities
                .iter()
                .filter(|name| {
                    let cap_id =
                        crate::scheduler::cooboploop::capability::CapabilityId::from_string(name);
                    registry
                        .get(&cap_id)
                        .is_some_and(|assessment| assessment.level >= 0.5)
                })
                .map(|name| format!("capability:{name}"))
                .collect()
        };

        let experience = crate::experience::types::Experience::new(
            format!("CoObOpLoop cycle: {}", goal.title),
            format!("Executed goal: {} (outcome: {})", goal.title, execution),
            ExperienceType::ToolExecution,
            Vec::new(),
        );

        // Set fields matching the actual Experience struct
        let mut exp = experience;
        exp.objective = goal.title.clone();
        exp.plan = format!("Plan for: {}", goal.title);
        exp.actions = vec![format!("Execute goal: {}", goal.title)];
        exp.tools_used = goal.required_capabilities.clone();
        exp.results = if is_success {
            vec![format!("Goal completed: {}", goal.title)]
        } else {
            vec![format!("Goal outcome: {}", execution)]
        };
        exp.failures = if !is_success {
            runner.post_task_evaluation.unexpected_problems.clone()
        } else {
            Vec::new()
        };
        exp.final_outcome = execution.to_string();
        exp.confidence = if is_success { 0.9 } else { 0.3 };
        exp.lessons_learned = if is_success {
            vec![format!("Successfully completed: {}", goal.title)]
        } else if execution == "failed" {
            runner.post_task_evaluation.unexpected_problems.clone()
        } else {
            Vec::new()
        };
        exp.tags = vec![goal.title.clone(), execution.to_string()];

        // True execution outcome: Experience::new defaults to
        // OutcomeKind::Success, so non-success cycles must overwrite it or
        // every consumer (LearningPipeline capability delta, coordinator
        // metrics, experience_records.final_outcome) sees a false success.
        exp.outcome = if is_success {
            ExperienceOutcome::success()
        } else if execution == "failed" {
            let reason = if runner.post_task_evaluation.unexpected_problems.is_empty() {
                execution.to_string()
            } else {
                runner.post_task_evaluation.unexpected_problems.join("; ")
            };
            ExperienceOutcome::failure(reason)
        } else {
            ExperienceOutcome::unknown()
        };

        // Learning fields (§15 / T10.9-T10.12), derived only from real
        // cycle state: registry-proven capabilities, actual failure causes,
        // and actual capability limitations. Never fabricated.
        exp.successful_strategies = if is_success {
            proven_capabilities.clone()
        } else {
            Vec::new()
        };
        exp.unsuccessful_strategies = if is_success {
            Vec::new()
        } else if runner.post_task_evaluation.unexpected_problems.is_empty() {
            vec![execution.to_string()]
        } else {
            runner.post_task_evaluation.unexpected_problems.clone()
        };
        exp.discovered_constraints = if is_success {
            Vec::new()
        } else {
            let mut constraints = Vec::new();
            if let Some(ref limitation) = runner.post_task_evaluation.capability_limitation {
                constraints.push(limitation.clone());
            }
            for problem in &runner.post_task_evaluation.unexpected_problems {
                if !constraints.contains(problem) {
                    constraints.push(problem.clone());
                }
            }
            constraints
        };
        exp.discovered_capabilities = proven_capabilities.clone();

        // §15 / T10.2 initial assumptions + §15 / T10.8 corrections: sourced
        // from real producer context — the goal's own stated expectations and
        // preconditions, and the post-task evaluation's recorded corrections
        // (future planning adjustment + risk adjustments). Never fabricated.
        exp.initial_assumptions = goal_initial_assumptions(goal);
        exp.corrections = evaluation_corrections(&runner.post_task_evaluation);

        tracing::debug!(
            "record_experience: goal '{}' outcome {:?}, proven capabilities: {}, unsuccessful strategies: {}, initial assumptions: {}, corrections: {}",
            goal.title,
            exp.outcome.kind,
            exp.discovered_capabilities.len(),
            exp.unsuccessful_strategies.len(),
            exp.initial_assumptions.len(),
            exp.corrections.len()
        );

        runner.latest_experience = Some(exp.clone());
        // Keep the research cascade's tier-3 input in sync
        // (research_engine.md §2: tier 3 checks the latest experience).
        if let Ok(mut manager) = runner.research_manager.lock() {
            manager.set_latest_experience(Some(exp.clone()));
        }

        // Persist via experience coordinator if available.
        if let Some(coordinator) = &runner.experience_coordinator {
            coordinator.process(exp);
            tracing::info!(
                "record_experience: persisted experience for goal '{}'",
                goal.title
            );
        }
    } else {
        tracing::debug!("record_experience: no selected goal to record experience for");
    }
}

/// Update knowledge state based on cycle outcomes.
pub fn update_knowledge(runner: &mut LoopRunner) {
    runner.current_stage = LoopStage::UpdateKnowledge;

    // If we have a completed experience, note lessons for knowledge base.
    if let Some(exp) = &runner.latest_experience
        && exp.outcome.kind == crate::experience::types::OutcomeKind::Success
    {
        for lesson in &exp.lessons_learned {
            if lesson.len() > 10 {
                tracing::info!("update_knowledge: lesson worth storing: {}", lesson);
            }
        }
    }

    // Capability deltas are applied exactly once, at production time, by
    // apply_learning_feedback (learning_feedback/mod.rs), which clamps every
    // mutation into [0.0, 1.0]. This stage must NOT replay learning_history:
    // replaying re-applied every past update on every cycle, so the success
    // path saturated at 1.0 regardless of real outcomes and the failure path
    // drifted negative without bound (this site lacked a lower clamp).
    // learning_history is a bounded recent-update buffer (capped at
    // MAX_LEARNING_HISTORY in cognitive_cycle/experience_glue.rs) kept for
    // cycle tracking and prompt-quality signals only.
    tracing::debug!(
        "update_knowledge: {} learning updates in bounded history buffer",
        runner.learning_history.len()
    );
}
