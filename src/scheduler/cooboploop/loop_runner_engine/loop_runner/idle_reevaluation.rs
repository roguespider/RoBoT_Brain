//! Wait-phase entry and periodic idle reevaluation.
//!
//! Split out of the original `loop_runner.rs` (LARGE_FILE_REFACTOR.md):
//! the Wait-phase transition and the periodic reevaluation that resumes the
//! loop when useful work appears (§9-10 / CoObOpLoop.md §20 WAIT -> OBSERVE).

use crate::scheduler::cooboploop::idle::IdlePhase;
use crate::scheduler::cooboploop::loop_runner_engine::LoopRunner;
use crate::scheduler::cooboploop::loop_runner_engine::enums::CyclePhase;

impl LoopRunner {
    pub fn enter_wait(&mut self) {
        self.phase = CyclePhase::Wait;
        self.idle_state.enter_wait();
    }

    /// Periodic idle reevaluation (§9-10 / CoObOpLoop.md).
    /// When in Wait phase, periodically evaluates for useful work
    /// based on reevaluation_interval_secs. Per architecture: system
    /// SHOULD periodically reevaluate state rather than relying only
    /// on cycle start.
    pub fn periodic_idle_reevaluation(&mut self) {
        // Get strategic objectives for evaluation
        let strategic = match self.strategic_registry.lock() {
            Ok(reg) => reg.list().to_vec(),
            Err(_) => Vec::new(),
        };

        // The Wait phase freezes the cycle-driven idle_state feeds (run_cycle
        // never runs while waiting), so refresh the live queue input here to
        // keep the documented 6-input conjunction honest against the live
        // queue (doc §10 / §20 WAIT -> OBSERVE). Bound in two statements:
        // queue_guard(&self) borrows all of self, clashing with a same-statement
        // mutable borrow of self.idle_state (E0502).
        let queue_empty = self.queue_guard().goals.is_empty();
        self.idle_state.queue_empty = queue_empty;

        // Perform periodic reevaluation
        let (work, inactivity) = self.idle_state.periodic_reevaluation(&strategic);

        // If useful work found, transition to active. Both phases must leave
        // Wait: run_continuous_sync's Wait branch only exits when the runner's
        // CyclePhase changes, so without self.phase = Observe the loop could
        // never resume when new goals are enqueued (doc §20: WAIT -> OBSERVE).
        if !work.is_empty() {
            self.idle_state.phase = IdlePhase::Active;
            self.phase = CyclePhase::Observe;
            tracing::info!("Periodic idle reevaluation: useful work found — {:?}", work);
        } else if let Some(event) = inactivity {
            tracing::debug!(
                "Periodic idle reevaluation: deliberate inactivity — {}",
                event.reason
            );
            self.event_tracer.log(&format!("Idle: {}", event.reason));
        } else {
            tracing::debug!("Periodic idle reevaluation: still waiting");
        }
    }
}
