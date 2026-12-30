// src/database/migrations/configuration.rs
// Migration 23 — configuration table per Architecture Appendix B Core Tables.
//
// Stores configuration values that complement external configuration files.
// Categories: user_preferences, runtime_overrides, learned_settings, feature_flags.

use anyhow::Result;
use rusqlite::Connection;

/// Create the configuration table.
pub fn run(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS configuration (
            key           TEXT PRIMARY KEY NOT NULL,
            value         TEXT NOT NULL DEFAULT '',
            category      TEXT NOT NULL DEFAULT 'user_preferences',
            description   TEXT NOT NULL DEFAULT '',
            created_at    INTEGER NOT NULL,
            updated_at    INTEGER NOT NULL
        );

        -- Seed with default feature flags if table is empty.
        INSERT OR IGNORE INTO configuration (key, value, category, description, created_at, updated_at)
        VALUES
            ('feature_audio',            'true',  'feature_flags',  'Enable audio engine',                         0, 0),
            ('feature_vision',           'true',  'feature_flags',  'Enable vision engine',                      0, 0),
            ('feature_research',         'true',  'feature_flags',  'Enable research engine',                    0, 0),
            ('feature_self_improvement', 'false', 'feature_flags',  'Enable self-improvement loop',              0, 0),
            ('feature_workers',          'true',  'feature_flags',  'Enable background workers',                 0, 0),
            ('memory_retention_days',    '365',   'learned_settings','Default memory retention period',            0, 0),
            ('max_concurrent_workers',   '4',     'runtime_overrides','Maximum concurrent background workers',      0, 0)
        ;
        ",
    )?;

    Ok(())
}
