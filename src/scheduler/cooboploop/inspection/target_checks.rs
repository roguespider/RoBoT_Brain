// /src/CoObOpLoop/inspection/target_checks.rs
// Basic inspection targets: drivers, inference engine, MCP layer, libraries,
// services, logs, hardware interfaces.
//
// G8: platform awareness uses RUNTIME branching (std::env::consts::OS), not
// #[cfg] attributes, so both branches stay compiled and checked on every
// platform. Windows checks perform real detection (display adapters via
// Win32_VideoController, services via Get-Service, program files, log
// directories, network adapters, PnP devices); non-Windows keeps the real
// kernel-path and environment checks that are meaningful on those platforms.
// Probe semantics are uniform: a probe that cannot run is skipped (logged,
// never guessed), a probe that ran and found nothing records an honest
// low-severity finding, and a probe that found the thing records no issue.

use super::{InspectionTarget, Inspector};

/// Runtime platform check: true when this process runs on Windows.
///
/// Uses `std::env::consts::OS` at runtime instead of `#[cfg(target_os)]` so
/// no branch becomes per-OS dead code (G8).
fn is_windows() -> bool {
    std::env::consts::OS == "windows"
}

/// Run a PowerShell probe and classify the result.
///
/// Returns `Some(lines)` when the command started, exited successfully, and
/// wrote nothing to stderr — `lines` holds the trimmed, non-empty stdout
/// lines (an empty vec is a positively verified absence). Returns `None`
/// when the probe could not run or reported an error: callers skip rather
/// than guess, so unavailable probes never produce false positives.
fn powershell_probe(script: &str) -> Option<Vec<String>> {
    match std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", script])
        .output()
    {
        Ok(output) if output.status.success() && output.stderr.is_empty() => Some(
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect(),
        ),
        Ok(output) => {
            tracing::debug!(
                status = %output.status,
                stderr = %String::from_utf8_lossy(&output.stderr).trim(),
                "Windows inspection probe was unavailable"
            );
            None
        }
        Err(error) => {
            tracing::debug!(error = %error, "Windows inspection probe could not start");
            None
        }
    }
}

/// Enumerate PnP devices on Windows with the same mechanism the hardware
/// probes and system checks already use (wmic Win32_PnPEntity). Returns
/// `None` when wmic is unavailable (removed on recent Windows builds) so
/// callers skip instead of guessing.
fn windows_pnp_devices() -> Option<Vec<String>> {
    match std::process::Command::new("wmic")
        .args(["path", "Win32_PnPEntity", "get", "Description"])
        .output()
    {
        Ok(output) if output.status.success() => Some(
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.eq_ignore_ascii_case("description"))
                .map(str::to_string)
                .collect(),
        ),
        Ok(output) => {
            tracing::debug!(
                status = %output.status,
                "Windows PnP probe (wmic) was unavailable"
            );
            None
        }
        Err(error) => {
            tracing::debug!(error = %error, "Windows PnP probe (wmic) could not start");
            None
        }
    }
}

/// Query display adapters on Windows via Win32_VideoController — the same
/// mechanism hardware/probes.rs uses for GPU detection.
fn windows_display_adapters() -> Option<Vec<String>> {
    powershell_probe("Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty Name")
}

pub fn inspect_drivers(inspector: &mut Inspector) {
    if is_windows() {
        // G8: real detection — enumerate display adapters instead of probing
        // Linux-only sysfs/dev paths that cannot exist on Windows.
        match windows_display_adapters() {
            Some(adapters) if !adapters.is_empty() => {
                tracing::debug!(count = adapters.len(), "Windows display adapters detected");
            }
            Some(_) => {
                inspector.record_issue(
                    InspectionTarget::Drivers,
                    "low",
                    "No GPU display adapter detected on Windows".to_string(),
                    "Verify GPU driver installation (Win32_VideoController enumeration)",
                    None,
                    None,
                );
            }
            None => {
                tracing::debug!("Windows display adapter probe unavailable; drivers check skipped");
            }
        }
        return;
    }
    // Non-Windows: keep the real kernel-interface path checks.
    let driver_paths = [
        "/dev/nvidia0",
        "/sys/class/drm/card0",
        "/sys/bus/pci/devices",
    ];
    for path in &driver_paths {
        if !std::path::Path::new(path).exists() {
            inspector.record_issue(
                InspectionTarget::Drivers,
                "low",
                format!("Driver interface not detected: {path}"),
                "Verify driver installation and kernel module loading",
                Some(path.to_string()),
                None,
            );
        }
    }
}

