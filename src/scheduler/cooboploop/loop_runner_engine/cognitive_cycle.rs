//! Cognitive cycle — the single-cycle execution logic.
//!
//! Extracted from loop_runner.rs to reduce file size. Contains `run_cycle()`
//! which orchestrates the full CoObOpLoop cognitive pipeline:
//! observe -> collect objectives -> evaluate -> select -> plan -> execute ->
//! verify -> record experience -> update knowledge -> reflect -> evaluate state
//! -> generate new objectives.

use super::super::Inspector;
use super::super::idle::IdlePhase;
use super::super::learning_feedback::apply_learning_feedback;
use super::super::queue::{AgentGoal, GoalStatus};
use super::super::sources::ObjectiveSource;
use super::super::strategic::{ObjectiveHierarchy, wire_dynamic_hierarchy};
use super::LoopRunner;
use super::enums::CyclePhase;
use crate::memory::restructure_hierarchy;
use std::sync::atomic::Ordering;

impl LoopRunner {
    /// Run a single cognitive cycle (Architecture Chapter 23 / T-COO-50).
    ///
    /// Executes the full cognitive pipeline in sequence, wiring all subsystems:
    /// learning feedback, self-improvement, skill refinement, hardware adaptation,
    /// software inspection, research dispatch, strategic objectives, and
    /// autonomous conversation.
    pub fn run_cycle(&mut self) -> Result<(), String> {
        // Reset post-task evaluation at the start of each cycle (Fix 5) so
        // vectors don't accumulate and generate_objectives doesn't emit
        // duplicate goals with fresh UUIDs every cycle.
        self.post_task_evaluation.reset();

        // Reload from persistent queue before cycle to ensure continuity
        if let Err(e) = self.queue_guard().reload() {
            tracing::warn!("Failed to reload objective queue from DB: {e}");
        }

        // Purge terminal-status goals so the persistent queue stays bounded.
        if let Err(e) = self.queue_guard().purge_terminal() {
            tracing::warn!("Failed to purge terminal objectives: {e}");
        }

        // Wire idle state evaluation into cycle start (§9-10).
        // Before executing the full cycle, evaluate whether useful work exists.
        // If no useful work exists and the system is not already active,
        // enter deliberate inactivity instead of running all stages.
        {
            // Fix 4d: refresh the PERSISTENT runner.idle_state (not a fresh
            // local copy) so the evaluated idle state survives across cycles.
            self.idle_state
                .set_interval(self.reevaluation_interval_secs.load(Ordering::SeqCst));
            self.idle_state.phase = match self.phase {
                CyclePhase::Wait => IdlePhase::Waiting,
                _ => IdlePhase::Active,
            };
            self.idle_state.seconds_since_activity = self.heartbeat_secs.load(Ordering::SeqCst);
            // Bind first: the queue guard must be dropped before the
            // assignment mutably borrows self.idle_state.
            // G13 (doc §21): objectives_processed reflects real terminal task
            // transitions (the queue-owned counter), not raw cognitive cycles.
            let terminal_transitions = self.queue_guard().terminal_transition_count;
            self.idle_state.objectives_processed = terminal_transitions;
            // Bind first: the queue guard must be dropped before the
            // assignment mutably borrows self.idle_state.
            let queue_empty = self.queue_guard().goals.is_empty();
            self.idle_state.queue_empty = queue_empty;

            let strategic: Vec<crate::scheduler::cooboploop::strategic::StrategicObjectiveRecord> =
                match self.strategic_registry.lock() {
                    Ok(reg) => reg.list().to_vec(),
                    Err(_) => Vec::new(),
                };

            let (useful_work, inactivity) = self.idle_state.evaluate_useful_work(&strategic);

            if useful_work.is_empty() {
                if let Some(inactivity_event) = inactivity {
                    tracing::debug!("Deliberate inactivity: {}", inactivity_event.reason);
                    self.event_tracer
                        .log(&format!("Idle: {}", inactivity_event.reason));
                }
                self.enter_wait();
                return Ok(());
            }

            tracing::debug!(
                "Idle evaluation: {} useful work categories found",
                useful_work.len()
            );
        }

        // Execute full cognitive cycle (architecture compliance)
        if let Err(e) = super::objectives::observe_state(self) {
            tracing::warn!("observe_state failed: {e}");
        }
        super::objectives::collect_objectives(self);
        super::objectives::evaluate_queue(self);
        let selected_goal_result = super::objectives::select_objective(self);
        tracing::debug!("Selected objective: {:?}", selected_goal_result);
        super::planning::plan(self);
        super::execution::execute(self);
        // Wire the long-term objective hierarchy for this cycle
        // (CoObOpLoop.md section 19 / T-COO-49):
        // Mission -> StrategicObjective -> Capability -> Project -> Task ->
        // Action, rebuilt from persistent sources so completed goals do not
        // linger in the hierarchy.
        {
            let strategic_list = match self.strategic_registry.lock() {
                Ok(registry) => registry.list().to_vec(),
                Err(_) => Vec::new(),
            };
            let goals = self
                .queue_guard()
                .iter()
                .cloned()
                .collect::<Vec<AgentGoal>>();
            let mission_text = match self.mission.lock() {
                Ok(guard) => guard.clone(),
                Err(poisoned) => poisoned.into_inner().clone(),
            };
            let mut hierarchy = ObjectiveHierarchy::build(&mission_text, &strategic_list);
            wire_dynamic_hierarchy(&mut hierarchy, &goals, self.current_plan.as_ref());
            self.objective_hierarchy = hierarchy;
            tracing::debug!(
                "Objective hierarchy wired: {} root nodes (goal active={})",
                self.objective_hierarchy.nodes().len(),
                self.selected_goal
                    .as_ref()
                    .is_some_and(|g| g.status == GoalStatus::Active)
            );
        }
        super::verification::verify(self);
        super::experience::record_experience(self);
        super::experience::update_knowledge(self);
        super::reflection::reflect(self);
        // Wire learning pipeline into cycle (Section 15 / v0.0.2 Chapter 26):
        // Process experience into LearningUpdate, feed into capability_registry.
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
            // Append to learning_history for cycle tracking
            self.learning_history.push(learning_update.clone());
        }
        super::state_evaluation::evaluate_current_state(self);
        // Q7 (Fix 5b): snapshot queue depth before objective generation so
        // "Did the task create additional work?" can be answered honestly.
        let queue_depth_before_generation = self.queue_guard().len();
        // Wire post-task evaluation results into new objectives (Section 8 / T-COO-31).
        let evaluation = self.post_task_evaluation();
        let new_objectives = evaluation.generate_objectives();
        for obj in &new_objectives {
            if let Err(e) = self.queue_guard().enqueue(obj) {
                tracing::warn!("Failed to enqueue post-task evaluation objective: {e}");
            }
        }
        if !new_objectives.is_empty() {
            tracing::debug!(
                "Post-task evaluation generated {} new objectives",
                new_objectives.len()
            );
        }
        // Generate learning objectives from idle evaluation (Section 9 / §10).
        // Only generates objectives for genuinely detected useful work, not
        // arbitrary empty goals — per CoObOpLoop.md §10: "MUST NOT generate
        // arbitrary work merely to remain active."
        super::objectives::generate_learning_objectives(self);
        // Q7 (Fix 5b): answer "Did the task create additional work?" by
        // recording the queue growth caused by this cycle's objective
        // generation on the post-task evaluation.
        {
            let created_work = self
                .queue_guard()
                .len()
                .saturating_sub(queue_depth_before_generation);
            if created_work > 0 {
                self.post_task_evaluation.add_created_work(format!(
                    "{created_work} objective(s) generated by post-task evaluation"
                ));
                tracing::debug!("Q7 answered: {created_work} new objective(s) created");
            }
        }
        // G5 (§8 durability / §13 "recurring failures"): key the evaluation by
        // the goal under evaluation and persist it to the
        // post_task_evaluations table so the recurring-failure readers
        // (check_repeated_human_intervention, check_failed_experiments,
        // check_execution_reliability, check_recovery_procedures) query real
        // rows instead of always reading an empty table.
        self.post_task_evaluation
            .set_evaluated_goal_id(self.selected_goal.as_ref().map(|g| g.id.clone()));
        if let Err(e) = self.persist_post_task_evaluation() {
            tracing::warn!("Failed to persist post-task evaluation: {e}");
        }
        // Wire self-improvement pipeline into cycle (Section 14 / Section 26.22):
        if let Ok(mut pipeline_guard) = self.self_improvement_pipeline.lock() {
            tracing::debug!("Pipeline stage: {:?}", pipeline_guard.current_stage());
            let failure_count = pipeline_guard.recent_failures_count();
            tracing::debug!("Recent failures: {failure_count}");
            if failure_count > 0 {
                match pipeline_guard.run() {
                    Ok(proposal) => {
                        tracing::info!("Self-improvement proposal generated: {}", proposal.title);
                        // G15 (doc §22 L831): surface the replaceable LLM
                        // provider's reflection on the proposal on the enqueued
                        // improvement goal, so swapping the provider changes
                        // observable queue state.
                        tracing::info!(
                            "Self-improvement LLM reflection: {}",
                            proposal.llm_reflection
                        );
                        let objective = AgentGoal {
                            id: format!("improvement_{}", uuid::Uuid::new_v4()),
                            title: proposal.title.clone(),
                            description: format!(
                                "{} | LLM reflection: {}",
                                proposal.description, proposal.llm_reflection
                            ),
                            status: GoalStatus::Discovered,
                            priority: 0.8,
                            source: ObjectiveSource::ImprovementTarget,
                            expected_value: 0.8,
                            risk: 0.4,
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
                        if let Err(e) = self.queue_guard().enqueue(&objective) {
                            tracing::warn!("Failed to enqueue self-improvement objective: {e}");
                        } else {
                            tracing::info!(
                                "Self-improvement objective enqueued: {}",
                                proposal.title
                            );
                        }
                    }
                    Err(e) => {
                        tracing::warn!("Self-improvement proposal generation failed: {e}");
                    }
                }
            }
        }
        // Autonomous skill refinement (Architecture Chapter 32):
        if let Some(ref executor) = self.skill_executor {
            let metrics = executor.get_execution_metrics_for_all();
            let mut refinement_count = 0u64;
            for (skill_id, exec_metrics) in &metrics {
                if exec_metrics.total_executions == 0 {
                    continue;
                }
                let base_mastery = exec_metrics.success_rate();
                let consecutive_successes = exec_metrics.consecutive_successes as f32;
                let consecutive_failures = exec_metrics.consecutive_failures as f32;
                let momentum_bonus = if consecutive_successes >= 3.0 {
                    (consecutive_successes.min(10.0) / 100.0).min(0.05)
                } else {
                    0.0
                };
                let recency_penalty = if consecutive_failures >= 2.0 {
                    (consecutive_failures.min(5.0) / 50.0).min(0.10)
                } else {
                    0.0
                };
                let mut final_mastery = base_mastery + momentum_bonus - recency_penalty;
                final_mastery = final_mastery.clamp(0.0, 1.0);
                if let Some(last_exec) = exec_metrics.last_execution {
                    let elapsed_secs = chrono::Utc::now()
                        .signed_duration_since(last_exec)
                        .num_seconds();
                    if elapsed_secs > 7 * 24 * 3600 {
                        let idle_days = elapsed_secs as f32 / (24.0 * 3600.0);
                        let decay = (idle_days - 7.0).max(0.0) * 0.01;
                        final_mastery = (final_mastery - decay).max(0.0);
                    }
                }
                executor.record_skill_mastery_sync(skill_id, final_mastery);
                refinement_count += 1;
            }
            if refinement_count > 0 {
                tracing::debug!(
                    "Autonomous skill refinement: updated {} skills",
                    refinement_count
                );
            }
        }
        // Run autonomous maintenance tasks (Architecture Chapter 23):
        if let Ok(mut scheduler) = self.maintenance_scheduler.lock() {
            // Honest idle phase while maintenance runs (§10): the Maintenance
            // variant participates in should_wait()/periodic_reevaluation();
            // evaluate_current_state re-sets the phase from the real 6-input
            // conjunction later in this same cycle.
            self.idle_state.phase = IdlePhase::Maintenance;
            if let Ok(db) = crate::database::sqlite::SqliteDatabase::initialize() {
                match scheduler.run_maintenance(&db) {
                    Ok(results) => {
                        let successful: u64 = results.iter().filter(|r| r.success).count() as u64;
                        tracing::debug!(
                            "Autonomous maintenance: {} tasks ran, {} successful",
                            results.len(),
                            successful
                        );
                        // Feed honest maintenance currency into idle state
                        // (§10): maintenance is current only when every task
                        // succeeded (or none was due).
                        self.idle_state.maintenance_current =
                            results.is_empty() || results.iter().all(|r| r.success);
                    }
                    Err(e) => {
                        tracing::warn!("Autonomous maintenance failed: {}", e);
                        // Maintenance did not run: honest state is NOT current.
                        self.idle_state.maintenance_current = false;
                    }
                }
            } else {
                tracing::warn!("Autonomous maintenance: failed to initialize database");
                self.idle_state.maintenance_current = false;
            }
        }
        // Wire memory hierarchy maintenance into cycle (Architecture §14):
        let promoted = restructure_hierarchy(&mut self.memory_hierarchy);
        tracing::debug!(
            "Memory hierarchy restructured: {} records promoted",
            promoted
        );

        // Hardware-adaptive capability assessment (Section 12 / Section 22):
        if let Ok(discovery) = self.hardware_discovery.lock() {
            if let Some(profile) = discovery.detect() {
                tracing::debug!(
                    "Hardware profile: {} cores, {}MB RAM",
                    profile.cpu_cores,
                    profile.memory_available_mb
                );
                // Persist hardware profile to DB via HardwareRegistry.
                if let Some(ref reg) = self.hardware_registry {
                    let mut guard = match reg.lock() {
                        Ok(g) => g,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    if let Err(e) = guard.update(&profile) {
                        tracing::warn!("Failed to persist hardware profile: {e}");
                    }
                    // G7 (§12 stages 4-5): record the runtime-tier selection
                    // decision on the shared registry so it is persisted and
                    // observable via cooboploop_get_hardware_profile instead
                    // of living only in trace logs.
                    let tier =
                        crate::scheduler::cooboploop::hardware::derive_runtime_tier(&profile);
                    guard.set_runtime_tier(tier);
                    tracing::info!(target: "runtime_selection", "Runtime tier selected: {tier}");
                }
                let mut hw_guard = match self.capability_registry.lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
                hw_guard.update_from_hardware_profile(&profile);

                // Fix 11: Hardware-aware runtime selection (§12 stages 4-5).
                // Use supported_runtimes, available_compute_units, and
                // current_utilization_percent to make a runtime/model decision.
                if !profile.supported_runtimes.is_empty() {
                    let compute_pressure = profile.current_utilization_percent / 100.0;
                    let has_gpu = profile.gpu_model.is_some();
                    let compute_units = profile.available_compute_units;
                    tracing::info!(
                        target: "runtime_selection",
                        "Hardware profile: compute_units={compute_units:.1}, \
                         utilization={:.0}%, gpu={has_gpu}, \
                         supported_runtimes={:?}",
                        profile.current_utilization_percent,
                        profile.supported_runtimes
                    );
                    // If utilization is high and compute units are low, prefer
                    // lighter runtimes (log decision for observability).
                    if compute_pressure > 0.8 && compute_units < 4.0 {
                        tracing::warn!(
                            target: "runtime_selection",
                            "High utilization ({:.0}%) with low compute units ({compute_units:.1}) - \
                             prefer lightweight inference runtime",
                            profile.current_utilization_percent
                        );
                    }
                }

                // Generate hardware_adaptation objectives when inadequate.
                if profile.cpu_cores < 4 || profile.memory_available_mb < 2048 {
                    let objective = AgentGoal {
                        id: format!("hardware_adapt_{}", uuid::Uuid::new_v4()),
                        title: "Hardware adaptation required".to_string(),
                        description: format!(
                            "Current hardware ({0} cores, {1}MB RAM) is below minimum requirements. Consider upgrading or optimizing.",
                            profile.cpu_cores, profile.memory_available_mb
                        ),
                        status: GoalStatus::Discovered,
                        priority: 0.9,
                        source: ObjectiveSource::SystemTrigger,
                        expected_value: 0.8,
                        risk: 0.3,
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
                    if let Err(e) = self.queue_guard().enqueue(&objective) {
                        tracing::warn!("Failed to enqueue hardware_adaptation objective: {e}");
                    } else {
                        tracing::info!("Hardware_adaptation objective enqueued");
                    }
                    // G6 (HardwareUpgrade): the hardware profile indicates
                    // inadequacy (§11 L433-442) — raise the research objective
                    // alongside the adaptation goal. The topic is stable
                    // (hardware-upgrade-requirements) so the manager's dedupe
                    // prevents churn across cycles.
                    {
                        let mut research = match self.research_manager.lock() {
                            Ok(guard) => guard,
                            Err(poisoned) => poisoned.into_inner(),
                        };
                        let expected_knowledge = format!(
                            "Hardware requirements research: current profile provides {0} CPU cores and {1}MB available memory, below the loop's minimum (4 cores, 2048MB)",
                            profile.cpu_cores, profile.memory_available_mb
                        );
                        research.create_objective(
                            "hardware-upgrade-requirements".to_string(),
                            crate::scheduler::cooboploop::research::ResearchTrigger::HardwareUpgrade,
                            crate::scheduler::cooboploop::research::PersistenceTarget::Both,
                            expected_knowledge,
                        );
                    }
                }
            }
        } else {
            tracing::debug!("Hardware detection returned empty profile");
        }
        // Wire software inspection into cycle (Section 13):
        if let Ok(mut inspector) = self.inspector.lock() {
            // G9: pass the live queue so unused-resource detection runs every
            // cycle. The guard is scoped so it is released before the enqueue
            // loop below re-locks the queue.
            let issues = {
                let queue = self.queue_guard();
                inspector.scan(Some(&queue))
            };
            if !issues.is_empty() {
                tracing::debug!("Inspection found {} issues", issues.len());
                let objectives = Inspector::issues_to_objectives(&issues);
                for obj in &objectives {
                    if let Err(e) = self.queue_guard().enqueue(obj) {
                        tracing::warn!("Failed to enqueue inspection objective: {e}");
                    }
                }
                tracing::debug!("Enqueued {} inspection objectives", objectives.len());
            } else {
                tracing::debug!("Inspection passed: no issues detected");
            }
        }
        // Wire research dispatch into cycle (Section 11 / Section 20):
        if let Ok(mut research_guard) = self.research_manager.lock() {
            match research_guard.dispatch_next() {
                Ok(id) => tracing::debug!("Research dispatched: {id}"),
                Err(e) => tracing::debug!("Research dispatch: {e}"),
            }
        }
        {
            let list_guard = match self.capability_registry.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            tracing::debug!("Capabilities: {}", list_guard.list().len());
        }
        if let Ok(strategic_guard) = self.strategic_registry.lock() {
            let strategic_active = strategic_guard.list().iter().any(|o| o.status == "active");
            tracing::debug!("Strategic active: {strategic_active}");
        }
        // Wire strategic learning engine into cycle (Section 18)
        self.wire_strategic_learning();
        // Wire strategic objectives into objective generation (Section 18 / T-COO-21).
        if let Ok(strategic_guard) = self.strategic_registry.lock() {
            for objective in strategic_guard.list() {
                if objective.status == "active" {
                    let strategic_goal = AgentGoal {
                        id: format!("strategic_{}", objective.id),
                        title: objective.name.clone(),
                        description: format!("Strategic direction: {}", objective.name),
                        status: GoalStatus::Discovered,
                        priority: 0.9,
                        source: ObjectiveSource::StrategicObjective,
                        expected_value: 0.8,
                        risk: 0.3,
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
                    if let Err(e) = self.queue_guard().enqueue(&strategic_goal) {
                        tracing::warn!("Failed to enqueue strategic objective: {e}");
                    } else {
                        tracing::debug!("Strategic objective enqueued: {}", objective.name);
                    }
                }
            }
        }
        // Check human handler state during the cycle (Architecture Chapter 6).
        // G11: the handler is shared (Arc<Mutex<>>) with the MCP human tools,
        // so the audit log read here is the real accumulated history.
        let audit = {
            let handler = match self.human_handler.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            handler.audit_summary()
        };
        tracing::debug!("Human handler audit: {audit}");
        self.event_tracer.log("Cycle completed");
        self.event_tracer.log_learning_cycle("Cycle reflection");
        // Enter wait when autonomous disabled (Sections 9-10)
        if self.should_continue() && !self.autonomous_operation_enabled.load(Ordering::SeqCst) {
            self.enter_wait();
        }
        // Wire autonomous conversation generation (Section 6.30):
        if self.idle_state.queue_empty
            && self.idle_state.phase != super::super::idle::IdlePhase::Active
        {
            let mut conv = match self.autonomous_conversation.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };

            // Build rich context for meaningful autonomous reflection
            let objective_titles: Vec<String> = self
                .queue_guard()
                .goals
                .values()
                .map(|g| g.title.clone())
                .take(5)
                .collect();

            let latest_lessons: Vec<String> = self
                .latest_experience
                .as_ref()
                .map(|e| e.lessons_learned.clone())
                .unwrap_or_default();

            let latest_outcome: Option<String> = self
                .latest_experience
                .as_ref()
                .map(|e| e.final_outcome.clone());

            let strategy_guard = match self.strategy_tracker.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            let successful_strategies = strategy_guard.reinforced_count();
            let unsuccessful_strategies = strategy_guard.avoided_count();
            drop(strategy_guard);

            let turn_context = crate::conversation::AutonomousTurnContext {
                mission: {
                    match self.mission.lock() {
                        Ok(guard) => guard.clone(),
                        Err(poisoned) => poisoned.into_inner().clone(),
                    }
                },
                active_objectives_count: self.queue_guard().goals.len(),
                active_objective_titles: objective_titles,
                knowledge_item_count: self.knowledge_store.get_all().len(),
                latest_experience_title: self.latest_experience.as_ref().map(|e| e.title.clone()),
                latest_experience_outcome: latest_outcome,
                latest_lessons,
                cycle_count: self.cycle_count,
                system_phase: format!("{:?}", self.phase),
                topic: "autonomous_reflection".to_string(),
                successful_strategies,
                unsuccessful_strategies,
            };

            conv.generate_autonomous_turn(turn_context);
            tracing::debug!(
                "Autonomous conversation turn generated, total turns={}",
                conv.state.turns.len()
            );
        }
        self.cycle_count = self.cycle_count.saturating_add(1);
        // G13 (doc §21): task completion is counted by the queue's transition()
        // state machine (real Completed/Failed terminal transitions), not per
        // cognitive cycle — so the loop path and the MCP path share one counter.
        Ok(())
    }

    /// Persist the current post-task evaluation to the post_task_evaluations
    /// table (G5 / §8 durability, §13 "recurring failures"). Uses the same
    /// database path resolution as the recurring-failure readers
    /// (sources::helpers::resolve_db_path), so those readers observe these
    /// rows. Text columns are written as empty strings rather than NULL
    /// because the readers deserialize them with row.get::<String>, which
    /// fails on NULL.
    fn persist_post_task_evaluation(&self) -> Result<(), String> {
        let db_path = crate::scheduler::cooboploop::sources::helpers::resolve_db_path();
        let conn = rusqlite::Connection::open(&db_path)
            .map_err(|e| format!("Failed to open database for post-task evaluation: {e}"))?;
        let serialize_list = |values: &[String]| -> String {
            serde_json::to_string(values).unwrap_or_else(|error| {
                tracing::warn!("Failed to serialize string list for persistence: {error}");
                "[]".to_string()
            })
        };
        conn.execute(
            "INSERT OR REPLACE INTO post_task_evaluations (
                goal_id, did_succeed, verification_confirmed, unexpected_problems,
                knowledge_gaps, new_bugs, capability_limitation, created_work,
                efficiency_score, future_planning_adjustment, improvement_opportunity
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            rusqlite::params![
                self.post_task_evaluation
                    .evaluated_goal_id
                    .as_deref()
                    .unwrap_or(""),
                i64::from(self.post_task_evaluation.did_succeed),
                i64::from(self.post_task_evaluation.verification_confirmed),
                serialize_list(&self.post_task_evaluation.unexpected_problems),
                serialize_list(&self.post_task_evaluation.knowledge_gaps),
                serialize_list(&self.post_task_evaluation.new_bugs),
                self.post_task_evaluation
                    .capability_limitation
                    .as_deref()
                    .unwrap_or(""),
                serialize_list(&self.post_task_evaluation.created_work),
                f64::from(self.post_task_evaluation.efficiency_score),
                self.post_task_evaluation
                    .future_planning_adjustment
                    .as_deref()
                    .unwrap_or(""),
                self.post_task_evaluation
                    .improvement_opportunity
                    .as_deref()
                    .unwrap_or(""),
            ],
        )
        .map_err(|e| format!("Failed to insert post-task evaluation row: {e}"))?;
        Ok(())
    }
}
