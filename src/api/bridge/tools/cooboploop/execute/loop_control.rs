use serde_json;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use crate::api::bridge::tools::ToolOutput;
use crate::api::bridge::tools::cooboploop::inputs::*;
use crate::scheduler::cooboploop::human::HumanAction;

/// Execute cooboploop_record_capability_outcome
pub async fn execute_cooboploop_record_capability_outcome(
    input: CooboploopRecordCapabilityOutcomeInput,
    registry: &Arc<Mutex<crate::scheduler::cooboploop::capability::CapabilityRegistry>>,
) -> ToolOutput {
    let mut reg = match registry.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let cap_id =
        crate::scheduler::cooboploop::capability::CapabilityId::from_string(&input.capability_id);
    let result = if input.success {
        reg.record_success(&cap_id)
    } else {
        reg.record_failure(&cap_id)
    };
    match result {
        Ok(()) => ToolOutput::success(serde_json::json!({
            "message": "Capability outcome recorded",
            "status": "ok",
            "capability_id": input.capability_id,
            "success": input.success,
        })),
        Err(e) => ToolOutput::error(format!("record outcome failed: {e}")),
    }
}

/// Execute cooboploop_get_capability_assessment
pub async fn execute_cooboploop_get_capability_assessment(
    input: CooboploopGetCapabilityAssessmentInput,
    registry: &Arc<Mutex<crate::scheduler::cooboploop::capability::CapabilityRegistry>>,
) -> ToolOutput {
    let reg = match registry.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let cap_id =
        crate::scheduler::cooboploop::capability::CapabilityId::from_string(&input.capability_id);
    match reg.get(&cap_id) {
        Some(assessment) => ToolOutput::success(serde_json::json!({
            "message": "Capability assessment retrieved",
            "status": "ok",
            "capability_id": input.capability_id,
            "assessment": assessment,
        })),
        None => ToolOutput::success(serde_json::json!({
            "message": "No assessment found for capability",
            "status": "not_found",
            "capability_id": input.capability_id,
            "assessment": serde_json::Value::Null,
        })),
    }
}

/// Execute cooboploop_list_capabilities
pub async fn execute_cooboploop_list_capabilities(
    registry: &Arc<Mutex<crate::scheduler::cooboploop::capability::CapabilityRegistry>>,
) -> ToolOutput {
    let reg = match registry.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let list: Vec<&crate::scheduler::cooboploop::capability::CapabilityAssessment> = reg.list();
    let serialized: Vec<serde_json::Value> = list.iter().map(|a| serde_json::json!(a)).collect();
    ToolOutput::success(serde_json::json!({
        "message": "Capabilities listed",
        "status": "ok",
        "count": list.len(),
        "capabilities": serialized,
    }))
}

/// Execute cooboploop_start_loop
pub async fn execute_cooboploop_start_loop(
    input: CooboploopStartLoopInput,
    loop_runner: &std::sync::Arc<
        std::sync::Mutex<crate::scheduler::cooboploop::loop_runner_engine::LoopRunner>,
    >,
) -> ToolOutput {
    let mut runner = match loop_runner.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(v) = input.max_cycles {
        runner.set_max_cycles(v as u32);
    }
    let already_running = runner.should_continue();
    if !already_running {
        runner.start();
        // Spawn the continuous loop on a background thread so the MCP call
        // returns immediately while the cognitive cycle runs autonomously.
        let runner_clone = loop_runner.clone();
        let max_cycles = runner.max_cycles();
        tokio::task::spawn_blocking(move || {
            let mut r = match runner_clone.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            tracing::info!("Continuous cognitive loop started (max_cycles={max_cycles})");
            if let Err(e) = r.run_continuous_sync() {
                tracing::warn!("Continuous cognitive loop error: {e}");
            }
            tracing::info!("Continuous cognitive loop stopped");
        });
    }
    let max_cycles = runner.max_cycles();
    let status_str = if runner.should_continue() {
        "running"
    } else {
        "stopped"
    };
    ToolOutput::success(serde_json::json!({
        "message": if already_running { "Loop already running" } else { "Loop started in background" },
        "status": status_str,
        "max_cycles": max_cycles,
    }))
}