pub fn inspect_inference_engine(inspector: &mut Inspector) {
    if is_windows() {
        // G8: replace the environment-variable proxy with real GPU detection.
        match windows_display_adapters() {
            Some(adapters) if !adapters.is_empty() => {
                tracing::debug!(
                    count = adapters.len(),
                    "GPU inference hardware detected on Windows"
                );
            }
            Some(_) => {
                inspector.record_issue(
                    InspectionTarget::InferenceEngine,
                    "low",
                    "No GPU inference hardware detected on Windows".to_string(),
                    "Install a GPU and inference runtime, or accept CPU inference",
                    None,
                    None,
                );
            }
            None => {
                tracing::debug!("GPU inference probe unavailable; inference engine check skipped");
            }
        }
        return;
    }
    // Non-Windows: keep the environment-variable check (the platform-standard
    // way CUDA/ROCm runtimes are exposed); it is honest on those platforms.
    if std::env::var("CUDA_VISIBLE_DEVICES").is_err()
        && std::env::var("ROCM_VISIBLE_DEVICES").is_err()
    {
        inspector.record_issue(
            InspectionTarget::InferenceEngine,
            "low",
            "No GPU inference runtime environment variables set".to_string(),
            "Configure CUDA/ROCM or set inference engine environment",
            None,
            None,
        );
    }
}

pub fn inspect_mcp_layer(inspector: &mut Inspector) {
    if std::env::var("MCP_SERVER_URL").is_err() {
        inspector.record_issue(
            InspectionTarget::McpLayer,
            "low",
            "MCP server URL not configured".to_string(),
            "Set MCP_SERVER_URL or verify MCP layer initialization",
            None,
            None,
        );
    }
}

pub fn inspect_libraries(inspector: &mut Inspector) {
    if is_windows() {
        // G8: Windows reality — the program-files directory is the installed-
        // library root, not /usr/lib.
        match std::env::var("ProgramFiles") {
            Ok(dir) if std::path::Path::new(&dir).exists() => {
                tracing::debug!(path = %dir, "Windows program files directory present");
            }
            Ok(dir) => {
                inspector.record_issue(
                    InspectionTarget::Libraries,
                    "low",
                    format!("Program Files directory does not exist: {dir}"),
                    "Verify the Windows installation and program files location",
                    Some(dir),
                    None,
                );
            }
            Err(_) => {
                inspector.record_issue(
                    InspectionTarget::Libraries,
                    "low",
                    "ProgramFiles environment variable is not set".to_string(),
                    "Verify the Windows environment configuration",
                    None,
                    None,
                );
            }
        }
        return;
    }
    // Non-Windows: keep the real library path checks.
    let lib_paths = ["/usr/lib", "/usr/local/lib", "/lib"];
    for path in &lib_paths {
        if !std::path::Path::new(path).exists() {
            inspector.record_issue(
                InspectionTarget::Libraries,
                "low",
                format!("Library path missing: {path}"),
                "Restore standard library paths or verify installation",
                Some(path.to_string()),
                None,
            );
        }
    }
}

