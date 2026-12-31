//! Startup runtime validation gate (Architecture Chapter 31, "Runtime
//! Validation").
//!
//! Doc basis: `robot_architecture/RoBoT Architecture v0.0.2.md` lines
//! 23612-23625:
//!
//! ```text
//! Before entering operational mode, deployment validates:
//!   * Configuration            -> check_configuration
//!   * Database integrity       -> check_database_integrity
//!   * AI models                -> check_ai_models
//!   * Plugins                  -> check_plugins
//!   * Required directories      -> check_required_directories
//!   * File permissions          -> check_file_permissions
//!   * Hardware compatibility    -> check_hardware
//!   * Runtime dependencies      -> check_runtime_dependencies
//! Only validated systems enter the Ready state.
//! ```
//!
//! [`validate_runtime`] runs all eight checks at the top of `App::run`
//! (src/api/bridge/app/initialization/mod.rs), before the deployment
//! bootstrap pass and before `run_stdio_server` begins serving. Any failed
//! check returns an error naming the failing item and its diagnostic, which
//! makes startup fatal: the process aborts with a non-zero exit code and
//! never enters the Ready state.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use anyhow::{Result, anyhow};

use crate::config::{Config, validate_config};
use crate::database::sqlite::SqliteDatabase;
use crate::deployment::environment::detect_environment;
use crate::deployment::paths::PathManager;
use crate::deployment::plugins::STATE_FILE;
use crate::runtime::model_validation::{ValidationOptions, validate_model};

/// Minimum CPU core count required to enter the Ready state.
///
/// Derived from existing project logic, not invention:
/// - `derive_runtime_tier`
///   (src/scheduler/cooboploop/hardware/mod.rs L196-205) defines the
///   "minimal"/"lightweight"/"standard" tiers with boundaries at
///   `available_compute_units` 4.0 and compute pressure 0.8. The existence
///   of the minimal and lightweight tiers proves the code supports machines
///   below the 4.0 boundary, so 4.0 is a performance boundary, not a
///   viability minimum.
/// - The viability floor the tier logic implies is "some compute exists":
///   `detect_profile` (src/scheduler/cooboploop/hardware/probes.rs
///   L460-462) floors the core count at 1 (`available_parallelism()`
///   failure maps to 1), i.e. the project's own minimum is one core.
/// - `robot_architecture/CoObOpLoop.md` section 12 (L448-485) defines no
///   numeric minimums, so the minimums come from the code thresholds above.
const MIN_CPU_CORES: usize = 1;

/// Minimum free storage (GB) required to enter the Ready state.
///
/// Derived from the project's own deployment minimum:
/// `MIN_FREE_STORAGE_GB` in src/bootstrap/commands/diagnose.rs L13-14
/// ("Minimum free storage (GB) below which diagnostics report a failure").
/// The same viability threshold gates startup here so the Ready state and
/// the explicit `robot diagnose` command agree on what is sufficient.
const MIN_FREE_STORAGE_GB: f64 = 1.0;

/// Name of the transient probe file used to prove a directory is writable.
const WRITABILITY_PROBE_FILE: &str = "robot_brain_runtime_validation_probe.tmp";

/// Contents written to the writability probe file.
const WRITABILITY_PROBE_CONTENT: &[u8] = b"robot_brain runtime validation probe";

/// Run all eight Chapter 31 runtime validation checks.
///
/// Returns `Ok(())` only when every check passes; the system may then enter
/// the Ready state. On failure the returned error names the failing check
/// and carries its diagnostic (each check also logs under the `startup`
/// target before the error is returned).
///
/// # Inputs
///
/// - `config`: the external configuration loaded at startup (Chapter 31:
///   configuration is external to the application; it is validated, not
///   reloaded here).
/// - `database`: the live [`SqliteDatabase`] beside the executable; its
///   connections are used for the `PRAGMA integrity_check` and the
///   read-only dependency probe.
pub fn validate_runtime(config: &Config, database: &SqliteDatabase) -> Result<()> {
    let paths = PathManager::new().map_err(|e| {
        fail(
            "required directories",
            format!("cannot resolve install directory: {e}"),
        )
    })?;

    check_configuration(config)?;
    check_database_integrity(database)?;
    check_ai_models(&paths)?;
    check_plugins(&paths)?;
    check_required_directories(&paths)?;
    check_file_permissions(database, &paths)?;
    check_hardware()?;
    check_runtime_dependencies(database, &paths)?;

    tracing::info!(
        target: "startup",
        "Runtime validation: all 8 deployment checks passed - system may enter the Ready state"
    );
    Ok(())
}

