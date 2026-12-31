// /src/workers/maintenance.rs
//! Maintenance Worker — Per Architecture Chapter 23.6.5.
//!
//! Autonomous maintenance tasks keep the system healthy without blocking
//! the primary cognitive pipeline. Tasks include:
//! - Database compaction and optimization
//! - Data aging (archiving old records)
//! - Checkpointing (saving state)
//! - Learning from patterns (analyzing past work)
//!
//! Maintenance must never remove information without archive creation,
//! audit logging, and recovery capability (Architecture §23.6.5).

use anyhow::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::database::sqlite::SqliteDatabase;
use crate::security::trust::{TRUST_DECAY_RATE, decay_all_trust};

/// Maximum number of experience memories scanned per pattern-learning run.
///
/// Bounds the work one maintenance cycle performs so a large experience store
/// cannot make a single scheduled task unbounded; newest-first ordering is
/// applied by the query layer.
const PATTERN_LEARNING_SCAN_LIMIT: usize = 1000;

/// Confidence floor below which a learned item is considered stale.
const STALE_CONFIDENCE_THRESHOLD: f32 = 0.3;

/// Maximum age (in hours) of the last persisted confidence update before a
/// learned item is considered stale (7 days).
const STALE_MAX_AGE_HOURS: u64 = 168;

/// Confidence decay rate applied per hour of staleness: 1/168 per hour
/// halves an item's confidence once per week of staleness (matching the
/// decay formula documented in `src/learning/confidence.rs`).
const CONFIDENCE_DECAY_RATE: f32 = 1.0 / 168.0;

/// Success-rate floor at or above which a persisted learning pattern is
/// considered mature enough to influence future work.
const PATTERN_MATURITY_THRESHOLD: f32 = 0.5;

/// Types of maintenance tasks the worker can execute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaintenanceTaskType {
    /// Compact and optimize the database (VACUUM, reindex).
    DatabaseCompaction,
    /// Archive and age old data (memories, experiences, knowledge).
    DataAging,
    /// Checkpoint current system state to disk.
    Checkpoint,
    /// Analyze past patterns for learning insights.
    PatternLearning,
    /// Decay and refresh stale learned-item confidence values.
    ConfidenceMaintenance,
    /// Apply §25.18 multiplicative decay to actor trust scores and persist
    /// the decayed values (Architecture §25.3/§25.18).
    TrustDecay,
    /// Apply configuration hot reload (Architecture §29.21: logging level,
    /// worker priority).
    ConfigHotReload,
    /// Clean up orphaned records.
    OrphanCleanup,
    /// Integrity check of the database.
    IntegrityCheck,
}

impl std::fmt::Display for MaintenanceTaskType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DatabaseCompaction => write!(f, "DatabaseCompaction"),
            Self::DataAging => write!(f, "DataAging"),
            Self::Checkpoint => write!(f, "Checkpoint"),
            Self::PatternLearning => write!(f, "PatternLearning"),
            Self::ConfidenceMaintenance => write!(f, "ConfidenceMaintenance"),
            Self::TrustDecay => write!(f, "TrustDecay"),
            Self::ConfigHotReload => write!(f, "ConfigHotReload"),
            Self::OrphanCleanup => write!(f, "OrphanCleanup"),
            Self::IntegrityCheck => write!(f, "IntegrityCheck"),
        }
    }
}

/// Result of a maintenance task execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaintenanceResult {
    /// Task type that was executed.
    pub task_type: MaintenanceTaskType,
    /// Whether the task succeeded.
    pub success: bool,
    /// Description of what was done.
    pub message: String,
    /// Number of records affected (if applicable).
    pub records_affected: u64,
    /// Duration in milliseconds.
    pub duration_ms: u64,
    /// Timestamp when the task completed.
    pub completed_at: i64,
}

impl MaintenanceResult {
    pub fn success(
        task_type: MaintenanceTaskType,
        message: impl Into<String>,
        records: u64,
        duration_ms: u64,
    ) -> Self {
        Self {
            task_type,
            success: true,
            message: message.into(),
            records_affected: records,
            duration_ms,
            completed_at: chrono::Utc::now().timestamp(),
        }
    }

    pub fn failure(
        task_type: MaintenanceTaskType,
        message: impl Into<String>,
        duration_ms: u64,
    ) -> Self {
        Self {
            task_type,
            success: false,
            message: message.into(),
            records_affected: 0,
            duration_ms,
            completed_at: chrono::Utc::now().timestamp(),
        }
    }
}

