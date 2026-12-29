//! Objective selection for the CoObOpLoop.

use crate::scheduler::cooboploop::evaluation::GoalEvaluator;
use crate::scheduler::cooboploop::loop_runner_engine::objectives::collect::return_to_queue;
use crate::scheduler::cooboploop::loop_runner_engine::{LoopRunner, LoopStage};
use crate::scheduler::cooboploop::{AgentGoal, GoalStatus};

/// Select the next objective based on current state and priority.
pub fn select_objective(runner: &mut LoopRunner) -> Option<AgentGoal> {
    runner.current_stage = LoopStage::SelectObjective;

    // Wire GoalEvaluator for priority computation (§5 / T-COO-17 / T-COO-42).
    // Fix 13: Wire mission and registries so mission_boost fires in-loop.
    let mut evaluator = GoalEvaluator::default();
    // Fix 6: honor the configured priority policy in autonomous selection.
    // The MCP handler shares its PriorityPolicyRegistry with the LoopRunner,
    // so cooboploop_set_priority_policy now drives which goal the autonomous
    // loop selects, instead of only affecting MCP-side evaluation.
    let configured_policy: Box<dyn crate::scheduler::cooboploop::evaluation::PriorityPolicyTrait> = {
        let registry_guard = match runner.policy_registry.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        // The registry stores the policy as Box<dyn PriorityPolicyTrait>
        // (not Clone), so reconstruct the configured policy class from its
        // Debug name — the same mapping the MCP dispatch path uses.
        let policy_name = format!("{:?}", registry_guard.current_policy());
        match policy_name.as_str() {
            name if name.contains("Conservative") => {
                Box::new(crate::scheduler::cooboploop::evaluation::ConservativePriorityPolicy)
            }
            name if name.contains("Strategic") => {
                Box::new(crate::scheduler::cooboploop::evaluation::StrategicPolicy)
            }
            name if name.contains("Exploration") => {
                Box::new(crate::scheduler::cooboploop::evaluation::ExplorationPolicy)
            }
            _ => Box::new(crate::scheduler::cooboploop::evaluation::DefaultPriorityPolicy),
        }
    };
    evaluator.set_policy(configured_policy);
    evaluator.set_mission(runner.mission().to_string());
    evaluator.set_capability_registry(std::sync::Arc::clone(&runner.capability_registry));
    evaluator.set_strategic_registry(std::sync::Arc::clone(&runner.strategic_registry));
    // §5 Current Workload: feed live queue state (backlog depth + in-flight
    // Active goals) into the evaluator so the workload factor reflects real
    // backpressure at selection time.
    let (queue_depth, active_count) = {
        let guard = runner.queue_guard();
        let depth = guard.len();
        let active = guard
            .goals
            .values()
            .filter(|g| g.status == GoalStatus::Active)
            .count();
        (depth, active)
    };
    evaluator.set_queue_stats(queue_depth, active_count);

    // Check capability readiness for queued objectives.
    let mut best_goal: Option<AgentGoal> = None;
    let mut best_priority = 0.0;
    // Fix 18e: goals rejected by a capability/dependency gate while parked in
    // Evaluating would otherwise zombie there forever; they return to Discovered.
    let mut gate_failed: Vec<AgentGoal> = Vec::new();

    let queued_goals: Vec<AgentGoal> = runner.queue_guard().iter().cloned().collect();
    for goal in &queued_goals {
        // Selection eligibility per the A.1 state machine: terminal goals are
        // finished, and Active/Verifying/Deferred goals are in-flight or parked,
        // so none of them may be re-selected (CoObOpLoop.md sections 4 and 7).
        if goal.status.is_terminal()
            || matches!(
                goal.status,
                GoalStatus::Active | GoalStatus::Verifying | GoalStatus::Deferred
            )
        {
            continue;
        }

        // G6 (HighUncertainty): when the capability comparison for an eligible
        // goal is uncertain, the condition "capability assessment uncertain"
        // (§11 L433-442) genuinely occurs — create a research objective so the
        // loop can discover the missing capability. Topics are stable per goal
        // (uncertain-capabilities:<id>) so ResearchManager's dedupe prevents
        // churn across cycles.
        if evaluator.capability_requirement(goal)
            == crate::scheduler::cooboploop::evaluation::CapabilityRequirement::Uncertain
        {
            let topic = format!("uncertain-capabilities:{}", goal.id);
            let expected_knowledge = format!(
                "Research needed to resolve uncertain capability requirements for goal '{}'",
                goal.id
            );
            let mut research = match runner.research_manager.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            research.create_objective(
                topic,
                crate::scheduler::cooboploop::research::ResearchTrigger::HighUncertainty,
                crate::scheduler::cooboploop::research::PersistenceTarget::Both,
                expected_knowledge,
            );
        }

        // Check if we have sufficient capabilities for this goal.
        let cap_check_guard = match runner.capability_registry.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let has_capability = goal.required_capabilities.iter().all(|cap_id| {
            let cap_id_obj =
                crate::scheduler::cooboploop::capability::CapabilityId::from_string(cap_id);
            cap_check_guard
                .get(&cap_id_obj)
                .is_some_and(|a| a.level >= 0.5)
        });
        drop(cap_check_guard);

        // Dependency resolution per spec §20: only select goals whose
        // dependencies are all in Completed status (§4 state transitions).
        let deps_resolved = if goal.dependencies.is_empty() {
            true
        } else {
            goal.dependencies.iter().all(|dep_id| {
                queued_goals.iter().any(|dep_goal| {
                    dep_goal.id == *dep_id && dep_goal.status == GoalStatus::Completed
                })
            })
        };

        if has_capability && deps_resolved {
            // Use computed priority from GoalEvaluator (§5) rather than stored priority.
            let computed_priority = evaluator.compute_priority(goal);
            // §15 Learning Feedback ("Learning SHALL allow future Objective
            // Evaluation and Planning to improve"): trust learned from past
            // experiences in this goal's domain adjusts its evaluation.
            let trust_modifier = runner.post_task_evaluation.goal_priority_modifier(goal);
            let adjusted_priority = (computed_priority + trust_modifier).clamp(0.0, 1.0);
            if adjusted_priority > best_priority {
                best_priority = adjusted_priority;
                best_goal = Some(goal.clone());
            }
        } else if !deps_resolved && goal.status == GoalStatus::Queued {
            // Mark goals with unmet dependencies as Blocked per spec §4
            if let Err(e) = runner
                .queue_guard()
                .transition(&goal.id, GoalStatus::Blocked)
            {
                tracing::warn!("block failed: {e}");
            }
            tracing::debug!(
                "select_objective: goal '{}' blocked by unmet dependencies",
                goal.title
            );
        } else if goal.status == GoalStatus::Evaluating {
            // Fix 18e: a goal parked in Evaluating failed a capability or
            // dependency gate; return it to Discovered so it re-enters the
            // normal evaluation flow on a later cycle (Evaluating->Discovered
            // is a valid A.1 transition).
            gate_failed.push(goal.clone());
        }
    }

    if !gate_failed.is_empty() {
        let returned = return_to_queue(runner, &gate_failed);
        tracing::debug!(
            "select_objective: returned {} gate-failed goal(s) to Discovered",
            returned
        );
    }

    if let Some(ref selected) = best_goal {
        runner.selected_goal = Some(selected.clone());
        // Advance the selected goal along the A.1 state machine so the
        // execution stage can activate it: Discovered is (re-)evaluated,
        // Accepted and Blocked (dependencies now resolved) move to the
        // execution queue; a goal that is already Evaluating or Queued
        // needs no selection transition.
        let selection_transition: Option<GoalStatus> = match selected.status {
            GoalStatus::Discovered => Some(GoalStatus::Evaluating),
            GoalStatus::Accepted => Some(GoalStatus::Queued),
            GoalStatus::Blocked => Some(GoalStatus::Queued),
            _ => None,
        };
        match selection_transition {
            Some(next_status) => {
                if let Err(e) = runner
                    .queue_guard()
                    .transition(&selected.id, next_status.clone())
                {
                    tracing::warn!(
                        "select_objective: transition to {:?} failed for goal '{}': {e}",
                        next_status,
                        selected.id
                    );
                } else {
                    tracing::info!(
                        "select_objective: selected goal '{}' with computed priority {:.2}",
                        selected.title,
                        best_priority
                    );
                }
            }
            None => {
                tracing::info!(
                    "select_objective: selected goal '{}' (already {:?}) with computed priority {:.2}",
                    selected.title,
                    selected.status,
                    best_priority
                );
            }
        }
        // Record the selection decision (Architecture §27.10
        // decision_records): which goal the loop selected and why. The
        // goal id doubles as the correlation ID, linking this record with
        // the verification-stage record for the same goal.
        let payload = serde_json::json!({
            "goal_id": selected.id,
            "title": selected.title,
            "computed_priority": best_priority,
            "queue_depth": queued_goals.len(),
        });
        let reasoning = format!(
            "selected goal '{}' with computed priority {:.2} from {} queued goal(s)",
            selected.title,
            best_priority,
            queued_goals.len()
        );
        if let Err(e) = crate::tracing::record_decision(
            &selected.id,
            "objective_selection",
            &reasoning,
            f64::from(best_priority),
            payload,
        ) {
            tracing::warn!(error = %e, "Failed to record selection decision");
        }
    } else {
        tracing::debug!(
            "select_objective: no eligible goal found (queue size: {})",
            queued_goals.len()
        );
    }

    best_goal
}
