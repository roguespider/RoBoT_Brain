//! Model Registry — Per Architecture Chapter 3X (AI Runtime).
//!
//! Registry of available AI models with metadata tracking.

use std::collections::HashMap;
use std::sync::Mutex;
use uuid::Uuid;

use crate::runtime::DeviceType;

/// Information about a registered model.
#[derive(Debug, Clone)]
pub struct ModelInfo {
    /// Unique identifier for this model registration.
    pub id: String,
    /// Model name identifier.
    pub name: String,
    /// Model category (e.g., "llm", "embedding", "vision").
    pub category: String,
    /// Semantic version of the model.
    pub version: String,
    /// Target device type.
    pub device: DeviceType,
    /// Path to the model file or source.
    pub path: String,
    /// Timestamp when the model was registered.
    pub registered_at: chrono::DateTime<chrono::Utc>,
}

/// Registry of available AI models.
pub struct ModelRegistry {
    models: Mutex<HashMap<String, ModelInfo>>,
}

impl ModelRegistry {
    /// Create a new model registry.
    pub fn new() -> Self {
        Self {
            models: Mutex::new(HashMap::new()),
        }
    }

    /// Register a model by name (uses defaults for category, version, device, path).
    pub fn register_model(&mut self, model_name: &str) {
        self.register_model_with_info(ModelInfo {
            id: Uuid::new_v4().to_string(),
            name: model_name.to_string(),
            category: "generic".to_string(),
            version: "0.0.1".to_string(),
            device: DeviceType::Cpu,
            path: model_name.to_string(),
            registered_at: chrono::Utc::now(),
        });
    }

    /// Register a model with full metadata.
    pub fn register_model_with_info(&mut self, info: ModelInfo) {
        let mut models = self.models.lock().unwrap_or_else(|e| e.into_inner());
        models.insert(info.name.clone(), info.clone());
        tracing::info!(
            model = info.name,
            id = info.id,
            category = info.category,
            version = info.version,
            "Model registered in registry"
        );
    }

    /// List all registered models with their metadata.
    pub fn list_models(&self) -> Vec<ModelInfo> {
        let models = self.models.lock().unwrap_or_else(|e| e.into_inner());
        models.values().cloned().collect()
    }

    /// List all registered model names (convenience method).
    pub fn list_model_names(&self) -> Vec<String> {
        let models = self.models.lock().unwrap_or_else(|e| e.into_inner());
        models.keys().cloned().collect()
    }

    /// Check if a model is registered by name.
    pub fn has_model(&self, model_name: &str) -> bool {
        let models = self.models.lock().unwrap_or_else(|e| e.into_inner());
        models.contains_key(model_name)
    }

    /// Check if a model is registered by ID.
    pub fn has_model_by_id(&self, model_id: &str) -> bool {
        let models = self.models.lock().unwrap_or_else(|e| e.into_inner());
        models.values().any(|m| m.id == model_id)
    }

    /// Get a registered model by name.
    pub fn get_model(&self, model_name: &str) -> Option<ModelInfo> {
        let models = self.models.lock().unwrap_or_else(|e| e.into_inner());
        models.get(model_name).cloned()
    }

    /// Get a registered model by ID.
    pub fn get_model_by_id(&self, model_id: &str) -> Option<ModelInfo> {
        let models = self.models.lock().unwrap_or_else(|e| e.into_inner());
        models.values().find(|m| m.id == model_id).cloned()
    }

    /// Get the number of registered models.
    pub fn model_count(&self) -> usize {
        let models = self.models.lock().unwrap_or_else(|e| e.into_inner());
        models.len()
    }

    /// Deregister a model by name.
    pub fn deregister_model(&mut self, model_name: &str) -> bool {
        let mut models = self.models.lock().unwrap_or_else(|e| e.into_inner());
        if models.remove(model_name).is_some() {
            tracing::info!(model = model_name, "Model deregistered from registry");
            true
        } else {
            tracing::debug!(model = model_name, "Model not found in registry");
            false
        }
    }

    /// Deregister a model by ID.
    pub fn deregister_model_by_id(&mut self, model_id: &str) -> bool {
        let mut models = self.models.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(info) = models.values().find(|m| m.id == model_id) {
            let name = info.name.clone();
            models.remove(&name);
            tracing::info!(model = name, "Model deregistered by ID from registry");
            true
        } else {
            tracing::debug!(model_id = model_id, "Model ID not found in registry");
            false
        }
    }

    /// Update a model's metadata by name.
    pub fn update_model(
        &mut self,
        model_name: &str,
        category: Option<&str>,
        version: Option<&str>,
    ) {
        let mut models = self.models.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(info) = models.get_mut(model_name) {
            if let Some(cat) = category {
                info.category = cat.to_string();
            }
            if let Some(ver) = version {
                info.version = ver.to_string();
            }
            tracing::debug!(model = model_name, "Model metadata updated in registry");
        }
    }
}

impl Default for ModelRegistry {
    fn default() -> Self {
        Self::new()
    }
}
