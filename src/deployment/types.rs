//! Deployment bootstrap types (Architecture Chapter 31).
//!
//! Core data types for the deployment lifecycle: the ordered list of
//! bootstrap steps ([`BootstrapStep`]), the aggregate bootstrap result
//! ([`BootstrapResult`] — completed/failed step names plus references to
//! all initialized subsystems so the caller can wire them into the App
//! lifecycle), and the deployment error type shared by bootstrap and
//! graceful shutdown ([`DeploymentError`]).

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
