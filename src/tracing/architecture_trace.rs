//! Architecture Trace Tracking — Per Architecture §27.10 (Trace Storage).
//!
//! Tracks architectural decisions and their execution lifecycle. Each trace
//! represents a sequence of architectural phases (Init -> Build -> Execute ->
//! Monitor -> Complete) with points recorded at meaningful boundaries.

use std::collections::HashMap;
use std::time::SystemTime;

use crate::tracing::TraceEvent;

/// Architectural phase in the trace lifecycle.
///
/// Phases follow the architecture lifecycle:
/// Init → Build → Execute → Monitor → Complete
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum ArchitecturePhase {
    /// Initialization phase.
    #[default]
    Init,
    /// Build phase.
    Build,
    /// Execute phase.
    Execute,
    /// Monitor phase.
    Monitor,
    /// Complete phase.
    Complete,
}

impl ArchitecturePhase {
    /// Return the phase label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Init => "Init",
            Self::Build => "Build",
            Self::Execute => "Execute",
            Self::Monitor => "Monitor",
            Self::Complete => "Complete",
        }
    }
}

/// A single point in the architecture trace.
///
/// Records what happened at a specific moment in the architectural lifecycle,
/// linking it to a component, action, and result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TracePoint {
    /// Unique identifier for this trace point.
    pub id: String,
    /// Timestamp when the point was recorded.
    pub timestamp: i64,
    /// Architectural phase at this point.
    pub phase: ArchitecturePhase,
    /// Component that performed the action.
    pub component: String,
    /// Action that was taken.
    pub action: String,
    /// Result of the action (success/failure details).
    pub result: String,
    /// Correlation ID linking related trace points.
    pub correlation_id: String,
}

impl TracePoint {
    /// Create a new trace point.
    ///
    /// # Arguments
    /// * `phase` — The architectural phase.
    /// * `component` — The component involved.
    /// * `action` — The action performed.
    /// * `result` — The outcome description.
    /// * `correlation_id` — The correlation ID for grouping.
    pub fn new(
        phase: ArchitecturePhase,
        component: &str,
        action: &str,
        result: &str,
        correlation_id: &str,
    ) -> Result<Self, ArchitectureTraceError> {
        if component.is_empty() {
            return Err(ArchitectureTraceError::InvalidTracePoint(
                "component must not be empty".to_string(),
            ));
        }
        if action.is_empty() {
            return Err(ArchitectureTraceError::InvalidTracePoint(
                "action must not be empty".to_string(),
            ));
        }
        if correlation_id.is_empty() {
            return Err(ArchitectureTraceError::InvalidTracePoint(
                "correlation_id must not be empty".to_string(),
            ));
        }

        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        Ok(Self {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp,
            phase,
            component: component.to_string(),
            action: action.to_string(),
            result: result.to_string(),
            correlation_id: correlation_id.to_string(),
        })
    }

    /// Create a trace point from an existing TraceEvent.
    ///
    /// Extracts phase from the event type category when possible,
    /// otherwise defaults to `Init`.
    pub fn from_event(
        event: &TraceEvent,
        phase: ArchitecturePhase,
    ) -> Result<Self, ArchitectureTraceError> {
        let component = match event.event_type.as_str() {
            "model" | "inference" => "Model".to_string(),
            "memory" | "retrieval" => "Memory".to_string(),
            "knowledge" | "learning" => "Learning".to_string(),
            "planning" | "goal" => "Planning".to_string(),
            "execution" | "tool" => "Execution".to_string(),
            "security" | "permission" => "Security".to_string(),
            "performance" | "diagnostic" => "System".to_string(),
            _ => "General".to_string(),
        };

        TracePoint::new(
            phase,
            &component,
            &event.description,
            &format!(
                "status={}",
                if event.timestamp > 0 {
                    "recorded"
                } else {
                    "pending"
                }
            ),
            &event.correlation_id,
        )
    }
}

