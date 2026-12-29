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
pub mod helpers;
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
    /// Discover objectives from this source, returning an object-safe boxed
    /// future (std-only, no async-trait crate). Providers that need to await
    /// async state (e.g. the world model) do so here instead of bridging
    /// with `Handle::block_on`, which panics inside a runtime context.
    fn discover(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<AgentGoal>> + Send + '_>>;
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

    /// Wire the shared research manager consulted when a provider detects a
    /// research-worthy condition (G6 / CoObOpLoop.md §11: RoBoT MAY create
    /// research objectives when specific conditions occur). Providers without
    /// research needs keep the default no-op; the default logs the injection
    /// so the call site stays observable.
    fn set_research_manager(
        &mut self,
        manager: Option<
            std::sync::Arc<
                std::sync::Mutex<crate::scheduler::cooboploop::research::ResearchManager>,
            >,
        >,
    ) {
        tracing::trace!(
            provider = self.name(),
            research_manager_shared = manager.is_some(),
            "Objective source research-manager injection"
        );
    }

    /// Inject the shared world model (CoObOpLoop.md §3.3 memory-inconsistency
    /// and §3.4 capability-gap detection). Providers that hold world-model state
    /// override this to retain the handle; the default logs the injection so the
    /// call site stays observable.
    fn set_world_model(
        &mut self,
        world_model: Option<std::sync::Arc<crate::knowledge::world_model::store::WorldModel>>,
    ) {
        tracing::trace!(
            provider = self.name(),
            world_model_shared = world_model.is_some(),
            "Objective source world-model injection"
        );
    }
}

/// Sample an example objective goal from the named source type.
///
/// G3b wiring: every source provider exposes `sample_goal`, but only the
/// Human variant had a live caller. This dispatcher gives all five providers'
/// `sample_goal` functions a real production path: the
/// `cooboploop_evaluate_goal` tool accepts an optional `source` parameter, and
/// when no `goal_id` is supplied the tool samples a representative goal from
/// the named source type and evaluates it. Source names are matched
/// case-insensitively; spaces and dashes normalize to underscores (the same
/// convention as `InspectionTarget::from_str`). Returns `None` for an unknown
/// source name so the caller reports the valid set instead of guessing.
pub fn sample_goal(source: &str, title: &str) -> Option<AgentGoal> {
    let normalized = source.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    match normalized.as_str() {
        "human" | "human_origin" | "humanorigin" => Some(HumanInputSource::sample_goal(
            HumanOrigin::UserRequest,
            title,
        )),
        "external" | "external_opportunity" | "externalopportunity" => Some(
            ExternalOpportunitySource::sample_goal(ExternalSource::FreelanceJob, title),
        ),
        "system" | "system_trigger" | "systemtrigger" => Some(SystemGeneratedSource::sample_goal(
            SystemTrigger::UnresolvedError,
            title,
        )),
        "learning" | "learning_target" | "learningtarget" => Some(
            LearningObjectiveSource::sample_goal(LearningTrigger::RepeatedFailure, title),
        ),
        "self_improvement" | "selfimprovement" | "improvement" | "improvement_target"
        | "improvementtarget" => Some(SelfImprovementSource::sample_goal(
            ImprovementTarget::ReasoningWorkflow,
            title,
        )),
        _ => None,
    }
}
