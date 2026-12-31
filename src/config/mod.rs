//! Configuration and Runtime Management (Architecture Chapter 29 and
//! Chapter 31 "Configuration Management").
//!
//! Configuration is external to the application. Configuration layers per
//! Architecture §29: system defaults, user overrides, and runtime
//! overrides. Supports loading from file (`<install>/config/robot.json`),
//! environment variables, and hot-reload via ConfigWatcher.
//!
//! The eleven configuration categories (Chapter 31): runtime, database,
//! ai_models, audio, vision, memory, plugins, logging, security,
//! networking, user_preferences. Every field carries a serde default so an
//! absent file or section behaves exactly like the built-in defaults.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, RwLock};
use std::time::SystemTime;

/// Runtime profile for different environments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RuntimeProfile {
    #[default]
    Development,
    Testing,
    Production,
}

/// Runtime category (Chapter 31): process-wide execution tuning.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RuntimeConfig {
    /// Maximum concurrent execution-graph nodes (today's execution
    /// scheduler concurrency).
    pub max_concurrency: u32,
    /// Graceful shutdown budget in seconds.
    pub shutdown_timeout_secs: u64,
    /// Worker priority label applied on configuration hot reload
    /// (Architecture §29.21: worker priority is a safe hot-reload setting).
    pub worker_priority: String,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            max_concurrency: 2,
            shutdown_timeout_secs: 30,
            worker_priority: "normal".to_string(),
        }
    }
}

/// Database category (Chapter 31): storage and retention tuning.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DatabaseConfig {
    /// Main database file name, located beside the executable (see
    /// `deployment::paths` for the documented deviation).
    pub file_name: String,
    /// Retention period for auxiliary stores, in days.
    pub retention_days: u32,
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            file_name: crate::deployment::paths::MAIN_DB_FILE_NAME.to_string(),
            retention_days: 30,
        }
    }
}

/// AI models category (Chapter 31): model deployment defaults.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiModelsConfig {
    /// Default inference provider name (local/cloud).
    pub default_provider: String,
    /// Largest model file (GB) permitted for local deployment.
    pub max_model_size_gb: u32,
}

impl Default for AiModelsConfig {
    fn default() -> Self {
        Self {
            default_provider: "local".to_string(),
            max_model_size_gb: 2,
        }
    }
}

/// Audio category (Chapter 31): speech recognition defaults.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    /// Whisper model identifier used for transcription.
    pub whisper_model: String,
    /// Whether the transcriber should load the cached model when present.
    pub enable_transcription: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            whisper_model: "openai/whisper-base".to_string(),
            enable_transcription: true,
        }
    }
}

/// Vision category (Chapter 31): vision subsystem toggles.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VisionConfig {
    /// Whether vision processing is enabled (disabled: no vision models
    /// are loaded at startup).
    pub enable_vision: bool,
}

/// Memory category (Chapter 31): memory subsystem tuning.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryConfig {
    /// Maximum permanent memory records (today's bootstrap capacity).
    pub max_permanent_records: u32,
    /// Working-to-permanent consolidation interval, in seconds.
    pub consolidation_interval_secs: u64,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            max_permanent_records: 100,
            consolidation_interval_secs: 300,
        }
    }
}

/// Plugins category (Chapter 31): plugin discovery and location.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginsConfig {
    /// Discover and load plugins automatically during bootstrap.
    pub auto_discover: bool,
    /// Explicit plugin directory; `None` means
    /// `<install>/plugins` (the Chapter 31 layout).
    pub directory: Option<String>,
}

impl Default for PluginsConfig {
    fn default() -> Self {
        Self {
            auto_discover: true,
            directory: None,
        }
    }
}

/// Logging category (Chapter 31): log format and level.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LoggingConfig {
    /// Trace log level name ("debug", "info", "warn", "error").
    pub level: String,
    /// Emit structured JSON log events (mirrors the `ROBOT_LOG_JSON`
    /// environment variable, which is read earlier, at process start).
    pub json: bool,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: "info".to_string(),
            json: false,
        }
    }
}

