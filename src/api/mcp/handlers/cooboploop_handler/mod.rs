//! CoObOpLoop MCP tool handler — handler struct and constructor.
//!
//! The `ToolHandler` implementation (tool listing, health check, and the
//! dispatch match over all cooboploop tools) lives in the sibling `dispatch`
//! module; this split keeps each file under the large-file gate limit.

use std::sync::{Arc, Mutex};

use crate::experience::coordinator::ExperienceCoordinator;
use crate::scheduler::cooboploop::evaluation::PriorityPolicyRegistry;
use crate::scheduler::cooboploop::queue::ObjectiveQueue;

mod dispatch;

#[derive(Clone)]
pub struct CooboploopToolsHandler {
    queue: Arc<Mutex<ObjectiveQueue>>,
    /// App experience coordinator (shared ExperienceBus): manual terminal
    /// goal transitions record through this canonical path (G17 / doc §15),
    /// the same store the loop's record_experience stage feeds.
    experience_coordinator: Arc<ExperienceCoordinator>,
    policy_registry: Arc<Mutex<PriorityPolicyRegistry>>,
    capability_registry: Arc<Mutex<crate::scheduler::cooboploop::capability::CapabilityRegistry>>,
    /// Async lock: discovery (`discover_all`) is awaited while the guard is
    /// held, and a std guard held across an await would make every tool
    /// future !Send (rmcp spawns tool futures between threads).
    objective_source_registry:
        Arc<tokio::sync::Mutex<crate::scheduler::cooboploop::sources::ObjectiveSourceRegistry>>,
    loop_runner: Arc<Mutex<crate::scheduler::cooboploop::loop_runner_engine::LoopRunner>>,
    research_manager: Arc<Mutex<crate::scheduler::cooboploop::research::ResearchManager>>,
    hardware_discovery: Arc<Mutex<crate::scheduler::cooboploop::hardware::HardwareDiscovery>>,
    hardware_registry: Arc<Mutex<crate::scheduler::cooboploop::hardware::HardwareRegistry>>,
    self_improvement_pipeline:
        Arc<Mutex<crate::scheduler::cooboploop::self_improvement::SelfImprovementPipeline>>,
    pending_opportunities: Arc<Mutex<Vec<crate::scheduler::cooboploop::opportunity::IntakeResult>>>,
    /// Durable backing for pending external opportunities (Fix 17c): the
    /// opportunity_intake_results table survives restarts and the pending
    /// backlog is restored into `pending_opportunities` at construction.
    opportunity_store:
        Arc<Mutex<crate::scheduler::cooboploop::opportunity::OpportunityResultStore>>,
    strategic_registry:
        Arc<Mutex<crate::scheduler::cooboploop::strategic::StrategicObjectiveRegistry>>,
    mission: Arc<Mutex<String>>,
    /// Durable mission backing (Fix 13): survives restarts via loop_state.
    mission_store: crate::scheduler::cooboploop::mission::MissionStore,
    runtime_adapters: Arc<crate::scheduler::cooboploop::llm_provider::DefaultRuntimeAdapters>,
    /// Shared human-action handler (G11 / doc §16 L621): ONE audit log
    /// accumulated by every human MCP tool and read by get_loop_status; also
    /// installed into the loop runner so the live cycle observes the same log.
    human_handler: Arc<Mutex<crate::scheduler::cooboploop::human::HumanActionHandler>>,
}

