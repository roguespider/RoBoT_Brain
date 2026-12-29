// Hardware detection probes for the CoObOpLoop system.
// Platform-specific implementations for CPU, memory, storage, GPU, network, thermal.

/// Run a command and return stdout if successful.
pub fn command_stdout(program: &str, arguments: &[&str]) -> Option<String> {
    match std::process::Command::new(program).args(arguments).output() {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if text.is_empty() { None } else { Some(text) }
        }
        Ok(output) => {
            tracing::debug!(program, status = %output.status, "hardware probe was unavailable");
            None
        }
        Err(error) => {
            tracing::debug!(program, error = %error, "hardware probe could not start");
            None
        }
    }
}

#[cfg(target_os = "windows")]
fn detect_cpu_model() -> String {
    std::env::var("PROCESSOR_IDENTIFIER")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| std::env::consts::ARCH.to_string())
}

#[cfg(target_os = "linux")]
fn detect_cpu_model() -> String {
    std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|content| {
            content.lines().find_map(|line| {
                line.strip_prefix("model name")
                    .and_then(|value| value.split_once(':').map(|pair| pair.1.trim().to_string()))
            })
        })
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| std::env::consts::ARCH.to_string())
}

#[cfg(target_os = "macos")]
fn detect_cpu_model() -> String {
    command_stdout("sysctl", &["-n", "machdep.cpu.brand_string"])
        .unwrap_or_else(|| std::env::consts::ARCH.to_string())
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn detect_cpu_model() -> String {
    std::env::consts::ARCH.to_string()
}

#[cfg(target_os = "windows")]
pub fn detect_memory_mb() -> (u64, u64) {
    let script = "$os = Get-CimInstance Win32_OperatingSystem; Write-Output \"$($os.TotalVisibleMemorySize) $($os.FreePhysicalMemory)\"";
    command_stdout("powershell", &["-NoProfile", "-Command", script])
        .and_then(|output| {
            let mut values = output
                .split_whitespace()
                .filter_map(|value| value.parse::<u64>().ok());
            match (values.next(), values.next()) {
                (Some(total_kib), Some(available_kib)) => {
                    Some((total_kib / 1024, available_kib / 1024))
                }
                _ => None,
            }
        })
        .unwrap_or((0, 0))
}

#[cfg(target_os = "linux")]
pub fn detect_memory_mb() -> (u64, u64) {
    let content = match std::fs::read_to_string("/proc/meminfo") {
        Ok(content) => content,
        Err(error) => {
            tracing::debug!(error = %error, "could not read Linux memory information");
            return (0, 0);
        }
    };
    let value_kib = |name: &str| {
        content.lines().find_map(|line| {
            line.strip_prefix(name).and_then(|value| {
                value
                    .split_whitespace()
                    .next()
                    .and_then(|number| number.parse::<u64>().ok())
            })
        })
    };
    (
        value_kib("MemTotal:").unwrap_or(0) / 1024,
        value_kib("MemAvailable:").unwrap_or(0) / 1024,
    )
}

#[cfg(target_os = "macos")]
pub fn detect_memory_mb() -> (u64, u64) {
    let total_bytes = command_stdout("sysctl", &["-n", "hw.memsize"])
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    let available_pages = command_stdout("vm_stat", &[])
        .map(|output| {
            output
                .lines()
                .filter_map(|line| {
                    if line.starts_with("Pages free") || line.starts_with("Pages inactive") {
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
    (
        total_bytes / 1_048_576,
        available_pages.saturating_mul(4096) / 1_048_576,
    )
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
pub fn detect_memory_mb() -> (u64, u64) {
    (0, 0)
}

#[cfg(target_os = "windows")]
fn detect_storage_gb() -> (f64, f64) {
    let script = "$drives = Get-PSDrive -PSProvider FileSystem; Write-Output \"$(($drives.Used | Measure-Object -Sum).Sum) $(($drives.Free | Measure-Object -Sum).Sum)\"";
    command_stdout("powershell", &["-NoProfile", "-Command", script])
        .and_then(|output| {
            let mut values = output
                .split_whitespace()
                .filter_map(|value| value.parse::<f64>().ok());
            match (values.next(), values.next()) {
                (Some(used), Some(free)) => {
                    Some(((used + free) / 1_073_741_824.0, free / 1_073_741_824.0))
                }
                _ => None,
            }
        })
        .unwrap_or((0.0, 0.0))
}

#[cfg(not(target_os = "windows"))]
fn detect_storage_gb() -> (f64, f64) {
    command_stdout("df", &["-k", "."])
        .and_then(|output| output.lines().last().map(str::to_string))
        .and_then(|line| {
            let columns: Vec<&str> = line.split_whitespace().collect();
            if columns.len() < 4 {
                return None;
            }
            match (columns[1].parse::<f64>(), columns[3].parse::<f64>()) {
                (Ok(total_kib), Ok(available_kib)) => {
                    Some((total_kib / 1_048_576.0, available_kib / 1_048_576.0))
                }
                _ => None,
            }
        })
        .unwrap_or((0.0, 0.0))
}

#[cfg(target_os = "windows")]
fn detect_gpu_model() -> Option<String> {
    command_stdout(
        "powershell",
        &[
            "-NoProfile",
            "-Command",
            "Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty Name",
        ],
    )
    .and_then(|output| output.lines().next().map(str::to_string))
}

#[cfg(target_os = "linux")]
fn detect_gpu_model() -> Option<String> {
    command_stdout("lspci", &[]).and_then(|output| {
        output
            .lines()
            .find(|line| line.contains("VGA") || line.contains("3D controller"))
            .map(str::to_string)
    })
}

#[cfg(target_os = "macos")]
fn detect_gpu_model() -> Option<String> {
    command_stdout("system_profiler", &["SPDisplaysDataType"]).and_then(|output| {
        output.lines().find_map(|line| {
            line.trim()
                .strip_prefix("Chipset Model:")
                .map(|value| value.trim().to_string())
        })
    })
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn detect_gpu_model() -> Option<String> {
    None
}

#[cfg(target_os = "windows")]
fn detect_network_interfaces() -> Vec<String> {
    command_stdout(
        "powershell",
        &[
            "-NoProfile",
            "-Command",
            "Get-NetAdapter | Where-Object Status -eq 'Up' | Select-Object -ExpandProperty Name",
        ],
    )
    .map(|output| output.lines().map(str::to_string).collect())
    .unwrap_or_default()
}

#[cfg(target_os = "linux")]
fn detect_network_interfaces() -> Vec<String> {
    match std::fs::read_dir("/sys/class/net") {
        Ok(entries) => entries
            .filter_map(|entry_result| entry_result.ok())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect(),
        Err(error) => {
            tracing::debug!(error = %error, "could not enumerate Linux network interfaces");
            Vec::new()
        }
    }
}

#[cfg(target_os = "macos")]
fn detect_network_interfaces() -> Vec<String> {
    command_stdout("ifconfig", &["-l"])
        .map(|output| output.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn detect_network_interfaces() -> Vec<String> {
    Vec::new()
}

fn detect_thermal_state() -> String {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/sys/class/thermal/thermal_zone0/temp")
            .ok()
            .and_then(|value| value.trim().parse::<f64>().ok())
            .map(|millidegrees| format!("{:.1} C", millidegrees / 1000.0))
            .unwrap_or_else(|| "unknown".to_string())
    }
    #[cfg(target_os = "windows")]
    {
        command_stdout(
            "wmic",
            &[
                "path",
                "Win32_TemperatureProbe",
                "get",
                "CurrentTemperature",
            ],
        )
        .and_then(|output| {
            output.lines().skip(1).find_map(|line| {
                let line = line.trim();
                if !line.is_empty() && !line.contains("CurrentTemperature") {
                    line.parse::<f64>()
                        .ok()
                        .map(|mk| format!("{:.1} C", mk / 1000.0 - 273.15))
                } else {
                    None
                }
            })
        })
        .unwrap_or_else(|| "unknown".to_string())
    }
    #[cfg(target_os = "macos")]
    {
        command_stdout("powermetrics", &["--samplers", "gpu_cpu"])
            .and_then(|output| {
                output.lines().find_map(|line| {
                    if line.contains("CPU die temperature") {
                        line.split(':').nth(1).map(|v| v.trim().to_string())
                    } else {
                        None
                    }
                })
            })
            .unwrap_or_else(|| "unknown".to_string())
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        "unknown".to_string()
    }
}

fn detect_supported_runtimes() -> Vec<String> {
    let candidates = [("rust", "rustc"), ("python", "python"), ("node", "node")];
    candidates
        .into_iter()
        .filter_map(|(name, executable)| {
            command_stdout(executable, &["--version"]).map(|version| format!("{name}: {version}"))
        })
        .collect()
}

fn detect_accelerators() -> Vec<String> {
    // §12 / T-COO-44: detect GPU/TPU/NPU accelerators
    if detect_gpu_model().is_some() {
        vec!["gpu".to_string()]
    } else {
        Vec::new()
    }
}

fn detect_connected_devices() -> Vec<String> {
    // §12 / T-COO-44: detect connected peripherals/devices
    let mut devices = Vec::new();

    #[cfg(target_os = "windows")]
    {
        if let Ok(output) = std::process::Command::new("wmic")
            .args(["path", "Win32_PnPEntity", "get", "Description"])
            .output()
        {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines().skip(2) {
                let line = line.trim();
                if !line.is_empty() && !line.contains("Description") {
                    devices.push(line.to_string());
                }
            }
        }
        if let Ok(output) = std::process::Command::new("wmic")
            .args(["diskdrive", "get", "Model"])
            .output()
        {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines().skip(1) {
                let line = line.trim();
                if !line.is_empty() && !line.contains("Model") {
                    devices.push(format!("Disk: {}", line));
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(entries) = std::fs::read_dir("/sys/bus/usb/devices") {
            for entry in entries.take(10) {
                if let Ok(entry) = entry {
                    let name = entry.file_name().to_string_lossy().to_string();
                    let product_file = entry.path().join("product");
                    if product_file.exists() {
                        if let Ok(product) = std::fs::read_to_string(&product_file) {
                            let product = product.trim().to_string();
                            if !product.is_empty() {
                                devices.push(format!("USB: {}", product));
                            }
                        }
                    }
                }
            }
        }
        if let Ok(output) = std::process::Command::new("lsblk")
            .args(["-b", "-n", "-o", "NAME,SIZE,TYPE"])
            .output()
        {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines().skip(1) {
                let line = line.trim();
                if !line.is_empty() && line.contains("disk") {
                    devices.push(format!("Disk: {}", line));
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(output) = command_stdout("system_profiler", &["SPUSBDataType"]) {
            for line in output.lines().take(20) {
                let trimmed = line.trim();
                if trimmed.contains("Product") || trimmed.contains("Name") {
                    devices.push(format!("USB: {}", trimmed));
                }
            }
        }
        if let Ok(output) = command_stdout("diskutil", &["list", "internal"]) {
            for line in output.lines().take(10) {
                let trimmed = line.trim();
                if trimmed.contains("disk") && !trimmed.contains("identifier") {
                    devices.push(format!("Disk: {}", trimmed));
                }
            }
        }
    }

    if let Some(hostname) = env_with_fallback("COMPUTERNAME", "HOSTNAME") {
        devices.push(format!("Computer: {}", hostname));
    }
    if let Some(os) = env_with_fallback("OS", "USERNAME") {
        devices.push(format!("User: {}", os));
    }

    devices
}

fn env_with_fallback(primary: &str, fallback: &str) -> Option<String> {
    if let Ok(value) = std::env::var(primary) {
        return Some(value);
    }
    if let Err(err) = std::env::var(primary) {
        tracing::debug!("primary env var not set: {err}");
    }
    if let Ok(value) = std::env::var(fallback) {
        return Some(value);
    }
    if let Err(err) = std::env::var(fallback) {
        tracing::debug!("fallback env var not set: {err}");
    }
    None
}

fn detect_utilization() -> f32 {
    // §12 / T-COO-44: approximate CPU/memory utilization. Scaled to a
    // percentage (0.0-100.0) here at the producer because the consuming field
    // current_utilization_percent carries percent semantics: consumers
    // (derive_runtime_tier, runtime selection in the cognitive cycle) divide
    // it by 100.0 to obtain compute pressure. Storing the raw 0.0-1.0 ratio
    // capped pressure at 0.01 and made the lightweight runtime tier
    // (pressure > 0.8) unreachable.
    let (total_mb, available_mb) = detect_memory_mb();
    if total_mb > 0 {
        ((1.0 - (available_mb as f32 / total_mb as f32)).clamp(0.0, 1.0)) * 100.0
    } else {
        0.0
    }
}

/// Detect full hardware profile.
pub fn detect_profile() -> super::types::HardwareProfile {
    let (memory_total_mb, memory_available_mb) = detect_memory_mb();
    let (storage_total_gb, storage_available_gb) = detect_storage_gb();
    let mut network_interfaces = detect_network_interfaces();
    network_interfaces.sort();
    // §12 / T-COO-44: additional hardware awareness fields
    let accelerators = detect_accelerators();
    let connected_devices = detect_connected_devices();
    let current_utilization_percent = detect_utilization();
    let available_compute_units =
        (memory_available_mb as f32 / 1024.0) + (storage_available_gb as f32 * 2.0);
    let thermal = detect_thermal_state();
    super::types::HardwareProfile {
        cpu_model: detect_cpu_model(),
        cpu_cores: std::thread::available_parallelism()
            .map(|count| u32::try_from(count.get()).unwrap_or(u32::MAX))
            .unwrap_or(1),
        memory_total_mb,
        memory_available_mb,
        storage_total_gb,
        storage_available_gb,
        gpu_model: detect_gpu_model(),
        network_interfaces,
        thermal_state: thermal.clone(),
        supported_runtimes: detect_supported_runtimes(),
        accelerators,
        connected_devices,
        current_utilization_percent,
        available_compute_units,
        thermal_state_detail: thermal,
        resource_state_summary: format!(
            "mem={}/{}MB storage={:.1}/{:.1}GB compute={:.1}",
            memory_available_mb,
            memory_total_mb,
            storage_available_gb,
            storage_total_gb,
            available_compute_units
        ),
    }
}