/// Execute cooboploop_stop_loop
pub async fn execute_cooboploop_stop_loop(
    input: CooboploopStopLoopInput,
    loop_runner: &std::sync::Arc<
        std::sync::Mutex<crate::scheduler::cooboploop::loop_runner_engine::LoopRunner>,
    >,
) -> ToolOutput {
    tracing::debug!("Stopping CoObOpLoop: input={input:?}");
    let mut runner = match loop_runner.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    runner.stop();
    let status_str = if runner.should_continue() {
        "running"
    } else {
        "stopped"
    };
    ToolOutput::success(serde_json::json!({
        "message": "Loop stopped",
        "status": status_str,
    }))
}

/// Execute cooboploop_get_loop_status
pub async fn execute_cooboploop_get_loop_status(
    loop_runner: &std::sync::Arc<
        std::sync::Mutex<crate::scheduler::cooboploop::loop_runner_engine::LoopRunner>,
    >,
    human_handler: &std::sync::Arc<
        std::sync::Mutex<crate::scheduler::cooboploop::human::HumanActionHandler>,
    >,
) -> ToolOutput {
    let runner = match loop_runner.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let status_str = if runner.should_continue() {
        "running"
    } else {
        "stopped"
    };
    let cycles = runner.cycle_count();
    let max_cycles = runner.max_cycles();
    let stage = format!("{:?}", runner.current_stage());
    let cognitive_stage = format!("{:?}", runner.current_cognitive_stage());
    let summary = runner.cycle_summary();
    let events: &[String] = runner.learning_events();
    // G11 (doc §16 L621 "inspect reasoning/results"): every status inspection
    // is routed through the shared handler as HumanAction::InspectReasoning,
    // so the inspection itself lands in the SAME shared audit log the other
    // human-action tools append to (all 10 §16 action types are constructed).
    // The dispatch runs before the summaries are read so the reported counts
    // include this inspection entry.
    let reasoning_inspection = {
        let mut handler = match human_handler.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        handler.dispatch(HumanAction::InspectReasoning, "human", None, None)
    };
    // G11 (doc §16 L621): report the REAL audit/state summaries from the
    // shared human-action handler instead of a throwaway default instance,
    // so human tool calls accumulate observable history.
    let human_summary = {
        let handler = match human_handler.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        handler.audit_summary()
    };
    let state_summary_str = {
        let handler = match human_handler.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        handler.state_summary()
    };
    // §14 Self-Improvement Boundary: surface the pipeline's last proposal so
    // MCP clients can inspect what the improvement pipeline proposed.
    let last_proposal = {
        let pipeline = match runner.self_improvement_pipeline.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        pipeline.last_proposal().cloned()
    };
    // §15 Learning Feedback: reinforced/avoided strategies from the strategy
    // tracker are observable through loop status (wired caller for
    // get_strategy_refinements).
    let (reinforced_strategies, avoided_strategies) = runner.get_strategy_refinements();
    // Per-cycle environment snapshot (Fix 14 / CoObOpLoop.md §7 OBSERVE):
    // Null until the first observe_state populates it.
    let observation = match runner.observation_snapshot.as_ref() {
        Some(obs) => serde_json::json!({
            "queue_depth": obs.queue_depth,
            "capability_count": obs.capability_count,
            "experience_count": obs.experience_count,
            "opportunity_count": obs.opportunity_count,
            "cpu_cores": obs.cpu_cores,
            "memory_total_mb": obs.memory_total_mb,
            "gpu_present": obs.gpu_present,
            "last_hardware_change_count": obs.last_hardware_change_count,
            "strategic_objective_count": obs.strategic_objective_count,
            "observed_at": obs.observed_at.to_rfc3339(),
        }),
        None => serde_json::Value::Null,
    };
    ToolOutput::success(serde_json::json!({
        "status": status_str,
        "cycles_completed": cycles,
        "max_cycles": max_cycles,
        "cognitive_completions": runner.cognitive_completion_count,
        "current_stage": stage,
        "cognitive_stage": cognitive_stage,
        "cycle_summary": summary,
        "learning_events": events,
        "human_audit_summary": human_summary,
        "state_summary": state_summary_str,
        "reasoning_inspection": reasoning_inspection,
        "last_proposal": last_proposal,
        "strategy_refinements": {
            "reinforced": reinforced_strategies,
            "avoided": avoided_strategies,
        },
        "observation": observation,
    }))
}

