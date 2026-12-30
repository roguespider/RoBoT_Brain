//! Trace Visualization Interface — Generating trace views for debugging and monitoring.
//!
//! Per Architecture §27.12 (Cognitive Visualization Interface): provides
//! multiple view types for exploring traces, timelines, graphs, and
//! performance dashboards, all compatible with JSON serialization.

use std::collections::HashMap;

use crate::tracing::profiler::Profiler;
use crate::tracing::spans::{Span, SpanCollection};

/// The type of trace view to generate.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TraceView {
    /// Chronological timeline of events.
    Timeline,
    /// Node-edge graph of trace relationships.
    Graph,
    /// Flat list of events with details.
    EventList,
    /// Aggregated performance dashboard.
    PerformanceDashboard,
}

impl TraceView {
    /// Return the view type label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Timeline => "Timeline",
            Self::Graph => "Graph",
            Self::EventList => "EventList",
            Self::PerformanceDashboard => "PerformanceDashboard",
        }
    }
}

/// A chronological timeline view of events.
///
/// Events are ordered by timestamp with start/end times for each span.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TimelineView {
    /// View type identifier.
    pub view_type: String,
    /// Title of the timeline.
    pub title: String,
    /// Events in chronological order.
    pub events: Vec<TimelineEntry>,
    /// Total duration in milliseconds.
    pub total_duration_ms: Option<u64>,
    /// Event count.
    pub event_count: usize,
}

/// A single entry in a timeline view.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TimelineEntry {
    /// Unique identifier.
    pub id: String,
    /// Event or span name.
    pub name: String,
    /// Start timestamp (unix epoch seconds).
    pub start_timestamp: i64,
    /// End timestamp (unix epoch seconds), if completed.
    pub end_timestamp: Option<i64>,
    /// Duration in milliseconds, if known.
    pub duration_ms: Option<u64>,
    /// Additional attributes.
    pub attributes: HashMap<String, String>,
}

impl TimelineEntry {
    /// Create a timeline entry from a span.
    pub fn from_span(span: &Span) -> Self {
        Self {
            id: span.id.clone(),
            name: span.name.clone(),
            start_timestamp: span.timing.start_timestamp,
            end_timestamp: span.timing.end_timestamp,
            duration_ms: span.duration_ms(),
            attributes: span.attributes.clone(),
        }
    }

    /// Create a timeline entry for a generic event.
    pub fn new_event(
        id: &str,
        name: &str,
        start_timestamp: i64,
        duration_ms: Option<u64>,
        attributes: HashMap<String, String>,
    ) -> Self {
        let end_timestamp = duration_ms.map(|d| start_timestamp + (d as i64 / 1000));
        Self {
            id: id.to_string(),
            name: name.to_string(),
            start_timestamp,
            end_timestamp,
            duration_ms,
            attributes,
        }
    }
}

/// A node-edge graph view of trace relationships.
///
/// Nodes represent spans or components; edges represent parent-child
/// or causal relationships.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize)]
pub struct GraphView {
    /// View type identifier.
    pub view_type: String,
    /// Title of the graph.
    pub title: String,
    /// Graph nodes.
    pub nodes: Vec<GraphNode>,
    /// Graph edges.
    pub edges: Vec<GraphEdge>,
}

/// A node in the trace graph.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct GraphNode {
    /// Unique node identifier.
    pub id: String,
    /// Display label.
    pub label: String,
    /// Node type (span, component, system).
    pub node_type: String,
    /// Node attributes for styling or metadata.
    pub attributes: HashMap<String, String>,
}

/// An edge in the trace graph.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct GraphEdge {
    /// Source node ID.
    pub source: String,
    /// Target node ID.
    pub target: String,
    /// Edge label (relationship type).
    pub label: String,
    /// Edge attributes.
    pub attributes: HashMap<String, String>,
}

/// A flat event list view with full details.
///
/// Each event includes its type, description, timestamp, and metadata.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct EventListView {
    /// View type identifier.
    pub view_type: String,
    /// Title of the event list.
    pub title: String,
    /// Total event count.
    pub total_count: usize,
    /// Events with their details.
    pub events: Vec<EventListItem>,
}

/// A single item in an event list.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct EventListItem {
    /// Unique identifier.
    pub id: String,
    /// Event type.
    pub event_type: String,
    /// Description of the event.
    pub description: String,
    /// Timestamp.
    pub timestamp: i64,
    /// Correlation ID.
    pub correlation_id: String,
    /// Additional metadata.
    pub metadata: HashMap<String, String>,
}

/// A performance dashboard view with aggregated metrics.
///
/// Displays summary statistics, category breakdowns, and trends.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PerformanceDashboardView {
    /// View type identifier.
    pub view_type: String,
    /// Title of the dashboard.
    pub title: String,
    /// Overall summary metrics.
    pub summary: HashMap<String, String>,
    /// Per-category statistics.
    pub category_stats: Vec<DashboardCategoryStat>,
    /// Recent performance trend data.
    pub trend_data: Vec<TrendPoint>,
    /// Alert thresholds that have been exceeded.
    pub alerts: Vec<DashboardAlert>,
}

