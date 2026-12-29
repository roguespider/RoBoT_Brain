//! Current state evaluation for the CoObOpLoop.

use crate::scheduler::cooboploop::LoopRunner;
use crate::scheduler::cooboploop::idle::IdlePhase;
use crate::scheduler::cooboploop::loop_runner_engine::LoopStage;

/// Evaluate the current cognitive state after each cycle.
pub fn evaluate_current_state(runner: &mut LoopRunner) {
    runner.current_stage = LoopStage::EvaluateCurrentState;

    // Get active strategic objectives for evaluation.
    let strategic_objectives = match runner.strategic_registry.lock() {
        Ok(g) => {
            let list = g.list();
            list.to_vec()
        }
        Err(_) => Vec::new(),
    };

    // Evaluate useful work categories.
    let (work_categories, inactivity_result) = runner
        .idle_state
        .evaluate_useful_work(&strategic_objectives);
    if let Some(inactivity) = &inactivity_result {
        tracing::debug!(
            "evaluate_current_state: inactivity event - reason: {}",
            inactivity.reason
        );
    }

    // Check for capability gaps.
    let cap_guard = match runner.capability_registry.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let capability_gaps: Vec<String> = if let Some(ref goal) = runner.selected_goal {
        goal.required_capabilities
            .iter()
            .filter(|cap_id| {
                let cap_id_obj =
                    crate::scheduler::cooboploop::capability::CapabilityId::from_string(cap_id);
                !cap_guard.get(&cap_id_obj).is_some_and(|a| a.level >= 0.5)
            })
            .cloned()
            .collect()
    } else {
        Vec::new()
    };

    // Populate idle_state inputs from live state (§9-10 / T-COO-08).
    // This ensures should_wait() reflects the actual system state, not stale defaults.
    let queue_depth = runner.queue_guard().len();
    runner.idle_state.queue_empty = queue_depth == 0;
    // Feed honest counts from the post-task evaluation (the actual recorded
    // unexpected problems and knowledge gaps), not work-category proxies.
    runner.idle_state.problems_count =
        u32::try_from(runner.post_task_evaluation.unexpected_problems.len()).unwrap_or(u32::MAX);
    runner.idle_state.knowledge_gaps_count =
        u32::try_from(runner.post_task_evaluation.knowledge_gaps.len()).unwrap_or(u32::MAX);
    runner.idle_state.relevant_capability_gaps = !capability_gaps.is_empty();
    // External opportunities: the real external-opportunity backlog from the
    // opportunity store's pending rows (same source observe_state uses for
    // opportunity_count). Strategic objectives feed LongTermPlanning through
    // evaluate_useful_work above; they are not external opportunities.
    let pending_opportunity_count = match runner.opportunity_store.as_ref() {
        Some(store) => {
            let guard = store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match guard.load_pending() {
                Ok(items) => items.len(),
                Err(error) => {
                    tracing::warn!(
                        "evaluate_current_state: failed to load pending opportunities: {error}"
                    );
                    0
                }
            }
        }
        None => 0,
    };
    runner.idle_state.external_opportunities_available = pending_opportunity_count > 0;

    // Use the documented 6-input conjunction (should_wait) as the decision point.
    if runner.idle_state.should_wait() {
        runner.idle_state.phase = IdlePhase::Waiting;
        tracing::debug!(
            "evaluate_current_state: deliberate inactivity - all 6 conditions met \
             (queue_empty={}, problems={}, gaps={}, maintenance_current={}, \
             research_pending={}, capability_gaps={}, opportunities={})",
            runner.idle_state.queue_empty,
            runner.idle_state.problems_count,
            runner.idle_state.knowledge_gaps_count,
            runner.idle_state.maintenance_current,
            runner.idle_state.high_value_research_pending,
            runner.idle_state.relevant_capability_gaps,
            runner.idle_state.external_opportunities_available
        );
    } else {
        runner.idle_state.phase = IdlePhase::Active;
        tracing::debug!(
            "evaluate_current_state: useful work available (categories={:?}, queue={}, gaps={:?})",
            work_categories,
            queue_depth,
            capability_gaps
        );
    }
}
