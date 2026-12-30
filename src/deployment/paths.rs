//! Standardized deployment directory layout (Architecture Chapter 31,
//! "Directory Structure").
//!
//! Subsystems must not hardcode file paths. They resolve every deployment
//! directory through [`PathManager`], which anchors the layout to the
//! install directory (the directory containing the executable):
//!
//! ```text
//! <install>/
//!   robot_brain.db        (main database - see deviation note below)
//!   config/
//!   data/
//!     sqlite/
//!     memories/
//!     experience/
//!     knowledge/
//!     cache/
//!     backups/
//!   models/
//!     language/
//!     embeddings/
//!     speech/
//!     vision/
//!     rerankers/
//!     tokenizers/
//!   plugins/
//!   logs/
//!   temp/
//!   exports/
//!   diagnostics/
//!   updates/
//! ```
//!
//! DEVIATION (deliberate, documented): the main SQLite database remains at
//! `<install>/robot_brain.db`, directly beside the executable. The MCP
//! workflow contract and the test suite expect the DB beside the exe, so it
//! is NOT moved into `data/sqlite/`. `data/sqlite/` is reserved for
//! auxiliary stores only.

use std::path::{Path, PathBuf};

use anyhow::Result;

/// File name of the main SQLite database, located beside the executable.
/// Centralized here so no subsystem hardcodes the database file name.
pub const MAIN_DB_FILE_NAME: &str = "robot_brain.db";

/// Name of the file-ingestion folder, located beside the executable per the
/// MCP workflow contract (not part of the Chapter 31 doc layout).
pub const FILES_TO_IMPORT_DIR: &str = "files_to_import";

/// Name of the replay-test data directory, located beside the executable
/// (used by the cognitive replay testing tools; not part of the doc layout).
pub const TEST_DATA_DIR: &str = "test_data";

/// Resolves every deployment directory against the install directory.
#[derive(Debug, Clone)]
pub struct PathManager {
    install_dir: PathBuf,
}

