//! Cache Manager - Per Architecture Chapter 3X (AI Runtime).
//!
//! Manages caches for AI model execution: retrieval, model inference,
//! embedding, and context caches.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Cache Manager for managing runtime caches.
pub struct CacheManager {
    /// Cache for retrieval results (query -> (result, stored_at, ttl_seconds)).
    retrieval: Mutex<HashMap<String, (String, Instant, u64)>>,
    /// Cache for model inference results (prompt -> completion).
    model_results: Mutex<HashMap<String, String>>,
    /// Cache for embedding results (text -> embedding_key).
    embeddings: Mutex<HashMap<String, String>>,
    /// Cache for context snapshots (session_id -> context_snapshot).
    contexts: Mutex<HashMap<String, Vec<String>>>,
    /// Track cache operations for statistics.
    hit_count: AtomicU64,
    miss_count: AtomicU64,
}

impl CacheManager {
    /// Create a new cache manager.
    pub fn new() -> Self {
        Self {
            retrieval: Mutex::new(HashMap::new()),
            model_results: Mutex::new(HashMap::new()),
            embeddings: Mutex::new(HashMap::new()),
            contexts: Mutex::new(HashMap::new()),
            hit_count: AtomicU64::new(0),
            miss_count: AtomicU64::new(0),
        }
    }

    /// Clear all caches.
    pub fn clear_caches(&self) {
        if let Ok(mut r) = self.retrieval.lock() {
            r.retain(|key, (value, stored_at, ttl_seconds)| {
                let expired = stored_at.elapsed().as_secs() > *ttl_seconds;
                if expired {
                    tracing::debug!(
                        "Dropping expired retrieval cache entry (key: {}, len: {})",
                        key,
                        value.len()
                    );
                }
                !expired
            });
        }
        if let Ok(mut m) = self.model_results.lock() {
            m.clear();
        }
        if let Ok(mut e) = self.embeddings.lock() {
            e.clear();
        }
        if let Ok(mut c) = self.contexts.lock() {
            c.clear();
        }
        tracing::debug!("All runtime caches cleared");
    }

    /// Get cache statistics.
    pub fn cache_stats(&self) -> CacheStats {
        let retrieval_len = self.retrieval.lock().map(|r| r.len()).unwrap_or(0);
        let model_len = self.model_results.lock().map(|m| m.len()).unwrap_or(0);
        let embedding_len = self.embeddings.lock().map(|e| e.len()).unwrap_or(0);
        let context_len = self.contexts.lock().map(|c| c.len()).unwrap_or(0);
        CacheStats {
            retrieval_entries: retrieval_len as u64,
            model_result_entries: model_len as u64,
            embedding_entries: embedding_len as u64,
            context_snapshots: context_len as u64,
            hit_count: self.hit_count.load(Ordering::SeqCst),
            miss_count: self.miss_count.load(Ordering::SeqCst),
        }
    }

    /// Cache a model inference result.
    ///
    /// Stores the mapping from prompt text to completion result.
    pub fn cache_model_result(&self, prompt: &str, result: &str) {
        if let Ok(mut m) = self.model_results.lock() {
            m.insert(prompt.to_string(), result.to_string());
        }
    }

    /// Get a cached model inference result, if present.
    pub fn get_model_result(&self, prompt: &str) -> Option<String> {
        let result = self
            .model_results
            .lock()
            .ok()
            .and_then(|m| m.get(prompt).cloned());
        match result {
            Some(val) => {
                self.hit_count.fetch_add(1, Ordering::SeqCst);
                Some(val)
            }
            None => {
                self.miss_count.fetch_add(1, Ordering::SeqCst);
                None
            }
        }
    }

    /// Cache an embedding result.
    ///
    /// Stores the mapping from original text to its embedding key/identifier.
    pub fn cache_embedding(&self, text: &str, embedding_key: &str) {
        if let Ok(mut e) = self.embeddings.lock() {
            e.insert(text.to_string(), embedding_key.to_string());
        }
    }

    /// Get a cached embedding result, if present.
    pub fn get_embedding(&self, text: &str) -> Option<String> {
        let result = self
            .embeddings
            .lock()
            .ok()
            .and_then(|e| e.get(text).cloned());
        match result {
            Some(val) => {
                self.hit_count.fetch_add(1, Ordering::SeqCst);
                Some(val)
            }
            None => {
                self.miss_count.fetch_add(1, Ordering::SeqCst);
                None
            }
        }
    }

    /// Cache a context snapshot for a session.
    pub fn cache_context(&self, session_id: &str, snapshot: Vec<String>) {
        if let Ok(mut c) = self.contexts.lock() {
            c.insert(session_id.to_string(), snapshot);
        }
    }

    /// Get a cached context snapshot, if present.
    pub fn get_context(&self, session_id: &str) -> Option<Vec<String>> {
        let result = self
            .contexts
            .lock()
            .ok()
            .and_then(|c| c.get(session_id).cloned());
        match result {
            Some(val) => {
                self.hit_count.fetch_add(1, Ordering::SeqCst);
                Some(val)
            }
            None => {
                self.miss_count.fetch_add(1, Ordering::SeqCst);
                None
            }
        }
    }

    /// Cache a retrieval result with the given TTL.
    pub fn cache_retrieval(&self, key: &str, value: &str, ttl_seconds: u64) {
        if let Ok(mut r) = self.retrieval.lock() {
            r.insert(
                key.to_string(),
                (value.to_string(), Instant::now(), ttl_seconds),
            );
        }
    }

    /// Get a cached retrieval result, if present and not expired.
    pub fn get_retrieval(&self, key: &str) -> Option<String> {
        let result = self.retrieval.lock().ok().and_then(|r| {
            r.get(key).and_then(|(value, stored_at, ttl_seconds)| {
                if stored_at.elapsed().as_secs() > *ttl_seconds {
                    None
                } else {
                    Some(value.clone())
                }
            })
        });
        match result {
            Some(val) => {
                self.hit_count.fetch_add(1, Ordering::SeqCst);
                Some(val)
            }
            None => {
                self.miss_count.fetch_add(1, Ordering::SeqCst);
                None
            }
        }
    }
}

impl Default for CacheManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Cache statistics.
#[derive(Debug, Clone, Default)]
pub struct CacheStats {
    pub retrieval_entries: u64,
    pub model_result_entries: u64,
    pub embedding_entries: u64,
    pub context_snapshots: u64,
    pub hit_count: u64,
    pub miss_count: u64,
}
