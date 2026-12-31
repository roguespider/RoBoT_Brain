//! Deployment bootstrap types (Architecture Chapter 31).
//!
//! Core data types for the deployment lifecycle: the ordered list of
//! bootstrap steps ([`BootstrapStep`]), the inputs carrier threading the
//! App-owned components into the validation pass ([`BootstrapInputs`]), the
//! aggregate bootstrap result ([`BootstrapResult`] — completed/failed step
//! names plus the hybrid components bootstrap creates and the caller must
//! consume), and the deployment error type shared by bootstrap and graceful
//! shutdown ([`DeploymentError`]).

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

    /// Declared prerequisites for this step (Architecture doc "Initialization
    /// Order": "Each subsystem declares dependencies to prevent invalid startup
    /// sequences"). Every declaration is derived from (a) the doc initialization
    /// order (Configuration -> Logging -> Database -> Model Manager -> AI
    /// Runtime -> Memory -> Knowledge Graph -> Experience -> Learning ->
    /// Context -> Conversation -> Planning -> Execution -> Tools -> API) and
    /// (b) the actual data coupling verified in the step bodies of
    /// `crate::deployment::bootstrap::run_bootstrap`. Only couplings that the
    /// step bodies really have are declared; [`crate::bootstrap::
    /// validate_dependencies`] enforces that every declared dependency appears
    /// earlier in the production step order.
    pub const fn dependencies(self) -> &'static [BootstrapStep] {
        match self {
            // Root step. The step body probes the App-owned database connection
            // (SELECT 1); it consumes no other step's output. Doc order places
            // Database after Configuration/Logging, both handled in App::new
            // before the bootstrap sequence runs.
            BootstrapStep::DatabaseInit => &[],
            // Real coupling: the step body queries sqlite_master through
            // inputs.database.connection() (run_bootstrap StorageInit arm).
            // Doc order: Database precedes the storage-backed layers (each
            // memory layer maps to a DB table, Architecture Chapter 21).
            BootstrapStep::StorageInit => &[BootstrapStep::DatabaseInit],
            // No real coupling: the step body only type-name-validates the
            // App-owned PermanentMemory; it consumes neither the database nor
            // any other step's output. Doc order places Memory after Database,
            // but that sequence reflects subsystem readiness, not a data
            // dependency of this step.
            BootstrapStep::MemoryInit => &[],
            // Real coupling: the step body persists feature flags and the
            // runtime profile through inputs.database.connection()
            // (upsert_configuration). Doc order: Database precedes subsystem
            // persistence.
            BootstrapStep::ConfigInit => &[BootstrapStep::DatabaseInit],
            // Real coupling: the worker subsystem this step validates persists
            // through the database (BackgroundWorkerSystem::process_tasks ->
            // insert_worker_task/upsert_worker_status/insert_worker_history,
            // Architecture Chapter 23.8 DB-backed results), so the database
            // must be initialized first. Doc order: Database Initialization
            // precedes Subsystem Initialization.
            BootstrapStep::WorkersInit => &[BootstrapStep::DatabaseInit],
            // Real coupling: the step body verifies database health and worker
            // health (run_bootstrap HealthChecksInit arm). Doc bootstrap
            // process: Health Validation follows Subsystem Initialization.
            BootstrapStep::HealthChecksInit => {
                &[BootstrapStep::DatabaseInit, BootstrapStep::WorkersInit]
            }
            // No real coupling: the step body validates the App-owned experience
            // coordinator/bus are present; it consumes no other step's output.
            BootstrapStep::ExperienceInit => &[],
            // Real coupling: the step body persists confidence through
            // inputs.database.connection() (update_confidence). Doc order:
            // Learning follows the Database-backed subsystems.
            BootstrapStep::LearningInit => &[BootstrapStep::DatabaseInit],
            // No real coupling: the step body validates the App-owned planner
            // (get_policy); it consumes no other step's output.
            BootstrapStep::PlanningInit => &[],
            // Real coupling: the step body wires the App-owned database into the
            // scheduler and opens the objective queue from the database path
            // (run_bootstrap ExecutionInit arm). The step body does NOT consume
            // the planner, so no PlanningInit dependency is declared even
            // though the doc order lists Planning before Execution.
            BootstrapStep::ExecutionInit => &[BootstrapStep::DatabaseInit],
            // No real coupling: the step body registers static tool definitions.
            BootstrapStep::ToolInit => &[],
            // No real coupling: the step body reports research provider
            // readiness and registers the local provider; it consumes neither
            // the database nor any other step's output.
            BootstrapStep::ModelInit => &[],
            // No real coupling: the step body creates the conversation EventBus;
            // it consumes nothing (it produces the bus CoordinationInit wraps).
            BootstrapStep::CommunicationInit => &[],
            // Real intra-array coupling: the step body takes the EventBus created
            // by the CommunicationInit step (communication_bus.take()); without
            // it the Orchestrator would wrap an empty default bus.
            BootstrapStep::CoordinationInit => &[BootstrapStep::CommunicationInit],
        }
    }
}

/// The real components the App owns, threaded into the bootstrap validation
/// pass so [`crate::deployment::run_bootstrap`] observes them instead of
/// re-creating second instances. `App::run` builds this from `self` and
/// `self.mcp_context`; every field here has exactly one live owner (the App)
/// and the bootstrap steps only validate it.
pub struct BootstrapInputs<'a> {
    /// The single database handle owned by the App (McpContext.database,
    /// created once by `initialization::db::init_database`).
    pub database: std::sync::Arc<crate::database::sqlite::SqliteDatabase>,
    /// The single background worker system owned by the App (App.worker_system,
    /// started by App::new). Validated via `check_health`, never re-created.
    pub worker_system: &'a crate::workers::BackgroundWorkerSystem,
    /// The App's permanent memory store (McpContext.permanent_memory).
    pub permanent_memory: std::sync::Arc<crate::memory::PermanentMemory>,
    /// The App's experience event bus (McpContext.bus).
    pub experience_bus: std::sync::Arc<crate::experience::bus::ExperienceBus>,
    /// The App's experience coordinator (McpContext.coordinator).
    pub experience_coordinator:
        std::sync::Arc<crate::experience::coordinator::ExperienceCoordinator>,
    /// The App's planner (McpContext.planner).
    pub planner: std::sync::Arc<crate::planning::engine::Planner>,
}

/// Bootstrap result — completed/failed step names plus the hybrid components
/// that `run_bootstrap` creates and the caller (`App::run`) must consume.
/// Components the App already owns (database, worker system, memory, planner,
/// experience stack) are NOT part of this result: bootstrap validates them via
/// [`BootstrapInputs`] instead of re-creating them.
#[derive(Default)]
pub struct BootstrapResult {
    pub completed_steps: Vec<String>,
    pub failed_steps: Vec<String>,
    /// Execution scheduler built by the ExecutionInit step. App::new owns no
    /// execution scheduler, so bootstrap creates the only instance; `App::run`
    /// retains it in the App (live, not orphaned).
    pub execution: Option<crate::execution::scheduler::ExecutionScheduler>,
    /// Coordination orchestrator built by the CoordinationInit step (wrapping
    /// the CommunicationInit event bus — exactly one live bus). App::new owns
    /// no orchestrator, so `App::run` retains it in the App.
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