/// Architecture trace tracking lifecycle.
///
/// Manages a sequence of trace points for a single architectural decision
/// or component lifecycle, enabling replay and debugging.
#[derive(Debug, Clone, Default)]
pub struct ArchitectureTrace {
    /// Trace identifier.
    pub id: String,
    /// Human-readable description of what this trace covers.
    pub description: String,
    /// Correlation ID linking this trace to other related traces.
    pub correlation_id: String,
    /// Phase at which this trace started.
    pub start_phase: ArchitecturePhase,
    /// Phase at which this trace ended (if complete).
    pub end_phase: Option<ArchitecturePhase>,
    /// All recorded trace points in order.
    pub trace_points: Vec<TracePoint>,
    /// Metadata key-value pairs associated with this trace.
    pub metadata: HashMap<String, String>,
    /// Whether the trace has been completed.
    pub completed: bool,
    /// Creation timestamp.
    pub created_at: i64,
    /// Completion timestamp (if completed).
    pub completed_at: Option<i64>,
}

impl ArchitectureTrace {
    /// Create a new architecture trace.
    ///
    /// # Arguments
    /// * `description` — Human-readable description of what the trace covers.
    /// * `correlation_id` — Correlation ID for grouping related traces.
    pub fn new(description: &str, correlation_id: &str) -> Result<Self, ArchitectureTraceError> {
        if description.is_empty() {
            return Err(ArchitectureTraceError::InvalidTrace(
                "description must not be empty".to_string(),
            ));
        }
        if correlation_id.is_empty() {
            return Err(ArchitectureTraceError::InvalidTrace(
                "correlation_id must not be empty".to_string(),
            ));
        }

        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        Ok(Self {
            id: uuid::Uuid::new_v4().to_string(),
            description: description.to_string(),
            correlation_id: correlation_id.to_string(),
            start_phase: ArchitecturePhase::Init,
            end_phase: None,
            trace_points: Vec::new(),
            metadata: HashMap::new(),
            completed: false,
            created_at: timestamp,
            completed_at: None,
        })
    }

    /// Start the trace in the given phase.
    ///
    /// Records the initial trace point and sets the start phase.
    pub fn start_trace(
        &mut self,
        phase: ArchitecturePhase,
        component: &str,
        action: &str,
    ) -> Result<&mut Self, ArchitectureTraceError> {
        if self.completed {
            return Err(ArchitectureTraceError::TraceCompleted(self.id.clone()));
        }

        let point = TracePoint::new(
            phase.clone(),
            component,
            action,
            "trace_started",
            &self.correlation_id,
        )?;
        self.trace_points.push(point);
        self.start_phase = phase;

        Ok(self)
    }

    /// Record a trace point during execution.
    ///
    /// # Arguments
    /// * `phase` — The architectural phase.
    /// * `component` — The component involved.
    /// * `action` — The action performed.
    /// * `result` — The outcome description.
    pub fn record_point(
        &mut self,
        phase: ArchitecturePhase,
        component: &str,
        action: &str,
        result: &str,
    ) -> Result<&mut Self, ArchitectureTraceError> {
        if self.completed {
            return Err(ArchitectureTraceError::TraceCompleted(self.id.clone()));
        }

        let point = TracePoint::new(
            phase.clone(),
            component,
            action,
            result,
            &self.correlation_id,
        )?;
        self.trace_points.push(point);

        Ok(self)
    }

    /// End the trace and mark it as complete.
    ///
    /// Records a completion trace point and sets the end phase.
    pub fn end_trace(
        &mut self,
        phase: ArchitecturePhase,
        result: &str,
    ) -> Result<&mut Self, ArchitectureTraceError> {
        if self.completed {
            return Err(ArchitectureTraceError::TraceCompleted(self.id.clone()));
        }

        let point = TracePoint::new(
            phase.clone(),
            "System",
            "trace_ended",
            result,
            &self.correlation_id,
        )?;
        self.trace_points.push(point);
        self.end_phase = Some(phase);
        self.completed = true;

        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.completed_at = Some(timestamp);

        Ok(self)
    }

    /// Get all trace points in order.
    pub fn get_trace_points(&self) -> &[TracePoint] {
        &self.trace_points
    }

