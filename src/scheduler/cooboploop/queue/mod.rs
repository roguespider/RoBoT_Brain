//! Objective queue — durable goal queue management for the CoObOpLoop
//! system (§4 — survives cycles).
//!
//! Split into focused submodules by responsibility (LARGE_FILE_REFACTOR.md),
//! following the `cognitive_cycle/` and `loop_runner/` directory-module
//! convention:
//! - `types`: `GoalStatus` / `AgentGoal` / `ExecutionRecord` /
//!   `ObjectiveQueue` struct and enum definitions
//! - `state_machine`: the A.1 status transition table plus the
//!   transition-driving methods (`transition`,
//!   `propagate_cancellation`, `activate_for_execution`)
//! - `persistence`: SQLite-backed lifecycle (`new`, `open`, `enqueue`,
//!   `enqueue_many`, `get`, `update`, `purge_terminal`, `remove_goal`,
//!   `reload`)
//! - `access`: read-only accessors (`iter`, `len`, `is_empty`)
//!
//! All public types are re-exported here so every existing import path
//! (`crate::scheduler::cooboploop::queue::AgentGoal` and friends) keeps
//! resolving unchanged.

pub mod access;
pub mod persistence;
pub mod state_machine;
pub mod types;

pub use types::{AgentGoal, ExecutionRecord, GoalStatus, ObjectiveQueue};

// Background worker types (Architecture Chapter 23) live in
// `crate::scheduler::{WorkerType, WorkerTask, WorkerPriority,
// WorkerSupervisor, schedule_task}` — the live worker subsystem
// (src/workers/) uses those types. The duplicate TaskQueue/WorkerType
// copies formerly kept here had zero callers (grep-verified) and are
// removed to eliminate the duplication.
