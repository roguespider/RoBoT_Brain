//! Shared-reference injection — the `set_*` / `inject_*` installers.
//!
//! Split out of the original `loop_runner.rs` (LARGE_FILE_REFACTOR.md):
//! every installer that wires a shared registry, manager, or control-plane
//! cell into the runner lives here — including runtime-adapter injection
//! (Fix 16), human-handler/audit wiring (G11), the opportunity store
//! (Fix 14), and the shared-cell setters (`set_autonomous`, `set_mission`).

use crate::experience::coordinator::ExperienceCoordinator;
use crate::knowledge::store::KnowledgeStore;
use crate::scheduler::cooboploop::capability::CapabilityRegistry;
use crate::scheduler::cooboploop::evaluation::PriorityPolicyRegistry;
use crate::scheduler::cooboploop::human::HumanActionHandler;
use crate::scheduler::cooboploop::loop_runner_engine::LoopRunner;
use crate::scheduler::cooboploop::queue;
use crate::scheduler::cooboploop::strategic::StrategicObjectiveRegistry;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

impl LoopRunner {
    /// Replace the objective queue with a shared instance so the MCP handler
    /// and the loop runner use a single in-memory map with one durable backing.
    pub fn set_objective_queue(&mut self, queue: Arc<Mutex<queue::ObjectiveQueue>>) {
        self.objective_queue = queue;
    }

    /// Inject shared runtime references into the objective source providers
    /// (Fix 18a / Fix 18i): the shared capability registry replaces the
    /// fresh-empty fallback in external intake, the knowledge store enables
    /// processed-opportunity deduplication, and the objective queue lets
    /// intake derive dependencies/compatibility against current objectives.
    pub fn inject_shared_objective_source_refs(
        &mut self,
        capability_registry: Option<
            Arc<Mutex<crate::scheduler::cooboploop::capability::CapabilityRegistry>>,
        >,
        knowledge_store: Option<Arc<crate::knowledge::store::KnowledgeStore>>,
        objective_queue: Option<Arc<Mutex<queue::ObjectiveQueue>>>,
    ) {
        self.objective_source_registry.inject_shared_refs(
            capability_registry,
            knowledge_store,
            objective_queue,
        );
    }

    /// Wire the shared world model into the objective source providers that use
    /// it for memory-inconsistency detection (§3.3) and capability-gap
    /// detection (§3.4).
    pub fn inject_world_model_source_refs(
        &mut self,
        world_model: Option<Arc<crate::knowledge::world_model::store::WorldModel>>,
    ) {
        self.objective_source_registry.set_world_model(world_model);
    }

    pub fn set_experience_coordinator(&mut self, coordinator: Arc<ExperienceCoordinator>) {
        self.experience_coordinator = Some(coordinator);
    }

    /// Set the hardware registry for DB-backed profile persistence (Section 12 / Section 22).
    pub fn set_hardware_registry(
        &mut self,
        registry: Arc<Mutex<crate::scheduler::cooboploop::hardware::HardwareRegistry>>,
    ) {
        self.hardware_registry = Some(registry);
    }

    /// Replace the strategic registry with the handler's shared DB-backed
    /// instance so the loop and the MCP tools observe one registry
    /// (CoObOpLoop.md §19 / registry-split root cause).
    pub fn set_strategic_registry(&mut self, registry: Arc<Mutex<StrategicObjectiveRegistry>>) {
        self.strategic_registry = registry;
    }

    /// Replace the capability registry with the handler's shared DB-backed
    /// instance. Also propagates to the in-runner research manager so its
    /// tier-4 capability checks use the same registry, and gates the
    /// self-improvement pipeline's Deploy stage on autonomy levels (G10).
    pub fn set_capability_registry(&mut self, registry: Arc<Mutex<CapabilityRegistry>>) {
        self.capability_registry = Arc::clone(&registry);
        // G10: gate the self-improvement pipeline's Deploy stage on the
        // incoming (shared) capability registry so autonomy levels control
        // whether unattended deployment proceeds.
        match self.self_improvement_pipeline.lock() {
            Ok(mut pipeline) => pipeline.set_autonomy_gate(Arc::clone(&registry)),
            Err(poisoned) => poisoned
                .into_inner()
                .set_autonomy_gate(Arc::clone(&registry)),
        }
        match self.research_manager.lock() {
            Ok(mut manager) => manager.set_capability_registry(registry),
            Err(poisoned) => poisoned.into_inner().set_capability_registry(registry),
        }
    }

