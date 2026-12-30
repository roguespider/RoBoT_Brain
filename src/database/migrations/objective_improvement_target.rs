// src/database/migrations/objective_improvement_target.rs
// Migration 36 — objectives.improvement_target column (CoObOpLoop.md §3.5).
//
// AgentGoal carries the self-improvement area (ImprovementTarget: reasoning
// workflows, planning, tool usage, memory retrieval, memory organization,
// execution reliability, testing, hardware utilization, inference performance,
// software architecture, resource utilization, error detection, recovery
// procedures) that produced it. The live `objectives` table is created at
// runtime by ObjectiveQueue::open (src/scheduler/cooboploop/queue/persistence.rs),
// so this migration adds the column to databases whose objectives table already
// exists; on a fresh database the table does not exist yet at migration time
// and ObjectiveQueue::open creates it with the full column set including
// improvement_target.

use anyhow::Result;
use rusqlite::Connection;

use crate::database::transactions::with_transaction;

/// Run migration 36: add the improvement_target column to objectives.
///
/// All DDL runs inside a single real transaction
/// ([`crate::database::transactions::with_transaction`]): if any statement
/// fails, every change in this migration is rolled back and the migration
/// version stays at its previous value, so the next startup retries cleanly.
pub fn run(conn: &Connection) -> Result<()> {
    with_transaction(conn, |tx| {
        if table_exists(tx, "objectives")?
            && !column_exists(tx, "objectives", "improvement_target")?
        {
            tx.execute(
                "ALTER TABLE objectives ADD COLUMN improvement_target TEXT",
                [],
            )?;
        }
        Ok(())
    })
}

/// Check whether a table exists in `sqlite_master`.
fn table_exists(conn: &Connection, table: &str) -> Result<bool> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [table],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

/// Check whether a column already exists on a table.
fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        if name.eq_ignore_ascii_case(column) {
            return Ok(true);
        }
    }
    Ok(false)
}
