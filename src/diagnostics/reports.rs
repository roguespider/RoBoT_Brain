//! Report generation — Per Architecture Appendix A (diagnostics/reports.rs).
//!
//! Generates JSON-formatted health and performance reports with summary statistics.

use chrono::Utc;
use serde::Serialize;

use crate::diagnostics::health::HealthReport;
use crate::diagnostics::metrics::{AggregatedMetric, MetricCollector};
use crate::diagnostics::performance::{LatencyProfile, PerformanceAnalysis, ThroughputStats};

/// Format for diagnostic reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportFormat {
    /// JSON format (machine-readable).
    Json,
    /// Plain text format (human-readable).
    Text,
}

impl ReportFormat {
    /// Returns the file extension for this format.
    pub fn extension(&self) -> &str {
        match self {
            ReportFormat::Json => "json",
            ReportFormat::Text => "txt",
        }
    }
}

/// Top-level diagnostic report containing all subsystem data.
#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticReport {
    /// Report generation timestamp.
    pub timestamp: i64,
    /// System uptime in seconds.
    pub uptime_seconds: u64,
    /// Health subsystem data.
    pub health: Option<HealthReportData>,
    /// Performance subsystem data.
    pub performance: Option<PerformanceReportData>,
    /// Metrics subsystem data.
    pub metrics: Option<MetricsReportData>,
    /// Overall system status summary.
    pub status: ReportStatus,
}

impl DiagnosticReport {
    /// Create a new diagnostic report.
    pub fn new(
        uptime_seconds: u64,
        health: Option<HealthReportData>,
        performance: Option<PerformanceReportData>,
        metrics: Option<MetricsReportData>,
    ) -> Self {
        let status = derive_report_status(&health);

        Self {
            timestamp: Utc::now().timestamp(),
            uptime_seconds,
            health,
            performance,
            metrics,
            status,
        }
    }

    /// Serialize the report to JSON.
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }

    /// Serialize the report to compact JSON.
    pub fn to_json_compact(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }

    /// Convert the report to a human-readable text summary.
    pub fn to_text(&self) -> String {
        let mut lines = Vec::new();

        lines.push("=== Diagnostics Report ===".to_string());
        lines.push(format!("Timestamp: {}", self.timestamp));
        lines.push(format!("Uptime: {} seconds", self.uptime_seconds));
        lines.push(format!("Status: {}", self.status.label()));
        lines.push(String::new());

        if let Some(ref health) = self.health {
            lines.push("--- Health ---".to_string());
            lines.push(format!("Overall: {}", health.overall_status));

            for check in &health.checks {
                lines.push(format!(
                    "  [{}] {} - {}",
                    check.status,
                    check.check_name,
                    truncate_string(&check.details, 80)
                ));
            }
            lines.push(String::new());
        }

        if let Some(ref perf) = self.performance {
            lines.push("--- Performance ---".to_string());

            if let Some(ref latency) = perf.latency_profile {
                lines.push(format!("  Latency: {}", latency.summary()));
            }

            if let Some(ref throughput) = perf.throughput_stats {
                lines.push(format!("  Throughput: {}", throughput.summary()));
            }
            lines.push(String::new());
        }

        if let Some(ref m) = self.metrics {
            lines.push("--- Metrics ---".to_string());

            for agg in &m.aggregated {
                lines.push(format!("  {}", agg.summary()));
            }

            lines.push(format!(
                "  Overall error rate: {:.2}%",
                m.overall_error_rate * 100.0
            ));
            lines.push(String::new());
        }

        lines.push("=== End Report ===".to_string());

        lines.join("\n")
    }

    /// Format the report in the specified format.
    pub fn to_string(&self, format: &ReportFormat) -> Result<String, String> {
        match format {
            ReportFormat::Json => self.to_json(),
            ReportFormat::Text => Ok(self.to_text()),
        }
    }
}

/// Health report data embedded in a DiagnosticReport.
#[derive(Debug, Clone, Serialize)]
pub struct HealthReportData {
    /// Overall health status.
    pub overall_status: String,
    /// Individual check results.
    pub checks: Vec<CheckReportData>,
    /// When the health report was generated.
    pub timestamp: i64,
}

