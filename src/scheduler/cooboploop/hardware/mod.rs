// /src/CoObOpLoop/hardware.rs
// Hardware profiling for the CoObOpLoop system.

pub mod probes;
pub mod types;

pub use types::HardwareProfile;

/// Replaceable hardware detection contract (§22 / T15.5).
pub trait HardwareAdapter {
    fn detect(&self) -> HardwareProfile;
}

/// Default hardware adapter backed by the platform probes in this module (§22 / T15.12).
#[derive(Clone, Default)]
pub struct DefaultHardwareAdapter;

impl HardwareAdapter for DefaultHardwareAdapter {
    fn detect(&self) -> HardwareProfile {
        Self::detect_inner()
    }
}

/// Process-wide TTL cache for the hardware profile: a full OS probe shells
/// out to platform tools (several seconds), so all detection paths share
/// one cached profile that refreshes at most every 300 seconds.
fn cached_profile() -> std::sync::MutexGuard<'static, (std::time::Instant, HardwareProfile)> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<(std::time::Instant, HardwareProfile)>> =
        std::sync::OnceLock::new();
    const PROBE_TTL: std::time::Duration = std::time::Duration::from_secs(300);
    let cache = CACHE.get_or_init(|| {
        std::sync::Mutex::new((std::time::Instant::now(), probes::detect_profile()))
    });
    let mut guard = match cache.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    if guard.0.elapsed() >= PROBE_TTL {
        *guard = (std::time::Instant::now(), probes::detect_profile());
    }
    guard
}

impl DefaultHardwareAdapter {
    fn detect_inner() -> HardwareProfile {
        cached_profile().1.clone()
    }
}

/// Hardware discovery for detecting system capabilities.
pub struct HardwareDiscovery {
    current_profile: Option<HardwareProfile>,
    snapshots: Vec<HardwareProfile>,
    /// Hardware change descriptions from the most recent change detection
    /// (Fix 14 / CoObOpLoop.md §7 OBSERVE: last-change diff).
    last_changes: Vec<String>,
}

impl HardwareDiscovery {
    pub fn new() -> Self {
        Self {
            current_profile: None,
            snapshots: Vec::new(),
            last_changes: Vec::new(),
        }
    }

    /// Detect hardware and return the profile.
    pub fn detect(&self) -> Option<HardwareProfile> {
        Some(DefaultHardwareAdapter::detect_inner())
    }

    /// Get the current hardware profile.
    pub fn current_profile(&self) -> Option<&HardwareProfile> {
        self.current_profile.as_ref()
    }

    /// Set the current hardware profile.
    pub fn set_profile(&mut self, profile: HardwareProfile) {
        self.current_profile = Some(profile);
    }

    /// Update snapshots with the latest detection.
    pub fn update_snapshots(&mut self) {
        if let Some(profile) = self.detect() {
            self.snapshots.push(profile);
        }
    }

    /// Get the latest snapshot.
    pub fn latest_snapshot(&self) -> Option<&HardwareProfile> {
        self.snapshots.last()
    }

    /// Detect hardware changes since the last snapshot (§12 / T-COO-44).
    pub fn detect_hardware_changes(&mut self) -> Vec<String> {
        let mut changes = Vec::new();
        let new_profile = self.detect().unwrap_or_default();

        if let Some(old_profile) = &self.current_profile {
            if new_profile.cpu_model != old_profile.cpu_model {
                changes.push(format!(
                    "CPU model changed: {} -> {}",
                    old_profile.cpu_model, new_profile.cpu_model
                ));
            }
            if new_profile.cpu_cores != old_profile.cpu_cores {
                changes.push(format!(
                    "CPU cores changed: {} -> {}",
                    old_profile.cpu_cores, new_profile.cpu_cores
                ));
            }
            if new_profile.memory_total_mb != old_profile.memory_total_mb {
                changes.push(format!(
                    "Memory changed: {}MB -> {}MB",
                    old_profile.memory_total_mb, new_profile.memory_total_mb
                ));
            }
            if new_profile.gpu_model != old_profile.gpu_model {
                changes.push(format!(
                    "GPU changed: {:?} -> {:?}",
                    old_profile.gpu_model, new_profile.gpu_model
                ));
            }
            if new_profile.network_interfaces.len() != old_profile.network_interfaces.len() {
                changes.push(format!(
                    "Network interfaces changed: {} -> {}",
                    old_profile.network_interfaces.len(),
                    new_profile.network_interfaces.len()
                ));
            }
            if new_profile.storage_total_gb != old_profile.storage_total_gb {
                changes.push(format!(
                    "Storage changed: {:.1}GB -> {:.1}GB",
                    old_profile.storage_total_gb, new_profile.storage_total_gb
                ));
            }
            if new_profile.accelerators != old_profile.accelerators {
                changes.push(format!(
                    "Accelerators changed: {:?} -> {:?}",
                    old_profile.accelerators, new_profile.accelerators
                ));
            }
            if new_profile.connected_devices.len() != old_profile.connected_devices.len() {
                changes.push(format!(
                    "Connected devices changed: {} -> {}",
                    old_profile.connected_devices.len(),
                    new_profile.connected_devices.len()
                ));
            }
            if new_profile.supported_runtimes != old_profile.supported_runtimes {
                changes.push("Supported runtimes changed".to_string());
            }
            if new_profile.thermal_state != old_profile.thermal_state {
                changes.push(format!(
                    "Thermal state changed: {} -> {}",
                    old_profile.thermal_state, new_profile.thermal_state
                ));
            }
        }

        self.current_profile = Some(new_profile.clone());
        self.last_changes = changes.clone();
        changes
    }

