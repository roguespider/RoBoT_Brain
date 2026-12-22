//! Experience recording for the CoObOpLoop.

use crate::experience::types::{ExperienceOutcome, ExperienceType};
use crate::scheduler::cooboploop::loop_runner_engine::{LoopRunner, LoopStage};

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

        tracing::debug!(
            "record_experience: goal '{}' outcome {:?}, proven capabilities: {}, unsuccessful strategies: {}",
            goal.title,
            exp.outcome.kind,
            exp.discovered_capabilities.len(),
            exp.unsuccessful_strategies.len()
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

    // Update capability registry based on learning history.
    let updates_count = runner.learning_history.len();
    let mut rec_guard = match runner.capability_registry.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    for update in &runner.learning_history {
        // Apply capability updates from learning.
        for cap_update in &update.capability_updates {
            let cap_id = crate::scheduler::cooboploop::capability::CapabilityId::from_string(
                &cap_update.capability_id,
            );
            if let Some(existing) = rec_guard.get(&cap_id) {
                let new_level = (existing.level + cap_update.level_delta).min(1.0);
                let assessment = crate::scheduler::cooboploop::capability::CapabilityAssessment {
                    id: cap_id,
                    name: cap_update.capability_id.clone(),
                    level: new_level,
                    last_assessed: Some(chrono::Utc::now()),
                    success_rate: existing.success_rate,
                };
                rec_guard.update(assessment);
            }
        }
    }

    tracing::debug!(
        "update_knowledge: {} learning updates applied",
        updates_count
    );
}
