//! Fault Isolation — Per Architecture Chapter 3X (AI Runtime).
//!
//! Isolates failures inside one model so they do not affect others.
//! Tracks fault records, enforces circuit-breaker thresholds, and
//! supports manual reset.

use std::collections::HashMap;
use std::sync::Mutex;

/// Types of faults that can occur during model execution.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FaultType {
    /// Model file is corrupted or unreadable.
    CorruptedModel,
    /// Model execution ran out of memory.
    OutOfMemory,
    /// Hardware does not support the model's requirements.
    UnsupportedHardware,
    /// Model configuration is invalid or missing required fields.
    InvalidConfig,
    /// Model execution caused a runtime panic.
    Panic,
    /// Model execution exceeded the timeout threshold.
    Timeout,
}

impl std::fmt::Display for FaultType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CorruptedModel => write!(f, "CORRUPTED_MODEL"),
            Self::OutOfMemory => write!(f, "OUT_OF_MEMORY"),
            Self::UnsupportedHardware => write!(f, "UNSUPPORTED_HARDWARE"),
            Self::InvalidConfig => write!(f, "INVALID_CONFIG"),
            Self::Panic => write!(f, "PANIC"),
            Self::Timeout => write!(f, "TIMEOUT"),
        }
    }
}

/// A recorded fault with metadata.
#[derive(Debug, Clone)]
pub struct FaultRecord {
    /// Type of fault that occurred.
    pub fault_type: FaultType,
    /// Model or component identifier.
    pub model_id: String,
    /// Human-readable details about the fault.
    pub details: String,
    /// Timestamp when the fault was recorded.
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

/// Fault tolerance configuration.
#[derive(Debug, Clone)]
pub struct FaultTolerance {
    /// Maximum number of retries before giving up.
    pub max_retries: u32,
    /// Timeout in seconds for model execution.
    pub timeout_seconds: u64,
    /// Number of faults before the circuit breaker trips.
    pub circuit_breaker_threshold: u32,
    /// Whether to attempt recovery after a panic.
    pub panic_recovery: bool,
}

impl Default for FaultTolerance {
    fn default() -> Self {
        Self {
            max_retries: 3,
            timeout_seconds: 300,
            circuit_breaker_threshold: 5,
            panic_recovery: true,
        }
    }
}

/// Fault Registry — tracks faults per model and enforces circuit breaking.
pub struct FaultRegistry {
    /// Faults recorded per model.
    faults: Mutex<HashMap<String, Vec<FaultRecord>>>,
    /// Fault tolerance configuration.
    tolerance: FaultTolerance,
}

impl FaultRegistry {
    /// Create a new fault registry with default tolerance settings.
    pub fn new() -> Self {
        Self {
            faults: Mutex::new(HashMap::new()),
            tolerance: FaultTolerance::default(),
        }
    }

    /// Create with custom tolerance settings.
    pub fn with_tolerance(tolerance: FaultTolerance) -> Self {
        Self {
            faults: Mutex::new(HashMap::new()),
            tolerance,
        }
    }

    /// Record a fault for a model.
    ///
    /// Stores the fault record and increments the fault counter.
    /// Returns the total number of faults for this model after recording.
    pub fn record_fault(&self, fault_type: FaultType, model_id: &str, details: &str) -> usize {
        let record = FaultRecord {
            fault_type,
            model_id: model_id.to_string(),
            details: details.to_string(),
            timestamp: chrono::Utc::now(),
        };

        let record_type = record.fault_type.clone();
        let mut faults = self.faults.lock().unwrap_or_else(|e| e.into_inner());
        let entry = faults.entry(model_id.to_string()).or_default();
        entry.push(record);
        let count = entry.len();
        tracing::warn!(
            model = model_id,
            fault_type = %record_type,
            fault_count = count,
            "Fault recorded"
        );
        count
    }

    /// Get the total number of recorded faults for a model.
    pub fn get_fault_count(&self, model_id: &str) -> usize {
        self.faults
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(model_id)
            .map(|v| v.len())
            .unwrap_or(0)
    }

    /// Check if a model's circuit breaker is tripped.
    ///
    /// A circuit is broken when the fault count for a model exceeds
    /// the configured threshold.
    pub fn is_model_circuit_broken(&self, model_id: &str, threshold: u32) -> bool {
        let count = self.get_fault_count(model_id) as u32;
        count >= threshold
    }

    /// Reset the circuit breaker for a model.
    ///
    /// Clears all recorded faults for the model.
    pub fn reset_circuit(&self, model_id: &str) {
        let mut faults = self.faults.lock().unwrap_or_else(|e| e.into_inner());
        faults.remove(model_id);
        tracing::info!(model = model_id, "Circuit breaker reset");
    }

    /// Get all fault records for a model.
    pub fn get_faults(&self, model_id: &str) -> Vec<FaultRecord> {
        self.faults
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(model_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Get the configured fault tolerance settings.
    pub fn get_tolerance(&self) -> &FaultTolerance {
        &self.tolerance
    }

    /// Get the total number of tracked models with faults.
    pub fn tracked_models(&self) -> usize {
        self.faults.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Clear all fault records (e.g., during shutdown).
    pub fn clear_all(&self) {
        let mut faults = self.faults.lock().unwrap_or_else(|e| e.into_inner());
        faults.clear();
        tracing::info!("All fault records cleared");
    }
}

impl Default for FaultRegistry {
    fn default() -> Self {
        Self::new()
    }
}
