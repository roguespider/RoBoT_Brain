//! Plugin deployment (Architecture Chapter 31 - Deployment Architecture).
//!
//! Manages the on-disk plugin layout used at deploy time:
//! - each plugin lives in a subdirectory of the plugins directory
//! - each plugin subdirectory contains a `plugin.json` manifest with
//!   `name`, `version`, optional `capabilities` (array of strings), and
//!   optional `description` / `author` fields (compatible with the
//!   `PluginManifest` JSON shape from the tool engine, Architecture 13)
//! - plugin enablement state is persisted in `plugins_state.json` inside
//!   the plugins directory so it survives restarts

use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Manifest file name expected in each plugin subdirectory.
const MANIFEST_FILE: &str = "plugin.json";
/// State file persisting plugin enablement across restarts. Crate-visible
/// so the startup runtime validation gate (src/deployment/runtime_validation.rs)
/// checks the same file name the plugin manager writes.
pub(crate) const STATE_FILE: &str = "plugins_state.json";

/// A deployed plugin.
#[derive(Debug, Clone)]
pub struct PluginInfo {
    /// Plugin name (from manifest, falling back to the directory name).
    pub name: String,
    /// Plugin version (from manifest, default "0.0.0").
    pub version: String,
    /// Absolute path of the plugin directory.
    pub path: String,
    /// Capabilities declared by the plugin manifest.
    pub capabilities: Vec<String>,
    /// Whether the plugin is currently enabled.
    pub enabled: bool,
}

/// Manages the on-disk plugin directory.
#[derive(Debug, Clone)]
pub struct PluginManager {
    plugins: Vec<PluginInfo>,
    plugins_dir: PathBuf,
}

impl PluginManager {
    /// Create a new plugin manager rooted at the given plugins directory.
    pub fn new(plugins_dir: PathBuf) -> Self {
        Self {
            plugins: Vec::new(),
            plugins_dir,
        }
    }

    /// The plugins directory this manager operates on.
    pub fn plugins_dir(&self) -> &Path {
        &self.plugins_dir
    }

    /// Discover plugins on disk.
    ///
    /// Scans every subdirectory of the plugins directory for a `plugin.json`
    /// manifest, merges the persisted enablement state, and returns the
    /// number of plugins discovered. Invalid manifests are skipped with a
    /// warning rather than aborting the whole discovery.
    pub fn discover_plugins(&mut self) -> Result<usize, String> {
        fs::create_dir_all(&self.plugins_dir).map_err(|e| {
            format!(
                "cannot create plugins directory {}: {e}",
                self.plugins_dir.display()
            )
        })?;

        let state = self.load_state();
        let mut discovered: Vec<PluginInfo> = Vec::new();
        let entries = fs::read_dir(&self.plugins_dir)
            .map_err(|e| format!("cannot read plugins directory: {e}"))?;

        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(e) => {
                    tracing::warn!("skipping unreadable plugins directory entry: {e}");
                    continue;
                }
            };
            let plugin_path = entry.path();
            if !plugin_path.is_dir() {
                continue;
            }
            let manifest_path = plugin_path.join(MANIFEST_FILE);
            if !manifest_path.is_file() {
                continue;
            }
            let raw = match fs::read_to_string(&manifest_path) {
                Ok(raw) => raw,
                Err(e) => {
                    tracing::warn!(
                        "skipping plugin with unreadable manifest {}: {e}",
                        manifest_path.display()
                    );
                    continue;
                }
            };
            let value: Value = match serde_json::from_str(&raw) {
                Ok(value) => value,
                Err(e) => {
                    tracing::warn!(
                        "skipping plugin with invalid manifest {}: {e}",
                        manifest_path.display()
                    );
                    continue;
                }
            };

            let fallback_name = entry.file_name().to_string_lossy().to_string();
            let (name, version, capabilities) = Self::parse_manifest(&value, &fallback_name);
            let enabled = state.get(&name).copied().unwrap_or(true);
            discovered.push(PluginInfo {
                name,
                version,
                path: plugin_path.display().to_string(),
                capabilities,
                enabled,
            });
        }

        discovered.sort_by(|a, b| a.name.cmp(&b.name));
        self.plugins = discovered;
        self.persist_state()?;
        Ok(self.plugins.len())
    }

    /// List all discovered plugins.
    pub fn list_plugins(&self) -> Vec<PluginInfo> {
        self.plugins.clone()
    }

    /// Enable a plugin by name (persisted to the state file).
    pub fn enable_plugin(&mut self, name: &str) -> Result<(), String> {
        self.set_enabled(name, true)
    }

    /// Disable a plugin by name (persisted to the state file).
    pub fn disable_plugin(&mut self, name: &str) -> Result<(), String> {
        self.set_enabled(name, false)
    }

    fn set_enabled(&mut self, name: &str, enabled: bool) -> Result<(), String> {
        let Some(plugin) = self.plugins.iter_mut().find(|plugin| plugin.name == name) else {
            return Err(format!("plugin {name} not found"));
        };
        plugin.enabled = enabled;
        self.persist_state()?;
        tracing::info!(plugin = name, enabled, "Plugin state updated");
        Ok(())
    }

    /// Parse a manifest JSON value, falling back to sane defaults.
    fn parse_manifest(value: &Value, fallback_name: &str) -> (String, String, Vec<String>) {
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .filter(|candidate| !candidate.is_empty())
            .unwrap_or(fallback_name)
            .to_string();
        let version = value
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("0.0.0")
            .to_string();
        let capabilities = value
            .get("capabilities")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect::<Vec<String>>()
            })
            .unwrap_or_default();
        (name, version, capabilities)
    }

    fn state_path(&self) -> PathBuf {
        self.plugins_dir.join(STATE_FILE)
    }

    /// Load persisted enablement state; missing or invalid state defaults
    /// to "all plugins enabled".
    fn load_state(&self) -> HashMap<String, bool> {
        let raw = match fs::read_to_string(self.state_path()) {
            Ok(raw) => raw,
            Err(e) => {
                tracing::debug!("no plugin state file yet: {e}");
                return HashMap::new();
            }
        };
        match serde_json::from_str::<HashMap<String, bool>>(&raw) {
            Ok(state) => state,
            Err(e) => {
                tracing::warn!("invalid plugin state file, resetting: {e}");
                HashMap::new()
            }
        }
    }

    /// Persist the current enablement state of all discovered plugins.
    fn persist_state(&self) -> Result<(), String> {
        let state: HashMap<String, bool> = self
            .plugins
            .iter()
            .map(|plugin| (plugin.name.clone(), plugin.enabled))
            .collect();
        let raw = serde_json::to_string_pretty(&state)
            .map_err(|e| format!("cannot serialize plugin state: {e}"))?;
        fs::write(self.state_path(), raw).map_err(|e| format!("cannot write plugin state: {e}"))
    }
}
