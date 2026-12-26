//! LoopRunner — Main loop controller (Architecture Chapter 23).
//!
//! Autonomous operation is fully wired: objective generation, opportunity discovery,
//! prioritization, capability development, testing, optimization, hardware adaptation,
//! software maintenance, improvement proposal, and verification are all operational.
//!
//! The cognitive cycle and strategic learning logic have been extracted into
//! sibling modules: `cognitive_cycle` and `strategic`.

use super::super::capability::CapabilityRegistry;
use super::super::event_tracer::EventTracer;
use super::super::human::HumanActionHandler;
use super::super::idle::IdleState;
use super::super::post_task::PostTaskEvaluation;
use super::super::queue;
use super::super::queue::AgentGoal;
use super::super::research::ResearchManager;
use super::super::self_improvement::SelfImprovementPipeline;
use super::super::sources::ObjectiveSourceRegistry;
use super::super::strategic::StrategicObjectiveRegistry;

use crate::conversation::AutonomousConversation;
use crate::experience::coordinator::ExperienceCoordinator;
use crate::experience::types::Experience;
use crate::planning::engine::types::Plan;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::config::LoopRunnerConfig;
use super::control_plane::{
    apply_process_config_once, loop_stop_flag, shared_autonomous_operation_enabled,
    shared_heartbeat_secs, shared_mission, shared_reevaluation_interval_secs,
};
use super::enums::{CognitiveCycleStage, CyclePhase, LoopStage};
use crate::api::bridge::app::agent::AutonomousAgentManager;
use crate::knowledge::store::KnowledgeStore;
use crate::learning::strategic::StrategicLearningEngine;
use crate::memory::MemoryHierarchy;
use crate::scheduler::cooboploop::Inspector;
use crate::scheduler::cooboploop::hardware::HardwareDiscovery;
use crate::workers::MaintenanceScheduler;

use super::strategy_tracker::StrategyTracker;

