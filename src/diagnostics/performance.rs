//! Performance profiling — Per Architecture Appendix A (diagnostics/performance.rs).
//!
//! Provides performance profiling with latency percentiles, throughput analysis,
//! and detailed performance metrics.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::Serialize;

/// Latency percentiles for a performance profile.
#[derive(Debug, Clone, Serialize)]
pub struct LatencyProfile {
    /// Number of samples.
    pub sample_count: usize,
    /// Minimum latency in milliseconds.
    pub min_ms: f64,
    /// Maximum latency in milliseconds.
    pub max_ms: f64,
    /// Mean latency in milliseconds.
    pub mean_ms: f64,
    /// 50th percentile (median) in milliseconds.
    pub p50_ms: f64,
    /// 90th percentile in milliseconds.
    pub p90_ms: f64,
    /// 95th percentile in milliseconds.
    pub p95_ms: f64,
    /// 99th percentile in milliseconds.
    pub p99_ms: f64,
    /// Standard deviation in milliseconds.
    pub stddev_ms: f64,
    /// When the profile was computed.
    pub timestamp: i64,
}

impl LatencyProfile {
    /// Compute latency profile from a slice of durations.
    pub fn from_durations(durations: &[Duration]) -> Option<Self> {
        if durations.is_empty() {
            return None;
        }

        let mut sorted_ms: Vec<f64> = durations.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
        sorted_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

        let count = sorted_ms.len();
        let min_ms = sorted_ms.first().copied().unwrap_or(0.0);
        let max_ms = sorted_ms.last().copied().unwrap_or(0.0);

        let sum: f64 = sorted_ms.iter().sum();
        let mean_ms = sum / count as f64;

        let p50_ms = percentile_at(&sorted_ms, 50);
        let p90_ms = percentile_at(&sorted_ms, 90);
        let p95_ms = percentile_at(&sorted_ms, 95);
        let p99_ms = percentile_at(&sorted_ms, 99);

        let variance = sorted_ms
            .iter()
            .map(|v| {
                let diff = v - mean_ms;
                diff * diff
            })
            .sum::<f64>()
            / count as f64;
        let stddev_ms = variance.sqrt();

        Some(LatencyProfile {
            sample_count: count,
            min_ms,
            max_ms,
            mean_ms,
            p50_ms,
            p90_ms,
            p95_ms,
            p99_ms,
            stddev_ms,
            timestamp: Utc::now().timestamp(),
        })
    }

    /// Returns a human-readable summary.
    pub fn summary(&self) -> String {
        format!(
            "LatencyProfile(n={}, min={:.1}ms, p50={:.1}ms, p95={:.1}ms, p99={:.1}ms, max={:.1}ms)",
            self.sample_count, self.min_ms, self.p50_ms, self.p95_ms, self.p99_ms, self.max_ms
        )
    }
}

/// Throughput statistics for a time window.
#[derive(Debug, Clone, Serialize)]
pub struct ThroughputStats {
    /// Number of operations completed.
    pub operations: u64,
    /// Total wall-clock duration of the window.
    pub window_seconds: f64,
    /// Operations per second.
    pub ops_per_sec: f64,
    /// Bytes processed (optional).
    pub bytes_processed: u64,
    /// Bytes per second (computed from bytes_processed).
    pub bytes_per_sec: f64,
}

impl ThroughputStats {
    /// Create throughput stats from operation count and window.
    pub fn from_window(operations: u64, window_seconds: f64, bytes_processed: u64) -> Self {
        let ops_per_sec = if window_seconds > 0.0 {
            operations as f64 / window_seconds
        } else {
            0.0
        };
        let bytes_per_sec = if window_seconds > 0.0 {
            bytes_processed as f64 / window_seconds
        } else {
            0.0
        };

        Self {
            operations,
            window_seconds,
            ops_per_sec,
            bytes_processed,
            bytes_per_sec,
        }
    }

    /// Returns a human-readable summary.
    pub fn summary(&self) -> String {
        format!(
            "Throughput({} ops, {:.1} ops/s, {:.0} bytes/s)",
            self.operations, self.ops_per_sec, self.bytes_per_sec
        )
    }
}

/// Complete performance analysis combining latency and throughput.
#[derive(Debug, Clone)]
pub struct PerformanceAnalysis {
    /// Latency profile for the analysis window.
    pub latency: Option<LatencyProfile>,
    /// Throughput statistics.
    pub throughput: Option<ThroughputStats>,
    /// Additional metrics (error rate, resource utilization, etc.).
    pub additional_metrics: BTreeMap<String, f64>,
    /// When the analysis was computed.
    pub timestamp: i64,
}

impl PerformanceAnalysis {
    /// Create a new performance analysis.
    pub fn new(
        latency: Option<LatencyProfile>,
        throughput: Option<ThroughputStats>,
        additional_metrics: BTreeMap<String, f64>,
    ) -> Self {
        Self {
            latency,
            throughput,
            additional_metrics,
            timestamp: Utc::now().timestamp(),
        }
    }

