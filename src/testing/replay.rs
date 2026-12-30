// src/testing/replay.rs
//! Deterministic replay of cognitive traces (Chapter 30, section 30.18).
//!
//! A cognitive trace is an ordered list of [`TraceStep`]s that exercise
//! the real query layer (memory inserts/search, the `experience` table
//! from migration 018, and the `learned_knowledge` table from
//! migration 008).
//!
//! Every replay executes the trace against a FRESH temporary
//! `SqliteDatabase` created via `SqliteDatabase::initialize_at` (which
//! runs the full migration chain internally), so a replay never
//! mutates production data. The replay captures the state digest
//! before and after the steps; because the steps store rows with
//! deterministic ids, the post-digest is reproducible. `replay`
//! therefore runs the trace twice on two fresh databases, compares the
//! two post-digests for determinism, and verifies the production
//! database digest is unchanged.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use chrono::Utc;
use flate2::Crc;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::database::models::{MemoryCard, MemoryType};
use crate::database::queries::memory as memory_queries;
use crate::database::sqlite::SqliteDatabase;
use crate::testing::ValidationEngine;
use crate::testing::data_management::TestDataManager;

/// A single step in a replayable cognitive trace (section 30.18).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TraceStep {
    /// Store a memory with the given UUID id and content.
    StoreMemory { id: String, content: String },
    /// Search memories by query text; the step fails when fewer than
    /// `min_expected` results are returned.
    SearchMemory { query: String, min_expected: u32 },
    /// Store an experience record with the given UUID id (goal and
    /// result).
    StoreExperience {
        id: String,
        goal: String,
        result: String,
    },
    /// Store a learned knowledge entry with the given UUID id and
    /// statement.
    RecordKnowledge { id: String, statement: String },
}

/// Report of one replayed trace.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayReport {
    /// Trace id.
    pub trace_id: String,
    /// Number of steps replayed.
    pub steps_replayed: u32,
    /// State digest of the fresh database before the replay.
    pub pre_digest: u64,
    /// State digest after the replay on the first fresh database.
    pub post_digest: u64,
    /// True when the replay changed database state.
    pub state_change: bool,
    /// Details: second replay digest, determinism verdict, production
    /// digest check.
    pub details: String,
}

/// Replays cognitive traces against fresh temporary databases.
pub struct ReplayTester {
    engine: Arc<ValidationEngine>,
    data: Arc<TestDataManager>,
}

impl ReplayTester {
    /// Create a tester for the given engine and data manager.
    pub fn new(engine: Arc<ValidationEngine>, data: Arc<TestDataManager>) -> Self {
        Self { engine, data }
    }

    /// Execute one trace step against the given connection using the
    /// real query layer and real table schemas.
    pub fn execute(&self, step: &TraceStep, conn: &Connection) -> Result<()> {
        Self::execute_step(step, conn)
    }

    /// Compute a real CRC32 checksum over the ids of the tables the
    /// trace mutates: `memories`, `experience`, `learned_knowledge`
    /// (and `experiences` when it exists in a long-running
    /// deployment). Tables are folded in a fixed order, ids sorted.
    pub fn state_digest(conn: &Connection) -> Result<u64> {
        let mut crc = Crc::new();
        for table in ["memories", "experience", "experiences", "learned_knowledge"] {
            if !Self::table_exists(conn, table)? {
                continue;
            }
            crc.update(table.as_bytes());
            crc.update(b"|");
            let ids = Self::table_ids(conn, table)?;
            for id in ids {
                crc.update(b",");
                crc.update(id.as_bytes());
            }
        }
        Ok(crc.sum() as u64)
    }

    /// Serialize the trace to JSON and persist it through the
    /// `TestDataManager` as a "replay_trace" scenario; returns the
    /// scenario file path.
    pub fn record_trace(&self, trace_id: &str, steps: Vec<TraceStep>) -> Result<PathBuf> {
        let payload = serde_json::to_value(&steps)
            .map_err(|err| anyhow!("cannot serialize trace {trace_id}: {err}"))?;
        self.data
            .generate_synthetic_scenario(trace_id, "replay_trace", payload)
    }