    /// Number of hardware changes recorded by the most recent change
    /// detection (Fix 14 / CoObOpLoop.md §7 OBSERVE).
    pub fn last_change_count(&self) -> usize {
        self.last_changes.len()
    }
}

impl Default for HardwareDiscovery {
    fn default() -> Self {
        Self::new()
    }
}

/// Derive the bounded runtime tier from a hardware profile (G7 / doc §12
/// stages 4-5: Runtime Selection / Model-Workload Adaptation).
///
/// Bounded mapping — exactly three tiers, in evaluation order:
/// 1. `"lightweight"` when compute pressure exceeds 0.8 AND fewer than 4
///    compute units are available: the machine is both busy and small, so
///    the loop should prefer the lightest runtime/workload configuration.
/// 2. `"standard"` when a GPU is present OR at least 4 compute units are
///    available: the default tier for adequately resourced machines.
/// 3. `"minimal"` otherwise: constrained (no GPU, few compute units) but
///    not under heavy pressure.
///
/// Compute pressure is `current_utilization_percent / 100.0`. Full model
/// switching is AI-Runtime-scoped and deferred per AGENTS.md (local-first,
/// Candle built last); this tier is the persisted, observable selection
/// decision the cognitive cycle records on the shared hardware registry.
pub fn derive_runtime_tier(profile: &HardwareProfile) -> &'static str {
    let compute_pressure = profile.current_utilization_percent / 100.0;
    if compute_pressure > 0.8 && profile.available_compute_units < 4.0 {
        "lightweight"
    } else if profile.gpu_model.is_some() || profile.available_compute_units >= 4.0 {
        "standard"
    } else {
        "minimal"
    }
}

/// Hardware registry for persisting hardware snapshots to SQLite.
pub struct HardwareRegistry {
    connection: Option<rusqlite::Connection>,
    /// Runtime tier selected from the latest hardware profile (G7 / §12
    /// stages 4-5). Held on the shared registry so the MCP
    /// cooboploop_get_hardware_profile tool surfaces the decision instead
    /// of it living only in trace logs.
    runtime_tier: Option<String>,
}

impl HardwareRegistry {
    /// Open or create the hardware registry database.
    pub fn open(database_path: &str) -> Result<Self, String> {
        let conn = rusqlite::Connection::open(database_path)
            .map_err(|e| format!("Failed to open hardware database: {}", e))?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS hardware_snapshots (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                cpu_model TEXT,
                cpu_cores INTEGER,
                memory_total_mb INTEGER,
                memory_available_mb INTEGER,
                storage_total_gb REAL,
                storage_available_gb REAL,
                gpu_model TEXT,
                network_interfaces TEXT,
                thermal_state TEXT,
                supported_runtimes TEXT,
                accelerators TEXT,
                connected_devices TEXT,
                current_utilization_percent REAL,
                available_compute_units REAL,
                thermal_state_detail TEXT,
                resource_state_summary TEXT,
                timestamp INTEGER NOT NULL
            )",
            [],
        )
        .map_err(|e| format!("Failed to create hardware_snapshots table: {}", e))?;

