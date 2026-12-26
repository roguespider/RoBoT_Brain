//! Loop Runner — Main loop controller (Architecture Chapter 23).
//!
//! This module is split into submodules for maintainability:
//! - `loop_runner`: Core LoopRunner struct and lifecycle methods
//! - `control_plane`: Process-wide control-plane cells shared by every
//!   LoopRunner instance (Fix 18b)
//! - `cognitive_cycle`: Single cognitive cycle execution (run_cycle)
//! - `strategic`: Strategic learning engine wiring
//! - `objectives`: Objective collection, evaluation, selection, and generation
//! - `planning`: Plan generation
//! - `execution`: Objective execution
//! - `verification`: Outcome verification
//! - `experience`: Experience recording and knowledge updates
//! - `reflection`: Post-cycle reflection
//! - `state_evaluation`: Current state evaluation
//! - `strategy_tracker`: Strategy classification/tracking (CoObOpLoop.md §15)

pub mod cognitive_cycle;
pub mod config;
pub mod control_plane;
pub mod enums;
pub mod execution;
pub mod experience;
pub mod loop_runner;
pub mod objectives;
pub mod planning;
pub mod reflection;
pub mod state_evaluation;
pub mod strategic;
pub mod strategy_tracker;
pub mod verification;

/// Re-export public types and APIs from loop_runner module
pub use control_plane::*;
pub use enums::*;
pub use loop_runner::*;
pub use strategy_tracker::{StrategyCategory, StrategyEntry, StrategyTracker};
