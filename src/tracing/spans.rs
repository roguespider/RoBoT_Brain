//! Execution Spans — OpenTelemetry-style span model for tracing execution flow.
//!
//! Per Architecture §27.3 (Cognitive Trace Model): spans represent individual
//! execution operations with timing, attributes, events, and status,
//! linked together via trace IDs to form complete execution traces.

use std::collections::HashMap;
use std::time::SystemTime;

use crate::tracing::events::CognitiveEvent;

/// Unique identifier for a span.
pub type SpanId = String;

/// Unique identifier for a trace (a collection of related spans).
pub type TraceId = String;

/// Kind of span, indicating the span's role in the trace.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum SpanKind {
    /// Internal operation with no remote calls.
    #[default]
    Internal,
    /// Span represents a server-side operation.
    Server,
    /// Span represents a client-side operation.
    Client,
    /// Span represents a producer in a messaging system.
    Producer,
    /// Span represents a consumer in a messaging system.
    Consumer,
}

impl SpanKind {
    /// Return the span kind label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Internal => "Internal",
            Self::Server => "Server",
            Self::Client => "Client",
            Self::Producer => "Producer",
            Self::Consumer => "Consumer",
        }
    }
}

/// Timing information for a span.
///
/// Tracks the start time, optional end time, and computed duration.
#[derive(Debug, Clone, PartialEq)]
pub struct TimingInfo {
    /// Start timestamp (unix epoch seconds).
    pub start_timestamp: i64,
    /// End timestamp (unix epoch seconds), if the span has ended.
    pub end_timestamp: Option<i64>,
    /// Computed duration in milliseconds.
    pub duration_ms: Option<u64>,
}

impl TimingInfo {
    /// Create a new timing info with the given start timestamp.
    pub fn new(start_timestamp: i64) -> Self {
        Self {
            start_timestamp,
            end_timestamp: None,
            duration_ms: None,
        }
    }

    /// End the timing and compute the duration.
    pub fn end(&mut self) {
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(self.start_timestamp);
        self.end_timestamp = Some(now);
        self.duration_ms = if now >= self.start_timestamp {
            Some((now - self.start_timestamp) as u64 * 1000)
        } else {
            None
        };
    }

    /// Check if the timing is currently active (has not ended).
    pub fn is_active(&self) -> bool {
        self.end_timestamp.is_none()
    }
}

/// Context that links a span to its parent span and trace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanContext {
    /// The trace ID this span belongs to.
    pub trace_id: TraceId,
    /// The parent span ID, if this span has a parent.
    pub parent_span_id: Option<SpanId>,
}

impl SpanContext {
    /// Create a root span context (no parent).
    pub fn root(trace_id: &str) -> Self {
        Self {
            trace_id: trace_id.to_string(),
            parent_span_id: None,
        }
    }

    /// Create a child span context.
    pub fn child(trace_id: &str, parent_span_id: &str) -> Self {
        Self {
            trace_id: trace_id.to_string(),
            parent_span_id: Some(parent_span_id.to_string()),
        }
    }

    /// Check if this context represents a root span.
    pub fn is_root(&self) -> bool {
        self.parent_span_id.is_none()
    }
}

/// A single execution span representing an operation within a trace.
///
/// Spans have a name, kind, timing, status, attributes, and events.
/// They form a tree structure through parent-child relationships.
#[derive(Debug, Clone)]
pub struct Span {
    /// Unique identifier for this span.
    pub id: SpanId,
    /// Context linking this span to its trace and parent.
    pub context: SpanContext,
    /// Name describing the operation.
    pub name: String,
    /// Kind of the span.
    pub kind: SpanKind,
    /// Timing information.
    pub timing: TimingInfo,
    /// Status of the span (ok, error, unset).
    pub status: SpanStatus,
    /// Attributes (key-value pairs) describing the span.
    pub attributes: HashMap<String, String>,
    /// Events recorded during the span.
    pub events: Vec<SpanEvent>,
    /// Whether the span has ended.
    pub ended: bool,
}

impl Span {
    /// Create a new span without starting it.
    ///
    /// Use [`SpanBuilder`] for fluent creation, or call [`Span::start`]
    /// after construction to begin timing.
    pub fn new(
        name: &str,
        trace_id: &str,
        parent_span_id: Option<&str>,
        kind: SpanKind,
    ) -> Result<Self, SpanError> {
        if name.is_empty() {
            return Err(SpanError::InvalidSpan(
                "span name must not be empty".to_string(),
            ));
        }

        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        Ok(Self {
            id: uuid::Uuid::new_v4().to_string(),
            context: match parent_span_id {
                Some(parent) => SpanContext::child(trace_id, parent),
                None => SpanContext::root(trace_id),
            },
            name: name.to_string(),
            kind,
            timing: TimingInfo::new(timestamp),
            status: SpanStatus::Unset,
            attributes: HashMap::new(),
            events: Vec::new(),
            ended: false,
        })
    }

