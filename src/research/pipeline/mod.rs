//! Research pipeline orchestration (research_engine.md R5).
//!
//! Orchestrates: search -> failover -> rank -> cap -> extract -> compare -> evidence.
//!
//! Every stage is bounded (Rule 2 context protection, Rule 5 timeouts) and every
//! failure is reported as a structured `ResearchError` rather than as an empty
//! success (Rule 6). The output is an evidence packet the LLM reasons over; raw
//! provider content never crosses this boundary (Rule 9).
//!
//! The module is split by responsibility:
//! - `mode`: the `Mode` enum, stage budget and source cap, Auto-mode heuristic
//! - `engine`: `ResearchPipeline` orchestration (provider chain, failover, stages)
//! - `ranking`: relevance ordering and Jina embedding rerank
//! - `analysis`: confidence scoring, contradiction detection, outcome derivation
//! - `enrichment`: content-retrieval stage that replaces provider snippets

mod analysis;
mod engine;
mod enrichment;
mod mode;
mod ranking;

pub use analysis::{confidence_for_packet, detect_contradictions_for_packet};
pub use engine::ResearchPipeline;
pub use mode::Mode;
