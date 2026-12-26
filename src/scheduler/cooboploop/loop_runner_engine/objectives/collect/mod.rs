//! Objective collection and evaluation for the CoObOpLoop.

pub mod collection;
pub mod observation;
pub mod selection;

pub use collection::*;
pub use observation::*;
pub use selection::*;

use crate::scheduler::cooboploop::AgentGoal;
use crate::scheduler::cooboploop::loop_runner_engine::LoopRunner;

/// Return objectives that could not be processed back to the queue.
/// Fix 18e: delegates to LoopRunner::return_to_queue so the transition
/// logic lives in exactly one place (no duplicate implementations).
pub fn return_to_queue(runner: &mut LoopRunner, goals: &[AgentGoal]) -> u32 {
    runner.return_to_queue(goals)
}

/// Enqueue a goal into the objective queue.
pub fn enqueue(runner: &mut LoopRunner, goal: AgentGoal) -> Result<(), String> {
    runner.queue_guard().enqueue(&goal)
}
