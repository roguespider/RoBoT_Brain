//! Benchmark infrastructure — Per Architecture Appendix A (diagnostics/benchmark.rs).
//!
//! Provides benchmark infrastructure for baseline metrics, comparison,
//! and regression detection.

use std::collections::HashMap;
use std::time::Instant;

use chrono::Utc;
use serde::Serialize;

/// Policy for detecting regressions in benchmark results.
#[derive(Debug, Clone, PartialEq)]
pub enum RegressionPolicy {
    /// Strict: any performance decrease is a regression.
    Strict,
    /// Moderate: only flag if performance decreases by more than threshold.
    Moderate {
        /// Minimum percentage decrease to flag as regression (0.0-1.0).
        threshold: f64,
    },
    /// Relaxed: only flag major regressions.
    Relaxed {
        /// Minimum percentage decrease to flag as regression (0.0-1.0).
        threshold: f64,
    },
}

impl Default for RegressionPolicy {
    fn default() -> Self {
        RegressionPolicy::Moderate { threshold: 0.10 }
    }
}

impl RegressionPolicy {
    /// Returns the threshold for this policy.
    pub fn threshold(&self) -> f64 {
        match self {
            RegressionPolicy::Strict => 0.0,
            RegressionPolicy::Moderate { threshold } => *threshold,
            RegressionPolicy::Relaxed { threshold } => *threshold,
        }
    }
}

/// A single benchmark result.
#[derive(Debug, Clone, Serialize)]
pub struct BenchmarkResult {
    /// Benchmark name.
    pub name: String,
    /// Measured value (e.g., latency in ms, throughput in ops/sec).
    pub value: f64,
    /// Unit of measurement.
    pub unit: String,
    /// Whether the value is better (lower is better for latency, higher for throughput).
    pub lower_is_better: bool,
    /// Benchmark timestamp.
    pub timestamp: i64,
}

impl BenchmarkResult {
    /// Create a new benchmark result.
    pub fn new(name: &str, value: f64, unit: &str, lower_is_better: bool) -> Self {
        Self {
            name: name.to_string(),
            value,
            unit: unit.to_string(),
            lower_is_better,
            timestamp: Utc::now().timestamp(),
        }
    }

    /// Create a latency benchmark result.
    pub fn latency(name: &str, value_ms: f64) -> Self {
        Self::new(name, value_ms, "ms", true)
    }

    /// Create a throughput benchmark result.
    pub fn throughput(name: &str, ops_per_sec: f64) -> Self {
        Self::new(name, ops_per_sec, "ops/sec", false)
    }
}

/// Baseline metrics for a named benchmark.
#[derive(Debug, Clone, Serialize)]
pub struct BaselineMetrics {
    /// Benchmark name.
    pub name: String,
    /// Baseline mean value.
    pub mean: f64,
    /// Baseline standard deviation.
    pub stddev: f64,
    /// Baseline sample count.
    pub sample_count: usize,
    /// Baseline recorded timestamp.
    pub timestamp: i64,
    /// Whether lower values indicate better performance.
    pub lower_is_better: bool,
}

impl BaselineMetrics {
    /// Create a new baseline metrics entry.
    pub fn new(
        name: &str,
        mean: f64,
        stddev: f64,
        sample_count: usize,
        lower_is_better: bool,
    ) -> Self {
        Self {
            name: name.to_string(),
            mean,
            stddev,
            sample_count,
            timestamp: Utc::now().timestamp(),
            lower_is_better,
        }
    }

    /// Compute z-score for a new measurement against this baseline.
    pub fn z_score(&self, value: f64) -> f64 {
        if self.stddev == 0.0 {
            return 0.0;
        }
        (value - self.mean) / self.stddev
    }

    /// Check if a new value is a regression against this baseline.
    pub fn is_regression(&self, new_value: f64, policy: &RegressionPolicy) -> bool {
        let threshold = policy.threshold();

        if self.lower_is_better {
            // Lower is better (e.g., latency): regression if new value is significantly higher
            if self.mean == 0.0 {
                return false;
            }
            let degradation = (new_value - self.mean) / self.mean;
            degradation > threshold
        } else {
            // Higher is better (e.g., throughput): regression if new value is significantly lower
            if self.mean == 0.0 {
                return false;
            }
            let decline = (self.mean - new_value) / self.mean;
            decline > threshold
        }
    }
}

/// Benchmark comparison result between current and baseline.
#[derive(Debug, Clone, Serialize)]
pub struct BenchmarkComparison {
    /// Benchmark name.
    pub name: String,
    /// Current measured value.
    pub current_value: f64,
    /// Baseline mean value.
    pub baseline_value: f64,
    /// Percentage change (positive = worse for lower-is-better metrics).
    pub percent_change: f64,
    /// Z-score relative to baseline.
    pub z_score: f64,
    /// Whether this is a regression.
    pub is_regression: bool,
    /// The regression policy used.
    pub policy: String,
    /// Unit of measurement.
    pub unit: String,
}

impl BenchmarkComparison {
    /// Create a comparison result.
    pub fn new(
        name: &str,
        current_value: f64,
        baseline: &BaselineMetrics,
        policy: &RegressionPolicy,
        unit: &str,
        lower_is_better: bool,
    ) -> Self {
        let baseline_value = baseline.mean;
        let z_score = baseline.z_score(current_value);

        let percent_change = if baseline_value != 0.0 {
            ((current_value - baseline_value) / baseline_value) * 100.0
        } else {
            0.0
        };

        let is_regression = if lower_is_better {
            baseline.mean != 0.0 && current_value > baseline.mean * (1.0 + policy.threshold())
        } else {
            baseline.mean != 0.0 && current_value < baseline.mean * (1.0 - policy.threshold())
        };

        Self {
            name: name.to_string(),
            current_value,
            baseline_value,
            percent_change,
            z_score,
            is_regression,
            policy: format!("{:?}", policy),
            unit: unit.to_string(),
        }
    }
}

