//! Loop-state readouts, queue accessors, and strategy queries.
//!
//! Split out of the original `loop_runner.rs` (LARGE_FILE_REFACTOR.md):
//! the misc counters and state accessors (stage, cycle budget, learning
//! events, mission, selected goal, plan, post-task evaluation), the
//! objective-queue guard/return helpers, and the strategy-tracker queries.

use crate::api::bridge::app::agent::AutonomousAgentManager;
use crate::knowledge::store::KnowledgeStore;
use crate::planning::engine::types::Plan;
use crate::scheduler::cooboploop::loop_runner_engine::LoopRunner;
use crate::scheduler::cooboploop::loop_runner_engine::enums::{CognitiveCycleStage, LoopStage};
use crate::scheduler::cooboploop::post_task::PostTaskEvaluation;
use crate::scheduler::cooboploop::queue;
use crate::scheduler::cooboploop::queue::AgentGoal;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

impl LoopRunner {
    /// Get a handle to the shared knowledge store (Section 15).
    ///
    /// The store is shared with the MCP handler (single source of truth),
    /// so a clone of the handle is returned to keep the call site borrow-free.
    pub fn knowledge_store(&self) -> Arc<KnowledgeStore> {
        Arc::clone(&self.knowledge_store)
    }

    /// Get strategy refinements from learning feedback (Section 15).
    /// Returns (reinforced, avoided) pairs for backward compatibility.
    pub fn get_strategy_refinements(&self) -> (Vec<String>, Vec<String>) {
        if let Ok(tracker) = self.strategy_tracker.lock() {
            (
                tracker.reinforced_strategies(),
                tracker.avoided_strategies(),
            )
        } else {
            (Vec::new(), Vec::new())
        }
    }

    /// Get strategy recommendations based on a goal/context description.
    ///
    /// Uses the strategy tracker to match the context against known strategies
    /// and returns recommendations sorted by relevance and success rate.
    pub fn get_strategy_recommendations(&self, context: &str) -> Vec<String> {
        if let Ok(tracker) = self.strategy_tracker.lock() {
            tracker.get_strategy_recommendations(context)
        } else {
            Vec::new()
        }
    }

    /// Get top recommended strategies by success rate.
    ///
    /// Returns the best strategies from both reinforced and avoided maps,
    /// sorted by success_rate descending.
    pub fn get_recommended_strategies(&self, limit: usize) -> Vec<String> {
        if let Ok(tracker) = self.strategy_tracker.lock() {
            tracker
                .get_recommended_strategies(limit)
                .into_iter()
                .map(|e| e.strategy.clone())
                .collect()
        } else {
            Vec::new()
        }
    }

    /// Acquire a short-lived guard on the shared objective queue.
    ///
    /// This is the single lock point for every objective-queue access. The
    /// guard must never be held across an `.await` point; keep it in the
    /// tightest possible scope (typically a single statement).
    pub fn queue_guard(&self) -> std::sync::MutexGuard<'_, queue::ObjectiveQueue> {
        match self.objective_queue.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Return objectives back to the queue (Section 4 / T-COO-31).
    pub fn return_to_queue(&mut self, goals: &[AgentGoal]) -> u32 {
        let mut count = 0;
        for goal in goals {
            if self
                .queue_guard()
                .transition(&goal.id, queue::GoalStatus::Discovered)
                .is_ok()
            {
                count += 1;
            }
        }
        count
    }

    pub fn current_stage(&self) -> &LoopStage {
        &self.current_stage
    }

    pub fn current_cognitive_stage(&self) -> CognitiveCycleStage {
        self.current_stage.cognitive_cycle_stage()
    }

    pub fn set_max_cycles(&mut self, v: u32) {
        self.max_cycles.store(v, Ordering::SeqCst);
    }

    pub fn cycle_count(&self) -> u32 {
        self.cycle_count
    }

    pub fn max_cycles(&self) -> u32 {
        self.max_cycles.load(Ordering::SeqCst)
    }

    pub fn cycle_summary(&self) -> String {
        format!("cycles={}/{}", self.cycle_count, self.max_cycles())
    }

    pub fn learning_events(&self) -> &[String] {
        self.event_tracer.events()
    }

    pub fn is_autonomous(&self) -> bool {
        self.autonomous_operation_enabled.load(Ordering::SeqCst)
    }

    /// Get the autonomous agent manager for registering/managing agents (Section 3.8).
    pub fn autonomous_agent_manager(&self) -> &Arc<Mutex<AutonomousAgentManager>> {
        &self.autonomous_agent_manager
    }

    pub fn mission(&self) -> String {
        match self.mission.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    pub fn selected_goal(&self) -> Option<&AgentGoal> {
        self.selected_goal.as_ref()
    }

    /// Check whether all capabilities required by a goal are at sufficient level.
    ///
    /// Used by the execution stage as a fallback when no SkillExecutor is wired
    /// (Fix 15). Returns true when every required capability has level >= 0.5.
    pub fn all_caps_sufficient(&self, goal: &AgentGoal) -> bool {
        goal.required_capabilities.iter().all(|cap_id_str| {
            let cap_id =
                crate::scheduler::cooboploop::capability::CapabilityId::from_string(cap_id_str);
            self.capability_registry
                .lock()
                .ok()
                .and_then(|g| g.get(&cap_id))
                .is_some_and(|a| a.level >= 0.5)
        })
    }

    pub fn current_plan(&self) -> Option<&Plan> {
        self.current_plan.as_ref()
    }

    pub fn post_task_evaluation(&self) -> &PostTaskEvaluation {
        &self.post_task_evaluation
    }
}
