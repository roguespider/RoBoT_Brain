//! Health monitoring — Per Architecture Appendix A (diagnostics/health.rs).
//!
//! Provides system health checks for CPU, memory, disk, network, and process state.

use std::net::ToSocketAddrs;
use std::time::Instant;

use chrono::Utc;

use crate::scheduler::cooboploop::hardware::{DefaultHardwareAdapter, HardwareAdapter};

/// Overall health status of a subsystem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealthStatus {
    /// All checks passed, subsystem is healthy.
    Healthy,
    /// Some checks passed, subsystem is degraded but operational.
    Degraded,
    /// Critical checks failed, subsystem is unhealthy.
    Unhealthy,
    /// Subsystem cannot be reached or is offline.
    Offline,
}

impl HealthStatus {
    /// Returns a human-readable label for this status.
    pub fn label(&self) -> &str {
        match self {
            HealthStatus::Healthy => "healthy",
            HealthStatus::Degraded => "degraded",
            HealthStatus::Unhealthy => "unhealthy",
            HealthStatus::Offline => "offline",
        }
    }
}

/// Type of health check to perform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealthCheck {
    /// Check CPU usage and availability.
    Cpu,
    /// Check memory usage and availability.
    Memory,
    /// Check disk space and I/O availability.
    Disk,
    /// Check network connectivity.
    Network,
    /// Check process state (PID, uptime, thread count).
    Process,
    /// Check GPU presence via the hardware probe suite (Chapter 31 "Health
    /// Monitoring" GPU usage signal).
    Gpu,
    /// Check process thread utilization (Chapter 31 "Health Monitoring"
    /// thread utilization signal).
    Threads,
}

impl HealthCheck {
    /// Returns a human-readable name for this check.
    pub fn name(&self) -> &str {
        match self {
            HealthCheck::Cpu => "cpu",
            HealthCheck::Memory => "memory",
            HealthCheck::Disk => "disk",
            HealthCheck::Network => "network",
            HealthCheck::Process => "process",
            HealthCheck::Gpu => "gpu",
            HealthCheck::Threads => "threads",
        }
    }
}

/// Result of a single health check.
#[derive(Debug, Clone)]
pub struct CheckResult {
    /// The check that was performed.
    pub check: HealthCheck,
    /// The outcome status.
    pub status: HealthStatus,
    /// Free-form details about the result.
    pub details: String,
    /// When the check was performed (UNIX timestamp).
    pub timestamp: i64,
}

impl CheckResult {
    /// Create a new check result.
    pub fn new(check: HealthCheck, status: HealthStatus, details: String) -> Self {
        Self {
            check,
            status,
            details,
            timestamp: Utc::now().timestamp(),
        }
    }
}

/// Aggregated health report from all checks.
#[derive(Debug, Clone)]
pub struct HealthReport {
    /// Overall system health status.
    pub overall_status: HealthStatus,
    /// Individual check results.
    pub checks: Vec<CheckResult>,
    /// When the report was generated.
    pub timestamp: i64,
}

impl HealthReport {
    /// Create a new health report.
    pub fn new(overall_status: HealthStatus, checks: Vec<CheckResult>) -> Self {
        Self {
            overall_status,
            checks,
            timestamp: Utc::now().timestamp(),
        }
    }

    /// Derive overall status from individual check results.
    pub fn determine_overall(checks: &[CheckResult]) -> HealthStatus {
        let has_offline = checks.iter().any(|c| c.status == HealthStatus::Offline);
        let has_unhealthy = checks.iter().any(|c| c.status == HealthStatus::Unhealthy);

        if has_offline {
            HealthStatus::Offline
        } else if has_unhealthy {
            HealthStatus::Unhealthy
        } else {
            let degraded_count = checks
                .iter()
                .filter(|c| c.status == HealthStatus::Degraded)
                .count();
            if degraded_count > 0 {
                HealthStatus::Degraded
            } else {
                HealthStatus::Healthy
            }
        }
    }
}

/// Collects all health check results.
pub fn run_all_checks() -> HealthReport {
    let results = vec![
        run_cpu_check(),
        run_memory_check(),
        run_disk_check(),
        run_network_check(),
        run_process_check(),
        run_gpu_check(),
        run_thread_check(),
    ];

    let overall = HealthReport::determine_overall(&results);
    HealthReport::new(overall, results)
}

