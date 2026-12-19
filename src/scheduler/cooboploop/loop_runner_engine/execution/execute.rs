//! Execution logic for the CoObOpLoop.

use crate::scheduler::cooboploop::loop_runner_engine::{LoopRunner, LoopStage};
use crate::scheduler::cooboploop::queue::{AgentGoal, GoalStatus};

/// Execute the selected objective through its lifecycle.
/// Updates capability levels based on execution outcomes per CoObOpLoop.md §6.
pub fn execute(runner: &mut LoopRunner) {
    runner.current_stage = LoopStage::Execute;

    if let Some(ref goal) = runner.selected_goal {
        // Activate the goal per the A.1 state machine before the outcome is
        // computed: Evaluating -> Accepted -> Queued -> Active, or
        // Queued -> Active when the goal was already queued (e.g. enqueued
        // by a tool or unblocked).
        let current_status = match runner.queue_guard().get(&goal.id) {
            Some(goal_record) => goal_record.status,
            None => {
                tracing::warn!(
                    "execute: selected goal '{}' not found in queue; skipping execution",
                    goal.id
                );
                return;
            }
        };
        let activation: Result<(), String> = match current_status {
            GoalStatus::Evaluating => runner
                .queue_guard()
                .transition(&goal.id, GoalStatus::Accepted)
                .and_then(|()| {
                    runner
                        .queue_guard()
                        .transition(&goal.id, GoalStatus::Queued)
                })
                .and_then(|()| {
                    runner
                        .queue_guard()
                        .transition(&goal.id, GoalStatus::Active)
                }),
            GoalStatus::Queued => runner
                .queue_guard()
                .transition(&goal.id, GoalStatus::Active),
            other => Err(format!(
                "goal '{}' is in state {:?} and cannot be activated for execution",
                goal.id, other
            )),
        };
        if let Err(e) = activation {
            tracing::warn!("execute: failed to activate goal '{}': {e}", goal.id);
            return;
        }

        // Determine execution outcome (Fix 15: use real skill execution when available).
        // When a SkillExecutor is wired, attempt real skill execution for the goal.
        // Fall back to capability-level comparison when no executor is available.
        let outcome = if let Some(ref executor) = runner.skill_executor {
            // Try to find a matching skill for this goal and execute it.
            let skill_id = goal.required_capabilities.first().cloned();
            if let Some(sid) = skill_id {
                // Use the tokio handle from the research manager to block on async execution.
                let handle = runner.tokio_handle_for_execution();
                match handle {
                    Some(h) => {
                        let exec = std::sync::Arc::clone(executor);
                        let sid_owned = sid.clone();
                        let goal_title = goal.title.clone();
                        // Build an ExecutionContext for the skill invocation.
                        let context = crate::execution::skills::context::ExecutionContext {
                            task: goal_title.clone(),
                            parameters: std::collections::HashMap::new(),
                            working_memory: std::collections::HashMap::new(),
                            knowledge_context: Vec::new(),
                            time_limit_secs: None,
                        };
                        // Block on the async skill execution within the tokio runtime.
                        let result = h
                            .block_on(async move { exec.execute_skill(&sid_owned, context).await });
                        match result {
                            Ok(_) => "completed",
                            Err(_) => "failed",
                        }
                    }
                    None => {
                        // No tokio handle available; fall back to capability check.
                        tracing::debug!(
                            "execute: no tokio handle for skill execution, using capability fallback"
                        );
                        if runner.all_caps_sufficient(goal) {
                            "completed"
                        } else {
                            "failed"
                        }
                    }
                }
            } else {
                // No required capabilities means no skill to execute; use capability check.
                if runner.all_caps_sufficient(goal) {
                    "completed"
                } else {
                    "failed"
                }
            }
        } else {
            // No SkillExecutor wired; use capability-level comparison (Section 6).
            if runner.all_caps_sufficient(goal) {
                "completed"
            } else {
                "failed"
            }
        };
        runner.execution_result = Some(outcome.to_string());

        // Update capability levels based on outcome per CoObOpLoop.md §6.
        match outcome {
            "completed" => {
                tracing::info!("Execution completed: {}", goal.title);
                // Increase capability level for required capabilities.
                let mut cap_guard = match runner.capability_registry.lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
                let mut updates = Vec::new();
                for cap_id_str in &goal.required_capabilities {
                    let cap_id =
                        crate::scheduler::cooboploop::capability::CapabilityId::from_string(
                            cap_id_str,
                        );
                    if let Some(assessment) = cap_guard.get(&cap_id) {
                        let new_level = (assessment.level + 0.05).min(1.0);
                        updates.push(
                            crate::scheduler::cooboploop::capability::CapabilityAssessment {
                                id: cap_id.clone(),
                                name: cap_id_str.clone(),
                                level: new_level,
                                last_assessed: Some(chrono::Utc::now()),
                                success_rate: assessment.success_rate,
                            },
                        );
                        tracing::debug!(
                            "Capability updated: {} level {} -> {}",
                            cap_id_str,
                            assessment.level,
                            new_level
                        );
                    }
                }
                for updated in updates {
                    cap_guard.update(updated);
                }
                // Fix 18f: Record success in the EMA-based capability registry so
                // success_rate stays in sync during in-loop execution.
                for cap_id_str in &goal.required_capabilities {
                    let cap_id =
                        crate::scheduler::cooboploop::capability::CapabilityId::from_string(
                            cap_id_str,
                        );
                    if let Err(err) = cap_guard.record_success(&cap_id) {
                        tracing::warn!(
                            "Capability success recording failed for {}: {}",
                            cap_id_str,
                            err
                        );
                    }
                }
            }
            "failed" => {
                tracing::warn!("Execution failed: {}", goal.title);
                // Record failure in self-improvement pipeline.
                if let Ok(mut pipeline) = runner.self_improvement_pipeline.lock() {
                    pipeline.record_failure(goal.title.clone());
                }
                // Decrease capability level for required capabilities.
                let mut cap_guard = match runner.capability_registry.lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
                let mut updates = Vec::new();
                for cap_id_str in &goal.required_capabilities {
                    let cap_id =
                        crate::scheduler::cooboploop::capability::CapabilityId::from_string(
                            cap_id_str,
                        );
                    if let Some(assessment) = cap_guard.get(&cap_id) {
                        let new_level = (assessment.level - 0.03).max(0.0);
                        updates.push(
                            crate::scheduler::cooboploop::capability::CapabilityAssessment {
                                id: cap_id.clone(),
                                name: cap_id_str.clone(),
                                level: new_level,
                                last_assessed: Some(chrono::Utc::now()),
                                success_rate: assessment.success_rate,
                            },
                        );
                        tracing::debug!(
                            "Capability reduced: {} level {} -> {}",
                            cap_id_str,
                            assessment.level,
                            new_level
                        );
                    }
                }
                for updated in updates {
                    cap_guard.update(updated);
                }
                // Fix 18f: Record failure in the EMA-based capability registry so
                // success_rate stays in sync during in-loop execution.
                for cap_id_str in &goal.required_capabilities {
                    let cap_id =
                        crate::scheduler::cooboploop::capability::CapabilityId::from_string(
                            cap_id_str,
                        );
                    if let Err(err) = cap_guard.record_failure(&cap_id) {
                        tracing::warn!(
                            "Capability failure recording failed for {}: {}",
                            cap_id_str,
                            err
                        );
                    }
                }
            }
            _ => {
                tracing::debug!("Execution outcome: {} for goal: {}", outcome, goal.title);
            }
        }

        // Trigger capability development if capability gaps detected.
        if let Some(ref cap_gap) = runner.selected_goal {
            for cap_id_str in &cap_gap.required_capabilities {
                let cap_id =
                    crate::scheduler::cooboploop::capability::CapabilityId::from_string(cap_id_str);
                let gap_guard = match runner.capability_registry.lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
                if let Some(assessment) = gap_guard.get(&cap_id)
                    && assessment.level < 0.5
                {
                    // Capability gap detected — generate development objective.
                    let dev_goal = AgentGoal {
                        id: format!("capability_dev_{}", uuid::Uuid::new_v4()),
                        title: format!(
                            "Develop capability: {} (current level: {:.2})",
                            cap_id_str, assessment.level
                        ),
                        description: format!(
                            "Capability {} at {:.2} requires development before execution",
                            cap_id_str, assessment.level
                        ),
                        status: crate::scheduler::cooboploop::queue::GoalStatus::Discovered,
                        priority: 0.8,
                        source: crate::scheduler::cooboploop::sources::ObjectiveSource::ImprovementTarget,
                        expected_value: 0.9,
                        risk: 0.2,
                        learning_value: 0.9,
                        required_capabilities: Vec::new(),
                        dependencies: Vec::new(),
                        deadline: None,
                        execution_history: Vec::new(),
                        completion_state: None,
                        creation_timestamp: Some(chrono::Utc::now()),
                        last_evaluation: None,
                        ..Default::default()
                    };
                    if runner.queue_guard().enqueue(&dev_goal).is_ok() {
                        tracing::info!("Capability development objective enqueued: {}", cap_id_str);
                    }
                    break; // Only generate one development objective per cycle.
                }
            }
        }
    } else {
        tracing::debug!("No selected goal to execute");
    }
}
