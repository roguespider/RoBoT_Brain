//! Research dispatch glue — research dispatch and research-manager wiring.
//!
//! Split out of the original `loop_runner.rs` (LARGE_FILE_REFACTOR.md):
//! the `dispatch_next` pump plus the memory-repository, pipeline, and Tokio
//! handle injection into the shared ResearchManager (Section 11 / T8.1-T8.4).

use crate::scheduler::cooboploop::loop_runner_engine::LoopRunner;
use std::sync::Arc;

impl LoopRunner {
    /// Wire the memory repository into the research manager (Section 11 / T8.3).
    pub fn set_memory_repository_for_research(
        &mut self,
        repo: Arc<dyn crate::memory::repository::MemoryRepository>,
    ) {
        let mut manager = self
            .research_manager
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        manager.set_memory_repository(repo);
    }

    /// Wire the research pipeline for dispatching (§11).
    pub fn set_research_pipeline(
        &mut self,
        pipeline: Arc<crate::research::pipeline::ResearchPipeline>,
    ) {
        let mut manager = self
            .research_manager
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        manager.set_research_pipeline(pipeline);
    }

    /// Set the Tokio handle for spawning async research tasks.
    pub fn set_tokio_handle(&mut self, handle: tokio::runtime::Handle) {
        let mut manager = self
            .research_manager
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        manager.set_tokio_handle(handle);
    }

    /// Dispatch the next pending research objective (Section 11 / T8.1-T8.4).
    /// Per CoObOpLoop.md §11: research SHALL be first-class objective;
    /// SHALL produce persistent knowledge/experience.
    /// Returns the experience ID if dispatched, or an error if no objectives exist.
    pub fn dispatch_research(&mut self) -> Result<String, String> {
        let mut manager = self
            .research_manager
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        manager.dispatch_next()
    }
}