    /// Start the span timing.
    ///
    /// Returns an error if the span has already started or ended.
    pub fn start(&mut self) -> Result<&mut Self, SpanError> {
        if self.ended {
            return Err(SpanError::SpanEnded(self.id.clone()));
        }
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(self.timing.start_timestamp);
        self.timing.start_timestamp = now;
        Ok(self)
    }

    /// End the span and record the completion time.
    ///
    /// # Arguments
    /// * `status` — The final status of the operation.
    pub fn end(&mut self, status: SpanStatus) -> Result<&mut Self, SpanError> {
        if self.ended {
            return Err(SpanError::SpanEnded(self.id.clone()));
        }
        self.status = status;
        self.timing.end();
        self.ended = true;
        Ok(self)
    }

    /// Add an event to this span.
    ///
    /// Events capture named moments during span execution with optional attributes.
    pub fn add_event(
        &mut self,
        name: &str,
        attributes: HashMap<String, String>,
    ) -> Result<&mut Self, SpanError> {
        if self.ended {
            return Err(SpanError::SpanEnded(self.id.clone()));
        }
        if name.is_empty() {
            return Err(SpanError::InvalidSpan(
                "event name must not be empty".to_string(),
            ));
        }

        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        self.events.push(SpanEvent {
            name: name.to_string(),
            timestamp,
            attributes,
        });

        Ok(self)
    }

    /// Set the span status.
    pub fn set_status(&mut self, status: SpanStatus) {
        self.status = status;
    }

    /// Add an attribute to this span.
    pub fn add_attribute(&mut self, key: &str, value: &str) {
        self.attributes.insert(key.to_string(), value.to_string());
    }

    /// Get the span's parent ID, if any.
    pub fn parent_id(&self) -> Option<&str> {
        self.context.parent_span_id.as_deref()
    }

    /// Get the trace ID this span belongs to.
    pub fn trace_id(&self) -> &str {
        &self.context.trace_id
    }

    /// Compute the span's duration in milliseconds.
    pub fn duration_ms(&self) -> Option<u64> {
        self.timing.duration_ms
    }

    /// Check if this span is currently active (has not ended).
    pub fn is_active(&self) -> bool {
        !self.ended
    }

    /// Convert the span to a CognitiveEvent for integration with the event system.
    pub fn to_cognitive_event(&self) -> Option<CognitiveEvent> {
        if !self.ended {
            return None;
        }
        let payload = serde_json::json!({
            "span_id": self.id,
            "trace_id": self.context.trace_id,
            "name": self.name,
            "kind": self.kind.label(),
            "duration_ms": self.timing.duration_ms,
            "status": self.status.label(),
            "event_count": self.events.len(),
            "attribute_count": self.attributes.len(),
        });
        use crate::tracing::events::CognitiveEventType;
        Some(CognitiveEvent::new(
            CognitiveEventType::PerformanceRecorded,
            "span",
            &self.id,
            &self.context.trace_id,
            payload,
        ))
    }
}

/// Status of a span operation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SpanStatus {
    /// Status not set.
    #[default]
    Unset,
    /// Operation completed successfully.
    Ok,
    /// Operation failed with an error.
    Error,
}

impl SpanStatus {
    /// Return the status label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Unset => "Unset",
            Self::Ok => "Ok",
            Self::Error => "Error",
        }
    }
}

impl std::fmt::Display for SpanStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.label())
    }
}

/// An event recorded within a span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanEvent {
    /// Event name.
    pub name: String,
    /// Timestamp when the event occurred.
    pub timestamp: i64,
    /// Attributes associated with the event.
    pub attributes: HashMap<String, String>,
}

/// Fluent builder for constructing spans.
///
/// Provides a chainable API for configuring span properties before creation.
/// Example:
/// ```
/// let span = SpanBuilder::new("operation_name")
///     .with_kind(SpanKind::Client)
///     .with_attribute("http.method", "GET")
///     .build(trace_id, parent_id);
/// ```
#[derive(Debug, Clone)]
pub struct SpanBuilder {
    name: String,
    kind: SpanKind,
    attributes: HashMap<String, String>,
}