/// Execute cooboploop_run_single_cycle
pub async fn execute_cooboploop_run_single_cycle(
    loop_runner: &std::sync::Arc<
        std::sync::Mutex<crate::scheduler::cooboploop::loop_runner_engine::LoopRunner>,
    >,
) -> ToolOutput {
    // Extract the runner from the mutex before awaiting (the project's
    // established extraction idiom, see CooboploopToolsHandler::new): a std
    // MutexGuard held across the run_cycle await would make this tool's
    // future !Send, violating the ToolHandler::execute_tool Send bound.
    let mut runner = {
        let mut guard = match loop_runner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        std::mem::take(&mut *guard)
    };
    let cycle_result = runner.run_cycle().await;
    let cycles = runner.cycle_count();
    // Restore the live runner so MCP control tools observe it again.
    {
        let mut guard = match loop_runner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = runner;
    }
    if let Err(error) = cycle_result {
        return ToolOutput::error(error);
    }
    ToolOutput::success(serde_json::json!({
        "message": "Cycle completed",
        "status": "ok",
        "cycles_completed": cycles,
    }))
}

/// Execute cooboploop_step_loop
pub async fn execute_cooboploop_step_loop(
    loop_runner: &std::sync::Arc<
        std::sync::Mutex<crate::scheduler::cooboploop::loop_runner_engine::LoopRunner>,
    >,
) -> ToolOutput {
    // Extract the runner from the mutex before awaiting (the project's
    // established extraction idiom, see CooboploopToolsHandler::new): a std
    // MutexGuard held across the run_cycle await would make this tool's
    // future !Send, violating the ToolHandler::execute_tool Send bound.
    let mut runner = {
        let mut guard = match loop_runner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        std::mem::take(&mut *guard)
    };
    let mut cycle_error: Option<String> = None;
    if runner.phase == crate::scheduler::cooboploop::loop_runner_engine::CyclePhase::Wait {
        let resumed = runner.tick_heartbeat();
        if resumed {
            // Heartbeat ticked: tick_heartbeat only increments the heartbeat
            // counter — the phase stays Wait until the continuous loop's
            // periodic reevaluation finds useful work (WAIT -> OBSERVE, §20).
            // Run the cycle now instead of requiring a second step_loop() call.
            if let Err(error) = runner.run_cycle().await {
                cycle_error = Some(error);
            }
        }
        let message = if resumed {
            "Heartbeat resumed and cycle executed"
        } else {
            "Heartbeat waiting"
        };
        let status = if resumed { "resumed" } else { "waiting" };
        let heartbeat_seconds = runner.heartbeat_secs.load(Ordering::SeqCst);
        let reevaluation_interval_secs = runner.reevaluation_interval_secs.load(Ordering::SeqCst);
        let phase = format!("{:?}", runner.phase);
        let cycles_completed = runner.cycle_count();
        // Restore the live runner so MCP control tools observe it again.
        {
            let mut guard = match loop_runner.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            *guard = runner;
        }
        if let Some(error) = cycle_error {
            return ToolOutput::error(error);
        }
        return ToolOutput::success(serde_json::json!({
            "message": message,
            "status": status,
            "heartbeat_seconds": heartbeat_seconds,
            "reevaluation_interval_secs": reevaluation_interval_secs,
            "phase": phase,
            "cycles_completed": cycles_completed,
        }));
    }
    if let Err(error) = runner.run_cycle().await {
        cycle_error = Some(error);
    }
    let phase = format!("{:?}", runner.phase);
    let cycles_completed = runner.cycle_count();
    // Restore the live runner so MCP control tools observe it again.
    {
        let mut guard = match loop_runner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = runner;
    }
    if let Some(error) = cycle_error {
        return ToolOutput::error(error);
    }
    ToolOutput::success(serde_json::json!({
        "message": "Step completed",
        "status": "ok",
        "phase": phase,
        "cycles_completed": cycles_completed,
    }))
}