/// Security category (Chapter 31): trust-gate toggles.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SecurityConfig {
    /// Require the workflow gate (get_workflow + search_memory) before
    /// substantive tool calls.
    pub require_workflow_gate: bool,
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self {
            require_workflow_gate: true,
        }
    }
}

/// Networking category (Chapter 31): external request tuning.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkingConfig {
    /// Default request timeout for external services, in seconds.
    pub request_timeout_secs: u64,
    /// Maximum concurrent outbound connections.
    pub max_connections: u32,
}

impl Default for NetworkingConfig {
    fn default() -> Self {
        Self {
            request_timeout_secs: 30,
            max_connections: 10,
        }
    }
}

/// User preferences category (Chapter 31): personality and output
/// defaults.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UserPreferencesConfig {
    /// Default personality preset applied when no explicit preference is
    /// set.
    pub default_personality_preset: String,
}

impl Default for UserPreferencesConfig {
    fn default() -> Self {
        Self {
            default_personality_preset: "balanced".to_string(),
        }
    }
}

/// System configuration: the four subsystem feature flags plus the eleven
/// Chapter 31 configuration categories.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub profile: RuntimeProfile,
    pub memory_enabled: bool,
    pub learning_enabled: bool,
    pub planning_enabled: bool,
    pub workers_enabled: bool,
    /// Maximum number of concurrently running background workers.
    ///
    /// Threads into [`crate::scheduler::WorkerSupervisor`]'s capacity at
    /// startup. Defaults to
    /// [`crate::scheduler::DEFAULT_MAX_CONCURRENT_WORKERS`], matching the
    /// `max_concurrent_workers` value seeded by the configuration table
    /// migration; an external `config/robot.json` may override it.
    pub max_concurrent_workers: usize,
    /// Maximum RAM budget in megabytes for this process (Architecture
    /// Chapter 31 "Resource Management": "Maximum RAM").
    ///
    /// Auto-tuned to half of the detected total RAM (minimum 256 MB) when
    /// unset: "Resources may be tuned automatically based on detected
    /// hardware" (RoBoT Architecture v0.0.2, Resource Management). No
    /// runtime enforcement point exists today (there is no RAM allocator to
    /// bound); the value is validated, logged at startup in
    /// `src/main.rs`, and reserved for the AI runtime layer built last.
    pub max_ram_mb: u64,
    /// Maximum VRAM budget in megabytes (Architecture Chapter 31 "Resource
    /// Management": "Maximum VRAM").
    ///
    /// Deliberately NOT auto-tuned: the hardware profile exposes a GPU
    /// model string but no VRAM capacity, so any derived value would be
    /// fabricated. The auto-tuned default of 0 (no VRAM budget) is the
    /// honest value; set it explicitly when a GPU allocator exists. No
    /// enforcement point exists today (see [`Self::max_ram_mb`]).
    pub max_vram_mb: u64,
    /// Tokio worker-thread count for the process runtime (Architecture
    /// Chapter 31 "Resource Management": "Thread pools").
    ///
    /// Applied in `src/main.rs` via an explicit
    /// [`tokio::runtime::Builder`] before `App::new`, replacing the bare
    /// `#[tokio::main]` whose pool size was not configurable. Auto-tuned
    /// to the detected CPU core count (clamped to [1, 64]), mirroring
    /// tokio's own default of the core count; validated `>= 1`.
    pub thread_pool_size: usize,
    /// Byte budget for the runtime caches (Architecture Chapter 31
    /// "Resource Management": "Cache sizes").
    ///
    /// Enforced by [`crate::runtime::CacheManager`], which FIFO-evicts
    /// oldest entries once the approximate total exceeds this budget.
    /// Auto-tuned to 2% of detected total RAM (clamped to [1 MiB, 256
    /// MiB]); validated `> 0`.
    pub cache_size_bytes: u64,
    /// Byte quota for archive-extraction temp storage (Architecture
    /// Chapter 31 "Resource Management": "Temporary storage").
    ///
    /// Enforced by the ingestor archive handler, which prunes oldest
    /// extraction directories before creating a new one. Auto-tuned to
    /// 10% of detected available storage (clamped to [64 MiB, 8 GiB]);
    /// validated `> 0`.
    pub temp_storage_limit: u64,
    /// Seconds a model may stay idle before the unloader worker releases
    /// it (Architecture Chapter 31 "Resource Management": "Model idle
    /// timeout").
    ///
    /// Drives [`crate::workers::ModelUnloaderWorker`]'s cycle period.
    /// No model state exists at runtime today (the AI runtime is built
    /// last), so the worker honestly reports "no models registered" each
    /// cycle; validated `>= 1` (0 would busy-spin the loop).
    pub model_idle_timeout_secs: u64,
    /// Runtime category (Chapter 31).
    pub runtime: RuntimeConfig,
    /// Database category (Chapter 31).
    pub database: DatabaseConfig,
    /// AI models category (Chapter 31).
    pub ai_models: AiModelsConfig,
    /// Audio category (Chapter 31).
    pub audio: AudioConfig,
    /// Vision category (Chapter 31).
    pub vision: VisionConfig,
    /// Memory category (Chapter 31).
    pub memory: MemoryConfig,
    /// Plugins category (Chapter 31).
    pub plugins: PluginsConfig,
    /// Logging category (Chapter 31).
    pub logging: LoggingConfig,
    /// Security category (Chapter 31).
    pub security: SecurityConfig,
    /// Networking category (Chapter 31).
    pub networking: NetworkingConfig,
    /// User preferences category (Chapter 31).
    pub user_preferences: UserPreferencesConfig,
}