    /// Returns a human-readable summary.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();

        if let Some(ref latency) = self.latency {
            parts.push(latency.summary());
        }

        if let Some(ref throughput) = self.throughput {
            parts.push(throughput.summary());
        }

        parts.join(" | ")
    }
}

/// Performance profiler that tracks durations for named operations.
pub struct PerformanceProfiler {
    /// Recorded durations per operation name.
    timings: BTreeMap<String, Vec<Duration>>,
    /// Start times for active operations.
    active: BTreeMap<String, Instant>,
    /// Operation completion counts.
    completion_counts: BTreeMap<String, u64>,
    /// Bytes processed per operation.
    bytes_processed: BTreeMap<String, u64>,
}

impl Default for PerformanceProfiler {
    fn default() -> Self {
        Self::new()
    }
}

impl PerformanceProfiler {
    /// Create a new empty profiler.
    pub fn new() -> Self {
        Self {
            timings: BTreeMap::new(),
            active: BTreeMap::new(),
            completion_counts: BTreeMap::new(),
            bytes_processed: BTreeMap::new(),
        }
    }

    /// Start timing an operation.
    pub fn start(&mut self, operation_name: &str) {
        self.active
            .insert(operation_name.to_string(), Instant::now());
    }

    /// End timing an operation and record the duration.
    pub fn stop(&mut self, operation_name: &str) -> Option<Duration> {
        if let Some(start) = self.active.remove(operation_name) {
            let elapsed = start.elapsed();
            self.timings
                .entry(operation_name.to_string())
                .or_default()
                .push(elapsed);
            self.completion_counts
                .entry(operation_name.to_string())
                .and_modify(|c| *c += 1)
                .or_insert(1);
            Some(elapsed)
        } else {
            None
        }
    }

    /// Record bytes processed for an operation.
    pub fn record_bytes(&mut self, operation_name: &str, bytes: u64) {
        self.bytes_processed
            .entry(operation_name.to_string())
            .and_modify(|b| *b += bytes)
            .or_insert(bytes);
    }

    /// Get the latency profile for an operation.
    pub fn latency_profile(&self, operation_name: &str) -> Option<LatencyProfile> {
        if let Some(durations) = self.timings.get(operation_name) {
            LatencyProfile::from_durations(durations)
        } else {
            None
        }
    }

    /// Get all latency profiles.
    pub fn all_latency_profiles(&self) -> Vec<(String, LatencyProfile)> {
        let mut profiles = Vec::new();
        for (name, durations) in &self.timings {
            if let Some(profile) = LatencyProfile::from_durations(durations) {
                profiles.push((name.clone(), profile));
            }
        }
        profiles.sort_by(|a, b| {
            a.1.mean_ms
                .partial_cmp(&b.1.mean_ms)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        profiles
    }

    /// Get throughput stats for an operation over a window.
    pub fn throughput(&self, operation_name: &str, window_seconds: f64) -> ThroughputStats {
        let operations = self
            .completion_counts
            .get(operation_name)
            .copied()
            .unwrap_or(0);
        let bytes = self
            .bytes_processed
            .get(operation_name)
            .copied()
            .unwrap_or(0);
        ThroughputStats::from_window(operations, window_seconds, bytes)
    }

    /// Get a performance analysis for all tracked operations.
    pub fn full_analysis(&self, window_seconds: f64) -> PerformanceAnalysis {
        let all_durations: Vec<Duration> = self.timings.values().flatten().cloned().collect();
        let sample_count = all_durations.len();

        let overall_profile = if sample_count > 0 {
            LatencyProfile::from_durations(&all_durations)
        } else {
            None
        };

        let throughput = {
            let total_bytes: u64 = self.bytes_processed.values().sum();
            let total_ops: u64 = self.completion_counts.values().sum();
            Some(ThroughputStats::from_window(
                total_ops,
                window_seconds,
                total_bytes,
            ))
        };

        let additional = BTreeMap::new();

        PerformanceAnalysis::new(overall_profile, throughput, additional)
    }

    /// Clear all recorded data.
    pub fn clear(&mut self) {
        self.timings.clear();
        self.active.clear();
        self.completion_counts.clear();
        self.bytes_processed.clear();
    }
}

/// Compute the Nth percentile from a sorted slice of f64 values.
fn percentile_at(sorted: &[f64], percentile: u32) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }

    if percentile == 0 {
        return sorted.first().copied().unwrap_or(0.0);
    }
    if percentile >= 100 {
        return sorted.last().copied().unwrap_or(0.0);
    }

    let index = (percentile as f64 / 100.0) * (sorted.len() - 1) as f64;
    let lower = index.floor() as usize;
    let upper = (index + 1.0).floor() as usize;

    if upper >= sorted.len() {
        return sorted[lower.min(sorted.len() - 1)];
    }

    let fraction = index - lower as f64;
    sorted[lower] + fraction * (sorted[upper] - sorted[lower])
}
