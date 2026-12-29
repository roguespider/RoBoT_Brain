//! Research dispatch — wires research dispatch into the cycle.
//!
//! Split out of the original `cognitive_cycle.rs` (LARGE_FILE_REFACTOR.md):
//! the research dispatch stage that hands pending research objectives to the
//! ResearchManager each cycle.

use crate::scheduler::cooboploop::loop_runner_engine::LoopRunner;

impl LoopRunner {
    /// Wire research dispatch into the cycle (Section 11 / Section 20).
    pub(crate) fn wire_research_dispatch(&mut self) {
        if let Ok(mut research_guard) = self.research_manager.lock() {
            match research_guard.dispatch_next() {
                Ok(id) => tracing::debug!("Research dispatched: {id}"),
                Err(e) => tracing::debug!("Research dispatch: {e}"),
            }
        }
    }
}