impl From<HealthReport> for HealthReportData {
    fn from(report: HealthReport) -> Self {
        let checks: Vec<CheckReportData> = report
            .checks
            .into_iter()
            .map(|c| CheckReportData {
                check_name: c.check.name().to_string(),
                status: c.status.label().to_string(),
                details: c.details,
                timestamp: c.timestamp,
            })
            .collect();

        Self {
            overall_status: report.overall_status.label().to_string(),
            checks,
            timestamp: report.timestamp,
        }
    }
}

/// Individual check report data.
#[derive(Debug, Clone, Serialize)]
pub struct CheckReportData {
    /// Name of the health check.
    pub check_name: String,
    /// Status of the check.
    pub status: String,
    /// Detail string.
    pub details: String,
    /// When the check was performed.
    pub timestamp: i64,
}

/// Performance report data embedded in a DiagnosticReport.
#[derive(Debug, Clone, Serialize)]
pub struct PerformanceReportData {
    /// Latency profile (if available).
    pub latency_profile: Option<LatencyProfile>,
    /// Throughput statistics (if available).
    pub throughput_stats: Option<ThroughputStats>,
    /// Analysis summary.
    pub analysis_summary: String,
    /// When the performance report was generated.
    pub timestamp: i64,
}

/// Metrics report data embedded in a DiagnosticReport.
#[derive(Debug, Clone, Serialize)]
pub struct MetricsReportData {
    /// Aggregated metrics.
    pub aggregated: Vec<AggregatedMetric>,
    /// Overall error rate.
    pub overall_error_rate: f64,
    /// When the metrics report was generated.
    pub timestamp: i64,
}

/// Overall report status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum ReportStatus {
    /// All subsystems healthy.
    Healthy,
    /// Some subsystems degraded.
    Degraded,
    /// Critical subsystem failure.
    Unhealthy,
    /// Unable to collect diagnostics.
    Unknown,
}

impl ReportStatus {
    /// Returns a human-readable label.
    pub fn label(&self) -> &str {
        match self {
            ReportStatus::Healthy => "healthy",
            ReportStatus::Degraded => "degraded",
            ReportStatus::Unhealthy => "unhealthy",
            ReportStatus::Unknown => "unknown",
        }
    }
}

fn derive_report_status(health: &Option<HealthReportData>) -> ReportStatus {
    match health {
        Some(hr) => match hr.overall_status.as_str() {
            "healthy" => ReportStatus::Healthy,
            "degraded" => ReportStatus::Degraded,
            "unhealthy" | "offline" => ReportStatus::Unhealthy,
            _ => ReportStatus::Unknown,
        },
        None => ReportStatus::Unknown,
    }
}

/// Generate a complete diagnostic report from live data.
pub fn generate_report(
    uptime_seconds: u64,
    health_report: Option<&HealthReport>,
    performance_analysis: Option<&PerformanceAnalysis>,
    metrics_collector: Option<&MetricCollector>,
) -> DiagnosticReport {
    let health_data = health_report.map(|r| {
        HealthReportData::from(HealthReport {
            overall_status: r.overall_status.clone(),
            checks: r.checks.clone(),
            timestamp: r.timestamp,
        })
    });

    let performance_data = performance_analysis.map(|pa| PerformanceReportData {
        latency_profile: pa.latency.clone(),
        throughput_stats: pa.throughput.clone(),
        analysis_summary: pa.summary(),
        timestamp: pa.timestamp,
    });

    let metrics_data = metrics_collector.map(|mc| MetricsReportData {
        aggregated: mc.all_aggregated(),
        overall_error_rate: mc.overall_error_rate(),
        timestamp: Utc::now().timestamp(),
    });

    DiagnosticReport::new(uptime_seconds, health_data, performance_data, metrics_data)
}

/// Truncate a string to the specified maximum length, adding "..." if truncated.
fn truncate_string(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}...", &s[..max_len - 3])
    }
}

/// Write a report to a file path.
pub fn write_report(
    report: &DiagnosticReport,
    format: &ReportFormat,
    path: &str,
) -> Result<(), String> {
    let content = report.to_string(format)?;

    std::fs::write(path, content)
        .map_err(|e| format!("Failed to write report to '{}': {}", path, e))
}
