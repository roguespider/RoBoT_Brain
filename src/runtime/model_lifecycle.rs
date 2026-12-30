//! Model Lifecycle — Per Architecture Chapter 3X (AI Runtime).
//!
//! Implements the finite-state machine that governs every model's journey
//! from discovery to unloading, including re-warming from idle.

use std::collections::HashMap;
use std::sync::Mutex;

/// States in the model lifecycle, in order of progression.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Copy)]
pub enum ModelLifecycleState {
    /// Model has been discovered but not yet downloaded.
    Discovered,
    /// Model files have been downloaded to local storage.
    Downloaded,
    /// Model integrity has been verified (checksums, metadata).
    Verified,
    /// Model has been registered in the model registry.
    Registered,
    /// Model tensors have been loaded into memory.
    Loaded,
    /// Model has been warmed (e.g. dummy forward pass).
    Warm,
    /// Model is actively serving inference requests.
    Active,
    /// Model is loaded but not currently in use.
    Idle,
    /// Model has been unloaded and its resources freed.
    Unloaded,
}

impl std::fmt::Display for ModelLifecycleState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Discovered => write!(f, "DISCOVERED"),
            Self::Downloaded => write!(f, "DOWNLOADED"),
            Self::Verified => write!(f, "VERIFIED"),
            Self::Registered => write!(f, "REGISTERED"),
            Self::Loaded => write!(f, "LOADED"),
            Self::Warm => write!(f, "WARM"),
            Self::Active => write!(f, "ACTIVE"),
            Self::Idle => write!(f, "IDLE"),
            Self::Unloaded => write!(f, "UNLOADED"),
        }
    }
}

/// A single state transition record.
#[derive(Debug, Clone)]
pub struct TransitionRecord {
    /// Previous state before transition.
    pub from_state: ModelLifecycleState,
    /// New state after transition.
    pub to_state: ModelLifecycleState,
    /// Timestamp when the transition occurred.
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

/// Model Lifecycle state machine.
///
/// Tracks the full lifecycle of every model, including history of transitions.
pub struct ModelLifecycle {
    /// Transition history per model: model_id -> list of transitions.
    transitions: Mutex<HashMap<String, Vec<TransitionRecord>>>,
    /// Current state per model: model_id -> state.
    current: Mutex<HashMap<String, ModelLifecycleState>>,
}

impl ModelLifecycle {
    /// Create a new model lifecycle tracker.
    pub fn new() -> Self {
        Self {
            transitions: Mutex::new(HashMap::new()),
            current: Mutex::new(HashMap::new()),
        }
    }

    /// Transition a model to a new state.
    ///
    /// Returns `Ok(())` if the transition is valid, or `Err` with a
    /// descriptive message if it is not.
    ///
    /// Valid forward transitions:
    /// Discovered -> Downloaded -> Verified -> Registered -> Loaded -> Warm -> Active
    ///
    /// Additional valid transitions:
    /// Active -> Idle (become idle after serving)
    /// Idle -> Warm -> Active (re-warm from idle)
    /// Any -> Unloaded (permanent unload)
    pub fn transition_to(
        &self,
        model_id: &str,
        new_state: ModelLifecycleState,
    ) -> Result<(), String> {
        let current_state = self.get_state(model_id);

        match current_state {
            None => {
                // First transition must be to Discovered
                if new_state != ModelLifecycleState::Discovered {
                    return Err(format!(
                        "model '{model_id}' has no history; first transition must be to Discovered, got {new_state}"
                    ));
                }
                let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
                let mut transitions = self.transitions.lock().unwrap_or_else(|e| e.into_inner());
                current.insert(model_id.to_string(), new_state);
                transitions.insert(model_id.to_string(), Vec::new());
                tracing::debug!(model = model_id, state = %new_state, "Model lifecycle started");
                Ok(())
            }
            Some(old_state) => {
                if Self::can_transition(&old_state, &new_state) {
                    let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
                    let mut transitions =
                        self.transitions.lock().unwrap_or_else(|e| e.into_inner());

                    let record = TransitionRecord {
                        from_state: old_state,
                        to_state: new_state,
                        timestamp: chrono::Utc::now(),
                    };

                    current.insert(model_id.to_string(), new_state);
                    transitions
                        .entry(model_id.to_string())
                        .or_default()
                        .push(record);

                    tracing::debug!(
                        model = model_id,
                        from = %old_state,
                        to = %new_state,
                        "Model lifecycle transition"
                    );
                    Ok(())
                } else {
                    Err(format!(
                        "invalid transition for model '{model_id}': {old_state} -> {new_state}"
                    ))
                }
            }
        }
    }

    /// Get the current state of a model.
    ///
    /// Returns `None` if the model has no lifecycle history.
    pub fn get_state(&self, model_id: &str) -> Option<ModelLifecycleState> {
        self.current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(model_id)
            .copied()
    }

    /// Check if a transition from `from` to `to` is valid.
    pub fn can_transition(from: &ModelLifecycleState, to: &ModelLifecycleState) -> bool {
        use ModelLifecycleState as S;

        // Unloaded is a terminal state — no transitions out
        if *from == S::Unloaded {
            return false;
        }

        // Forward progression
        let valid_forward = matches!(
            (from, to),
            (S::Discovered, S::Downloaded)
                | (S::Downloaded, S::Verified)
                | (S::Verified, S::Registered)
                | (S::Registered, S::Loaded)
                | (S::Loaded, S::Warm)
                | (S::Warm, S::Active)
        );

        if valid_forward {
            return true;
        }

        // Active -> Idle
        if *from == S::Active && *to == S::Idle {
            return true;
        }

        // Re-warm: Idle -> Warm -> Active
        if *from == S::Idle && *to == S::Warm {
            return true;
        }

        // Permanent unload from any non-terminal state
        if *to == S::Unloaded {
            return true;
        }

        false
    }

    /// Get the full transition history for a model.
    pub fn get_history(&self, model_id: &str) -> Vec<TransitionRecord> {
        self.transitions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(model_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Get the number of tracked models.
    pub fn model_count(&self) -> usize {
        self.current.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Get a summary of all model states.
    pub fn all_states(&self) -> HashMap<String, ModelLifecycleState> {
        self.current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl Default for ModelLifecycle {
    fn default() -> Self {
        Self::new()
    }
}
