//! Diagnostics — Per Architecture Appendix A (line 25525-25533).
//!
//! Provides health monitoring, performance metrics, and diagnostic reporting
//! for the RoBoT Brain system.
//!
//! # Module Structure
//!
//! - `health` — System health checks (CPU, memory, disk, network, process state)
//! - `metrics` — Metrics collection and aggregation
//! - `performance` — Performance profiling (latency percentiles, throughput)
//! - `reports` — Health/performance report generation (JSON output)
//! - `benchmark` — Benchmark infrastructure (baselines, comparison, regression)

pub mod benchmark;
pub mod health;
pub mod metrics;
pub mod performance;
pub mod reports;

pub use benchmark::{Benchmark, BenchmarkResult, RegressionPolicy};
pub use health::{HealthCheck, HealthReport, HealthStatus};
pub use metrics::{AggregatedMetric, MetricCollector, MetricKind, MetricValue};
pub use performance::{LatencyProfile, PerformanceAnalysis, ThroughputStats};
pub use reports::{DiagnosticReport, ReportFormat};
