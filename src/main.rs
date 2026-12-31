// src/main.rs — RoBoT Brain MCP Server binary entry point
//
// This is the process entry point that starts the MCP server with stdio transport.
// The server implements MCP Protocol 2025-03-26 for AI agent communication.

use robot_brain::api::bridge::app::App;

fn main() -> anyhow::Result<()> {
    // Attach to the parent console on Windows BEFORE initializing logging so
    // the logging infrastructure binds to valid stdio handles when the server
    // is spawned by a GUI process without a console (Architecture Chapter 31,
    // deployment). No-op on other platforms.
    #[cfg(target_os = "windows")]
    robot_brain::api::bridge::windows_console::attach_console();

    // Initialize logging FIRST (Architecture Chapter 31, "Logging
    // Infrastructure"): logging begins before subsystem initialization so
    // every tracing event during App::new and bootstrap is captured.
    robot_brain::api::bridge::logging::init_logging();

    // Resource management (Architecture Chapter 31 "Resource Management":
    // "Resources may be tuned automatically based on detected hardware").
    // The configuration is loaded here — before the runtime exists — so
    // `thread_pool_size` shapes the tokio worker pool at the earliest honest
    // point. App::new loads the configuration again for the subsystems; both
    // loads read the same external file, so the values agree. The `.max(1)`
    // guard keeps runtime construction valid for an unvalidated load; the
    // bootstrap validation rejects a zero value with a clear error.
    let config = robot_brain::config::load_config(robot_brain::config::RuntimeProfile::default());
    let worker_threads = config.thread_pool_size.max(1);
    tracing::info!(
        target: "startup",
        worker_threads,
        max_ram_mb = config.max_ram_mb,
        max_vram_mb = config.max_vram_mb,
        cache_size_bytes = config.cache_size_bytes,
        temp_storage_limit = config.temp_storage_limit,
        model_idle_timeout_secs = config.model_idle_timeout_secs,
        "Resource management profile: tokio runtime worker_threads from thread_pool_size configuration"
    );

    // Explicit multi-thread runtime with the configured worker-thread count
    // (replaces the bare `#[tokio::main]`, whose pool size could not be
    // configured; tokio's own default is the core count, which the
    // auto-tuned `thread_pool_size` mirrors).
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(worker_threads)
        .enable_all()
        .build()?;

    runtime.block_on(async {
        // Explicit CLI subcommands (Architecture Chapter 31 - Deployment):
        // `robot diagnose` runs deployment diagnostics and exits. With no
        // arguments the MCP server starts as usual.
        let args: Vec<String> = std::env::args().collect();
        if let Some(command) = args.get(1) {
            match command.as_str() {
                "diagnose" => {
                    robot_brain::bootstrap::commands::diagnose::run()?;
                    return Ok(());
                }
                other => {
                    eprintln!("[WARN] Unknown CLI argument: {other}; starting MCP server");
                }
            }
        }

        // Initialize the application (database, core infrastructure, engines)
        let app = App::new().await?;

        // Run the MCP server (blocks until process is terminated)
        app.run().await?;

        Ok(())
    })
}