impl PathManager {
    /// Resolve the install directory from the current executable path.
    pub fn new() -> Result<Self> {
        let exe_path = std::env::current_exe()
            .map_err(|e| anyhow::anyhow!("cannot resolve executable path: {e}"))?;
        let canonical = std::fs::canonicalize(&exe_path).unwrap_or(exe_path.clone());
        let install_dir = canonical
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| anyhow::anyhow!("executable has no parent directory"))?;
        Ok(Self { install_dir })
    }

    /// Create a manager rooted at an explicit install directory.
    pub fn with_install_dir(install_dir: PathBuf) -> Self {
        Self { install_dir }
    }

    /// The install directory (the directory containing the executable).
    pub fn install_dir(&self) -> &Path {
        &self.install_dir
    }

    /// `config/` - external configuration files (robot.json).
    pub fn config_dir(&self) -> PathBuf {
        self.install_dir.join("config")
    }

    /// `data/` - root of all persistent application data.
    pub fn data_dir(&self) -> PathBuf {
        self.install_dir.join("data")
    }

    /// `data/sqlite/` - auxiliary SQLite stores only (the main database
    /// stays at `install_dir/robot_brain.db`; see module docs).
    pub fn sqlite_dir(&self) -> PathBuf {
        self.data_dir().join("sqlite")
    }

    /// `data/memories/` - persistent memory records.
    pub fn memories_dir(&self) -> PathBuf {
        self.data_dir().join("memories")
    }

    /// `data/experience/` - experience engine data.
    pub fn experience_dir(&self) -> PathBuf {
        self.data_dir().join("experience")
    }

    /// `data/knowledge/` - knowledge graph data.
    pub fn knowledge_dir(&self) -> PathBuf {
        self.data_dir().join("knowledge")
    }

    /// `data/cache/` - caches (embeddings, model weights, scraped pages).
    pub fn cache_dir(&self) -> PathBuf {
        self.data_dir().join("cache")
    }

    /// `data/backups/` - database and configuration backups.
    pub fn backups_dir(&self) -> PathBuf {
        self.data_dir().join("backups")
    }

    /// `models/` - root of all AI model deployments.
    pub fn models_dir(&self) -> PathBuf {
        self.install_dir.join("models")
    }

    /// `models/language/` - language models.
    pub fn models_language_dir(&self) -> PathBuf {
        self.models_dir().join("language")
    }

    /// `models/embeddings/` - embedding models.
    pub fn models_embeddings_dir(&self) -> PathBuf {
        self.models_dir().join("embeddings")
    }

    /// `models/speech/` - speech (ASR/TTS) models.
    pub fn models_speech_dir(&self) -> PathBuf {
        self.models_dir().join("speech")
    }

    /// `models/vision/` - vision models.
    pub fn models_vision_dir(&self) -> PathBuf {
        self.models_dir().join("vision")
    }

    /// `models/rerankers/` - reranker models.
    pub fn models_rerankers_dir(&self) -> PathBuf {
        self.models_dir().join("rerankers")
    }

    /// `models/tokenizers/` - tokenizer artifacts.
    pub fn models_tokenizers_dir(&self) -> PathBuf {
        self.models_dir().join("tokenizers")
    }

    /// `plugins/` - dynamically loaded tool plugins.
    pub fn plugins_dir(&self) -> PathBuf {
        self.install_dir.join("plugins")
    }

    /// `logs/` - log files (file-based sinks; stderr remains the live sink
    /// for stdio transport).
    pub fn logs_dir(&self) -> PathBuf {
        self.install_dir.join("logs")
    }

    /// `temp/` - transient files (archive extraction, scratch data).
    pub fn temp_dir(&self) -> PathBuf {
        self.install_dir.join("temp")
    }

    /// `exports/` - exported artifacts.
    pub fn exports_dir(&self) -> PathBuf {
        self.install_dir.join("exports")
    }

    /// `diagnostics/` - diagnostic dumps and reports.
    pub fn diagnostics_dir(&self) -> PathBuf {
        self.install_dir.join("diagnostics")
    }

    /// `updates/` - pending application and model updates.
    pub fn updates_dir(&self) -> PathBuf {
        self.install_dir.join("updates")
    }

    /// Main database path: `<install>/robot_brain.db` (beside the
    /// executable; deliberate deviation documented in the module docs).
    pub fn database_path(&self) -> PathBuf {
        self.install_dir.join(MAIN_DB_FILE_NAME)
    }

    /// External configuration file: `<install>/config/robot.json`.
    pub fn config_file(&self) -> PathBuf {
        self.config_dir().join("robot.json")
    }

    /// File-ingestion folder beside the executable (MCP workflow contract).
    pub fn files_to_import_dir(&self) -> PathBuf {
        self.install_dir.join(FILES_TO_IMPORT_DIR)
    }

    /// Replay-test data directory beside the executable (testing tools).
    pub fn test_data_dir(&self) -> PathBuf {
        self.install_dir.join(TEST_DATA_DIR)
    }

    /// Create every directory in the standardized Chapter 31 layout.
    ///
    /// Idempotent: existing directories are left untouched.
    pub fn create_all(&self) -> Result<()> {
        let dirs = [
            self.config_dir(),
            self.data_dir(),
            self.sqlite_dir(),
            self.memories_dir(),
            self.experience_dir(),
            self.knowledge_dir(),
            self.cache_dir(),
            self.backups_dir(),
            self.models_dir(),
            self.models_language_dir(),
            self.models_embeddings_dir(),
            self.models_speech_dir(),
            self.models_vision_dir(),
            self.models_rerankers_dir(),
            self.models_tokenizers_dir(),
            self.plugins_dir(),
            self.logs_dir(),
            self.temp_dir(),
            self.exports_dir(),
            self.diagnostics_dir(),
            self.updates_dir(),
        ];
        for dir in &dirs {
            std::fs::create_dir_all(dir).map_err(|e| {
                anyhow::anyhow!("cannot create deployment directory {}: {e}", dir.display())
            })?;
        }
        tracing::debug!(
            install_dir = %self.install_dir.display(),
            count = dirs.len(),
            "Deployment directory layout ensured"
        );
        Ok(())
    }
}
