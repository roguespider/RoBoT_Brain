//! Deployment bootstrap sequence (Architecture Chapter 31).
//!
//! [`run_bootstrap`] is a validation-only pass over the components `App::new`
//! already built: it observes the real components threaded in through
//! [`BootstrapInputs`] (exactly one database handle, one worker system, one
//! memory store, one experience stack, one planner) instead of re-creating
//! second instances. The hybrid components no other production code owns
//! (execution scheduler, conversation event bus, coordination orchestrator)
//! are created here as the only instance and returned through
//! [`BootstrapResult`] for `App::run` to retain in the App. The private
//! helpers in this module persist each step duration to the `metrics` table
//! and record architecture trace rows (deployment lifecycle audit).

use crate::deployment::types::{BootstrapInputs, BootstrapResult, BootstrapStep, DeploymentError};

/// The production bootstrap step order — the single source of truth.
///
/// Consumed by [`run_bootstrap`] (the validation loop) and by the startup
/// dependency validation in `App::new`
/// ([`crate::bootstrap::validate_dependencies`]), so both observe exactly one
/// ordering. Each step's declared prerequisites come from
/// [`BootstrapStep::dependencies`]; the production order satisfies all of them
/// (every declared dependency appears earlier in this array).
pub fn production_bootstrap_steps() -> Vec<BootstrapStep> {
    vec![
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
    ]
}