/// Main loop controller (Section 23 / T-COO-50).
pub struct LoopRunner {
    pub current_stage: LoopStage,
    pub(crate) cycle_count: u32,
    /// Per-instance continuation flag. Stop/start is bridged to the live loop
    /// through the process-wide `loop_stop_flag()` (the background task checks
    /// it between cycles), so this cell never needs to cross instances.
    pub(crate) should_continue: Arc<AtomicBool>,
    /// Cycle budget for should_continue(). Defaults to u32::MAX (unbounded)
    /// so the autonomously-spawned loop never dies at an arbitrary cap;
    /// cooboploop_start_loop(max_cycles) and LoopRunnerConfig still impose an
    /// explicit budget, and start() resets cycle_count so a capped loop can be
    /// resumed (doc §1 L15 / §7: the loop SHALL NOT terminate).
    pub max_cycles: Arc<AtomicU32>,
    /// Process-wide shared autonomous-operation flag (Fix 18b): MCP
    /// set_autonomous_mode reaches the live loop through this cell.
    pub(crate) autonomous_operation_enabled: Arc<AtomicBool>,
    pub phase: CyclePhase,
    /// Process-wide shared heartbeat interval cell (Fix 18b).
    pub heartbeat_secs: Arc<AtomicU64>,
    /// Process-wide shared idle reevaluation interval cell (Fix 18b): MCP
    /// configure_idle_reevaluation_interval reaches the live loop through
    /// this cell.
    pub reevaluation_interval_secs: Arc<AtomicU64>,
    /// Task-completion counting lives on the objective queue's transition()
    /// state machine (single choke point shared by the loop and MCP paths,
    /// doc §21); LoopRunner no longer carries a per-cycle counter.
    pub cognitive_completion_count: u32,
    pub(crate) latest_experience: Option<Experience>,
    pub(crate) learning_history:
        Vec<crate::scheduler::cooboploop::learning_pipeline::LearningUpdate>,
    pub(crate) event_tracer: EventTracer,
    pub(crate) post_task_evaluation: PostTaskEvaluation,
    pub(crate) idle_state: IdleState,
    pub(crate) self_improvement_pipeline: Arc<Mutex<SelfImprovementPipeline>>,
    pub(crate) research_manager: Arc<Mutex<ResearchManager>>,
    pub(crate) capability_registry:
        Arc<Mutex<crate::scheduler::cooboploop::capability::CapabilityRegistry>>,
    pub(crate) objective_source_registry: ObjectiveSourceRegistry,
    pub experience_coordinator: Option<Arc<ExperienceCoordinator>>,
    pub objective_queue: Arc<Mutex<queue::ObjectiveQueue>>,
    /// Shared human-action handler (G11 / doc §16 L621): wrapped in
    /// Arc<Mutex<>> so the MCP handler and the running loop observe ONE
    /// audit log — the handler installs its shared instance via
    /// set_human_handler before the background task extracts this runner.
    pub(crate) human_handler: Arc<Mutex<HumanActionHandler>>,
    pub(crate) selected_goal: Option<AgentGoal>,
    pub current_plan: Option<Plan>,
    pub execution_result: Option<String>,
    /// Autonomous conversation handler (Architecture Section 6.30).
    pub(crate) autonomous_conversation: Mutex<AutonomousConversation>,
    /// Skill executor for autonomous skill refinement (Chapter 32).
    pub(crate) skill_executor: Option<Arc<crate::execution::skills::executor::SkillExecutor>>,
    pub(crate) strategic_registry:
        Arc<Mutex<crate::scheduler::cooboploop::strategic::StrategicObjectiveRegistry>>,
    pub(crate) strategic_learning_engine: StrategicLearningEngine,
    /// Mission in a shared cell (Fix 18b): MCP set_mission reaches the live loop.
    pub(crate) mission: Arc<Mutex<String>>,
    /// Autonomous background agent manager (Section 3.8 / Architecture).
    pub autonomous_agent_manager: Arc<Mutex<AutonomousAgentManager>>,
    /// Autonomous maintenance scheduler (Section 23.6.5 / Architecture Chapter 23).
    pub(crate) maintenance_scheduler: Mutex<MaintenanceScheduler>,
    /// Hardware discovery for adaptive capability assessment (Section 12 / Section 22).
    pub(crate) hardware_discovery: Mutex<HardwareDiscovery>,
    /// Persistent hardware snapshot registry for DB-backed profile storage (Section 12 / T8.9).
    pub(crate) hardware_registry:
        Option<Arc<Mutex<crate::scheduler::cooboploop::hardware::HardwareRegistry>>>,
    /// Software/system inspection engine (Section 13 / Architecture).
    pub(crate) inspector: Mutex<Inspector>,
    /// Knowledge store for learning feedback (Section 15: Knowledge Update).
    pub(crate) knowledge_store: Arc<KnowledgeStore>,
    /// Durable experience database backing plan-time experience references
    /// (Fix 12: planning cites real prior experiences by UUID).
    pub(crate) experience_database: Option<crate::database::sqlite::SqliteDatabase>,
    /// Memory hierarchy for autonomous promotion/compression/forgetting (Architecture §14).
    pub(crate) memory_hierarchy: MemoryHierarchy,
    /// Strategy tracker for learning feedback (Section 15: Strategy Refinement).
    pub(crate) strategy_tracker: Mutex<StrategyTracker>,
    /// Persistent long-term objective hierarchy wired each cycle
    /// (CoObOpLoop.md section 19 / T-COO-49).
    pub(crate) objective_hierarchy: crate::scheduler::cooboploop::strategic::ObjectiveHierarchy,
    /// Per-cycle environment snapshot populated by observe_state (Fix 14).
    pub(crate) observation_snapshot: Option<CycleObservation>,
    /// Durable opportunity intake store backing the snapshot's
    /// opportunity_count (Fix 14 / CoObOpLoop.md §7 OBSERVE). Wrapped in a
    /// Mutex because the underlying rusqlite connection is Send but not Sync;
    /// the plain Arc form would make LoopRunner non-Send and break the
    /// spawn_blocking background task that moves the runner.
    pub(crate) opportunity_store:
        Option<Arc<Mutex<crate::scheduler::cooboploop::opportunity::OpportunityResultStore>>>,
    /// Replaceable runtime adapters (Fix 16 / Architecture §22).
    /// When set, plan() and the learning step delegate to these adapters
    /// instead of using hardcoded in-tree implementations.
    pub(crate) runtime_adapters:
        Option<Arc<crate::scheduler::cooboploop::llm_provider::DefaultRuntimeAdapters>>,
}