    /// Replace the priority-policy registry with the handler's shared
    /// instance (Fix 6) so cooboploop_set_priority_policy drives autonomous
    /// objective selection (objectives/collect/selection.rs) instead of only
    /// MCP-side evaluation.
    pub fn set_priority_policy_registry(&mut self, registry: Arc<Mutex<PriorityPolicyRegistry>>) {
        self.policy_registry = registry;
    }

    /// Replace the knowledge store with the app's shared store so loop
    /// knowledge writes are visible to the knowledge MCP tools.
    pub fn set_knowledge_store(&mut self, store: Arc<KnowledgeStore>) {
        self.knowledge_store = store;
    }

    /// Provide the durable experience database so plan() can reference real
    /// past experiences by UUID (Fix 12 / CoObOpLoop.md §15).
    pub fn set_experience_database(&mut self, database: crate::database::sqlite::SqliteDatabase) {
        self.experience_database = Some(database);
    }

    /// Replace the self-improvement pipeline with the handler's shared instance
    /// so the configured modification boundary constrains loop execution (Fix 8).
    /// The incoming pipeline is gated on this runner's live capability registry
    /// before adoption so autonomy levels control unattended deploy (G10).
    pub fn set_self_improvement_pipeline(
        &mut self,
        pipeline: Arc<
            Mutex<crate::scheduler::cooboploop::self_improvement::SelfImprovementPipeline>,
        >,
    ) {
        {
            let mut incoming = match pipeline.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            incoming.set_autonomy_gate(Arc::clone(&self.capability_registry));
        }
        self.self_improvement_pipeline = pipeline;
    }

    /// Set the skill executor for autonomous skill refinement (Chapter 32).
    pub fn set_skill_executor(
        &mut self,
        executor: Arc<crate::execution::skills::executor::SkillExecutor>,
    ) {
        self.skill_executor = Some(executor);
    }

    /// Set autonomous operation mode (Section 16 / Section 22 / T-COO-50).
    /// run_cycle() is fully operational; this flag gates the continuous loop:
    /// when disabled, run_cycle enters the wait state after each cycle instead
    /// of proceeding autonomously (cognitive_cycle/orchestration.rs), and the
    /// background loop idles (periodic reevaluation only) until re-enabled.
    pub fn set_autonomous(&mut self, enabled: bool) {
        self.autonomous_operation_enabled
            .store(enabled, Ordering::SeqCst);
        if enabled {
            tracing::debug!(
                "Autonomous operation fully activated: all cognitive cycle stages operational"
            );
        }
    }

    pub fn set_mission(&mut self, mission: String) {
        let mut guard = match self.mission.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = mission;
    }

    /// Set the replaceable runtime adapters (Fix 16 / Architecture §22).
    ///
    /// When set, plan() delegates to `runtime_adapters.planning.plan(goal)` and
    /// the learning step delegates to `runtime_adapters.learning.learn(exp)`.
    /// Swapping adapters changes loop behavior without modifying loop code.
    ///
    /// G15 (doc §22 L831 "LLMs"): the replaceable LLM provider is also wired
    /// into this runner's self-improvement pipeline, so the GenerateProposal
    /// stage calls `LlmProvider::generate()` with real pipeline state.
    pub fn set_runtime_adapters(
        &mut self,
        adapters: Arc<crate::scheduler::cooboploop::llm_provider::DefaultRuntimeAdapters>,
    ) {
        let llm_provider = Arc::clone(&adapters.llm);
        match self.self_improvement_pipeline.lock() {
            Ok(mut pipeline) => pipeline.set_llm_provider(llm_provider),
            Err(poisoned) => poisoned.into_inner().set_llm_provider(llm_provider),
        }
        self.runtime_adapters = Some(adapters);
    }

    /// Install the handler's shared human-action handler (G11 / doc §16
    /// L621). The MCP human tools and the loop then accumulate ONE audit
    /// log; called before the background task extracts this runner so the
    /// live loop instance carries the shared handler.
    pub fn set_human_handler(&mut self, handler: Arc<Mutex<HumanActionHandler>>) {
        self.human_handler = handler;
    }

    /// Set the durable opportunity intake store (Fix 14 / CoObOpLoop.md §7
    /// OBSERVE).
    ///
    /// When set, observe_state counts pending external opportunities from this
    /// store so the per-cycle snapshot reflects the real intake backlog.
    pub fn set_opportunity_store(
        &mut self,
        store: Arc<Mutex<crate::scheduler::cooboploop::opportunity::OpportunityResultStore>>,
    ) {
        self.opportunity_store = Some(store);
    }
}
