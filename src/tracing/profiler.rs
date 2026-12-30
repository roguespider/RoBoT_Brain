//! Performance Profiling — Collecting and analyzing performance metrics.
//!
//! Per Architecture §27.15 (Performance Monitoring): tracks metrics across
//! model inference, memory operations, worker execution, database queries,
//! and system resources, with statistical analysis including percentiles.

use std::collections::HashMap;
use std::time::SystemTime;

/// Category of a performance metric.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MetricCategory {
    /// Model inference metrics (token generation, embedding, etc.).
    Model,
    /// Memory operations (retrieval, storage, consolidation).
    Memory,
    /// Worker execution metrics (background tasks, scheduled jobs).
    Worker,
    /// Database operations (queries, transactions).
    Database,
    /// General system metrics (CPU, memory, disk I/O).
    #[default]
    System,
}

impl MetricCategory {
    /// Return the category label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Model => "Model",
            Self::Memory => "Memory",
            Self::Worker => "Worker",
            Self::Database => "Database",
            Self::System => "System",
        }
    }
}

/// A single metric record.
#[derive(Debug, Clone, PartialEq)]
pub struct MetricRecord {
    /// Unique identifier for this record.
    pub id: String,
    /// Category of the metric.
    pub category: MetricCategory,
    /// Measured value (in ms for time-based, raw for counts).
    pub value: f64,
    /// Timestamp when the measurement was taken.
    pub timestamp: i64,
    /// Optional metadata describing the measurement context.
    pub metadata: HashMap<String, String>,
}

impl MetricRecord {
    /// Create a new metric record.
    ///
    /// # Arguments
    /// * `category` — The category of the metric.
    /// * `value` — The measured value.
    /// * `metadata` — Optional contextual metadata.
    pub fn new(category: MetricCategory, value: f64, metadata: HashMap<String, String>) -> Self {
        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            category,
            value,
            timestamp,
            metadata,
        }
    }

    /// Create a new metric record with a specific timestamp.
    pub fn with_timestamp(
        category: MetricCategory,
        value: f64,
        metadata: HashMap<String, String>,
        timestamp: i64,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            category,
            value,
            timestamp,
            metadata,
        }
    }
}

/// Statistical summary of a set of metric values.
///
/// Includes count, min, max, average, and percentile values (p50, p95, p99).
#[derive(Debug, Clone, PartialEq)]
pub struct Statistics {
    /// Number of values.
    pub count: u64,
    /// Minimum value.
    pub min: f64,
    /// Maximum value.
    pub max: f64,
    /// Average (mean) value.
    pub avg: f64,
    /// 50th percentile (median).
    pub p50: f64,
    /// 95th percentile.
    pub p95: f64,
    /// 99th percentile.
    pub p99: f64,
}

impl Statistics {
    /// Compute statistics from a slice of values.
    ///
    /// Returns `None` if the input is empty.
    pub fn from_values(values: &[f64]) -> Option<Self> {
        if values.is_empty() {
            return None;
        }

        let count = values.len() as u64;
        let mut sorted = values.to_vec();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

        let min = sorted.first().copied().unwrap_or(0.0);
        let max = sorted.last().copied().unwrap_or(0.0);
        let sum: f64 = sorted.iter().sum();
        let avg = sum / count as f64;

        let p50 = percentile(&sorted, 50);
        let p95 = percentile(&sorted, 95);
        let p99 = percentile(&sorted, 99);

        Some(Self {
            count,
            min,
            max,
            avg,
            p50,
            p95,
            p99,
        })
    }

    /// Format statistics as a human-readable summary.
    pub fn summary(&self) -> String {
        format!(
            "count={}, min={:.2}, max={:.2}, avg={:.2}, p50={:.2}, p95={:.2}, p99={:.2}",
            self.count, self.min, self.max, self.avg, self.p50, self.p95, self.p99
        )
    }
}

