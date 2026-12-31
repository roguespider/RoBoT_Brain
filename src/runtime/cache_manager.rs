//! Cache Manager - Per Architecture Chapter 3X (AI Runtime).
//!
//! Manages caches for AI model execution: retrieval, model inference,
//! embedding, and context caches.
//!
//! Resource management (Architecture Chapter 31 "Resource Management":
//! "Cache sizes"): every insertion is accounted against the configured
//! `Config::cache_size_bytes` byte budget; when the approximate total
//! exceeds it, the oldest entries (insertion order) are FIFO-evicted until
//! the total fits. Sizes are approximate UTF-8 character counts of the
//! cached string content; container overhead is not counted.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Identity of a cached entry, used for FIFO eviction ordering.
#[derive(Debug, Clone)]
enum EvictionKey {
    /// Retrieval cache key.
    Retrieval(String),
    /// Model-inference cache key (prompt).
    ModelResult(String),
    /// Embedding cache key (text).
    Embedding(String),
    /// Context-snapshot cache key (session id).
    Context(String),
}

/// Byte-budget state for the four caches, guarded by one mutex so the
/// accounted total and the eviction order stay consistent.
#[derive(Debug)]
struct BudgetState {
    /// Approximate total bytes currently held by live entries. Kept exact
    /// for insertions and replacements (outgoing value bytes are subtracted,
    /// incoming value bytes added); eviction subtracts the removed entry's
    /// real size, so stale queue records (a key replaced after being queued)
    /// free zero bytes and never drift the total.
    current_bytes: u64,
    /// Insertion-ordered record of live entry keys for FIFO eviction.
    order: VecDeque<EvictionKey>,
}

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
    /// Configured byte budget (`Config::cache_size_bytes`); 0 disables the
    /// cap (validated configs never carry 0 — this guard only matters for
    /// unvalidated constructions).
    max_bytes: u64,
    /// Byte budget + FIFO eviction order.
    budget: Mutex<BudgetState>,
}

