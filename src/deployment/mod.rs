//! Deployment bootstrap and shutdown (Architecture Chapter 31).
//!
//! Per Architecture Chapter 31: Bootstrap initializes all subsystems in the
//! correct order — database, storage, memory, config, workers, health checks,
//! experience, learning, planning, execution, tools, model, communication,
//! and coordination.
//!
//! Deployment components (Chapter 31): environment detection, plugin
//! deployment, backup, recovery, runtime validation, updates, and graceful
//! shutdown.

pub mod backup;
pub mod bootstrap;
pub mod environment;
pub mod paths;
pub mod plugins;
pub mod recovery;
pub mod runtime_validation;
pub mod shutdown;
pub mod types;
pub mod updates;

// Re-export key deployment types
pub use backup::BackupManager;
pub use bootstrap::{production_bootstrap_steps, run_bootstrap};
pub use environment::{EnvironmentInfo, detect_environment};
pub use paths::PathManager;
pub use plugins::{PluginInfo, PluginManager};
pub use recovery::RecoveryManager;
pub use runtime_validation::validate_runtime;
pub use shutdown::graceful_shutdown;
pub use types::{BootstrapInputs, BootstrapResult, BootstrapStep, DeploymentError};
pub use updates::{UpdateInfo, UpdateManager};
