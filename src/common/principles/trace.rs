//! Architecture trace persistence — records traces for the architecture
//! acceptance gate (Chapter 24, §24.8 "Trace Before Changing").
//!
//! Every rejected contribution gets an `architecture_trace` row so the
//! decision can be audited later.  Accepted contributions also get a trace
//! row so the architecture alignment can be replayed.

use anyhow::Result;
use rusqlite::params;
use std::sync::Arc;

use crate::database::queries::architecture_trace::insert_architecture_trace;
use crate::database::sqlite::SqliteDatabase;

/// Record an architecture trace entry.
///
/// Called from the contribution acceptance gate whenever an action is
/// evaluated against the architecture rules.
pub async fn record_trace(
    db: &Arc<SqliteDatabase>,
    function_name: &str,
    callers: &str,
    dependencies: &str,
    data_flow: &str,
    trace_id: &str,
) -> Result<()> {
    let trace_id_hex = uuid::Uuid::new_v4().to_string();
    let conn = db.connection()?;
    insert_architecture_trace(
        &conn,
        &trace_id_hex,
        function_name,
        callers,
        dependencies,
        data_flow,
        trace_id,
    )?;
    tracing::debug!(trace_id = trace_id_hex, "Architecture trace recorded");
    Ok(())
}

/// Record a deployment lifecycle trace (Architecture Chapter 31) from a
/// plain database handle.
///
/// [`record_trace`] requires an `Arc` handle; deployment lifecycle paths
/// (bootstrap step completion, startup diagnostics, graceful shutdown)
/// hold a plain `&SqliteDatabase`, so this variant inserts directly. All
/// deployment events share the `deployment-lifecycle` trace id so a full
/// start/stop cycle can be audited as one sequence.
pub async fn record_deployment_trace(
    db: &SqliteDatabase,
    function_name: &str,
    data_flow: &str,
    trace_id: &str,
) -> Result<()> {
    let id = uuid::Uuid::new_v4().to_string();
    let conn = db.connection()?;
    insert_architecture_trace(
        &conn,
        &id,
        function_name,
        "deployment lifecycle",
        "database",
        data_flow,
        trace_id,
    )?;
    tracing::debug!(trace_id = %id, "Deployment lifecycle trace recorded");
    Ok(())
}

/// Record a continuous health monitor event (Architecture Chapter 31
/// "Health Monitoring") from the health worker's dedicated OS thread.
///
/// Synchronous (unlike [`record_trace`] and [`record_deployment_trace`]):
/// the health worker loop runs on a plain `std::thread` with no async
/// runtime context, so it cannot await.
///
/// Writes the canonical plural trace pair (`architecture_traces` +
/// `trace_events`, the Appendix B core-table listing in
/// [`crate::database::schema::CORE_TABLES`]). The legacy singular
/// `architecture_trace` table targeted by [`insert_architecture_trace`] was
/// confirmed superseded by that pair and dropped by migration 34
/// (schema_convergence), so inserting into it fails at runtime; health
/// events go to the tables that exist. All health monitor events share the
/// `health-monitor` session id so a monitoring sequence can be audited as
/// one stream.
pub fn record_health_trace(
    db: &SqliteDatabase,
    function_name: &str,
    data_flow: &str,
    trace_id: &str,
) -> Result<()> {
    let id = uuid::Uuid::new_v4().to_string();
    let event_id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().timestamp();
    let conn = db.connection()?;

    // Trace metadata row: one per health cycle, grouped by session id.
    conn.execute(
        "INSERT OR IGNORE INTO architecture_traces (id, session_id, root_subsystem, started, finished, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?4, ?4)",
        params![id, trace_id, function_name, now],
    )?;

    // Event detail row: callers/dependencies/data_flow mirror the columns
    // the singular table carried (see migration 29's data mapping).
    conn.execute(
        "INSERT OR IGNORE INTO trace_events (id, trace_id, parent_event_id, subsystem, function, duration, confidence, tokens, memory_references, model_references, tool_references, callers, dependencies, data_flow, created_at) \
         VALUES (?1, ?2, '', 'health_monitor', ?3, 0, 0.0, 0, '', '', '', ?4, ?5, ?6, ?7)",
        params![
            event_id,
            id,
            function_name,
            "BackgroundWorkerSystem::start_workers",
            "database, hardware probes",
            data_flow,
            now
        ],
    )?;

    tracing::debug!(trace_id = %id, "Health monitor trace recorded");
    Ok(())
}
