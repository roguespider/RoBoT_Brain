//! Cognitive cycle — the single-cycle execution logic.
//!
//! Extracted from loop_runner.rs to reduce file size. Contains `run_cycle()`
//! which orchestrates the full CoObOpLoop cognitive pipeline:
//! observe -> collect objectives -> evaluate -> select -> plan -> execute ->
//! verify -> record experience -> update knowledge -> reflect -> evaluate state
//! -> generate new objectives.
//!
//! Split into focused submodules by responsibility (LARGE_FILE_REFACTOR.md):
//! - `orchestration`: `run_cycle()` cycle orchestration
//! - `idle_evaluation`: idle state evaluation glue
//! - `experience_glue`: learning pipeline / experience feedback wiring
//! - `post_task_evaluation`: post-task evaluation glue
//! - `hardware`: hardware-adaptive capability assessment
//! - `inspection`: software inspection scanning
//! - `research`: research dispatch

pub mod experience_glue;
pub mod hardware;
pub mod idle_evaluation;
pub mod inspection;
pub mod orchestration;
pub mod post_task_evaluation;
pub mod research;
