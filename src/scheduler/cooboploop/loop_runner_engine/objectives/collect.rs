//! Objective collection and evaluation for the CoObOpLoop.

use crate::scheduler::cooboploop::evaluation::GoalEvaluator;
use crate::scheduler::cooboploop::loop_runner_engine::{LoopRunner, LoopStage};
use crate::scheduler::cooboploop::{AgentGoal, GoalStatus};

/// Observe current system state before collecting objectives.
///
/// Fix 14: Populates a per-cycle environment snapshot (queue depth, capability
/// summary, hardware availability, knowledge count, strategic objectives) stored
/// on the runner for downstream stages.
pub fn observe_state(runner: &mut LoopRunner) -> Result<(), String> {
    runner.current_stage = LoopStage::ObserveState;

    let queue_depth = runner.queue_guard().len();
    let capability_count = runner
        .capability_registry
        .lock()
        .map(|g| g.list().len())
        .unwrap_or(0);
    let hardware_available = runner
        .hardware_discovery
        .lock()
        .map(|d| d.detect().is_some())
        .unwrap_or(false);
    let knowledge_count = runner.knowledge_store().get_all().len();
    let strategic_objective_count = runner
        .strategic_registry
        .lock()
        .map(|g| g.list().len())
        .unwrap_or(0);

    runner.observation_snapshot = Some(
        crate::scheduler::cooboploop::loop_runner_engine::CycleObservation {
            queue_depth,
            capability_count,
            hardware_available,
            knowledge_count,
            strategic_objective_count,
            observed_at: chrono::Utc::now(),
        },
    );

    tracing::debug!(
        "observe_state: queue={}, capabilities={}, hardware={}, knowledge={}, strategic={}",
        queue_depth,
        capability_count,
        hardware_available,
        knowledge_count,
        strategic_objective_count
    );
    Ok(())
}

/// Collect objectives from all sources and queue them for processing.
/// Per CoObOpLoop.md §18: strategic objectives SHALL provide direction
/// when no immediate task exists. Active strategic objectives are
/// converted to AgentGoal entries and enqueued into the objective queue.
pub fn collect_objectives(runner: &mut LoopRunner) {
    runner.current_stage = LoopStage::CollectObjectives;

    // Feed active strategic objectives into the objective queue (§18 / T-COO-21).
    // Per CoObOpLoop.md §18: strategic objectives SHALL provide direction
    // when no immediate task exists.
    if let Ok(strategic_guard) = runner.strategic_registry.lock() {
        let active_objectives: Vec<_> = strategic_guard
            .list()
            .iter()
            .filter(|o| o.status == "active")
            .collect();

        for strategic in active_objectives {
            // Check if this strategic objective is already in the queue.
            let already_queued = runner
                .queue_guard()
                .iter()
                .any(|g| g.title.contains(&strategic.name));

            if !already_queued {
                let goal = AgentGoal {
                    id: format!("strategic_{}", uuid::Uuid::new_v4()),
                    title: strategic.name.clone(),
                    description: format!(
                        "Strategic objective: {} (category: {:?})",
                        strategic.name, strategic.category
                    ),
                    status: GoalStatus::Discovered,
                    priority: 0.7,
                    source:
                        crate::scheduler::cooboploop::sources::ObjectiveSource::StrategicObjective,
                    expected_value: 0.8,
                    risk: 0.3,
                    learning_value: 0.6,
                    required_capabilities: Vec::new(),
                    dependencies: Vec::new(),
                    deadline: None,
                    execution_history: Vec::new(),
                    completion_state: None,
                    creation_timestamp: Some(chrono::Utc::now()),
                    last_evaluation: None,
                    ..Default::default()
                };
                if runner.queue_guard().enqueue(&goal).is_ok() {
                    tracing::info!("Collected strategic objective: {}", strategic.name);
                }
            }
        }
    }

    // Discover external opportunities via ObjectiveSourceRegistry (§3.2 / T-COO-40).
    // Wires OpportunityIntake::process() into the cognitive cycle.
    for goal in runner.objective_source_registry.discover_all() {
        let already_queued = runner.queue_guard().iter().any(|g| g.title == goal.title);
        if !already_queued && runner.queue_guard().enqueue(&goal).is_ok() {
            tracing::info!("Collected external opportunity: {}", goal.title);
        }
    }
}