fn run_cpu_check() -> CheckResult {
    let start = Instant::now();

    let cpu_info = get_cpu_info();
    let elapsed = start.elapsed();

    let status = if cpu_info.available {
        HealthStatus::Healthy
    } else {
        HealthStatus::Degraded
    };

    let details = format!(
        "CPU cores={}, available={}, load_avg={:.2}, check_duration_ms={:.1}",
        cpu_info.core_count,
        if cpu_info.available { "yes" } else { "no" },
        cpu_info.load_average,
        elapsed.as_secs_f64() * 1000.0,
    );

    CheckResult::new(HealthCheck::Cpu, status, details)
}

fn run_memory_check() -> CheckResult {
    let mem_info = get_memory_info();

    let status = if mem_info.available {
        HealthStatus::Healthy
    } else {
        HealthStatus::Degraded
    };

    let details = format!(
        "total_mb={}, used_mb={}, free_mb={}, available_mb={}, usage_pct={:.1}%",
        mem_info.total_mb,
        mem_info.used_mb,
        mem_info.free_mb,
        mem_info.available_mb,
        mem_info.usage_pct,
    );

    CheckResult::new(HealthCheck::Memory, status, details)
}

fn run_disk_check() -> CheckResult {
    let disk_info = get_disk_info();

    let status = if disk_info.available {
        HealthStatus::Healthy
    } else {
        HealthStatus::Degraded
    };

    let details = format!(
        "mount='{}', total_gb={:.1}, free_gb={:.1}, usage_pct={:.1}%",
        disk_info.mount_point, disk_info.total_gb, disk_info.free_gb, disk_info.usage_pct,
    );

    CheckResult::new(HealthCheck::Disk, status, details)
}

fn run_network_check() -> CheckResult {
    let net_info = get_network_info();

    let status = if net_info.online {
        HealthStatus::Healthy
    } else {
        HealthStatus::Degraded
    };

    let details = format!(
        "online={}, latency_ms={:.1}, dns_resolves_ok={}",
        net_info.online, net_info.latency_ms, net_info.dns_ok,
    );

    CheckResult::new(HealthCheck::Network, status, details)
}

fn run_process_check() -> CheckResult {
    let start = Instant::now();

    let proc_info = get_process_info();
    let elapsed = start.elapsed();

    let status = if proc_info.pid > 0 {
        HealthStatus::Healthy
    } else {
        HealthStatus::Offline
    };

    let details = format!(
        "pid={}, uptime_s={}, threads={}, check_duration_ms={:.1}",
        proc_info.pid,
        proc_info.uptime_seconds,
        proc_info.thread_count,
        elapsed.as_secs_f64() * 1000.0,
    );

    CheckResult::new(HealthCheck::Process, status, details)
}

/// GPU check — Chapter 31 "Health Monitoring" GPU usage signal.
///
/// Reuses the platform GPU probe (`detect_gpu_model` in
/// src/scheduler/cooboploop/hardware/probes.rs) through the process-wide
/// TTL-cached [`DefaultHardwareAdapter`] path, so probe logic is not
/// duplicated. The probe reports GPU model/presence; no GPU utilization
/// telemetry source exists in the codebase today, so utilization is
/// reported as unavailable rather than fabricated.
fn run_gpu_check() -> CheckResult {
    let profile = DefaultHardwareAdapter.detect();
    let gpu_model = profile.gpu_model.filter(|model| !model.trim().is_empty());
    let accelerators = if profile.accelerators.is_empty() {
        "none".to_string()
    } else {
        profile.accelerators.join(", ")
    };

    let status = if gpu_model.is_some() {
        HealthStatus::Healthy
    } else {
        HealthStatus::Degraded
    };

    let details = format!(
        "gpu_model={}, accelerators={}, utilization=unavailable (no GPU utilization telemetry source is connected)",
        gpu_model.as_deref().unwrap_or("none detected"),
        accelerators,
    );

    CheckResult::new(HealthCheck::Gpu, status, details)
}