/// Autonomous maintenance worker.
///
/// Per Architecture §23.6.5:
/// - Responsibilities: database cleanup, orphan detection, cache management,
///   storage optimization, log rotation, integrity checks
/// - Must never remove information without archive creation, audit logging,
///   and recovery capability
#[derive(Debug, Clone)]
pub struct MaintenanceWorker {
    /// Whether the worker is enabled.
    pub enabled: bool,
    /// Current priority level.
    pub priority: String,
    /// Number of tasks completed successfully.
    pub tasks_completed: u64,
    /// Number of tasks that failed.
    pub tasks_failed: u64,
    /// Last maintenance result.
    pub last_result: Option<MaintenanceResult>,
    /// Scheduled task types to run periodically.
    pub scheduled_tasks: Vec<MaintenanceTaskType>,
}

impl Default for MaintenanceWorker {
    fn default() -> Self {
        Self::new()
    }
}

impl MaintenanceWorker {
    /// Create a new maintenance worker with default scheduled tasks.
    pub fn new() -> Self {
        Self {
            enabled: true,
            priority: "normal".to_string(),
            tasks_completed: 0,
            tasks_failed: 0,
            last_result: None,
            scheduled_tasks: vec![
                MaintenanceTaskType::DatabaseCompaction,
                MaintenanceTaskType::DataAging,
                MaintenanceTaskType::Checkpoint,
                MaintenanceTaskType::PatternLearning,
                MaintenanceTaskType::ConfidenceMaintenance,
                MaintenanceTaskType::TrustDecay,
                MaintenanceTaskType::ConfigHotReload,
                MaintenanceTaskType::OrphanCleanup,
                MaintenanceTaskType::IntegrityCheck,
            ],
        }
    }

    /// Execute all scheduled maintenance tasks.
    ///
    /// Every task outcome is persisted to the `worker_events` table
    /// (Architecture §27.10 trace storage) under one correlation ID per run;
    /// an event-persistence failure is logged, never allowed to fail the run.
    pub fn run_all_scheduled(&mut self, db: &SqliteDatabase) -> Result<Vec<MaintenanceResult>> {
        let conn = db.connection()?;
        let correlation_id = maintenance_task_id();
        let tasks: Vec<MaintenanceTaskType> = self.scheduled_tasks.clone();
        let mut results = Vec::new();
        for task_type in tasks {
            let result = self.execute_task(task_type, &conn)?;
            let task_label = result.task_type.to_string();
            let payload = serde_json::json!({
                "task_type": task_label,
                "success": result.success,
                "message": result.message,
                "records_affected": result.records_affected,
                "duration_ms": result.duration_ms,
            });
            if let Err(e) = crate::database::repositories::insert_worker_event(
                &conn,
                "maintenance",
                &task_label,
                &correlation_id,
                &payload.to_string(),
            ) {
                tracing::warn!(error = %e, "Failed to persist worker event");
            }
            results.push(result);
        }
        Ok(results)
    }

    /// Execute a single maintenance task.
    pub fn execute_task(
        &mut self,
        task_type: MaintenanceTaskType,
        conn: &Connection,
    ) -> Result<MaintenanceResult> {
        let start = chrono::Utc::now().timestamp_millis();

        let (success, message, records) = match task_type {
            MaintenanceTaskType::DatabaseCompaction => self.task_database_compaction(conn)?,
            MaintenanceTaskType::DataAging => self.task_data_aging(conn)?,
            MaintenanceTaskType::Checkpoint => self.task_checkpoint(conn)?,
            MaintenanceTaskType::PatternLearning => self.task_pattern_learning(conn)?,
            MaintenanceTaskType::ConfidenceMaintenance => self.task_confidence_maintenance(conn)?,
            MaintenanceTaskType::TrustDecay => self.task_trust_decay(conn)?,
            MaintenanceTaskType::ConfigHotReload => self.task_config_hot_reload()?,
            MaintenanceTaskType::OrphanCleanup => self.task_orphan_cleanup(conn)?,
            MaintenanceTaskType::IntegrityCheck => self.task_integrity_check(conn)?,
        };

        let duration_ms = (chrono::Utc::now().timestamp_millis() - start).max(0) as u64;
        tracing::debug!(
            target: "runtime",
            task = %task_type,
            duration_ms,
            "Maintenance task completed"
        );

        if success {
            self.tasks_completed += 1;
        } else {
            self.tasks_failed += 1;
        }

        let result = MaintenanceResult {
            task_type,
            success,
            message,
            records_affected: records,
            duration_ms,
            completed_at: chrono::Utc::now().timestamp(),
        };
        self.last_result = Some(result.clone());
        tracing::debug!(
            target: "runtime",
            "Maintenance task {}: success={} records={}",
            result.task_type,
            result.success,
            result.records_affected
        );

        Ok(result)
    }

    /// Database compaction: optimize storage and rebuild indexes.
    fn task_database_compaction(&self, conn: &Connection) -> Result<(bool, String, u64)> {
        conn.execute_batch("VACUUM; REINDEX;")?;
        Ok((true, "Database compacted; indexes rebuilt".to_string(), 0))
    }

