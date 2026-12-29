//! Cycle orchestration — the `run_cycle()` cognitive pipeline.
//!
//! Split out of the original `cognitive_cycle.rs` (LARGE_FILE_REFACTOR.md):
//! `run_cycle()` remains the single-cycle orchestrator. The subsystem-wiring
//! blocks it previously inlined now live in focused sibling modules:
//! `idle_evaluation`, `experience_glue`, `post_task_evaluation`, `hardware`,
//! `inspection`, and `research`.

use crate::memory::restructure_hierarchy;
use crate::scheduler::cooboploop::idle::IdlePhase;
use crate::scheduler::cooboploop::loop_runner_engine::LoopRunner;
use crate::scheduler::cooboploop::queue::{AgentGoal, GoalStatus};
use crate::scheduler::cooboploop::sources::ObjectiveSource;
use crate::scheduler::cooboploop::strategic::{ObjectiveHierarchy, wire_dynamic_hierarchy};
use std::sync::atomic::Ordering;

impl LoopRunner {
    /// Run a single cognitive cycle (Architecture Chapter 23 / T-COO-50).
    ///
    /// Executes the full cognitive pipeline in sequence, wiring all subsystems:
    /// learning feedback, self-improvement, skill refinement, hardware adaptation,
    /// software inspection, research dispatch, strategic objectives, and
    /// autonomous conversation.
    pub async fn run_cycle(&mut self) -> Result<(), String> {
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
        if !self.evaluate_idle_state() {
            return Ok(());
        }

        // Execute full cognitive cycle (architecture compliance)
        if let Err(e) =
            crate::scheduler::cooboploop::loop_runner_engine::objectives::observe_state(self)
        {
            tracing::warn!("observe_state failed: {e}");
        }
        crate::scheduler::cooboploop::loop_runner_engine::objectives::collect_objectives(self)
            .await;
        crate::scheduler::cooboploop::loop_runner_engine::objectives::evaluate_queue(self);
        let selected_goal_result =
            crate::scheduler::cooboploop::loop_runner_engine::objectives::select_objective(self);
        tracing::debug!("Selected objective: {:?}", selected_goal_result);
        crate::scheduler::cooboploop::loop_runner_engine::planning::plan(self);
        crate::scheduler::cooboploop::loop_runner_engine::execution::execute(self).await;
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
        crate::scheduler::cooboploop::loop_runner_engine::verification::verify(self);
        crate::scheduler::cooboploop::loop_runner_engine::experience::record_experience(self);
        crate::scheduler::cooboploop::loop_runner_engine::experience::update_knowledge(self);
        crate::scheduler::cooboploop::loop_runner_engine::reflection::reflect(self);
        // Wire learning pipeline into cycle (Section 15 / v0.0.2 Chapter 26):
        // Process experience into LearningUpdate, feed into capability_registry.
        self.wire_learning_feedback();
        crate::scheduler::cooboploop::loop_runner_engine::state_evaluation::evaluate_current_state(
            self,
        );
        self.wire_post_task_evaluation();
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
                // Record the mastery delta through the learning module's
                // improvement accounting (Architecture §10.5 skill
                // improvement) so the refinement is observable as a
                // SkillImprovement record, not just a stored mastery value.
                let improvement = crate::learning::improvement::compute_improvement(
                    skill_id,
                    "mastery",
                    base_mastery,
                    final_mastery,
                );
                tracing::debug!(
                    "Skill improvement recorded: skill={} metric={} old={:.4} new={:.4} delta={:+.4}",
                    improvement.skill_id,
                    improvement.metric,
                    improvement.old_value,
                    improvement.new_value,
                    improvement.delta
                );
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
        self.adapt_to_hardware();
        // Wire software inspection into cycle (Section 13):
        self.wire_inspection();
        // Wire research dispatch into cycle (Section 11 / Section 20):
        self.wire_research_dispatch();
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
            && self.idle_state.phase != crate::scheduler::cooboploop::idle::IdlePhase::Active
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
}
