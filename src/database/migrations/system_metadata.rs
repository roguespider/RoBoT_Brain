// src/database/migrations/system_metadata.rs
// Migration 22 — system_metadata table per Architecture Appendix B Core Tables.
//
// Stores installation and runtime metadata. Only one logical record exists.

use anyhow::Result;
use rusqlite::Connection;

/// Create the system_metadata table.
pub fn run(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS system_metadata (
            key       TEXT PRIMARY KEY NOT NULL,
            value     TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        );

        -- Seed with default metadata if table is empty.
        INSERT OR IGNORE INTO system_metadata (key, value, created_at, updated_at)
        VALUES
            ('installation_id',    '', 0, 0),
            ('creation_timestamp', '', 0, 0),
            ('architecture_version', 'v0.0.2', 0, 0),
            ('schema_version',     '', 0, 0),
            ('application_version','', 0, 0),
            ('last_startup',       '', 0, 0),
            ('last_shutdown',      '', 0, 0),
            ('database_uuid',      '', 0, 0)
        ;
        ",
    )?;

    Ok(())
}
