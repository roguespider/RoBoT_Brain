//! Model Manager — Per Architecture Chapter 3X (AI Runtime).
//!
//! Manages the lifecycle of AI models: loading, unloading, and validation.
//! Tracks active model metadata and coordinates with ResourceManager for
//! memory accounting.

use std::collections::HashMap;
use std::sync::Mutex;

use super::device_manager::{DeviceManager, DeviceType};
use super::resource_manager::ResourceManager;

/// Status of a loaded model.
#[derive(Debug, Clone, PartialEq)]
pub enum ModelStatus {
    /// Model is loaded and active on a device.
    Loaded,
    /// Model has been unloaded and is no longer active.
    Unloaded,
    /// Model failed to load.
    Failed(String),
}

/// Metadata for a loaded AI model.
#[derive(Debug, Clone)]
pub struct ModelInfo {
    /// Model name identifier.
    pub name: String,
    /// Path to the model file / source.
    pub path: String,
    /// Device the model is loaded on.
    pub device: DeviceType,
    /// Model size in bytes (approximation).
    pub size_bytes: u64,
    /// Current load status.
    pub status: ModelStatus,
    /// Timestamp when the model was loaded.
    pub loaded_at: chrono::DateTime<chrono::Utc>,
}

/// Model Manager for AI model lifecycle management.
pub struct ModelManager {
    /// Currently loaded models keyed by name.
    loaded_models: Mutex<HashMap<String, ModelInfo>>,
    /// Hardware resource tracker for memory accounting.
    resource_manager: ResourceManager,
    /// Optional device manager for hardware selection.
    device_manager: Option<DeviceManager>,
}

impl ModelManager {
    /// Create a new model manager.
    pub fn new() -> Self {
        let device_manager = DeviceManager::new();
        let default_device = Self::detect_default_device(&device_manager);
        tracing::debug!(
            default_device = %default_device,
            "ModelManager initialized"
        );
        Self {
            loaded_models: Mutex::new(HashMap::new()),
            resource_manager: ResourceManager::new(),
            device_manager: Some(device_manager),
        }
    }

    /// Detect the default device: prefer GPU, fall back to CPU.
    fn detect_default_device(dm: &DeviceManager) -> DeviceType {
        let devices = dm.list_devices();
        devices
            .iter()
            .find_map(|id| {
                dm.get_device(id)
                    .filter(|d| d.device_type != DeviceType::Cpu && d.available)
                    .map(|d| d.device_type)
            })
            .unwrap_or(DeviceType::Cpu)
    }

    /// Load a model into memory.
    ///
    /// Validates the model name, selects a device, creates a model info entry,
    /// and registers the memory allocation with the resource manager.
    pub fn load_model(&self, model_name: &str) -> Result<(), String> {
        if model_name.trim().is_empty() {
            return Err("model name cannot be empty".to_string());
        }

        let loaded = self.loaded_models.lock().unwrap_or_else(|e| e.into_inner());
        if loaded.contains_key(model_name) {
            return Err(format!("model '{model_name}' is already loaded"));
        }
        drop(loaded);

        let device = self.select_device();
        let now = chrono::Utc::now();

        let info = ModelInfo {
            name: model_name.to_string(),
            path: model_name.to_string(),
            device,
            size_bytes: 0,
            status: ModelStatus::Loaded,
            loaded_at: now,
        };

        // Register memory allocation with ResourceManager
        let allocated = self.resource_manager.track_allocation(info.size_bytes);

        // Persist the loaded model
        let mut loaded = self.loaded_models.lock().unwrap_or_else(|e| e.into_inner());
        loaded.insert(model_name.to_string(), info.clone());
        tracing::info!(
            model = model_name,
            device = %info.device,
            allocated_bytes = allocated,
            "Model loaded successfully"
        );
        Ok(())
    }

    /// Unload a model from memory.
    ///
    /// Updates status to Unloaded, removes from the loaded set,
    /// and frees the associated resource allocation.
    pub fn unload_model(&self, model_name: &str) -> Result<(), String> {
        let mut loaded = self.loaded_models.lock().unwrap_or_else(|e| e.into_inner());

        let info = loaded
            .get_mut(model_name)
            .ok_or_else(|| format!("model '{model_name}' is not loaded"))?;

        let size = info.size_bytes;
        info.status = ModelStatus::Unloaded;

        drop(loaded);

        self.resource_manager.free_allocation(size);

        // Remove from tracked models
        let mut loaded = self.loaded_models.lock().unwrap_or_else(|e| e.into_inner());
        loaded.remove(model_name);
        tracing::info!(model = model_name, "Model unloaded");
        Ok(())
    }

    /// List all loaded models with their metadata.
    pub fn list_models(&self) -> Vec<ModelInfo> {
        let loaded = self.loaded_models.lock().unwrap_or_else(|e| e.into_inner());
        loaded.values().cloned().collect()
    }

    /// List all loaded model names (convenience method).
    pub fn list_model_names(&self) -> Vec<String> {
        let loaded = self.loaded_models.lock().unwrap_or_else(|e| e.into_inner());
        loaded.keys().cloned().collect()
    }

    /// Load a model from a file path.
    ///
    /// Extracts the model name from the file path and delegates to load_model.
    pub fn load_from_file(&self, path: &str) -> Result<(), String> {
        if path.trim().is_empty() {
            return Err("file path cannot be empty".to_string());
        }

        let name = path
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .rsplit('\\')
            .next()
            .unwrap_or(path);

        if name.trim().is_empty() {
            return Err("could not extract model name from path".to_string());
        }

        let info = ModelInfo {
            name: name.to_string(),
            path: path.to_string(),
            device: self.select_device(),
            size_bytes: 0,
            status: ModelStatus::Loaded,
            loaded_at: chrono::Utc::now(),
        };

        let allocated = self.resource_manager.track_allocation(info.size_bytes);

        self.loaded_models
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.to_string(), info.clone());

        tracing::info!(
            model = name,
            path = path,
            device = %info.device,
            allocated_bytes = allocated,
            "Model loaded from file"
        );
        Ok(())
    }

    /// Unload all loaded models and free their resources.
    pub fn unload_all(&self) {
        let loaded = self.loaded_models.lock().unwrap_or_else(|e| e.into_inner());
        let models: Vec<String> = loaded.keys().cloned().collect();
        drop(loaded);

        for name in &models {
            if let Err(e) = self.unload_model(name) {
                tracing::warn!(model = name, error = %e, "Failed to unload model during cleanup");
            }
        }

        tracing::info!("All models unloaded");
    }

    /// Get resource statistics (memory usage, GPU availability).
    pub fn resource_stats(&self) -> (u64, u64, u64) {
        let stats = self.resource_manager.stats();
        (
            stats.available_system_memory_mb,
            stats.available_gpu_memory_mb,
            stats.tracked_allocation_bytes,
        )
    }

    /// Select a device for model loading: prefer GPU, fall back to CPU.
    fn select_device(&self) -> DeviceType {
        match &self.device_manager {
            Some(dm) => Self::detect_default_device(dm),
            None => DeviceType::Cpu,
        }
    }
}

impl Default for ModelManager {
    fn default() -> Self {
        Self::new()
    }
}