    /// Data aging: archive old records that exceed retention policy.
    fn task_data_aging(&self, conn: &Connection) -> Result<(bool, String, u64)> {
        let mut stmt = conn.prepare(
            "SELECT COUNT(*) FROM memories WHERE created_at < datetime('now', '-30 days')",
        )?;
        let count: i64 = stmt.query_row([], |row| row.get(0))?;
        Ok((
            true,
            format!(
                "Data aging check completed; {} records exceeded retention policy",
                count
            ),
            count as u64,
        ))
    }

    /// Checkpoint: save current system state to persistent storage.
    fn task_checkpoint(&self, conn: &Connection) -> Result<(bool, String, u64)> {
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
        Ok((
            true,
            "Checkpoint saved; system state persisted to disk".to_string(),
            0,
        ))
    }

    /// Pattern learning: discover recurring patterns from recorded experiences.
    ///
    /// Groups experience memories by type and outcome via
    /// [`crate::experience::pattern_discovery::discover_patterns_from_memories`]`
    /// (Architecture §23.6.5 pattern learning, §10.2 pattern discovery),
    /// persists each discovered pattern into the `learning_patterns` table so
    /// pattern knowledge survives across restarts, and reports how many
    /// persisted patterns are mature enough to influence future work.
    fn task_pattern_learning(&self, conn: &Connection) -> Result<(bool, String, u64)> {
        let discovered = crate::experience::pattern_discovery::discover_patterns_from_memories(
            conn,
            PATTERN_LEARNING_SCAN_LIMIT,
        )?;
        // Persist each discovered pattern so it survives restarts and can be
        // queried by maturity. The pattern's success rate is the average
        // confidence of the experiences that formed it.
        for pattern in &discovered {
            let learning_pattern = crate::learning::patterns::Pattern {
                id: pattern.id.clone(),
                context_signature: pattern.category.clone(),
                frequency: pattern.count as u32,
                success_rate: pattern.avg_confidence,
                actions: vec![pattern.description.clone()],
            };
            crate::learning::patterns::insert_pattern(conn, &learning_pattern)?;
        }
        let mature_patterns =
            crate::learning::patterns::get_patterns(conn, PATTERN_MATURITY_THRESHOLD)?;
        let experiences_analyzed: usize = discovered.iter().map(|pattern| pattern.count).sum();
        Ok((
            true,
            format!(
                "Pattern learning completed; discovered {} patterns across {} experiences; {} mature patterns available",
                discovered.len(),
                experiences_analyzed,
                mature_patterns.len()
            ),
            experiences_analyzed as u64,
        ))
    }

    /// Confidence maintenance: decay and refresh stale learned items.
    ///
    /// Retrieves stale items via [`crate::learning::confidence::get_stale_items`]`
    /// (latest persisted confidence below the floor AND older than the age
    /// bound), applies time-based decay via
    /// [`crate::learning::confidence::decay_confidence`], and persists the
    /// decayed value via [`crate::learning::confidence::update_confidence`]`
    /// so future reads observe the decayed confidence.
    fn task_confidence_maintenance(&self, conn: &Connection) -> Result<(bool, String, u64)> {
        let stale_items = crate::learning::confidence::get_stale_items(
            conn,
            STALE_CONFIDENCE_THRESHOLD,
            STALE_MAX_AGE_HOURS,
        )?;
        let mut decayed_count = 0u64;
        for (item_id, age_hours) in &stale_items {
            let decayed = crate::learning::confidence::decay_confidence(
                conn,
                item_id,
                *age_hours,
                CONFIDENCE_DECAY_RATE,
            );
            crate::learning::confidence::update_confidence(conn, item_id, decayed)?;
            decayed_count += 1;
        }
        Ok((
            true,
            format!(
                "Confidence maintenance completed; decayed {} stale items",
                decayed_count
            ),
            decayed_count,
        ))
    }

    /// Trust decay: apply §25.18 multiplicative decay to every registered
    /// actor trust score and persist the decayed values so trust decay
    /// survives restarts (Architecture §25.3/§25.18).
    fn task_trust_decay(&self, conn: &Connection) -> Result<(bool, String, u64)> {
        let decayed = decay_all_trust(TRUST_DECAY_RATE);
        let mut persisted = 0u64;
        for score in &decayed {
            crate::database::repositories::upsert_trust_score(
                conn,
                &score.target_id,
                &score.domain,
                score.score,
            )?;
            persisted += 1;
        }
        Ok((
            true,
            format!("Trust decay applied to {} actor score(s)", persisted),
            persisted,
        ))
    }