    /// Get trace points filtered by phase.
    pub fn get_points_by_phase(&self, phase: &ArchitecturePhase) -> Vec<&TracePoint> {
        self.trace_points
            .iter()
            .filter(|p| &p.phase == phase)
            .collect()
    }

    /// Get trace points filtered by component.
    pub fn get_points_by_component(&self, component: &str) -> Vec<&TracePoint> {
        self.trace_points
            .iter()
            .filter(|p| p.component == component)
            .collect()
    }

    /// Get trace duration in seconds (if completed).
    pub fn duration_seconds(&self) -> Option<u64> {
        match self.completed_at {
            Some(end) => {
                if end >= self.created_at {
                    Some((end - self.created_at) as u64)
                } else {
                    None
                }
            }
            None => None,
        }
    }

    /// Add metadata to the trace.
    pub fn set_metadata(&mut self, key: &str, value: &str) {
        self.metadata.insert(key.to_string(), value.to_string());
    }

    /// Get metadata value by key.
    pub fn get_metadata(&self, key: &str) -> Option<&String> {
        self.metadata.get(key)
    }
}

/// Errors that can occur during architecture trace operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchitectureTraceError {
    /// The trace was already completed and cannot accept new points.
    TraceCompleted(String),
    /// The trace point data is invalid.
    InvalidTracePoint(String),
    /// The trace data is invalid.
    InvalidTrace(String),
    /// Failed to persist the trace.
    PersistenceFailed,
}

impl std::fmt::Display for ArchitectureTraceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TraceCompleted(id) => write!(f, "trace {id} is already completed"),
            Self::InvalidTracePoint(msg) => write!(f, "invalid trace point: {msg}"),
            Self::InvalidTrace(msg) => write!(f, "invalid trace: {msg}"),
            Self::PersistenceFailed => write!(f, "failed to persist trace"),
        }
    }
}

impl std::error::Error for ArchitectureTraceError {}

/// A collection of architecture traces indexed by correlation ID.
///
/// Allows querying traces by correlation, component, or phase.
#[derive(Debug, Clone)]
pub struct ArchitectureTraceRegistry {
    traces: Vec<ArchitectureTrace>,
}

impl Default for ArchitectureTraceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ArchitectureTraceRegistry {
    /// Create a new empty registry.
    pub fn new() -> Self {
        Self { traces: Vec::new() }
    }

    /// Add a trace to the registry.
    pub fn add_trace(&mut self, trace: ArchitectureTrace) {
        self.traces.push(trace);
    }

    /// Find a trace by ID.
    pub fn find_by_id(&self, id: &str) -> Option<&ArchitectureTrace> {
        self.traces.iter().find(|t| t.id == id)
    }

    /// Find traces by correlation ID.
    pub fn find_by_correlation(&self, correlation_id: &str) -> Vec<&ArchitectureTrace> {
        self.traces
            .iter()
            .filter(|t| t.correlation_id == correlation_id)
            .collect()
    }

    /// Find traces by component.
    pub fn find_by_component(&self, component: &str) -> Vec<&ArchitectureTrace> {
        self.traces
            .iter()
            .filter(|t| t.trace_points.iter().any(|p| p.component == component))
            .collect()
    }

    /// Find completed traces.
    pub fn find_completed(&self) -> Vec<&ArchitectureTrace> {
        self.traces.iter().filter(|t| t.completed).collect()
    }

    /// Find active (non-completed) traces.
    pub fn find_active(&self) -> Vec<&ArchitectureTrace> {
        self.traces.iter().filter(|t| !t.completed).collect()
    }

    /// Get all traces.
    pub fn all_traces(&self) -> &[ArchitectureTrace] {
        &self.traces
    }

    /// Remove a trace by ID.
    pub fn remove_trace(&mut self, id: &str) -> Option<ArchitectureTrace> {
        if let Some(pos) = self.traces.iter().position(|t| t.id == id) {
            Some(self.traces.remove(pos))
        } else {
            None
        }
    }
}
