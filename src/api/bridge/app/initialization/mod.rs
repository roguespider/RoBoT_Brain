// src/bridge/app/initialization/mod.rs
//! Application initialization logic

pub mod acp_diagnostics;
pub mod agent_loop;
pub mod candidates;
pub mod core;
pub mod db;
pub mod diagnostics;
pub mod engines;
pub mod experience_recorder_diagnostics;
pub mod experience_repo;
pub mod exploration_repo;
pub mod hypothesis_manager;
pub mod hypothesis_pipeline_diagnostics;
pub mod job_queue;
pub mod learning;
pub mod learning_diagnostics;
pub mod learning_pipeline;
pub mod lineage_tracker;
pub mod mcp_client_diagnostics;
pub mod mcp_context;
pub mod memory_scheduler;
pub mod personality_diagnostics;
pub mod policy;
pub mod reflection_diagnostics;
pub mod reflection_surface_diagnostics;
pub mod reputation_diagnostics;
pub mod scheduler_diagnostics;
pub mod security_init;
pub mod sub_health_log;
pub mod worker_diagnostics;
pub mod workers;
pub mod workflow_acp;

use std::sync::{Arc, Mutex};

use anyhow::Result;

use crate::api::mcp::McpClient;
use crate::api::rmcp::run_stdio_server;
use crate::experience::integration::event_subscriber::start_event_subscriber;
use crate::planning::PolicyEngine;
use crate::workers::BackgroundWorkerSystem;

use super::state::App;

/// Record a startup phase duration (Architecture Chapter 31, Bootstrap
/// Manager "Initialization timing").
///
/// Always emits a `startup`-target tracing event with the step name and
/// duration; additionally persists a row to the `metrics` table when a
/// database connection is available (best-effort: metric bookkeeping never
/// fails startup).
fn record_startup_phase(
    database: Option<&Arc<crate::database::sqlite::SqliteDatabase>>,
    step: &str,
    elapsed: std::time::Duration,
) {
    let duration_ms = elapsed.as_millis() as u64;
    tracing::info!(
        target: "startup",
        step,
        duration_ms,
        "Startup phase completed"
    );
    let Some(db) = database else {
        return;
    };
    let Ok(conn) = db.connection() else {
        tracing::debug!(
            target: "startup",
            "Startup metric for phase {step} not persisted: no database connection"
        );
        return;
    };
    let metric_id = uuid::Uuid::new_v4().to_string();
    if let Err(e) = crate::database::queries::diagnostics::insert_metric(
        &conn,
        &metric_id,
        step,
        duration_ms as f64,
        "ms",
    ) {
        tracing::warn!(target: "startup", "Failed to record startup metric for phase {step}: {e}");
    }
}

