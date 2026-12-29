// /src/CoObOpLoop/research.rs
// Research system for the CoObOpLoop system.
//
// Per CoObOpLoop.md §11: research SHALL be a first-class objective that
// produces persistent knowledge/experience via the ResearchPipeline.

use std::sync::{Arc, Mutex};

use crate::agent::decision::{CascadeDeps, ResearchCascade};
use crate::experience::hypothesis::HypothesisEngine;
use crate::experience::reflection::engine::ReflectionEngine;
use crate::experience::types::Experience;
use crate::knowledge::store::KnowledgeStore;
use crate::knowledge::types::{KnowledgeItem, KnowledgeSource, KnowledgeType};
use crate::knowledge::world_model::store::WorldModel;
use crate::memory::permanent::PermanentMemory;
use crate::planning::engine::types::Plan;
use crate::scheduler::cooboploop::capability::CapabilityRegistry;

/// Trigger for research (§11 / T8.1).
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Debug)]
pub enum ResearchTrigger {
    UnavailableInfo,
    HighUncertainty,
    CapabilityGap,
    TechnologyInvestigation,
    HardwareUpgrade,
    MultipleSolutions,
    PreviousFailure,
    ExternalOpportunityKnowledgeGap,
}

impl ResearchTrigger {
    /// All eight trigger variant names (§11 L433-442), in declaration order.
    pub const ALL_NAMES: [&'static str; 8] = [
        "UnavailableInfo",
        "HighUncertainty",
        "CapabilityGap",
        "TechnologyInvestigation",
        "HardwareUpgrade",
        "MultipleSolutions",
        "PreviousFailure",
        "ExternalOpportunityKnowledgeGap",
    ];

    /// Parse a trigger name into a variant. Matching is case-insensitive and
    /// ignores underscores, so "hardware_upgrade", "HardwareUpgrade" and
    /// "HARDWAREUPGRADE" all resolve to the same variant. Returns None for
    /// unknown names; the MCP cooboploop_create_research_objective tool uses
    /// this to validate its optional `trigger` parameter (G6 / §11).
    pub fn from_name(name: &str) -> Option<Self> {
        let normalized = name.to_lowercase().replace('_', "");
        match normalized.as_str() {
            "unavailableinfo" => Some(Self::UnavailableInfo),
            "highuncertainty" => Some(Self::HighUncertainty),
            "capabilitygap" => Some(Self::CapabilityGap),
            "technologyinvestigation" => Some(Self::TechnologyInvestigation),
            "hardwareupgrade" => Some(Self::HardwareUpgrade),
            "multiplesolutions" => Some(Self::MultipleSolutions),
            "previousfailure" => Some(Self::PreviousFailure),
            "externalopportunityknowledgegap" => Some(Self::ExternalOpportunityKnowledgeGap),
            _ => None,
        }
    }
}

/// Persistence target for research results (§11 / T8.3).
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, Debug)]
pub enum PersistenceTarget {
    KnowledgeBase,
    ExperienceLog,
    Both,
}

/// Research objective (§11 / T8.2).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct ResearchObjective {
    /// Unique identifier assigned when the objective is created.
    pub id: u64,
    pub topic: String,
    pub trigger: ResearchTrigger,
    pub persistence_target: PersistenceTarget,
    pub expected_knowledge: String,
    /// Confidence in the research outcome (0.0-1.0), set after research completes.
    pub confidence: f32,
}

/// Research manager.
pub struct ResearchManager {
    objectives: Vec<ResearchObjective>,
    next_id: u64,
    /// Memory repository for persisting research findings (§11 / T8.3).
    memory_repository: Option<Arc<dyn crate::memory::repository::MemoryRepository>>,
    /// Optional research pipeline for dispatching research (§11).
    research_pipeline: Option<Arc<crate::research::pipeline::ResearchPipeline>>,
    /// Tokio runtime handle for spawning async research tasks.
    tokio_handle: Option<tokio::runtime::Handle>,
    /// 9-tier confidence cascade dependencies (research_engine.md §2).
    knowledge_store: Option<Arc<KnowledgeStore>>,
    permanent_memory: Option<Arc<PermanentMemory>>,
    world_model: Option<Arc<WorldModel>>,
    hypothesis_engine: Option<Arc<HypothesisEngine>>,
    /// Reflection engine shared with the app (internally synchronized via
    /// Arc<RwLock<..>> state, so no external lock wrapper is needed).
    reflection_engine: Option<Arc<ReflectionEngine>>,
    /// Capability registry for tier 4 skills check.
    capability_registry: Option<Arc<Mutex<CapabilityRegistry>>>,
    current_plan: Option<Plan>,
    latest_experience: Option<Experience>,
}

