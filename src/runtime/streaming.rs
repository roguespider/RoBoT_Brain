//! Streaming — Per Architecture Chapter 3X (AI Runtime).
//!
//! Streaming support for AI model inference: per-session token streaming,
/// performance tracking, and active stream management.
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

/// Status of a streaming session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamStatus {
    /// Stream is actively receiving tokens.
    Active,
    /// Stream has been completed.
    Complete,
    /// Stream was cancelled.
    Cancelled,
}

/// A single streaming session for model inference output.
#[derive(Debug, Clone)]
pub struct StreamSession {
    /// Unique session identifier.
    pub id: String,
    /// Current stream status.
    pub status: StreamStatus,
    /// Number of tokens generated so far.
    pub tokens_generated: u64,
    /// Tokens per second (0.0 while active, set on completion).
    pub tokens_per_second: f64,
    /// Target model identifier.
    pub model_id: String,
    /// Start timestamp in nanoseconds (system uptime).
    pub started_at: u64,
}

impl StreamSession {
    /// Create a new stream session.
    fn new(id: &str, model_id: &str) -> Self {
        Self {
            id: id.to_string(),
            status: StreamStatus::Active,
            tokens_generated: 0,
            tokens_per_second: 0.0,
            model_id: model_id.to_string(),
            started_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64,
        }
    }

    /// Finalize the stream and compute the tokens-per-second rate.
    fn finalize(&mut self) {
        self.status = StreamStatus::Complete;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        let elapsed_seconds = (now.saturating_sub(self.started_at)) as f64 / 1_000_000_000.0;
        if elapsed_seconds > 0.0 && self.tokens_generated > 0 {
            self.tokens_per_second = self.tokens_generated as f64 / elapsed_seconds;
        } else {
            self.tokens_per_second = 0.0;
        }
    }
}

/// Streaming manager for AI model inference output.
pub struct Streaming {
    /// Active and completed stream sessions keyed by ID.
    active_streams: Mutex<HashMap<String, StreamSession>>,
    /// Counter for generating unique stream IDs.
    stream_id_counter: AtomicU32,
}

impl Streaming {
    /// Create a new streaming manager.
    pub fn new() -> Self {
        Self {
            active_streams: Mutex::new(HashMap::new()),
            stream_id_counter: AtomicU32::new(0),
        }
    }

    /// Start a streaming response for the given model.
    ///
    /// Creates a new StreamSession and registers it in the active streams map.
    /// Returns the session ID.
    pub fn start_stream(&self, model_id: &str) -> Result<String, String> {
        if model_id.trim().is_empty() {
            return Err("model_id cannot be empty".to_string());
        }

        let session_id = format!(
            "stream_{}",
            self.stream_id_counter.fetch_add(1, Ordering::SeqCst)
        );

        let session = StreamSession::new(&session_id, model_id);

        let mut streams = self
            .active_streams
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        streams.insert(session_id.clone(), session);

        tracing::info!(stream_id = session_id, model = model_id, "Stream started");

        Ok(session_id)
    }

    /// Add a token to an active stream session.
    ///
    /// Increments the token count for the session. Returns an error if the
    /// stream ID is not found or the stream is not active.
    pub fn stream_token(&self, stream_id: &str, token: &str) -> Result<(), String> {
        let mut streams = self
            .active_streams
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        let session = streams
            .get_mut(stream_id)
            .ok_or_else(|| format!("stream '{stream_id}' not found"))?;

        if session.status != StreamStatus::Active {
            return Err(format!(
                "stream '{stream_id}' is not active (status: {:?})",
                session.status
            ));
        }

        session.tokens_generated += 1;
        tracing::trace!(stream_id = stream_id, token_preview = %token.chars().take(50).collect::<String>(), "Token streamed");
        Ok(())
    }

    /// End a streaming session.
    ///
    /// Finalizes the session (computes TPS, sets status to Complete) and
    /// returns the finalized StreamSession.
    pub fn end_stream(&self, stream_id: &str) -> Result<StreamSession, String> {
        let mut streams = self
            .active_streams
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        let session = streams
            .get_mut(stream_id)
            .ok_or_else(|| format!("stream '{stream_id}' not found"))?;

        session.finalize();
        let result = session.clone();
        Ok(result)
    }

    /// List all active stream session IDs.
    pub fn list_active_streams(&self) -> Vec<String> {
        let streams = self
            .active_streams
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        streams
            .iter()
            .filter(|(_, s)| s.status == StreamStatus::Active)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Get the stats for a specific stream session.
    pub fn get_stream_stats(&self, stream_id: &str) -> Option<StreamSession> {
        let streams = self
            .active_streams
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        streams.get(stream_id).cloned()
    }

    /// Get the number of currently active streams.
    pub fn active_stream_count(&self) -> usize {
        let streams = self
            .active_streams
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        streams
            .values()
            .filter(|s| s.status == StreamStatus::Active)
            .count()
    }
}

impl Default for Streaming {
    fn default() -> Self {
        Self::new()
    }
}