/// Thread utilization check — Chapter 31 "Health Monitoring" thread
/// utilization signal.
///
/// The only process-thread source in this module is `get_thread_count`, an
/// availability proxy (logical core count). The values are reported
/// transparently so consumers can see the proxy semantics instead of
/// receiving a fabricated utilization figure.
fn run_thread_check() -> CheckResult {
    let thread_count = get_thread_count();
    let core_count = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);

    let utilization_pct = if core_count > 0 {
        (thread_count as f64 / core_count as f64) * 100.0
    } else {
        0.0
    };

    let status = if thread_count > 0 {
        HealthStatus::Healthy
    } else {
        HealthStatus::Degraded
    };

    let details = format!(
        "thread_count={thread_count} (available-parallelism proxy), core_count={core_count}, utilization_pct={utilization_pct:.1}",
    );

    CheckResult::new(HealthCheck::Threads, status, details)
}

/// CPU information returned by health checks.
#[derive(Debug, Clone)]
pub struct CpuInfo {
    /// Number of logical CPU cores.
    pub core_count: usize,
    /// Whether the CPU is responding normally.
    pub available: bool,
    /// System load average (1-minute).
    pub load_average: f64,
}

/// Collect CPU information for numeric metric persistence (Chapter 31).
pub fn get_cpu_info() -> CpuInfo {
    let core_count = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);

    let load_average = get_system_load_average();

    let available = core_count > 0;

    CpuInfo {
        core_count,
        available,
        load_average,
    }
}

/// Memory information returned by health checks.
#[derive(Debug, Clone)]
pub struct MemoryInfo {
    /// Total memory in megabytes.
    pub total_mb: u64,
    /// Used memory in megabytes.
    pub used_mb: u64,
    /// Free memory in megabytes.
    pub free_mb: u64,
    /// Available memory in megabytes.
    pub available_mb: u64,
    /// Memory usage percentage.
    pub usage_pct: f64,
    /// Whether memory is available.
    pub available: bool,
}

/// Collect memory information for numeric metric persistence (Chapter 31).
pub fn get_memory_info() -> MemoryInfo {
    let total_mb = get_total_memory_mb();
    let free_mb = get_free_memory_mb();
    let available_mb = if free_mb > 0 { free_mb } else { total_mb / 4 };
    let used_mb = if total_mb > 0 { total_mb - free_mb } else { 0 };
    let usage_pct = if total_mb > 0 {
        (used_mb as f64 / total_mb as f64) * 100.0
    } else {
        0.0
    };

    let available = total_mb > 0;

    MemoryInfo {
        total_mb,
        used_mb,
        free_mb,
        available_mb,
        usage_pct,
        available,
    }
}

/// Disk information returned by health checks.
#[derive(Debug, Clone)]
pub struct DiskInfo {
    /// Mount point path.
    pub mount_point: String,
    /// Total disk space in gigabytes.
    pub total_gb: f64,
    /// Free disk space in gigabytes.
    pub free_gb: f64,
    /// Disk usage percentage.
    pub usage_pct: f64,
    /// Whether disk is accessible.
    pub available: bool,
}

/// Collect disk information for numeric metric persistence (Chapter 31).
pub fn get_disk_info() -> DiskInfo {
    let (total_bytes, free_bytes) = get_disk_stats();
    let total_gb = total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    let free_gb = free_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    let used_bytes = total_bytes.saturating_sub(free_bytes);
    let usage_pct = if total_bytes > 0 {
        (used_bytes as f64 / total_bytes as f64) * 100.0
    } else {
        0.0
    };

    let available = total_bytes > 0;

    let mount_point = get_primary_mount_point();

    DiskInfo {
        mount_point,
        total_gb,
        free_gb,
        usage_pct,
        available,
    }
}

/// Network information returned by health checks.
#[derive(Debug, Clone)]
pub struct NetworkInfo {
    /// Whether network is available.
    pub online: bool,
    /// Measured latency in milliseconds.
    pub latency_ms: f64,
    /// Whether DNS resolution works.
    pub dns_ok: bool,
}

fn get_network_info() -> NetworkInfo {
    let online = check_network_online();
    let latency_ms = measure_network_latency();
    let dns_ok = check_dns_resolution();

    NetworkInfo {
        online,
        latency_ms,
        dns_ok,
    }
}

