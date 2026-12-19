// Hardware profile type definitions for the CoObOpLoop system.

/// Hardware profile (§12 / T8.6) — includes extended awareness fields (§12 / T-COO-44).
/// All 11 hardware fields are persisted in the `hardware_snapshots` table:
/// accelerators, connected_devices, current_utilization_percent,
/// available_compute_units, thermal_state_detail, resource_state_summary.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct HardwareProfile {
    pub cpu_model: String,
    pub cpu_cores: u32,
    pub memory_total_mb: u64,
    pub memory_available_mb: u64,
    pub storage_total_gb: f64,
    pub storage_available_gb: f64,
    pub gpu_model: Option<String>,
    pub network_interfaces: Vec<String>,
    pub thermal_state: String,
    pub supported_runtimes: Vec<String>,
    // Added for §12 / T-COO-44: accelerators, connected devices, utilization,
    // available compute, detailed thermal/resource state.
    pub accelerators: Vec<String>,
    pub connected_devices: Vec<String>,
    pub current_utilization_percent: f32,
    pub available_compute_units: f32,
    pub thermal_state_detail: String,
    pub resource_state_summary: String,
}

impl Default for HardwareProfile {
    fn default() -> Self {
        Self {
            cpu_model: "unknown".to_string(),
            cpu_cores: 0,
            memory_total_mb: 0,
            memory_available_mb: 0,
            storage_total_gb: 0.0,
            storage_available_gb: 0.0,
            gpu_model: None,
            network_interfaces: Vec::new(),
            thermal_state: "unknown".to_string(),
            supported_runtimes: Vec::new(),
            accelerators: Vec::new(),
            connected_devices: Vec::new(),
            current_utilization_percent: 0.0,
            available_compute_units: 0.0,
            thermal_state_detail: "unknown".to_string(),
            resource_state_summary: "unknown".to_string(),
        }
    }
}