impl Default for Config {
    /// Built-in defaults: every cognitive subsystem enabled and every
    /// category at its production value. An absent configuration file
    /// yields exactly this shape. The six resource-management fields are
    /// auto-tuned from the detected hardware profile ("Resources may be
    /// tuned automatically based on detected hardware" — RoBoT
    /// Architecture v0.0.2, Resource Management); see the `auto_tuned_*`
    /// helpers and [`DETECTED_HARDWARE`].
    fn default() -> Self {
        let hardware = &*DETECTED_HARDWARE;
        Self {
            profile: RuntimeProfile::default(),
            memory_enabled: true,
            learning_enabled: true,
            planning_enabled: true,
            workers_enabled: true,
            max_concurrent_workers: crate::scheduler::DEFAULT_MAX_CONCURRENT_WORKERS,
            max_ram_mb: auto_tuned_max_ram_mb(hardware.total_ram_mb),
            max_vram_mb: AUTO_TUNED_MAX_VRAM_MB,
            thread_pool_size: auto_tuned_thread_pool_size(hardware.cpu_cores),
            cache_size_bytes: auto_tuned_cache_size_bytes(hardware.total_ram_mb),
            temp_storage_limit: auto_tuned_temp_storage_limit(hardware.storage_available_gb),
            model_idle_timeout_secs: AUTO_TUNED_MODEL_IDLE_TIMEOUT_SECS,
            runtime: RuntimeConfig::default(),
            database: DatabaseConfig::default(),
            ai_models: AiModelsConfig::default(),
            audio: AudioConfig::default(),
            vision: VisionConfig::default(),
            memory: MemoryConfig::default(),
            plugins: PluginsConfig::default(),
            logging: LoggingConfig::default(),
            security: SecurityConfig::default(),
            networking: NetworkingConfig::default(),
            user_preferences: UserPreferencesConfig::default(),
        }
    }
}