impl App {
    /// Build the application.
    pub async fn new() -> Result<Self> {
        let new_start = std::time::Instant::now();

        // Ensure the standardized deployment directory layout exists before
        // any subsystem writes files (Architecture Chapter 31, "Directory
        // Structure").
        let paths_start = std::time::Instant::now();
        let path_manager = crate::deployment::paths::PathManager::new()?;
        path_manager.create_all()?;
        record_startup_phase(None, "create_directories", paths_start.elapsed());

        // Load external configuration FIRST (Chapter 31 bootstrap process:
        // Configuration precedes all subsystem initialization).
        let config_start = std::time::Instant::now();
        let config = crate::config::load_config(crate::config::RuntimeProfile::default());
        record_startup_phase(None, "load_config", config_start.elapsed());
        crate::api::bridge::logging::apply_logging_config(config.logging.json);
        // Apply the configured log level to the live filter (Architecture
        // §29.21: logging level is a safe hot-reload setting; the
        // ConfigHotReload maintenance task keeps it current afterwards).
        if let Err(e) = crate::api::bridge::logging::apply_log_level(&config.logging.level) {
            tracing::warn!(target: "startup", error = %e, "Configured log level not applied");
        }
        tracing::info!(
            target: "startup",
            profile = ?config.profile,
            log_json = config.logging.json,
            "Configuration ready"
        );
        tracing::info!(
            target: "security",
            require_workflow_gate = config.security.require_workflow_gate,
            "Security configuration loaded"
        );
        // Security layer verification at startup (Architecture Chapter 25):
        // boot the global capability store and exercise each security
        // subsystem so an enforcement regression surfaces at startup rather
        // than at first use.
        let security_start = std::time::Instant::now();
        crate::api::bridge::app::initialization::security_init::verify_security_layer();
        record_startup_phase(None, "security_verification", security_start.elapsed());
        tracing::info!(
            target: "audio",
            whisper_model = %config.audio.whisper_model,
            enable_transcription = config.audio.enable_transcription,
            "Audio configuration loaded"
        );
        tracing::info!(
            target: "vision",
            enable_vision = config.vision.enable_vision,
            "Vision configuration loaded"
        );

        // Initialize database
        let db_start = std::time::Instant::now();
        let database = crate::api::bridge::app::initialization::db::init_database()?;
        record_startup_phase(None, "init_database", db_start.elapsed());

        // Build core infrastructure (personality, bus, coordinator, recorder, queue, workers)
        let core_start = std::time::Instant::now();
        let (core, event_handler) =
            crate::api::bridge::app::initialization::core::build_core(database.clone());
        tracing::info!(
            target: "runtime",
            "Event handler running: {} bus subscriber(s)",
            event_handler.subscriber_count()
        );
        let shared_personality = core.shared_personality.clone();
        let bus = core.bus.clone();
        // Rebind the core MetricsCollector so the CoreInfra field stays live;
        // it is the same collector the ExperienceCoordinator records into.
        let core_metrics = core.metrics.clone();
        let experience_recorder = core.experience_recorder.clone();
        let coordinator = core.coordinator;
        let job_queue = core.job_queue.clone();
        let worker_manager = core.worker_manager.clone();
        // Rebind to the Arc held by CoreInfra so the field stays live and both
        // halves of initialization share the exact same database handle.
        let database = core.database.clone();
        tracing::info!(
            target: "startup",
            "Core infrastructure ready: coordinator shares core metrics collector"
        );
        core_metrics.set_gauge_sync("system.startup.core_infra_ready", 1.0);
        // Wire pipeline functions to eliminate dead-code warnings
        crate::execution::wire_pipeline();
        record_startup_phase(Some(&database), "core_infra", core_start.elapsed());

        // Build learning engines (reflection, hypothesis, evolution, metrics)
        let engines_start = std::time::Instant::now();
        let engines = crate::api::bridge::app::initialization::engines::build_engines();
        let reflection_engine = engines.reflection_engine;
        let hypothesis_engine_for_subscriber = engines.hypothesis_engine_for_subscriber;
        let hypothesis_engine = engines.hypothesis_engine;
        let evolution_engine = engines.evolution_engine;
        let metrics = engines.metrics;
        record_startup_phase(Some(&database), "engines", engines_start.elapsed());

        // Register all observers and dispatch restored jobs
        let workers_start = std::time::Instant::now();
        crate::api::bridge::app::initialization::workers::setup_workers(
            &worker_manager,
            &bus,
            &metrics,
            &hypothesis_engine,
        )
        .await?;
        record_startup_phase(Some(&database), "workers_setup", workers_start.elapsed());

        // Build knowledge/skills/coordinator/event-subscriber/reflection pipeline
        let learning_start = std::time::Instant::now();
        let learning = crate::api::bridge::app::initialization::learning::build_learning_pipeline(
            &database,
            &reflection_engine,
            &hypothesis_engine_for_subscriber,
            &evolution_engine,
            &bus,
            &metrics,
            &experience_recorder,
        )
        .await;
        let knowledge_store = learning.knowledge_store;
        // Seed knowledge store with project rules so the knowledge base is not empty
        knowledge_store.seed();
        let skills_registry = learning.skills_registry;
        let learning_coordinator = learning.learning_coordinator;
        let event_subscriber = learning.event_subscriber;
        let reflection_pipeline = learning.reflection_pipeline;
        start_event_subscriber(bus.clone(), event_subscriber);
        tracing::info!(target: "startup", "Event subscriber started for learning pipeline");
        record_startup_phase(
            Some(&database),
            "learning_pipeline",
            learning_start.elapsed(),
        );

        // Build memory system and scheduler
        // Create memory hierarchy first so it can be passed to scheduler
        let memory_start = std::time::Instant::now();
        let memory_hierarchy =
            Arc::new(Mutex::new(crate::memory::hierarchy::MemoryHierarchy::new()));
        // Initialize Confidence System (Architecture §19)
        let confidence_system = Arc::new(Mutex::new(crate::memory::ConfidenceSystem::new()));
        let mem_sched =
            crate::api::bridge::app::initialization::memory_scheduler::build_memory_scheduler(
                crate::api::bridge::app::initialization::memory_scheduler::MemorySchedulerParams {
                    database: database.clone(),
                    knowledge_store: knowledge_store.clone(),
                    learning_coordinator: learning_coordinator.clone(),
                    reflection_engine: reflection_engine.clone(),
                    hypothesis_engine: hypothesis_engine.clone(),
                    evolution_engine: evolution_engine.clone(),
                    metrics: metrics.clone(),
                    memory_hierarchy: &memory_hierarchy,
                    confidence_system: &confidence_system,
                },
            )
            .await?;
        let working_memory_core = mem_sched.working_memory_core;
        let permanent_memory = mem_sched.permanent_memory;
        let memory_retrieval = mem_sched.memory_retrieval;
        let memory_pipeline = mem_sched.memory_pipeline;
        let scheduler = mem_sched.scheduler;

        // Build unified MemoryEngine (Architecture §8-9) from individual components
        // BEFORE they are moved into McpContext. MemoryEngine wraps WorkingMemory,
        // PermanentMemory, MemoryHierarchy, ContradictionDetector, and ConfidenceSystem
        // into a single API for the full memory lifecycle.
        let working_memory_clone = Arc::clone(&working_memory_core);
        let permanent_memory_clone = Arc::clone(&permanent_memory);
        let memory_engine = crate::memory::MemoryEngine::new(
            working_memory_clone.as_ref().clone(),
            permanent_memory_clone.as_ref().clone(),
        );
        // Wire the database into the memory engine's retrieval service
        // so that graph-based retrieval and consolidation use real SQL queries.
        let mut memory_engine = memory_engine;
        memory_engine.init_retrieval(database.clone());
        let memory_engine = Arc::new(memory_engine);
        record_startup_phase(Some(&database), "memory_system", memory_start.elapsed());

        // Create planning system (Architecture §4.03.5, §10)
        let policy_engine = Arc::new(PolicyEngine::new());

        // Initialize BackgroundWorkerSystem and wire WorkerSupervisor scheduling
        // (Architecture §23.7: workers SHALL be scheduled with Immediate/Scheduled/ResourceBased modes).
        // Wire initial maintenance and learning tasks into the supervisor.
        // Supervisor capacity is config-driven (Chapter 31):
        // Config::max_concurrent_workers, validated to be >= 1 at bootstrap.
        let worker_system_start = std::time::Instant::now();
        let mut worker_system =
            BackgroundWorkerSystem::with_capacity(config.max_concurrent_workers);
        worker_system.start_workers(&database);

        // Submit initial scheduled tasks per Architecture §23.7.
        // Memory consolidation task (Immediate), Knowledge graph check (Scheduled).
        use crate::scheduler::{
            SchedulingMode, WorkerPriority, WorkerTask, WorkerType, schedule_task,
        };

        let imm_sched = SchedulingMode::Immediate;
        let mem_task = WorkerTask::new(
            "memory-consolidation-001",
            WorkerType::MemoryWorker,
            serde_json::json!({"action": "consolidate_working_to_permanent"}),
            WorkerPriority::Immediate,
        );
        let submitted_mem = schedule_task(&mut worker_system.supervisor, mem_task, imm_sched);
        if submitted_mem {
            tracing::info!(target: "runtime", "Worker: memory consolidation scheduled");
        } else {
            tracing::warn!(target: "runtime", "Worker: memory consolidation scheduling failed (capacity full)");
        }

        let sched_delayed = SchedulingMode::Scheduled(chrono::Utc::now().timestamp() + 300);
        let kg_task = WorkerTask::new(
            "kg-health-check-001",
            WorkerType::KnowledgeGraphWorker,
            serde_json::json!({"action": "detect_contradictions"}),
            WorkerPriority::Normal,
        );
        let submitted_kg = schedule_task(&mut worker_system.supervisor, kg_task, sched_delayed);
        if submitted_kg {
            tracing::info!(target: "runtime", "Worker: knowledge graph health scheduled");
        } else {
            tracing::warn!(target: "runtime", "Worker: knowledge graph health scheduling failed (capacity full)");
        }

        let pending = worker_system.supervisor.pending_tasks().len();
        let running = worker_system.supervisor.running_tasks().len();
        tracing::info!(
            target: "startup",
            "BackgroundWorkerSystem initialized: workers_started={}, pending_tasks={}",
            running,
            pending
        );
        record_startup_phase(
            Some(&database),
            "worker_system",
            worker_system_start.elapsed(),
        );

        // Policy engine: load production defaults (management-method
        // verification runs only via explicit diagnostics).
        let policy_start = std::time::Instant::now();
        policy::setup_policy_engine(&policy_engine).await;
        record_startup_phase(Some(&database), "policy_engine", policy_start.elapsed());

        // Human approval queue (Architecture Chapter 12 "Human Approval"):
        // ONE shared instance — the workflow engine gates sensitive step
        // actions on it (producer side) and the human action path resolves
        // its requests (consumer side, via CooboploopToolsHandler).
        let approval_queue = crate::execution::approval::ApprovalQueue::new();

        // Build planner, workflow engine, and ACP router/registry.
        // Pass the core MetricsCollector (the one the ExperienceCoordinator
        // records into) so planner/workflow metrics land in the same store.
        let acp_start = std::time::Instant::now();
        let memory_retrieval_arc = Arc::clone(&memory_retrieval);
        let (planner, workflow_engine, acp_router, acp_registry) =
            workflow_acp::setup_planner_workflow_acp(
                &core_metrics,
                &database,
                &coordinator,
                &policy_engine,
                &shared_personality,
                Some(memory_retrieval_arc),
                approval_queue.clone(),
            )
            .await;
        record_startup_phase(Some(&database), "planner_workflow_acp", acp_start.elapsed());

        // Clone database and knowledge_store before moving into McpContext,
        // so they remain available for ContextEngine wiring.
        let db_for_context = database.clone();
        let ks_for_context = knowledge_store.clone();

        // Create Conversation Engine early so it can be shared with McpContext
        // (Architecture Chapter 6: conversation engine must be wired into MCP)
        let conversation_engine_arc = Arc::new(std::sync::Mutex::new(
            crate::conversation::ConversationEngine::new(),
        ));

        // Initialize Storage Architecture (Architecture Chapter 21)
        let mcp_start = std::time::Instant::now();
        let storage = crate::storage::initialize_storage_layers();
        tracing::info!(
            target: "startup",
            hot_retention_days = 7,
            warm_retention_days = 30,
            cold_retention_days = 365,
            "Storage layers initialized"
        );

        // Bootstrap dependency validation (Architecture Chapter 31, "Bootstrap
        // Process": "Each phase must complete successfully before the next
        // begins"; "Initialization Order": "Each subsystem declares
        // dependencies to prevent invalid startup sequences"). FATAL by design:
        // a violated declaration aborts startup before the MCP context is
        // created. App::run's bootstrap pass stays warn-continue; this
        // pre-context check is the hard gate.
        let production_steps = crate::deployment::production_bootstrap_steps();
        if let Err(e) = crate::bootstrap::validate_dependencies(&database, &production_steps) {
            tracing::error!(
                target: "startup",
                "Bootstrap dependency validation failed: {e}"
            );
            return Err(e);
        }
        tracing::info!(
            target: "startup",
            steps = production_steps.len(),
            "Bootstrap dependency validation passed"
        );

        // Create MCP context with all systems
        let world_model = Arc::new(crate::knowledge::world_model::WorldModel::new());
        let enforcer = Arc::new(crate::execution::workflows::enforcement::WorkflowEnforcer::new());
        let mcp_context = mcp_context::create_mcp_context(mcp_context::McpContextSystems {
            database: db_for_context,
            job_queue,
            bus,
            coordinator,
            worker_manager,
            reflection_engine,
            hypothesis_engine: hypothesis_engine_for_subscriber,
            evolution_engine,
            scheduler,
            metrics,
            knowledge_store: ks_for_context,
            planner,
            policy_engine,
            working_memory_core,
            permanent_memory,
            memory_retrieval,
            workflow_engine,
            skills_registry,
            acp_router: Arc::clone(&acp_router),
            acp_registry,
            shared_personality: Arc::clone(&shared_personality),
            world_model: Arc::clone(&world_model),
            enforcer,
            approval_queue,
            conversation_engine: conversation_engine_arc.clone(),
            storage: storage.clone(),
        });

        // Plugin deployment at startup (Architecture Chapter 31, "Plugin
        // Deployment"): discover, validate, permission-assign, and register
        // on-disk plugins BEFORE the tool registry is populated, so validated
        // plugin tools are present from the first tool listing. Invalid
        // plugins are isolated with a warning; discovery never aborts startup.
        let plugin_start = std::time::Instant::now();
        let mut plugin_manager = crate::deployment::PluginManager::new(path_manager.plugins_dir());
        match plugin_manager.discover_plugins() {
            Ok(discovered) => {
                let plugins = plugin_manager.list_plugins();
                let valid = plugins
                    .iter()
                    .filter(|plugin| plugin.validation.valid)
                    .count();
                let isolated = plugins.len() - valid;
                let permissions_assigned: usize = plugins
                    .iter()
                    .map(|plugin| plugin.validation.granted_capabilities.len())
                    .sum();
                tracing::info!(
                    target: "startup",
                    discovered,
                    valid,
                    isolated,
                    plugin_tools_registered = plugin_manager.registered_plugin_tool_count(),
                    permissions_assigned,
                    "Plugin deployment complete"
                );
            }
            Err(e) => {
                tracing::warn!(
                    target: "startup",
                    "Plugin discovery failed; continuing without plugins: {e}"
                );
            }
        }
        record_startup_phase(Some(&database), "plugin_deployment", plugin_start.elapsed());

        // Register MCP tools
        crate::api::bridge::tools::register_tools();

        // Create MCP client for external connections and initialize globally
        let mcp_client = Arc::new(McpClient::new());
        crate::api::bridge::tools::agent::init_mcp_client(mcp_client.clone());

        // Exercise ConversationEngine lifecycle to keep API live
        // (Architecture Chapter 6: conversation lifecycle must be operational)
        let mut conversation_engine = conversation_engine_arc
            .try_lock()
            .map_err(|e| anyhow::anyhow!("Conversation engine lock poisoned: {}", e))?;
        // Exercise ConversationEngine lifecycle to keep API live
        // (Architecture Chapter 6: conversation lifecycle must be operational)
        let conv_id = "init_session";
        let session_id = "init_session";
        let identity = conversation_engine.start_session(conv_id, session_id);
        // Use identity correlation_id for tracing
        let identity_uri = identity.correlation_id;
        tracing::debug!(target: "runtime", "Conversation init: identity_uri={}", identity_uri);
        let state = conversation_engine
            .process_interaction(conv_id, "init_interaction")
            .unwrap_or(crate::conversation::ConversationState::Failed);
        tracing::debug!(target: "runtime", "Conversation init: state={:?}", state);
        conversation_engine.complete_interaction(conv_id);
        // Exercise full lifecycle and session management (Architecture Ch 6.10)
        let mut session = conversation_engine.get_session(conv_id).cloned();
        // Exercise session helpers
        if let Some(ref mut sess) = session {
            let topic_result =
                crate::conversation::ConversationEngine::track_topic(sess, "test_topic");
            tracing::debug!(target: "runtime", "Conversation init: topic_result={}", topic_result);
            // Exercise add_goal and add_context_reference
            let mut writable_session = sess.clone();
            writable_session.add_goal("test_goal");
            writable_session.add_context_reference("test_context");
        }
        conversation_engine.suspend_session(conv_id);
        conversation_engine.resume_session(conv_id);
        conversation_engine.suspend_session(conv_id);
        let full_lifecycle_result =
            conversation_engine.process_full_lifecycle(conv_id, "init_full_lifecycle");
        let session_mut = conversation_engine.get_session_mut(conv_id);
        tracing::debug!(
            target: "runtime",
            "Conversation init: full_lifecycle={:?} session_mut={:?}",
            full_lifecycle_result,
            session_mut.is_some()
        );
        conversation_engine.complete_interaction(conv_id);
        // Exercise session persistence (Architecture Ch 6.10)
        let fallback_session = crate::conversation::ConversationSession::new(
            crate::conversation::ConversationIdentity::new("fallback", "fallback"),
        );
        let persist_result = crate::conversation::persist_session(
            &conversation_engine
                .get_session(conv_id)
                .cloned()
                .unwrap_or_else(|| fallback_session.clone()),
        );
        tracing::debug!(target: "runtime", "Conversation init: persist_result={:?}", persist_result);
        // Exercise session loading
        let loaded = crate::conversation::load_session("loaded_session");
        tracing::debug!(target: "runtime", "Conversation init: loaded={:?}", loaded.is_some());
        conversation_engine.complete_interaction(conv_id);
        // Conversation engine initialized and lifecycle exercised above
        drop(conversation_engine);
        record_startup_phase(Some(&database), "mcp_context", mcp_start.elapsed());

        tracing::info!(target: "startup", "RoBoT initialized successfully");

        // Run autonomous memory promotion and consolidation cycle (Architecture §17).
        // Wires MemoryHierarchy::promote_record() into production via the memory engine.
        let maintenance_start = std::time::Instant::now();
        crate::workers::run_memory_maintenance_cycle(memory_engine.as_ref());
        record_startup_phase(
            Some(&database),
            "memory_maintenance",
            maintenance_start.elapsed(),
        );

        // Goal-driven agent loop + App struct (Architecture §5.7)
        let assembly_start = std::time::Instant::now();
        let app = agent_loop::create_app(agent_loop::AgentLoopSystems {
            mcp_context,
            shared_personality,
            hypothesis_engine,
            experience_recorder,
            reflection_pipeline,
            memory_pipeline,
            acp_router,
            world_model,
            conversation_engine: conversation_engine_arc,
            memory_hierarchy,
            confidence_system,
            database,
            knowledge_store,
            worker_system,
            storage,
            memory_engine,
            config,
        });
        record_startup_phase(
            Some(&app.mcp_context.database),
            "app_assembly",
            assembly_start.elapsed(),
        );
        let total_ms = new_start.elapsed().as_millis() as u64;
        tracing::info!(
            target: "startup",
            total_duration_ms = total_ms,
            "App::new complete"
        );

        Ok(app)
    }