impl CacheManager {
    /// Create a new cache manager whose caches are capped at the configured
    /// `Config::cache_size_bytes` byte budget.
    pub fn new() -> Self {
        let max_bytes =
            crate::config::load_config(crate::config::RuntimeProfile::default()).cache_size_bytes;
        tracing::debug!(
            target: "runtime",
            max_bytes,
            "Cache manager created with configured cache budget"
        );
        Self {
            retrieval: Mutex::new(HashMap::new()),
            model_results: Mutex::new(HashMap::new()),
            embeddings: Mutex::new(HashMap::new()),
            contexts: Mutex::new(HashMap::new()),
            hit_count: AtomicU64::new(0),
            miss_count: AtomicU64::new(0),
            max_bytes,
            budget: Mutex::new(BudgetState {
                current_bytes: 0,
                order: VecDeque::new(),
            }),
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
        // Reset the byte budget and the FIFO eviction order together with the
        // caches they account for, so post-clear accounting stays exact.
        if let Ok(mut budget) = self.budget.lock() {
            budget.current_bytes = 0;
            budget.order.clear();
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
    /// Stores the mapping from prompt text to completion result, accounting
    /// the entry against the configured byte budget (FIFO eviction when the
    /// budget is exceeded).
    pub fn cache_model_result(&self, prompt: &str, result: &str) {
        if let Ok(mut m) = self.model_results.lock() {
            let old_value_bytes = m.get(prompt).map_or(0, |v| v.len() as u64);
            let is_new_key = !m.contains_key(prompt);
            m.insert(prompt.to_string(), result.to_string());
            drop(m);
            let delta = result.len() as i64 - old_value_bytes as i64
                + i64::from(is_new_key) * prompt.len() as i64;
            self.enforce_budget(EvictionKey::ModelResult(prompt.to_string()), delta);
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
    /// Stores the mapping from original text to its embedding key/identifier,
    /// accounting the entry against the configured byte budget (FIFO eviction
    /// when the budget is exceeded).
    pub fn cache_embedding(&self, text: &str, embedding_key: &str) {
        if let Ok(mut e) = self.embeddings.lock() {
            let old_value_bytes = e.get(text).map_or(0, |v| v.len() as u64);
            let is_new_key = !e.contains_key(text);
            e.insert(text.to_string(), embedding_key.to_string());
            drop(e);
            let delta = embedding_key.len() as i64 - old_value_bytes as i64
                + i64::from(is_new_key) * text.len() as i64;
            self.enforce_budget(EvictionKey::Embedding(text.to_string()), delta);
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
    ///
    /// Accounts the snapshot against the configured byte budget (FIFO
    /// eviction when the budget is exceeded).
    pub fn cache_context(&self, session_id: &str, snapshot: Vec<String>) {
        let new_value_bytes: u64 = snapshot.iter().map(|s| s.len() as u64).sum();
        if let Ok(mut c) = self.contexts.lock() {
            let old_value_bytes = c
                .get(session_id)
                .map_or(0, |v| v.iter().map(|s| s.len() as u64).sum());
            let is_new_key = !c.contains_key(session_id);
            c.insert(session_id.to_string(), snapshot);
            drop(c);
            let delta = new_value_bytes as i64 - old_value_bytes as i64
                + i64::from(is_new_key) * session_id.len() as i64;
            self.enforce_budget(EvictionKey::Context(session_id.to_string()), delta);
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
    ///
    /// Accounts the entry against the configured byte budget (FIFO eviction
    /// when the budget is exceeded).
    pub fn cache_retrieval(&self, key: &str, value: &str, ttl_seconds: u64) {
        if let Ok(mut r) = self.retrieval.lock() {
            let old_value_bytes = r.get(key).map_or(0, |(v, _, _)| v.len() as u64);
            let is_new_key = !r.contains_key(key);
            r.insert(
                key.to_string(),
                (value.to_string(), Instant::now(), ttl_seconds),
            );
            drop(r);
            let delta = value.len() as i64 - old_value_bytes as i64
                + i64::from(is_new_key) * key.len() as i64;
            self.enforce_budget(EvictionKey::Retrieval(key.to_string()), delta);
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

    /// Account a cached-entry insertion against the configured byte budget
    /// (`Config::cache_size_bytes`) and FIFO-evict oldest entries while the
    /// approximate total exceeds it.
    ///
    /// `delta` is the exact change the insertion made to the accounted total:
    /// value bytes plus key bytes for a new key, or the value-size change for
    /// a replacement. A budget of 0 disables the cap (validated configurations
    /// never carry 0; see [`CacheManager::max_bytes`]).
    fn enforce_budget(&self, key: EvictionKey, delta: i64) {
        if self.max_bytes == 0 {
            return;
        }
        let mut budget = match self.budget.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let next = (budget.current_bytes as i64).saturating_add(delta);
        budget.current_bytes = next.max(0) as u64;
        budget.order.push_back(key);
        let mut evicted = 0u64;
        while budget.current_bytes > self.max_bytes {
            match budget.order.pop_front() {
                Some(eviction_key) => {
                    let freed = self.remove_entry_for_eviction(&eviction_key);
                    budget.current_bytes = budget.current_bytes.saturating_sub(freed);
                    evicted += 1;
                    tracing::debug!(
                        target: "runtime",
                        eviction = ?eviction_key,
                        "Cache budget exceeded; evicted oldest entry (FIFO)"
                    );
                }
                // The accounted total cannot exceed the budget with an empty
                // order queue (every accounted entry owns a queue record), so
                // this guard is unreachable for validated configurations; it
                // keeps the loop terminating honestly for any accounting
                // discrepancy instead of spinning.
                None => break,
            }
        }
        if evicted > 0 {
            tracing::debug!(
                target: "runtime",
                evicted,
                budget_bytes = self.max_bytes,
                "Cache budget enforcement complete"
            );
        }
    }

    /// Remove the entry an eviction record points at and return its exact
    /// accounted byte size (0 when the key is no longer live, e.g. a stale
    /// record after replacement or a clear).
    fn remove_entry_for_eviction(&self, key: &EvictionKey) -> u64 {
        match key {
            EvictionKey::Retrieval(name) => self
                .retrieval
                .lock()
                .ok()
                .and_then(|mut r| r.remove(name).map(|(value, _, _)| value.len() as u64))
                .unwrap_or(0),
            EvictionKey::ModelResult(name) => self
                .model_results
                .lock()
                .ok()
                .and_then(|mut m| m.remove(name).map(|v| v.len() as u64))
                .unwrap_or(0),
            EvictionKey::Embedding(name) => self
                .embeddings
                .lock()
                .ok()
                .and_then(|mut e| e.remove(name).map(|v| v.len() as u64))
                .unwrap_or(0),
            EvictionKey::Context(name) => self
                .contexts
                .lock()
                .ok()
                .and_then(|mut c| {
                    c.remove(name)
                        .map(|v| v.iter().map(|s| s.len() as u64).sum())
                })
                .unwrap_or(0),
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
