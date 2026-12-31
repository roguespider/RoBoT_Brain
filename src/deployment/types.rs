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