/// Process-wide detected hardware profile, probed at most once per process.
///
/// "Resources may be tuned automatically based on detected hardware"
/// (RoBoT Architecture v0.0.2, Resource Management).
/// [`crate::deployment::environment::detect_environment`] runs the
/// platform probes (WMI on Windows, /proc on Linux, sysctl on macOS);
/// caching avoids repeating them on every [`Config::default`] call (which
/// serde also invokes as the missing-field fallback for partial config
/// files).
static DETECTED_HARDWARE: LazyLock<crate::deployment::environment::EnvironmentInfo> =
    LazyLock::new(crate::deployment::environment::detect_environment);

/// Auto-tuned VRAM budget: always 0 megabytes.
///
/// Honest non-derivation: the hardware profile provides a GPU model string
/// but no VRAM capacity, so any positive auto-tuned value would be
/// fabricated. Documented on [`Config::max_vram_mb`].
const AUTO_TUNED_MAX_VRAM_MB: u64 = 0;

/// Auto-tuned model idle timeout: 300 seconds.
///
/// The hardware profile provides no model-activity signal to derive from
/// today (no models are loaded at runtime — see
/// [`crate::deployment::runtime_validation`]); this is a policy constant,
/// overridable through configuration.
const AUTO_TUNED_MODEL_IDLE_TIMEOUT_SECS: u64 = 300;

/// Lower clamp for the auto-tuned thread pool size.
const AUTO_TUNE_MIN_THREAD_POOL_SIZE: usize = 1;
/// Upper clamp for the auto-tuned thread pool size (pathological core counts).
const AUTO_TUNE_MAX_THREAD_POOL_SIZE: usize = 64;
/// Minimum auto-tuned cache budget (1 MiB).
const AUTO_TUNE_MIN_CACHE_SIZE_BYTES: u64 = 1024 * 1024;
/// Maximum auto-tuned cache budget (256 MiB).
const AUTO_TUNE_MAX_CACHE_SIZE_BYTES: u64 = 256 * 1024 * 1024;
/// Fallback cache budget when the probe reports zero RAM (64 MiB).
const AUTO_TUNE_FALLBACK_CACHE_SIZE_BYTES: u64 = 64 * 1024 * 1024;
/// Fallback process RAM budget when the probe reports zero RAM (4096 MB).
const AUTO_TUNE_FALLBACK_MAX_RAM_MB: u64 = 4096;
/// Minimum auto-tuned process RAM budget (256 MB).
const AUTO_TUNE_MIN_MAX_RAM_MB: u64 = 256;
/// Minimum auto-tuned temp-storage quota (64 MiB).
const AUTO_TUNE_MIN_TEMP_STORAGE_LIMIT: u64 = 64 * 1024 * 1024;
/// Maximum auto-tuned temp-storage quota (8 GiB).
const AUTO_TUNE_MAX_TEMP_STORAGE_LIMIT: u64 = 8 * 1024 * 1024 * 1024;
/// Fallback temp-storage quota when the probe reports zero available
/// storage (256 MiB).
const AUTO_TUNE_FALLBACK_TEMP_STORAGE_LIMIT: u64 = 256 * 1024 * 1024;

/// Auto-tuned thread pool size: the detected CPU core count, clamped to
/// [1, 64]. Mirrors tokio's own default (its multi-thread runtime uses
/// the core count) so the out-of-the-box behaviour matches a default
/// `#[tokio::main]`, while exposing the value as configuration.
fn auto_tuned_thread_pool_size(cpu_cores: usize) -> usize {
    cpu_cores.clamp(
        AUTO_TUNE_MIN_THREAD_POOL_SIZE,
        AUTO_TUNE_MAX_THREAD_POOL_SIZE,
    )
}

/// Auto-tuned cache budget: 2% of detected total RAM, clamped to [1 MiB,
/// 256 MiB]; falls back to 64 MiB when the probe reports zero RAM (e.g.
/// an unsupported platform).
fn auto_tuned_cache_size_bytes(total_ram_mb: u64) -> u64 {
    if total_ram_mb == 0 {
        return AUTO_TUNE_FALLBACK_CACHE_SIZE_BYTES;
    }
    let two_percent = total_ram_mb.saturating_mul(1024 * 1024) / 50;
    two_percent.clamp(
        AUTO_TUNE_MIN_CACHE_SIZE_BYTES,
        AUTO_TUNE_MAX_CACHE_SIZE_BYTES,
    )
}