/// Build the error for a failed validation item, log it under the `startup`
/// target, and return it. Keeps every check's failure path uniform: one
/// error line naming the item and its diagnostic.
fn fail(item: &str, diagnostic: String) -> anyhow::Error {
    let err = anyhow!("runtime validation [{item}]: {diagnostic}");
    tracing::error!(target: "startup", "{err}");
    err
}

/// Doc bullet "Configuration": validate the loaded configuration with the
/// crate's real validator (`crate::config::validate_config`,
/// src/config/mod.rs L415), the same function the bootstrap ConfigInit and
/// HealthChecksInit steps use.
fn check_configuration(config: &Config) -> Result<()> {
    match validate_config(config) {
        Ok(()) => {
            tracing::info!(
                target: "startup",
                "Runtime validation [configuration]: valid (profile={:?}, memory={}, learning={}, planning={}, workers={})",
                config.profile,
                config.memory_enabled,
                config.learning_enabled,
                config.planning_enabled,
                config.workers_enabled
            );
            Ok(())
        }
        Err(e) => Err(fail("configuration", format!("invalid configuration: {e}"))),
    }
}

/// Doc bullet "Database integrity": run `PRAGMA integrity_check` against the
/// live database, following the pattern in
/// `MaintenanceWorker::task_integrity_check`
/// (src/workers/maintenance_worker.rs L452-463) and
/// `BackupManager::integrity_report` (src/deployment/backup.rs L275-280).
/// A database that reports anything other than `ok` is corrupt: the error
/// carries the pragma output as the diagnostic and startup aborts.
fn check_database_integrity(database: &SqliteDatabase) -> Result<()> {
    let db_path = database.path();
    let conn = database.connection().map_err(|e| {
        fail(
            "database integrity",
            format!("cannot open database {}: {e}", db_path.display()),
        )
    })?;
    let mut stmt = conn.prepare("PRAGMA integrity_check").map_err(|e| {
        fail(
            "database integrity",
            format!(
                "cannot prepare integrity check on {}: {e}",
                db_path.display()
            ),
        )
    })?;
    let report: String = stmt.query_row([], |row| row.get(0)).map_err(|e| {
        fail(
            "database integrity",
            format!("integrity check query failed on {}: {e}", db_path.display()),
        )
    })?;
    if report == "ok" {
        tracing::info!(
            target: "startup",
            "Runtime validation [database integrity]: PRAGMA integrity_check reported ok ({})",
            db_path.display()
        );
        Ok(())
    } else {
        Err(fail(
            "database integrity",
            format!(
                "PRAGMA integrity_check reported: {report} ({})",
                db_path.display()
            ),
        ))
    }
}

/// Doc bullet "AI models": verify the model state that actually exists on
/// disk today.
///
/// `ModelRegistry` (src/runtime/model_registry.rs) is an in-memory registry
/// with no production instance at startup (it is only defined and
/// re-exported in src/runtime/mod.rs), so the real model state is the
/// on-disk `models/` layout owned by [`PathManager`]. This check scans that
/// layout with the same classification the explicit `robot diagnose` command
/// uses (`check_models`, src/bootstrap/commands/diagnose.rs L94-141):
/// weight files (safetensors/gguf/bin/onnx/pt) and model directories
/// (config.json + model.safetensors). Every discovered artifact is validated
/// with the crate's real validator
/// (`crate::runtime::model_validation::validate_model`); a failed artifact
/// is fatal. An empty layout is a valid local-first state (the AI runtime
/// layer is built last per AGENTS.md) and is logged, never fatal.
fn check_ai_models(paths: &PathManager) -> Result<()> {
    let models_dir = paths.models_dir();
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(entries) = fs::read_dir(&models_dir) {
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
                candidates.push(path.to_string_lossy().into_owned());
            }
        }
    }
    candidates.sort();

    let options = ValidationOptions::default();
    let mut failures: Vec<String> = Vec::new();
    for candidate in &candidates {
        let result = validate_model(candidate, &options);
        for warning in &result.warnings {
            tracing::warn!(
                target: "startup",
                "Runtime validation [AI models]: model artifact {candidate}: {warning}"
            );
        }
        if !result.valid {
            failures.push(format!("{candidate}: {}", result.errors.join("; ")));
        }
    }

    if failures.is_empty() {
        tracing::info!(
            target: "startup",
            "Runtime validation [AI models]: {} local model artifact(s) validated; an empty registry is a valid local-first state (AI runtime lands last per AGENTS.md)",
            candidates.len()
        );
        Ok(())
    } else {
        let detail = failures.join(" | ");
        Err(fail(
            "AI models",
            format!(
                "{} model artifact(s) failed validation: {detail}",
                failures.len()
            ),
        ))
    }
}

