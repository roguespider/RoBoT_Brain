// src/scheduler/cooboploop/mission.rs
// Durable mission storage (Fix 13 / CoObOpLoop.md §19).
//
// The mission is a durable directive, not session state: it must survive
// restarts. Backed by the `loop_state` key-value table created by
// migration 013 (src/database/migrations/cooboploop.rs); the schema is
// re-asserted defensively on every access, mirroring the pattern used by
// StrategicObjectiveRegistry::open.

use std::sync::Arc;

use anyhow::{Context, Result};
use rusqlite::params;

use crate::database::sqlite::SqliteDatabase;

const MISSION_KEY: &str = "mission";
const DEFAULT_MISSION: &str = "Mission";

/// Loads and persists the system mission so it survives restarts (§19).
#[derive(Clone)]
pub struct MissionStore {
    database: Arc<SqliteDatabase>,
}

impl MissionStore {
    /// Create a store backed by the shared application database handle.
    pub fn new(database: Arc<SqliteDatabase>) -> Self {
        Self { database }
    }

    /// Load the persisted mission, falling back to the default when none
    /// has been set yet. Storage failures degrade to the default with a
    /// warning rather than preventing startup.
    pub fn load(&self) -> String {
        match self.query_mission() {
            Ok(Some(mission)) => mission,
            Ok(None) => DEFAULT_MISSION.to_string(),
            Err(error) => {
                tracing::warn!("Failed to load persisted mission, using default: {error}");
                DEFAULT_MISSION.to_string()
            }
        }
    }

    /// Persist the mission durably (upsert by key).
    pub fn save(&self, mission: &str) -> Result<()> {
        let conn = self.database.connection()?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS loop_state (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL,
                updated_at TEXT DEFAULT (datetime('now'))
            );",
        )?;
        conn.execute(
            "INSERT INTO loop_state (key, value, updated_at) VALUES (?1, ?2, datetime('now'))
             ON CONFLICT(key) DO UPDATE SET
                value = excluded.value,
                updated_at = datetime('now')",
            params![MISSION_KEY, mission],
        )
        .context("persist mission to loop_state")?;
        Ok(())
    }

    /// Read the stored mission value, if any.
    fn query_mission(&self) -> Result<Option<String>> {
        let conn = self.database.connection()?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS loop_state (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL,
                updated_at TEXT DEFAULT (datetime('now'))
            );",
        )?;
        let mut statement = conn.prepare("SELECT value FROM loop_state WHERE key = ?1")?;
        let mut rows = statement.query(params![MISSION_KEY])?;
        match rows.next()? {
            Some(row) => {
                let value: String = row.get(0).context("mission value is not text")?;
                Ok(Some(value))
            }
            None => Ok(None),
        }
    }
}
