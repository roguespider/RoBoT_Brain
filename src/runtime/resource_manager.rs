//! Resource Manager — Per Architecture Chapter 3X (AI Runtime).
//!
//! Manages hardware resources (GPU, memory, etc.) for AI model execution.
//! Uses platform-specific queries to report real system state.

use std::sync::atomic::{AtomicU64, Ordering};

/// Statistics about resource usage.
#[derive(Debug, Clone, Default)]
pub struct ResourceStats {
    /// Available system memory in megabytes.
    pub available_system_memory_mb: u64,
    /// Available GPU memory in megabytes.
    pub available_gpu_memory_mb: u64,
    /// Total system memory in megabytes.
    pub total_system_memory_mb: u64,
    /// Tracked model memory allocation in bytes.
    pub tracked_allocation_bytes: u64,
}

/// Resource Manager for managing hardware resources.
pub struct ResourceManager {
    /// Total bytes allocated to loaded models.
    tracked_allocation: AtomicU64,
}

impl ResourceManager {
    /// Create a new resource manager.
    pub fn new() -> Self {
        Self {
            tracked_allocation: AtomicU64::new(0),
        }
    }

    /// Check available GPU memory in megabytes.
    ///
    /// Queries the hardware profile (if available) for GPU memory,
    /// then subtracts model allocations.
    pub fn available_gpu_memory(&self) -> u64 {
        let available_mb = Self::query_gpu_memory_mb();
        let allocated_mb = self.tracked_allocation.load(Ordering::Relaxed) / 1_048_576;
        available_mb.saturating_sub(allocated_mb)
    }

    /// Check available system memory in megabytes.
    ///
    /// Reads real system memory via platform-specific probe,
    /// then subtracts model allocations.
    pub fn available_system_memory(&self) -> u64 {
        let available_mb = Self::query_system_memory_mb();
        let allocated_mb = self.tracked_allocation.load(Ordering::Relaxed) / 1_048_576;
        available_mb.saturating_sub(allocated_mb)
    }

    /// Query total system memory in megabytes.
    pub fn total_system_memory(&self) -> u64 {
        Self::query_total_system_memory_mb()
    }

    /// Get current resource statistics.
    pub fn stats(&self) -> ResourceStats {
        ResourceStats {
            available_system_memory_mb: self.available_system_memory(),
            available_gpu_memory_mb: self.available_gpu_memory(),
            total_system_memory_mb: self.total_system_memory(),
            tracked_allocation_bytes: self.tracked_allocation.load(Ordering::Relaxed),
        }
    }

    /// Track a memory allocation for a loaded model.
    ///
    /// Returns the cumulative allocated bytes after this allocation.
    pub fn track_allocation(&self, size_bytes: u64) -> u64 {
        let new_total = self
            .tracked_allocation
            .fetch_add(size_bytes, Ordering::Relaxed)
            + size_bytes;
        tracing::debug!(
            added_bytes = size_bytes,
            total_allocated = new_total,
            "Memory allocation tracked"
        );
        new_total
    }

    /// Free a memory allocation when a model is unloaded.
    pub fn free_allocation(&self, size_bytes: u64) {
        self.tracked_allocation
            .fetch_sub(size_bytes, Ordering::Relaxed);
        tracing::debug!(
            freed_bytes = size_bytes,
            remaining = self.tracked_allocation.load(Ordering::Relaxed),
            "Memory allocation freed"
        );
    }

    /// Reset all tracked allocations (used during cleanup).
    pub fn reset_allocations(&self) {
        self.tracked_allocation.store(0, Ordering::Relaxed);
    }

    // ---- Platform-specific hardware queries ----