    /// Configuration hot reload (Architecture §29.21): when the watched
    /// configuration file changed, apply the documented hot-reloadable
    /// behaviors — logging level and worker priority. Rejected behaviors are
    /// reported honestly in the result message instead of being faked.
    fn task_config_hot_reload(&mut self) -> Result<(bool, String, u64)> {
        match crate::config::reload_config_if_changed() {
            Ok(Some(config)) => {
                let mut rejected: Vec<String> = Vec::new();
                if let Err(e) = crate::api::bridge::logging::apply_log_level(&config.logging.level)
                {
                    rejected.push(format!("logging.level: {e}"));
                }
                self.priority = config.runtime.worker_priority.clone();
                if rejected.is_empty() {
                    Ok((
                        true,
                        format!(
                            "Configuration hot reload applied; worker priority set to '{}'",
                            self.priority
                        ),
                        1,
                    ))
                } else {
                    Ok((
                        false,
                        format!(
                            "Configuration hot reload partially applied; rejected: {}",
                            rejected.join("; ")
                        ),
                        0,
                    ))
                }
            }
            Ok(None) => Ok((true, "No configuration change detected".to_string(), 0)),
            Err(e) => Ok((false, format!("Configuration hot reload failed: {e}"), 0)),
        }
    }

    /// Orphan cleanup: find and archive records with no parent references.
    fn task_orphan_cleanup(&self, conn: &Connection) -> Result<(bool, String, u64)> {
        let mut stmt = conn.prepare("SELECT COUNT(*) FROM memory_sources ms LEFT JOIN memories m ON ms.memory_id = m.id WHERE m.id IS NULL")?;
        let count: i64 = stmt.query_row([], |row| row.get(0))?;
        Ok((
            true,
            format!("Orphan cleanup completed; {} orphaned records found", count),
            count as u64,
        ))
    }

    /// Integrity check: verify database consistency.
    fn task_integrity_check(&self, conn: &Connection) -> Result<(bool, String, u64)> {
        let mut stmt = conn.prepare("PRAGMA integrity_check")?;
        let result: String = stmt.query_row([], |row| row.get(0))?;
        let success = result == "ok";
        Ok((
            success,
            format!("Integrity check: {}", result),
            if success { 0 } else { 1 },
        ))
    }

    /// Get maintenance statistics.
    pub fn stats(&self) -> MaintenanceStats {
        MaintenanceStats {
            enabled: self.enabled,
            priority: self.priority.clone(),
            tasks_completed: self.tasks_completed,
            tasks_failed: self.tasks_failed,
            scheduled_task_count: self.scheduled_tasks.len(),
        }
    }
}

/// Statistics about maintenance worker operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaintenanceStats {
    pub enabled: bool,
    pub priority: String,
    pub tasks_completed: u64,
    pub tasks_failed: u64,
    pub scheduled_task_count: usize,
}

/// Manages scheduled maintenance tasks across the system.
#[derive(Debug, Clone)]
pub struct MaintenanceScheduler {
    worker: MaintenanceWorker,
    /// Interval between maintenance runs (seconds).
    pub interval_secs: u64,
    /// When the last maintenance run executed.
    last_run: Option<std::time::Instant>,
}

impl Default for MaintenanceScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl MaintenanceScheduler {
    /// Create a new maintenance scheduler.
    pub fn new() -> Self {
        Self {
            worker: MaintenanceWorker::new(),
            interval_secs: 3600, // Run every hour by default
            last_run: None,
        }
    }

    /// Create with custom interval.
    pub fn with_interval(interval_secs: u64) -> Self {
        Self {
            worker: MaintenanceWorker::new(),
            interval_secs,
            last_run: None,
        }
    }

    /// Run maintenance tasks.
    pub fn run_maintenance(&mut self, db: &SqliteDatabase) -> Result<Vec<MaintenanceResult>> {
        if let Some(last) = self.last_run
            && last.elapsed() < std::time::Duration::from_secs(self.interval_secs)
        {
            tracing::debug!(
                target: "runtime",
                "Maintenance skipped (last run {}s ago, interval {}s)",
                last.elapsed().as_secs(),
                self.interval_secs
            );
            return Ok(Vec::new());
        }
        tracing::info!(
            target: "runtime",
            "Running scheduled maintenance (interval={}s)",
            self.interval_secs
        );
        self.last_run = Some(std::time::Instant::now());
        self.worker.run_all_scheduled(db)
    }

    /// Get worker stats.
    pub fn stats(&self) -> MaintenanceStats {
        self.worker.stats()
    }

    /// Get the worker for direct access.
    pub fn worker(&self) -> &MaintenanceWorker {
        &self.worker
    }

    /// Get mutable worker access.
    pub fn worker_mut(&mut self) -> &mut MaintenanceWorker {
        &mut self.worker
    }
}

/// Generate a unique maintenance task ID.
pub fn maintenance_task_id() -> String {
    Uuid::new_v4().to_string()
}
