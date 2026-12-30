//! Model Validation — Per Architecture Chapter 3X (AI Runtime).
//!
//! Validates model files before activation: file integrity, metadata,
//! tokenizer compatibility, and runtime compatibility.

use std::fs;
use std::path::Path;

/// Options controlling which validation checks to perform.
#[derive(Debug, Clone)]
pub struct ValidationOptions {
    /// Check file existence and basic integrity.
    pub check_file_integrity: bool,
    /// Check metadata JSON if present.
    pub check_metadata: bool,
    /// Verify tokenizer files (tokenizer.json, vocab files).
    pub check_tokenizer_compat: bool,
    /// Check runtime compatibility (model architecture, config).
    pub check_runtime_compat: bool,
}

impl Default for ValidationOptions {
    fn default() -> Self {
        Self {
            check_file_integrity: true,
            check_metadata: true,
            check_tokenizer_compat: true,
            check_runtime_compat: true,
        }
    }
}

/// Result of model validation.
#[derive(Debug, Clone)]
pub struct ValidationResult {
    /// Whether the model passed all checks.
    pub valid: bool,
    /// Errors that prevent the model from loading.
    pub errors: Vec<String>,
    /// Warnings that do not prevent loading.
    pub warnings: Vec<String>,
}

impl Default for ValidationResult {
    fn default() -> Self {
        Self {
            valid: true,
            errors: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

impl ValidationResult {
    /// Create a new validation result.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record an error (marks result as invalid).
    pub fn add_error(&mut self, error: impl Into<String>) {
        self.errors.push(error.into());
        self.valid = false;
    }

    /// Record a warning (does not invalidate).
    pub fn add_warning(&mut self, warning: impl Into<String>) {
        self.warnings.push(warning.into());
    }

    /// Merge another result's findings into this one.
    pub fn merge(&mut self, other: &ValidationResult) {
        if !other.valid {
            self.valid = false;
        }
        self.errors.extend(other.errors.clone());
        self.warnings.extend(other.warnings.clone());
    }
}

/// Validate a model at the given path.
///
/// Runs checks based on the provided `options`. Returns a `ValidationResult`
/// with any errors or warnings found.
pub fn validate_model(path: &str, options: &ValidationOptions) -> ValidationResult {
    let mut result = ValidationResult::new();

    if options.check_file_integrity {
        check_file_integrity(path, &mut result);
    }

    if options.check_metadata {
        check_metadata(path, &mut result);
    }

    if options.check_tokenizer_compat {
        check_tokenizer_compat(path, &mut result);
    }

    if options.check_runtime_compat {
        check_runtime_compat(path, &mut result);
    }

    result
}

/// Check that the model file or directory exists and is readable.
fn check_file_integrity(path: &str, result: &mut ValidationResult) {
    let p = Path::new(path);
    if !p.exists() {
        result.add_error(format!("model path does not exist: {path}"));
        return;
    }

    if p.is_dir() {
        // Directory-based model: check for required files
        let required_files = ["config.json", "model.safetensors", "tokenizer.json"];
        for file in &required_files {
            let full = p.join(file);
            if !full.exists() {
                result.add_warning(format!("optional model file missing: {}", full.display()));
            }
        }
    } else if p.is_file() {
        // Single-file model: check size
        match fs::metadata(p) {
            Ok(meta) => {
                if meta.len() < 1_048_576 {
                    // Less than 1 MB — likely corrupt or placeholder
                    result.add_warning(format!(
                        "model file is unusually small ({} bytes): {}",
                        meta.len(),
                        path
                    ));
                }
            }
            Err(e) => {
                result.add_error(format!("cannot read model file metadata: {e}"));
            }
        }
    } else {
        result.add_error(format!(
            "model path is not a regular file or directory: {path}"
        ));
    }
}

/// Parse and validate the model metadata JSON if present.
fn check_metadata(path: &str, result: &mut ValidationResult) {
    let config_path = Path::new(path);
    let config_file = if config_path.is_dir() {
        config_path.join("config.json")
    } else {
        config_path.with_extension("json")
    };

    if !config_file.exists() {
        result.add_warning("no config.json found — skipping metadata validation");
        return;
    }

    let content = match fs::read_to_string(&config_file) {
        Ok(c) => c,
        Err(e) => {
            result.add_error(format!("cannot read metadata file: {e}"));
            return;
        }
    };

    let parsed: serde_json::Value = match serde_json::from_str(&content) {
        Ok(v) => v,
        Err(e) => {
            result.add_error(format!("invalid JSON in metadata file: {e}"));
            return;
        }
    };

    // Check required fields
    if parsed.get("model_type").is_none() || parsed.get("architectures").is_none() {
        result.add_warning("metadata missing model_type or architectures field");
    }

    if parsed.get("vocab_size").and_then(|v| v.as_u64()) == Some(0) {
        result.add_warning("vocab_size is 0 in metadata");
    }
}

/// Check tokenizer files for basic compatibility.
fn check_tokenizer_compat(path: &str, result: &mut ValidationResult) {
    let tokenizer_path = Path::new(path);
    let tokenizer_file = if tokenizer_path.is_dir() {
        tokenizer_path.join("tokenizer.json")
    } else {
        // Check adjacent directory for tokenizer
        tokenizer_path.with_file_name("tokenizer.json")
    };

    if !tokenizer_file.exists() {
        result.add_warning("tokenizer.json not found — tokenizer compatibility check skipped");
        return;
    }

    let content = match fs::read_to_string(&tokenizer_file) {
        Ok(c) => c,
        Err(e) => {
            result.add_error(format!("cannot read tokenizer file: {e}"));
            return;
        }
    };

    let parsed: serde_json::Value = match serde_json::from_str(&content) {
        Ok(v) => v,
        Err(e) => {
            result.add_error(format!("invalid JSON in tokenizer file: {e}"));
            return;
        }
    };

    // Check that tokenizer has a valid model type
    if let Some(model_type) = parsed.get("model").and_then(|m| m.get("type")) {
        if let Some(t) = model_type.as_str() {
            let supported_types = ["BPE", "WordPiece", "Unigram", "SentencePiece", "CharLevel"];
            if !supported_types.contains(&t) {
                result.add_warning(format!(
                    "tokenizer model type '{t}' is not in the supported list"
                ));
            }
        }
    } else {
        result.add_warning("tokenizer JSON missing 'model.type' field");
    }

    // Check vocabulary size consistency
    if let Some(v) = parsed
        .get("model")
        .and_then(|m| m.get("vocab_size"))
        .and_then(|v| v.as_u64())
        .filter(|&x| x > 1_000_000)
    {
        result.add_warning(format!("tokenizer vocab_size is very large ({v})"));
    }
}

/// Check runtime compatibility: architecture, config version, etc.
fn check_runtime_compat(path: &str, result: &mut ValidationResult) {
    let config_path = Path::new(path);
    let config_file = if config_path.is_dir() {
        config_path.join("config.json")
    } else {
        config_path.with_extension("json")
    };

    if !config_file.exists() {
        // No config means we can't verify runtime compatibility
        result.add_warning("no config.json found — runtime compatibility check skipped");
        return;
    }

    let content = match fs::read_to_string(&config_file) {
        Ok(c) => c,
        Err(e) => {
            result.add_error(format!("cannot read config file: {e}"));
            return;
        }
    };

    let parsed: serde_json::Value = match serde_json::from_str(&content) {
        Ok(v) => v,
        Err(e) => {
            result.add_error(format!("invalid JSON in config file: {e}"));
            return;
        }
    };

    // Check architecture compatibility
    if let Some(arch_name) = parsed
        .get("architectures")
        .and_then(|a| a.as_array())
        .and_then(|a| a.first())
        .and_then(|a| a.as_str())
    {
        let known_architectures = [
            "LlamaForCausalLM",
            "GPT2LMHeadModel",
            "GPTNeoXForCausalLM",
            "MistralForCausalLM",
            "PhiForCausalLM",
            "BertForMaskedLM",
            "BertModel",
            "BgeModel",
        ];
        if !known_architectures.iter().any(|a| arch_name.contains(a)) {
            result.add_warning(format!(
                "unknown architecture '{arch_name}' — runtime may not support it"
            ));
        }
    }

    // Check hidden size consistency with attention heads
    if let Some((hidden_size, num_heads)) = parsed
        .get("hidden_size")
        .and_then(|v| v.as_u64())
        .zip(parsed.get("num_attention_heads").and_then(|v| v.as_u64()))
        .filter(|(h, n)| *h % *n != 0)
    {
        result.add_error(format!(
            "hidden_size ({hidden_size}) is not divisible by num_attention_heads ({num_heads})"
        ));
    }
}
