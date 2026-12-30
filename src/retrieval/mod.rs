//! Retrieval Pipeline — Per Architecture Chapter 16.
//!
//! The Retrieval Pipeline finds, ranks, and delivers relevant information
//! for the current reasoning cycle. It acts as the bridge between
//! Memory Hierarchy, Context Lifecycle, Planning Engine, Learning Engine,
//! Experience Engine, and Tool Engine.
//!
//! Module layout: `request.rs` holds the stage enum and request/candidate/
//! result contracts; `pipeline.rs` holds the pipeline implementation and
//! the source-based hybrid retrieval entry point.

mod types;
pub use types::RetrievalSource;

pub mod expansion;
pub mod pipeline;
pub mod request;

// Re-export public types from submodules for backward compatibility.
pub use pipeline::{RetrievalPipeline, hybrid_retrieve_with_sources};
pub use request::{
    RetrievalCandidate, RetrievalPipelineResult, RetrievalQuery, RetrievalRequest, RetrievalResult,
    RetrievalStage,
};
