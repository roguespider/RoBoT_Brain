//! LoopRunner construction — the `new()` wiring.
//!
//! Split out of the original `loop_runner.rs` (LARGE_FILE_REFACTOR.md):
//! `LoopRunner::new()` builds every registry/manager cell (capability
//! registry, research manager, objective-source registry, strategy tracker,
//! policy registry) and applies the process-wide control-plane configuration
//! exactly once (Fix 18b).

use crate::api::bridge::app::agent::AutonomousAgentManager;
use crate::conversation::AutonomousConversation;
use crate::experience::coordinator::ExperienceCoordinator;
use crate::knowledge::store::KnowledgeStore;
use crate::learning::strategic::StrategicLearningEngine;
use crate::memory::MemoryHierarchy;
use crate::scheduler::cooboploop::Inspector;
use crate::scheduler::cooboploop::capability::{CapabilityRegistry, seed_default_capabilities};
use crate::scheduler::cooboploop::evaluation::PriorityPolicyRegistry;
use crate::scheduler::cooboploop::event_tracer::EventTracer;
use crate::scheduler::cooboploop::hardware::HardwareDiscovery;
use crate::scheduler::cooboploop::human::HumanActionHandler;
use crate::scheduler::cooboploop::idle::IdleState;
use crate::scheduler::cooboploop::loop_runner_engine::LoopRunner;
use crate::scheduler::cooboploop::loop_runner_engine::config::LoopRunnerConfig;
use crate::scheduler::cooboploop::loop_runner_engine::control_plane::{
    apply_process_config_once, shared_autonomous_operation_enabled, shared_heartbeat_secs,
    shared_mission, shared_objective_queue, shared_reevaluation_interval_secs,
    shared_research_manager,
};
use crate::scheduler::cooboploop::loop_runner_engine::enums::{CyclePhase, LoopStage};
use crate::scheduler::cooboploop::loop_runner_engine::strategy_tracker::StrategyTracker;
use crate::scheduler::cooboploop::post_task::PostTaskEvaluation;
use crate::scheduler::cooboploop::self_improvement::SelfImprovementPipeline;
use crate::scheduler::cooboploop::sources::ObjectiveSourceRegistry;
use crate::scheduler::cooboploop::strategic::StrategicObjectiveRegistry;
use crate::workers::MaintenanceScheduler;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, Mutex};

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
        seed_default_capabilities(&mut capability_registry);
        let capability_registry_arc = Arc::new(Mutex::new(capability_registry));
        // Fix F1: ONE process-wide ResearchManager via the control-plane cell.
        // Every field holding a manager — this runner's research_manager field,
        // the MCP handler's field, the self-improvement pipeline, the strategy
        // tracker, the objective-source registry — clones this same Arc, so all
        // producers (PreviousFailure, ExternalOpportunityKnowledgeGap,
        // MCP-created objectives, MultipleSolutions detection) write to the one
        // instance the cognitive cycle drains via dispatch_next. The seeded
        // capability registry is deliberately NOT wired here: every later
        // LoopRunner::new (the std::mem::take placeholder) would overwrite the
        // handler's DB-backed registry with the seeded-only one; the handler
        // installs it through LoopRunner::set_capability_registry, the single
        // wiring point that reaches the shared manager.
        let research_manager_arc = shared_research_manager();
        // G6: wire the shared research manager into this runner's objective
        // source providers so the learning source can raise
        // TechnologyInvestigation research objectives when insufficient
        // understanding is detected (§11 L433-442).
        let mut objective_source_registry = ObjectiveSourceRegistry::init();
        objective_source_registry.set_research_manager(Some(Arc::clone(&research_manager_arc)));
        // Fix 5: wire the shared research manager into the strategy tracker so
        // detection of multiple competing reinforced strategies for one domain
        // raises MultipleSolutions research objectives (§11) through the same
        // ResearchManager flow as the other triggers.
        let mut strategy_tracker = StrategyTracker::new();
        strategy_tracker.set_research_manager(Arc::clone(&research_manager_arc));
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
            objective_queue: shared_objective_queue(),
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
            strategy_tracker: Mutex::new(strategy_tracker),
            policy_registry: Arc::new(Mutex::new(PriorityPolicyRegistry::default())),
            objective_hierarchy:
                crate::scheduler::cooboploop::strategic::ObjectiveHierarchy::default(),
            observation_snapshot: None,
            opportunity_store: None,
            runtime_adapters: None,
        };
        // Fix 4 (§11: Research as an Objective): wire the runner's research
        // manager into its self-improvement pipeline so the Research stage of
        // run() persists and dispatches the failure-driven research objective
        // through the real ResearchManager API instead of only recording it
        // in last_research.
        {
            let mut pipeline = match instance.self_improvement_pipeline.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            pipeline.set_research_manager(Arc::clone(&research_manager_arc));
        }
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
}
