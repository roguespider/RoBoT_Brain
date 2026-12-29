//! A.1 status transition state machine — the 13-state transition table for
//! `GoalStatus` plus the `ObjectiveQueue` methods that drive it:
//! `transition`, `propagate_cancellation`, and `activate_for_execution`.
//!
//! Split out of the original `queue.rs` (LARGE_FILE_REFACTOR.md), following
//! the `cognitive_cycle/` and `loop_runner/` directory-module convention.

use crate::scheduler::cooboploop::queue::types::{ExecutionRecord, GoalStatus, ObjectiveQueue};

impl GoalStatus {
    /// Wire valid_transition by using it in transition.
    pub fn check_valid_transition(&self, next: &GoalStatus) -> bool {
        self.valid_transition(next)
    }

    /// Returns true if a transition from self to `next` is valid per §A.1 state machine.
    pub fn valid_transition(&self, next: &GoalStatus) -> bool {
        matches!(
            (self, next),
            (GoalStatus::Discovered, GoalStatus::Evaluating)
                | (GoalStatus::Discovered, GoalStatus::Cancelled)
                | (GoalStatus::Evaluating, GoalStatus::Discovered)
                | (GoalStatus::Evaluating, GoalStatus::Accepted)
                | (GoalStatus::Evaluating, GoalStatus::Rejected)
                | (GoalStatus::Evaluating, GoalStatus::Cancelled)
                | (GoalStatus::Evaluating, GoalStatus::Deferred)
                | (GoalStatus::Accepted, GoalStatus::Queued)
                | (GoalStatus::Accepted, GoalStatus::Deferred)
                | (GoalStatus::Accepted, GoalStatus::Cancelled)
                | (GoalStatus::Queued, GoalStatus::Blocked)
                | (GoalStatus::Queued, GoalStatus::Deferred)
                | (GoalStatus::Queued, GoalStatus::Cancelled)
                | (GoalStatus::Queued, GoalStatus::Active)
                | (GoalStatus::Blocked, GoalStatus::Discovered)
                | (GoalStatus::Blocked, GoalStatus::Queued)
                | (GoalStatus::Blocked, GoalStatus::Deferred)
                | (GoalStatus::Blocked, GoalStatus::Cancelled)
                | (GoalStatus::Deferred, GoalStatus::Discovered)
                | (GoalStatus::Deferred, GoalStatus::Accepted)
                | (GoalStatus::Deferred, GoalStatus::Cancelled)
                | (GoalStatus::Active, GoalStatus::Cancelled)
                | (GoalStatus::Active, GoalStatus::Verifying)
                | (GoalStatus::Active, GoalStatus::Failed)
                | (GoalStatus::Verifying, GoalStatus::Completed)
                | (GoalStatus::Verifying, GoalStatus::Failed)
                | (GoalStatus::Completed, GoalStatus::Archived)
                | (GoalStatus::Failed, GoalStatus::Discovered)
                | (GoalStatus::Cancelled, GoalStatus::Discovered)
                | (GoalStatus::Rejected, GoalStatus::Discovered)
                | (GoalStatus::Rejected, GoalStatus::Archived)
                | (GoalStatus::Archived, GoalStatus::Discovered)
        )
    }

    /// Returns true if this status is a finished state (no further
    /// evaluation happens from it in the normal cycle).
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            GoalStatus::Completed
                | GoalStatus::Failed
                | GoalStatus::Cancelled
                | GoalStatus::Rejected
                | GoalStatus::Archived
        )
    }
}

impl ObjectiveQueue {
    /// Transition a goal to a new status — updates both in-memory and SQLite.
    ///
    /// Cancellation propagation: transitioning a goal to `Cancelled` also
    /// cancels its non-terminal dependents (goals whose `dependencies` contain
    /// it), transitively, via [`ObjectiveQueue::propagate_cancellation`].
    /// Dependents whose current status does not permit cancellation under the
    /// A.1 state machine (e.g. Verifying -> Cancelled) are skipped and logged,
    /// never forced.
    pub fn transition(&mut self, id: &str, new_status: GoalStatus) -> Result<(), String> {
        let is_cancellation = matches!(new_status, GoalStatus::Cancelled);
        let transitioned = if let Some(goal) = self.goals.get_mut(id) {
            // Wire: check valid_transition before transitioning
            let is_valid = goal.status.check_valid_transition(&new_status);
            if !is_valid {
                return Err(format!(
                    "Invalid transition from {:?} to {:?}",
                    goal.status, new_status
                ));
            }
            // G13 (doc §21): count real terminal task transitions at the single
            // state-machine choke point. Completed/Failed are the task-terminal
            // outcomes; Cancelled/Rejected/Archived are administrative
            // dispositions, not task completions.
            let is_task_terminal = matches!(new_status, GoalStatus::Completed | GoalStatus::Failed);
            let old_status = goal.status.clone();
            let status_label = format!("{:?}", new_status);
            goal.status = new_status.clone();
            // Record in execution history
            goal.execution_history.push(ExecutionRecord {
                timestamp: chrono::Utc::now(),
                from_status: old_status,
                to_status: new_status,
            });
            if is_task_terminal {
                self.terminal_transition_count = self.terminal_transition_count.saturating_add(1);
            }

            // Write to SQLite
            if let Some(ref conn) = self.db {
                conn.execute(
                    "UPDATE objectives SET status=?2, execution_history=?3 WHERE id=?1",
                    rusqlite::params![
                        id,
                        status_label,
                        serde_json::to_string(&goal.execution_history)
                            .map_err(|e| format!("serialize execution_history: {e}"))?,
                    ],
                )
                .map_err(|e| format!("UPDATE objectives status: {e}"))?;
            }

            true
        } else {
            false
        };
        if !transitioned {
            return Err(format!("Goal {} not found", id));
        }
        if is_cancellation {
            let propagated = self.propagate_cancellation(id);
            if propagated > 0 {
                tracing::info!(
                    goal_id = %id,
                    propagated = propagated,
                    "Cancellation propagated to dependent goals"
                );
            }
        }
        Ok(())
    }