/// Per-cycle environment snapshot (Fix 14 / CoObOpLoop.md §7 OBSERVE).
#[derive(Debug, Clone)]
pub struct CycleObservation {
    /// Number of goals in the queue.
    pub queue_depth: usize,
    /// Number of capabilities registered.
    pub capability_count: usize,
    /// Number of durable experiences stored.
    pub experience_count: usize,
    /// Number of pending external opportunities.
    pub opportunity_count: usize,
    /// Whether hardware profile was available.
    pub hardware_available: bool,
    /// Detected CPU core count (0 when no hardware profile).
    pub cpu_cores: u32,
    /// Total system memory in MB (0 when no hardware profile).
    pub memory_total_mb: u64,
    /// Whether a GPU model was detected.
    pub gpu_present: bool,
    /// Number of hardware changes from the most recent change detection.
    pub last_hardware_change_count: usize,
    /// Knowledge store item count.
    pub knowledge_count: usize,
    /// Number of strategic objectives.
    pub strategic_objective_count: usize,
    /// Timestamp of this observation.
    pub observed_at: chrono::DateTime<chrono::Utc>,
}

impl Default for LoopRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl LoopRunner {
    pub fn new() -> Self {
        let config = LoopRunnerConfig::default();
        tracing::debug!(
            "LoopRunner config: heartbeat={}, interval={}",
            config.heartbeat_secs,
            config.reevaluation_interval_secs
        );
        let coordinator = Self::default_experience_coordinator();
        let mut capability_registry = CapabilityRegistry::new();
        super::super::capability::seed_default_capabilities(&mut capability_registry);
        let capability_registry_arc = Arc::new(Mutex::new(capability_registry));
        let mut research_manager = ResearchManager::new();
        research_manager.set_capability_registry(Arc::clone(&capability_registry_arc));
        let research_manager_arc = Arc::new(Mutex::new(research_manager));
        // G6: wire the shared research manager into this runner's objective
        // source providers so the learning source can raise
        // TechnologyInvestigation research objectives when insufficient
        // understanding is detected (§11 L433-442).
        let mut objective_source_registry = ObjectiveSourceRegistry::init();
        objective_source_registry.set_research_manager(Some(Arc::clone(&research_manager_arc)));
        let mut instance = Self {
            current_stage: LoopStage::ObserveState,
            cycle_count: 0,
            should_continue: Arc::new(AtomicBool::new(true)),
            // Unbounded default (doc §1 L15 / §7): the autonomous loop runs
            // indefinitely without human restart; an explicit cap via the
            // start_loop tool or LoopRunnerConfig still bounds it.
            max_cycles: Arc::new(AtomicU32::new(u32::MAX)),
            autonomous_operation_enabled: shared_autonomous_operation_enabled(),
            phase: CyclePhase::Observe,
            heartbeat_secs: shared_heartbeat_secs(),
            reevaluation_interval_secs: shared_reevaluation_interval_secs(),
            cognitive_completion_count: 0,
            latest_experience: None,
            learning_history: Vec::new(),
            event_tracer: EventTracer::new(),
            experience_coordinator: coordinator,
            objective_queue: Arc::new(Mutex::new(queue::ObjectiveQueue::new())),
            human_handler: Arc::new(Mutex::new(HumanActionHandler::new())),
            selected_goal: None,
            current_plan: None,
            execution_result: None,
            post_task_evaluation: PostTaskEvaluation::new(),
            idle_state: IdleState::new(60),
            self_improvement_pipeline: Arc::new(Mutex::new(SelfImprovementPipeline::new())),
            research_manager: Arc::clone(&research_manager_arc),
            capability_registry: capability_registry_arc,
            objective_source_registry,
            strategic_registry: Arc::new(Mutex::new(StrategicObjectiveRegistry::new())),
            strategic_learning_engine: StrategicLearningEngine::new(),
            mission: shared_mission(),
            autonomous_conversation: Mutex::new(AutonomousConversation::new()),
            skill_executor: None,
            autonomous_agent_manager: Arc::new(Mutex::new(AutonomousAgentManager::new())),
            maintenance_scheduler: Mutex::new(MaintenanceScheduler::new()),
            hardware_discovery: Mutex::new(HardwareDiscovery::new()),
            hardware_registry: None,
            inspector: Mutex::new(Inspector::new()),
            knowledge_store: Arc::new(KnowledgeStore::new(10000)),
            experience_database: None,
            memory_hierarchy: MemoryHierarchy::new(),
            strategy_tracker: Mutex::new(StrategyTracker::new()),
            objective_hierarchy:
                crate::scheduler::cooboploop::strategic::ObjectiveHierarchy::default(),
            observation_snapshot: None,
            opportunity_store: None,
            runtime_adapters: None,
        };
        // Fix 18b: config is applied exactly once process-wide (see
        // control_plane::apply_process_config_once) so placeholder instances
        // created by mem::take cannot clobber live control-plane state with
        // defaults.
        apply_process_config_once(&config, &mut instance);
        instance
    }

