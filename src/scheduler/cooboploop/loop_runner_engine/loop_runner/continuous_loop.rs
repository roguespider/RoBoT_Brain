//! Continuous loop control — `run_continuous_sync` and the loop lifecycle.
//!
//! Split out of the original `loop_runner.rs` (LARGE_FILE_REFACTOR.md):
//! the start/stop control surface, the `should_continue` budget gate,
//! heartbeat pacing, and the continuous sync loop body (Section 20 /
//! CoObOpLoop.md §20: the loop SHALL NOT terminate).

use crate::scheduler::cooboploop::loop_runner_engine::LoopRunner;
use crate::scheduler::cooboploop::loop_runner_engine::control_plane::loop_stop_flag;
use crate::scheduler::cooboploop::loop_runner_engine::enums::CyclePhase;
use std::sync::atomic::Ordering;

impl LoopRunner {
    pub fn start(&mut self) {
        // Reset the cycle counter on every start so an explicitly capped loop
        // (max_cycles) can be resumed by calling cooboploop_start_loop again
        // after it exhausted its budget (doc §7: the loop SHALL NOT terminate).
        self.cycle_count = 0;
        self.should_continue.store(true, Ordering::SeqCst);
        // Clearing the global stop flag makes any background task (boot task
        // or one spawned by cooboploop_start_loop) resume running cycles.
        loop_stop_flag().store(false, Ordering::SeqCst);
        // Per CoObOpLoop.md §20: autonomous operation SHALL run continuously
        // in background without requiring explicit start_loop calls.
        // The caller (CooboploopToolsHandler::new) is responsible for
        // spawning this in a background task via tokio::task::spawn_blocking.
        tracing::info!("CoObOpLoop: cognitive loop started (should_continue=true)");
    }

    pub fn stop(&mut self) {
        self.should_continue.store(false, Ordering::SeqCst);
        // The autonomous background task runs with the LoopRunner extracted
        // from the handler's Arc<Mutex<>> (see CooboploopToolsHandler::new),
        // so a stop() on the in-mutex instance would not reach it. The
        // process-wide stop flag bridges that gap: the background task checks
        // it between cycles and exits, restoring the runner to the mutex.
        loop_stop_flag().store(true, Ordering::SeqCst);
    }

    pub fn should_continue(&self) -> bool {
        self.should_continue.load(Ordering::SeqCst)
            && (self.cycle_count as u64) < u64::from(self.max_cycles.load(Ordering::SeqCst))
    }

    pub fn tick_heartbeat(&mut self) -> bool {
        self.heartbeat_secs.fetch_add(1, Ordering::SeqCst);
        true
    }

    /// Run continuous cognitive cycle (Section 20 / CoObOpLoop.md Section 20).
    ///
    /// This is the continuous sync mode that keeps the cognitive loop
    /// running autonomously between external objectives.
    /// Per Architecture Section 20: The loop SHALL NOT terminate when a task
    /// completes; it transitions to evaluation and continues cognitive activity.
    /// The loop runs continuously until should_continue returns false.
    pub fn run_continuous_sync(&mut self) -> Result<(), String> {
        // Dispatch pending research objectives (Section 11 / T8.1-T8.4).
        // Research SHALL be first-class objective; SHALL produce persistent knowledge/experience.
        if let Err(e) = self.dispatch_research() {
            tracing::debug!("Research dispatch skipped: {e}");
        }
        // The cognitive cycle is async (`run_cycle`). This synchronous driver
        // runs on a dedicated blocking thread (spawn_blocking) that carries no
        // ambient runtime context, so a locally owned current-thread runtime is
        // the safe bridge: `block_on` on it cannot panic with "Cannot start a
        // runtime from within a runtime" because the calling thread is not
        // already inside a runtime. The runtime is built once and reused for
        // every cycle of this background loop.
        let cycle_runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("failed to build cognitive cycle runtime: {e}"))?;
        // Continuous loop: run cycles until should_continue returns false or
        // the global stop flag is set (cooboploop_stop_loop / graceful shutdown).
        // Per CoObOpLoop.md §20: the loop SHALL NOT terminate simply because
        // the current objective completed.
        while self.should_continue() && !loop_stop_flag().load(Ordering::SeqCst) {
            // Periodic idle reevaluation when in Wait phase (§9-10)
            if matches!(self.phase, CyclePhase::Wait) {
                self.periodic_idle_reevaluation();
            }

            // If still in Wait phase, deliberate inactivity period (§10):
            // one 1-second tick per iteration so idle_state.seconds_since_activity
            // counts real seconds and periodic reevaluation fires every
            // reevaluation_interval_secs (bounded resume latency, not
            // interval-squared).
            if matches!(self.phase, CyclePhase::Wait) {
                std::thread::sleep(std::time::Duration::from_secs(1));
                if loop_stop_flag().load(Ordering::SeqCst) {
                    break;
                }
                continue;
            }

            match cycle_runtime.block_on(self.run_cycle()) {
                Ok(()) => {
                    tracing::debug!("Continuous sync: completed one cognitive cycle");
                    // Inter-cycle gap for deliberate pacing (§20).
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
                Err(e) => {
                    tracing::warn!("Continuous sync: cycle failed: {e}");
                    // Don't fail the loop on individual cycle errors - enter wait state
                    self.enter_wait();
                }
            }
        }
        tracing::debug!("Continuous sync: loop stopped (should_continue=false)");
        Ok(())
    }
}
