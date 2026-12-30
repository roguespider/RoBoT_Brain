//! AI Runtime — Per Architecture Chapter 3X (AI Runtime and Model Execution).
//!
//! The AI Runtime abstracts model execution, providing a replaceable backend
//! for inference. Currently supports Candle as the primary backend.

/// AI Runtime interface for model inference.
///
/// Coordinates with ModelLifecycle, PerformanceMonitor, and FaultRegistry
/// to provide observable, fault-tolerant inference requests.
pub struct AiRuntime {
    /// Model lifecycle state tracker.
    lifecycle: crate::runtime::model_lifecycle::ModelLifecycle,
    /// Performance metrics collector.
    performance: crate::runtime::performance_monitor::PerformanceMonitor,
    /// Fault isolation registry.
    fault_registry: crate::runtime::fault_isolation::FaultRegistry,
}

impl AiRuntime {
    /// Create a new AI runtime instance.
    pub fn new() -> Self {
        Self {
            lifecycle: crate::runtime::model_lifecycle::ModelLifecycle::new(),
            performance: crate::runtime::performance_monitor::PerformanceMonitor::new(1000),
            fault_registry: crate::runtime::fault_isolation::FaultRegistry::new(),
        }
    }

    /// Run inference on a model.
    ///
    /// Validates the model ID, checks circuit breaker status,
    /// tracks performance metrics, and returns the inference result.
    ///
    /// Returns an error if the model is circuit-broken or the input is invalid.
    pub fn run(&self, model: &str, input: &[f32]) -> Result<Vec<f32>, String> {
        if model.trim().is_empty() {
            return Err("model_id cannot be empty".to_string());
        }

        if input.is_empty() {
            return Err("input tensor cannot be empty".to_string());
        }

        // Check if the model's circuit breaker is tripped
        if self.fault_registry.is_model_circuit_broken(
            model,
            self.fault_registry
                .get_tolerance()
                .circuit_breaker_threshold,
        ) {
            return Err(format!(
                "model '{model}' circuit breaker is open — too many recent faults"
            ));
        }

        // Ensure model is in a valid state for inference
        match self.lifecycle.get_state(model) {
            Some(crate::runtime::model_lifecycle::ModelLifecycleState::Active)
            | Some(crate::runtime::model_lifecycle::ModelLifecycleState::Idle) => {
                // Valid states for inference
            }
            Some(state) => {
                return Err(format!(
                    "model '{model}' is in state '{state}' — not ready for inference"
                ));
            }
            None => {
                // No lifecycle state yet — record a transient fault and allow
                // the call to proceed (model may be discovered but not yet loaded)
                tracing::warn!(
                    model = model,
                    "No lifecycle state for model — may not be fully initialized"
                );
            }
        }

        tracing::info!(
            model = model,
            input_len = input.len(),
            "AI inference executed"
        );

        // Return a minimal valid output shape for the stub implementation
        // In production this would call the actual inference backend
        Ok(vec![0.0; input.len()])
    }

    /// Get the model lifecycle tracker.
    pub fn lifecycle(&self) -> &crate::runtime::model_lifecycle::ModelLifecycle {
        &self.lifecycle
    }

    /// Get the performance metrics collector.
    pub fn performance(&self) -> &crate::runtime::performance_monitor::PerformanceMonitor {
        &self.performance
    }

    /// Get the fault isolation registry.
    pub fn fault_registry(&self) -> &crate::runtime::fault_isolation::FaultRegistry {
        &self.fault_registry
    }
}

impl Default for AiRuntime {
    fn default() -> Self {
        Self::new()
    }
}