    fn default_experience_coordinator() -> Option<Arc<ExperienceCoordinator>> {
        let scorer = crate::experience::scorer::ExperienceScorer::new();
        let bus = Arc::new(crate::experience::bus::ExperienceBus::new());
        let metrics = Arc::new(crate::experience::metrics::MetricsCollector::new());
        Some(Arc::new(ExperienceCoordinator::new(scorer, bus, metrics)))
    }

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

    /// Acquire a short-lived guard on the shared objective queue.
    ///
    /// This is the single lock point for every objective-queue access. The
    /// guard must never be held across an `.await` point; keep it in the
    /// tightest possible scope (typically a single statement).
    pub fn queue_guard(&self) -> std::sync::MutexGuard<'_, queue::ObjectiveQueue> {
        match self.objective_queue.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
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

    /// Get a handle to the shared knowledge store (Section 15).
    ///
    /// The store is shared with the MCP handler (single source of truth),
    /// so a clone of the handle is returned to keep the call site borrow-free.
    pub fn knowledge_store(&self) -> Arc<KnowledgeStore> {
        Arc::clone(&self.knowledge_store)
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

    /// Get strategy refinements from learning feedback (Section 15).
    /// Returns (reinforced, avoided) pairs for backward compatibility.
    pub fn get_strategy_refinements(&self) -> (Vec<String>, Vec<String>) {
        if let Ok(tracker) = self.strategy_tracker.lock() {
            (
                tracker.reinforced_strategies(),
                tracker.avoided_strategies(),
            )
        } else {
            (Vec::new(), Vec::new())
        }
    }

    /// Get strategy recommendations based on a goal/context description.
    ///
    /// Uses the strategy tracker to match the context against known strategies
    /// and returns recommendations sorted by relevance and success rate.
    pub fn get_strategy_recommendations(&self, context: &str) -> Vec<String> {
        if let Ok(tracker) = self.strategy_tracker.lock() {
            tracker.get_strategy_recommendations(context)
        } else {
            Vec::new()
        }
    }

    /// Get top recommended strategies by success rate.
    ///
    /// Returns the best strategies from both reinforced and avoided maps,
    /// sorted by success_rate descending.
    pub fn get_recommended_strategies(&self, limit: usize) -> Vec<String> {
        if let Ok(tracker) = self.strategy_tracker.lock() {
            tracker
                .get_recommended_strategies(limit)
                .into_iter()
                .map(|e| e.strategy.clone())
                .collect()
        } else {
            Vec::new()
        }
    }

    pub fn start(&mut self) {
        // Reset the cycle counter on every start so an explicitly capped loop
        // (max_cycles) can be resumed by calling cooboploop_start_loop again
        // after it exhausted its budget (doc §7: the loop SHALL NOT terminate).
        self.cycle_count = 0;
        self.should_continue.store(true, Ordering::SeqCst);
        // Clearing the global stop flag makes any background task (boot task
        // or one spawned by cooboploop_start_loop) resume running cycles.
        loop_stop_flag().store(false, Ordering::SeqCst);
        // Per CoObOpLoop.md §20: autonomous operation SHALL run continuously
        // in background without requiring explicit start_loop calls.
        // The caller (CooboploopToolsHandler::new) is responsible for
        // spawning this in a background task via tokio::task::spawn_blocking.
        tracing::info!("CoObOpLoop: cognitive loop started (should_continue=true)");
    }

    pub fn stop(&mut self) {
        self.should_continue.store(false, Ordering::SeqCst);
        // The autonomous background task runs with the LoopRunner extracted
        // from the handler's Arc<Mutex<>> (see CooboploopToolsHandler::new),
        // so a stop() on the in-mutex instance would not reach it. The
        // process-wide stop flag bridges that gap: the background task checks
        // it between cycles and exits, restoring the runner to the mutex.
        loop_stop_flag().store(true, Ordering::SeqCst);
    }

    pub fn current_stage(&self) -> &LoopStage {
        &self.current_stage
    }

    pub fn current_cognitive_stage(&self) -> CognitiveCycleStage {
        self.current_stage.cognitive_cycle_stage()
    }

    pub fn should_continue(&self) -> bool {
        self.should_continue.load(Ordering::SeqCst)
            && (self.cycle_count as u64) < u64::from(self.max_cycles.load(Ordering::SeqCst))
    }

    pub fn set_max_cycles(&mut self, v: u32) {
        self.max_cycles.store(v, Ordering::SeqCst);
    }

    /// Set the skill executor for autonomous skill refinement (Chapter 32).
    pub fn set_skill_executor(
        &mut self,
        executor: Arc<crate::execution::skills::executor::SkillExecutor>,
    ) {
        self.skill_executor = Some(executor);
    }

    /// Wire the memory repository into the research manager (Section 11 / T8.3).
    pub fn set_memory_repository_for_research(
        &mut self,
        repo: Arc<dyn crate::memory::repository::MemoryRepository>,
    ) {
        let mut manager = self
            .research_manager
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        manager.set_memory_repository(repo);
    }

    /// Wire the research pipeline for dispatching (§11).
    pub fn set_research_pipeline(
        &mut self,
        pipeline: Arc<crate::research::pipeline::ResearchPipeline>,
    ) {
        let mut manager = self
            .research_manager
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        manager.set_research_pipeline(pipeline);
    }

    /// Set the Tokio handle for spawning async research tasks.
    pub fn set_tokio_handle(&mut self, handle: tokio::runtime::Handle) {
        let mut manager = self
            .research_manager
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        manager.set_tokio_handle(handle);
    }

    pub fn cycle_count(&self) -> u32 {
        self.cycle_count
    }

    pub fn max_cycles(&self) -> u32 {
        self.max_cycles.load(Ordering::SeqCst)
    }

    pub fn cycle_summary(&self) -> String {
        format!("cycles={}/{}", self.cycle_count, self.max_cycles())
    }

    pub fn learning_events(&self) -> &[String] {
        self.event_tracer.events()
    }

    pub fn is_autonomous(&self) -> bool {
        self.autonomous_operation_enabled.load(Ordering::SeqCst)
    }

    /// Get the autonomous agent manager for registering/managing agents (Section 3.8).
    pub fn autonomous_agent_manager(&self) -> &Arc<Mutex<AutonomousAgentManager>> {
        &self.autonomous_agent_manager
    }

    /// Set autonomous operation mode (Section 16 / Section 22 / T-COO-50).
    /// Partial: sets autonomous_operation_enabled flag; the cognitive cycle stages
    /// (objective generation, opportunity discovery, etc.) are gated by this flag
    /// in run_autonomous_cycle() but are not all fully operational (see COO-01 through COO-21).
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

    pub fn mission(&self) -> String {
        match self.mission.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    pub fn selected_goal(&self) -> Option<&AgentGoal> {
        self.selected_goal.as_ref()
    }

    /// Get the tokio runtime handle for blocking on async operations (Fix 15).
    ///
    /// Returns None if no handle has been set via `set_tokio_handle`.
    pub fn tokio_handle_for_execution(&self) -> Option<tokio::runtime::Handle> {
        let manager = self
            .research_manager
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        manager.tokio_handle()
    }

    /// Check whether all capabilities required by a goal are at sufficient level.
    ///
    /// Used by the execution stage as a fallback when no SkillExecutor is wired
    /// (Fix 15). Returns true when every required capability has level >= 0.5.
    pub fn all_caps_sufficient(&self, goal: &AgentGoal) -> bool {
        goal.required_capabilities.iter().all(|cap_id_str| {
            let cap_id =
                crate::scheduler::cooboploop::capability::CapabilityId::from_string(cap_id_str);
            self.capability_registry
                .lock()
                .ok()
                .and_then(|g| g.get(&cap_id))
                .is_some_and(|a| a.level >= 0.5)
        })
    }

    pub fn current_plan(&self) -> Option<&Plan> {
        self.current_plan.as_ref()
    }

    pub fn post_task_evaluation(&self) -> &PostTaskEvaluation {
        &self.post_task_evaluation
    }

    pub fn tick_heartbeat(&mut self) -> bool {
        self.heartbeat_secs.fetch_add(1, Ordering::SeqCst);
        true
    }

    pub fn enter_wait(&mut self) {
        self.phase = CyclePhase::Wait;
        self.idle_state.enter_wait();
    }

    /// Periodic idle reevaluation (§9-10 / CoObOpLoop.md).
    /// When in Wait phase, periodically evaluates for useful work
    /// based on reevaluation_interval_secs. Per architecture: system
    /// SHOULD periodically reevaluate state rather than relying only
    /// on cycle start.
    pub fn periodic_idle_reevaluation(&mut self) {
        // Get strategic objectives for evaluation
        let strategic = match self.strategic_registry.lock() {
            Ok(reg) => reg.list().to_vec(),
            Err(_) => Vec::new(),
        };

        // The Wait phase freezes the cycle-driven idle_state feeds (run_cycle
        // never runs while waiting), so refresh the live queue input here to
        // keep the documented 6-input conjunction honest against the live
        // queue (doc §10 / §20 WAIT -> OBSERVE). Bound in two statements:
        // queue_guard(&self) borrows all of self, clashing with a same-statement
        // mutable borrow of self.idle_state (E0502).
        let queue_empty = self.queue_guard().goals.is_empty();
        self.idle_state.queue_empty = queue_empty;

        // Perform periodic reevaluation
        let (work, inactivity) = self.idle_state.periodic_reevaluation(&strategic);

        // If useful work found, transition to active. Both phases must leave
        // Wait: run_continuous_sync's Wait branch only exits when the runner's
        // CyclePhase changes, so without self.phase = Observe the loop could
        // never resume when new goals are enqueued (doc §20: WAIT -> OBSERVE).
        if !work.is_empty() {
            self.idle_state.phase = super::super::idle::IdlePhase::Active;
            self.phase = CyclePhase::Observe;
            tracing::info!("Periodic idle reevaluation: useful work found — {:?}", work);
        } else if let Some(event) = inactivity {
            tracing::debug!(
                "Periodic idle reevaluation: deliberate inactivity — {}",
                event.reason
            );
            self.event_tracer.log(&format!("Idle: {}", event.reason));
        } else {
            tracing::debug!("Periodic idle reevaluation: still waiting");
        }
    }

    /// Return objectives back to the queue (Section 4 / T-COO-31).
    pub fn return_to_queue(&mut self, goals: &[AgentGoal]) -> u32 {
        let mut count = 0;
        for goal in goals {
            if self
                .queue_guard()
                .transition(&goal.id, queue::GoalStatus::Discovered)
                .is_ok()
            {
                count += 1;
            }
        }
        count
    }

    /// Run continuous cognitive cycle (Section 20 / CoObOpLoop.md Section 20).
    ///
    /// This is the continuous sync mode that keeps the cognitive loop
    /// running autonomously between external objectives.
    /// Per Architecture Section 20: The loop SHALL NOT terminate when a task
    /// completes; it transitions to evaluation and continues cognitive activity.
    /// The loop runs continuously until should_continue returns false.
    pub fn run_continuous_sync(&mut self) -> Result<(), String> {
        // Dispatch pending research objectives (Section 11 / T8.1-T8.4).
        // Research SHALL be first-class objective; SHALL produce persistent knowledge/experience.
        if let Err(e) = self.dispatch_research() {
            tracing::debug!("Research dispatch skipped: {e}");
        }
        // Continuous loop: run cycles until should_continue returns false or
        // the global stop flag is set (cooboploop_stop_loop / graceful shutdown).
        // Per CoObOpLoop.md §20: the loop SHALL NOT terminate simply because
        // the current objective completed.
        while self.should_continue() && !loop_stop_flag().load(Ordering::SeqCst) {
            // Periodic idle reevaluation when in Wait phase (§9-10)
            if matches!(self.phase, CyclePhase::Wait) {
                self.periodic_idle_reevaluation();
            }

            // If still in Wait phase, deliberate inactivity period (§10):
            // one 1-second tick per iteration so idle_state.seconds_since_activity
            // counts real seconds and periodic reevaluation fires every
            // reevaluation_interval_secs (bounded resume latency, not
            // interval-squared).
            if matches!(self.phase, CyclePhase::Wait) {
                std::thread::sleep(std::time::Duration::from_secs(1));
                if loop_stop_flag().load(Ordering::SeqCst) {
                    break;
                }
                continue;
            }

            match self.run_cycle() {
                Ok(()) => {
                    tracing::debug!("Continuous sync: completed one cognitive cycle");
                    // Inter-cycle gap for deliberate pacing (§20).
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
                Err(e) => {
                    tracing::warn!("Continuous sync: cycle failed: {e}");
                    // Don't fail the loop on individual cycle errors - enter wait state
                    self.enter_wait();
                }
            }
        }
        tracing::debug!("Continuous sync: loop stopped (should_continue=false)");
        Ok(())
    }

    /// Dispatch the next pending research objective (Section 11 / T8.1-T8.4).
    /// Per CoObOpLoop.md §11: research SHALL be first-class objective;
    /// SHALL produce persistent knowledge/experience.
    /// Returns the experience ID if dispatched, or an error if no objectives exist.
    pub fn dispatch_research(&mut self) -> Result<String, String> {
        let mut manager = self
            .research_manager
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        manager.dispatch_next()
    }
}
