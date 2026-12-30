//! Cognitive Pipeline - Per Architecture Chapter 3.4 Request Lifecycle
//!
//! Connects all cognitive stages using the canonical
//! [`crate::execution::pipeline::LifecycleStep`] enum: Observation →
//! ContextConstruction → MemoryRetrieval → ExperienceRetrieval → Planning →
//! Reasoning → SkillSelection → Execution → Reflection → Learning, with real
//! database interactions.

mod pipeline_impl;
pub use pipeline_impl::*;
