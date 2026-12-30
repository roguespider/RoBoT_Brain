//! Backup architecture (Architecture Chapter 31 - Deployment Architecture).
//!
//! Creates timestamped, integrity-verifiable backups of the SQLite database
//! using the SQLite online backup API (consistent even while the database
//! is in use), lists and verifies them, and restores them with automatic
//! rollback to a pre-restore safety copy.

use rusqlite::{Connection, DatabaseName};
use std::fs;
use std::path::{Path, PathBuf};

/// Backup file name prefix (also used to filter backups in the directory).
const BACKUP_PREFIX: &str = "robot_brain_";

/// Manages database backups in a dedicated directory.
#[derive(Debug, Clone)]
pub struct BackupManager {
    backup_dir: PathBuf,
    db_path: PathBuf,
}

impl BackupManager {
    /// Create a new backup manager.
    ///
    /// `backup_dir` is where backups are stored (created on demand);
    /// `db_path` is the live database file being protected.
    pub fn new(backup_dir: PathBuf, db_path: PathBuf) -> Self {
        Self {
            backup_dir,
            db_path,
        }
    }

    /// Backup directory.
    pub fn backup_dir(&self) -> &Path {
        &self.backup_dir
    }

    /// Live database path.
    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    /// Create a new timestamped backup of the live database.
    ///
    /// Uses the SQLite online backup API so the backup is internally
    /// consistent even while other connections use the database.
    /// Returns the backup file name.
    pub fn create_backup(&self) -> Result<String, String> {
        if !self.db_path.is_file() {
            return Err(format!(
                "database file not found: {}",
                self.db_path.display()
            ));
        }
        fs::create_dir_all(&self.backup_dir).map_err(|e| {
            format!(
                "cannot create backup directory {}: {e}",
                self.backup_dir.display()
            )
        })?;

        let name = format!(
            "{BACKUP_PREFIX}{}.db",
            chrono::Utc::now().format("%Y%m%dT%H%M%SZ")
        );
        let destination = self.backup_dir.join(&name);
        let source = Connection::open(&self.db_path)
            .map_err(|e| format!("cannot open database for backup: {e}"))?;
        source
            .backup(DatabaseName::Main, &destination, None)
            .map_err(|e| format!("online backup failed: {e}"))?;

        tracing::info!(backup = %name, "Database backup created");
        Ok(name)
    }