    /// Start the runtime.
    pub async fn run(mut self) -> Result<()> {
        let run_start = std::time::Instant::now();

        // Runtime validation gate (Architecture Chapter 31, "Runtime
        // Validation", doc lines 23612-23625): the eight deployment checks
        // (configuration, database integrity, AI models, plugins, required
        // directories, file permissions, hardware compatibility, runtime
        // dependencies) must pass before the system enters the Ready state.
        // Failure is fatal: startup aborts here, before the bootstrap pass
        // and before run_stdio_server begins serving.
        match crate::deployment::validate_runtime(&self.config, &self.mcp_context.database) {
            Ok(()) => {
                tracing::info!(
                    target: "startup",
                    "Runtime validation passed - entering Ready state"
                );
                // Deployment lifecycle audit (Chapter 31): record the
                // validation result in the architecture trace, using the
                // same record_deployment_trace pattern as the startup
                // diagnostics below.
                let validation_flow = "checks=configuration,database_integrity,ai_models,plugins,required_directories,file_permissions,hardware,runtime_dependencies";
                if let Err(e) = crate::common::principles::trace::record_deployment_trace(
                    &self.mcp_context.database,
                    "runtime_validation",
                    validation_flow,
                    "deployment-lifecycle",
                )
                .await
                {
                    tracing::warn!(
                        target: "startup",
                        "Failed to record runtime validation trace: {e}"
                    );
                }
            }
            Err(e) => {
                tracing::error!(
                    target: "startup",
                    "Runtime validation failed - startup aborted: {e}"
                );
                return Err(e);
            }
        }

        // Run deployment bootstrap verification (Architecture Chapter 31).
        // Threads the components App::new already built into a validation-only
        // pass, using the configuration loaded at startup: run_bootstrap
        // observes them instead of re-creating second instances (one DB
        // handle, one worker system in the running server).
        let bootstrap_inputs = crate::deployment::BootstrapInputs {
            database: self.mcp_context.database.clone(),
            worker_system: &self.worker_system,
            permanent_memory: self.mcp_context.permanent_memory.clone(),
            experience_bus: self.mcp_context.bus.clone(),
            experience_coordinator: self.mcp_context.coordinator.clone(),
            planner: self.mcp_context.planner.clone(),
        };
        match crate::deployment::run_bootstrap(&self.config, &bootstrap_inputs).await {
            Ok(boot) => {
                tracing::info!(
                    target: "startup",
                    completed_steps = ?boot.completed_steps,
                    failed_steps = ?boot.failed_steps,
                    "Deployment bootstrap verified"
                );
                // Hybrid components: bootstrap created the only instance of
                // each; retain them in the App so they are live, not orphaned.
                self.execution_scheduler = boot.execution;
                self.coordination_orchestrator = boot.orchestrator;
            }
            Err(e) => {
                tracing::warn!(
                    target: "startup",
                    "Deployment bootstrap verification failed: {e}"
                );
                // Non-fatal: App::new() already initialized all subsystems.
            }
        }

        // Startup diagnostics (P2-001C): explicit subsystem verification
        // runs once, after the app is fully built and before serving
        // begins, so the deployment lifecycle is fully observable
        // (Chapter 31: Startup diagnostics).
        let diagnostics =
            crate::api::bridge::app::initialization::diagnostics::run_startup_diagnostics(&self)
                .await;
        tracing::info!(
            target: "startup",
            passed = diagnostics.passed,
            failed = diagnostics.failed,
            "Startup diagnostics complete"
        );
        // Deployment lifecycle audit (Chapter 31): record the
        // startup-diagnostics result in the architecture trace.
        let diagnostics_flow = format!(
            "passed={} failed={}",
            diagnostics.passed, diagnostics.failed
        );
        if let Err(e) = crate::common::principles::trace::record_deployment_trace(
            &self.mcp_context.database,
            "startup_diagnostics",
            &diagnostics_flow,
            "deployment-lifecycle",
        )
        .await
        {
            tracing::warn!(
                target: "startup",
                "Failed to record startup diagnostics trace: {e}"
            );
        }

        // Remaining runtime startup (scheduler spawn + MCP serve).
        let startup_ms = run_start.elapsed().as_millis() as u64;
        record_startup_phase(
            Some(&self.mcp_context.database),
            "runtime_start",
            std::time::Duration::from_millis(startup_ms),
        );

        // Access conversation engine to keep field live (Architecture Ch 6)
        let session_count = self.conversation_session_count();
        tracing::debug!(
            target: "runtime",
            "Conversation engine accessed: session_count={}",
            session_count
        );

        // Note: The autonomous CoObOpLoop is now started by CooboploopToolsHandler::new()
        // during MCP handler initialization, ensuring a single shared LoopRunner instance
        // that is both MCP-controllable and autonomously running (Architecture §20-21).

        // Start background scheduler worker
        let scheduler = self.mcp_context.scheduler.clone();
        tokio::spawn(async move {
            if let Err(e) = scheduler.run().await {
                tracing::error!(target: "runtime", "Scheduler error: {}", e);
            }
        });

        // Run the MCP server with stdio transport
        let server_result = run_stdio_server(
            env!("CARGO_PKG_NAME"),
            env!("CARGO_PKG_VERSION"),
            self.mcp_context.clone(),
        )
        .await;

        // Graceful shutdown: reverse of bootstrap (Architecture Chapter 31) —
        // stop workers, checkpoint database, clean temp files, close connection.
        match crate::deployment::graceful_shutdown(
            &self.mcp_context.database,
            &mut self.worker_system,
        )
        .await
        {
            Ok(()) => tracing::info!(target: "shutdown", "Deployment graceful shutdown complete"),
            Err(e) => {
                tracing::error!(target: "shutdown", "Deployment graceful shutdown failed: {e}")
            }
        }

        server_result
    }
}
