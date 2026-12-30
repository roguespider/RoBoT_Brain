//! Performance Monitoring — Per Architecture Chapter 3X (AI Runtime).
//!
//! Tracks inference durations, queue wait times, and other performance
//! metrics using sliding windows for percentile computations.

use std::collections::HashMap;
use std::sync::Mutex;

use super::sliding_window::SlidingWindow;

/// Aggregated performance metrics for a model.
#[derive(Debug, Clone, Default)]
pub struct PerformanceMetrics {
    /// Tokens generated per second (average).
    pub tokens_per_second: f64,
    /// Average embedding generation duration in milliseconds.
    pub embedding_duration_ms: f64,
    /// Average transcription duration in milliseconds.
    pub transcription_duration_ms: f64,
    /// Average queue wait time in milliseconds.
    pub queue_wait_time_ms: f64,
}

/// Performance Monitor — collects and reports runtime metrics.
///
/// Uses sliding windows per metric per model to compute averages,
/// percentiles, and trend data.
pub struct PerformanceMonitor {
    /// Metric samples keyed by model ID and metric name.
    metrics: Mutex<HashMap<String, HashMap<String, SlidingWindow>>>,
    /// Sliding window capacity for each metric.
    window_size: usize,
}

impl PerformanceMonitor {
    /// Create a new performance monitor with the given window size.
    ///
    /// `window_size` controls how many samples each sliding window retains.
    /// Values less than 1 default to 1000.
    pub fn new(window_size: usize) -> Self {
        let effective_size = if window_size > 0 { window_size } else { 1000 };
        Self {
            metrics: Mutex::new(HashMap::new()),
            window_size: effective_size,
        }
    }

    /// Create a new sliding window or fall back to default size.
    fn make_window(&self) -> SlidingWindow {
        // window_size is always > 0, so this never fails
        let size = if self.window_size > 0 {
            self.window_size
        } else {
            1000
        };
        SlidingWindow::new(size).unwrap_or_else(|| {
            // Should never happen since size is always > 0
            SlidingWindow::new(10).unwrap_or_else(|| SlidingWindow::new(1).unwrap_or_default())
        })
    }

    /// Record an inference duration for a model.
    ///
    /// Tracks both the raw duration and computes tokens-per-second
    /// from the number of tokens generated.
    pub fn record_inference_duration(
        &self,
        model_id: &str,
        duration_ms: f64,
        tokens_generated: u64,
    ) {
        let mut metrics = self.metrics.lock().unwrap_or_else(|e| e.into_inner());

        // Get or create the model's metric buckets
        let model_metrics = metrics.entry(model_id.to_string()).or_default();

        // Record the duration
        let duration_window = model_metrics
            .entry("inference_duration_ms".to_string())
            .or_insert_with(|| self.make_window());
        duration_window.append(duration_ms);

        // Compute and record tokens per second
        if duration_ms > 0.0 && tokens_generated > 0 {
            let tps = (tokens_generated as f64 / duration_ms) * 1000.0;
            let tps_window = model_metrics
                .entry("tokens_per_second".to_string())
                .or_insert_with(|| self.make_window());
            tps_window.append(tps);
        }

        tracing::trace!(
            model = model_id,
            duration_ms = duration_ms,
            tokens = tokens_generated,
            "Inference duration recorded"
        );
    }

    /// Record an embedding generation duration.
    pub fn record_embedding_duration(&self, model_id: &str, duration_ms: f64) {
        let mut metrics = self.metrics.lock().unwrap_or_else(|e| e.into_inner());

        let model_metrics = metrics.entry(model_id.to_string()).or_default();

        let window = model_metrics
            .entry("embedding_duration_ms".to_string())
            .or_insert_with(|| self.make_window());
        window.append(duration_ms);
    }

    /// Record a transcription duration.
    pub fn record_transcription_duration(&self, model_id: &str, duration_ms: f64) {
        let mut metrics = self.metrics.lock().unwrap_or_else(|e| e.into_inner());

        let model_metrics = metrics.entry(model_id.to_string()).or_default();

        let window = model_metrics
            .entry("transcription_duration_ms".to_string())
            .or_insert_with(|| self.make_window());
        window.append(duration_ms);
    }

