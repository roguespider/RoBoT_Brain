//! Read-only accessors for the objective queue — `iter`, `len`, `is_empty`.
//!
//! Split out of the original `queue.rs` (LARGE_FILE_REFACTOR.md), following
//! the `cognitive_cycle/` and `loop_runner/` directory-module convention.

use crate::scheduler::cooboploop::queue::types::{AgentGoal, ObjectiveQueue};

impl ObjectiveQueue {
    /// Iterate over all goals.
    pub fn iter(&self) -> impl Iterator<Item = &AgentGoal> {
        self.goals.values()
    }

    /// Number of goals in the queue.
    pub fn len(&self) -> usize {
        self.goals.len()
    }

    /// Returns true if the queue is empty.
    pub fn is_empty(&self) -> bool {
        self.goals.is_empty()
    }
}
