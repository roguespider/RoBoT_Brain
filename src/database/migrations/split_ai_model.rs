// src/database/migrations/split_ai_model.rs
// Migration 27 — Split ai_model table into ai_models + model_usage tables
// per Architecture Appendix B AI Model Schema.
//
// Old schema: single `ai_model` table with id, name, provider, model_type, version.
// New schema: ai_models (model metadata) + model_usage (usage tracking for diagnostics).

use anyhow::Result;
use rusqlite::Connection;

/// Create the ai_models and model_usage tables, and migrate data from the old
/// ai_model table if it exists.
pub fn run(conn: &Connection) -> Result<()> {
    // Create the ai_models table (installed AI models).
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS ai_models (
            id               TEXT PRIMARY KEY NOT NULL,
            name             TEXT NOT NULL UNIQUE,
            family           TEXT NOT NULL DEFAULT '',
            version          TEXT NOT NULL DEFAULT '1.0.0',
            runtime          TEXT NOT NULL DEFAULT '',
            device_support   TEXT NOT NULL DEFAULT '',
            quantization     TEXT NOT NULL DEFAULT '',
            location         TEXT NOT NULL DEFAULT '',
            checksum         TEXT NOT NULL DEFAULT '',
            installation_date INTEGER NOT NULL,
            validation_status TEXT NOT NULL DEFAULT 'unknown' CHECK(validation_status IN ('unknown', 'pending', 'valid', 'invalid')),
            is_default       INTEGER NOT NULL DEFAULT 0,
            created_at       INTEGER NOT NULL,
            updated_at       INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_ai_models_provider ON ai_models(runtime);
        ",
    )?;

    // Create the model_usage table (usage tracking for diagnostics).
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS model_usage (
            id           TEXT PRIMARY KEY NOT NULL,
            model_id     TEXT NOT NULL REFERENCES ai_models(id),
            task_type    TEXT NOT NULL DEFAULT '',
            duration     INTEGER NOT NULL DEFAULT 0,
            tokens       INTEGER NOT NULL DEFAULT 0,
            memory_usage INTEGER NOT NULL DEFAULT 0,
            device       TEXT NOT NULL DEFAULT '',
            timestamp    INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_model_usage_model ON model_usage(model_id);
        CREATE INDEX IF NOT EXISTS idx_model_usage_timestamp ON model_usage(timestamp);
        ",
    )?;

    // Migrate data from old ai_model table if it exists.
    migrate_data(conn)?;

    Ok(())
}

/// Migrate rows from the legacy `ai_model` table into the new schema.
fn migrate_data(conn: &Connection) -> Result<()> {
    // Check if old table exists.
    let old_exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='ai_model'",
        [],
        |row| row.get(0),
    )?;

    if old_exists == 0 {
        return Ok(());
    }

    // Extract old rows.
    let mut stmt = conn.prepare(
        "SELECT id, name, provider, model_type, version, is_default, created_at FROM ai_model",
    )?;

    let rows = stmt.query_map([], |row| {
        let id: String = row.get(0)?;
        let name: String = row.get(1)?;
        let provider: String = row.get(2)?;
        let model_type: String = row.get(3)?;
        let version: String = row.get(4)?;
        let is_default: i64 = row.get(5)?;
        let created_at: String = row.get(6)?;
        Ok((
            id, name, provider, model_type, version, is_default, created_at,
        ))
    })?;

    for row in rows.flatten() {
        let (id, name, provider, model_type, version, is_default, created_at) = row;

        // Insert the ai_model record with new fields.
        conn.execute(
            "INSERT OR IGNORE INTO ai_models (id, name, family, version, runtime, device_support, quantization, location, installation_date, validation_status, is_default, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?, '', '', 0, 'valid', ?6, ?7, ?7)",
            rusqlite::params![&id, &name, &model_type, &version, &provider, &is_default, &created_at],
        )?;
    }

    Ok(())
}
