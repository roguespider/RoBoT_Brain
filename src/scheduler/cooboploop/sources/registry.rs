//! ObjectiveSourceRegistry — manages all objective source providers.

use super::{
    ExternalOpportunitySource, HumanInputSource, LearningObjectiveSource, ObjectiveSource,
    ObjectiveSourceProvider, SelfImprovementSource, SystemGeneratedSource,
};

use super::super::queue::AgentGoal;

/// Registry of all objective source providers.
pub struct ObjectiveSourceRegistry {
    providers: Vec<Box<dyn ObjectiveSourceProvider>>,
}

impl ObjectiveSourceRegistry {
    pub fn new() -> Self {
        Self {
            providers: Vec::new(),
        }
    }

    pub fn register(&mut self, provider: Box<dyn ObjectiveSourceProvider>) {
        self.providers.push(provider);
    }

    /// Wire source_type and name by using them in registry discovery.
    pub fn list_providers(&self) -> Vec<(String, ObjectiveSource)> {
        self.providers
            .iter()
            .map(|p| (p.name().to_string(), p.source_type()))
            .collect()
    }

    /// Total time budget for a discovery pass. External providers perform
    /// live HTTP fetches with retries; without a budget a single slow or
    /// unreachable source can stall a cognitive cycle (and the MCP server's
    /// sequential request loop) for far longer than clients will wait.
    const DISCOVERY_BUDGET_SECS: u64 = 12;

    pub async fn discover_all(&self) -> Vec<AgentGoal> {
        use std::time::Instant;

        let deadline = Instant::now() + std::time::Duration::from_secs(Self::DISCOVERY_BUDGET_SECS);
        let mut raw_objectives = Vec::new();
        for provider in &self.providers {
            if Instant::now() >= deadline {
                tracing::warn!(
                    provider = provider.name(),
                    budget_secs = Self::DISCOVERY_BUDGET_SECS,
                    "Discovery time budget exhausted; remaining providers skipped this pass"
                );
                break;
            }
            raw_objectives.extend(provider.discover().await);
        }
        // Deduplicate by title, keeping the highest priority version of each.
        // Per architecture: multiple sources may generate the same objective;
        // the deduplication keeps the single best candidate.
        let mut deduped: std::collections::HashMap<String, AgentGoal> =
            std::collections::HashMap::new();
        for goal in raw_objectives {
            let title = goal.title.clone();
            match deduped.get(&title) {
                Some(existing) if goal.priority <= existing.priority => {
                    // Existing goal has higher or equal priority; skip.
                    continue;
                }
                _ => {
                    // Either no existing entry or new goal has higher priority.
                    deduped.insert(title, goal);
                }
            }
        }
        deduped.into_values().collect()
    }

    /// Inject shared runtime references into every provider that supports them
    /// (Fix 18a: shared capability registry replaces the fresh-empty fallback;
    /// Fix 18i: the objective queue enables dependency/compatibility awareness).
    /// Providers without shared state keep the default no-op injection.
    pub fn inject_shared_refs(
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
        for provider in &mut self.providers {
            provider.inject_shared_refs(
                capability_registry.clone(),
                knowledge_store.clone(),
                objective_queue.clone(),
            );
        }
    }

    /// Wire the shared research manager into every provider that supports it
    /// (G6 / CoObOpLoop.md §11): the learning source uses it to raise a
    /// TechnologyInvestigation research objective when insufficient
    /// understanding is detected.
    pub fn set_research_manager(
        &mut self,
        manager: Option<
            std::sync::Arc<
                std::sync::Mutex<crate::scheduler::cooboploop::research::ResearchManager>,
            >,
        >,
    ) {
        for provider in &mut self.providers {
            provider.set_research_manager(manager.clone());
        }
    }

    /// Wire the shared world model into every provider that supports it
    /// (CoObOpLoop.md §3.3 memory-inconsistency detection and §3.4
    /// capability-gap detection). Providers without world-model state keep the
    /// default no-op injection.
    pub fn set_world_model(
        &mut self,
        world_model: Option<std::sync::Arc<crate::knowledge::world_model::store::WorldModel>>,
    ) {
        for provider in &mut self.providers {
            provider.set_world_model(world_model.clone());
        }
    }

    /// Initialize registry with all 5 standard sources (§A.8).
    /// Each provider is instantiated via its `new()` constructor.
    /// Shared references are attached afterwards via [`Self::inject_shared_refs`].
    pub fn init() -> Self {
        let mut reg = Self::new();
        reg.register(Box::new(HumanInputSource::new()));
        reg.register(Box::new(SystemGeneratedSource::new()));
        reg.register(Box::new(LearningObjectiveSource::new()));
        reg.register(Box::new(SelfImprovementSource::new()));
        reg.register(Box::new(ExternalOpportunitySource::new()));
        // Wire list_providers / source_type / name by calling list_providers
        let providers = reg.list_providers();
        if providers.is_empty() {
            tracing::warn!("provider registry empty after init");
        }
        reg
    }
}

impl Default for ObjectiveSourceRegistry {
    fn default() -> Self {
        Self::new()
    }
}
