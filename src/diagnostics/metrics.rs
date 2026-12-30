//! Metrics collection — Per Architecture Appendix A (diagnostics/metrics.rs).
//!
//! Provides metrics collection and aggregation for response times,
//! error rates, throughput, and other key performance indicators.

use std::collections::HashMap;
use std::time::Instant;

use chrono::Utc;
use serde::Serialize;

/// Kind of metric being tracked.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub enum MetricKind {
    /// Latency / response time in milliseconds.
    Latency,
    /// Error count or rate.
    ErrorRate,
    /// Operations per second.
    Throughput,
    /// Queue depth or pending items.
    QueueDepth,
    /// Cache hit ratio.
    CacheHitRatio,
    /// Custom or untyped metric.
    Custom(String),
}

impl MetricKind {
    /// Returns a human-readable label for this metric kind.
    pub fn label(&self) -> &str {
        match self {
            MetricKind::Latency => "latency",
            MetricKind::ErrorRate => "error_rate",
            MetricKind::Throughput => "throughput",
            MetricKind::QueueDepth => "queue_depth",
            MetricKind::CacheHitRatio => "cache_hit_ratio",
            MetricKind::Custom(label) => label,
        }
    }
}

/// A single metric value with context.
#[derive(Debug, Clone)]
pub struct MetricValue {
    /// The kind of metric.
    pub kind: MetricKind,
    /// The measured value.
    pub value: f64,
    /// Optional tags for categorization.
    pub tags: HashMap<String, String>,
    /// When the metric was recorded (UNIX timestamp).
    pub timestamp: i64,
}

impl MetricValue {
    /// Create a new metric value.
    pub fn new(kind: MetricKind, value: f64, tags: HashMap<String, String>) -> Self {
        Self {
            kind,
            value,
            tags,
            timestamp: Utc::now().timestamp(),
        }
    }

    /// Create a latency metric with a response time.
    pub fn latency(name: &str, value_ms: f64) -> Self {
        let mut tags = HashMap::new();
        tags.insert("name".to_string(), name.to_string());
        MetricValue {
            kind: MetricKind::Latency,
            value: value_ms,
            tags,
            timestamp: Utc::now().timestamp(),
        }
    }

    /// Create an error rate metric.
    pub fn error_rate(name: &str, rate: f64) -> Self {
        let mut tags = HashMap::new();
        tags.insert("name".to_string(), name.to_string());
        MetricValue {
            kind: MetricKind::ErrorRate,
            value: rate,
            tags,
            timestamp: Utc::now().timestamp(),
        }
    }

    /// Create a throughput metric.
    pub fn throughput(name: &str, ops_per_sec: f64) -> Self {
        let mut tags = HashMap::new();
        tags.insert("name".to_string(), name.to_string());
        MetricValue {
            kind: MetricKind::Throughput,
            value: ops_per_sec,
            tags,
            timestamp: Utc::now().timestamp(),
        }
    }
}

/// Aggregated metric statistics.
#[derive(Debug, Clone, Serialize)]
pub struct AggregatedMetric {
    /// Metric kind.
    pub kind: MetricKind,
    /// Total number of samples.
    pub sample_count: usize,
    /// Minimum value observed.
    pub min: f64,
    /// Maximum value observed.
    pub max: f64,
    /// Average (mean) value.
    pub mean: f64,
    /// Median value.
    pub median: f64,
    /// Sum of all values.
    pub sum: f64,
    /// Optional tags.
    pub tags: HashMap<String, String>,
}

impl AggregatedMetric {
    /// Compute aggregation from a list of raw values.
    pub fn from_values(
        kind: MetricKind,
        values: &[f64],
        tags: HashMap<String, String>,
    ) -> Option<Self> {
        if values.is_empty() {
            return None;
        }

        let mut sorted = values.to_vec();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

        let count = sorted.len();
        let min = sorted.first().copied().unwrap_or(0.0);
        let max = sorted.last().copied().unwrap_or(0.0);
        let sum: f64 = sorted.iter().sum();
        let mean = sum / count as f64;

        let median = if count.is_multiple_of(2) {
            let mid = count / 2;
            (sorted[mid - 1] + sorted[mid]) / 2.0
        } else {
            sorted[count / 2]
        };

        Some(AggregatedMetric {
            kind,
            sample_count: count,
            min,
            max,
            mean,
            median,
            sum,
            tags,
        })
    }

    /// Returns a human-readable summary.
    pub fn summary(&self) -> String {
        format!(
            "{}(n={}, min={:.2}, max={:.2}, mean={:.2}, median={:.2})",
            self.kind.label(),
            self.sample_count,
            self.min,
            self.max,
            self.mean,
            self.median,
        )
    }
}

