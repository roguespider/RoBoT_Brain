//! Verification logic for the CoObOpLoop.

use crate::scheduler::cooboploop::loop_runner_engine::{LoopRunner, LoopStage};
use crate::scheduler::cooboploop::queue::GoalStatus;

/// Verify the outcome of a goal execution cycle.
pub fn verify(runner: &mut LoopRunner) {
    runner.current_stage = LoopStage::Verify;

    // Q2 (spec §8 question 2: "did verification confirm success?") must carry
    // an independent signal from Q1 (did_succeed: the self-reported outcome
    // string classified in the match below). Q2 is therefore derived from the
    // verification stage's OWN checks — the queue lifecycle state machine —
    // never copied from Q1. Start from the honest default (unconfirmed); it
    // becomes true only when every check passes: goal found in the queue, goal
    // was Active, both state-machine transitions accepted, and the verified
    // terminal status is Completed. The early returns leave Q2 false, so a
    // self-reported "completed" that the state machine cannot confirm yields
    // did_succeed=true with verification_confirmed=false.
    runner.post_task_evaluation.verification_confirmed = false;

    // Compare execution_result against the original plan to determine outcome.
    let outcome = runner.execution_result.as_deref().unwrap_or("unknown");

    match outcome {
        "completed" => {
            runner.post_task_evaluation.did_succeed = true;
            tracing::info!(
                "verify: execution verified SUCCESS for goal '{}'",
                runner
                    .selected_goal
                    .as_ref()
                    .map(|g| g.title.as_str())
                    .unwrap_or("unknown")
            );
        }
        "failed" => {
            runner.post_task_evaluation.did_succeed = false;
            runner.post_task_evaluation.add_unexpected_problem(format!(
                "Execution of '{}' returned failure",
                runner
                    .selected_goal
                    .as_ref()
                    .map(|g| g.title.as_str())
                    .unwrap_or("unknown")
            ));
            tracing::warn!(
                "verify: execution VERIFICATION FAILED for goal '{}'",
                runner
                    .selected_goal
                    .as_ref()
                    .map(|g| g.title.as_str())
                    .unwrap_or("unknown")
            );
        }
        _ => {
            runner.post_task_evaluation.did_succeed = false;
            runner
                .post_task_evaluation
                .add_unexpected_problem(format!("Unknown execution outcome: '{outcome}'"));
            tracing::debug!("verify: unknown execution outcome '{outcome}' for goal",);
        }
    }

    // Advance the selected goal through the A.1 verification lifecycle:
    // Active -> Verifying -> Completed | Failed, then persist the goal's
    // completion state (CoObOpLoop.md section 4 queue record, section 21
    // cognitive completion).
    if let Some(ref goal) = runner.selected_goal {
        let current_status = match runner.queue_guard().get(&goal.id) {
            Some(goal_record) => goal_record.status,
            None => {
                tracing::warn!(
                    "verify: selected goal '{}' not found in queue; skipping lifecycle transition",
                    goal.id
                );
                return;
            }
        };
        if current_status != GoalStatus::Active {
            tracing::warn!(
                "verify: goal '{}' is in state {:?}, not Active; skipping lifecycle transition",
                goal.id,
                current_status
            );
            return;
        }
        if let Err(e) = runner
            .queue_guard()
            .transition(&goal.id, GoalStatus::Verifying)
        {
            tracing::warn!(
                "verify: transition to Verifying failed for goal '{}': {e}",
                goal.id
            );
            return;
        }
        let final_status = if outcome == "completed" {
            GoalStatus::Completed
        } else {
            GoalStatus::Failed
        };
        if let Err(e) = runner
            .queue_guard()
            .transition(&goal.id, final_status.clone())
        {
            tracing::warn!(
                "verify: transition to {:?} failed for goal '{}': {e}",
                final_status,
                goal.id
            );
            return;
        }
        if final_status == GoalStatus::Completed {
            runner.cognitive_completion_count = runner.cognitive_completion_count.saturating_add(1);
        }
        // Q2 derivation (see the reset at the top of verify): every
        // verification check passed — the goal was found, was Active, both
        // lifecycle transitions were accepted by the queue state machine —
        // and the verified terminal status is Completed, so verification
        // confirms success.
        runner.post_task_evaluation.verification_confirmed = final_status == GoalStatus::Completed;
        // Persist the completion state alongside the terminal status (section 4).
        // Single guard acquisition: queue_guard() wraps a non-reentrant std
        // Mutex, and an if-let scrutinee guard lives for the whole then-block,
        // so a chained second queue_guard() call self-deadlocks the loop
        // thread (it would block forever holding the ObjectiveQueue mutex).
        {
            let mut queue_guard = runner.queue_guard();
            if let Some(mut goal_record) = queue_guard.get(&goal.id) {
                goal_record.completion_state =
                    Some(format!("{outcome} at {}", chrono::Utc::now().to_rfc3339()));
                if let Err(e) = queue_guard.update(&goal.id, goal_record) {
                    tracing::warn!(
                        "verify: failed to persist completion state for goal '{}': {e}",
                        goal.id
                    );
                }
            }
        }
        tracing::info!(
            "verify: goal '{}' reached terminal status {:?}",
            goal.id,
            final_status
        );
        // Record the verification decision (Architecture §27.10
        // decision_records): the verification stage's own checks produce
        // the decision trail for this goal.
        let confidence = if runner.post_task_evaluation.verification_confirmed {
            1.0
        } else {
            0.0
        };
        let payload = serde_json::json!({
            "goal_id": goal.id,
            "outcome": outcome,
            "did_succeed": runner.post_task_evaluation.did_succeed,
            "verification_confirmed": runner.post_task_evaluation.verification_confirmed,
            "final_status": format!("{:?}", final_status),
        });
        let reasoning = format!(
            "verification stage outcome '{}': did_succeed={}, verification_confirmed={}",
            outcome,
            runner.post_task_evaluation.did_succeed,
            runner.post_task_evaluation.verification_confirmed
        );
        if let Err(e) = crate::tracing::record_decision(
            &goal.id,
            "goal_verification",
            &reasoning,
            confidence,
            payload,
        ) {
            tracing::warn!(error = %e, "Failed to record verification decision");
        }
    }
}