impl ResearchManager {
    pub fn new() -> Self {
        Self {
            objectives: Vec::new(),
            next_id: 1,
            memory_repository: None,
            research_pipeline: None,
            tokio_handle: None,
            knowledge_store: None,
            permanent_memory: None,
            world_model: None,
            hypothesis_engine: None,
            reflection_engine: None,
            capability_registry: None,
            current_plan: None,
            latest_experience: None,
        }
    }

    /// Set the research pipeline for dispatching research (§11).
    pub fn set_research_pipeline(
        &mut self,
        pipeline: Arc<crate::research::pipeline::ResearchPipeline>,
    ) {
        self.research_pipeline = Some(pipeline);
    }

    /// Set the Tokio runtime handle for spawning async tasks.
    pub fn set_tokio_handle(&mut self, handle: tokio::runtime::Handle) {
        self.tokio_handle = Some(handle);
    }

    /// Get the Tokio runtime handle if available (Fix 15: for blocking skill execution).
    pub fn tokio_handle(&self) -> Option<tokio::runtime::Handle> {
        self.tokio_handle.clone()
    }

    /// Clone the research pipeline for dispatch.
    pub fn get_research_pipeline(
        &self,
    ) -> Option<Arc<crate::research::pipeline::ResearchPipeline>> {
        self.research_pipeline.clone()
    }