/// Calculate the percentile value from a sorted slice.
///
/// Uses the nearest-rank method for percentile calculation.
fn percentile(sorted: &[f64], percentile: u64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if percentile == 0 {
        return sorted.first().copied().unwrap_or(0.0);
    }
    if percentile >= 100 {
        return sorted.last().copied().unwrap_or(0.0);
    }

    let rank = (percentile as f64 / 100.0) * (sorted.len() - 1) as f64;
    let lower = rank as usize;
    let upper = std::cmp::min(lower + 1, sorted.len() - 1);
    let fraction = rank - lower as f64;

    sorted[lower] + (sorted[upper] - sorted[lower]) * fraction
}

/// A snapshot of performance metrics captured at a point in time.
///
/// Stores aggregated statistics for each metric category.
#[derive(Debug, Clone, Default)]
pub struct ProfileSnapshot {
    /// Statistics for model metrics.
    pub model_stats: Option<Statistics>,
    /// Statistics for memory metrics.
    pub memory_stats: Option<Statistics>,
    /// Statistics for worker metrics.
    pub worker_stats: Option<Statistics>,
    /// Statistics for database metrics.
    pub database_stats: Option<Statistics>,
    /// Statistics for system metrics.
    pub system_stats: Option<Statistics>,
    /// Snapshot timestamp.
    pub timestamp: i64,
}

impl ProfileSnapshot {
    /// Create a new snapshot with the given timestamp.
    pub fn new(timestamp: i64) -> Self {
        Self {
            timestamp,
            ..Default::default()
        }
    }

    /// Generate a snapshot from a set of metric records.
    pub fn from_records(records: &[MetricRecord]) -> Self {
        let categories = [
            MetricCategory::Model,
            MetricCategory::Memory,
            MetricCategory::Worker,
            MetricCategory::Database,
            MetricCategory::System,
        ];

        let mut snapshot = Self {
            timestamp: SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0),
            ..Default::default()
        };

        for category in categories {
            let category_values: Vec<f64> = records
                .iter()
                .filter(|r| r.category == category)
                .map(|r| r.value)
                .collect();

            let stats = Statistics::from_values(&category_values);
            match category {
                MetricCategory::Model => snapshot.model_stats = stats,
                MetricCategory::Memory => snapshot.memory_stats = stats,
                MetricCategory::Worker => snapshot.worker_stats = stats,
                MetricCategory::Database => snapshot.database_stats = stats,
                MetricCategory::System => snapshot.system_stats = stats,
            }
        }

        snapshot
    }

    /// Get the statistics for a specific category.
    pub fn get_stats(&self, category: &MetricCategory) -> Option<&Statistics> {
        match category {
            MetricCategory::Model => self.model_stats.as_ref(),
            MetricCategory::Memory => self.memory_stats.as_ref(),
            MetricCategory::Worker => self.worker_stats.as_ref(),
            MetricCategory::Database => self.database_stats.as_ref(),
            MetricCategory::System => self.system_stats.as_ref(),
        }
    }

    /// Format the snapshot as a human-readable string.
    pub fn format(&self) -> String {
        let mut lines = Vec::new();
        lines.push(format!("Profile Snapshot (timestamp={})", self.timestamp));

        if let Some(s) = &self.model_stats {
            lines.push(format!("  Model: {}", s.summary()));
        }
        if let Some(s) = &self.memory_stats {
            lines.push(format!("  Memory: {}", s.summary()));
        }
        if let Some(s) = &self.worker_stats {
            lines.push(format!("  Worker: {}", s.summary()));
        }
        if let Some(s) = &self.database_stats {
            lines.push(format!("  Database: {}", s.summary()));
        }
        if let Some(s) = &self.system_stats {
            lines.push(format!("  System: {}", s.summary()));
        }

        lines.join("\n")
    }
}

/// Performance profiler that collects and reports metrics.
///
/// The profiler tracks metric records by category and provides
/// statistical analysis via snapshots and computed statistics.
#[derive(Debug, Clone)]
pub struct Profiler {
    /// All recorded metric records.
    records: Vec<MetricRecord>,
    /// Whether the profiler is currently active.
    active: bool,
    /// Number of measurements taken.
    measurement_count: u64,
}

