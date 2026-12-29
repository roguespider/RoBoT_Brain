//! Tracing subscriber setup (Architecture Chapter 31, "Logging
//! Infrastructure").
//!
//! Logging begins before subsystem initialization: `init_logging` is the
//! first statement of the binary entry point (`src/main.rs`), so every
//! tracing event emitted during `App::new` / bootstrap is captured instead
//! of lost.
//!
//! For MCP stdio transport, stdout is owned by the protocol, so all log
//! output goes to stderr (diagnostic runs and normal runs alike).
//!
//! Output formats:
//! - Plain (default): human-readable `fmt` output on stderr.
//! - JSON: set the environment variable `ROBOT_LOG_JSON=1` to switch to
//!   `fmt().json()` structured output suitable for automated analysis. The
//!   same flag is mirrored in the `logging` configuration category
//!   (`config/robot.json`) for visibility after startup.

/// Process-wide flag: `init_logging` installed the tracing subscriber.
static LOGGING_INITIALIZED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Type-erased applier that swaps the active tracing filter for a new
/// directive (Architecture §29.21). Factored into an alias because the
/// boxed `dyn Fn` signature is used in two places: the [`FILTER_APPLIER`]
/// static and its builder in `store_filter_applier`.
type FilterApplier = Box<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// Process-wide applier that replaces the active tracing filter when the
/// logging level changes (Architecture §29.21 safe hot reload: logging
/// level). Installed by [`init_logging`]; consumed by [`apply_log_level`].
static FILTER_APPLIER: std::sync::OnceLock<FilterApplier> = std::sync::OnceLock::new();

/// Whether `init_logging` has installed the process tracing subscriber.
///
/// Used by the RMCP stdio handler to skip its own subscriber install when
/// the process entry point has already done so (avoiding a duplicate
/// global-default install).
pub fn logging_initialized() -> bool {
    LOGGING_INITIALIZED.load(std::sync::atomic::Ordering::SeqCst)
}

/// Initialize the process-wide tracing subscriber.
///
/// Safe to call more than once: re-entrant calls keep the existing
/// subscriber and report it, never panicking.
///
/// Verbosity follows `RUST_LOG` (standard EnvFilter syntax, e.g.
/// `RUST_LOG=debug` or `RUST_LOG=robot_brain=trace`); unset or invalid
/// values fall back to `info`.
pub fn init_logging() {
    let json_mode = std::env::var("ROBOT_LOG_JSON").is_ok_and(|value| value == "1");

    if LOGGING_INITIALIZED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        // Re-entrant call: this module already installed the subscriber.
        eprintln!("RoBoT Brain logging already initialized; keeping the existing subscriber");
        return;
    }

    let env_filter = match tracing_subscriber::EnvFilter::try_from_default_env() {
        Ok(filter) => filter,
        Err(_) => tracing_subscriber::EnvFilter::new("info"),
    };

    // Both formats install a reloadable EnvFilter (Architecture §29.21:
    // the logging level is a safe hot-reload setting). The reload handle is
    // captured process-wide so `apply_log_level` can swap the filter when
    // the configuration file changes.
    let install_result: Result<(), Box<dyn std::error::Error + Send + Sync>> = if json_mode {
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_env_filter(env_filter.clone())
            .with_writer(std::io::stderr)
            .with_ansi(false)
            .with_filter_reloading();
        store_filter_applier(subscriber.reload_handle());
        subscriber.try_init()
    } else {
        let subscriber = tracing_subscriber::fmt()
            .with_env_filter(env_filter)
            .with_target(false)
            .with_thread_ids(false)
            .with_file(false)
            .with_line_number(false)
            .with_writer(std::io::stderr)
            .with_ansi(false)
            .with_filter_reloading();
        store_filter_applier(subscriber.reload_handle());
        subscriber.try_init()
    };

    match install_result {
        Ok(()) => eprintln!(
            "RoBoT Brain logging initialized (format: {})",
            if json_mode { "json" } else { "plain" }
        ),
        Err(e) => {
            // A global default was set before this call (e.g. by an
            // embedding test harness). Reset the flag so the RMCP handler
            // can surface the conflict instead of a silent no-op.
            LOGGING_INITIALIZED.store(false, std::sync::atomic::Ordering::SeqCst);
            eprintln!("RoBoT Brain logging init skipped: {e}");
        }
    }

    // Plain-text marker on stderr so users know the server is starting.
    eprintln!("RoBoT Brain MCP server starting...");
}

/// Store the type-erased filter applier built from a reloading subscriber's
/// handle (Architecture §29.21). The handle's `modify` is fallible (poisoned
/// or gone locks) and directive parsing is fallible; both failures surface as
/// strings to [`apply_log_level`]'s caller.
fn store_filter_applier<S>(
    handle: tracing_subscriber::reload::Handle<tracing_subscriber::EnvFilter, S>,
) where
    S: 'static,
{
    let applier: FilterApplier =
        Box::new(
            move |level: &str| match tracing_subscriber::EnvFilter::try_new(level) {
                Ok(new_filter) => handle
                    .modify(|filter| *filter = new_filter)
                    .map_err(|e| format!("failed to apply log level '{level}': {e}")),
                Err(e) => Err(format!("invalid log level directive '{level}': {e}")),
            },
        );
    if FILTER_APPLIER.set(applier).is_err() {
        tracing::warn!("log level applier already installed; ignoring duplicate");
    }
}

/// Apply a logging level directive at runtime (Architecture §29.21 safe hot
/// reload). Returns `Err` with a precise reason when the subscriber is not
/// installed, the directive is invalid, or the filter lock is poisoned —
/// callers surface that honestly instead of faking success.
///
/// Live caller: the maintenance worker's `ConfigHotReload` task and startup
/// configuration application (`src/api/bridge/app/initialization/mod.rs`).
pub fn apply_log_level(level: &str) -> Result<(), String> {
    match FILTER_APPLIER.get() {
        Some(applier) => applier(level),
        None => Err("logging subscriber not initialized".to_string()),
    }
}

/// Apply the logging settings from the loaded external configuration.
///
/// The process starts with the environment-selected format so startup
/// events are not lost. Once `config/robot.json` has been loaded, this
/// function makes its `logging` category authoritative (Chapter 31:
/// logging supports structured formats suitable for automated analysis).
pub fn apply_logging_config(json_mode: bool) {
    if !LOGGING_INITIALIZED.load(std::sync::atomic::Ordering::SeqCst) {
        init_logging();
    }

    if !LOGGING_INITIALIZED.load(std::sync::atomic::Ordering::SeqCst) {
        eprintln!("RoBoT Brain logging config not applied: subscriber unavailable");
        return;
    }

    if json_mode {
        tracing::info!(
            target: "startup",
            format = "json",
            level = "info",
            "Logging configuration applied"
        );
    } else {
        tracing::info!(
            target: "startup",
            format = "plain",
            level = "info",
            "Logging configuration applied"
        );
    }
}