        Ok(Self {
            connection: Some(conn),
            runtime_tier: None,
        })
    }

    /// Update the registry with a new hardware profile.
    pub fn update(&mut self, profile: &HardwareProfile) -> Result<(), String> {
        let conn = self.connection.as_ref().ok_or("Database not open")?;
        let timestamp = chrono::Utc::now().timestamp();

        let network_json = serde_json::to_string(&profile.network_interfaces).unwrap_or_default();
        let runtimes_json = serde_json::to_string(&profile.supported_runtimes).unwrap_or_default();
        let accelerators_json = serde_json::to_string(&profile.accelerators).unwrap_or_default();
        let devices_json = serde_json::to_string(&profile.connected_devices).unwrap_or_default();

        conn.execute(
            "INSERT INTO hardware_snapshots (
                cpu_model, cpu_cores, memory_total_mb, memory_available_mb,
                storage_total_gb, storage_available_gb, gpu_model,
                network_interfaces, thermal_state, supported_runtimes,
                accelerators, connected_devices, current_utilization_percent,
                available_compute_units, thermal_state_detail, resource_state_summary,
                timestamp
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            rusqlite::params![
                profile.cpu_model,
                profile.cpu_cores,
                profile.memory_total_mb,
                profile.memory_available_mb,
                profile.storage_total_gb,
                profile.storage_available_gb,
                profile.gpu_model,
                network_json,
                profile.thermal_state,
                runtimes_json,
                accelerators_json,
                devices_json,
                profile.current_utilization_percent,
                profile.available_compute_units,
                profile.thermal_state_detail,
                profile.resource_state_summary,
                timestamp,
            ],
        )
        .map_err(|e| format!("Failed to insert hardware snapshot: {}", e))?;

        Ok(())
    }

    /// Record the runtime tier selected from the current hardware profile
    /// (G7 / §12 stages 4-5). Called by the cognitive cycle's hardware
    /// stage after each profile update.
    pub fn set_runtime_tier(&mut self, tier: &str) {
        self.runtime_tier = Some(tier.to_string());
    }

    /// The currently selected runtime tier, if the cognitive cycle has
    /// recorded one since startup (G7 / §12).
    pub fn runtime_tier(&self) -> Option<&str> {
        self.runtime_tier.as_deref()
    }

    /// Get the latest hardware profile from the registry.
    pub fn latest(&self) -> Option<HardwareProfile> {
        let conn = self.connection.as_ref()?;
        let mut stmt = conn
            .prepare(
                "SELECT cpu_model, cpu_cores, memory_total_mb, memory_available_mb,
                    storage_total_gb, storage_available_gb, gpu_model,
                    network_interfaces, thermal_state, supported_runtimes,
                    accelerators, connected_devices, current_utilization_percent,
                    available_compute_units, thermal_state_detail, resource_state_summary
             FROM hardware_snapshots ORDER BY timestamp DESC LIMIT 1",
            )
            .ok()?;

        stmt.query_row([], |row| {
            Ok(HardwareProfile {
                cpu_model: row.get(0).unwrap_or_default(),
                cpu_cores: row.get(1).unwrap_or(0),
                memory_total_mb: row.get(2).unwrap_or(0),
                memory_available_mb: row.get(3).unwrap_or(0),
                storage_total_gb: row.get(4).unwrap_or(0.0),
                storage_available_gb: row.get(5).unwrap_or(0.0),
                gpu_model: row.get(6).ok(),
                network_interfaces: row
                    .get(7)
                    .ok()
                    .and_then(|s: String| serde_json::from_str(&s).ok())
                    .unwrap_or_default(),
                thermal_state: row.get(8).unwrap_or_default(),
                supported_runtimes: row
                    .get(9)
                    .ok()
                    .and_then(|s: String| serde_json::from_str(&s).ok())
                    .unwrap_or_default(),
                accelerators: row
                    .get(10)
                    .ok()
                    .and_then(|s: String| serde_json::from_str(&s).ok())
                    .unwrap_or_default(),
                connected_devices: row
                    .get(11)
                    .ok()
                    .and_then(|s: String| serde_json::from_str(&s).ok())
                    .unwrap_or_default(),
                current_utilization_percent: row.get(12).unwrap_or(0.0),
                available_compute_units: row.get(13).unwrap_or(0.0),
                thermal_state_detail: row.get(14).unwrap_or_default(),
                resource_state_summary: row.get(15).unwrap_or_default(),
            })
        })
        .ok()
    }
}