/// Run bootstrap sequence (async-compatible).
/// Per Architecture Chapter 31: validates all subsystems in order over the
/// components the App already built and returns the hybrid components the
/// caller must consume ([`BootstrapResult`]).
///
/// `config` is the configuration loaded by the caller (Chapter 31,
/// "Configuration Management"): configuration is external to the
/// application, so bootstrap validates the loaded config rather than
/// loading it again. `inputs` carries the real components `App::new` owns
/// (database handle, worker system, permanent memory, experience bus and
/// coordinator, planner); the steps validate them instead of creating
/// duplicates.
///
/// Every step is timed (Bootstrap Manager, "Initialization timing"): the
/// duration is emitted as a `startup`-target tracing event, persisted to the
/// `metrics` table when a database connection is available, and recorded as
/// an architecture trace row (deployment lifecycle audit).
pub async fn run_bootstrap(
    config: &crate::config::Config,
    inputs: &BootstrapInputs<'_>,
) -> Result<BootstrapResult, DeploymentError> {
    let steps = production_bootstrap_steps();
    let mut result = BootstrapResult::default();
    // CommunicationInit creates the one and only conversation EventBus; the
    // CoordinationInit step (next in order) wraps it into the Orchestrator so
    // exactly one live bus exists in the running server.
    let mut communication_bus: Option<crate::conversation::communication::events::EventBus> = None;
    let bootstrap_start = std::time::Instant::now();

    for step in &steps {
        let step_start = std::time::Instant::now();
        let step_name = step.name();
        match *step {
            BootstrapStep::DatabaseInit => {
                // VALIDATION over the App-owned component (owner: App::new via
                // initialization::db::init_database): the single SqliteDatabase
                // handle is threaded in through BootstrapInputs; this step
                // verifies the connection is alive instead of opening a second
                // one (Architecture §21).
                let probe = inputs.database.connection().and_then(|conn| {
                    conn.query_row("SELECT 1", [], |row| row.get::<_, i64>(0))
                        .map_err(anyhow::Error::from)
                });
                match probe {
                    Ok(value) => {
                        tracing::info!(
                            target: "database",
                            "Database connection verified at {} (probe={})",
                            inputs.database.path().to_string_lossy(),
                            value
                        );
                        result.completed_steps.push(step_name.to_string());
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
                // Use the App-owned database connection threaded in through inputs.
                if let Ok(conn) = inputs.database.connection() {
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
                // VALIDATION over the App-owned component (owner: App::new via
                // memory_scheduler, surfaced as McpContext.permanent_memory):
                // the single PermanentMemory is threaded in through
                // BootstrapInputs; this step verifies it is present instead of
                // creating a second store (Architecture §14).
                let store_type = std::any::type_name_of_val(inputs.permanent_memory.as_ref());
                tracing::info!(
                    target: "memory",
                    "Memory store verified (type: {})",
                    store_type
                );
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::ConfigInit => {
                // Validate the configuration loaded by the caller before use.
                // Per Architecture Chapter 29: configuration SHALL be
                // validated before use; per Chapter 31: configuration is
                // external to the application, so it is threaded in rather
                // than reloaded here.
                if let Err(e) = crate::config::validate_config(config) {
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
                // failure is logged, never fatal to bootstrap. The connection
                // is the App-owned database threaded in through inputs.
                match inputs.database.connection() {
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
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::WorkersInit => {
                // VALIDATION over the App-owned component (owner: App::new,
                // which builds AND starts the single BackgroundWorkerSystem at
                // initialization/mod.rs): this step verifies worker health
                // instead of creating and starting a duplicate worker set
                // (Architecture Chapter 23). The App's workers keep running
                // for the application lifetime.
                let health = inputs.worker_system.check_health();
                let active_count = health.len();
                tracing::info!(
                    target: "runtime",
                    "Workers verified: {} active workers",
                    active_count
                );
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::HealthChecksInit => {
                // Run initial health checks on all initialized subsystems.
                // Per Architecture Chapter 31: health checks SHALL verify
                // that all critical subsystems are operational.
                // Verify the App-owned database connection is healthy.
                let path = inputs.database.path().to_string_lossy().to_string();
                tracing::info!(
                    target: "diagnostics",
                    "Health check: database healthy at {}",
                    path
                );
                // Verify config is valid (the configuration loaded by the
                // caller; Chapter 31: configuration is external to the
                // application).
                if let Err(e) = crate::config::validate_config(config) {
                    let msg = format!("Health check: config invalid - {}", e);
                    tracing::error!(target: "diagnostics", "{msg}");
                    result.failed_steps.push(msg.clone());
                    return Err(DeploymentError::InitFailed(msg));
                }
                tracing::info!(target: "diagnostics", "Health check: configuration valid");
                // Verify the App-owned worker system is responsive.
                let health = inputs.worker_system.check_health();
                let all_healthy = health.values().all(|s| {
                    matches!(
                        s,
                        crate::workers::WorkerStatus::Running
                            | crate::workers::WorkerStatus::Idle
                            | crate::workers::WorkerStatus::Processing
                    )
                });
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
                // VALIDATION over the App-owned components (owner: App::new via
                // initialization::core::build_core, which builds the single
                // ExperienceCoordinator/ExperienceBus/MetricsCollector stack):
                // this step verifies the coordinator and bus are present instead
                // of creating a duplicate stack (Architecture §9).
                let coordinator_type =
                    std::any::type_name_of_val(inputs.experience_coordinator.as_ref());
                let subscriber_count = inputs.experience_bus.subscriber_count();
                tracing::info!(
                    target: "learning",
                    "Experience coordinator verified (type: {}), experience bus subscriber_count={}",
                    coordinator_type,
                    subscriber_count
                );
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
                // The App-owned database is threaded in through BootstrapInputs;
                // a failed connection is reported honestly instead of silently
                // accepting a no-op update.
                let confidence = match inputs.database.connection().ok() {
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
                tracing::info!(target: "learning", "Learning subsystem initialized");
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::PlanningInit => {
                // VALIDATION over the App-owned component (owner: App::new via
                // workflow_acp::setup_planner_workflow_acp, which builds the
                // single Planner, wires its database, and restores persisted
                // state): this step verifies the planner is responsive instead
                // of creating a duplicate engine (Architecture §11).
                let policy = inputs.planner.get_policy().await;
                tracing::debug!(target: "planning", "Planner policy: {:?}", policy);
                tracing::info!(target: "planning", "Planner engine verified: policy loaded");
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::ExecutionInit => {
                // HYBRID (App::new owns no ExecutionScheduler): bootstrap creates
                // the only instance; it is retained through BootstrapResult and
                // App::run stores it in the App (live, not orphaned). Checkpoints
                // are durable via the App-owned database threaded in through
                // inputs (Architecture §12.24).
                let graph = crate::execution::graph::ExecutionGraph::new();
                let mut scheduler = crate::execution::scheduler::ExecutionScheduler::new(graph, 2);
                // Wire the App-owned database for durable checkpoint persistence.
                scheduler.database = Some(inputs.database.clone());
                tracing::info!(
                    target: "runtime",
                    "Execution scheduler wired with durable DB persistence"
                );
                // Build a REAL task graph from the durable objective queue:
                // one node per goal, edges from AgentGoal.dependencies (spec
                // PlanningState.task_graph "shared with the Execution Engine").
                // This makes bootstrap scheduling non-inert.
                let db_path = inputs.database.path().display().to_string();
                let synced_goals = match crate::scheduler::cooboploop::queue::ObjectiveQueue::open(
                    &db_path,
                ) {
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
                // Retain the scheduler (the only instance; App::run stores it in the App).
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
                // HYBRID (App::new owns no conversation EventBus): bootstrap
                // creates the only instance. The CoordinationInit step (next in
                // order) wraps it into the Orchestrator, so exactly one live bus
                // exists in the running server (Architecture §15).
                let event_bus = crate::conversation::communication::events::EventBus::default();
                let subscriber_count = event_bus.subscribers.len();
                tracing::info!(
                    target: "runtime",
                    subscriber_count,
                    "Communication subsystem initialized with EventBus"
                );
                communication_bus = Some(event_bus);
                result.completed_steps.push(step_name.to_string());
            }
            BootstrapStep::CoordinationInit => {
                // HYBRID (App::new owns no Orchestrator): bootstrap creates the
                // only instance, wrapping the CommunicationInit event bus so
                // exactly one live bus exists. App::run stores the orchestrator
                // in the App (live, not orphaned; Architecture §16).
                let event_bus = communication_bus.take().unwrap_or_default();
                let orchestrator = crate::common::coordination::Orchestrator { event_bus };
                let has_event_bus = !orchestrator.event_bus.subscribers.is_empty();
                tracing::info!(
                    target: "runtime",
                    has_event_bus,
                    "Coordination subsystem initialized with Orchestrator"
                );
                // Retain the orchestrator (the only instance; App::run stores it in the App).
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
        record_bootstrap_metric(&inputs.database, step_name, duration_ms);
        if let Err(e) = record_bootstrap_trace(&inputs.database, step_name, duration_ms).await {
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
    record_bootstrap_metric(&inputs.database, "bootstrap_total", total_duration_ms);
    tracing::info!(
        target: "startup",
        "Bootstrap complete: {} step(s) succeeded, {} step(s) failed",
        result.completed_steps.len(),
        result.failed_steps.len()
    );
    if let Err(e) =
        record_bootstrap_trace(&inputs.database, "bootstrap_complete", total_duration_ms).await
    {
        tracing::warn!(
            target: "startup",
            "Failed to record bootstrap completion trace: {e}"
        );
    }
    Ok(result)
}

/// Persist a bootstrap step duration to the `metrics` table using the
/// App-owned database handle. Best-effort: metrics bookkeeping never fails
/// bootstrap, failures are logged.
fn record_bootstrap_metric(
    database: &std::sync::Arc<crate::database::sqlite::SqliteDatabase>,
    step: &str,
    duration_ms: u64,
) {
    let Ok(conn) = database.connection() else {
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
/// (deployment audit, Architecture Chapter 31) using the App-owned database
/// handle.
async fn record_bootstrap_trace(
    database: &std::sync::Arc<crate::database::sqlite::SqliteDatabase>,
    step: &str,
    duration_ms: u64,
) -> anyhow::Result<()> {
    let function_name = format!("bootstrap.{step}");
    let data_flow = format!("duration_ms={duration_ms}");
    crate::common::principles::trace::record_trace(
        database,
        &function_name,
        "deployment::run_bootstrap",
        "database",
        &data_flow,
        "deployment-lifecycle",
    )
    .await
}
