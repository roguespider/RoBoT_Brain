// src/database/migrations/split_execution.rs
// Migration 26 — Split execution table into executions + execution_steps tables
// per Architecture Appendix B Execution Schema.
//
// Old schema: single `execution` table with id, plan_id, action, result, success.
// New schema: executions (work records) + execution_steps (step details).
// Note: execution_requests and execution_states already exist from migration 016.

use anyhow::Result;
use rusqlite::Connection;
use tracing::warn;

/// Create the executions and execution_steps tables, and migrate data from the old
/// execution table if it exists.
pub fn run(conn: &Connection) -> Result<()> {
    // Create the executions table (actual work records).
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS executions (
            id             TEXT PRIMARY KEY NOT NULL,
            plan_id        TEXT NOT NULL,
            started        INTEGER NOT NULL,
            finished       INTEGER,
            outcome        TEXT NOT NULL DEFAULT '',
            result_summary TEXT NOT NULL DEFAULT '',
            created_at     INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_executions_plan ON executions(plan_id);
        CREATE INDEX IF NOT EXISTS idx_executions_started ON executions(started);
        ",
    )?;

    // Create the execution_steps table (per-step details).
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS execution_steps (
            id           TEXT PRIMARY KEY NOT NULL,
            execution_id TEXT NOT NULL REFERENCES executions(id),
            action       TEXT NOT NULL DEFAULT '',
            status       TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending', 'active', 'completed', 'failed')),
            duration     INTEGER NOT NULL DEFAULT 0,
            tool_reference TEXT NOT NULL DEFAULT '',
            created_at   INTEGER NOT NULL,
            updated_at   INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_execution_steps_execution ON execution_steps(execution_id);
        CREATE INDEX IF NOT EXISTS idx_execution_steps_status ON execution_steps(status);
        ",
    )?;

    // Migrate data from old execution table if it exists.
    migrate_data(conn)?;

    Ok(())
}

/// Migrate rows from the legacy `execution` table into the new schema.
fn migrate_data(conn: &Connection) -> Result<()> {
    // Check if old table exists.
    let old_exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='execution'",
        [],
        |row| row.get(0),
    )?;

    if old_exists == 0 {
        return Ok(());
    }

    // Extract old rows.
    let mut stmt = conn.prepare(
        "SELECT id, plan_id, action, result, success, execution_time, created_at FROM execution",
    )?;

    let rows = stmt.query_map([], |row| {
        let id: String = row.get(0)?;
        let plan_id: String = row.get(1)?;
        let action: String = row.get(2)?;
        let result: Option<String> = row.get(3).ok();
        let success: i64 = row.get(4)?;
        let execution_time: Option<i64> = row.get(5).ok();
        let created_at: String = row.get(6)?;
        Ok((
            id,
            plan_id,
            action,
            result,
            success,
            execution_time,
            created_at,
        ))
    })?;

    for row in rows.flatten() {
        let (id, plan_id, action, result, success, execution_time, created_at) = row;

        // Insert the execution record.
        let outcome = if success == 1 { "success" } else { "failure" };
        let result_summary = result.unwrap_or_default();
        let created_epoch = legacy_datetime_to_epoch(&created_at);
        conn.execute(
            "INSERT OR IGNORE INTO executions (id, plan_id, started, finished, outcome, result_summary, created_at)
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?3)",
            rusqlite::params![&id, &plan_id, &created_epoch, outcome, &result_summary],
        )?;

        // Insert the execution step record.
        let step_id = uuid::Uuid::new_v4().to_string();
        let status = if success == 1 { "completed" } else { "failed" };
        conn.execute(
            "INSERT INTO execution_steps (id, execution_id, action, status, duration, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            rusqlite::params![&step_id, &id, &action, status, &execution_time.unwrap_or(0), &created_epoch],
        )?;
    }

    Ok(())
}

/// Convert a legacy `datetime('now')` TEXT value ("YYYY-MM-DD HH:MM:SS") into epoch
/// seconds so it matches the INTEGER created_at/updated_at columns of the new schema.
/// Returns 0 (with a warning) when the value cannot be parsed, keeping the migration
/// from aborting on unexpected legacy data.
fn legacy_datetime_to_epoch(value: &str) -> i64 {
    match chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S") {
        Ok(dt) => dt.and_utc().timestamp(),
        Err(e) => {
            warn!(
                value,
                error = %e,
                "Legacy execution created_at value could not be parsed as a datetime; using epoch 0"
            );
            0
        }
    }
}