impl Profiler {
    /// Create a new profiler.
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
            active: true,
            measurement_count: 0,
        }
    }

    /// Start a new measurement for the given category.
    ///
    /// Records the start timestamp. Call [`Profiler::end_measurement`]
    /// with the returned measurement ID to complete.
    ///
    /// # Arguments
    /// * `category` — The metric category.
    /// * `metadata` — Optional contextual metadata.
    pub fn start_measurement(
        &mut self,
        category: MetricCategory,
        metadata: HashMap<String, String>,
    ) -> Result<String, ProfilerError> {
        if !self.active {
            return Err(ProfilerError::ProfilerInactive);
        }

        let record = MetricRecord::new(category, 0.0, metadata);
        let record_id = record.id.clone();
        self.records.push(record);
        Ok(record_id)
    }

    /// End a measurement and record its value.
    ///
    /// # Arguments
    /// * `measurement_id` — The ID returned by [`Profiler::start_measurement`].
    /// * `value` — The measured value.
    pub fn end_measurement(
        &mut self,
        measurement_id: &str,
        value: f64,
    ) -> Result<&mut Self, ProfilerError> {
        if !self.active {
            return Err(ProfilerError::ProfilerInactive);
        }

        if let Some(record) = self.records.iter_mut().find(|r| r.id == measurement_id) {
            record.value = value;
            self.measurement_count += 1;
        }

        Ok(self)
    }

    /// Record a metric value directly.
    pub fn record_metric(
        &mut self,
        category: MetricCategory,
        value: f64,
        metadata: HashMap<String, String>,
    ) {
        let record = MetricRecord::new(category, value, metadata);
        self.records.push(record);
        self.measurement_count += 1;
    }

    /// Get a snapshot of current metrics.
    pub fn get_snapshot(&self) -> ProfileSnapshot {
        ProfileSnapshot::from_records(&self.records)
    }

    /// Get statistics for a specific category.
    pub fn get_statistics(&self, category: MetricCategory) -> Option<Statistics> {
        let values: Vec<f64> = self
            .records
            .iter()
            .filter(|r| r.category == category)
            .map(|r| r.value)
            .collect();
        Statistics::from_values(&values)
    }

    /// Get all recorded metrics.
    pub fn get_records(&self) -> &[MetricRecord] {
        &self.records
    }

    /// Get metrics filtered by category.
    pub fn get_records_by_category(&self, category: MetricCategory) -> Vec<&MetricRecord> {
        self.records
            .iter()
            .filter(|r| r.category == category)
            .collect()
    }

    /// Get the total number of measurements.
    pub fn measurement_count(&self) -> u64 {
        self.measurement_count
    }

    /// Reset the profiler, clearing all records.
    pub fn reset(&mut self) {
        self.records.clear();
        self.measurement_count = 0;
    }

    /// Enable or disable the profiler.
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    /// Check if the profiler is active.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Get a formatted summary of all category statistics.
    pub fn summary(&self) -> String {
        let categories = [
            MetricCategory::Model,
            MetricCategory::Memory,
            MetricCategory::Worker,
            MetricCategory::Database,
            MetricCategory::System,
        ];
        let mut lines = Vec::new();
        lines.push(format!(
            "Profiler Summary (measurements={})",
            self.measurement_count
        ));

        for category in categories {
            let category_label = category.label().to_string();
            let count = self.count_for_category(category);
            if let Some(stats) = self.get_statistics(category) {
                lines.push(format!(
                    "  {} [{}]: {}",
                    category_label,
                    count,
                    stats.summary()
                ));
            }
        }

        lines.join("\n")
    }

    /// Count records for a specific category.
    fn count_for_category(&self, category: MetricCategory) -> u64 {
        self.records
            .iter()
            .filter(|r| r.category == category)
            .count() as u64
    }
}

impl Default for Profiler {
    fn default() -> Self {
        Self::new()
    }
}

/// Errors that can occur during profiling operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfilerError {
    /// The profiler is not active.
    ProfilerInactive,
    /// The measurement ID was not found.
    MeasurementNotFound(String),
    /// Invalid measurement value.
    InvalidValue(String),
}

impl std::fmt::Display for ProfilerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ProfilerInactive => write!(f, "profiler is not active"),
            Self::MeasurementNotFound(id) => write!(f, "measurement {id} not found"),
            Self::InvalidValue(msg) => write!(f, "invalid value: {msg}"),
        }
    }
}

impl std::error::Error for ProfilerError {}