    /// Cancel every non-terminal goal that depends on `source_id`,
    /// transitively (cancellation propagation through the scheduler: a goal
    /// with unmet dependencies is Blocked, so cancelling its dependency
    /// releases or cancels the dependent chain per the A.1 state machine).
    ///
    /// Transitions that the state machine forbids (e.g. Verifying ->
    /// Cancelled) are skipped and logged, never forced. Returns the number of
    /// goals cancelled by this propagation.
    ///
    /// Live caller: [`ObjectiveQueue::transition`] (the single state-machine
    /// choke point) whenever a goal is cancelled — covers both the MCP path
    /// (`cooboploop_update_goal_status`) and the autonomous loop path.
    pub fn propagate_cancellation(&mut self, source_id: &str) -> usize {
        let mut cancelled_count = 0usize;
        let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
        visited.insert(source_id.to_string());
        let mut frontier: Vec<String> = vec![source_id.to_string()];

        while let Some(current) = frontier.pop() {
            // Collect direct dependents of `current` that are still non-terminal.
            let dependents: Vec<String> = self
                .goals
                .iter()
                .filter(|(id, goal)| {
                    id.as_str() != current.as_str()
                        && !goal.status.is_terminal()
                        && goal
                            .dependencies
                            .iter()
                            .any(|dependency| dependency == &current)
                })
                .map(|(id, _)| id.clone())
                .collect();

            for dependent_id in dependents {
                if visited.contains(&dependent_id) {
                    continue;
                }
                visited.insert(dependent_id.clone());
                let can_cancel = self
                    .goals
                    .get(&dependent_id)
                    .map(|goal| goal.status.valid_transition(&GoalStatus::Cancelled))
                    .unwrap_or(false);
                if can_cancel {
                    match self.transition(&dependent_id, GoalStatus::Cancelled) {
                        Ok(()) => {
                            cancelled_count += 1;
                            frontier.push(dependent_id);
                        }
                        Err(e) => {
                            tracing::warn!(
                                dependent_id = %dependent_id,
                                "Cancellation propagation transition rejected: {e}"
                            );
                        }
                    }
                } else {
                    tracing::debug!(
                        dependent_id = %dependent_id,
                        "Cancellation propagation skipped: state machine forbids cancellation from current status"
                    );
                }
            }
        }
        cancelled_count
    }

    /// Activate a goal for execution per the A.1 state machine, under the
    /// caller's single mutex acquisition: Evaluating -> Accepted -> Queued ->
    /// Active when select_objective parked the goal in Evaluating, or
    /// Queued -> Active when the goal was already queued (e.g. enqueued by a
    /// tool or unblocked). The entire chain lives behind ONE guard acquisition
    /// by the caller: chaining queue_guard() calls inside closures would
    /// re-lock the non-reentrant mutex from the owning thread and
    /// self-deadlock the loop thread holding the queue mutex.
    pub fn activate_for_execution(&mut self, id: &str) -> Result<(), String> {
        let current = match self.goals.get(id) {
            Some(goal) => goal.status.clone(),
            None => return Err(format!("Goal {id} not found")),
        };
        match current {
            GoalStatus::Evaluating => {
                self.transition(id, GoalStatus::Accepted)?;
                self.transition(id, GoalStatus::Queued)?;
                self.transition(id, GoalStatus::Active)
            }
            GoalStatus::Queued => self.transition(id, GoalStatus::Active),
            other => Err(format!(
                "goal '{id}' is in state {other:?} and cannot be activated for execution"
            )),
        }
    }
}