    /// List backup file names, newest first.
    ///
    /// Only files named `{BACKUP_PREFIX}*.db` inside the backup directory
    /// are considered. Timestamped names sort chronologically.
    pub fn list_backups(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.backup_dir) else {
            tracing::debug!(
                "backup directory not available yet: {}",
                self.backup_dir.display()
            );
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(std::result::Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with(BACKUP_PREFIX) && name.ends_with(".db") {
                    Some(name)
                } else {
                    None
                }
            })
            .collect();
        names.sort();
        names.reverse();
        names
    }

    /// Verify a backup with `PRAGMA integrity_check`.
    ///
    /// Returns `true` when the backup is a fully intact database.
    pub fn verify_backup(&self, backup_name: &str) -> Result<bool, String> {
        let backup_path = self.resolve_backup(backup_name)?;
        let conn = Connection::open(&backup_path)
            .map_err(|e| format!("cannot open backup {backup_name}: {e}"))?;
        let report = Self::integrity_report(&conn)?;
        let healthy = Self::is_integrity_ok(&report);
        if !healthy {
            tracing::warn!(backup = %backup_name, "Backup failed integrity check");
        }
        Ok(healthy)
    }

    /// Restore a backup into the live database.
    ///
    /// Procedure:
    /// 1. verify the backup's integrity before touching the live database
    /// 2. checkpoint the live database so its WAL data is persisted
    /// 3. move the live database aside as a pre-restore safety copy
    /// 4. copy the backup into place and remove stale WAL sidecars
    /// 5. verify the restored database; on any failure, roll the
    ///    pre-restore copy back into place
    pub fn restore_backup(&self, backup_name: &str) -> Result<(), String> {
        let backup_path = self.resolve_backup(backup_name)?;
        match self.verify_backup(backup_name) {
            Ok(true) => {}
            Ok(false) => {
                return Err(format!(
                    "backup {backup_name} failed integrity check, refusing to restore"
                ));
            }
            Err(e) => {
                return Err(format!(
                    "backup {backup_name} cannot be verified, refusing to restore: {e}"
                ));
            }
        }

        let mut pre_restore: Option<PathBuf> = None;
        if self.db_path.is_file() {
            self.checkpoint_live_database()?;
            let target = self.pre_restore_path()?;
            fs::rename(&self.db_path, &target)
                .map_err(|e| format!("cannot move live database aside: {e}"))?;
            pre_restore = Some(target);
        }
        self.remove_wal_sidecars(&self.db_path)?;

        if let Err(e) = fs::copy(&backup_path, &self.db_path) {
            return self.rollback(
                pre_restore.as_ref(),
                format!("cannot copy backup into place: {e}"),
            );
        }
        if let Err(e) = self.verify_restored_database() {
            return self.rollback(
                pre_restore.as_ref(),
                format!("restored database failed integrity check: {e}"),
            );
        }

        tracing::info!(backup = %backup_name, "Database restored");
        Ok(())
    }

    /// Roll back a failed restore: remove the failed database file and
    /// bring the pre-restore safety copy back. Returns the failure reason.
    fn rollback(&self, pre_restore: Option<&PathBuf>, reason: String) -> Result<(), String> {
        if let Err(e) = fs::remove_file(&self.db_path) {
            tracing::warn!("restore rollback: cannot remove failed database: {e}");
        }
        self.remove_wal_sidecars(&self.db_path)?;
        if let Some(source) = pre_restore {
            if let Err(e) = fs::rename(source, &self.db_path) {
                return Err(format!(
                    "{reason}; additionally pre-restore copy could not be moved back: {e}"
                ));
            }
            tracing::error!(
                pre_restore = %source.display(),
                "restore rollback: pre-restore database moved back into place ({reason})"
            );
        } else {
            tracing::error!("restore rollback: no pre-restore copy available ({reason})");
        }
        Err(reason)
    }

    /// Checkpoint the live database so a copy of it is complete (WAL merged).
    fn checkpoint_live_database(&self) -> Result<(), String> {
        let conn = Connection::open(&self.db_path)
            .map_err(|e| format!("cannot open database for checkpoint: {e}"))?;
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|e| format!("database checkpoint failed: {e}"))?;
        Ok(())
    }

    /// Verify the restored database at the live path.
    fn verify_restored_database(&self) -> Result<(), String> {
        let conn = Connection::open(&self.db_path)
            .map_err(|e| format!("cannot open restored database: {e}"))?;
        let report = Self::integrity_report(&conn)?;
        if Self::is_integrity_ok(&report) {
            Ok(())
        } else {
            Err("restored database failed integrity check".to_string())
        }
    }

    /// Validate a backup name (no path traversal) and resolve its path.
    fn resolve_backup(&self, backup_name: &str) -> Result<PathBuf, String> {
        if backup_name.is_empty()
            || backup_name.contains('/')
            || backup_name.contains('\\')
            || backup_name.contains("..")
        {
            return Err(format!("invalid backup name: {backup_name}"));
        }
        let path = self.backup_dir.join(backup_name);
        if !path.is_file() {
            return Err(format!("backup not found: {backup_name}"));
        }
        Ok(path)
    }

    /// Build a unique pre-restore file name next to the live database.
    fn pre_restore_path(&self) -> Result<PathBuf, String> {
        let base_name = self
            .db_path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .ok_or_else(|| "invalid database path".to_string())?;
        let timestamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
        let mut candidate = self
            .db_path
            .with_file_name(format!("{base_name}.pre-restore.{timestamp}"));
        while candidate.exists() {
            let suffix = uuid::Uuid::new_v4().simple().to_string();
            candidate = self
                .db_path
                .with_file_name(format!("{base_name}.pre-restore.{timestamp}.{suffix}"));
        }
        Ok(candidate)
    }

    /// Remove WAL/SHM sidecar files belonging to the database at `db_path`.
    ///
    /// Sidecars are best-effort: a missing sidecar is normal, and a failed
    /// removal is logged but not fatal (the file may be locked by a peer).
    fn remove_wal_sidecars(&self, db_path: &Path) -> Result<(), String> {
        let base = db_path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .ok_or_else(|| "invalid database path".to_string())?;
        for suffix in ["-wal", "-shm"] {
            let sidecar = db_path.with_file_name(format!("{base}{suffix}"));
            if !sidecar.exists() {
                continue;
            }
            match fs::remove_file(&sidecar) {
                Ok(()) => {}
                Err(e) => {
                    tracing::warn!("could not remove WAL sidecar {}: {e}", sidecar.display());
                }
            }
        }
        Ok(())
    }

    /// Run `PRAGMA integrity_check` and return all reported rows.
    fn integrity_report(conn: &Connection) -> Result<Vec<String>, String> {
        let mut stmt = conn
            .prepare("PRAGMA integrity_check")
            .map_err(|e| format!("cannot prepare integrity check: {e}"))?;
        let results = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| format!("integrity check query failed: {e}"))?;
        Ok(results.filter_map(std::result::Result::ok).collect())
    }

    fn is_integrity_ok(report: &[String]) -> bool {
        report.len() == 1 && report[0] == "ok"
    }
}
