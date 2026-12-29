//! Objective collection, learning-objective generation, and queue evaluation
//! for the CoObOpLoop.

use crate::scheduler::cooboploop::loop_runner_engine::{LoopRunner, LoopStage};
use crate::scheduler::cooboploop::{AgentGoal, GoalStatus};

/// Collect objectives from all sources and queue them for processing.
/// Per CoObOpLoop.md §18: strategic objectives SHALL provide direction
/// when no immediate task exists. Active strategic objectives are
/// converted to AgentGoal entries and enqueued into the objective queue.
pub async fn collect_objectives(runner: &mut LoopRunner) {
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
    for goal in runner.objective_source_registry.discover_all().await {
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

        // Every category below is gated on the same genuine detection
        // condition the idle evaluator uses (idle.rs evaluate_useful_work),
        // so the vector reflects real detected work instead of unconditional
        // log filler (doc §9 / §10: no arbitrary work merely to stay active).

        // System maintenance (only when maintenance is not current)
        if !runner.idle_state.maintenance_current {
            work_categories
                .push(crate::scheduler::cooboploop::idle::ActivityCategory::SystemMaintenance);
        }

        // Bug investigation (only on genuinely detected problems)
        if runner.idle_state.problems_count > 0 {
            work_categories
                .push(crate::scheduler::cooboploop::idle::ActivityCategory::BugInvestigation);
        }

        // Research (only with high-value questions or knowledge gaps)
        if runner.idle_state.high_value_research_pending
            || runner.idle_state.knowledge_gaps_count > 0
        {
            work_categories.push(crate::scheduler::cooboploop::idle::ActivityCategory::Research);
        }

        // Knowledge consolidation (only with knowledge gaps)
        if runner.idle_state.knowledge_gaps_count > 0 {
            work_categories
                .push(crate::scheduler::cooboploop::idle::ActivityCategory::KnowledgeConsolidation);
        }

        // Memory maintenance (only when the reevaluation interval elapsed)
        if runner.idle_state.seconds_since_activity >= runner.idle_state.reevaluation_interval_secs
        {
            work_categories
                .push(crate::scheduler::cooboploop::idle::ActivityCategory::MemoryMaintenance);
        }

        // Hardware evaluation (only when the reevaluation interval elapsed)
        if runner.idle_state.seconds_since_activity >= runner.idle_state.reevaluation_interval_secs
        {
            work_categories
                .push(crate::scheduler::cooboploop::idle::ActivityCategory::HardwareEvaluation);
        }

        // Performance optimization (only on genuinely detected problems;
        // drives the bounded optimization objective generated below)
        if runner.idle_state.problems_count > 0 {
            work_categories.push(
                crate::scheduler::cooboploop::idle::ActivityCategory::PerformanceOptimization,
            );
        }

        // Capability development (only with relevant capability gaps)
        if runner.idle_state.relevant_capability_gaps {
            work_categories
                .push(crate::scheduler::cooboploop::idle::ActivityCategory::CapabilityDevelopment);
        }

        // Self-improvement (only with relevant capability gaps)
        if runner.idle_state.relevant_capability_gaps {
            work_categories
                .push(crate::scheduler::cooboploop::idle::ActivityCategory::SelfImprovement);
        }

        // Environmental observation (only when the reevaluation interval elapsed)
        if runner.idle_state.seconds_since_activity >= runner.idle_state.reevaluation_interval_secs
        {
            work_categories.push(
                crate::scheduler::cooboploop::idle::ActivityCategory::EnvironmentalObservation,
            );
        }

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

    // Performance optimization → bounded optimization objective when the
    // PerformanceOptimization category is genuinely detected (real detected
    // problems; doc §22: "optimization" MAY become increasingly autonomous).
    // Bounded by design: the stable id dedupes via INSERT OR REPLACE and the
    // fixed title dedupes via enqueue while the goal is non-terminal.
    if useful_work_categories
        .contains(&crate::scheduler::cooboploop::idle::ActivityCategory::PerformanceOptimization)
    {
        let description = format!(
            "Idle evaluation: {} detected problem(s) indicate performance optimization work",
            idle_state.problems_count
        );
        // Stable ID: hash of source tag + description ensures INSERT OR REPLACE
        // deduplicates instead of creating fresh-UUID spam every cycle
        // (post_task.rs stable-hash pattern).
        let stable_hash = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            "optimization".hash(&mut hasher);
            description.hash(&mut hasher);
            format!("{:016x}", hasher.finish())
        };
        let goal = AgentGoal {
            id: format!("optimization_{}", stable_hash),
            title: "Optimize system performance".to_string(),
            description,
            status: GoalStatus::Discovered,
            priority: 0.7,
            source: crate::scheduler::cooboploop::sources::ObjectiveSource::ImprovementTarget,
            expected_value: 0.7,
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