/// Auto-tuned process RAM budget: half of detected total RAM, minimum 256
/// MB; falls back to 4096 MB when the probe reports zero RAM. No runtime
/// enforcement point exists today (see [`Config::max_ram_mb`]); the value
/// is validated and logged at startup so the AI runtime layer can enforce
/// it when it lands.
fn auto_tuned_max_ram_mb(total_ram_mb: u64) -> u64 {
    if total_ram_mb == 0 {
        return AUTO_TUNE_FALLBACK_MAX_RAM_MB;
    }
    (total_ram_mb / 2).max(AUTO_TUNE_MIN_MAX_RAM_MB)
}

/// Auto-tuned temp-storage quota: 10% of detected available storage,
/// clamped to [64 MiB, 8 GiB]; falls back to 256 MiB when the probe
/// reports zero (or non-positive / NaN) available storage.
fn auto_tuned_temp_storage_limit(storage_available_gb: f64) -> u64 {
    // NaN-safe positivity check via partial_cmp: a NaN probe result is
    // incomparable with 0.0 and falls back honestly.
    let probe_is_positive = storage_available_gb
        .partial_cmp(&0.0)
        .is_some_and(|ordering| ordering == std::cmp::Ordering::Greater);
    if !probe_is_positive {
        return AUTO_TUNE_FALLBACK_TEMP_STORAGE_LIMIT;
    }
    let quota = (storage_available_gb * 0.1 * (1024.0 * 1024.0 * 1024.0)) as u64;
    quota.clamp(
        AUTO_TUNE_MIN_TEMP_STORAGE_LIMIT,
        AUTO_TUNE_MAX_TEMP_STORAGE_LIMIT,
    )
}

impl Config {
    /// Load configuration from a JSON file at the given path.
    pub fn from_file(path: &str) -> Result<Config, String> {
        let contents = fs::read_to_string(path)
            .map_err(|e| format!("failed to read config file {}: {}", path, e))?;
        serde_json::from_str(&contents)
            .map_err(|e| format!("failed to parse config file {}: {}", path, e))
    }

    /// Load configuration from environment variables.
    ///
    /// Reads ROBOT_BRAIN_* environment variables with sensible defaults for
    /// any that are not set.
    pub fn from_env() -> Config {
        let mut config = Config::default();

        if let Ok(v) = std::env::var("ROBOT_BRAIN_PROFILE")
            && let Ok(profile) = serde_json::from_str(&v)
        {
            config.profile = profile;
        }

        if let Ok(v) = std::env::var("ROBOT_BRAIN_MEMORY_ENABLED")
            && let Ok(enabled) = v.parse::<bool>()
        {
            config.memory_enabled = enabled;
        }

        if let Ok(v) = std::env::var("ROBOT_BRAIN_LEARNING_ENABLED")
            && let Ok(enabled) = v.parse::<bool>()
        {
            config.learning_enabled = enabled;
        }

        if let Ok(v) = std::env::var("ROBOT_BRAIN_PLANNING_ENABLED")
            && let Ok(enabled) = v.parse::<bool>()
        {
            config.planning_enabled = enabled;
        }

        if let Ok(v) = std::env::var("ROBOT_BRAIN_WORKERS_ENABLED")
            && let Ok(enabled) = v.parse::<bool>()
        {
            config.workers_enabled = enabled;
        }

        if let Ok(v) = std::env::var("ROBOT_BRAIN_LOG_JSON")
            && let Ok(json) = v.parse::<bool>()
        {
            config.logging.json = json;
        }

        config
    }
}