    /// Create a research objective, returns the assigned ID (§T8.4).
    /// Prevents duplicate research topics from being enqueued multiple times.
    pub fn create_objective(
        &mut self,
        topic: String,
        trigger: ResearchTrigger,
        persistence_target: PersistenceTarget,
        expected_knowledge: String,
    ) -> u64 {
        // Prevent duplicate research topics from being enqueued multiple times.
        if let Some(existing) = self.objectives.iter().find(|o| o.topic == topic) {
            return existing.id;
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.objectives.push(ResearchObjective {
            id,
            topic,
            trigger,
            persistence_target,
            expected_knowledge,
            confidence: 0.0, // Initial confidence before research
        });
        id
    }

    pub fn list(&self) -> &Vec<ResearchObjective> {
        &self.objectives
    }

    /// Number of pending research objectives (§10 / T-COO-08 research-wait
    /// input). `dispatch_next` removes each objective once it is dispatched
    /// (or resolved as already known), so the live store length is an honest
    /// pending count. Wired into `IdleState::high_value_research_pending` on
    /// every cognitive cycle so the Research activity category can fire.
    pub fn pending_objective_count(&self) -> usize {
        self.objectives.len()
    }

    /// Set the memory repository for research result persistence (§11 / T8.3).
    /// Persistence happens inside `record_research_experience`; the trait
    /// exposes only `store()`, so no read-side accessor exists (Fix 18:
    /// removed the unusable ref/clone plumbing that fed an unused parameter).
    pub fn set_memory_repository(
        &mut self,
        repo: Arc<dyn crate::memory::repository::MemoryRepository>,
    ) {
        self.memory_repository = Some(repo);
    }

    // --- 9-tier confidence cascade setters (research_engine.md §2) ---

    pub fn set_knowledge_store(&mut self, store: Arc<KnowledgeStore>) {
        self.knowledge_store = Some(store);
    }

    pub fn set_permanent_memory(&mut self, memory: Arc<PermanentMemory>) {
        self.permanent_memory = Some(memory);
    }

    pub fn set_world_model(&mut self, model: Arc<WorldModel>) {
        self.world_model = Some(model);
    }

    pub fn set_hypothesis_engine(&mut self, engine: Arc<HypothesisEngine>) {
        self.hypothesis_engine = Some(engine);
    }

    pub fn set_reflection_engine(&mut self, engine: Arc<ReflectionEngine>) {
        self.reflection_engine = Some(engine);
    }

    /// Set capability registry for tier 4 skills check (§2 / Tier 4).
    pub fn set_capability_registry(&mut self, registry: Arc<Mutex<CapabilityRegistry>>) {
        self.capability_registry = Some(registry);
    }

    pub fn set_current_plan(&mut self, plan: Option<Plan>) {
        self.current_plan = plan;
    }

    pub fn set_latest_experience(&mut self, experience: Option<Experience>) {
        self.latest_experience = experience;
    }

    /// Dispatch the next pending research objective (§11 / Architecture).
    /// Checks the 9-tier confidence cascade before dispatching to the
    /// ResearchPipeline. If any tier 1-8 can answer the query, research is
    /// skipped. Research is the last resort (tier 9).
    pub fn dispatch_next(&mut self) -> Result<String, String> {
        // Get the first pending objective
        let objective = self
            .objectives
            .first()
            .cloned()
            .ok_or_else(|| "No pending research objectives".to_string())?;

        // Check if the topic is already known (knowledge-store backed search).
        let already_known = self.check_already_known(&objective.topic);
        if already_known {
            tracing::debug!(
                "Research topic already known, removing objective: {}",
                objective.topic
            );
            self.objectives.remove(0);
            return Ok("already_known".to_string());
        }

        // Record a research experience to investigate.
        let experience_id = self.record_research_experience(&objective)?;
        self.objectives.remove(0);

        // Dispatch to the ResearchPipeline if available (§11).
        // The 9-tier cascade check runs inside the async task before the
        // pipeline is invoked. If any tier 1-8 can answer the query, research
        // is skipped and the pipeline is not called.
        // Wired read path: get_research_pipeline is the accessor for the
        // dispatch pipeline (its documented purpose: "clone the research
        // pipeline for dispatch").
        let pipeline = self.get_research_pipeline();
        if let (Some(pipeline), Some(handle)) = (pipeline, &self.tokio_handle) {
            let pipeline_clone = pipeline.clone();
            let topic_clone = objective.topic.clone();
            let knowledge_store = self.knowledge_store.clone();
            let permanent_memory = self.permanent_memory.clone();
            let world_model = self.world_model.clone();
            let hypothesis_engine = self.hypothesis_engine.clone();
            let reflection_engine = self.reflection_engine.clone();
            let capability_registry = self.capability_registry.clone();
            let current_plan = self.current_plan.clone();
            let latest_experience = self.latest_experience.clone();
            let persistence_target = objective.persistence_target.clone();
            let memory_repository = self.memory_repository.clone();

            handle.spawn(async move {
                // 9-tier confidence cascade gate (research_engine.md §2).
                // Research only fires when all tiers 1-8 fail.
                // Tier 4 (Skills) checks the capability registry when configured.
                let should_research = match (
                    knowledge_store.as_deref(),
                    latest_experience.as_ref(),
                    reflection_engine.as_deref(),
                    capability_registry.as_deref(),
                    permanent_memory.as_deref(),
                    world_model.as_deref(),
                    hypothesis_engine.as_deref(),
                ) {
                    (
                        Some(ks),
                        Some(le),
                        Some(re),
                        Some(cr),
                        Some(pm),
                        Some(wm),
                        Some(he),
                    ) => {
                        let deps = CascadeDeps {
                            capability_registry: Some(cr),
                            knowledge_store: ks,
                            latest_experience: Some(le),
                            reflection_engine: re,
                            current_plan: &current_plan,
                            permanent_memory: pm,
                            world_model: wm,
                            hypothesis_engine: he,
                        };
                        ResearchCascade::should_research(&topic_clone, &deps)
                        .await
                    }
                    _ => {
                        tracing::warn!(
                            "Cascade dependencies not fully configured, allowing research as fallback"
                        );
                        true
                    }
                };

                if !should_research {
                    tracing::debug!(
                        "Cascade skipped research for topic: {}",
                        topic_clone
                    );
                    return;
                }

                tracing::info!(topic = %topic_clone, "Dispatching research via ResearchPipeline");
                match pipeline_clone
                    .run_pipeline(&topic_clone, crate::research::pipeline::Mode::Auto)
                    .await
                {
                    Ok(result) => {
                        tracing::info!(
                            research_topic = %topic_clone,
                            sources = result.sources.len(),
                            findings = result.findings.len(),
                            "Research completed successfully"
                        );
                        // Persist findings per the objective's persistence
                        // target (§11 / T8.3) instead of dropping them.
                        Self::persist_research_findings(
                            &topic_clone,
                            &result,
                            persistence_target,
                            knowledge_store.as_deref(),
                            memory_repository.as_ref(),
                        );
                    }
                    Err(e) => {
                        tracing::warn!(
                            research_topic = %topic_clone,
                            error = %e,
                            "Research pipeline returned error"
                        );
                    }
                }
            });
        }

        Ok(experience_id)
    }

    /// Check if a research topic is already known in the knowledge base.
    ///
    /// Uses the KnowledgeStore search to determine if sufficient knowledge
    /// already exists about the topic (Fix 9: real implementation, not stub).
    fn check_already_known(&self, topic: &str) -> bool {
        // Check the knowledge store for existing knowledge about this topic.
        if let Some(ref kstore) = self.knowledge_store {
            let results = kstore.search(topic);
            // If we have at least one high-confidence knowledge item about the topic,
            // consider it already known and skip redundant research.
            let has_significant_knowledge =
                results.iter().any(|item| item.confidence.overall() >= 0.7);
            if has_significant_knowledge {
                tracing::debug!(
                    "Research topic '{}' already covered by {} knowledge items (skipping)",
                    topic,
                    results.len()
                );
                return true;
            }
        }
        false
    }

    /// Persist research findings according to the objective's persistence
    /// target (§11 / T8.3): KnowledgeBase routes findings into the shared
    /// knowledge store, ExperienceLog routes a summary into the memory
    /// repository, and Both routes to both sinks.
    fn persist_research_findings(
        topic: &str,
        result: &crate::research::ResearchResult,
        target: PersistenceTarget,
        knowledge_store: Option<&KnowledgeStore>,
        memory_repository: Option<&Arc<dyn crate::memory::repository::MemoryRepository>>,
    ) {
        let persist_knowledge = matches!(
            target,
            PersistenceTarget::KnowledgeBase | PersistenceTarget::Both
        );
        let persist_experience = matches!(
            target,
            PersistenceTarget::ExperienceLog | PersistenceTarget::Both
        );
        if persist_knowledge {
            match knowledge_store {
                Some(store) => {
                    for finding in &result.findings {
                        let item = KnowledgeItem::new(
                            uuid::Uuid::new_v4().to_string(),
                            KnowledgeType::Fact,
                            finding.statement.clone(),
                            finding.confidence,
                            KnowledgeSource::External(format!("research:{topic}")),
                            vec!["research".to_string(), topic.to_string()],
                        );
                        store.add(item);
                    }
                    tracing::debug!(
                        research_topic = %topic,
                        stored = result.findings.len(),
                        "Research findings persisted to knowledge store"
                    );
                }
                None => {
                    tracing::warn!(
                        research_topic = %topic,
                        findings = result.findings.len(),
                        "No knowledge store configured; knowledge persistence skipped"
                    );
                }
            }
        }
        if persist_experience {
            match memory_repository {
                Some(repo) => {
                    use crate::memory::types::{MemoryItem, MemoryLayer, MemoryType};
                    let statements: Vec<&str> = result
                        .findings
                        .iter()
                        .map(|finding| finding.statement.as_str())
                        .collect();
                    let content = format!(
                        "Research completed — topic: {}\nFindings ({}):\n{}",
                        topic,
                        result.findings.len(),
                        statements.join("\n- ")
                    );
                    let mut item = MemoryItem::new(
                        MemoryLayer::Working,
                        MemoryType::Experience,
                        content,
                        format!("cooboploop_research_{topic}"),
                    );
                    item.importance = 0.7;
                    item.add_tag("research");
                    item.add_tag(topic);
                    if let Err(e) = repo.store(&item) {
                        tracing::warn!("Failed to persist research findings to memory: {e}");
                    } else {
                        tracing::debug!(
                            research_topic = %topic,
                            "Research findings persisted to memory repository"
                        );
                    }
                }
                None => {
                    tracing::warn!(
                        research_topic = %topic,
                        "No memory repository configured; experience persistence skipped"
                    );
                }
            }
        }
    }

    /// Record a research experience for the given objective.
    /// Persists to memory repository when configured, returning a durable ID.
    fn record_research_experience(&self, objective: &ResearchObjective) -> Result<String, String> {
        let experience_uuid = uuid::Uuid::new_v4();
        let experience_id = format!("research_{:?}_{experience_uuid}", objective.trigger);

        // Persist to memory repository when configured (§11 / T8.3).
        if let Some(ref repo) = self.memory_repository {
            use crate::memory::types::{MemoryItem, MemoryLayer, MemoryType};
            let content = format!(
                "Research objective — topic: {}\nTrigger: {:?}\nExpected knowledge: {}",
                objective.topic, objective.trigger, objective.expected_knowledge
            );
            let mut item = MemoryItem::new(
                MemoryLayer::Working,
                MemoryType::Experience,
                content,
                format!("cooboploop_research_{:?}", objective.trigger),
            );
            item.id = experience_uuid;
            item.importance = 0.7;
            item.add_tag("research");
            item.add_tag(&objective.topic);
            if let Err(e) = repo.store(&item) {
                tracing::warn!("Failed to persist research experience: {e}");
            }
        }

        tracing::info!(
            "Recorded research experience: {} — topic: {} (target: {:?})",
            experience_id,
            objective.topic,
            objective.persistence_target
        );
        Ok(experience_id)
    }
}

impl Default for ResearchManager {
    fn default() -> Self {
        Self::new()
    }
}