/// Doc bullet "Plugins": verify the persisted plugin enablement state file
/// (`plugins_state.json`, name centralized in
/// [`crate::deployment::plugins::STATE_FILE`], src/deployment/plugins.rs
/// L20) inside the plugins directory is consistent: present-and-malformed or
/// unparseable is fatal with the parse diagnostic; absent is a valid
/// "no plugins installed" state and is logged.
fn check_plugins(paths: &PathManager) -> Result<()> {
    let state_path = paths.plugins_dir().join(STATE_FILE);
    if !state_path.exists() {
        tracing::info!(
            target: "startup",
            "Runtime validation [plugins]: no plugin state file ({} - no plugins installed); valid local-first state",
            state_path.display()
        );
        return Ok(());
    }
    let raw = match fs::read_to_string(&state_path) {
        Ok(raw) => raw,
        Err(e) => {
            return Err(fail(
                "plugins",
                format!(
                    "cannot read plugin state file {}: {e}",
                    state_path.display()
                ),
            ));
        }
    };
    let state: HashMap<String, bool> = match serde_json::from_str(&raw) {
        Ok(state) => state,
        Err(e) => {
            return Err(fail(
                "plugins",
                format!(
                    "plugin state file {} is malformed (expected a JSON object mapping plugin names to booleans): {e}",
                    state_path.display()
                ),
            ));
        }
    };
    let enabled_count = state.values().filter(|is_enabled| **is_enabled).count();
    tracing::info!(
        target: "startup",
        "Runtime validation [plugins]: plugin state file consistent ({} entries, {} enabled)",
        state.len(),
        enabled_count
    );
    Ok(())
}

/// Doc bullet "Required directories": ensure the PathManager-owned install
/// directories exist, creating any that are missing. Reuses
/// [`PathManager::create_all`] (src/deployment/paths.rs L216-251), the
/// project's single source of truth for the Chapter 31 layout; it is
/// idempotent and names the failing path in its error.
fn check_required_directories(paths: &PathManager) -> Result<()> {
    paths.create_all().map_err(|e| {
        fail(
            "required directories",
            format!("cannot ensure deployment directory layout: {e}"),
        )
    })?;
    tracing::info!(
        target: "startup",
        "Runtime validation [required directories]: deployment layout ensured at {}",
        paths.install_dir().display()
    );
    Ok(())
}

/// Doc bullet "File permissions": verify the database file and the external
/// configuration file are accessible. Uses real filesystem probes only:
/// `fs::metadata` for existence and the read-only attribute, and an open
/// probe for readability (no chmod attempts, per the honest-probe rule).
/// The database file must not carry the read-only attribute: WAL-mode
/// SQLite requires write access, so a read-only database is fatal. The
/// configuration file is optional (the system runs on environment and
/// defaults without it); when present it must be readable, and its
/// read-only attribute is reported, not rejected (a read-only config is
/// perfectly usable).
fn check_file_permissions(database: &SqliteDatabase, paths: &PathManager) -> Result<()> {
    let db_path = database.path();
    let db_meta = probe_file_access(db_path, "database file")?;
    if db_meta.permissions().readonly() {
        return Err(fail(
            "file permissions",
            format!(
                "database file {} carries the read-only attribute; WAL-mode SQLite requires write access",
                db_path.display()
            ),
        ));
    }

    let config_path = paths.config_file();
    if config_path.exists() {
        let config_meta = probe_file_access(&config_path, "config file")?;
        if config_meta.permissions().readonly() {
            tracing::info!(
                target: "startup",
                "Runtime validation [file permissions]: config file {} is read-only (accessible; not rejected)",
                config_path.display()
            );
        }
    } else {
        tracing::info!(
            target: "startup",
            "Runtime validation [file permissions]: external config file {} absent; running on environment and defaults (valid)",
            config_path.display()
        );
    }

    tracing::info!(
        target: "startup",
        "Runtime validation [file permissions]: database file {} accessible and writable",
        db_path.display()
    );
    Ok(())
}

