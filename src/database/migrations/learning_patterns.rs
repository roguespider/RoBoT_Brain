// src/database/migrations/learning_patterns.rs
// Migration 31 - Learning patterns table for persistent pattern storage.
//
// Per Architecture §10.2 Pattern Discovery (RoBoT Architecture v0.0.2.md):
//   Pattern Discovery tracks repeated failures, successful workflows,
//   tool reliability, planner performance, user correction frequency,
//   and recurring bottlenecks.
//
// The `learning_patterns` table is queried by `patterns::get_patterns()` and
// populated by `patterns::insert_pattern()`.

use anyhow::Result;
use rusqlite::Connection;

/// Create the `learning_patterns` table for persistent pattern storage.
pub fn run(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS learning_patterns (
            id TEXT PRIMARY KEY,
            signature TEXT NOT NULL,
            frequency INTEGER NOT NULL,
            success_rate REAL NOT NULL,
            actions TEXT,
            created_at TEXT DEFAULT (datetime('now'))
        );

        CREATE INDEX IF NOT EXISTS idx_pattern_signature ON learning_patterns(signature);
        CREATE INDEX IF NOT EXISTS idx_pattern_success ON learning_patterns(success_rate);
        ",
    )?;

    tracing::info!("Migration 31: Created learning_patterns table");

    Ok(())
}
