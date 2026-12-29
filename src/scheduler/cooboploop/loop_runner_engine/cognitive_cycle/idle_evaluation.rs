//! Idle evaluation glue — the idle-state evaluation that gates cycle entry.
//!
//! Split out of the original `cognitive_cycle.rs` (LARGE_FILE_REFACTOR.md):
//! refreshes the persistent runner idle state, evaluates whether useful work
//! exists, and enters deliberate inactivity when none does.

use crate::scheduler::cooboploop::idle::IdlePhase;
use crate::scheduler::cooboploop::loop_runner_engine::LoopRunner;
use crate::scheduler::cooboploop::loop_runner_engine::enums::CyclePhase;
use std::sync::atomic::Ordering;

impl LoopRunner {
    /// Evaluate idle state at cycle start (§9-10) and refresh the persistent
    /// runner idle state so the evaluated state survives across cycles.
    /// Returns `true` when useful work exists and the cycle should proceed;
    /// `false` when deliberate inactivity was entered (the caller must then
    /// return `Ok(())` without running the remaining stages).
    pub(crate) fn evaluate_idle_state(&mut self) -> bool {
        // Fix 4d: refresh the PERSISTENT runner.idle_state (not a fresh
        // local copy) so the evaluated idle state survives across cycles.
        self.idle_state
            .set_interval(self.reevaluation_interval_secs.load(Ordering::SeqCst));
        self.idle_state.phase = match self.phase {
            CyclePhase::Wait => IdlePhase::Waiting,
            _ => IdlePhase::Active,
        };
        // Fix 3: seconds_since_activity documents "seconds since last
        // activity" and the interval-gated categories compare it against
        // the reevaluation interval. Overwriting it from heartbeat_secs
        // pinned it at 0 during autonomous operation (that cell only moves
        // on manual tick_heartbeat calls), so MemoryMaintenance /
        // HardwareEvaluation / EnvironmentalObservation could never fire.
        // Increment once per autonomous cycle instead — the continuous loop
        // paces cycles ~1s apart — and reset after each interval window
        // fires (below).
        self.idle_state.seconds_since_activity =
            self.idle_state.seconds_since_activity.saturating_add(1);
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
        // Fix 2 (§10 / T-COO-08): high_value_research_pending was never
        // set true, so the spec's research-wait input was vacuous and the
        // Research activity category could never fire from it. Reflect the
        // live ResearchManager store each cycle: dispatch_next removes each
        // objective once dispatched, so a non-empty pending count is real
        // waiting research work.
        let pending_research_count = match self.research_manager.lock() {
            Ok(guard) => guard.pending_objective_count(),
            Err(poisoned) => poisoned.into_inner().pending_objective_count(),
        };
        self.idle_state.high_value_research_pending = pending_research_count > 0;

        let strategic: Vec<crate::scheduler::cooboploop::strategic::StrategicObjectiveRecord> =
            match self.strategic_registry.lock() {
                Ok(reg) => reg.list().to_vec(),
                Err(_) => Vec::new(),
            };

        let interval_elapsed =
            self.idle_state.seconds_since_activity >= self.idle_state.reevaluation_interval_secs;
        let (useful_work, inactivity) = self.idle_state.evaluate_useful_work(&strategic);
        // Fix 3: reset the elapsed counter AFTER evaluation so the
        // interval-gated categories fire once per interval window
        // (periodic reevaluation, §9-10) instead of every cycle after the
        // window is first crossed — collection.rs enqueues a fresh-UUID
        // hardware-adaptation goal on each firing of that gate.
        if interval_elapsed {
            self.idle_state.seconds_since_activity = 0;
        }

        if useful_work.is_empty() {
            if let Some(inactivity_event) = inactivity {
                tracing::debug!("Deliberate inactivity: {}", inactivity_event.reason);
                self.event_tracer
                    .log(&format!("Idle: {}", inactivity_event.reason));
            }
            self.enter_wait();
            return false;
        }

        tracing::debug!(
            "Idle evaluation: {} useful work categories found",
            useful_work.len()
        );
        true
    }
}
