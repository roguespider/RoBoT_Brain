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
//!
//! Deployment validation (Ch31 fix 8, Architecture Chapter 31 "Plugin
//! Deployment"): discovery runs at server start (App::new) before the tool
//! registry is populated, and every discovered manifest passes through:
//! - capability validation (PL3): each declared capability must be a
//!   non-empty string
//! - dependency verification (PL4): `dependencies` (an array of plugin
//!   names, or an object mapping name -> version requirement) must be
//!   satisfied by a discovered, enabled plugin; requirement forms are
//!   ">=x", ">x", "<=x", "<x", "=x", or a bare "x" (exact)
//! - version compatibility (PL5): optional `min_host_version` must parse
//!   as a dot-separated numeric version and the host version
//!   (CARGO_PKG_VERSION) must satisfy it
//! - permission assignment (PL6): valid, enabled plugins get the host
//!   capabilities mapped from their declared capability strings granted to
//!   the actor `plugin:<name>` (Architecture 25.6/25.7); the plugin-facing
//!   vocabulary is `memory.read`, `memory.write`, `tools.execute`,
//!   `knowledge.modify`, `plans.execute`, `audit.read`, `security.modify`
//! - tool registration (PL2): valid, enabled plugins may declare `tools`
//!   (an array of {name, description, inputSchema} objects); their
//!   definitions join the global tool registry snapshot (metadata only -
//!   the MCP `tools/call` dispatch path routes only the fixed built-in
//!   handler categories, so plugin tool names are not executable over MCP
//!   until a matching ToolHandler is added to ToolHandlerCollection)
//! - invalid-plugin isolation (PL7): malformed or unreadable manifests are
//!   skipped with a warning; validation failures isolate the plugin from
//!   registration and permission assignment. Discovery never aborts startup.

use serde_json::Value;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Manifest file name expected in each plugin subdirectory.
const MANIFEST_FILE: &str = "plugin.json";
/// State file persisting plugin enablement across restarts. Crate-visible
/// so the startup runtime validation gate (src/deployment/runtime_validation.rs)
/// checks the same file name the plugin manager writes.
pub(crate) const STATE_FILE: &str = "plugins_state.json";

/// A tool definition declared by a plugin manifest (Ch31 fix 8, PL2).
#[derive(Debug, Clone)]
pub struct PluginToolDef {
    /// Tool name as it appears in the tool registry.
    pub name: String,
    /// Human-readable tool description.
    pub description: String,
    /// JSON schema for the tool input (empty object when undeclared).
    pub input_schema: serde_json::Value,
}

/// A declared dependency on another plugin (Ch31 fix 8, PL4).
#[derive(Debug, Clone)]
pub struct PluginDependency {
    /// Name of the depended-upon plugin (matches a sibling plugin's
    /// manifest `name`).
    pub name: String,
    /// Version requirement as declared in the manifest object form;
    /// None means any version satisfies.
    pub requirement: Option<String>,
}

/// Validation outcome for one discovered plugin (Ch31 fix 8, PL3-PL6).
#[derive(Debug, Clone, Default)]
pub struct PluginValidation {
    /// Whether the plugin passed capability validation (PL3), dependency
    /// verification (PL4), and version compatibility (PL5).
    pub valid: bool,
    /// Reasons the plugin was isolated from registration and permission
    /// assignment (empty when valid).
    pub issues: Vec<String>,
    /// Non-fatal observations recorded during validation and permission
    /// assignment (e.g. capability strings with no host mapping).
    pub warnings: Vec<String>,
    /// Host capability labels granted to the plugin actor (PL6); empty for
    /// invalid or disabled plugins.
    pub granted_capabilities: Vec<String>,
}

