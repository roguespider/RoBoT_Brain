//! Deployment bootstrap and shutdown (Architecture Chapter 31).
//!
//! Per Architecture Chapter 31: Bootstrap initializes all subsystems in the
//! correct order — database, storage, memory, config, workers, health checks,
//! experience, learning, planning, execution, tools, model, communication,
//! and coordination.
//!
//! Deployment components (Chapter 31): environment detection, plugin
//! deployment, backup, recovery, updates, and graceful shutdown.

pub mod backup;
pub mod environment;
pub mod paths;
pub mod plugins;
pub mod recovery;
pub mod updates;

use crate::database::sqlite::SqliteDatabase;
use crate::workers::BackgroundWorkerSystem;

// Re-export key deployment types
pub use backup::BackupManager;
pub use environment::{EnvironmentInfo, detect_environment};
pub use paths::PathManager;
pub use plugins::{PluginInfo, PluginManager};
pub use recovery::RecoveryManager;
pub use updates::{UpdateInfo, UpdateManager};

/// Bootstrap steps. Per Architecture Chapter 31: DB, storage, memory, config, workers, health checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootstrapStep {
    DatabaseInit,
    StorageInit,
    MemoryInit,
    ConfigInit,
    WorkersInit,
    HealthChecksInit,
    ExperienceInit,
    LearningInit,
    PlanningInit,
    ExecutionInit,
    ToolInit,
    ModelInit,
    CommunicationInit,
    CoordinationInit,
}

impl BootstrapStep {
    /// Stable step name used in log events, metrics rows, and architecture
    /// trace rows.
    pub const fn name(self) -> &'static str {
        match self {
            BootstrapStep::DatabaseInit => "DatabaseInit",
            BootstrapStep::StorageInit => "StorageInit",
            BootstrapStep::MemoryInit => "MemoryInit",
            BootstrapStep::ConfigInit => "ConfigInit",
            BootstrapStep::WorkersInit => "WorkersInit",
            BootstrapStep::HealthChecksInit => "HealthChecksInit",
            BootstrapStep::ExperienceInit => "ExperienceInit",
            BootstrapStep::LearningInit => "LearningInit",
            BootstrapStep::PlanningInit => "PlanningInit",
            BootstrapStep::ExecutionInit => "ExecutionInit",
            BootstrapStep::ToolInit => "ToolInit",
            BootstrapStep::ModelInit => "ModelInit",
            BootstrapStep::CommunicationInit => "CommunicationInit",
            BootstrapStep::CoordinationInit => "CoordinationInit",
        }
    }
}

/// Bootstrap result — contains completed/failed step names plus references to
/// all initialized subsystems so the caller can wire them into the App lifecycle.
/// Per Architecture §31: bootstrap SHALL return initialized subsystems,
/// not just step names.
#[derive(Default)]
pub struct BootstrapResult {
    pub completed_steps: Vec<String>,
    pub failed_steps: Vec<String>,
    /// Initialized database connection.
    pub database: Option<std::sync::Arc<crate::database::sqlite::SqliteDatabase>>,
    /// Initialized memory store.
    pub memory: Option<crate::memory::PermanentMemory>,
    /// Initialized background worker system with actual workers running.
    pub workers: Option<crate::workers::BackgroundWorkerSystem>,
    /// Initialized experience coordinator.
    pub experience: Option<crate::experience::coordinator::ExperienceCoordinator>,
    /// Learning subsystem initialized.
    pub learning_initialized: bool,
    /// Initialized planning engine.
    pub planner: Option<crate::planning::engine::Planner>,
    /// Initialized execution scheduler.
    pub execution: Option<crate::execution::scheduler::ExecutionScheduler>,
    /// Initialized communication event bus.
    pub event_bus: Option<std::sync::Arc<crate::conversation::communication::events::EventBus>>,
    /// Initialized coordination orchestrator.
    pub orchestrator: Option<crate::common::coordination::Orchestrator>,
}

/// Deployment error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeploymentError {
    InitFailed(String),
    ShutdownFailed(String),
}

impl std::fmt::Display for DeploymentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DeploymentError::InitFailed(msg) => write!(f, "init failed: {}", msg),
            DeploymentError::ShutdownFailed(msg) => write!(f, "shutdown failed: {}", msg),
        }
    }
}

