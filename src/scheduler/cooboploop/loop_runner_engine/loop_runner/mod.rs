//! LoopRunner — Main loop controller (Architecture Chapter 23).
//!
//! Autonomous operation is fully wired: objective generation, opportunity discovery,
//! prioritization, capability development, testing, optimization, hardware adaptation,
//! software maintenance, improvement proposal, and verification are all operational.
//!
//! The cognitive cycle and strategic learning logic have been extracted into
//! sibling modules: `cognitive_cycle` and `strategic`.
//!
//! Split into focused submodules by responsibility (LARGE_FILE_REFACTOR.md),
//! following the `cognitive_cycle/` directory-module convention:
//! - `types`: `LoopRunner` / `CycleObservation` struct definitions
//! - `construction`: `LoopRunner::new()` wiring (registries, managers,
//!   policy registry, process-wide control-plane cells)
//! - `injection`: shared-reference installers (`set_*` / `inject_*`),
//!   including runtime-adapter injection and human-handler/audit wiring
//! - `continuous_loop`: loop control surface (`start` / `stop` /
//!   `should_continue` / heartbeat pacing) and `run_continuous_sync`
//! - `idle_reevaluation`: Wait-phase entry and periodic idle reevaluation
//! - `research_glue`: research dispatch and research-manager wiring
//! - `counters`: loop-state readouts, queue accessors, strategy queries
//!
//! `LoopRunner` and `CycleObservation` are re-exported here so every
//! existing import path keeps working: inherent methods live with their
//! type, and the re-exported structs keep the `loop_runner_engine`
//! glob re-export (`pub use loop_runner::*`) resolving unchanged.

pub mod construction;
pub mod continuous_loop;
pub mod counters;
pub mod idle_reevaluation;
pub mod injection;
pub mod research_glue;
pub mod types;

pub use types::{CycleObservation, LoopRunner};