impl SpanBuilder {
    /// Create a new builder with the given span name.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            kind: SpanKind::default(),
            attributes: HashMap::new(),
        }
    }

    /// Set the span kind.
    pub fn with_kind(mut self, kind: SpanKind) -> Self {
        self.kind = kind;
        self
    }

    /// Set the span kind from a string label.
    pub fn with_kind_label(mut self, label: &str) -> Self {
        let kind = match label {
            "Server" => SpanKind::Server,
            "Client" => SpanKind::Client,
            "Producer" => SpanKind::Producer,
            "Consumer" => SpanKind::Consumer,
            _ => SpanKind::Internal,
        };
        self.kind = kind;
        self
    }

    /// Add an attribute.
    pub fn with_attribute(mut self, key: &str, value: &str) -> Self {
        self.attributes.insert(key.to_string(), value.to_string());
        self
    }

    /// Add multiple attributes.
    pub fn with_attributes(mut self, attrs: HashMap<String, String>) -> Self {
        self.attributes.extend(attrs);
        self
    }

    /// Build the span with the given trace and parent context.
    ///
    /// # Arguments
    /// * `trace_id` — The trace this span belongs to.
    /// * `parent_span_id` — Optional parent span ID.
    pub fn build(self, trace_id: &str, parent_span_id: Option<&str>) -> Result<Span, SpanError> {
        let mut span = Span::new(&self.name, trace_id, parent_span_id, self.kind)?;
        for (key, value) in self.attributes {
            span.add_attribute(&key, &value);
        }
        Ok(span)
    }
}

impl Default for SpanBuilder {
    fn default() -> Self {
        Self::new("")
    }
}

/// Errors that can occur during span operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpanError {
    /// The span has already ended and cannot be modified.
    SpanEnded(String),
    /// The span data is invalid.
    InvalidSpan(String),
    /// The trace ID is invalid.
    InvalidTraceId(String),
}

impl std::fmt::Display for SpanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SpanEnded(id) => write!(f, "span {id} has ended"),
            Self::InvalidSpan(msg) => write!(f, "invalid span: {msg}"),
            Self::InvalidTraceId(msg) => write!(f, "invalid trace ID: {msg}"),
        }
    }
}

impl std::error::Error for SpanError {}

/// A collection of spans organized by trace ID.
///
/// Allows querying spans by trace, finding child spans, and computing
/// aggregate metrics.
#[derive(Debug, Clone)]
pub struct SpanCollection {
    spans: Vec<Span>,
}

impl SpanCollection {
    /// Create a new empty span collection.
    pub fn new() -> Self {
        Self { spans: Vec::new() }
    }

    /// Add a span to the collection.
    pub fn add_span(&mut self, span: Span) {
        self.spans.push(span);
    }

    /// Get all spans in the collection.
    pub fn all_spans(&self) -> &[Span] {
        &self.spans
    }

    /// Get spans belonging to a specific trace.
    pub fn get_spans_by_trace(&self, trace_id: &str) -> Vec<&Span> {
        self.spans
            .iter()
            .filter(|s| s.trace_id() == trace_id)
            .collect()
    }

    /// Get child spans of a specific parent span.
    pub fn get_child_spans(&self, parent_span_id: &str) -> Vec<&Span> {
        self.spans
            .iter()
            .filter(|s| s.parent_id() == Some(parent_span_id))
            .collect()
    }

    /// Get all ended spans.
    pub fn get_ended_spans(&self) -> Vec<&Span> {
        self.spans.iter().filter(|s| !s.is_active()).collect()
    }

    /// Get all active (non-ended) spans.
    pub fn get_active_spans(&self) -> Vec<&Span> {
        self.spans.iter().filter(|s| s.is_active()).collect()
    }

    /// Compute average duration of ended spans for a trace.
    pub fn average_duration_ms(&self, trace_id: &str) -> Option<f64> {
        let trace_spans = self.get_spans_by_trace(trace_id);
        let durations: Vec<u64> = trace_spans.iter().filter_map(|s| s.duration_ms()).collect();
        if durations.is_empty() {
            None
        } else {
            let sum: u64 = durations.iter().sum();
            Some(sum as f64 / durations.len() as f64)
        }
    }

    /// Remove all spans for a given trace ID.
    pub fn remove_trace_spans(&mut self, trace_id: &str) -> Vec<Span> {
        self.spans.retain(|s| s.trace_id() != trace_id);
        self.spans
            .iter()
            .filter(|s| s.context.trace_id == trace_id)
            .cloned()
            .collect()
    }
}

impl Default for SpanCollection {
    fn default() -> Self {
        Self::new()
    }
}