/// Raw manifest fields as parsed from `plugin.json` (lenient: missing or
/// wrongly typed optional fields fall back to defaults; the validation
/// stage reports anything that could not be verified).
#[derive(Debug, Clone)]
struct ParsedManifest {
    name: String,
    version: String,
    capabilities: Vec<String>,
    dependencies: Vec<PluginDependency>,
    min_host_version: Option<String>,
    tools: Vec<PluginToolDef>,
}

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
    /// Declared dependencies verified at discovery (Ch31 fix 8, PL4).
    pub dependencies: Vec<PluginDependency>,
    /// Minimum host (robot_brain) version required by the manifest
    /// (Ch31 fix 8, PL5).
    pub min_host_version: Option<String>,
    /// Tool definitions provided by the plugin (Ch31 fix 8, PL2).
    pub tools: Vec<PluginToolDef>,
    /// Validation outcome of the discovery pipeline (Ch31 fix 8, PL3-PL6).
    pub validation: PluginValidation,
}

/// Manages the on-disk plugin directory.
#[derive(Debug, Clone)]
pub struct PluginManager {
    plugins: Vec<PluginInfo>,
    plugins_dir: PathBuf,
    registered_plugin_tools: usize,
}

impl PluginManager {
    /// Create a new plugin manager rooted at the given plugins directory.
    pub fn new(plugins_dir: PathBuf) -> Self {
        Self {
            plugins: Vec::new(),
            plugins_dir,
            registered_plugin_tools: 0,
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
            let manifest = Self::parse_manifest(&value, &fallback_name);
            let enabled = state.get(&manifest.name).copied().unwrap_or(true);
            discovered.push(PluginInfo {
                name: manifest.name,
                version: manifest.version,
                path: plugin_path.display().to_string(),
                capabilities: manifest.capabilities,
                enabled,
                dependencies: manifest.dependencies,
                min_host_version: manifest.min_host_version,
                tools: manifest.tools,
                validation: PluginValidation::default(),
            });
        }

        discovered.sort_by(|a, b| a.name.cmp(&b.name));
        Self::validate_discovered(&mut discovered);
        Self::apply_plugin_permissions(&mut discovered);
        self.registered_plugin_tools = Self::register_discovered_plugin_tools(&discovered);
        self.plugins = discovered;
        self.persist_state()?;
        Ok(self.plugins.len())
    }

    /// Number of plugin-provided tool definitions registered into the
    /// global tool registry during the last `discover_plugins` call
    /// (Ch31 fix 8, PL2).
    pub fn registered_plugin_tool_count(&self) -> usize {
        self.registered_plugin_tools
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

    /// Parse a manifest JSON value into its declared fields (lenient:
    /// missing or wrongly typed optional fields fall back to defaults;
    /// semantic problems are reported by the validation stage).
    fn parse_manifest(value: &Value, fallback_name: &str) -> ParsedManifest {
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
        let dependencies = Self::parse_dependencies(value);
        let min_host_version = value
            .get("min_host_version")
            .and_then(Value::as_str)
            .map(str::to_string);
        let tools = Self::parse_tool_defs(value);
        ParsedManifest {
            name,
            version,
            capabilities,
            dependencies,
            min_host_version,
            tools,
        }
    }

    /// Parse the `dependencies` field (Ch31 fix 8, PL4): an array of
    /// plugin names, or an object mapping name -> version requirement.
    /// Wrongly typed declarations are treated as absent with a warning
    /// (lenient parsing; the validation stage verifies what was declared).
    fn parse_dependencies(value: &Value) -> Vec<PluginDependency> {
        match value.get("dependencies") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(|name| PluginDependency {
                    name: name.to_string(),
                    requirement: None,
                })
                .collect(),
            Some(Value::Object(map)) => map
                .iter()
                .map(|(name, requirement)| PluginDependency {
                    name: name.clone(),
                    requirement: requirement.as_str().map(str::to_string),
                })
                .collect(),
            None => Vec::new(),
            Some(other) => {
                tracing::warn!(
                    target: "startup",
                    dependencies = ?other,
                    "Plugin manifest 'dependencies' is neither an array nor an object; treating as absent"
                );
                Vec::new()
            }
        }
    }

    /// Parse the `tools` field (Ch31 fix 8, PL2): an array of tool
    /// definition objects.
    fn parse_tool_defs(value: &Value) -> Vec<PluginToolDef> {
        match value.get("tools") {
            Some(Value::Array(items)) => items.iter().filter_map(Self::parse_tool_def).collect(),
            None => Vec::new(),
            Some(other) => {
                tracing::warn!(
                    target: "startup",
                    tools = ?other,
                    "Plugin manifest 'tools' is not an array; treating as absent"
                );
                Vec::new()
            }
        }
    }