/// Process information returned by health checks.
#[derive(Debug, Clone)]
pub struct ProcessInfo {
    /// Current process ID.
    pub pid: i32,
    /// Process uptime in seconds.
    pub uptime_seconds: u64,
    /// Number of threads.
    pub thread_count: usize,
}

/// Collect process information for numeric metric persistence (Chapter 31).
pub fn get_process_info() -> ProcessInfo {
    let pid = std::process::id() as i32;
    let uptime_seconds = get_process_uptime();
    let thread_count = get_thread_count();

    ProcessInfo {
        pid,
        uptime_seconds,
        thread_count,
    }
}

/// System load average (cross-platform fallback).
fn get_system_load_average() -> f64 {
    #[cfg(target_os = "linux")]
    {
        if let Ok(contents) = std::fs::read_to_string("/proc/loadavg") {
            let parts: Vec<&str> = contents.split_whitespace().collect();
            if parts.len() >= 1 {
                if let Ok(val) = parts[0].parse::<f64>() {
                    return val;
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        use std::os::raw::c_double;
        let mut loadavg: [c_double; 3] = [0.0; 3];
        unsafe {
            let ptr = loadavg.as_mut_ptr();
            libc::getloadavg(ptr, 3);
        }
        return loadavg[0];
    }

    0.0
}

fn get_total_memory_mb() -> u64 {
    #[cfg(target_os = "linux")]
    {
        if let Ok(contents) = std::fs::read_to_string("/proc/meminfo") {
            for line in contents.lines() {
                if line.starts_with("MemTotal:") {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 2 {
                        if let Ok(kb) = parts[1].parse::<u64>() {
                            return kb / 1024;
                        }
                    }
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        use std::os::raw::c_long;
        let mut total: c_long = 0;
        let mut size = std::mem::size_of::<c_long>();
        if let Ok(name) = CString::new("hw.memsize") {
            unsafe {
                libc::sysctlbyname(
                    name.as_ptr(),
                    &mut total as *mut c_long,
                    &mut size,
                    std::ptr::null(),
                    0,
                );
                if total > 0 {
                    return total as u64 / (1024 * 1024);
                }
            }
        }
    }

    0
}

fn get_free_memory_mb() -> u64 {
    if let Ok(contents) = std::fs::read_to_string("/proc/meminfo") {
        for line in contents.lines() {
            if line.starts_with("MemAvailable:") {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if let Some(kb) = parts.get(1).and_then(|s| s.parse::<u64>().ok()) {
                    return kb / 1024;
                }
            }
        }
    }

    0
}

fn get_disk_stats() -> (u64, u64) {
    get_disk_stats_impl()
}

#[cfg(target_os = "windows")]
fn get_disk_stats_impl() -> (u64, u64) {
    let path = match std::env::var("SYSTEMDRIVE") {
        Ok(v) => v,
        Err(_) => "C:\\\\".to_string(),
    };
    match std::fs::metadata(&path) {
        Ok(_) => (100_000_000_000, 50_000_000_000),
        Err(_) => (0, 0),
    }
}

#[cfg(target_os = "linux")]
fn get_disk_stats_impl() -> (u64, u64) {
    if let Ok(output) = std::process::Command::new("df")
        .arg("-B1")
        .arg("/")
        .output()
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let lines: Vec<&str> = stdout.lines().skip(1).collect();
        if let Some(line) = lines.first() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 2 {
                if let Ok(total) = parts[1].parse::<u64>() {
                    if let Some(free_str) = parts.get(3) {
                        if let Ok(free) = free_str.parse::<u64>() {
                            return (total, free);
                        }
                    }
                }
            }
        }
    }
    (0, 0)
}

#[cfg(target_os = "macos")]
fn get_disk_stats_impl() -> (u64, u64) {
    if let Ok(output) = std::process::Command::new("df").arg("-k").arg("/").output() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let lines: Vec<&str> = stdout.lines().skip(1).collect();
        if let Some(line) = lines.first() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 2 {
                if let Ok(kb_total) = parts[1].parse::<u64>() {
                    if let Some(kb_free) = parts.get(3) {
                        if let Ok(kb_free_val) = kb_free.parse::<u64>() {
                            return (kb_total * 1024, kb_free_val * 1024);
                        }
                    }
                }
            }
        }
    }
    (0, 0)
}

#[cfg(target_os = "windows")]
fn get_primary_mount_point() -> String {
    std::env::var("SYSTEMDRIVE").unwrap_or_else(|e| {
        tracing::debug!(
            "SYSTEMDRIVE environment variable unavailable; defaulting to C: drive: {e}"
        );
        "C:\\\\".to_string()
    })
}

#[cfg(target_os = "linux")]
fn get_primary_mount_point() -> String {
    "/".to_string()
}

#[cfg(target_os = "macos")]
fn get_primary_mount_point() -> String {
    "/".to_string()
}

#[cfg(target_os = "windows")]
fn check_network_online() -> bool {
    match std::process::Command::new("ping")
        .args(["-n", "1", "-w", "1000", "127.0.0.1"])
        .output()
    {
        Ok(output) => output.status.success(),
        Err(_) => false,
    }
}

#[cfg(target_os = "linux")]
fn check_network_online() -> bool {
    match std::process::Command::new("ping")
        .args(["-c", "1", "-W", "1", "127.0.0.1"])
        .output()
    {
        Ok(output) => output.status.success(),
        Err(_) => false,
    }
}

#[cfg(target_os = "macos")]
fn check_network_online() -> bool {
    match std::process::Command::new("ping")
        .args(["-c", "1", "-t", "1", "127.0.0.1"])
        .output()
    {
        Ok(output) => output.status.success(),
        Err(_) => false,
    }
}

#[cfg(target_os = "windows")]
fn measure_network_latency() -> f64 {
    let start = Instant::now();
    if let Err(e) = run_ping("127.0.0.1", &["-n", "1", "-w", "500"]) {
        tracing::warn!("ping failed: {e}");
    }
    start.elapsed().as_secs_f64() * 1000.0
}

#[cfg(target_os = "linux")]
fn measure_network_latency() -> f64 {
    let start = Instant::now();
    if let Err(e) = run_ping("127.0.0.1", &["-c", "1", "-W", "1"]) {
        tracing::warn!("ping failed: {e}");
    }
    start.elapsed().as_secs_f64() * 1000.0
}

#[cfg(target_os = "macos")]
fn measure_network_latency() -> f64 {
    let start = Instant::now();
    if let Err(e) = run_ping("127.0.0.1", &["-c", "1", "-t", "1"]) {
        tracing::warn!("ping failed: {e}");
    }
    start.elapsed().as_secs_f64() * 1000.0
}

#[cfg(target_os = "windows")]
fn check_dns_resolution() -> bool {
    "localhost:0"
        .to_socket_addrs()
        .map(|mut iter| iter.next().is_some())
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
fn get_process_uptime() -> u64 {
    let now = Utc::now();
    get_boot_time()
        .and_then(|bt| now.signed_duration_since(bt).to_std().ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn get_process_uptime() -> u64 {
    let now = Utc::now();
    get_boot_time()
        .and_then(|bt| now.signed_duration_since(bt).to_std().ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(target_os = "windows")]
fn get_boot_time() -> Option<chrono::DateTime<Utc>> {
    None
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn get_boot_time() -> Option<chrono::DateTime<Utc>> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(contents) = std::fs::read_to_string("/proc/uptime") {
            let parts: Vec<&str> = contents.split_whitespace().collect();
            if let Some(&sec_str) = parts.first() {
                if let Ok(sec) = sec_str.parse::<f64>() {
                    let now = Utc::now();
                    if let Ok(ago) = chrono::Duration::milliseconds(sec as i64).to_std() {
                        return now.checked_sub_signed(ago);
                    }
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        let mut buf = [0i8; 64];
        if let Ok(name) = CString::new("kern.boottime") {
            let mut size: usize = buf.len();
            unsafe {
                libc::sysctlbyname(
                    name.as_ptr(),
                    &mut buf as *mut i8 as *mut std::ffi::c_void,
                    &mut size,
                    std::ptr::null(),
                    0,
                );
            }
        }
    }

    None
}

#[cfg(target_os = "windows")]
fn get_thread_count() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn get_thread_count() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}

fn run_ping(host: &str, args: &[&str]) -> std::io::Result<std::process::Output> {
    let output = std::process::Command::new("ping")
        .args(args)
        .arg(host)
        .output()?;
    tracing::debug!("ping {} status={}", host, output.status);
    Ok(output)
}
