//! Update architecture (Architecture Chapter 31 - Deployment Architecture).
//!
//! Local-first update checks: an optional `update_manifest.json` in the
//! install directory describes the latest available version and release
//! notes. No network access is required — drop a manifest into the install
//! directory to advertise an update. Backups are taken before updates via
//! the backup module.

use serde_json::Value;
use std::fs;
use std::path::PathBuf;

use crate::deployment::backup::BackupManager;

/// Live database file name beside the executable (matches the deployment
/// directory layout in the workflow rules).
const DATABASE_FILE: &str = "robot_brain.db";
/// Update manifest file name read from the install directory.
const MANIFEST_FILE: &str = "update_manifest.json";
/// Backup directory used for pre-update backups.
const BACKUP_DIR: &str = "backups";

/// Result of an update check.
#[derive(Debug, Clone)]
pub struct UpdateInfo {
    /// Version of the running build.
    pub current_version: String,
    /// Version advertised by the update manifest, if any.
    pub latest_version: Option<String>,
    /// Whether the advertised version is newer than the running one.
    pub update_available: bool,
    /// Release notes or a diagnostic message.
    pub notes: String,
}

/// Manages update checks and pre-update backups.
#[derive(Debug, Clone)]
pub struct UpdateManager {
    install_dir: PathBuf,
}

impl UpdateManager {
    /// Create a new update manager for the given install directory.
    pub fn new(install_dir: PathBuf) -> Self {
        Self { install_dir }
    }

    /// The version of the running build (from the crate metadata).
    pub fn get_version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_string()
    }

    /// Check for updates using the local update manifest.
    ///
    /// The manifest is a JSON object with at least a `version` field and an
    /// optional `notes` field. A missing manifest means an offline install:
    /// no update is advertised and `latest_version` is `None`.
    pub fn check_for_updates(&self) -> Result<UpdateInfo, String> {
        let current = self.get_version();
        let manifest_path = self.install_dir.join(MANIFEST_FILE);

        if !manifest_path.is_file() {
            return Ok(UpdateInfo {
                current_version: current,
                latest_version: None,
                update_available: false,
                notes: format!(
                    "no update manifest found in {} (offline install)",
                    self.install_dir.display()
                ),
            });
        }

        let raw = fs::read_to_string(&manifest_path)
            .map_err(|e| format!("failed to read update manifest: {e}"))?;
        let manifest: Value =
            serde_json::from_str(&raw).map_err(|e| format!("invalid update manifest: {e}"))?;

        let latest = manifest
            .get("version")
            .and_then(Value::as_str)
            .ok_or_else(|| "update manifest is missing the version field".to_string())?
            .to_string();
        let notes = manifest
            .get("notes")
            .and_then(Value::as_str)
            .unwrap_or("no release notes provided")
            .to_string();

        let update_available =
            Self::version_compare(&latest, &current) == std::cmp::Ordering::Greater;
        tracing::info!(
            current = %current,
            latest = %latest,
            update_available,
            "Update check completed"
        );
        Ok(UpdateInfo {
            current_version: current,
            latest_version: Some(latest),
            update_available,
            notes,
        })
    }

    /// Create a backup of the database before performing an update.
    pub fn backup_before_update(&self) -> Result<(), String> {
        let db_path = self.install_dir.join(DATABASE_FILE);
        let backup_dir = self.install_dir.join(BACKUP_DIR);
        let manager = BackupManager::new(backup_dir, db_path);
        let name = manager.create_backup()?;
        tracing::info!(backup = %name, "Pre-update backup created");
        Ok(())
    }

    /// Compare dotted version strings (e.g. "0.1.0" vs "0.0.9").
    ///
    /// Non-numeric segments are treated as zero, so partially numeric
    /// versions still compare deterministically.
    fn version_compare(a: &str, b: &str) -> std::cmp::Ordering {
        let parse = |version: &str| {
            version
                .split('.')
                .filter_map(|part| part.parse::<u64>().ok())
                .collect::<Vec<u64>>()
        };
        let lhs = parse(a);
        let rhs = parse(b);
        let len = lhs.len().max(rhs.len());
        for index in 0..len {
            let left = lhs.get(index).copied().unwrap_or(0);
            let right = rhs.get(index).copied().unwrap_or(0);
            match left.cmp(&right) {
                std::cmp::Ordering::Equal => continue,
                other => return other,
            }
        }
        std::cmp::Ordering::Equal
    }
}
