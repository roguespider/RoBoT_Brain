//! Sliding Window — fixed-size circular buffer for time-series metrics.
//!
//! Stores the last N samples in a circular buffer, supporting append,
//! average, min, max, and percentile queries.

use std::collections::VecDeque;

/// A fixed-size sliding window for time-series metrics.
///
/// Implements a circular buffer: when full, oldest values are overwritten.
#[derive(Debug, Clone)]
pub struct SlidingWindow {
    data: VecDeque<f64>,
    capacity: usize,
}

impl Default for SlidingWindow {
    fn default() -> Self {
        Self {
            data: VecDeque::new(),
            capacity: 100,
        }
    }
}

impl SlidingWindow {
    /// Create a new sliding window with the given capacity.
    ///
    /// Returns `None` if capacity is zero.
    pub fn new(capacity: usize) -> Option<Self> {
        if capacity == 0 {
            return None;
        }
        Some(Self {
            data: VecDeque::with_capacity(capacity),
            capacity,
        })
    }

    /// Append a value to the window.
    ///
    /// If the window is full, the oldest value is evicted.
    pub fn append(&mut self, value: f64) {
        if self.data.len() >= self.capacity {
            self.data.pop_front();
        }
        self.data.push_back(value);
    }

    /// Return the number of samples currently in the window.
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// Return true if the window contains no samples.
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// Return the average of all samples, or `0.0` if empty.
    pub fn average(&self) -> f64 {
        if self.data.is_empty() {
            return 0.0;
        }
        let sum: f64 = self.data.iter().sum();
        sum / self.data.len() as f64
    }

    /// Return the minimum sample, or `0.0` if empty.
    pub fn min(&self) -> f64 {
        self.data
            .iter()
            .cloned()
            .fold(f64::INFINITY, f64::min)
            .max(0.0)
    }

    /// Return the maximum sample, or `0.0` if empty.
    pub fn max(&self) -> f64 {
        self.data.iter().cloned().fold(f64::NEG_INFINITY, f64::max)
    }

    /// Return the sum of all samples, or `0.0` if empty.
    pub fn sum(&self) -> f64 {
        self.data.iter().sum()
    }

    /// Return a clone of all samples in the window.
    pub fn iter(&self) -> Vec<f64> {
        self.data.iter().cloned().collect()
    }

    /// Compute a percentile value from the current samples.
    ///
    /// `p` must be between 0.0 and 100.0.
    /// Returns `0.0` if the window is empty.
    ///
    /// Uses nearest-rank interpolation.
    pub fn percentile(&self, p: f64) -> f64 {
        if self.data.is_empty() {
            return self
                .data
                .iter()
                .cloned()
                .fold(f64::INFINITY, f64::min)
                .max(0.0);
        }
        if p <= 0.0 {
            return self
                .data
                .iter()
                .cloned()
                .fold(f64::INFINITY, f64::min)
                .max(0.0);
        }
        if p >= 100.0 {
            return self.data.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        }
        let mut sorted: Vec<f64> = self.data.iter().cloned().collect();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let rank = (p / 100.0) * (sorted.len() as f64 - 1.0);
        let lower = rank as usize;
        let upper = (lower + 1).min(sorted.len() - 1);
        let fraction = rank - lower as f64;
        sorted[lower] + fraction * (sorted[upper] - sorted[lower])
    }
}