    /// Query available GPU memory in megabytes.
    fn query_gpu_memory_mb() -> u64 {
        #[cfg(target_os = "windows")]
        {
            // Windows: query via Windows Management Instrumentation (WMI)
            match std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    "Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty AdapterRAM",
                ])
                .output()
            {
                Ok(output) if output.status.success() => {
                    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    stdout
                        .lines()
                        .filter_map(|line| line.trim().parse::<u64>().ok())
                        .next()
                        .map(|bytes| bytes / 1_048_576)
                        .unwrap_or(0)
                }
                _ => 0,
            }
        }

        #[cfg(target_os = "linux")]
        {
            // Linux: query via nvidia-smi for NVIDIA GPUs
            match std::process::Command::new("nvidia-smi")
                .args(["--query-gpu=memory.free", "--format=csv,noheader,nounits"])
                .output()
            {
                Ok(output) if output.status.success() => {
                    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    stdout
                        .lines()
                        .filter_map(|line| line.trim().parse::<u64>().ok())
                        .sum()
                }
                _ => {
                    // Fallback: no GPU memory detected
                    0
                }
            }
        }

        #[cfg(target_os = "macos")]
        {
            // macOS: Metal GPU shared with system memory
            // Report system memory as available (no separate GPU memory pool)
            let total = Self::query_total_system_memory_mb();
            // Reserve 50% for GPU shared memory
            total / 2
        }

        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
        {
            0
        }
    }

    /// Query available system memory in megabytes.
    fn query_system_memory_mb() -> u64 {
        #[cfg(target_os = "windows")]
        {
            // Windows: PowerShell + CIM for available memory
            let script =
                "$os = Get-CimInstance Win32_OperatingSystem; Write-Output $os.FreePhysicalMemory";
            match std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", script])
                .output()
            {
                Ok(output) if output.status.success() => {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    stdout
                        .split_whitespace()
                        .next()
                        .and_then(|v| v.parse::<u64>().ok())
                        .map(|kib| kib / 1024)
                        .unwrap_or(0)
                }
                _ => 0,
            }
        }

        #[cfg(target_os = "linux")]
        {
            // Linux: read /proc/meminfo for MemAvailable
            match std::fs::read_to_string("/proc/meminfo") {
                Ok(content) => content
                    .lines()
                    .find(|line| line.starts_with("MemAvailable:"))
                    .and_then(|line| {
                        line.strip_prefix("MemAvailable:")
                            .and_then(|v| v.split_whitespace().next())
                            .and_then(|n| n.parse::<u64>().ok())
                    })
                    .map(|kib| kib / 1024)
                    .unwrap_or(0),
                Err(_) => 0,
            }
        }

        #[cfg(target_os = "macos")]
        {
            // macOS: sysctl hw.memsize for total, vm_stat for available
            let total_bytes = std::process::Command::new("sysctl")
                .args(["-n", "hw.memsize"])
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(0);

            let free_pages = std::process::Command::new("vm_stat")
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|output| {
                    output
                        .lines()
                        .filter_map(|line| {
                            if line.starts_with("Pages free") || line.starts_with("Pages inactive")
                            {
                                line.split_once(':').and_then(|pair| {
                                    pair.1.trim().trim_end_matches('.').parse::<u64>().ok()
                                })
                            } else {
                                None
                            }
                        })
                        .sum::<u64>()
                })
                .unwrap_or(0);

            let available_mb = free_pages.saturating_mul(4096) / 1_048_576;
            if available_mb > 0 {
                available_mb
            } else {
                // Fallback: use total as available
                total_bytes / 1_048_576
            }
        }

        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
        {
            0
        }
    }

    /// Query total system memory in megabytes.
    fn query_total_system_memory_mb() -> u64 {
        #[cfg(target_os = "windows")]
        {
            let script = "$os = Get-CimInstance Win32_OperatingSystem; Write-Output $os.TotalVisibleMemorySize";
            match std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", script])
                .output()
            {
                Ok(output) if output.status.success() => {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    stdout
                        .split_whitespace()
                        .next()
                        .and_then(|v| v.parse::<u64>().ok())
                        .map(|kib| kib / 1024)
                        .unwrap_or(0)
                }
                _ => 0,
            }
        }

        #[cfg(target_os = "linux")]
        {
            match std::fs::read_to_string("/proc/meminfo") {
                Ok(content) => content
                    .lines()
                    .find(|line| line.starts_with("MemTotal:"))
                    .and_then(|line| {
                        line.strip_prefix("MemTotal:")
                            .and_then(|v| v.split_whitespace().next())
                            .and_then(|n| n.parse::<u64>().ok())
                    })
                    .map(|kib| kib / 1024)
                    .unwrap_or(0),
                Err(_) => 0,
            }
        }

        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("sysctl")
                .args(["-n", "hw.memsize"])
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .map(|bytes| bytes / 1_048_576)
                .unwrap_or(0)
        }

        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
        {
            0
        }
    }
}

impl Default for ResourceManager {
    fn default() -> Self {
        Self::new()
    }
}
