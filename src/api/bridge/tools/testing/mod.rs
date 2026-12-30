//! Testing & Validation MCP tool group (Architecture Chapter 30).
//!
//! Exposes the completed Chapter 30 validation subsystem
//! (`crate::testing`) as nine MCP tools:
//!
//! - validation suite runs (cognitive, failure, security, continuous,
//!   architecture, or all five aggregated)
//! - benchmark runs (memory, reasoning, tool, learning)
//! - performance measurements (latency, throughput, database)
//! - test history, benchmark history, and failure listings
//! - regression detection between test runs
//! - deterministic replay of cognitive traces
//! - architecture validation against the live schema
//!
//! `definitions` holds the MCP tool schemas; `execute` holds the real
//! execution logic that drives `crate::testing` against the live
//! database.

pub mod definitions;
pub mod execute;