    /// Replay a recorded trace twice, on two fresh temporary
    /// databases, and compare the results for determinism.
    ///
    /// Production data is never touched: the steps run on temporary
    /// databases, and the production digest (captured before and after
    /// via the engine connection) is verified unchanged and reported.
    pub fn replay(&self, trace_id: &str, trace_path: PathBuf) -> Result<ReplayReport> {
        let raw = std::fs::read_to_string(&trace_path)
            .map_err(|err| anyhow!("cannot read trace file {}: {err}", trace_path.display()))?;
        let doc: serde_json::Value = serde_json::from_str(&raw)
            .map_err(|err| anyhow!("trace file is not valid JSON: {err}"))?;
        let payload = doc
            .get("payload")
            .cloned()
            .ok_or_else(|| anyhow!("trace document has no payload field"))?;
        let steps: Vec<TraceStep> = serde_json::from_value(payload)
            .map_err(|err| anyhow!("trace payload is not a valid step list: {err}"))?;

        let production_before = {
            let conn = self.engine.connection()?;
            Self::state_digest(&conn)?
        };
        let (pre_digest, post_digest_a) = Self::replay_once(&steps)?;
        let (_, post_digest_b) = Self::replay_once(&steps)?;
        let production_after = {
            let conn = self.engine.connection()?;
            Self::state_digest(&conn)?
        };

        let deterministic = post_digest_a == post_digest_b;
        let state_change = pre_digest != post_digest_a;
        let production_untouched = production_before == production_after;
        Ok(ReplayReport {
            trace_id: trace_id.to_string(),
            steps_replayed: steps.len() as u32,
            pre_digest,
            post_digest: post_digest_a,
            state_change,
            details: format!(
                "post_digest_second={post_digest_b}; deterministic={deterministic}; \
                 production_digest_before={production_before}; production_digest_after={production_after}; \
                 production_untouched={production_untouched}"
            ),
        })
    }

    /// Execute the steps on a single fresh temporary database and
    /// return the (pre, post) state digests.
    fn replay_once(steps: &[TraceStep]) -> Result<(u64, u64)> {
        let dir = std::env::temp_dir().join(format!("robot_brain_replay_{}", Uuid::new_v4()));
        // initialize_at runs the full migration chain on the temp db.
        let db = SqliteDatabase::initialize_at(&dir)?;
        let pre_digest = {
            let conn = db.connection()?;
            Self::state_digest(&conn)?
        };
        let post_digest = {
            let conn = db.connection()?;
            for step in steps {
                Self::execute_step(step, &conn)?;
            }
            Self::state_digest(&conn)?
        };
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => {}
            Err(err) => {
                tracing::warn!(
                    path = %dir.display(),
                    error = %err,
                    "could not remove replay temporary database directory"
                );
            }
        }
        Ok((pre_digest, post_digest))
    }

    /// Execute one trace step against a connection (real inserts).
    fn execute_step(step: &TraceStep, conn: &Connection) -> Result<()> {
        match step {
            TraceStep::StoreMemory { id, content } => {
                let card_id = Uuid::parse_str(id)
                    .map_err(|err| anyhow!("StoreMemory id {id} is not a valid UUID: {err}"))?;
                let mut card = MemoryCard::new(content.clone(), MemoryType::Note);
                card.id = card_id;
                memory_queries::insert_memory(conn, &card)
            }
            TraceStep::SearchMemory {
                query,
                min_expected,
            } => {
                let results = memory_queries::search_memory(conn, query, *min_expected as usize)?;
                if results.len() < *min_expected as usize {
                    return Err(anyhow!(
                        "SearchMemory for {query} returned {} results, expected at least {min_expected}",
                        results.len()
                    ));
                }
                Ok(())
            }
            TraceStep::StoreExperience { id, goal, result } => {
                // The `experience` table is the real experience storage
                // created by migration 018 (id, goal, result, success,
                // lessons, ...). Replayed steps are recorded as
                // successful; INSERT OR IGNORE keeps replays idempotent.
                conn.execute(
                    "INSERT OR IGNORE INTO experience \
                     (id, goal, plan_id, result, success, execution_time, cost, \
                      confidence_change, tool_usage, lessons, timestamp) \
                     VALUES (?1, ?2, NULL, ?3, 1, 0, 0.0, 0.0, NULL, NULL, ?4)",
                    params![id, goal, result, Utc::now().to_rfc3339()],
                )?;
                Ok(())
            }
            TraceStep::RecordKnowledge { id, statement } => {
                // `learned_knowledge` is the real learned-knowledge
                // storage created by migration 008.
                conn.execute(
                    "INSERT OR IGNORE INTO learned_knowledge \
                     (id, content, source_hypothesis, confidence, domain, derivation, active, created_at) \
                     VALUES (?1, ?2, NULL, 0.5, 'replay', 'replay_trace', 1, ?3)",
                    params![id, statement, Utc::now().to_rfc3339()],
                )?;
                Ok(())
            }
        }
    }

    /// Whether a table exists in `sqlite_master`.
    fn table_exists(conn: &Connection, table: &str) -> Result<bool> {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            params![table],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    /// All ids of a table, sorted.
    fn table_ids(conn: &Connection, table: &str) -> Result<Vec<String>> {
        let mut stmt = conn.prepare(&format!("SELECT id FROM {table} ORDER BY id"))?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut ids: Vec<String> = Vec::new();
        for row in rows {
            ids.push(row?);
        }
        Ok(ids)
    }
}
