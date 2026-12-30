//! Runtime — Per Architecture Chapter 3X (AI Runtime and Model Execution).
//!
//! The AI Runtime abstracts model execution, providing a replaceable backend
//! for inference. Currently supports Candle as the primary backend.

pub mod ai_runtime;
pub mod cache_manager;
pub mod device_manager;
pub mod diagnostics;
pub mod execution_scheduler;
pub mod fault_isolation;
pub mod model_lifecycle;
pub mod model_manager;
pub mod model_registry;
pub mod model_validation;
pub mod performance_monitor;
pub mod resource_manager;
pub mod sliding_window;
pub mod streaming;
pub mod tokenizer_manager;

// Re-export runtime types
pub use ai_runtime::AiRuntime;
pub use cache_manager::{CacheManager, CacheStats};
pub use device_manager::{DeviceManager, DeviceProperties, DeviceType};
pub use diagnostics::{DiagnosticReport, Diagnostics};
pub use execution_scheduler::{ExecutionJob, ExecutionScheduler, Priority, SchedulerStatus};
pub use fault_isolation::{FaultRecord, FaultRegistry, FaultTolerance, FaultType};
pub use model_lifecycle::{ModelLifecycle, ModelLifecycleState};
pub use model_manager::{ModelInfo, ModelManager};
pub use model_registry::ModelRegistry;
pub use model_validation::{ValidationOptions, ValidationResult, validate_model};
pub use performance_monitor::{PerformanceMetrics, PerformanceMonitor};
pub use streaming::{StreamSession, StreamStatus, Streaming};
pub use tokenizer_manager::{TokenizerInfo, TokenizerManager};
