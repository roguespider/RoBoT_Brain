//! LoopRunner core types — the controller struct and the per-cycle
//! environment snapshot.
//!
//! Split out of the original `loop_runner.rs` (LARGE_FILE_REFACTOR.md):
//! the struct definitions live here; constructor wiring lives in
//! `construction`, and the method groups live in the other focused
//! submodules.

use crate::api::bridge::app::agent::AutonomousAgentManager;
use crate::conversation::AutonomousConversation;
use crate::experience::coordinator::ExperienceCoordinator;
use crate::experience::types::Experience;
use crate::knowledge::store::KnowledgeStore;
use crate::learning::strategic::StrategicLearningEngine;
use crate::memory::MemoryHierarchy;
use crate::planning::engine::types::Plan;
use crate::scheduler::cooboploop::Inspector;
use crate::scheduler::cooboploop::evaluation::PriorityPolicyRegistry;
use crate::scheduler::cooboploop::event_tracer::EventTracer;
use crate::scheduler::cooboploop::hardware::HardwareDiscovery;
use crate::scheduler::cooboploop::human::HumanActionHandler;
use crate::scheduler::cooboploop::idle::IdleState;
use crate::scheduler::cooboploop::loop_runner_engine::enums::{CyclePhase, LoopStage};
use crate::scheduler::cooboploop::loop_runner_engine::strategy_tracker::StrategyTracker;
use crate::scheduler::cooboploop::post_task::PostTaskEvaluation;
use crate::scheduler::cooboploop::queue;
use crate::scheduler::cooboploop::queue::AgentGoal;
use crate::scheduler::cooboploop::research::ResearchManager;
use crate::scheduler::cooboploop::self_improvement::SelfImprovementPipeline;
use crate::scheduler::cooboploop::sources::ObjectiveSourceRegistry;
use crate::workers::MaintenanceScheduler;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};
use std::sync::{Arc, Mutex};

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
    /// Bounded recent-update buffer (capped in cognitive_cycle/
    /// experience_glue.rs); observability only — capability deltas are
    /// applied exactly once, at production time, by apply_learning_feedback.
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
    /// Shared priority-policy registry (Fix 6): the MCP handler installs its
    /// instance via set_priority_policy_registry so
    /// cooboploop_set_priority_policy drives autonomous objective selection
    /// (objectives/collect/selection.rs reads it every cycle).
    pub(crate) policy_registry: Arc<Mutex<PriorityPolicyRegistry>>,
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
