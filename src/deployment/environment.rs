//! Environment detection (Architecture Chapter 31 - Deployment Architecture).
//!
//! Detects the deployment environment: OS, CPU architecture, CPU model and
//! core count, total/available RAM, storage capacity, and GPU availability.
//!
//! Hardware probing reuses the platform probes from the CoObOpLoop hardware
//! module (`crate::scheduler::cooboploop::hardware::probes`) so there is a
//! single source of truth for OS-specific detection (WMI on Windows,
//! /proc on Linux, sysctl on macOS).

use crate::scheduler::cooboploop::hardware::probes;

/// Detected deployment environment.
#[derive(Debug, Clone)]
pub struct EnvironmentInfo {
    /// Operating system name (e.g. "windows", "linux", "macos").
    pub os: String,
    /// CPU architecture (e.g. "x86_64", "aarch64").
    pub arch: String,
    /// CPU model string.
    pub cpu_model: String,
    /// Number of CPU cores available to the process.
    pub cpu_cores: usize,
    /// Total physical memory in megabytes.
    pub total_ram_mb: u64,
    /// Available physical memory in megabytes.
    pub available_ram_mb: u64,
    /// Total storage capacity in gigabytes.
    pub storage_total_gb: f64,
    /// Available storage in gigabytes.
    pub storage_available_gb: f64,
    /// Whether a GPU was detected.
    pub gpu_available: bool,
    /// GPU model string, if detected.
    pub gpu_model: Option<String>,
}

impl EnvironmentInfo {
    /// One-line summary for reports and diagnostics output.
    pub fn summary(&self) -> String {
        format!(
            "{}/{} cpu={} cores={} ram={}/{}MB storage={:.1}/{:.1}GB gpu={}",
            self.os,
            self.arch,
            self.cpu_model,
            self.cpu_cores,
            self.available_ram_mb,
            self.total_ram_mb,
            self.storage_available_gb,
            self.storage_total_gb,
            self.gpu_model.as_deref().unwrap_or("none"),
        )
    }
}

/// Detect the current deployment environment.
///
/// Runs the platform hardware probes once and maps the resulting profile
/// onto the deployment-oriented `EnvironmentInfo` shape.
pub fn detect_environment() -> EnvironmentInfo {
    let profile = probes::detect_profile();
    EnvironmentInfo {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        cpu_model: profile.cpu_model,
        cpu_cores: profile.cpu_cores as usize,
        total_ram_mb: profile.memory_total_mb,
        available_ram_mb: profile.memory_available_mb,
        storage_total_gb: profile.storage_total_gb,
        storage_available_gb: profile.storage_available_gb,
        gpu_available: profile.gpu_model.is_some(),
        gpu_model: profile.gpu_model,
    }
}
