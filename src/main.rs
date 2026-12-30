// src/main.rs — RoBoT Brain MCP Server binary entry point
//
// This is the process entry point that starts the MCP server with stdio transport.
// The server implements MCP Protocol 2025-03-26 for AI agent communication.

use robot_brain::api::bridge::app::App;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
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
}