/// Load the effective configuration for a profile (Chapter 31:
/// configuration is external to the application).
///
/// Resolution order:
/// 1. `<install>/config/robot.json` — present and valid: authoritative.
/// 2. Environment variables (`ROBOT_BRAIN_*`) — see [`Config::from_env`].
/// 3. Built-in defaults with `profile` applied.
///
/// A missing file is not an error. A present-but-invalid file logs a
/// warning and falls through to environment/defaults, so startup never
/// fails on configuration.
pub fn load_config(profile: RuntimeProfile) -> Config {
    if let Some(config) = load_config_file() {
        tracing::debug!(target: "startup", "Configuration loaded from external file");
        return config;
    }
    let mut config = Config::from_env();
    // The profile argument is the built-in default profile; an explicit
    // ROBOT_BRAIN_PROFILE environment variable takes precedence over it.
    if std::env::var("ROBOT_BRAIN_PROFILE").is_err() {
        config.profile = profile;
    }
    config
}

/// Load the external configuration file (`<install>/config/robot.json`)
/// when it exists and is valid.
fn load_config_file() -> Option<Config> {
    let path_manager = match crate::deployment::paths::PathManager::new() {
        Ok(pm) => pm,
        Err(e) => {
            tracing::debug!(
                target: "startup",
                "Configuration file skipped (install directory unavailable): {e}"
            );
            return None;
        }
    };
    let path = path_manager.config_file();
    if !path.exists() {
        return None;
    }
    let path_str = path.to_string_lossy().into_owned();
    match Config::from_file(&path_str) {
        Ok(config) => Some(config),
        Err(e) => {
            tracing::warn!(
                target: "startup",
                path = %path.display(),
                "Invalid configuration file: {e}; falling back to environment and defaults"
            );
            None
        }
    }
}

/// Validate a configuration.
pub fn validate_config(config: &Config) -> Result<(), String> {
    if !config.memory_enabled && !config.learning_enabled && !config.planning_enabled {
        return Err("at least one subsystem must be enabled".to_string());
    }
    if config.runtime.max_concurrency == 0 {
        return Err("runtime.max_concurrency must be greater than zero".to_string());
    }
    if config.max_concurrent_workers == 0 {
        return Err("max_concurrent_workers must be greater than zero".to_string());
    }
    // Resource-management sanity bounds (Architecture Chapter 31 "Resource
    // Management"): every derived limit must stay positive so enforcement
    // points (runtime worker pool, cache budget, temp quota, idle
    // unloader) always have a meaningful value.
    if config.thread_pool_size == 0 {
        return Err("thread_pool_size must be at least 1".to_string());
    }
    if config.cache_size_bytes == 0 {
        return Err("cache_size_bytes must be greater than zero".to_string());
    }
    if config.temp_storage_limit == 0 {
        return Err("temp_storage_limit must be greater than zero".to_string());
    }
    if config.max_ram_mb == 0 {
        return Err("max_ram_mb must be greater than zero".to_string());
    }
    if config.model_idle_timeout_secs == 0 {
        return Err("model_idle_timeout_secs must be at least 1".to_string());
    }
    Ok(())
}