/// Collector that records and aggregates metrics over time windows.
pub struct MetricCollector {
    /// Per-kind metric samples.
    samples: HashMap<String, Vec<f64>>,
    /// Error counts per kind.
    error_counts: HashMap<String, u64>,
    /// Operation counts per kind.
    operation_counts: HashMap<String, u64>,
    /// Tag overrides per kind.
    tags: HashMap<String, HashMap<String, String>>,
}

impl Default for MetricCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl MetricCollector {
    /// Create a new empty collector.
    pub fn new() -> Self {
        Self {
            samples: HashMap::new(),
            error_counts: HashMap::new(),
            operation_counts: HashMap::new(),
            tags: HashMap::new(),
        }
    }

    /// Record a raw metric value.
    pub fn record(&mut self, kind: MetricKind, value: f64, tags: HashMap<String, String>) {
        let key = match &kind {
            MetricKind::Custom(n) => n.clone(),
            _ => kind.label().to_string(),
        };

        self.samples.entry(key.clone()).or_default().push(value);

        if !tags.is_empty() {
            self.tags.entry(key).or_default().extend(tags);
        }
    }

    /// Record a latency measurement with a start timestamp.
    pub fn record_latency(&mut self, kind: MetricKind, start: Instant) {
        let elapsed = start.elapsed();
        let value_ms = elapsed.as_secs_f64() * 1000.0;
        self.record(kind, value_ms, HashMap::new());
    }

    /// Record an operation outcome (success or failure).
    pub fn record_operation(&mut self, kind: MetricKind, success: bool) {
        let key = match &kind {
            MetricKind::Custom(n) => n.clone(),
            _ => kind.label().to_string(),
        };

        self.operation_counts
            .entry(key.clone())
            .and_modify(|c| *c += 1)
            .or_insert(1);

        if !success {
            self.error_counts
                .entry(key)
                .and_modify(|c| *c += 1)
                .or_insert(1);
        }
    }

    /// Get error rate for a kind (errors / total operations).
    pub fn error_rate(&self, kind: &MetricKind) -> f64 {
        let key = match kind {
            MetricKind::Custom(n) => n,
            _ => kind.label(),
        };

        let errors = self.error_counts.get(key).copied().unwrap_or(0);
        let total = self.operation_counts.get(key).copied().unwrap_or(0);

        if total == 0 {
            0.0
        } else {
            errors as f64 / total as f64
        }
    }

    /// Get throughput for a kind (operations per second over last 60 seconds).
    pub fn throughput(&self, kind: &MetricKind, window_seconds: u64) -> f64 {
        let key = match kind {
            MetricKind::Custom(n) => n,
            _ => kind.label(),
        };

        let total = self.operation_counts.get(key).copied().unwrap_or(0);

        if window_seconds == 0 {
            total as f64
        } else {
            total as f64 / window_seconds as f64
        }
    }

    /// Get aggregated statistics for a metric kind.
    pub fn aggregate(&self, kind: &MetricKind) -> Option<AggregatedMetric> {
        let key = match kind {
            MetricKind::Custom(n) => n,
            _ => kind.label(),
        };

        if let Some(values) = self.samples.get(key) {
            let tags = self.tags.get(key).cloned().unwrap_or_default();
            AggregatedMetric::from_values(kind.clone(), values, tags)
        } else {
            None
        }
    }

    /// Get all aggregated metrics.
    pub fn all_aggregated(&self) -> Vec<AggregatedMetric> {
        let mut results = Vec::new();

        for (key, values) in &self.samples {
            let kind = self.key_to_kind(key);
            if let Some(agg) = AggregatedMetric::from_values(kind, values, HashMap::new()) {
                results.push(agg);
            }
        }

        results
    }

    /// Get the current error rate across all tracked kinds.
    pub fn overall_error_rate(&self) -> f64 {
        let total_errors: u64 = self.error_counts.values().sum();
        let total_ops: u64 = self.operation_counts.values().sum();

        if total_ops == 0 {
            0.0
        } else {
            total_errors as f64 / total_ops as f64
        }
    }

    /// Clear all recorded data.
    pub fn clear(&mut self) {
        self.samples.clear();
        self.error_counts.clear();
        self.operation_counts.clear();
        self.tags.clear();
    }

    /// Convert a string key back to a MetricKind.
    fn key_to_kind(&self, key: &str) -> MetricKind {
        if let Some(kind) = self.string_to_kind(key) {
            return kind;
        }

        if key.contains("latency") || key.contains("response") {
            return MetricKind::Latency;
        }
        if key.contains("error") {
            return MetricKind::ErrorRate;
        }
        if key.contains("throughput") || key.contains("ops") {
            return MetricKind::Throughput;
        }

        MetricKind::Custom(key.to_string())
    }

    fn string_to_kind(&self, key: &str) -> Option<MetricKind> {
        if self.samples.contains_key(key) && !self.samples[key].is_empty() {
            return None;
        }
        None
    }
}