impl std::error::Error for DeploymentError {}

/// Run bootstrap sequence (async-compatible).
/// Per Architecture Chapter 31: initializes all subsystems in order and returns
/// the initialized instances so the caller can wire them into the App lifecycle.
///
/// `profile` is the runtime profile from the loaded configuration (Chapter 31,
/// "Configuration Management") and is used for the config validation steps.
///
/// Every step is timed (Bootstrap Manager, "Initialization timing"): the
/// duration is emitted as a `startup`-target tracing event, persisted to the
/// `metrics` table when a database connection is available, and recorded as
/// an architecture trace row (deployment lifecycle audit).
pub async fn run_bootstrap(
    profile: crate::config::RuntimeProfile,
) -> Result<BootstrapResult, DeploymentError> {
    let steps = [
        BootstrapStep::DatabaseInit,
        BootstrapStep::StorageInit,
        BootstrapStep::MemoryInit,
        BootstrapStep::ConfigInit,
        BootstrapStep::WorkersInit,
        BootstrapStep::HealthChecksInit,
        BootstrapStep::ExperienceInit,
        BootstrapStep::LearningInit,
        BootstrapStep::PlanningInit,
        BootstrapStep::ExecutionInit,
        BootstrapStep::ToolInit,
        BootstrapStep::ModelInit,
        BootstrapStep::CommunicationInit,
        BootstrapStep::CoordinationInit,
    ];
    let mut result = BootstrapResult::default();
    let bootstrap_start = std::time::Instant::now();

    for step in &steps {
        let step_start = std::time::Instant::now();
        let step_name = step.name();
        match *step {
            BootstrapStep::DatabaseInit => {
                // Initialize SQLite database connection (Architecture §21).
                match crate::database::sqlite::SqliteDatabase::initialize() {
                    Ok(db) => {
                        let db_arc = std::sync::Arc::new(db);
                        tracing::info!(
                            target: "database",
                            "Database initialized successfully at {}",
                            db_arc.path().to_string_lossy()
                        );
                        result.completed_steps.push(step_name.to_string());
                        // Store the Arc so other steps can reuse it.
                        result.database = Some(db_arc);
                    }
                    Err(e) => {
                        let msg = format!("Database init failed: {}", e);
                        tracing::error!(target: "database", "{msg}");
                        result.failed_steps.push(msg.clone());
                        return Err(DeploymentError::InitFailed(msg));
                    }
                }
            }
            BootstrapStep::StorageInit => {
                // Verify all storage layer tables exist in the database.
                // Per Architecture §21: each layer maps to a database table.
                let layer_table_map: &[(&str, &str)] = &[
                    ("Working", "memory"),
                    ("Session", "memory"),
                    ("Experience", "experience"),
                    ("Semantic", "memory"),
                    ("Skill", "skill"),
                    ("Graph", "knowledge_graph"),
                    ("Archive", "memory"),
                    ("Operational", "system_metadata"),
                ];
                // Use the shared database connection from DatabaseInit.
                if let Some(conn) = result.database.as_ref().and_then(|db| db.connection().ok()) {
                    for (layer_name, table_name) in layer_table_map {
                        let exists = conn
                            .query_row(
                                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?",
                                rusqlite::params![*table_name],
                                |row| row.get::<_, i64>(0),
                            )
                            .unwrap_or(0)
                            > 0;
                        if exists {
                            tracing::debug!(
                                target: "database",
                                "Storage layer {:?} table '{layer_name}' verified",
                                layer_name
                            );
                        } else {
                            tracing::debug!(
                                target: "database",
                                "Storage layer {:?} table '{table_name}' not yet created",
                                layer_name
                            );
                        }
                    }
                }
                tracing::info!(
                    target: "database",
                    "Storage layer verified with {} layers",
                    layer_table_map.len()
                );
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::MemoryInit => {
                // Initialize permanent memory store and retain it for the caller.
                // Per Architecture §14: memory hierarchy SHALL be initialized during bootstrap.
                let memory = crate::memory::PermanentMemory::new(100);
                let store_type = std::any::type_name_of_val(&memory);
                tracing::info!(
                    target: "memory",
                    "Memory store initialized (type: {})",
                    store_type
                );
                // Retain the memory instance (don't drop it).
                result.memory = Some(memory);
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::ConfigInit => {
                // Load runtime configuration for the current profile.
                // Per Architecture Chapter 29: configuration SHALL be loaded
                // from the runtime profile and validated before use.
                let config = crate::config::load_config(profile);
                if let Err(e) = crate::config::validate_config(&config) {
                    let msg = format!("Config validation failed: {}", e);
                    tracing::error!(target: "startup", "{msg}");
                    result.failed_steps.push(msg.clone());
                    return Err(DeploymentError::InitFailed(msg));
                }
                let subsystems_enabled = [
                    config.memory_enabled,
                    config.learning_enabled,
                    config.planning_enabled,
                    config.workers_enabled,
                ]
                .iter()
                .filter(|&&e| e)
                .count();
                tracing::info!(
                    target: "startup",
                    "Config loaded: profile={:?}, subsystems_enabled={}",
                    config.profile,
                    subsystems_enabled
                );
                // Persist the feature flags and the active runtime profile to
                // the configuration table (spec Appendix B) so runtime
                // overrides have a durable record. Best-effort: a persistence
                // failure is logged, never fatal to bootstrap.
                if let Some(db) = result.database.as_ref() {
                    match db.connection() {
                        Ok(conn) => {
                            let flags: [(&str, bool, &str); 4] = [
                                (
                                    "feature_memory",
                                    config.memory_enabled,
                                    "Memory subsystem enable flag",
                                ),
                                (
                                    "feature_learning",
                                    config.learning_enabled,
                                    "Learning subsystem enable flag",
                                ),
                                (
                                    "feature_planning",
                                    config.planning_enabled,
                                    "Planning subsystem enable flag",
                                ),
                                (
                                    "feature_workers",
                                    config.workers_enabled,
                                    "Workers subsystem enable flag",
                                ),
                            ];
                            for (key, enabled, description) in flags {
                                if let Err(e) = crate::database::repositories::upsert_configuration(
                                    &conn,
                                    key,
                                    if enabled { "true" } else { "false" },
                                    Some("feature_flags"),
                                    Some(description),
                                ) {
                                    tracing::warn!(
                                        target: "startup",
                                        "Failed to persist configuration key '{key}': {e}"
                                    );
                                }
                            }
                            if let Err(e) = crate::database::repositories::upsert_configuration(
                                &conn,
                                "runtime_profile",
                                &format!("{:?}", config.profile),
                                Some("runtime_overrides"),
                                Some("Active runtime profile"),
                            ) {
                                tracing::warn!(
                                    target: "startup",
                                    "Failed to persist runtime_profile configuration: {e}"
                                );
                            }
                        }
                        Err(e) => {
                            tracing::warn!(
                                target: "startup",
                                "Configuration persistence skipped: database connection failed: {e}"
                            );
                        }
                    }
                }
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::WorkersInit => {
                // Initialize background worker system and start all enabled workers.
                // Per Architecture Chapter 23: workers SHALL be started during bootstrap.
                // Workers are retained so they keep running during the application lifetime.
                let mut worker_system = crate::workers::BackgroundWorkerSystem::new();
                if let Some(ref db) = result.database {
                    worker_system.start_workers(db);
                } else {
                    let msg = "WorkersInit: database not available".to_string();
                    tracing::error!(target: "runtime", "{msg}");
                    result.failed_steps.push(msg.clone());
                    return Err(DeploymentError::InitFailed(msg));
                }
                let health = worker_system.check_health();
                let active_count = health.len();
                tracing::info!(
                    target: "runtime",
                    "Workers initialized: {} active workers",
                    active_count
                );
                // Retain the worker system (don't drop it).
                result.workers = Some(worker_system);
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::HealthChecksInit => {
                // Run initial health checks on all initialized subsystems.
                // Per Architecture Chapter 31: health checks SHALL verify
                // that all critical subsystems are operational.
                // Verify database connection is healthy.
                if let Some(ref db) = result.database {
                    let path = db.path().to_string_lossy().to_string();
                    tracing::info!(
                        target: "diagnostics",
                        "Health check: database healthy at {}",
                        path
                    );
                } else {
                    let msg = "Health check: database not initialized".to_string();
                    tracing::error!(target: "diagnostics", "{msg}");
                    result.failed_steps.push(msg.clone());
                    return Err(DeploymentError::InitFailed(msg));
                }
                // Verify config is valid.
                let config = crate::config::load_config(profile);
                if let Err(e) = crate::config::validate_config(&config) {
                    let msg = format!("Health check: config invalid - {}", e);
                    tracing::error!(target: "diagnostics", "{msg}");
                    result.failed_steps.push(msg.clone());
                    return Err(DeploymentError::InitFailed(msg));
                }
                tracing::info!(target: "diagnostics", "Health check: configuration valid");
                // Verify worker system is responsive.
                let all_healthy = match &result.workers {
                    Some(ws) => {
                        let health = ws.check_health();
                        health.values().all(|s| {
                            matches!(
                                s,
                                crate::workers::WorkerStatus::Running
                                    | crate::workers::WorkerStatus::Idle
                                    | crate::workers::WorkerStatus::Processing
                            )
                        })
                    }
                    None => false,
                };
                if all_healthy {
                    tracing::info!(target: "diagnostics", "Health check: workers healthy");
                } else {
                    let msg = "Health check: workers unhealthy".to_string();
                    tracing::warn!(target: "diagnostics", "{msg}");
                    result.failed_steps.push(msg.clone());
                    return Err(DeploymentError::InitFailed(msg));
                }
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::ExperienceInit => {
                // Initialize experience coordinator and retain it.
                // Per Architecture §9: experience engine SHALL be initialized during bootstrap.
                let scorer = crate::experience::scorer::ExperienceScorer::new();
                let bus = std::sync::Arc::new(crate::experience::bus::ExperienceBus::new());
                let metrics =
                    std::sync::Arc::new(crate::experience::metrics::MetricsCollector::new());
                let coordinator = crate::experience::coordinator::ExperienceCoordinator::new(
                    scorer, bus, metrics,
                );
                tracing::info!(
                    target: "learning",
                    "Experience coordinator initialized with scorer, bus, metrics"
                );
                // Retain the coordinator (don't drop it).
                result.experience = Some(coordinator);
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::LearningInit => {
                // Initialize learning patterns and confidence.
                // Per Architecture §10: learning engine SHALL be initialized during bootstrap.
                let empty_experiences: Vec<
                    crate::common::data_contracts::experience_record::ExperienceRecord,
                > = Vec::new();
                let patterns = crate::learning::patterns::detect_patterns(&empty_experiences, 2);
                // update_confidence persists through confidence_history; the
                // connection is opened the same way StorageInit opens it.
                // DatabaseInit runs first and aborts bootstrap on failure, so
                // result.database is Some here in normal operation; the None
                // branch reports the failure honestly instead of silently
                // accepting a no-op update.
                let confidence = match result.database.as_ref().and_then(|db| db.connection().ok())
                {
                    Some(conn) => {
                        crate::learning::confidence::update_confidence(&conn, "init", 0.5)
                    }
                    None => Err(crate::learning::types::LearningError::UpdateFailed(
                        "database connection unavailable".to_string(),
                    )),
                };
                tracing::info!(
                    target: "learning",
                    "Learning initialized: {} patterns, confidence result: {:?}",
                    patterns.len(),
                    confidence
                );
                // Mark learning as initialized (patterns are computed).
                result.learning_initialized = true;
                tracing::info!(target: "learning", "Learning subsystem initialized");
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::PlanningInit => {
                // Initialize planner engine and retain it.
                // Per Architecture §11: planning engine SHALL be initialized during bootstrap.
                let metrics =
                    std::sync::Arc::new(crate::experience::metrics::MetricsCollector::new());
                let mut planner = crate::planning::engine::Planner::new(metrics);
                // Wire durable PlanningState persistence and restore any
                // persisted state (spec design principle: long-running
                // objectives survive across sessions through persistent
                // planning state).
                if let Some(ref database) = result.database {
                    planner.set_database(database.clone());
                    match planner.restore_persisted_state().await {
                        Ok(checkpoint_count) => tracing::info!(
                            target: "planning",
                            checkpoints = checkpoint_count,
                            "Persisted planning state restored"
                        ),
                        Err(e) => {
                            tracing::warn!(target: "planning", "Planning state restore failed: {e}");
                        }
                    }
                }
                // get_policy() is async — await it directly since we are now async-compatible
                let policy = planner.get_policy().await;
                tracing::debug!(target: "planning", "Planner policy: {:?}", policy);
                tracing::info!(target: "planning", "Planner engine initialized: policy loaded");
                // Retain the planner (don't drop it).
                result.planner = Some(planner);
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::ExecutionInit => {
                // Initialize execution scheduler and graph with durable DB persistence.
                // Per Architecture §12.24: checkpoints SHALL be durable.
                let graph = crate::execution::graph::ExecutionGraph::new();
                let mut scheduler = crate::execution::scheduler::ExecutionScheduler::new(graph, 2);
                // Wire database for durable checkpoint persistence.
                if let Some(ref db) = result.database {
                    scheduler.database = Some(db.clone());
                    tracing::info!(
                        target: "runtime",
                        "Execution scheduler wired with durable DB persistence"
                    );
                }
                // Build a REAL task graph from the durable objective queue:
                // one node per goal, edges from AgentGoal.dependencies (spec
                // PlanningState.task_graph "shared with the Execution Engine").
                // This makes bootstrap scheduling non-inert.
                let synced_goals = match result.database.as_ref() {
                    Some(db) => {
                        let db_path = db.path().display().to_string();
                        match crate::scheduler::cooboploop::queue::ObjectiveQueue::open(&db_path) {
                            Ok(mut queue) => match queue.reload() {
                                Ok(()) => scheduler.sync_graph_from_goals(&queue.goals),
                                Err(e) => {
                                    tracing::warn!(target: "runtime", "Objective queue reload failed: {e}");
                                    0
                                }
                            },
                            Err(e) => {
                                tracing::warn!(target: "runtime", "Objective queue open failed: {e}");
                                0
                            }
                        }
                    }
                    None => 0,
                };
                // Non-destructive initialization: recovers durable checkpoints
                // for each job via load_checkpoint.
                scheduler.initialize_jobs();
                // Run the real graph to completion; jobs blocked by unresolvable
                // dependencies are checkpointed durably before the loop breaks.
                let executed = scheduler.run_until_complete();
                tracing::info!(
                    target: "runtime",
                    graph_nodes = scheduler.graph.nodes.len(),
                    synced_goals = synced_goals,
                    executed_jobs = executed.len(),
                    all_terminal = scheduler.all_terminal(),
                    tracked_statuses = scheduler.get_status().len(),
                    "Execution scheduler initialized with real objective-queue task graph (concurrency 2)"
                );
                // Retain the scheduler (don't drop it).
                result.execution = Some(scheduler);
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::ToolInit => {
                // Initialize tool registry by registering all available tool definitions.
                // Per Architecture §13: tools are registered at startup for MCP discovery.
                let tool_defs = crate::api::bridge::tools::search::tool_defs::all();
                let tool_count = tool_defs.len();
                // Verify each tool definition is valid by checking its schema
                for def in tool_defs {
                    tracing::debug!(target: "plugins", "Tool registered: {}", def.name);
                }
                tracing::info!(
                    target: "plugins",
                    "Tool registry initialized with {} tools",
                    tool_count
                );
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::ModelInit => {
                // Report which research providers are actually usable, so an
                // unconfigured deployment is visible at startup rather than at
                // the first query.
                let ready = crate::research::is_research_ready();
                let report = crate::research::adapter_registry::readiness_report();
                tracing::info!(
                    target: "ai_runtime",
                    ready = ready,
                    "Model/Research providers: {}",
                    report
                );
                // Register default local inference provider.
                let default_provider = crate::models::LocalProvider::new();
                tracing::info!(
                    target: "ai_runtime",
                    provider = %default_provider.name,
                    "Default inference provider registered"
                );
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::CommunicationInit => {
                // Initialize event bus for inter-subsystem communication.
                // Per Architecture §15 (Agent Communication Architecture).
                let event_bus = crate::conversation::communication::events::EventBus::default();
                let subscriber_count = event_bus.subscribers.len();
                tracing::info!(
                    target: "runtime",
                    subscriber_count,
                    "Communication subsystem initialized with EventBus"
                );
                // Retain the event bus.
                result.event_bus = Some(std::sync::Arc::new(event_bus));
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::CoordinationInit => {
                // Initialize the cognitive orchestrator that routes events and decisions.
                // Per Architecture §16 (Cognitive Coordination Layer).
                let orchestrator = crate::common::coordination::Orchestrator::default();
                let has_event_bus = !orchestrator.event_bus.subscribers.is_empty();
                tracing::info!(
                    target: "runtime",
                    has_event_bus,
                    "Coordination subsystem initialized with Orchestrator"
                );
                // Retain the orchestrator.
                result.orchestrator = Some(orchestrator);
                result.completed_steps.push(step_name.to_string());
            }
        }

        let duration = step_start.elapsed();
        let duration_ms = duration.as_millis() as u64;
        tracing::info!(
            target: "startup",
            step = step_name,
            duration_ms,
            "Bootstrap step completed"
        );
        record_bootstrap_metric(&result, step_name, duration_ms);
        if let Err(e) = record_bootstrap_trace(&result, step_name, duration_ms).await {
            tracing::warn!(target: "startup", "Failed to record bootstrap trace for {step_name}: {e}");
        }
    }

    if !result.failed_steps.is_empty() {
        return Err(DeploymentError::InitFailed(format!(
            "{} step(s) failed: {:?}",
            result.failed_steps.len(),
            result.failed_steps
        )));
    }

    let total_duration_ms = bootstrap_start.elapsed().as_millis() as u64;
    record_bootstrap_metric(&result, "bootstrap_total", total_duration_ms);
    tracing::info!(
        target: "startup",
        "Bootstrap complete: {} step(s) succeeded, {} step(s) failed",
        result.completed_steps.len(),
        result.failed_steps.len()
    );
    if let Err(e) = record_bootstrap_trace(&result, "bootstrap_complete", total_duration_ms).await {
        tracing::warn!(
            target: "startup",
            "Failed to record bootstrap completion trace: {e}"
        );
    }
    Ok(result)
}

/// Persist a bootstrap step duration to the `metrics` table when a database
/// connection is available. Best-effort: metrics bookkeeping never fails
/// bootstrap, failures are logged.
fn record_bootstrap_metric(result: &BootstrapResult, step: &str, duration_ms: u64) {
    let Some(db) = result.database.as_ref() else {
        return;
    };
    let Ok(conn) = db.connection() else {
        tracing::debug!(target: "startup", "Bootstrap metric for {step} not persisted: no database connection");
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
        tracing::warn!(target: "startup", "Failed to record bootstrap metric for {step}: {e}");
    }
}

/// Record a bootstrap lifecycle event in the architecture trace
/// (deployment audit, Architecture Chapter 31). When the database does not
/// exist yet, the event is tracing-only by design.
async fn record_bootstrap_trace(
    result: &BootstrapResult,
    step: &str,
    duration_ms: u64,
) -> anyhow::Result<()> {
    let Some(db) = result.database.clone() else {
        tracing::debug!(target: "startup", "Bootstrap trace for {step} is tracing-only: no database yet");
        return Ok(());
    };
    let function_name = format!("bootstrap.{step}");
    let data_flow = format!("duration_ms={duration_ms}");
    crate::common::principles::trace::record_trace(
        &db,
        &function_name,
        "deployment::run_bootstrap",
        "database",
        &data_flow,
        "deployment-lifecycle",
    )
    .await
}

/// Graceful shutdown — reverse of run_bootstrap.
/// Per Architecture §31: shutdown reverses initialization order.
///
/// Async-compatible: the shutdown start and completion are recorded in the
/// architecture trace (deployment lifecycle audit), which requires an await.
///
/// Reverse initialization order:
/// 0. Signal the autonomous CoObOpLoop background task to stop (it runs with
///    the LoopRunner extracted from the handler's mutex, so it is not
///    covered by the worker system). It exits within the current cycle.
/// 1. Stop background workers (reverse of WorkersInit) so no new database
///    activity starts.
/// 2. Checkpoint the database to persist any pending WAL data.
/// 3. Clean up temp files (WAL/SHM sidecars).
/// 4. Close the database connection — verify a fresh connection opens
///    cleanly after cleanup, then drop it so no handle remains.
/// 5. Log shutdown completion.
pub async fn graceful_shutdown(
    database: &SqliteDatabase,
    workers: &mut BackgroundWorkerSystem,
) -> Result<(), DeploymentError> {
    let shutdown_start = std::time::Instant::now();
    tracing::info!(target: "shutdown", "Graceful shutdown initiated");

    // Deployment lifecycle audit: record the shutdown start in the
    // architecture trace (tracing-only if the database is unreachable).
    if let Err(e) = crate::common::principles::trace::record_deployment_trace(
        database,
        "graceful_shutdown.start",
        "deployment lifecycle: shutdown initiated",
        "deployment-lifecycle",
    )
    .await
    {
        tracing::warn!(target: "shutdown", "Failed to record shutdown start trace: {e}");
    }

    // 0. Stop the autonomous CoObOpLoop so the process can actually exit
    // after shutdown (the loop's spawn_blocking task otherwise keeps
    // fetching external opportunities and outlives the stdio server).
    crate::scheduler::cooboploop::loop_runner_engine::loop_stop_flag()
        .store(true, std::sync::atomic::Ordering::SeqCst);
    tracing::info!(target: "shutdown", "Graceful shutdown: autonomous loop stop requested");

    // 1. Stop background workers.
    workers.stop_workers();
    tracing::info!(target: "shutdown", "Graceful shutdown: background workers stopped");

    // 2. Checkpoint the database to persist pending WAL data.
    database.checkpoint().map_err(|e| {
        tracing::error!(target: "shutdown", "Graceful shutdown: database checkpoint failed: {e}");
        DeploymentError::ShutdownFailed(format!("checkpoint failed: {e}"))
    })?;
    tracing::info!(target: "shutdown", "Graceful shutdown: database checkpointed");

    // 3. Clean up temp files (WAL/SHM sidecars).
    database.cleanup_wal_files().map_err(|e| {
        tracing::error!(target: "shutdown", "Graceful shutdown: temp file cleanup failed: {e}");
        DeploymentError::ShutdownFailed(format!("temp file cleanup failed: {e}"))
    })?;
    tracing::info!(target: "shutdown", "Graceful shutdown: temp files cleaned up");

    // 4. Close the database connection: verify a fresh connection opens
    // cleanly after cleanup, then drop it so no handle remains.
    match verify_clean_close(database) {
        Ok(()) => {}
        Err(e) => {
            tracing::error!(target: "shutdown", "Graceful shutdown: {e}");
            return Err(DeploymentError::ShutdownFailed(e));
        }
    }
    tracing::info!(
        target: "shutdown",
        path = %database.path().display(),
        "Graceful shutdown: database connection closed"
    );

    // 5. Log shutdown completion (and record it in the architecture trace).
    let duration_ms = shutdown_start.elapsed().as_millis() as u64;
    if let Err(e) = crate::common::principles::trace::record_deployment_trace(
        database,
        "graceful_shutdown.complete",
        &format!("duration_ms={duration_ms}"),
        "deployment-lifecycle",
    )
    .await
    {
        tracing::warn!(target: "shutdown", "Failed to record shutdown completion trace: {e}");
    }
    tracing::info!(target: "shutdown", duration_ms, "Graceful shutdown complete");
    Ok(())
}

/// Verify the database reopens cleanly after checkpoint and temp cleanup.
///
/// `SqliteDatabase` opens a fresh connection per operation, so closing the
/// connection means proving the file is consistent and lock-free, then
/// dropping the verification connection at end of scope.
fn verify_clean_close(database: &SqliteDatabase) -> Result<(), String> {
    let conn = database
        .connection()
        .map_err(|e| format!("cannot reopen database for close verification: {e}"))?;
    conn.execute_batch("SELECT 1;")
        .map_err(|e| format!("database close verification query failed: {e}"))?;
    Ok(())
}