/// Generate learning objectives based on idle evaluation and recent experiences.
/// Per CoObOpLoop.md §9: when idle, evaluate for useful activity categories
/// (pending objectives, system maintenance, bug investigation, research,
/// knowledge consolidation, memory maintenance, hardware evaluation,
/// performance optimization, capability development, self-improvement,
/// environmental observation, long-term planning).
pub fn generate_learning_objectives(runner: &mut LoopRunner) {
    runner.current_stage = LoopStage::GenerateNewObjectives;

    // Get active strategic objectives for evaluation.
    let strategic_objectives = if let Ok(strategic_guard) = runner.strategic_registry.lock() {
        strategic_guard.list().to_vec()
    } else {
        Vec::new()
    };

    // Evaluate useful work categories from idle state.
    let useful_work_categories = {
        let mut work_categories: Vec<crate::scheduler::cooboploop::idle::ActivityCategory> =
            Vec::new();

        // Pending objectives
        if !runner.queue_guard().is_empty() {
            work_categories
                .push(crate::scheduler::cooboploop::idle::ActivityCategory::PendingObjectives);
        }

        // System maintenance
        work_categories
            .push(crate::scheduler::cooboploop::idle::ActivityCategory::SystemMaintenance);

        // Bug investigation
        work_categories
            .push(crate::scheduler::cooboploop::idle::ActivityCategory::BugInvestigation);

        // Research
        work_categories.push(crate::scheduler::cooboploop::idle::ActivityCategory::Research);

        // Knowledge consolidation
        work_categories
            .push(crate::scheduler::cooboploop::idle::ActivityCategory::KnowledgeConsolidation);

        // Memory maintenance
        work_categories
            .push(crate::scheduler::cooboploop::idle::ActivityCategory::MemoryMaintenance);

        // Hardware evaluation
        work_categories
            .push(crate::scheduler::cooboploop::idle::ActivityCategory::HardwareEvaluation);

        // Performance optimization
        work_categories
            .push(crate::scheduler::cooboploop::idle::ActivityCategory::PerformanceOptimization);

        // Capability development
        work_categories
            .push(crate::scheduler::cooboploop::idle::ActivityCategory::CapabilityDevelopment);

        // Self-improvement
        work_categories.push(crate::scheduler::cooboploop::idle::ActivityCategory::SelfImprovement);

        // Environmental observation
        work_categories
            .push(crate::scheduler::cooboploop::idle::ActivityCategory::EnvironmentalObservation);

        // Long-term planning (only if active strategic objectives exist)
        if strategic_objectives.iter().any(|o| o.status == "active") {
            work_categories
                .push(crate::scheduler::cooboploop::idle::ActivityCategory::LongTermPlanning);
        }

        work_categories
    };

    tracing::debug!(
        "generate_learning_objectives: evaluated {} useful work categories",
        useful_work_categories.len()
    );

    // Generate objectives for each useful work category that has pending work.
    // Per CoObOpLoop.md §9: only genuinely detected objectives SHALL enter the queue.
    // Per Architecture §10: "The system MUST NOT generate arbitrary work
    // merely to remain active."
    let mut generated = 0;

    // Pending objectives → review objective.
    if !runner.queue_guard().is_empty() {
        let goal = AgentGoal {
            id: uuid::Uuid::new_v4().to_string(),
            title: "Review and process pending objectives".to_string(),
            description: "Idle evaluation: review and process pending objectives from queue"
                .to_string(),
            status: GoalStatus::Discovered,
            priority: 0.7,
            source: crate::scheduler::cooboploop::sources::ObjectiveSource::LearningTarget,
            expected_value: 0.8,
            risk: 0.2,
            learning_value: 0.5,
            required_capabilities: Vec::new(),
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: Some(chrono::Utc::now()),
            last_evaluation: None,
            ..Default::default()
        };
        if runner.queue_guard().enqueue(&goal).is_ok() {
            generated += 1;
        }
    }

    // System maintenance → maintenance objective when maintenance is not current.
    let idle_state = &runner.idle_state;
    if !idle_state.maintenance_current {
        let goal = AgentGoal {
            id: uuid::Uuid::new_v4().to_string(),
            title: "Run system maintenance".to_string(),
            description: "Idle evaluation: system maintenance is due".to_string(),
            status: GoalStatus::Discovered,
            priority: 0.6,
            source: crate::scheduler::cooboploop::sources::ObjectiveSource::SystemTrigger,
            expected_value: 0.7,
            risk: 0.1,
            learning_value: 0.2,
            required_capabilities: Vec::new(),
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: Some(chrono::Utc::now()),
            last_evaluation: None,
            ..Default::default()
        };
        if runner.queue_guard().enqueue(&goal).is_ok() {
            generated += 1;
        }
    }

    // Knowledge gaps → research objective when knowledge gaps exist.
    if idle_state.knowledge_gaps_count > 0 {
        // First-class research objective (Fix 9a / CoObOpLoop.md §11):
        // the stable topic lets create_objective dedupe while pending.
        if let Ok(mut research_guard) = runner.research_manager.lock() {
            research_guard.create_objective(
                "idle-knowledge-gaps".to_string(),
                crate::scheduler::cooboploop::research::ResearchTrigger::UnavailableInfo,
                crate::scheduler::cooboploop::research::PersistenceTarget::Both,
                format!(
                    "Resolve {} knowledge gap(s) detected by idle evaluation",
                    idle_state.knowledge_gaps_count
                ),
            );
        }
        let goal = AgentGoal {
            id: uuid::Uuid::new_v4().to_string(),
            title: "Research knowledge gaps".to_string(),
            description: format!(
                "Idle evaluation: {} knowledge gap(s) detected",
                idle_state.knowledge_gaps_count
            ),
            status: GoalStatus::Discovered,
            priority: 0.7,
            source: crate::scheduler::cooboploop::sources::ObjectiveSource::LearningTarget,
            expected_value: 0.7,
            risk: 0.2,
            learning_value: 0.8,
            required_capabilities: Vec::new(),
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: Some(chrono::Utc::now()),
            last_evaluation: None,
            ..Default::default()
        };
        if runner.queue_guard().enqueue(&goal).is_ok() {
            generated += 1;
        }
    }

    // Capability gaps → capability development objective when relevant gaps exist.
    if idle_state.relevant_capability_gaps {
        // First-class research objective (Fix 9a): investigate how to close
        // the capability gap; stable topic bounds duplicate enqueues.
        if let Ok(mut research_guard) = runner.research_manager.lock() {
            research_guard.create_objective(
                "idle-capability-gaps".to_string(),
                crate::scheduler::cooboploop::research::ResearchTrigger::CapabilityGap,
                crate::scheduler::cooboploop::research::PersistenceTarget::Both,
                "Identify capabilities and training needed to close detected gaps".to_string(),
            );
        }
        let goal = AgentGoal {
            id: uuid::Uuid::new_v4().to_string(),
            title: "Develop capabilities to close gaps".to_string(),
            description: "Idle evaluation: relevant capability gaps detected".to_string(),
            status: GoalStatus::Discovered,
            priority: 0.75,
            source: crate::scheduler::cooboploop::sources::ObjectiveSource::ImprovementTarget,
            expected_value: 0.8,
            risk: 0.3,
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
        if runner.queue_guard().enqueue(&goal).is_ok() {
            generated += 1;
        }
    }

    // Hardware evaluation → hardware adaptation objective when hardware is inadequate.
    if idle_state.seconds_since_activity >= idle_state.reevaluation_interval_secs {
        let goal = AgentGoal {
            id: uuid::Uuid::new_v4().to_string(),
            title: "Evaluate hardware adaptation needs".to_string(),
            description: "Idle evaluation: periodic hardware evaluation".to_string(),
            status: GoalStatus::Discovered,
            priority: 0.5,
            source: crate::scheduler::cooboploop::sources::ObjectiveSource::SystemTrigger,
            expected_value: 0.6,
            risk: 0.1,
            learning_value: 0.4,
            required_capabilities: Vec::new(),
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: Some(chrono::Utc::now()),
            last_evaluation: None,
            ..Default::default()
        };
        if runner.queue_guard().enqueue(&goal).is_ok() {
            generated += 1;
        }
    }

    // Long-term planning → strategic objective when active strategic objectives exist.
    if strategic_objectives.iter().any(|o| o.status == "active") {
        let goal = AgentGoal {
            id: uuid::Uuid::new_v4().to_string(),
            title: "Advance long-term strategic objectives".to_string(),
            description: "Idle evaluation: advance active strategic objectives".to_string(),
            status: GoalStatus::Discovered,
            priority: 0.8,
            source: crate::scheduler::cooboploop::sources::ObjectiveSource::StrategicObjective,
            expected_value: 0.85,
            risk: 0.2,
            learning_value: 0.7,
            required_capabilities: Vec::new(),
            dependencies: Vec::new(),
            deadline: None,
            execution_history: Vec::new(),
            completion_state: None,
            creation_timestamp: Some(chrono::Utc::now()),
            last_evaluation: None,
            ..Default::default()
        };
        if runner.queue_guard().enqueue(&goal).is_ok() {
            generated += 1;
        }
    }

    if generated > 0 {
        tracing::info!("Idle evaluation generated {} objective(s)", generated);
    }
}

/// Return objectives that could not be processed back to the queue.
/// Fix 18e: delegates to LoopRunner::return_to_queue so the transition
/// logic lives in exactly one place (no duplicate implementations).
pub fn return_to_queue(runner: &mut LoopRunner, goals: &[AgentGoal]) -> u32 {
    runner.return_to_queue(goals)
}

/// Enqueue a goal into the objective queue.
pub fn enqueue(runner: &mut LoopRunner, goal: AgentGoal) -> Result<(), String> {
    runner.queue_guard().enqueue(&goal).map(|_| ())
}

/// Evaluate the objective queue and adjust priorities based on learning feedback.
/// Per CoObOpLoop.md §15: Learning -> Better Evaluation.
pub fn evaluate_queue(runner: &mut LoopRunner) {
    runner.current_stage = LoopStage::EvaluateQueue;

    // Apply learning feedback to objective evaluation (§15 / Architecture).
    // Use strategy tracker metadata for priority adjustments.
    let strategy = runner
        .strategy_tracker
        .lock()
        .unwrap_or_else(|p| p.into_inner());

    // Get all queued objectives and adjust priorities based on learning.
    let objectives: Vec<AgentGoal> = runner.queue_guard().iter().cloned().collect();
    let reinforced: Vec<String> = strategy.reinforced_strategies();
    let avoided: Vec<String> = strategy.avoided_strategies();
    let reinforced_count = strategy.reinforced_count();
    let avoided_count = strategy.avoided_count();
    drop(strategy);

    // Collect priority adjustments, then write them back to the queue (§15 / §4).
    let mut priority_updates: Vec<(String, f32)> = Vec::new();

    for obj in &objectives {
        let mut priority = obj.priority;

        // Boost priority for objectives matching reinforced strategies.
        for strategy_name in &reinforced {
            if obj.title.contains(strategy_name.as_str())
                || obj.description.contains(strategy_name.as_str())
            {
                priority = (priority + 0.05).min(1.0);
            }
        }

        // Reduce priority for objectives matching avoided strategies.
        for strategy_name in &avoided {
            if obj.title.contains(strategy_name.as_str())
                || obj.description.contains(strategy_name.as_str())
            {
                priority = (priority - 0.05).max(0.0);
            }
        }

        // Boost priority for objectives that match current capability strengths.
        let caps_guard = match runner.capability_registry.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let caps = caps_guard.list();
        for cap in &caps {
            if obj
                .required_capabilities
                .iter()
                .any(|req| req.to_lowercase() == cap.name.to_lowercase())
            {
                // Capability level > 0.7: objective is well within capability.
                if cap.level > 0.7 {
                    priority = (priority + 0.03).min(1.0);
                }
            }
        }

        if priority != obj.priority {
            priority_updates.push((obj.id.clone(), priority));
        }

        tracing::debug!(
            "evaluate_queue: objective '{}' priority adjusted to {:.2} (learned feedback: {} reinforced, {} avoided)",
            obj.id,
            priority,
            reinforced_count,
            avoided_count
        );
    }

    // Write adjusted priorities back to the persistent queue (§4).
    // Also stamp last_evaluation and populate estimated_cost/resource_requirements.
    let now = chrono::Utc::now();
    for (id, priority) in priority_updates {
        let maybe_goal = runner.queue_guard().get(&id);
        if let Some(mut goal) = maybe_goal {
            goal.priority = priority;
            goal.last_evaluation = Some(now);
            // Persist estimated cost from priority (higher priority = higher expected cost).
            goal.estimated_cost = Some(priority * 10.0);
            // Feed resource requirements from the goal's required capabilities.
            if goal.resource_requirements.is_empty() {
                goal.resource_requirements = goal.required_capabilities.clone();
            }
            if let Err(e) = runner.queue_guard().update(&id, goal) {
                tracing::warn!("Failed to write back adjusted priority for {id}: {e}");
            }
        }
    }

    tracing::debug!(
        "evaluate_queue: evaluated {} objectives (learning_history: {} updates)",
        objectives.len(),
        runner.learning_history.len()
    );
}

/// Select the next objective based on current state and priority.
pub fn select_objective(runner: &mut LoopRunner) -> Option<AgentGoal> {
    runner.current_stage = LoopStage::SelectObjective;

    // Wire GoalEvaluator for priority computation (§5 / T-COO-17 / T-COO-42).
    // Fix 13: Wire mission and registries so mission_boost fires in-loop.
    let mut evaluator = GoalEvaluator::default();
    evaluator.set_mission(runner.mission().to_string());
    evaluator.set_capability_registry(std::sync::Arc::clone(&runner.capability_registry));
    evaluator.set_strategic_registry(std::sync::Arc::clone(&runner.strategic_registry));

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
            if computed_priority > best_priority {
                best_priority = computed_priority;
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
    } else {
        tracing::debug!(
            "select_objective: no eligible goal found (queue size: {})",
            queued_goals.len()
        );
    }

    best_goal
}