pub fn inspect_services(inspector: &mut Inspector) {
    if is_windows() {
        // G8: real detection — query the Service Control Manager for the
        // Windows Management Instrumentation service (the WMI backbone the
        // hardware probes themselves depend on).
        match powershell_probe("Get-Service -Name Winmgmt | Select-Object -ExpandProperty Status") {
            Some(statuses) => {
                let running = statuses
                    .iter()
                    .any(|status| status.eq_ignore_ascii_case("running"));
                if running {
                    tracing::debug!("Windows service probe: Winmgmt is running");
                } else {
                    inspector.record_issue(
                        InspectionTarget::Services,
                        "low",
                        "Windows Management Instrumentation service (Winmgmt) is not running"
                            .to_string(),
                        "Start the Winmgmt service (services.msc)",
                        None,
                        None,
                    );
                }
            }
            None => {
                tracing::debug!("Windows service probe unavailable; services check skipped");
            }
        }
        return;
    }
    // Non-Windows: keep the existing environment-indicator check.
    if std::env::var("SERVICE_STATUS").is_err() {
        inspector.record_issue(
            InspectionTarget::Services,
            "low",
            "No service status environment indicator found".to_string(),
            "Verify background services and set SERVICE_STATUS if applicable",
            None,
            None,
        );
    }
}

pub fn inspect_logs(inspector: &mut Inspector) {
    if is_windows() {
        // G8: Windows reality — log directories live under SystemRoot, not
        // /var/log.
        match std::env::var("SystemRoot") {
            Ok(root) => {
                let root_path = std::path::Path::new(&root);
                let etw_logs = root_path.join("System32").join("logfiles");
                let windows_logs = root_path.join("Logs");
                if etw_logs.exists() || windows_logs.exists() {
                    tracing::debug!("Windows log directories present under {root}");
                } else {
                    inspector.record_issue(
                        InspectionTarget::Logs,
                        "low",
                        format!("No Windows log directories found under {root}"),
                        "Verify the Windows logging configuration",
                        Some(root),
                        None,
                    );
                }
            }
            Err(_) => {
                inspector.record_issue(
                    InspectionTarget::Logs,
                    "low",
                    "SystemRoot environment variable is not set; cannot locate Windows log directories"
                        .to_string(),
                    "Verify the Windows environment configuration",
                    None,
                    None,
                );
            }
        }
        return;
    }
    // Non-Windows: keep the real log directory check.
    let log_dir = std::path::Path::new("/var/log");
    if !log_dir.exists() {
        inspector.record_issue(
            InspectionTarget::Logs,
            "low",
            "/var/log directory not accessible".to_string(),
            "Verify log directory permissions and logging service",
            Some("/var/log".to_string()),
            None,
        );
    }
}

pub fn inspect_hardware_interfaces(inspector: &mut Inspector) {
    if is_windows() {
        // G8: real detection — network adapters via Get-NetAdapter (the
        // mechanism hardware/probes.rs already uses) and PnP devices via wmic.
        match powershell_probe("Get-NetAdapter | Select-Object -ExpandProperty Name") {
            Some(adapters) if !adapters.is_empty() => {
                tracing::debug!(count = adapters.len(), "Windows network adapters detected");
            }
            Some(_) => {
                inspector.record_issue(
                    InspectionTarget::HardwareInterfaces,
                    "low",
                    "No network adapters detected on Windows".to_string(),
                    "Verify network adapter drivers and hardware",
                    None,
                    None,
                );
            }
            None => {
                tracing::debug!(
                    "Windows network adapter probe unavailable; interface check skipped"
                );
            }
        }
        match windows_pnp_devices() {
            Some(devices) if !devices.is_empty() => {
                tracing::debug!(count = devices.len(), "Windows PnP devices enumerated");
            }
            Some(_) => {
                inspector.record_issue(
                    InspectionTarget::HardwareInterfaces,
                    "low",
                    "No PnP devices enumerated on Windows".to_string(),
                    "Verify device enumeration (Win32_PnPEntity)",
                    None,
                    None,
                );
            }
            None => {
                tracing::debug!("Windows PnP probe unavailable; interface check skipped");
            }
        }
        return;
    }
    // Non-Windows: keep the real sysfs interface path checks.
    let interface_paths = ["/sys/class/net", "/sys/class/usb", "/sys/class/pci"];
    for path in &interface_paths {
        if !std::path::Path::new(path).exists() {
            inspector.record_issue(
                InspectionTarget::HardwareInterfaces,
                "low",
                format!("Hardware interface path missing: {path}"),
                "Verify hardware interfaces and kernel module loading",
                Some(path.to_string()),
                None,
            );
        }
    }
}
