//! Process-wide control-plane cells for the CoObOpLoop (Fix 18b).
//!
//! The background loop task runs with the LoopRunner value extracted from
//! the handler's `Arc<Mutex<LoopRunner>>` (via `std::mem::take` in
//! `CooboploopToolsHandler::new`), so MCP control tools that lock the mutex
//! observe a placeholder instance while the live loop owns the extracted one.
//! These process-wide cells make the control-plane fields (stop flag,
//! mission, autonomous flag, heartbeat, reevaluation interval, research
//! manager) ONE storage shared by every LoopRunner instance: MCP mutations
//! reach the live loop instead of being swallowed by the placeholder. There
//! is one control plane per process.

use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex, OnceLock};

use super::super::research::ResearchManager;
use super::config::LoopRunnerConfig;
use super::loop_runner::LoopRunner;
use crate::scheduler::cooboploop::queue::ObjectiveQueue;

/// Process-wide stop flag for the autonomous CoObOpLoop background task.
///
/// This shared flag lets `cooboploop_stop_loop` and deployment graceful
/// shutdown halt the loop without holding the runner's mutex.
pub fn loop_stop_flag() -> &'static Arc<AtomicBool> {
    static FLAG: OnceLock<Arc<AtomicBool>> = OnceLock::new();
    FLAG.get_or_init(|| Arc::new(AtomicBool::new(false)))
}

/// Process-wide shared mission cell (Fix 18b): MCP set_mission reaches
/// the live loop through this cell.
pub fn shared_mission() -> Arc<Mutex<String>> {
    static CELL: OnceLock<Arc<Mutex<String>>> = OnceLock::new();
    Arc::clone(CELL.get_or_init(|| Arc::new(Mutex::new(String::new()))))
}

/// Process-wide shared autonomous-operation flag (Fix 18b): MCP
/// set_autonomous_mode reaches the live loop through this cell.
pub fn shared_autonomous_operation_enabled() -> Arc<AtomicBool> {
    static CELL: OnceLock<Arc<AtomicBool>> = OnceLock::new();
    Arc::clone(CELL.get_or_init(|| Arc::new(AtomicBool::new(true))))
}

/// Process-wide shared heartbeat interval cell (Fix 18b).
pub fn shared_heartbeat_secs() -> Arc<AtomicU64> {
    static CELL: OnceLock<Arc<AtomicU64>> = OnceLock::new();
    Arc::clone(CELL.get_or_init(|| Arc::new(AtomicU64::new(0))))
}

/// Process-wide shared idle reevaluation interval cell (Fix 18b): MCP
/// configure_idle_reevaluation_interval reaches the live loop through this
/// cell.
pub fn shared_reevaluation_interval_secs() -> Arc<AtomicU64> {
    static CELL: OnceLock<Arc<AtomicU64>> = OnceLock::new();
    Arc::clone(CELL.get_or_init(|| Arc::new(AtomicU64::new(60))))
}

/// Process-wide shared research-manager cell (Fix F1): ONE
/// `Arc<Mutex<ResearchManager>>` per process, cloned into every field that
/// holds a manager — LoopRunner's runner-side field, the MCP handler's
/// research_manager field, the self-improvement pipeline, the strategy
/// tracker, and the objective-source registry. Every producer (self-improvement
/// PreviousFailure objectives, opportunity-intake
/// ExternalOpportunityKnowledgeGap objectives, MCP-created objectives,
/// strategy-tracker MultipleSolutions detection) therefore writes to the
/// single instance the cognitive cycle drains via `dispatch_next`. This
/// replaces the former handler-side duplicate manager, which nothing ever
/// drained, so its objectives accumulated undrained. The cell is created on
/// first access — inside `CooboploopToolsHandler::new` (the first
/// `LoopRunner::new` call) — and stays ONE instance even when
/// `std::mem::take` leaves a default-constructed placeholder runner behind,
/// because that placeholder's `LoopRunner::default()` reads the same cell.
pub fn shared_research_manager() -> Arc<Mutex<ResearchManager>> {
    static CELL: OnceLock<Arc<Mutex<ResearchManager>>> = OnceLock::new();
    Arc::clone(CELL.get_or_init(|| Arc::new(Mutex::new(ResearchManager::new()))))
}

/// Process-wide shared objective-queue cell: ONE `Arc<Mutex<ObjectiveQueue>>`
/// per process, cloned into every LoopRunner instance (the live background
/// loop runner AND the std::mem::take placeholder) and into the MCP handler's
/// queue field, so MCP control tools (run_single_cycle, step_loop, get_goal)
/// observe and mutate the SAME queue the autonomous loop drains.
pub fn shared_objective_queue() -> Arc<Mutex<ObjectiveQueue>> {
    static CELL: OnceLock<Arc<Mutex<ObjectiveQueue>>> = OnceLock::new();
    Arc::clone(CELL.get_or_init(|| Arc::new(Mutex::new(ObjectiveQueue::new()))))
}

/// Apply process-level loop configuration exactly once (Fix 18b).
///
/// `LoopRunnerConfig` is a process-level concern: the FIRST LoopRunner
/// construction applies it to the shared control-plane cells. Later
/// constructions — notably the throwaway placeholder that `std::mem::take`
/// leaves in the handler's mutex on every loop spawn — must NOT re-apply
/// config defaults over control-plane state (mission, autonomous flag,
/// intervals) that MCP tools may have mutated since startup.
pub fn apply_process_config_once(config: &LoopRunnerConfig, runner: &mut LoopRunner) {
    static APPLIED: OnceLock<()> = OnceLock::new();
    if APPLIED.set(()).is_ok() {
        config.apply_to(runner);
    }
}
