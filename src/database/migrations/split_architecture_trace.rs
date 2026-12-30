// src/database/migrations/split_architecture_trace.rs
// Migration 29 — Split architecture_trace table into architecture_traces + trace_events tables
// per Architecture Appendix B Architecture Trace Schema.
//
// Old schema: single `architecture_trace` table with id, function_name, callers, dependencies, data_flow, trace_id.
// New schema: architecture_traces (trace metadata) + trace_events (event details).

use anyhow::Result;
use rusqlite::Connection;

/// Create the architecture_traces and trace_events tables, and migrate data from the old
/// architecture_trace table if it exists.
pub fn run(conn: &Connection) -> Result<()> {
    // Create the architecture_traces table (trace metadata).
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS architecture_traces (
            id             TEXT PRIMARY KEY NOT NULL,
            session_id     TEXT NOT NULL DEFAULT '',
            root_subsystem TEXT NOT NULL DEFAULT '',
            started        INTEGER NOT NULL,
            finished       INTEGER,
            created_at     INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_architecture_traces_session ON architecture_traces(session_id);
        CREATE INDEX IF NOT EXISTS idx_architecture_traces_started ON architecture_traces(started);
        ",
    )?;

    // Create the trace_events table (per-event details).
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS trace_events (
            id                TEXT PRIMARY KEY NOT NULL,
            trace_id          TEXT NOT NULL REFERENCES architecture_traces(id),
            parent_event_id   TEXT NOT NULL DEFAULT '',
            subsystem         TEXT NOT NULL DEFAULT '',
            function          TEXT NOT NULL DEFAULT '',
            duration          INTEGER NOT NULL DEFAULT 0,
            confidence        REAL NOT NULL DEFAULT 0.0,
            tokens            INTEGER NOT NULL DEFAULT 0,
            memory_references TEXT NOT NULL DEFAULT '',
            model_references  TEXT NOT NULL DEFAULT '',
            tool_references   TEXT NOT NULL DEFAULT '',
            callers           TEXT NOT NULL DEFAULT '',
            dependencies      TEXT NOT NULL DEFAULT '',
            data_flow         TEXT NOT NULL DEFAULT '',
            created_at        INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_trace_events_trace ON trace_events(trace_id);
        CREATE INDEX IF NOT EXISTS idx_trace_events_subsystem ON trace_events(subsystem);
        CREATE INDEX IF NOT EXISTS idx_trace_events_function ON trace_events(function);
        ",
    )?;

    // Migrate data from old architecture_trace table if it exists.
    migrate_data(conn)?;

    Ok(())
}

/// Migrate rows from the legacy `architecture_trace` table into the new schema.
fn migrate_data(conn: &Connection) -> Result<()> {
    // Check if old table exists.
    let old_exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='architecture_trace'",
        [],
        |row| row.get(0),
    )?;

    if old_exists == 0 {
        return Ok(());
    }

    // Extract old rows.
    let mut stmt = conn.prepare(
        "SELECT function_name, callers, dependencies, data_flow, trace_id, created_at FROM architecture_trace",
    )?;

    let rows = stmt.query_map([], |row| {
        let function_name: String = row.get(0)?;
        let callers: Option<String> = row.get(1).ok();
        let dependencies: Option<String> = row.get(2).ok();
        let data_flow: Option<String> = row.get(3).ok();
        let trace_id: String = row.get(4)?;
        let created_at: String = row.get(5)?;
        Ok((
            function_name,
            callers,
            dependencies,
            data_flow,
            trace_id,
            created_at,
        ))
    })?;

    for row in rows.flatten() {
        let (function_name, callers, dependencies, data_flow, trace_id, created_at) = row;

        // Insert the trace record if not already present.
        conn.execute(
            "INSERT OR IGNORE INTO architecture_traces (id, session_id, root_subsystem, started, created_at)
             VALUES (?1, '', '', ?2, ?2)",
            rusqlite::params![&trace_id, &created_at],
        )?;

        // Insert the trace event record.
        let event_id = uuid::Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO trace_events (id, trace_id, parent_event_id, subsystem, function, duration, callers, dependencies, data_flow, created_at)
             VALUES (?1, ?2, '', '', ?3, 0, ?4, ?5, ?6, ?7)",
            rusqlite::params![&event_id, &trace_id, &function_name, &callers.unwrap_or_default(), &dependencies.unwrap_or_default(), &data_flow.unwrap_or_default(), &created_at],
        )?;
    }

    Ok(())
}
