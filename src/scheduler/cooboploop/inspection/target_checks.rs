// /src/CoObOpLoop/inspection/target_checks.rs
// Basic inspection targets: drivers, inference engine, MCP layer, libraries,
// services, logs, hardware interfaces.

use super::{InspectionTarget, Inspector};

pub fn inspect_drivers(inspector: &mut Inspector) {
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
