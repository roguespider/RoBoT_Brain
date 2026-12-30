//! Recovery (Architecture Chapter 31 - Deployment Architecture).
//!
//! Detects database corruption with SQLite's `PRAGMA integrity_check` and
//! restores from the latest verified backup. Used by `auto_recover` at
//! startup and `full_restore` as an operator action.

use crate::deployment::backup::BackupManager;
use rusqlite::Connection;

/// Manages corruption detection and recovery from backups.
#[derive(Debug, Clone)]
pub struct RecoveryManager {
    backup_manager: BackupManager,
}

impl RecoveryManager {
    /// Create a new recovery manager over the given backup manager.
    pub fn new(backup_manager: BackupManager) -> Self {
        Self { backup_manager }
    }

    /// Detect database corruption via `PRAGMA integrity_check`.
    ///
    /// Returns `true` when the live database is corrupt or unreadable,
    /// `false` when it is healthy (or does not exist yet).
    pub fn detect_corruption(&self) -> Result<bool, String> {
        let db_path = self.backup_manager.db_path();
        if !db_path.is_file() {
            tracing::info!(
                "corruption check: no database file at {}",
                db_path.display()
            );
            return Ok(false);
        }

        let conn = match Connection::open(db_path) {
            Ok(conn) => conn,
            Err(e) => {
                tracing::error!("corruption check: cannot open database: {e}");
                return Ok(true);
            }
        };
        let mut stmt = match conn.prepare("PRAGMA integrity_check") {
            Ok(stmt) => stmt,
            Err(e) => {
                tracing::error!("corruption check: cannot prepare integrity check: {e}");
                return Ok(true);
            }
        };
        let rows: Vec<String> = match stmt.query_map([], |row| row.get::<_, String>(0)) {
            Ok(results) => results.filter_map(std::result::Result::ok).collect(),
            Err(e) => {
                tracing::error!("corruption check: integrity query failed: {e}");
                return Ok(true);
            }
        };

        let healthy = rows.len() == 1 && rows[0] == "ok";
        if healthy {
            tracing::info!("corruption check: database integrity OK");
        } else {
            tracing::error!(
                details = ?rows,
                "corruption check: database corruption detected"
            );
        }
        Ok(!healthy)
    }

    /// Automatically recover if the database is corrupt: restore the latest
    /// verified backup. Does nothing when the database is healthy.
    pub fn auto_recover(&self) -> Result<(), String> {
        match self.detect_corruption() {
            Ok(false) => {
                tracing::info!("auto-recovery: database healthy, no recovery needed");
                return Ok(());
            }
            Ok(true) => {
                tracing::warn!("auto-recovery: corruption detected, restoring latest backup");
            }
            Err(e) => return Err(e),
        }

        match self.latest_verified_backup()? {
            Some(name) => self
                .backup_manager
                .restore_backup(&name)
                .map_err(|e| format!("auto-recovery failed to restore backup {name}: {e}")),
            None => Err("auto-recovery failed: no verified backup available".to_string()),
        }
    }

    /// Unconditionally restore the latest verified backup.
    ///
    /// Intended as an explicit operator action; unlike `auto_recover` it
    /// performs the restore even when the live database is currently healthy.
    pub fn full_restore(&self) -> Result<(), String> {
        match self.latest_verified_backup()? {
            Some(name) => {
                tracing::info!("full restore: restoring backup {name}");
                self.backup_manager
                    .restore_backup(&name)
                    .map_err(|e| format!("full restore failed for backup {name}: {e}"))
            }
            None => Err("full restore failed: no verified backup available".to_string()),
        }
    }

    /// Find the newest backup that passes integrity verification.
    fn latest_verified_backup(&self) -> Result<Option<String>, String> {
        for name in self.backup_manager.list_backups() {
            match self.backup_manager.verify_backup(&name) {
                Ok(true) => return Ok(Some(name)),
                Ok(false) => {
                    tracing::warn!("skipping corrupt backup: {name}");
                }
                Err(e) => {
                    tracing::warn!("skipping unreadable backup {name}: {e}");
                }
            }
        }
        Ok(None)
    }
}