/// Statistics for a single category in the dashboard.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DashboardCategoryStat {
    /// Category name.
    pub category: String,
    /// Average value.
    pub avg: f64,
    /// Maximum value.
    pub max: f64,
    /// 95th percentile.
    pub p95: f64,
    /// Number of measurements.
    pub count: u64,
    /// Status indicator (ok, warning, critical).
    pub status: String,
}

/// A single point in a performance trend.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TrendPoint {
    /// Timestamp of the data point.
    pub timestamp: i64,
    /// The metric value at this point.
    pub value: f64,
    /// Category this point belongs to.
    pub category: String,
}

/// An alert in the performance dashboard.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DashboardAlert {
    /// Alert severity (info, warning, critical).
    pub severity: String,
    /// Alert message.
    pub message: String,
    /// Category that triggered the alert.
    pub category: String,
    /// Threshold value that was exceeded.
    pub threshold: f64,
    /// Actual value that triggered the alert.
    pub actual_value: f64,
}

/// Trace visualizer for generating different trace views.
///
/// Coordinates with span collections, profilers, and event stores
/// to produce structured visualization data.
#[derive(Debug, Clone)]
pub struct TraceVisualizer {
    /// Name identifier for this visualizer.
    pub name: String,
    /// Source span collection (if visualizing spans).
    span_collection: Option<SpanCollection>,
    /// Source profiler (if visualizing metrics).
    profiler: Option<Profiler>,
}

