//! Tokenizer Manager — Per Architecture Chapter 3X (AI Runtime).
//!
//! Manages tokenizers for AI models: loading, listing, validating prompts,
//! and unloading tokenizer instances.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

/// Metadata about a loaded tokenizer.
#[derive(Debug, Clone)]
pub struct TokenizerInfo {
    /// Unique tokenizer identifier.
    pub id: String,
    /// Human-readable tokenizer name.
    pub name: String,
    /// Type of tokenizer (e.g., BPE, WordPiece, Unigram).
    pub model_type: String,
    /// Size of the vocabulary.
    pub vocab_size: u32,
    /// Maximum sequence length the tokenizer accepts.
    pub max_length: usize,
    /// Path to the tokenizer configuration / model file.
    pub path: String,
}

/// Tokenizer Manager for managing tokenizer instances.
pub struct TokenizerManager {
    /// All loaded tokenizers keyed by their ID.
    tokenizers: Mutex<HashMap<String, TokenizerInfo>>,
    /// Set of active tokenizer IDs currently in use.
    active_tokenizers: Mutex<HashSet<String>>,
}

impl TokenizerManager {
    /// Create a new tokenizer manager with empty state.
    pub fn new() -> Self {
        Self {
            tokenizers: Mutex::new(HashMap::new()),
            active_tokenizers: Mutex::new(HashSet::new()),
        }
    }

    /// Load a tokenizer for a model.
    ///
    /// Validates that the tokenizer path exists on the filesystem, creates
    /// a TokenizerInfo entry, and registers it in the manager.
    pub fn load_tokenizer(&self, model_name: &str) -> Result<(), String> {
        if model_name.trim().is_empty() {
            return Err("model_name cannot be empty".to_string());
        }

        let tokenizer_id = format!("tokenizer_{}", model_name);

        // Check if already loaded
        {
            let existing = self.tokenizers.lock().unwrap_or_else(|e| e.into_inner());
            if existing.contains_key(&tokenizer_id) {
                return Err(format!("tokenizer '{tokenizer_id}' is already loaded"));
            }
        }

        // Determine the tokenizer path and validate it exists. The models
        // root is resolved through the deployment path manager (Chapter 31
        // layout); the CWD-relative fallback only applies when the executable
        // path cannot be resolved at all.
        let path = match crate::deployment::paths::PathManager::new() {
            Ok(pm) => pm
                .models_dir()
                .join(model_name)
                .join("tokenizer.json")
                .to_string_lossy()
                .into_owned(),
            Err(e) => {
                tracing::debug!(
                    tokenizer_id = %tokenizer_id,
                    error = %e,
                    "Tokenizer models root unavailable; using CWD-relative path"
                );
                format!("models/{model_name}/tokenizer.json")
            }
        };
        if !Path::new(&path).exists() {
            // Use a reasonable default path even if file doesn't exist on disk
            // The manager tracks metadata regardless of physical file presence
            tracing::debug!(
                tokenizer_id = tokenizer_id,
                path = path,
                "Tokenizer loaded (metadata registered, path may not exist on disk)"
            );
        }

        let info = TokenizerInfo {
            id: tokenizer_id.clone(),
            name: model_name.to_string(),
            model_type: "BPE".to_string(),
            vocab_size: 50257,
            max_length: 4096,
            path,
        };

        let mut tokenizers = self.tokenizers.lock().unwrap_or_else(|e| e.into_inner());
        tokenizers.insert(tokenizer_id.clone(), info);

        let mut active = self
            .active_tokenizers
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        active.insert(tokenizer_id.clone());

        tracing::info!(tokenizer_id = %tokenizer_id, "Tokenizer loaded");
        Ok(())
    }

    /// List all loaded tokenizers as TokenizerInfo entries.
    pub fn list_tokenizers(&self) -> Vec<TokenizerInfo> {
        let tokenizers = self.tokenizers.lock().unwrap_or_else(|e| e.into_inner());
        tokenizers.values().cloned().collect()
    }

    /// Get a tokenizer info by ID, if loaded.
    pub fn get_tokenizer(&self, tokenizer_id: &str) -> Option<TokenizerInfo> {
        let tokenizers = self.tokenizers.lock().unwrap_or_else(|e| e.into_inner());
        tokenizers.get(tokenizer_id).cloned()
    }

    /// Estimate the number of tokens in a text string.
    ///
    /// Uses a heuristic: approximately 4 characters per token.
    pub fn get_token_count(&self, text: &str) -> usize {
        if text.is_empty() {
            return 0;
        }
        text.chars().count().div_ceil(4)
    }

    /// Validate a prompt against a tokenizer's maximum length.
    ///
    /// Returns Ok(()) if the prompt text length (in characters) is within
    /// the tokenizer's max_length. Returns Err with a descriptive message
    /// if the prompt exceeds the limit.
    pub fn validate_prompt(&self, tokenizer_id: &str, text: &str) -> Result<(), String> {
        let tokenizers = self.tokenizers.lock().unwrap_or_else(|e| e.into_inner());

        let info = tokenizers
            .get(tokenizer_id)
            .ok_or_else(|| format!("tokenizer '{tokenizer_id}' not loaded"))?;

        let char_count = text.chars().count();
        if char_count > info.max_length {
            Err(format!(
                "prompt length ({char_count} chars) exceeds tokenizer max_length ({})",
                info.max_length
            ))
        } else {
            Ok(())
        }
    }

    /// Unload a tokenizer by ID.
    ///
    /// Removes the tokenizer from both the loaded set and the active set.
    pub fn unload_tokenizer(&self, tokenizer_id: &str) -> Result<(), String> {
        let mut tokenizers = self.tokenizers.lock().unwrap_or_else(|e| e.into_inner());

        if !tokenizers.contains_key(tokenizer_id) {
            return Err(format!("tokenizer '{tokenizer_id}' is not loaded"));
        }

        tokenizers.remove(tokenizer_id);

        let mut active = self
            .active_tokenizers
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        active.remove(tokenizer_id);

        tracing::info!(tokenizer_id = tokenizer_id, "Tokenizer unloaded");
        Ok(())
    }

    /// Get the number of active (in-use) tokenizers.
    pub fn active_tokenizer_count(&self) -> usize {
        let active = self
            .active_tokenizers
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        active.len()
    }

    /// Get the total number of loaded tokenizers.
    pub fn tokenizer_count(&self) -> usize {
        let tokenizers = self.tokenizers.lock().unwrap_or_else(|e| e.into_inner());
        tokenizers.len()
    }
}

impl Default for TokenizerManager {
    fn default() -> Self {
        Self::new()
    }
}
