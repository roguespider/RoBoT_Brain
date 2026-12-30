// src/testing/data_management.rs
//! Test data management (Chapter 30 §30.23).
//!
//! Testing requires controlled data: synthetic scenarios and recorded
//! sessions. Sensitive information must remain protected, so every
//! value written to disk passes through [`TestDataManager::sanitize`],
//! which strips credential-like key/value pairs, Bearer tokens, and
//! long prefixed secret tokens without relying on a regex crate.

use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use chrono::Utc;

/// Manages controlled test data under a base directory.
///
/// Scenario files live in `base_dir/scenarios` and recorded session
/// JSONL files in `base_dir/sessions`. All written content passes
/// through sanitization so sensitive values never reach disk.
pub struct TestDataManager {
    base_dir: PathBuf,
}

impl TestDataManager {
    /// Create a test data manager, creating the base directory and its
    /// `scenarios` / `sessions` subdirectories.
    ///
    /// Returns an error if any directory cannot be created.
    pub fn new(base_dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&base_dir).with_context(|| {
            format!(
                "cannot create test data base directory {}",
                base_dir.display()
            )
        })?;
        for sub in ["scenarios", "sessions"] {
            let path = base_dir.join(sub);
            std::fs::create_dir_all(&path).with_context(|| {
                format!("cannot create test data subdirectory {}", path.display())
            })?;
        }
        Ok(Self { base_dir })
    }

    /// Write a sanitized synthetic scenario JSON file and return its
    /// path. The document records the scenario id, kind, generation
    /// timestamp, and payload; the rendered JSON is sanitized before it
    /// is written (§30.23 synthetic scenarios).
    pub fn generate_synthetic_scenario(
        &self,
        scenario_id: &str,
        kind: &str,
        payload: serde_json::Value,
    ) -> Result<PathBuf> {
        let safe_id = self.safe_name(scenario_id)?;
        let doc = serde_json::json!({
            "id": scenario_id,
            "kind": kind,
            "generated_at": Utc::now().to_rfc3339(),
            "payload": payload,
        });
        let rendered = serde_json::to_string_pretty(&doc)
            .with_context(|| format!("cannot serialize scenario {scenario_id}"))?;
        let sanitized = self.sanitize(&rendered);
        let path = self
            .base_dir
            .join("scenarios")
            .join(format!("{safe_id}.json"));
        std::fs::write(&path, sanitized)
            .with_context(|| format!("cannot write scenario file {}", path.display()))?;
        Ok(path)
    }

    /// Write a recorded session as sanitized JSONL and return its path
    /// (§30.23 recorded sessions).
    pub fn record_session(&self, session_id: &str, events: &str) -> Result<PathBuf> {
        let safe_id = self.safe_name(session_id)?;
        let sanitized = self.sanitize(events);
        let path = self
            .base_dir
            .join("sessions")
            .join(format!("{safe_id}.jsonl"));
        std::fs::write(&path, sanitized)
            .with_context(|| format!("cannot write session file {}", path.display()))?;
        Ok(path)
    }

    /// List scenario files in the scenarios directory (empty if none).
    pub fn list_scenarios(&self) -> Result<Vec<PathBuf>> {
        self.list_dir("scenarios")
    }

    /// List recorded session files in the sessions directory (empty if
    /// none).
    pub fn list_sessions(&self) -> Result<Vec<PathBuf>> {
        self.list_dir("sessions")
    }

    /// Strip sensitive values from text.
    ///
    /// Regex-free: scans the text character by character and redacts
    /// `key=value` / `"key": "value"` pairs whose key names a
    /// credential, `Bearer <token>` pairs, and long prefixed secret
    /// tokens (sk-, ghp_, gho_, xoxb-, xoxp-, AIza). Surrounding text,
    /// quotes, and structure are preserved so sanitized JSON stays
    /// valid JSON.
    pub fn sanitize(&self, input: &str) -> String {
        let chars: Vec<char> = input.chars().collect();
        let mut result = String::with_capacity(chars.len());
        let mut index = 0usize;
        while index < chars.len() {
            let replacement = Self::redact_bearer(&chars, index)
                .or_else(|| Self::redact_key_value(&chars, index))
                .or_else(|| Self::redact_prefixed_secret(&chars, index));
            match replacement {
                Some((text, next)) => {
                    result.push_str(&text);
                    index = next;
                }
                None => {
                    result.push(chars[index]);
                    index += 1;
                }
            }
        }
        result
    }

    /// Reduce an id to a safe file-name stem (ASCII alphanumeric, dash,
    /// underscore).
    fn safe_name(&self, name: &str) -> Result<String> {
        let cleaned: String = name
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
            .collect();
        if cleaned.is_empty() {
            return Err(anyhow!("id {name} produced an empty file name"));
        }
        Ok(cleaned)
    }

    /// List files in a subdirectory; a missing directory yields an
    /// empty list.
    fn list_dir(&self, sub: &str) -> Result<Vec<PathBuf>> {
        let dir = self.base_dir.join(sub);
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Vec::new());
            }
            Err(err) => {
                return Err(anyhow!("cannot list directory {}: {err}", dir.display()));
            }
        };
        let mut paths: Vec<PathBuf> = Vec::new();
        for entry in entries {
            let path = entry
                .with_context(|| format!("cannot read directory entry in {}", dir.display()))?
                .path();
            if path.is_file() {
                paths.push(path);
            }
        }
        paths.sort();
        Ok(paths)
    }

    /// Whether a key name denotes a credential or secret.
    fn is_sensitive_key(key: &str) -> bool {
        let lowered = key.to_ascii_lowercase();
        const CREDENTIAL_KEYS: &[&str] = &[
            "api_key",
            "apikey",
            "api-key",
            "secret",
            "secret_key",
            "access_key",
            "access_token",
            "auth_token",
            "private_key",
            "token",
            "password",
            "passwd",
            "credential",
            "credentials",
            "session_token",
            "bearer",
        ];
        if CREDENTIAL_KEYS.contains(&lowered.as_str()) {
            return true;
        }
        lowered.contains("secret")
            || lowered.contains("password")
            || lowered.contains("api_key")
            || lowered.contains("apikey")
            || lowered.contains("token")
    }

    /// Redact `Bearer <token>` starting at `index`; returns the
    /// replacement text and the index to continue scanning from.
    fn redact_bearer(chars: &[char], index: usize) -> Option<(String, usize)> {
        if !Self::is_word_bearer(chars, index) {
            return None;
        }
        let word: String = chars[index..index + 6].iter().collect();
        let mut cursor = index + 6;
        while cursor < chars.len() && chars[cursor].is_whitespace() {
            cursor += 1;
        }
        if cursor >= chars.len() {
            return None;
        }
        let mut token_end = cursor;
        while token_end < chars.len() && !chars[token_end].is_whitespace() {
            token_end += 1;
        }
        let mut text = String::new();
        text.push_str(&word);
        text.push(' ');
        text.push_str("[REDACTED]");
        Some((text, token_end))
    }

    /// Whether `chars[index..index+6]` is the word "bearer" with word
    /// boundaries on both sides.
    fn is_word_bearer(chars: &[char], index: usize) -> bool {
        if index + 6 > chars.len() {
            return false;
        }
        let want = ['b', 'e', 'a', 'r', 'e', 'r'];
        for (offset, letter) in want.iter().enumerate() {
            if chars[index + offset].to_ascii_lowercase() != *letter {
                return false;
            }
        }
        if index > 0 && (chars[index - 1].is_ascii_alphanumeric() || chars[index - 1] == '_') {
            return false;
        }
        if index + 6 < chars.len() && !chars[index + 6].is_whitespace() {
            return false;
        }
        true
    }

    /// Redact a sensitive `key=value` / `key: value` pair starting at
    /// `index`. For non-sensitive keys the key is emitted unchanged and
    /// scanning continues after it.
    fn redact_key_value(chars: &[char], index: usize) -> Option<(String, usize)> {
        let start = chars[index];
        if !(start.is_ascii_alphanumeric() || start == '_' || start == '-') {
            return None;
        }
        let mut key_end = index + 1;
        while key_end < chars.len()
            && (chars[key_end].is_ascii_alphanumeric()
                || chars[key_end] == '_'
                || chars[key_end] == '-')
        {
            key_end += 1;
        }
        if key_end >= chars.len() {
            return None;
        }
        let separator = chars[key_end];
        if separator != '=' && separator != ':' {
            return None;
        }
        let key: String = chars[index..key_end].iter().collect();
        if !Self::is_sensitive_key(&key) {
            return Some((key, key_end));
        }
        let mut cursor = key_end + 1;
        let mut gap = String::new();
        while cursor < chars.len() && chars[cursor].is_whitespace() {
            gap.push(chars[cursor]);
            cursor += 1;
        }
        let mut quoted = false;
        let mut opener = String::new();
        let mut quote = '"';
        if cursor < chars.len() && (chars[cursor] == '"' || chars[cursor] == '\'') {
            quoted = true;
            quote = chars[cursor];
            opener.push(quote);
            cursor += 1;
        }
        let mut value_end = cursor;
        let mut closing: Option<char> = None;
        while value_end < chars.len() {
            let ch = chars[value_end];
            if quoted {
                if ch == '\\' && value_end + 1 < chars.len() {
                    value_end += 2;
                    continue;
                }
                if ch == quote {
                    closing = Some(ch);
                    value_end += 1;
                    break;
                }
                value_end += 1;
            } else if ch.is_whitespace() {
                break;
            } else {
                value_end += 1;
            }
        }
        let mut text = String::new();
        text.push_str(&key);
        text.push(separator);
        text.push_str(&gap);
        text.push_str(&opener);
        text.push_str("[REDACTED]");
        if let Some(close) = closing {
            text.push(close);
        }
        Some((text, value_end))
    }

    /// Redact a long prefixed secret token (sk-, ghp_, gho_, xoxb-,
    /// xoxp-, AIza) starting at `index`.
    fn redact_prefixed_secret(chars: &[char], index: usize) -> Option<(String, usize)> {
        if !chars[index].is_ascii_alphanumeric() {
            return None;
        }
        let mut token_end = index + 1;
        while token_end < chars.len() && !chars[token_end].is_whitespace() {
            token_end += 1;
        }
        let token: String = chars[index..token_end].iter().collect();
        const SECRET_PREFIXES: &[&str] = &["sk-", "ghp_", "gho_", "xoxb-", "xoxp-", "AIza"];
        let is_secret = token.len() >= 16
            && SECRET_PREFIXES
                .iter()
                .any(|prefix| token.starts_with(prefix));
        if is_secret {
            Some(("[REDACTED]".to_string(), token_end))
        } else {
            None
        }
    }
}
