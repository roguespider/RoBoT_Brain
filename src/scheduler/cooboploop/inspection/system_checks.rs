// /src/CoObOpLoop/inspection/system_checks.rs
// System-level inspection targets: operating system, runtime, configuration,
// storage/database, and checkout layout.

use super::{InspectionTarget, Inspector};

pub fn inspect_operating_system(inspector: &mut Inspector) {
    // Cross-platform OS inspection: check CWD, environment, available resources
    match std::env::current_dir() {
        Ok(dir) => {
            // Check CWD is accessible
            match dir.metadata() {
                Ok(meta) => {
                    if !meta.is_dir() {
                        inspector.record_issue(
                            InspectionTarget::OperatingSystem,
                            "high",
                            format!(
                                "Current working directory is not a directory: {}",
                                dir.display()
                            ),
                            "Restore a valid working directory",
                            Some(dir.to_string_lossy().to_string()),
                            None,
                        );
                    }
                }
                Err(e) => {
                    inspector.record_issue(
                        InspectionTarget::OperatingSystem,
                        "high",
                        format!("Cannot access CWD {}: {e}", dir.display()),
                        "Restore CWD permissions",
                        Some(dir.to_string_lossy().to_string()),
                        None,
                    );
                }
            }
            // Check available disk space on CWD volume
            #[cfg(target_os = "windows")]
            {
                if let Ok(output) = std::process::Command::new("wmic")
                    .args(["logicaldisk", "get", "Name,Freespace,Size"])
                    .output()
                {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    for line in stdout.lines().skip(1) {
                        let line = line.trim();
                        if !line.is_empty() && !line.contains("Name") {
                            let parts: Vec<&str> = line.split_whitespace().collect();
                            if parts.len() >= 3
                                && let (Ok(free_bytes), Ok(total_bytes)) =
                                    (parts[1].parse::<u64>(), parts[2].parse::<u64>())
                                && total_bytes > 0
                            {
                                let free_pct = free_bytes as f64 / total_bytes as f64;
                                if free_pct < 0.1 {
                                    inspector.record_issue(
                                        InspectionTarget::OperatingSystem,
                                        "high",
                                        format!(
                                            "Disk {} is less than 10% free ({:.1}% remaining)",
                                            parts[0],
                                            free_pct * 100.0
                                        ),
                                        "Free disk space or expand storage",
                                        None,
                                        None,
                                    );
                                }
                            }
                        }
                    }
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                if let Ok(output) = std::process::Command::new("df").args(["-k", "."]).output() {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    if let Some(last_line) = stdout.lines().last() {
                        let cols: Vec<&str> = last_line.split_whitespace().collect();
                        if cols.len() >= 5 {
                            if let (Ok(used_kb), Ok(available_kb)) =
                                (cols[2].parse::<u64>(), cols[3].parse::<u64>())
                            {
                                let total_kb = used_kb + available_kb;
                                if total_kb > 0 {
                                    let free_pct = available_kb as f64 / total_kb as f64;
                                    if free_pct < 0.1 {
                                        inspector.record_issue(
                                            InspectionTarget::OperatingSystem,
                                            "high",
                                            format!(
                                                "Disk is less than 10% free ({:.1}% remaining)",
                                                free_pct * 100.0
                                            ),
                                            "Free disk space or expand storage",
                                            None,
                                            None,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        Err(e) => {
            inspector.record_issue(
                InspectionTarget::OperatingSystem,
                "high",
                format!("Cannot determine current working directory: {e}"),
                "Verify process environment",
                None,
                None,
            );
        }
    }
    // Check system temp directory
    if let Some(temp_dir) = std::env::temp_dir().to_str()
        && !std::path::Path::new(temp_dir).exists()
    {
        inspector.record_issue(
            InspectionTarget::OperatingSystem,
            "medium",
            format!("System temp directory does not exist: {temp_dir}"),
            "Restore system temp directory or set TEMP/TMP environment variables",
            Some(temp_dir.to_string()),
            None,
        );
    }
    // Check available memory (cross-platform)
    let (total_mb, available_mb) =
        crate::scheduler::cooboploop::hardware::probes::detect_memory_mb();
    if total_mb > 0 && (available_mb as f64 / total_mb as f64) < 0.1 {
        inspector.record_issue(
            InspectionTarget::OperatingSystem,
            "high",
            format!(
                "System memory critically low: {:.1}% available ({}/{}MB)",
                available_mb as f64 / total_mb as f64 * 100.0,
                available_mb,
                total_mb
            ),
            "Free memory or add system RAM",
            None,
            None,
        );
    }
}

pub fn inspect_runtime(inspector: &mut Inspector) {
    match std::env::current_exe() {
        Ok(path) => match std::fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => {}
            Ok(metadata) => inspector.record_issue(
                InspectionTarget::Runtime,
                "high",
                format!(
                    "Current executable path is not a regular file ({} bytes): {}",
                    metadata.len(),
                    path.display()
                ),
                "Restore or redeploy the RoBoT Brain executable",
                Some(path.to_string_lossy().to_string()),
                None,
            ),
            Err(error) => inspector.record_issue(
                InspectionTarget::Runtime,
                "high",
                format!("Cannot inspect executable {}: {error}", path.display()),
                "Verify executable permissions and filesystem integrity",
                Some(path.to_string_lossy().to_string()),
                None,
            ),
        },
        Err(error) => inspector.record_issue(
            InspectionTarget::OperatingSystem,
            "high",
            format!("Operating system did not expose the current executable: {error}"),
            "Verify process and operating-system runtime configuration",
            None,
            None,
        ),
    }
}

pub fn inspect_configuration(inspector: &mut Inspector) {
    match std::env::var("ROBOT_BRAIN_CONFIG") {
        Ok(path) => {
            let config_path = std::path::Path::new(&path);
            if !config_path.is_file() {
                inspector.record_issue(
                    InspectionTarget::Configuration,
                    "medium",
                    format!("ROBOT_BRAIN_CONFIG does not reference a file: {path}"),
                    "Correct ROBOT_BRAIN_CONFIG or create the referenced configuration file",
                    Some(path.clone()),
                    None,
                );
            }
        }
        Err(std::env::VarError::NotPresent) => {}
        Err(std::env::VarError::NotUnicode(value)) => inspector.record_issue(
            InspectionTarget::Configuration,
            "medium",
            format!("ROBOT_BRAIN_CONFIG contains non-Unicode data: {value:?}"),
            "Set ROBOT_BRAIN_CONFIG to a valid Unicode filesystem path",
            None,
            None,
        ),
    }
}

pub fn inspect_storage_and_database(inspector: &mut Inspector) {
    let executable = match std::env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            inspector.record_issue(
                InspectionTarget::Storage,
                "high",
                format!("Cannot resolve storage location from executable: {error}"),
                "Verify process filesystem access",
                None,
                None,
            );
            return;
        }
    };
    let Some(directory) = executable.parent() else {
        inspector.record_issue(
            InspectionTarget::Storage,
            "high",
            format!(
                "Executable has no parent directory: {}",
                executable.display()
            ),
            "Deploy the executable inside a writable directory",
            Some(executable.to_string_lossy().to_string()),
            None,
        );
        return;
    };
    match std::fs::metadata(directory) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(metadata) => inspector.record_issue(
            InspectionTarget::Storage,
            "high",
            format!(
                "Executable parent is not a directory ({} bytes): {}",
                metadata.len(),
                directory.display()
            ),
            "Move the executable to a valid application directory",
            Some(directory.to_string_lossy().to_string()),
            None,
        ),
        Err(error) => inspector.record_issue(
            InspectionTarget::Storage,
            "high",
            format!(
                "Cannot access application directory {}: {error}",
                directory.display()
            ),
            "Restore application-directory permissions",
            Some(directory.to_string_lossy().to_string()),
            None,
        ),
    }
    let database_path = directory.join(crate::deployment::paths::MAIN_DB_FILE_NAME);
    match std::fs::metadata(&database_path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(metadata) => inspector.record_issue(
            InspectionTarget::Databases,
            "high",
            format!(
                "Database path is not a regular file ({} bytes): {}",
                metadata.len(),
                database_path.display()
            ),
            format!(
                "Restore {} from backup or recreate the database",
                crate::deployment::paths::MAIN_DB_FILE_NAME
            )
            .as_str(),
            Some(database_path.to_string_lossy().to_string()),
            None,
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => inspector.record_issue(
            InspectionTarget::Databases,
            "medium",
            format!("Database file is missing: {}", database_path.display()),
            "Initialize the database and run all migrations",
            Some(database_path.to_string_lossy().to_string()),
            None,
        ),
        Err(error) => inspector.record_issue(
            InspectionTarget::Databases,
            "high",
            format!(
                "Cannot inspect database {}: {error}",
                database_path.display()
            ),
            "Verify database ownership and permissions",
            Some(database_path.to_string_lossy().to_string()),
            None,
        ),
    }
}

pub fn inspect_checkout_layout(inspector: &mut Inspector) {
    let root = match std::env::current_dir() {
        Ok(path) => path,
        Err(error) => {
            inspector.record_issue(
                InspectionTarget::OperatingSystem,
                "medium",
                format!("Cannot inspect current working directory: {error}"),
                "Restore access to the process working directory",
                None,
                None,
            );
            return;
        }
    };
    if !root.join("Cargo.toml").is_file() {
        return;
    }
    let expected = [
        (
            InspectionTarget::SourceCode,
            "src",
            "Restore the src directory",
        ),
        (
            InspectionTarget::Tests,
            "test_suite",
            "Restore the independent test_suite project",
        ),
        (
            InspectionTarget::Dependencies,
            "Cargo.lock",
            "Regenerate Cargo.lock from the reviewed dependency set",
        ),
    ];
    for (target, relative_path, action) in expected {
        let path = root.join(relative_path);
        if !path.exists() {
            inspector.record_issue(
                target,
                "high",
                format!("Required project path is missing: {}", path.display()),
                action,
                Some(path.to_string_lossy().to_string()),
                None,
            );
        }
    }
}