impl TraceVisualizer {
    /// Create a new trace visualizer.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            span_collection: None,
            profiler: None,
        }
    }

    /// Create a visualizer with a span collection.
    pub fn with_spans(span_collection: SpanCollection) -> Self {
        Self {
            name: "span_visualizer".to_string(),
            span_collection: Some(span_collection),
            profiler: None,
        }
    }

    /// Create a visualizer with a profiler.
    pub fn with_profiler(profiler: Profiler) -> Self {
        Self {
            name: "profiler_visualizer".to_string(),
            span_collection: None,
            profiler: Some(profiler),
        }
    }

    /// Generate a timeline view from the configured data sources.
    ///
    /// Spans from the configured span collection are ordered
    /// chronologically with start/end times.
    pub fn generate_timeline(&self) -> Result<TimelineView, VisualizationError> {
        let events = match &self.span_collection {
            Some(collection) => {
                let mut entries: Vec<TimelineEntry> = collection
                    .all_spans()
                    .iter()
                    .map(TimelineEntry::from_span)
                    .collect();
                entries.sort_by_key(|e| e.start_timestamp);
                entries
            }
            None => Vec::new(),
        };

        let total_duration_ms = events
            .first()
            .and_then(|first| {
                events
                    .last()
                    .and_then(|last| match (first.start_timestamp, last.end_timestamp) {
                        (start, Some(end)) => {
                            if end >= start {
                                Some((end - start) as u64 * 1000)
                            } else {
                                None
                            }
                        }
                        _ => None,
                    })
            })
            .or_else(|| events.first().and_then(|e| e.duration_ms));

        let event_count = events.len();
        Ok(TimelineView {
            view_type: "Timeline".to_string(),
            title: format!("Trace Timeline: {}", self.name),
            events,
            total_duration_ms,
            event_count,
        })
    }

    /// Generate a graph view showing span relationships.
    ///
    /// Creates nodes for each span and edges for parent-child relationships.
    pub fn generate_graph(&self) -> Result<GraphView, VisualizationError> {
        let spans = match &self.span_collection {
            Some(collection) => collection.all_spans().to_vec(),
            None => Vec::new(),
        };

        let nodes: Vec<GraphNode> = spans
            .iter()
            .map(|span| GraphNode {
                id: span.id.clone(),
                label: format!("{} ({})", span.name, span.kind.label()),
                node_type: span.kind.label().to_string(),
                attributes: span.attributes.clone(),
            })
            .collect();

        let edges: Vec<GraphEdge> = spans
            .iter()
            .filter_map(|span| {
                span.parent_id().map(|parent_id| GraphEdge {
                    source: parent_id.to_string(),
                    target: span.id.clone(),
                    label: "parent_of".to_string(),
                    attributes: HashMap::new(),
                })
            })
            .collect();

        Ok(GraphView {
            view_type: "Graph".to_string(),
            title: format!("Trace Graph: {}", self.name),
            nodes,
            edges,
        })
    }

    /// Generate an event list view from the span collection.
    ///
    /// Each span and its events are converted to flat list items.
    pub fn generate_event_list(&self) -> Result<EventListView, VisualizationError> {
        let spans = match &self.span_collection {
            Some(collection) => collection.all_spans().to_vec(),
            None => Vec::new(),
        };

        let mut items: Vec<EventListItem> = spans
            .iter()
            .map(|span| {
                let duration = span.duration_ms().unwrap_or(0);
                let status_label = if span.ended {
                    span.status.label().to_string()
                } else {
                    "active".to_string()
                };
                EventListItem {
                    id: span.id.clone(),
                    event_type: span.kind.label().to_string(),
                    description: format!(
                        "Span '{}' ended at {}ms with status {}",
                        span.name, duration, status_label
                    ),
                    timestamp: span.timing.start_timestamp,
                    correlation_id: span.context.trace_id.clone(),
                    metadata: span.attributes.clone(),
                }
            })
            .collect();

        items.sort_by_key(|e| e.timestamp);

        Ok(EventListView {
            view_type: "EventList".to_string(),
            title: format!("Event List: {}", self.name),
            total_count: items.len(),
            events: items,
        })
    }

    /// Generate a performance dashboard view from the profiler.
    ///
    /// Aggregates metrics by category and computes summary statistics.
    pub fn generate_dashboard(&self) -> Result<PerformanceDashboardView, VisualizationError> {
        let profiler = match &self.profiler {
            Some(p) => p,
            None => {
                return Err(VisualizationError::NoProfiler);
            }
        };

        let mut summary = HashMap::new();
        summary.insert(
            "total_measurements".to_string(),
            profiler.measurement_count().to_string(),
        );
        summary.insert("profiler_name".to_string(), self.name.clone());

        let categories = [
            crate::tracing::profiler::MetricCategory::Model,
            crate::tracing::profiler::MetricCategory::Memory,
            crate::tracing::profiler::MetricCategory::Worker,
            crate::tracing::profiler::MetricCategory::Database,
            crate::tracing::profiler::MetricCategory::System,
        ];

        let category_stats: Vec<DashboardCategoryStat> = categories
            .iter()
            .filter_map(|cat| {
                let cat_copy = *cat;
                let cat_label = cat.label().to_string();
                let stats = profiler.get_statistics(cat_copy)?;
                let status = if stats.avg > 1000.0 {
                    "critical".to_string()
                } else if stats.avg > 500.0 {
                    "warning".to_string()
                } else {
                    "ok".to_string()
                };
                Some(DashboardCategoryStat {
                    category: cat_label,
                    avg: stats.avg,
                    max: stats.max,
                    p95: stats.p95,
                    count: stats.count,
                    status,
                })
            })
            .collect();

        let trend_data: Vec<TrendPoint> = categories
            .iter()
            .flat_map(|cat| {
                let cat_copy = *cat;
                let cat_label = cat.label().to_string();
                let records = profiler.get_records_by_category(cat_copy);
                records
                    .into_iter()
                    .map(|r| TrendPoint {
                        timestamp: r.timestamp,
                        value: r.value,
                        category: cat_label.clone(),
                    })
                    .collect::<Vec<_>>()
            })
            .collect();

        let alerts: Vec<DashboardAlert> = category_stats
            .iter()
            .filter(|s| s.status == "critical" || s.status == "warning")
            .map(|s| DashboardAlert {
                severity: if s.status == "critical" {
                    "critical".to_string()
                } else {
                    "warning".to_string()
                },
                message: format!(
                    "{} avg {:.2}ms exceeds threshold (p95={:.2})",
                    s.category, s.avg, s.p95
                ),
                category: s.category.clone(),
                threshold: s.p95,
                actual_value: s.avg,
            })
            .collect();

        Ok(PerformanceDashboardView {
            view_type: "PerformanceDashboard".to_string(),
            title: format!("Performance Dashboard: {}", self.name),
            summary,
            category_stats,
            trend_data,
            alerts,
        })
    }

    /// Generate a specific view type.
    pub fn generate_view(
        &self,
        view_type: TraceView,
    ) -> Result<serde_json::Value, VisualizationError> {
        let json_value = match view_type {
            TraceView::Timeline => {
                let timeline = self.generate_timeline()?;
                serde_json::to_value(timeline)
                    .map_err(|e| VisualizationError::SerializationError(e.to_string()))?
            }
            TraceView::Graph => {
                let graph = self.generate_graph()?;
                serde_json::to_value(graph)
                    .map_err(|e| VisualizationError::SerializationError(e.to_string()))?
            }
            TraceView::EventList => {
                let event_list = self.generate_event_list()?;
                serde_json::to_value(event_list)
                    .map_err(|e| VisualizationError::SerializationError(e.to_string()))?
            }
            TraceView::PerformanceDashboard => {
                let dashboard = self.generate_dashboard()?;
                serde_json::to_value(dashboard)
                    .map_err(|e| VisualizationError::SerializationError(e.to_string()))?
            }
        };
        Ok(json_value)
    }
}

/// Errors that can occur during trace visualization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VisualizationError {
    /// No profiler is configured for dashboard generation.
    NoProfiler,
    /// Serialization of the view failed.
    SerializationError(String),
    /// The requested view type has no data.
    NoData(String),
}

impl std::fmt::Display for VisualizationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoProfiler => write!(f, "no profiler configured"),
            Self::SerializationError(msg) => write!(f, "serialization error: {msg}"),
            Self::NoData(msg) => write!(f, "no data for view: {msg}"),
        }
    }
}

impl std::error::Error for VisualizationError {}
