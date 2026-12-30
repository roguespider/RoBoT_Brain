// src/database/migrations/split_tool.rs
// Migration 28 — Split tool table into tools + tool_calls tables
// per Architecture Appendix B Tool Schema.
//
// Old schema: single `tool` table with id, name, category, description, enabled.
// New schema: tools (tool metadata) + tool_calls (call tracking for diagnostics).

use anyhow::Result;
use rusqlite::Connection;

/// Create the tools and tool_calls tables, and migrate data from the old
/// tool table if it exists.
pub fn run(conn: &Connection) -> Result<()> {
    // Create the tools table (registered tools).
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS tools (
            id            TEXT PRIMARY KEY NOT NULL,
            name          TEXT NOT NULL UNIQUE,
            version       TEXT NOT NULL DEFAULT '1.0.0',
            provider      TEXT NOT NULL DEFAULT '',
            capabilities  TEXT NOT NULL DEFAULT '',
            permissions   TEXT NOT NULL DEFAULT '',
            status        TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active', 'inactive', 'deprecated')),
            category      TEXT NOT NULL DEFAULT '',
            description   TEXT NOT NULL DEFAULT '',
            enabled       INTEGER NOT NULL DEFAULT 1,
            created_at    INTEGER NOT NULL,
            updated_at    INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_tools_category ON tools(category);
        ",
    )?;

    // Create the tool_calls table (call tracking for diagnostics).
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS tool_calls (
            id            TEXT PRIMARY KEY NOT NULL,
            tool_id       TEXT NOT NULL REFERENCES tools(id),
            start_time    INTEGER NOT NULL,
            end_time      INTEGER,
            duration      INTEGER NOT NULL DEFAULT 0,
            status        TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending', 'active', 'completed', 'failed')),
            error_message TEXT NOT NULL DEFAULT '',
            input_data    TEXT NOT NULL DEFAULT '',
            output_data   TEXT NOT NULL DEFAULT '',
            created_at    INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_tool_calls_tool ON tool_calls(tool_id);
        CREATE INDEX IF NOT EXISTS idx_tool_calls_status ON tool_calls(status);
        CREATE INDEX IF NOT EXISTS idx_tool_calls_start ON tool_calls(start_time);
        ",
    )?;

    // Migrate data from old tool table if it exists.
    migrate_data(conn)?;

    Ok(())
}

/// Migrate rows from the legacy `tool` table into the new schema.
fn migrate_data(conn: &Connection) -> Result<()> {
    // Check if old table exists.
    let old_exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='tool'",
        [],
        |row| row.get(0),
    )?;

    if old_exists == 0 {
        return Ok(());
    }

    // Extract old rows.
    let mut stmt = conn.prepare(
        "SELECT id, name, category, description, enabled, version, created_at FROM tool",
    )?;

    let rows = stmt.query_map([], |row| {
        let id: String = row.get(0)?;
        let name: String = row.get(1)?;
        let category: String = row.get(2)?;
        let description: String = row.get(3)?;
        let enabled: i64 = row.get(4)?;
        let version: String = row.get(5)?;
        let created_at: String = row.get(6)?;
        Ok((
            id,
            name,
            category,
            description,
            enabled,
            version,
            created_at,
        ))
    })?;

    for row in rows.flatten() {
        let (id, name, category, description, enabled, version, created_at) = row;

        // Insert the tool record with new fields.
        conn.execute(
            "INSERT OR IGNORE INTO tools (id, name, version, provider, capabilities, permissions, status, category, description, enabled, created_at, updated_at)
             VALUES (?1, ?2, ?3, '', '', '', 'active', ?4, ?5, ?6, ?7, ?7)",
            rusqlite::params![&id, &name, &version, &category, &description, &enabled, &created_at],
        )?;
    }

    Ok(())
}