impl CooboploopToolsHandler {
    pub fn new(
        context: Arc<crate::api::mcp::McpContext>,
    ) -> Result<Self, crate::api::mcp::handlers::HandlerInitError> {
        let database_path = context.database.path().to_string_lossy().to_string();
        // Shared objective queue: ONE process-wide instance (control-plane
        // cell) shared by this handler, the live background LoopRunner, and
        // the std::mem::take placeholder, so MCP control tools drive the real
        // queue instead of a disconnected copy.
        let shared_objective_queue =
            crate::scheduler::cooboploop::loop_runner_engine::shared_objective_queue();
        let hardware_registry =
            crate::scheduler::cooboploop::hardware::HardwareRegistry::open(&database_path)
                .map_err(|error| {
                    crate::api::mcp::handlers::HandlerInitError::new("cooboploop", &error)
                })?;
        // Durable backing for external opportunity intake (Fix 17c): open the
        // opportunity_intake_results store and restore the pending (unreviewed)
        // backlog so get_pending_external_opportunities and review_opportunity
        // work after a restart.
        let opportunity_store =
            crate::scheduler::cooboploop::opportunity::OpportunityResultStore::open(&database_path)
                .map_err(|error| {
                    crate::api::mcp::handlers::HandlerInitError::new("cooboploop", &error)
                })?;
        let opportunity_store_arc = Arc::new(Mutex::new(opportunity_store));
        let restored_pending: Vec<crate::scheduler::cooboploop::opportunity::IntakeResult> = {
            let store = match opportunity_store_arc.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            match store.load_pending() {
                Ok(items) => {
                    tracing::debug!(
                        count = items.len(),
                        "Restored pending external opportunities from persistence"
                    );
                    items
                }
                Err(error) => {
                    tracing::warn!("Failed to restore pending external opportunities: {error}");
                    Vec::new()
                }
            }
        };
        let strategic_registry =
            crate::scheduler::cooboploop::strategic::StrategicObjectiveRegistry::open(
                &database_path,
            )
            .map_err(|error| {
                crate::api::mcp::handlers::HandlerInitError::new("cooboploop", &error)
            })?;
        // Shared strategic registry: one DB-backed instance observed by both
        // the handler tools and the loop runner (registry-split root cause).
        let strategic_registry_arc = Arc::new(Mutex::new(strategic_registry));
        let runtime_adapters = Arc::new(
            crate::scheduler::cooboploop::llm_provider::DefaultRuntimeAdapters::new(
                context.database.as_ref().clone(),
            ),
        );
        // Shared human-action handler (G11 / doc §16 L621): one instance owned
        // by this handler and shared with the loop runner, so all human MCP
        // tools append to the same audit log and get_loop_status reports real
        // history instead of a throwaway handler.
        let human_handler = Arc::new(Mutex::new(
            crate::scheduler::cooboploop::human::HumanActionHandler::new(),
        ));
        {
            let mut handler = match human_handler.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            // G12 (doc §16 L619): wire the app knowledge store — the same
            // Arc<McpContext::knowledge> instance the knowledge MCP tools
            // query — so ProvideKnowledge persists real knowledge items.
            handler.set_knowledge_store(std::sync::Arc::clone(&context.knowledge));
            // Architecture Chapter 12 "Human Approval": wire the shared
            // approval queue so ApproveAction / RejectProposal resolve the
            // real requests the workflow engine's sensitive-action gate
            // submits (consumer side of the producer/consumer pair).
            handler.set_approval_queue(context.approval_queue.clone());
        }
        let capability_registry = crate::scheduler::cooboploop::init(&database_path);
        let capability_registry_arc = Arc::new(Mutex::new(capability_registry));
        // Initialize shared ObjectiveSourceRegistry (§3 / T-COO-40). Built as a
        // plain local and injected below before it is wrapped in the async lock:
        // at construction the registry has single-owner access, so no lock is
        // needed for the injection.
        let mut objective_source_registry =
            crate::scheduler::cooboploop::sources::ObjectiveSourceRegistry::init();
        // Wire cooboploop tool registration
        let mut reg = crate::api::bridge::tools::ToolRegistry::new();
        crate::api::bridge::tools::cooboploop::register_cooboploop_tools(&mut reg);
        let mut policy_reg = PriorityPolicyRegistry::default();
        // Wire current_policy / set_policy by reading and setting
        let current_policy = policy_reg.current_policy();
        let current_display = format!("{:?}", current_policy);
        policy_reg.set_policy(Box::new(
            crate::scheduler::cooboploop::evaluation::ConservativePriorityPolicy,
        ));
        let updated_policy = policy_reg.current_policy();
        let updated_display = format!("{:?}", updated_policy);
        tracing::debug!(
            "Policy wired: current={}, updated={}",
            current_display,
            updated_display
        );
        // Fix 6: share ONE priority-policy registry between the MCP tools and
        // the loop runner so cooboploop_set_priority_policy actually drives
        // autonomous objective selection (select_objective reads the registry
        // the MCP tool writes).
        let policy_registry_arc = Arc::new(Mutex::new(policy_reg));
        // Create the loop runner with its default experience coordinator
        let mut loop_runner = crate::scheduler::cooboploop::loop_runner_engine::LoopRunner::new();
        // Share the single ObjectiveQueue instance between the handler and the
        // loop runner (single in-memory map, one durable backing).
        loop_runner.set_objective_queue(std::sync::Arc::clone(&shared_objective_queue));
        // Share the handler's registries and the app knowledge store with the
        // loop runner so both sides observe a single source of truth.
        loop_runner.set_strategic_registry(std::sync::Arc::clone(&strategic_registry_arc));
        loop_runner.set_capability_registry(std::sync::Arc::clone(&capability_registry_arc));
        // Fix 6: autonomous selection honors the configured priority policy
        // through the shared registry.
        loop_runner.set_priority_policy_registry(Arc::clone(&policy_registry_arc));
        loop_runner.set_knowledge_store(std::sync::Arc::clone(&context.knowledge));
        // Provide the durable experience database so plan() references real
        // past experiences by UUID (Fix 12 / CoObOpLoop.md §15).
        loop_runner.set_experience_database(context.database.as_ref().clone());
        // Wire the APP's experience coordinator into the loop runner (§15).
        // The app coordinator uses the shared ExperienceBus that the EventSubscriber
        // listens to, so loop experiences reach the learning pipeline and get persisted.
        loop_runner.set_experience_coordinator(std::sync::Arc::clone(&context.coordinator));
        // Wire the mission into the loop runner (§19 / T-COO-12). Load the
        // persisted mission first so it survives restarts (Fix 13).
        let mission_store = crate::scheduler::cooboploop::mission::MissionStore::new(
            std::sync::Arc::clone(&context.database),
        );
        let persisted_mission = mission_store.load();
        loop_runner.set_mission(persisted_mission.clone());
        let mission_ref = loop_runner.mission();
        tracing::debug!(mission = %mission_ref, "Mission wired into loop runner");
        // Wire replaceable runtime adapters into the loop runner (Fix 16 / §22).
        // Swapping these adapters changes loop behavior without modifying loop code.
        loop_runner.set_runtime_adapters(std::sync::Arc::clone(&runtime_adapters));
        // Wire the durable opportunity intake store into the loop runner
        // (Fix 14 / CoObOpLoop.md §7 OBSERVE): observe_state counts the pending
        // backlog from this shared store, so the per-cycle snapshot reflects the
        // same opportunity state the get_pending_external_opportunities tool sees.
        loop_runner.set_opportunity_store(std::sync::Arc::clone(&opportunity_store_arc));
        // Wire the skill executor for autonomous skill refinement (§32)
        let skill_executor = std::sync::Arc::clone(&context.skill_executor);
        loop_runner.set_skill_executor(skill_executor);
        tracing::debug!("Skill executor wired into loop runner for autonomous skill refinement");
        // Wire the hardware registry for DB-backed profile persistence (§12 / §22).
        let hardware_registry_arc = Arc::new(Mutex::new(hardware_registry));
        loop_runner.set_hardware_registry(Arc::clone(&hardware_registry_arc));
        tracing::debug!("Hardware registry wired into loop runner for DB persistence");
        // Wire the memory repository into research manager (§11 / Architecture).
        let memory_repo: Arc<dyn crate::memory::repository::MemoryRepository> = Arc::new(
            crate::memory::repository::SqliteMemoryRepository::new((*context.database).clone()),
        );
        // Wire memory repository into loop_runner's research_manager (Section 11).
        loop_runner.set_memory_repository_for_research(Arc::clone(&memory_repo));
        tracing::debug!("Memory repository wired into loop_runner research manager");
        // Wire the 9-tier confidence cascade dependencies into the loop's
        // research manager (Fix 9d / research_engine.md §2) so dispatch_next
        // runs the real cascade instead of the unconditional fallback.
        {
            let mut rm = match loop_runner.research_manager.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            rm.set_knowledge_store(std::sync::Arc::clone(&context.knowledge));
            rm.set_permanent_memory(std::sync::Arc::clone(&context.permanent_memory));
            rm.set_world_model(std::sync::Arc::clone(&context.world_model));
            rm.set_hypothesis_engine(std::sync::Arc::clone(&context.hypothesis_engine));
            rm.set_reflection_engine(std::sync::Arc::clone(&context.reflection));
        }
        tracing::debug!("9-tier cascade dependencies wired into loop research manager");
        // Wire research pipeline for dispatching research objectives (§11).
        let providers = crate::research::adapter_registry::all_providers();
        // Wire the database handle so loop-dispatched research experiences
        // persist (OBSERVATION fix; same pattern as
        // api/bridge/tools/search/research.rs::pipeline_with_memory).
        let pipeline = std::sync::Arc::new(
            crate::research::pipeline::ResearchPipeline::new(providers)
                .with_database(std::sync::Arc::clone(&context.database)),
        );
        loop_runner.set_research_pipeline(Arc::clone(&pipeline));
        tracing::debug!("Research pipeline wired into loop_runner research manager");
        // Set tokio handle for async research dispatch.
        loop_runner.set_tokio_handle(tokio::runtime::Handle::current());
        tracing::debug!("Tokio handle set for async research dispatch");
        // Fix 18a/18i: inject shared runtime references into BOTH objective
        // source registries (handler-side for MCP discovery tools, runner-side
        // for in-cycle collection) so external intake uses the shared capability
        // registry, knowledge-store deduplication, and queue-aware dependencies.
        {
            objective_source_registry.inject_shared_refs(
                Some(std::sync::Arc::clone(&capability_registry_arc)),
                Some(std::sync::Arc::clone(&context.knowledge)),
                Some(std::sync::Arc::clone(&shared_objective_queue)),
            );
            objective_source_registry
                .set_world_model(Some(std::sync::Arc::clone(&context.world_model)));
        }
        loop_runner.inject_shared_objective_source_refs(
            Some(std::sync::Arc::clone(&capability_registry_arc)),
            Some(std::sync::Arc::clone(&context.knowledge)),
            Some(std::sync::Arc::clone(&shared_objective_queue)),
        );
        loop_runner
            .inject_world_model_source_refs(Some(std::sync::Arc::clone(&context.world_model)));
        tracing::debug!(
            "Shared references (incl. world model) injected into objective source providers"
        );
        // Fix F1: the handler's research_manager field holds a clone of the ONE
        // process-wide manager (control_plane::shared_research_manager cell),
        // not a second instance. Every wiring the former duplicate performed
        // (memory repository, capability registry, 9-tier cascade
        // dependencies, research pipeline, tokio handle) already reaches this
        // same manager through the loop_runner setters above, and the
        // cognitive cycle drains it via dispatch_next every cycle — so
        // MCP-created objectives, opportunity-intake knowledge gaps, and
        // PreviousFailure research objectives no longer accumulate undrained.
        let research_manager_arc =
            crate::scheduler::cooboploop::loop_runner_engine::shared_research_manager();
        // Start the autonomous cognitive loop (§20-21) and spawn its background thread.
        // This ensures a single LoopRunner instance that is both MCP-controllable and
        // autonomously running, rather than a separate orphaned instance from App::run.
        //
        // CRITICAL FIX: The background task must NOT hold the Mutex lock while
        // running the continuous loop, otherwise all MCP tool calls will deadlock.
        // Solution: Use std::mem::take to extract the LoopRunner from the Mutex,
        // run the continuous loop with the extracted runner, then restore it.
        // Share the human-action handler with the loop runner (G11) BEFORE
        // start()/spawn: the background task extracts this runner via
        // mem::take, so the shared handler must already be installed to reach
        // the live loop instance.
        loop_runner.set_human_handler(std::sync::Arc::clone(&human_handler));
        loop_runner.start();
        let loop_runner_arc = Arc::new(Mutex::new(loop_runner));

        // Clone the Arc for the background task.
        let runner_for_background = Arc::clone(&loop_runner_arc);
        tokio::task::spawn_blocking(move || {
            // CRITICAL: Extract the LoopRunner from the mutex using std::mem::take.
            // This leaves a default-constructed LoopRunner in place, so MCP tool
            // queries won't deadlock while the background task runs.
            let mut runner = {
                let mut guard = match runner_for_background.lock() {
                    Ok(g) => g,
                    Err(p) => p.into_inner(),
                };
                std::mem::take(&mut *guard)
            };
            // Drop the guard before running the continuous loop

            // Run the continuous loop - this runs until should_continue returns false
            // The LoopRunner is owned here, so no lock is held
            if let Err(e) = runner.run_continuous_sync() {
                tracing::warn!("Continuous cognitive loop error: {e}");
            }
            tracing::info!("Continuous cognitive loop stopped");

            // Restore the LoopRunner to the Arc<Mutex<>> so MCP tools can access it
            if let Ok(mut guard) = runner_for_background.lock() {
                *guard = runner;
            }
        });
        // Share the self-improvement pipeline between handler and loop runner (Fix 8).
        // This ensures the configured modification boundary constrains loop execution.
        let self_improvement_pipeline = Arc::new(Mutex::new(
            crate::scheduler::cooboploop::self_improvement::SelfImprovementPipeline::new(),
        ));
        {
            let mut pipeline = match self_improvement_pipeline.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            // G15 (doc §22 L831): wire the replaceable LLM provider into the
            // shared pipeline too. set_runtime_adapters already wired the
            // runner's own pipeline; whichever instance the live loop ends up
            // using, its GenerateProposal stage can call generate().
            pipeline.set_llm_provider(std::sync::Arc::clone(&runtime_adapters.llm));
            // Fix 4 (spec §11: Research as an Objective): wire the handler's
            // research manager into the shared pipeline so the Research stage
            // persists and dispatches failure-driven research objectives
            // instead of only recording them locally.
            pipeline.set_research_manager(Arc::clone(&research_manager_arc));
        }
        {
            let mut runner_guard = match loop_runner_arc.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            runner_guard.set_self_improvement_pipeline(Arc::clone(&self_improvement_pipeline));
        }

        Ok(Self {
            hardware_registry: Arc::clone(&hardware_registry_arc),
            queue: shared_objective_queue,
            experience_coordinator: std::sync::Arc::clone(&context.coordinator),
            policy_registry: Arc::clone(&policy_registry_arc),
            capability_registry: Arc::clone(&capability_registry_arc),
            objective_source_registry: Arc::new(tokio::sync::Mutex::new(objective_source_registry)),
            loop_runner: loop_runner_arc,
            research_manager: Arc::clone(&research_manager_arc),
            hardware_discovery: Arc::new(Mutex::new(
                crate::scheduler::cooboploop::hardware::HardwareDiscovery::new(),
            )),
            self_improvement_pipeline,
            pending_opportunities: Arc::new(Mutex::new(restored_pending)),
            opportunity_store: opportunity_store_arc,
            strategic_registry: Arc::clone(&strategic_registry_arc),
            mission: Arc::new(Mutex::new(persisted_mission)),
            mission_store,
            runtime_adapters,
            human_handler,
        })
    }
}