    /// Record a queue wait time.
    pub fn record_queue_wait(&self, queue_wait_ms: f64) {
        let mut metrics = self.metrics.lock().unwrap_or_else(|e| e.into_inner());

        let global_metrics = metrics.entry("__global__".to_string()).or_default();

        let window = global_metrics
            .entry("queue_wait_time_ms".to_string())
            .or_insert_with(|| self.make_window());
        window.append(queue_wait_ms);
    }

    /// Get aggregated performance metrics for a model.
    ///
    /// Computes averages from the sliding windows for each tracked metric.
    pub fn get_metrics(&self, model_id: &str) -> PerformanceMetrics {
        let metrics = self.metrics.lock().unwrap_or_else(|e| e.into_inner());

        let model_metrics = match metrics.get(model_id) {
            Some(m) => m,
            None => return PerformanceMetrics::default(),
        };

        let tps = model_metrics
            .get("tokens_per_second")
            .map(|w| w.average())
            .unwrap_or(0.0);

        let embedding = model_metrics
            .get("embedding_duration_ms")
            .map(|w| w.average())
            .unwrap_or(0.0);

        let transcription = model_metrics
            .get("transcription_duration_ms")
            .map(|w| w.average())
            .unwrap_or(0.0);

        PerformanceMetrics {
            tokens_per_second: tps,
            embedding_duration_ms: embedding,
            transcription_duration_ms: transcription,
            queue_wait_time_ms: 0.0,
        }
    }

    /// Get queue wait time metrics (global).
    pub fn get_queue_wait_metrics(&self) -> PerformanceMetrics {
        let metrics = self.metrics.lock().unwrap_or_else(|e| e.into_inner());

        let global_metrics = match metrics.get("__global__") {
            Some(m) => m,
            None => return PerformanceMetrics::default(),
        };

        let queue_wait = global_metrics
            .get("queue_wait_time_ms")
            .map(|w| w.average())
            .unwrap_or(0.0);

        PerformanceMetrics {
            tokens_per_second: 0.0,
            embedding_duration_ms: 0.0,
            transcription_duration_ms: 0.0,
            queue_wait_time_ms: queue_wait,
        }
    }

    /// Get percentile values for a specific metric across all models.
    ///
    /// Returns a tuple of (p50, p95, p99) values.
    /// Returns (0.0, 0.0, 0.0) if no data is available.
    pub fn get_percentiles(
        &self,
        metric_name: &str,
        p50: f64,
        p95: f64,
        p99: f64,
    ) -> (f64, f64, f64) {
        let metrics = self.metrics.lock().unwrap_or_else(|e| e.into_inner());

        // Collect all samples for this metric across all models
        let mut all_values: Vec<f64> = Vec::new();
        for model_metrics in metrics.values() {
            if let Some(window) = model_metrics.get(metric_name) {
                for v in window.iter() {
                    all_values.push(v);
                }
            }
        }

        if all_values.is_empty() {
            return (0.0, 0.0, 0.0);
        }

        all_values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

        let rank = |p: f64| -> f64 {
            if all_values.is_empty() {
                return 0.0;
            }
            let idx = (p / 100.0) * (all_values.len() as f64 - 1.0);
            let lower = idx as usize;
            let upper = (lower + 1).min(all_values.len() - 1);
            let fraction = idx - lower as f64;
            all_values[lower] + fraction * (all_values[upper] - all_values[lower])
        };

        (rank(p50), rank(p95), rank(p99))
    }

    /// Get the number of models being tracked.
    pub fn tracked_models(&self) -> usize {
        self.metrics.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Clear all performance data.
    pub fn clear(&self) {
        let mut metrics = self.metrics.lock().unwrap_or_else(|e| e.into_inner());
        metrics.clear();
    }
}

impl Default for PerformanceMonitor {
    fn default() -> Self {
        Self::new(1000)
    }
}
