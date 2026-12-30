// src/cli/commands/diagnose.rs
//! Explicit deployment diagnostics command (Architecture Chapter 31).
//!
//! Production startup never runs these probes; they are available only
//! through the explicit `robot diagnose` entry point (CLI dispatch in
//! `main.rs`). Runs real checks: database connectivity, configuration
//! validity, model availability, plugin status, and disk space.

use crate::bootstrap::output;
use crate::deployment::{PluginManager, detect_environment};
use anyhow::Result;

/// Minimum free storage (GB) below which diagnostics report a failure.
const MIN_FREE_STORAGE_GB: f64 = 1.0;
/// Free storage (GB) below which diagnostics report a warning.
const LOW_FREE_STORAGE_GB: f64 = 5.0;

/// Run all deployment diagnostics and print the results.
pub fn run() -> Result<()> {
    output::section_header("RoBoT Subsystem Diagnostics");

    let mut passed = 0usize;
    let mut warnings = 0usize;
    let mut failed = 0usize;

    check_database(&mut passed, &mut failed);
    check_configuration(&mut passed, &mut failed);
    check_models(&mut passed, &mut warnings);
    check_plugins(&mut passed, &mut failed);
    check_disk_space(&mut passed, &mut warnings, &mut failed);

    report_results(passed, warnings, failed);
    Ok(())
}

/// 1. Check database connectivity.
fn check_database(passed: &mut usize, failed: &mut usize) {
    println!("{}", output::bold("Database:"));
    match crate::database::sqlite::SqliteDatabase::initialize() {
        Ok(db) => {
            output::kv("Location", db.path().display());
            match db.connection() {
                Ok(conn) => match conn.query_row("SELECT 1", [], |row| row.get::<_, i64>(0)) {
                    Ok(_) => {
                        output::success_msg("Connected");
                        *passed += 1;
                    }
                    Err(e) => {
                        output::error_msg(format!("Query failed: {e}"));
                        *failed += 1;
                    }
                },
                Err(e) => {
                    output::error_msg(format!("Connection failed: {e}"));
                    *failed += 1;
                }
            }
        }
        Err(e) => {
            output::error_msg(format!("Initialization failed: {e}"));
            *failed += 1;
        }
    }
}

/// 2. Check configuration validity.
fn check_configuration(passed: &mut usize, failed: &mut usize) {
    println!("{}", output::bold("Configuration:"));
    let config = crate::config::Config::from_env();
    match crate::config::validate_config(&config) {
        Ok(()) => {
            output::success_msg("Valid");
            output::kv("Profile", format!("{:?}", config.profile));
            output::kv(
                "Subsystems",
                format!(
                    "memory={} learning={} planning={} workers={}",
                    config.memory_enabled,
                    config.learning_enabled,
                    config.planning_enabled,
                    config.workers_enabled
                ),
            );
            *passed += 1;
        }
        Err(e) => {
            output::error_msg(format!("Invalid: {e}"));
            *failed += 1;
        }
    }
}

/// 3. Check model availability (local model files + cached speech model).
fn check_models(passed: &mut usize, warnings: &mut usize) {
    println!("{}", output::bold("Models:"));
    let mut found: Vec<String> = Vec::new();

    if let Ok(pm) = crate::deployment::paths::PathManager::new() {
        let models_dir = pm.models_dir();
        // read_dir fails for missing or non-directory paths, so no extra
        // is_dir check is needed.
        if let Ok(entries) = std::fs::read_dir(&models_dir) {
            for entry in entries.filter_map(std::result::Result::ok) {
                let path = entry.path();
                let extension = path
                    .extension()
                    .map(|ext| ext.to_string_lossy().to_lowercase());
                let is_weight_file = matches!(
                    extension.as_deref(),
                    Some("safetensors") | Some("gguf") | Some("bin") | Some("onnx") | Some("pt")
                );
                let is_model_dir = path.is_dir()
                    && path.join("config.json").is_file()
                    && path.join("model.safetensors").is_file();
                if is_weight_file || is_model_dir {
                    found.push(
                        path.file_name()
                            .map(|name| name.to_string_lossy().to_string())
                            .unwrap_or_else(|| "unknown model".to_string()),
                    );
                }
            }
        }
    }

    #[cfg(feature = "audio")]
    if crate::api::bridge::tools::ingestor::audio_transcriber::global_state::is_model_cached() {
        found.push("whisper-base (HF cache)".to_string());
    }

    if found.is_empty() {
        output::warn_msg("No local models found (cloud/external providers will be used)");
        *warnings += 1;
    } else {
        output::success_msg(format!("{} model(s) available", found.len()));
        for name in &found {
            output::list_item(name);
        }
        *passed += 1;
    }
}

/// 4. Check plugin status (on-disk plugin deployment).
fn check_plugins(passed: &mut usize, failed: &mut usize) {
    println!("{}", output::bold("Plugins:"));
    match crate::deployment::paths::PathManager::new() {
        Ok(pm) => {
            let mut manager = PluginManager::new(pm.plugins_dir());
            match manager.discover_plugins() {
                Ok(count) => {
                    let plugins = manager.list_plugins();
                    let enabled = plugins.iter().filter(|plugin| plugin.enabled).count();
                    if count == 0 {
                        output::info_msg("No plugins installed (built-in tools only)");
                        *passed += 1;
                    } else {
                        output::success_msg(format!("{enabled}/{count} enabled"));
                        for plugin in &plugins {
                            let state = if plugin.enabled {
                                "enabled"
                            } else {
                                "disabled"
                            };
                            output::list_item(&format!(
                                "{} v{} ({})",
                                plugin.name, plugin.version, state
                            ));
                        }
                        *passed += 1;
                    }
                }
                Err(e) => {
                    output::error_msg(format!("Plugin discovery failed: {e}"));
                    *failed += 1;
                }
            }
        }
        Err(e) => {
            output::error_msg(format!("Cannot resolve install directory: {e}"));
            *failed += 1;
        }
    }
}

/// 5. Check disk space.
fn check_disk_space(passed: &mut usize, warnings: &mut usize, failed: &mut usize) {
    println!("{}", output::bold("Disk Space:"));
    let env = detect_environment();
    output::kv("Total", format!("{:.1} GB", env.storage_total_gb));
    output::kv("Available", format!("{:.1} GB", env.storage_available_gb));
    output::kv("Environment", env.summary());

    if env.storage_available_gb < MIN_FREE_STORAGE_GB {
        output::error_msg(format!(
            "Insufficient storage (below {MIN_FREE_STORAGE_GB:.1} GB)"
        ));
        *failed += 1;
    } else if env.storage_available_gb < LOW_FREE_STORAGE_GB {
        output::warn_msg(format!("Low storage (below {LOW_FREE_STORAGE_GB:.1} GB)"));
        *warnings += 1;
    } else {
        output::success_msg("Sufficient storage");
        *passed += 1;
    }
}

/// 6. Report the aggregate results.
fn report_results(passed: usize, warnings: usize, failed: usize) {
    output::section_header("Diagnostics Summary");
    output::kv("Passed", output::green(format!("[OK] {passed}")));
    output::kv("Warnings", output::yellow(format!("[WARN] {warnings}")));
    output::kv("Failed", output::red(format!("[FAIL] {failed}")));

    if failed > 0 {
        output::error_msg("Diagnostics completed with failures");
        std::process::exit(1);
    }
    if warnings > 0 {
        output::warn_msg("Diagnostics completed with warnings");
    } else {
        output::success_msg("All diagnostics passed");
    }
}