/// Benchmark manager for storing baselines and running comparisons.
pub struct Benchmark {
    /// Baseline metrics by name.
    baselines: HashMap<String, BaselineMetrics>,
    /// Regression policy.
    policy: RegressionPolicy,
    /// Unit labels by benchmark name.
    units: HashMap<String, String>,
    /// Whether lower values indicate better performance.
    lower_is_better: HashMap<String, bool>,
}

impl Default for Benchmark {
    fn default() -> Self {
        Self::new()
    }
}

impl Benchmark {
    /// Create a new benchmark manager.
    pub fn new() -> Self {
        Self {
            baselines: HashMap::new(),
            policy: RegressionPolicy::default(),
            units: HashMap::new(),
            lower_is_better: HashMap::new(),
        }
    }

    /// Set the regression policy.
    pub fn set_policy(&mut self, policy: RegressionPolicy) {
        self.policy = policy;
    }

    /// Get the current regression policy.
    pub fn policy(&self) -> &RegressionPolicy {
        &self.policy
    }

    /// Register a baseline from measured samples.
    pub fn register_baseline(
        &mut self,
        name: &str,
        samples: &[f64],
        unit: &str,
        lower_is_better: bool,
    ) {
        if samples.is_empty() {
            return;
        }

        let mean = samples.iter().sum::<f64>() / samples.len() as f64;

        let variance = samples
            .iter()
            .map(|s| {
                let diff = s - mean;
                diff * diff
            })
            .sum::<f64>()
            / samples.len() as f64;
        let stddev = variance.sqrt();

        self.baselines.insert(
            name.to_string(),
            BaselineMetrics::new(name, mean, stddev, samples.len(), lower_is_better),
        );
        self.units.insert(name.to_string(), unit.to_string());
        self.lower_is_better
            .insert(name.to_string(), lower_is_better);
    }

    /// Register a baseline directly with mean and stddev.
    pub fn register_baseline_from_stats(
        &mut self,
        name: &str,
        mean: f64,
        stddev: f64,
        unit: &str,
        lower_is_better: bool,
    ) {
        self.baselines.insert(
            name.to_string(),
            BaselineMetrics::new(name, mean, stddev, 0, lower_is_better),
        );
        self.units.insert(name.to_string(), unit.to_string());
        self.lower_is_better
            .insert(name.to_string(), lower_is_better);
    }

    /// Measure and benchmark an operation.
    pub fn measure<F>(&mut self, name: &str, f: F) -> BenchmarkResult
    where
        F: FnOnce(),
    {
        let start = Instant::now();
        f();
        let elapsed = start.elapsed();

        let value_ms = elapsed.as_secs_f64() * 1000.0;
        let lower_is_better = self.lower_is_better.get(name).copied().unwrap_or(true);

        BenchmarkResult::new(name, value_ms, "ms", lower_is_better)
    }

    /// Compare a new measurement against the stored baseline.
    pub fn compare(&self, name: &str, new_value: f64) -> Option<BenchmarkComparison> {
        if let Some(baseline) = self.baselines.get(name) {
            let unit = self.units.get(name).map(|s| s.as_str()).unwrap_or("ms");
            let lower_is_better = self.lower_is_better.get(name).copied().unwrap_or(true);

            Some(BenchmarkComparison::new(
                name,
                new_value,
                baseline,
                &self.policy,
                unit,
                lower_is_better,
            ))
        } else {
            None
        }
    }

    /// Compare multiple results at once.
    pub fn compare_batch(&self, results: &[BenchmarkResult]) -> Vec<BenchmarkComparison> {
        let mut comparisons = Vec::new();

        for result in results {
            if let Some(comparison) = self.compare(&result.name, result.value) {
                comparisons.push(comparison);
            }
        }

        comparisons
    }

    /// Check if any comparison is a regression.
    pub fn has_regression(&self, results: &[BenchmarkResult]) -> bool {
        self.compare_batch(results).iter().any(|c| c.is_regression)
    }

    /// Get all registered baselines.
    pub fn baselines(&self) -> &HashMap<String, BaselineMetrics> {
        &self.baselines
    }

    /// Get a specific baseline by name.
    pub fn get_baseline(&self, name: &str) -> Option<&BaselineMetrics> {
        self.baselines.get(name)
    }

    /// Remove a baseline by name.
    pub fn remove_baseline(&mut self, name: &str) {
        self.baselines.remove(name);
        self.units.remove(name);
        self.lower_is_better.remove(name);
    }

    /// Clear all baselines.
    pub fn clear_baselines(&mut self) {
        self.baselines.clear();
        self.units.clear();
        self.lower_is_better.clear();
    }

    /// Run a benchmark and return the result.
    pub fn run<F>(&mut self, name: &str, unit: &str, lower_is_better: bool, f: F) -> BenchmarkResult
    where
        F: FnOnce(),
    {
        let start = Instant::now();
        f();
        let elapsed = start.elapsed();

        self.units.insert(name.to_string(), unit.to_string());
        self.lower_is_better
            .insert(name.to_string(), lower_is_better);

        let value_ms = elapsed.as_secs_f64() * 1000.0;

        BenchmarkResult::new(name, value_ms, unit, lower_is_better)
    }
}