/// Execute cooboploop_run_post_task_evaluation
pub async fn execute_cooboploop_run_post_task_evaluation(
    input: CooboploopRunPostTaskEvaluationInput,
    runner: &Arc<Mutex<crate::scheduler::cooboploop::loop_runner_engine::LoopRunner>>,
    queue: &Arc<Mutex<crate::scheduler::cooboploop::queue::ObjectiveQueue>>,
) -> ToolOutput {
    // Look up the goal in the queue to get its real status (reload from DB
    // to see any transitions made by the loop runner's verify stage).
    let goal = {
        let mut q = match queue.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        if let Err(e) = q.reload() {
            tracing::warn!("Failed to reload queue for post-task evaluation: {}", e);
        }
        q.get(&input.goal_id)
    };

    // Compute real evaluation from loop runner state
    let (
        did_succeed,
        verification_confirmed,
        efficiency_score,
        plan_steps_completed,
        plan_steps_total,
    ) = {
        let r = match runner.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };

        // The runner holds one evaluation, not evaluation history for every queued goal.
        let goal_selected = goal.is_some()
            && r.selected_goal()
                .is_some_and(|selected| selected.id == input.goal_id);
        let evaluation = r.post_task_evaluation();

        // Check plan step completion
        let (completed, total) = if let Some(plan) = r
            .current_plan()
            .filter(|plan| goal_selected && !plan.steps.is_empty())
        {
            let completed = plan
                .steps
                .iter()
                .filter(|s| {
                    matches!(
                        s.status,
                        crate::planning::engine::types::StepStatus::Completed
                    )
                })
                .count();
            let total = plan.steps.len();
            (completed, total)
        } else {
            (0, 0)
        };

        // Compute efficiency score
        let efficiency = if total > 0 {
            completed as f32 / total as f32
        } else {
            0.0
        };

        let verified = goal_selected && total > 0 && evaluation.verification_confirmed;
        let success = verified && completed == total && evaluation.did_succeed;

        (success, verified, efficiency, completed, total)
    };

    // Get goal status for more accurate evaluation
    let goal_status = goal
        .as_ref()
        .map(|g| format!("{:?}", g.status))
        .unwrap_or_else(|| "not_found".to_string());

    // Wire: enqueue generated objectives from post-task evaluation
    let new_goal_count = {
        let evaluation = runner
            .lock()
            .map(|g| g.post_task_evaluation().clone())
            .unwrap_or_else(|p| {
                let guard = p.into_inner();
                guard.post_task_evaluation().clone()
            });
        let generated = evaluation.generate_objectives();
        // Wired caller for ObjectiveQueue::enqueue_many: one lock for the
        // whole batch instead of one lock per goal.
        let mut q = match queue.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        q.enqueue_many(&generated)
    };

    // Build evaluation result with real data
    ToolOutput::success(serde_json::json!({
        "message": "Post-task evaluation completed",
        "goal_id": input.goal_id,
        "goal_status": goal_status,
        "did_succeed": did_succeed,
        "verification_confirmed": verification_confirmed,
        "efficiency_score": efficiency_score,
        "plan_steps_completed": plan_steps_completed,
        "plan_steps_total": plan_steps_total,
        "new_goals_enqueued": new_goal_count,
        "goal_found": goal.is_some(),
    }))
}
