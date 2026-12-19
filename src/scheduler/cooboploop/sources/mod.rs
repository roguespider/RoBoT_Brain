//! Objective source providers for the CoObOpLoop system.
//!
//! Per CoObOpLoop.md §3: objectives originate from multiple sources (Human, External,
//! System, Learning, Self-Improvement). This module defines the type enums and
//! provider implementations.
//!
//! # Module structure
//!
//! - `types` — Objective source type definitions (HumanOrigin, ExternalSource, etc.)
//! - `registry` — ObjectiveSourceRegistry implementation
//! - `human` — HumanInputSource struct and impl
//! - `system` — SystemGeneratedSource struct and impl
//! - `learning` — LearningObjectiveSource struct and impl
//! - `self_improvement` — SelfImprovementSource struct and impl
//! - `external` — ExternalOpportunitySource struct and impl

pub mod types;

pub use types::{
    ExternalSource, HumanOrigin, ImprovementTarget, LearningTrigger, ObjectiveSource, SystemTrigger,
};

mod external;
mod helpers;
mod human;
mod learning;
mod registry;
mod self_improvement;
mod system;

pub use external::ExternalOpportunitySource;
pub use human::HumanInputSource;
pub use learning::LearningObjectiveSource;
pub use registry::ObjectiveSourceRegistry;
pub use self_improvement::SelfImprovementSource;
pub use system::SystemGeneratedSource;

use super::queue::AgentGoal;

/// Trait for objective source providers.
pub trait ObjectiveSourceProvider: Send + Sync {
    fn source_type(&self) -> ObjectiveSource;
    fn discover(&self) -> Vec<AgentGoal>;
    fn name(&self) -> &str;

    /// Inject shared runtime references (Fix 18a / Fix 18i): the shared
    /// capability registry, the app knowledge store, and the objective queue.
    /// Providers that hold shared state override this to retain the handles;
    /// the default logs the injection so the call site stays observable.
    fn inject_shared_refs(
        &mut self,
        capability_registry: Option<
            std::sync::Arc<
                std::sync::Mutex<crate::scheduler::cooboploop::capability::CapabilityRegistry>,
            >,
        >,
        knowledge_store: Option<std::sync::Arc<crate::knowledge::store::KnowledgeStore>>,
        objective_queue: Option<
            std::sync::Arc<std::sync::Mutex<crate::scheduler::cooboploop::queue::ObjectiveQueue>>,
        >,
    ) {
        tracing::trace!(
            provider = self.name(),
            capability_registry_shared = capability_registry.is_some(),
            knowledge_store_shared = knowledge_store.is_some(),
            objective_queue_shared = objective_queue.is_some(),
            "Objective source shared-reference injection"
        );
    }
}