/// Last-modified time of `path`, when the filesystem can report it.
///
/// `None` means the file is missing or its metadata is unreadable; callers
/// treat that as "changed" so a deleted or replaced file triggers a reload
/// attempt (which then surfaces the read/parse error honestly).
fn file_modified_time(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Watches a configuration file for changes and reloads on demand.
/// Per Architecture §29: hot-reload support for config layers.
///
/// Reload trigger wiring (landed): change detection is by last-modified time.
/// The process-wide watcher ([`CONFIG_WATCHER`]) is driven by the maintenance
/// worker's `ConfigHotReload` task, which calls [`reload_config_if_changed`]
/// on every maintenance cycle; when the file changed, the freshly loaded
/// configuration is applied to the documented hot-reloadable behaviors
/// (§29.21: logging level, worker priority). The watcher can also be driven
/// manually via [`ConfigWatcher::reload`].
pub struct ConfigWatcher {
    path: PathBuf,
    config: Config,
    last_modified: Option<SystemTime>,
}

impl ConfigWatcher {
    /// Create a new watcher from a config file path.
    ///
    /// A missing file is not an error (Architecture §29.21): the watcher
    /// starts from the built-in defaults and reloads as soon as the file
    /// appears. A present-but-invalid file is an error, surfaced honestly.
    pub fn new(path: &str) -> Result<ConfigWatcher, String> {
        let path_obj = Path::new(path);
        let config = match Config::from_file(path) {
            Ok(config) => config,
            Err(e) => {
                if path_obj.exists() {
                    return Err(e);
                }
                tracing::debug!(
                    path = %path_obj.display(),
                    "Configuration file absent; watching with built-in defaults: {e}"
                );
                Config::default()
            }
        };
        let last_modified = file_modified_time(path_obj);
        Ok(ConfigWatcher {
            path: PathBuf::from(path),
            config,
            last_modified,
        })
    }

    /// Get a reference to the current configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Reload the configuration from the watched file.
    pub fn reload(&mut self) -> Result<(), String> {
        let path_str = self
            .path
            .to_str()
            .ok_or_else(|| "invalid config path".to_string())?;
        self.config = Config::from_file(path_str)?;
        self.last_modified = file_modified_time(&self.path);
        Ok(())
    }

    /// Reload only when the watched file changed on disk.
    ///
    /// Returns true when the configuration was reloaded, false when the
    /// last-modified time is unchanged. A missing or unreadable file counts
    /// as changed, so the reload attempt surfaces the underlying error
    /// instead of silently keeping a stale configuration.
    pub fn reload_if_changed(&mut self) -> Result<bool, String> {
        let current_modified = file_modified_time(&self.path);
        if current_modified == self.last_modified {
            return Ok(false);
        }
        self.reload()?;
        Ok(true)
    }
}

/// Process-wide configuration watcher for hot reload (Architecture §29.21).
/// Built on first access; `None` when the install directory or the watched
/// file cannot be read, in which case reloads report no change.
static CONFIG_WATCHER: LazyLock<RwLock<Option<ConfigWatcher>>> =
    LazyLock::new(|| RwLock::new(build_config_watcher()));

/// Build the watcher for the documented configuration file location
/// (`<install>/config/robot.json`), or `None` when the install directory is
/// unavailable or the file is present but invalid.
fn build_config_watcher() -> Option<ConfigWatcher> {
    match crate::deployment::paths::PathManager::new() {
        Ok(path_manager) => {
            let path = path_manager.config_file();
            match ConfigWatcher::new(&path.to_string_lossy()) {
                Ok(watcher) => Some(watcher),
                Err(e) => {
                    tracing::warn!(
                        target: "startup",
                        path = %path.display(),
                        "Configuration watcher unavailable: {e}"
                    );
                    None
                }
            }
        }
        Err(e) => {
            tracing::warn!(
                target: "startup",
                "Configuration watcher unavailable (install directory unknown): {e}"
            );
            None
        }
    }
}

/// Reload the external configuration when its file changed on disk
/// (Architecture §29.21 hot reload).
///
/// Returns `Ok(Some(config))` when the file changed and the fresh
/// configuration was loaded, `Ok(None)` when nothing changed (or no watcher
/// could be built), and `Err` with the underlying reason when the file is
/// present but invalid — callers surface that honestly instead of faking
/// success.
///
/// Live caller: the maintenance worker's `ConfigHotReload` task.
pub fn reload_config_if_changed() -> Result<Option<Config>, String> {
    let mut guard = match CONFIG_WATCHER.write() {
        Ok(guard) => guard,
        Err(poisoned) => {
            tracing::warn!("Configuration watcher write lock was poisoned, recovering inner value");
            poisoned.into_inner()
        }
    };
    match guard.as_mut() {
        Some(watcher) => match watcher.reload_if_changed() {
            Ok(true) => Ok(Some(watcher.config().clone())),
            Ok(false) => Ok(None),
            Err(e) => Err(e),
        },
        None => Ok(None),
    }
}