    /// Parse one tool definition entry; entries without a usable name are
    /// skipped with a warning (Ch31 fix 8, PL2).
    fn parse_tool_def(value: &Value) -> Option<PluginToolDef> {
        let name = match value.get("name").and_then(Value::as_str) {
            Some(name) if !name.trim().is_empty() => name,
            Some(other) => {
                tracing::warn!(
                    target: "startup",
                    name = %other,
                    "Skipping plugin tool definition with an empty name"
                );
                return None;
            }
            None => {
                tracing::warn!(
                    target: "startup",
                    "Skipping plugin tool definition without a name"
                );
                return None;
            }
        };
        let description = value
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let input_schema = value
            .get("inputSchema")
            .cloned()
            .unwrap_or_else(|| serde_json::json!({}));
        Some(PluginToolDef {
            name: name.to_string(),
            description,
            input_schema,
        })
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

    /// Validate every discovered plugin (Ch31 fix 8): capability validation
    /// (PL3), dependency verification (PL4), and version compatibility
    /// (PL5). Invalid plugins are isolated: their tools are not registered
    /// and no permissions are assigned (malformed manifests never reach
    /// this stage - PL7 skips them during the read loop).
    fn validate_discovered(plugins: &mut [PluginInfo]) {
        // Snapshot of plugin identity for dependency verification (PL4):
        // name -> (version, enabled).
        let available: HashMap<String, (String, bool)> = plugins
            .iter()
            .map(|plugin| {
                (
                    plugin.name.clone(),
                    (plugin.version.clone(), plugin.enabled),
                )
            })
            .collect();
        for plugin in plugins.iter_mut() {
            let mut issues: Vec<String> = Vec::new();
            let mut warnings: Vec<String> = Vec::new();
            // PL3: capability validation - every declared capability must
            // be a non-empty string.
            for capability in &plugin.capabilities {
                if capability.trim().is_empty() {
                    issues.push(format!(
                        "plugin '{}': empty capability declaration",
                        plugin.name
                    ));
                }
            }
            // PL4: dependency verification - every declared dependency must
            // be a discovered, enabled plugin satisfying its requirement.
            for dependency in &plugin.dependencies {
                match available.get(dependency.name.as_str()) {
                    None => issues.push(format!(
                        "plugin '{}': unsatisfied dependency '{}' (not discovered)",
                        plugin.name, dependency.name
                    )),
                    Some((dependency_version, dependency_enabled)) => {
                        if !*dependency_enabled {
                            issues.push(format!(
                                "plugin '{}': unsatisfied dependency '{}' (disabled)",
                                plugin.name, dependency.name
                            ));
                        } else if let Some(requirement) = dependency.requirement.as_deref()
                            && !version_satisfies(dependency_version, requirement)
                        {
                            issues.push(format!(
                                "plugin '{}': unsatisfied dependency '{}': version '{}' does not meet requirement '{}'",
                                plugin.name, dependency.name, dependency_version, requirement
                            ));
                        }
                    }
                }
            }
            // PL5: version compatibility - the host must satisfy the
            // manifest's min_host_version when declared.
            if let Some(min_host) = plugin.min_host_version.as_deref() {
                let min_host = min_host.trim();
                match parse_version_segments(min_host) {
                    None => issues.push(format!(
                        "plugin '{}': invalid min_host_version '{}' (not a dot-separated numeric version)",
                        plugin.name, min_host
                    )),
                    Some(required) => {
                        match parse_version_segments(env!("CARGO_PKG_VERSION")) {
                            None => warnings.push(format!(
                                "plugin '{}': host version '{}' could not be parsed; min_host_version '{}' not enforced",
                                plugin.name, env!("CARGO_PKG_VERSION"), min_host
                            )),
                            Some(host) => {
                                if host < required {
                                    issues.push(format!(
                                        "plugin '{}': host version '{}' is below required min_host_version '{}'",
                                        plugin.name, env!("CARGO_PKG_VERSION"), min_host
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            plugin.validation = PluginValidation {
                valid: issues.is_empty(),
                issues,
                warnings,
                granted_capabilities: Vec::new(),
            };
            // Each stage logs its outcome (Ch31 fix 8).
            for issue in &plugin.validation.issues {
                tracing::warn!(
                    target: "startup",
                    plugin = %plugin.name,
                    issue = %issue,
                    "Plugin isolated: validation failed"
                );
            }
            for warning in &plugin.validation.warnings {
                tracing::warn!(
                    target: "startup",
                    plugin = %plugin.name,
                    warning = %warning,
                    "Plugin validation warning"
                );
            }
            if plugin.validation.valid {
                tracing::info!(
                    target: "startup",
                    plugin = %plugin.name,
                    version = %plugin.version,
                    capabilities = plugin.capabilities.len(),
                    dependencies = plugin.dependencies.len(),
                    "Plugin validated"
                );
            }
        }
    }

    /// Assign permissions (Ch31 fix 8, PL6): for every valid, enabled
    /// plugin, grant the host capabilities mapped from its declared
    /// capability strings to the actor `plugin:<name>` (in-memory store +
    /// durable DB, Architecture 25.6/25.7). Invalid or disabled plugins
    /// receive no grants (isolation, PL7).
    fn apply_plugin_permissions(plugins: &mut [PluginInfo]) {
        for plugin in plugins.iter_mut() {
            if !plugin.validation.valid || !plugin.enabled {
                continue;
            }
            let actor = format!("plugin:{}", plugin.name);
            // The durable permissions table enforces a foreign key to the
            // identities table (Architecture 25.5/25.6): register the
            // plugin actor identity first so permission rows persist, using
            // the same pattern as register_mcp_caller_identity. Never set
            // this actor as the dispatch current-actor: the MCP caller owns
            // that slot.
            let identity = crate::security::Identity {
                id: actor.clone(),
                name: plugin.name.clone(),
                actor_type: "plugin".to_string(),
            };
            if let Err(e) = crate::security::identity::register_identity(&identity) {
                tracing::warn!(
                    target: "startup",
                    plugin = %plugin.name,
                    error = %e,
                    "Plugin actor identity persistence failed; in-memory identity remains active"
                );
            }
            let mut granted: Vec<String> = Vec::new();
            for capability in &plugin.capabilities {
                let declared = capability.trim();
                match Self::map_plugin_capability(declared) {
                    Some(host_capability) => {
                        match crate::security::grant_actor_capability(&actor, &host_capability) {
                            Ok(()) => {
                                granted.push(host_capability.label().to_string());
                            }
                            Err(e) => {
                                tracing::warn!(
                                    target: "startup",
                                    plugin = %plugin.name,
                                    capability = %declared,
                                    error = %e,
                                    "Failed to persist plugin capability grant"
                                );
                            }
                        }
                    }
                    None => {
                        tracing::warn!(
                            target: "startup",
                            plugin = %plugin.name,
                            capability = %declared,
                            "Plugin capability not mapped to a host capability; no grant assigned"
                        );
                        plugin.validation.warnings.push(format!(
                            "plugin '{}': capability '{}' has no host mapping; no grant assigned",
                            plugin.name, declared
                        ));
                    }
                }
            }
            tracing::info!(
                target: "startup",
                plugin = %plugin.name,
                actor = %actor,
                granted_capabilities = granted.len(),
                "Plugin permissions assigned"
            );
            plugin.validation.granted_capabilities = granted;
        }
    }

    /// Register the tool definitions of valid, enabled plugins into the
    /// global tool registry (Ch31 fix 8, PL2). Invalid or disabled plugins
    /// are isolated: their tools are never registered. Returns the number
    /// of tools newly added to the registry.
    fn register_discovered_plugin_tools(plugins: &[PluginInfo]) -> usize {
        let mut total = 0usize;
        for plugin in plugins {
            if !plugin.validation.valid || !plugin.enabled {
                continue;
            }
            let tool_defs: Vec<crate::api::mcp::McpTool> = plugin
                .tools
                .iter()
                .map(|tool| crate::api::mcp::McpTool {
                    name: tool.name.clone(),
                    description: tool.description.clone(),
                    input_schema: tool.input_schema.clone(),
                })
                .collect();
            let added = crate::api::bridge::tools::register_plugin_tools(tool_defs);
            total += added;
            tracing::info!(
                target: "startup",
                plugin = %plugin.name,
                declared_tools = plugin.tools.len(),
                registered_tools = added,
                "Plugin tools submitted to the tool registry"
            );
        }
        total
    }

    /// Map a plugin-declared capability string to a host security
    /// capability (Ch31 fix 8, PL6). The plugin-facing vocabulary is
    /// documented in the module header; unrecognized strings yield None
    /// (a validation warning, never a crash).
    fn map_plugin_capability(declared: &str) -> Option<crate::security::full::Capability> {
        match declared {
            "memory.read" => Some(crate::security::full::Capability::ReadMemory),
            "memory.write" => Some(crate::security::full::Capability::WriteMemory),
            "tools.execute" => Some(crate::security::full::Capability::ExecuteTool),
            "knowledge.modify" => Some(crate::security::full::Capability::ModifyKnowledge),
            "plans.execute" => Some(crate::security::full::Capability::ExecutePlan),
            "audit.read" => Some(crate::security::full::Capability::AccessAudit),
            "security.modify" => Some(crate::security::full::Capability::ModifySecurity),
            other => {
                tracing::debug!(
                    capability = %other,
                    "Unmapped plugin capability string"
                );
                None
            }
        }
    }
}

/// Parse a dot-separated numeric version into comparable segments
/// (Ch31 fix 8, PL4/PL5). Returns None when the version is empty or any
/// segment is not a number.
fn parse_version_segments(version: &str) -> Option<Vec<u64>> {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut segments: Vec<u64> = Vec::new();
    for part in trimmed.split('.') {
        match part.parse::<u64>() {
            Ok(value) => segments.push(value),
            Err(e) => {
                tracing::debug!(
                    version = %version,
                    segment = %part,
                    error = %e,
                    "Invalid version segment"
                );
                return None;
            }
        }
    }
    Some(segments)
}

/// Check a concrete plugin version against a declared requirement
/// (Ch31 fix 8, PL4). Requirement forms: ">=x", ">x", "<=x", "<x",
/// "=x", or a bare "x" (exact match). Segments are compared numerically,
/// padded with zeros to equal length. Unparseable versions or requirements
/// never satisfy.
fn version_satisfies(concrete: &str, requirement: &str) -> bool {
    let trimmed = requirement.trim();
    if trimmed.is_empty() {
        return false;
    }
    let (operator, version_part) = if let Some(rest) = trimmed.strip_prefix(">=") {
        (">=", rest)
    } else if let Some(rest) = trimmed.strip_prefix("<=") {
        ("<=", rest)
    } else if let Some(rest) = trimmed.strip_prefix('>') {
        (">", rest)
    } else if let Some(rest) = trimmed.strip_prefix('<') {
        ("<", rest)
    } else if let Some(rest) = trimmed.strip_prefix('=') {
        ("=", rest)
    } else {
        ("=", trimmed)
    };
    let concrete_segments = match parse_version_segments(concrete) {
        Some(segments) => segments,
        None => return false,
    };
    let required_segments = match parse_version_segments(version_part) {
        Some(segments) => segments,
        None => return false,
    };
    let width = concrete_segments.len().max(required_segments.len());
    let mut left = concrete_segments;
    left.resize(width, 0);
    let mut right = required_segments;
    right.resize(width, 0);
    let ordering = left.cmp(&right);
    match operator {
        ">=" => ordering != Ordering::Less,
        ">" => ordering == Ordering::Greater,
        "<=" => ordering != Ordering::Greater,
        "<" => ordering == Ordering::Less,
        "=" => ordering == Ordering::Equal,
        other => {
            tracing::warn!(
                requirement = %other,
                "Unrecognized version requirement operator; treated as unsatisfied"
            );
            false
        }
    }
}