/// Probe that `path` exists and is readable (open probe), returning its
/// metadata. Failure returns an error naming `item` and the path.
fn probe_file_access(path: &Path, item: &str) -> Result<fs::Metadata> {
    let meta = fs::metadata(path).map_err(|e| {
        fail(
            "file permissions",
            format!("cannot read metadata of {item} {}: {e}", path.display()),
        )
    })?;
    fs::File::open(path).map_err(|e| {
        fail(
            "file permissions",
            format!("{item} {} is not readable: {e}", path.display()),
        )
    })?;
    Ok(meta)
}

/// Doc bullet "Hardware compatibility": compare the detected environment
/// against the minimum requirements derived from existing project logic.
///
/// Minimums and their sources:
/// - [`MIN_CPU_CORES`] = 1: the floor implied by `derive_runtime_tier`'s
///   tier boundaries (4.0 available compute units separates "standard" from
///   the "minimal"/"lightweight" tiers the code explicitly supports) and by
///   `detect_profile`'s core-count floor (`available_parallelism()`
///   failure maps to 1).
/// - [`MIN_FREE_STORAGE_GB`] = 1.0: the project's own deployment minimum
///   (`MIN_FREE_STORAGE_GB`, src/bootstrap/commands/diagnose.rs L13-14).
///
/// Below-minimum measurements abort startup with measured vs required
/// values in the diagnostic.
fn check_hardware() -> Result<()> {
    let env = detect_environment();
    tracing::info!(
        target: "startup",
        "Runtime validation [hardware compatibility]: environment detected: {}",
        env.summary()
    );
    if env.cpu_cores < MIN_CPU_CORES {
        return Err(fail(
            "hardware compatibility",
            format!(
                "measured cpu_cores={} below minimum {} (source: derive_runtime_tier tier thresholds, src/scheduler/cooboploop/hardware/mod.rs L196-205)",
                env.cpu_cores, MIN_CPU_CORES
            ),
        ));
    }
    if env.storage_available_gb < MIN_FREE_STORAGE_GB {
        return Err(fail(
            "hardware compatibility",
            format!(
                "measured free storage {:.1} GB below minimum {MIN_FREE_STORAGE_GB:.1} GB (source: MIN_FREE_STORAGE_GB, src/bootstrap/commands/diagnose.rs L13-14)",
                env.storage_available_gb
            ),
        ));
    }
    tracing::info!(
        target: "startup",
        "Runtime validation [hardware compatibility]: meets minimum requirements (cores={}>={}, free storage={:.1}>={:.1} GB)",
        env.cpu_cores,
        MIN_CPU_CORES,
        env.storage_available_gb,
        MIN_FREE_STORAGE_GB
    );
    Ok(())
}

/// Doc bullet "Runtime dependencies": verify what the process actually
/// depends on at runtime:
///
/// - the database engine is usable for writes (the file does not carry the
///   read-only attribute; engine functionality itself is proven by
///   [`check_database_integrity`]);
/// - the temp directory is writable (create + delete a probe file);
/// - the install directory is writable (create + delete a probe file).
///
/// Failure names the dependency and the failing path.
fn check_runtime_dependencies(database: &SqliteDatabase, paths: &PathManager) -> Result<()> {
    let db_path = database.path();
    let db_meta = fs::metadata(db_path).map_err(|e| {
        fail(
            "runtime dependencies",
            format!(
                "database engine file {} not accessible: {e}",
                db_path.display()
            ),
        )
    })?;
    if db_meta.permissions().readonly() {
        return Err(fail(
            "runtime dependencies",
            format!(
                "database engine file {} carries the read-only attribute; the process depends on write access",
                db_path.display()
            ),
        ));
    }

    probe_directory_writable(&paths.temp_dir(), "temp directory")?;
    probe_directory_writable(paths.install_dir(), "install directory")?;

    tracing::info!(
        target: "startup",
        "Runtime validation [runtime dependencies]: database engine writable, temp directory writable, install directory writable"
    );
    Ok(())
}

/// Prove `dir` is writable by creating and then deleting a probe file.
/// Failure returns an error naming `dependency` and the probe path.
fn probe_directory_writable(dir: &Path, dependency: &str) -> Result<()> {
    let probe_path = dir.join(WRITABILITY_PROBE_FILE);
    fs::write(&probe_path, WRITABILITY_PROBE_CONTENT).map_err(|e| {
        fail(
            "runtime dependencies",
            format!(
                "{dependency} not writable: cannot create probe file {}: {e}",
                probe_path.display()
            ),
        )
    })?;
    fs::remove_file(&probe_path).map_err(|e| {
        fail(
            "runtime dependencies",
            format!(
                "{dependency} probe file {} could not be removed after creation: {e}",
                probe_path.display()
            ),
        )
    })?;
    Ok(())
}
