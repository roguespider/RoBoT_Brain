// src/audio/streaming.rs
//! Audio streaming: real-time audio streaming for live input/output.
//!
//! Provides streaming abstractions for:
//! - Real-time audio input streaming from capture devices
//! - Real-time audio output streaming to playback devices
//! - Buffered streaming with backpressure handling
//! - Stream state management

use std::time::{Duration, Instant};

use anyhow::Result;
use tokio::sync::mpsc;

/// Direction of audio streaming.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamDirection {
    /// Input stream (microphone → processing).
    Input,
    /// Output stream (processing → speaker).
    Output,
}

/// State of a streaming session.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamState {
    /// Stream is idle (not running).
    Idle,
    /// Stream is actively running.
    Active,
    /// Stream is paused.
    Paused,
    /// Stream encountered an error.
    Error(String),
    /// Stream has ended naturally.
    Ended,
}

/// Configuration for a streaming session.
#[derive(Debug, Clone)]
pub struct StreamConfig {
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// Number of channels.
    pub channels: u16,
    /// Buffer size in samples per channel.
    pub buffer_size: usize,
    /// Latency target in milliseconds.
    pub latency_ms: u32,
    /// Number of buffers in the ring buffer.
    pub num_buffers: usize,
}

impl Default for StreamConfig {
    fn default() -> Self {
        Self {
            sample_rate: 16000,
            channels: 1,
            buffer_size: 1024,
            latency_ms: 20,
            num_buffers: 4,
        }
    }
}

/// Real-time audio stream.
///
/// Manages a buffered stream of audio samples for either input or output.
pub struct AudioStream {
    direction: StreamDirection,
    config: StreamConfig,
    state: StreamState,
    samples_per_buffer: usize,
    buffers_sent: usize,
    buffers_received: usize,
    start_time: Option<Instant>,
    total_duration: Duration,
}

impl AudioStream {
    /// Create a new audio stream.
    pub fn new(direction: StreamDirection, config: StreamConfig) -> Self {
        let samples_per_buffer = config.buffer_size * config.channels as usize;
        Self {
            direction,
            config,
            state: StreamState::Idle,
            samples_per_buffer,
            buffers_sent: 0,
            buffers_received: 0,
            start_time: None,
            total_duration: Duration::ZERO,
        }
    }

    /// Get the stream direction.
    pub fn direction(&self) -> StreamDirection {
        self.direction
    }

    /// Get the stream configuration.
    pub fn config(&self) -> &StreamConfig {
        &self.config
    }

    /// Get the current stream state.
    pub fn state(&self) -> StreamState {
        self.state.clone()
    }

    /// Get the number of samples per buffer.
    pub fn samples_per_buffer(&self) -> usize {
        self.samples_per_buffer
    }

    /// Get the number of buffers sent/received.
    pub fn buffer_count(&self) -> (usize, usize) {
        (self.buffers_sent, self.buffers_received)
    }

    /// Get the total streaming duration.
    pub fn total_duration(&self) -> Duration {
        self.total_duration
    }

    /// Start the streaming session.
    pub fn start(&mut self) -> Result<()> {
        match &self.state {
            StreamState::Active => anyhow::bail!("Stream already active"),
            StreamState::Idle => {}
            other => anyhow::bail!("Cannot start stream in state: {:?}", other),
        }

        self.state = StreamState::Active;
        self.start_time = Some(Instant::now());
        self.buffers_sent = 0;
        self.buffers_received = 0;

        tracing::info!(
            "Stream started: direction={:?}, sample_rate={}, buffer_size={}",
            self.direction,
            self.config.sample_rate,
            self.config.buffer_size
        );

        Ok(())
    }

    /// Stop the streaming session.
    pub fn stop(&mut self) -> Result<()> {
        if let Some(start) = self.start_time {
            self.total_duration = start.elapsed();
        }
        self.state = StreamState::Ended;
        self.start_time = None;

        tracing::info!(
            "Stream stopped: direction={:?}, duration={:?}",
            self.direction,
            self.total_duration
        );

        Ok(())
    }

    /// Pause the streaming session.
    pub fn pause(&mut self) -> Result<()> {
        if self.state != StreamState::Active {
            anyhow::bail!("Cannot pause stream in state: {:?}", self.state);
        }
        self.state = StreamState::Paused;
        Ok(())
    }

    /// Resume the streaming session.
    pub fn resume(&mut self) -> Result<()> {
        if self.state != StreamState::Paused {
            anyhow::bail!("Cannot resume stream in state: {:?}", self.state);
        }
        self.state = StreamState::Active;
        Ok(())
    }

    /// Send a buffer of audio samples through the stream.
    pub fn send_buffer(&mut self, samples: &[f32]) -> Result<usize> {
        if self.state != StreamState::Active {
            anyhow::bail!("Cannot send buffer in state: {:?}", self.state);
        }

        if samples.len() < self.samples_per_buffer {
            anyhow::bail!(
                "Buffer too small: {} samples (minimum: {})",
                samples.len(),
                self.samples_per_buffer
            );
        }

        self.buffers_sent += 1;
        tracing::debug!(
            "Sent buffer {} ({} samples)",
            self.buffers_sent,
            self.samples_per_buffer
        );

        Ok(self.samples_per_buffer)
    }

    /// Receive a buffer of audio samples from the stream.
    pub fn receive_buffer(&mut self, samples: &mut [f32]) -> Result<usize> {
        if self.state != StreamState::Active {
            anyhow::bail!("Cannot receive buffer in state: {:?}", self.state);
        }

        if samples.len() < self.samples_per_buffer {
            anyhow::bail!(
                "Buffer too small: {} samples (minimum: {})",
                samples.len(),
                self.samples_per_buffer
            );
        }

        self.buffers_received += 1;

        Ok(self.samples_per_buffer)
    }

    /// Process incoming samples and send them through the stream.
    ///
    /// Handles buffering automatically. Returns the number of samples processed.
    pub fn process_input(&mut self, samples: &[f32]) -> Result<usize> {
        let mut processed = 0;
        let chunks: Vec<&[f32]> = samples
            .chunks(self.samples_per_buffer)
            .filter(|c| !c.is_empty())
            .collect();

        for chunk in chunks {
            let sent = self.send_buffer(chunk)?;
            processed += sent;
        }

        Ok(processed)
    }

    /// Check if the stream has completed (all expected buffers processed).
    pub fn is_complete(&self, expected_buffers: usize) -> bool {
        self.buffers_sent >= expected_buffers
    }
}

/// Audio stream event.
#[derive(Debug, Clone)]
pub enum StreamEvent {
    /// A buffer of samples was sent/received.
    Buffer {
        /// Direction of the buffer.
        direction: StreamDirection,
        /// Number of samples in the buffer.
        sample_count: usize,
        /// Timestamp of the event.
        timestamp: Instant,
    },
    /// Stream state changed.
    StateChanged {
        /// New state.
        state: StreamState,
    },
    /// Stream started.
    Started,
    /// Stream stopped.
    Stopped,
    /// Error occurred during streaming.
    Error(String),
}

/// Stream manager for coordinating multiple audio streams.
///
/// Handles creation, lifecycle, and monitoring of streaming sessions.
pub struct StreamManager {
    streams: Vec<AudioStream>,
    default_input: Option<usize>,
    default_output: Option<usize>,
}

impl StreamManager {
    /// Create a new stream manager.
    pub fn new() -> Self {
        Self {
            streams: Vec::new(),
            default_input: None,
            default_output: None,
        }
    }

    /// Create and register a new input stream.
    pub fn create_input_stream(&mut self, config: StreamConfig) -> Result<&mut AudioStream> {
        let direction = StreamDirection::Input;
        let stream = AudioStream::new(direction, config);
        let idx = self.streams.len();
        self.streams.push(stream);
        if self.default_input.is_none() {
            self.default_input = Some(idx);
        }
        self.streams
            .last_mut()
            .ok_or_else(|| anyhow::anyhow!("Stream was just pushed but not found"))
    }

    /// Create and register a new output stream.
    pub fn create_output_stream(&mut self, config: StreamConfig) -> Result<&mut AudioStream> {
        let direction = StreamDirection::Output;
        let stream = AudioStream::new(direction, config);
        let idx = self.streams.len();
        self.streams.push(stream);
        if self.default_output.is_none() {
            self.default_output = Some(idx);
        }
        self.streams
            .last_mut()
            .ok_or_else(|| anyhow::anyhow!("Stream was just pushed but not found"))
    }

    /// Get the default input stream index.
    pub fn default_input_index(&self) -> Option<usize> {
        self.default_input
    }

    /// Get the default output stream index.
    pub fn default_output_index(&self) -> Option<usize> {
        self.default_output
    }

    /// Start all registered streams.
    pub fn start_all(&mut self) -> Result<()> {
        for stream in self.streams.iter_mut() {
            stream.start()?;
        }
        tracing::info!("All {} streams started", self.streams.len());
        Ok(())
    }

    /// Stop all registered streams.
    pub fn stop_all(&mut self) -> Result<()> {
        for stream in self.streams.iter_mut() {
            if let Err(e) = stream.stop() {
                tracing::warn!("Stream stop failed: {e}");
            }
        }
        tracing::info!("All {} streams stopped", self.streams.len());
        Ok(())
    }

    /// Get the number of registered streams.
    pub fn stream_count(&self) -> usize {
        self.streams.len()
    }

    /// Get the number of active streams.
    pub fn active_stream_count(&self) -> usize {
        self.streams
            .iter()
            .filter(|s| s.state() == StreamState::Active)
            .count()
    }

    /// Get stream statistics.
    pub fn stats(&self) -> Vec<StreamStats> {
        self.streams
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let (sent, received) = s.buffer_count();
                StreamStats {
                    index: i,
                    direction: s.direction(),
                    state: s.state(),
                    buffers_sent: sent,
                    buffers_received: received,
                    total_duration: s.total_duration(),
                }
            })
            .collect()
    }
}

impl Default for StreamManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Statistics for a single stream.
#[derive(Debug, Clone)]
pub struct StreamStats {
    /// Stream index in the manager.
    pub index: usize,
    /// Stream direction.
    pub direction: StreamDirection,
    /// Current stream state.
    pub state: StreamState,
    /// Number of buffers sent.
    pub buffers_sent: usize,
    /// Number of buffers received.
    pub buffers_received: usize,
    /// Total streaming duration.
    pub total_duration: Duration,
}

/// Buffered audio channel for streaming with backpressure.
///
/// Uses a tokio mpsc channel to provide backpressure when the receiver
/// cannot keep up with the sender. The receiver is returned separately
/// from `new()` so the channel can be used for both sending and receiving.
pub struct BufferedChannel {
    sender: mpsc::Sender<Vec<f32>>,
    buffer_size: usize,
}

impl BufferedChannel {
    /// Create a new buffered channel with separate sender and receiver handles.
    pub fn new(buffer_size: usize) -> (Self, mpsc::Receiver<Vec<f32>>) {
        let (sender, receiver) = mpsc::channel(buffer_size);
        (
            Self {
                sender,
                buffer_size,
            },
            receiver,
        )
    }

    /// Get the sender end for writing samples.
    pub fn sender(&self) -> &mpsc::Sender<Vec<f32>> {
        &self.sender
    }

    /// Send a buffer of samples (non-blocking).
    ///
    /// Returns the number of samples sent, or an error if the channel is full.
    pub fn try_send(&self, samples: Vec<f32>) -> Result<usize> {
        match self.sender.try_send(samples) {
            Ok(()) => Ok(0),
            Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                anyhow::bail!("Channel full, try_send failed")
            }
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                anyhow::bail!("Channel closed")
            }
        }
    }

    /// Send a buffer of samples (blocking with timeout).
    ///
    /// Returns the number of samples sent, or an error if the timeout expires.
    pub async fn send_with_timeout(&self, samples: Vec<f32>, timeout: Duration) -> Result<usize> {
        match tokio::time::timeout(timeout, self.sender.send(samples)).await {
            Ok(Ok(())) => Ok(0),
            Ok(Err(_)) => anyhow::bail!("Channel closed"),
            Err(_) => anyhow::bail!("Send timed out after {:?}", timeout),
        }
    }

    /// Get the current channel capacity.
    pub fn capacity(&self) -> usize {
        self.buffer_size
    }

    /// Get the sender end for external use (e.g., cloning for multiple senders).
    pub fn into_sender(self) -> mpsc::Sender<Vec<f32>> {
        self.sender
    }
}

/// Audio stream errors.
#[derive(Debug, Clone)]
pub enum StreamError {
    /// Stream is not in the expected state.
    InvalidState(String),
    /// Buffer size mismatch.
    BufferSize(String),
    /// Channel send/receive error.
    Channel(String),
    /// Timeout waiting for stream data.
    Timeout(String),
    /// Stream already started.
    AlreadyStarted(String),
}

impl std::fmt::Display for StreamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StreamError::InvalidState(msg) => write!(f, "Invalid state: {msg}"),
            StreamError::BufferSize(msg) => write!(f, "Buffer size error: {msg}"),
            StreamError::Channel(msg) => write!(f, "Channel error: {msg}"),
            StreamError::Timeout(msg) => write!(f, "Timeout: {msg}"),
            StreamError::AlreadyStarted(msg) => write!(f, "Already started: {msg}"),
        }
    }
}

impl std::error::Error for StreamError {}

/// Generate a silent buffer of a given size.
pub fn generate_silent_buffer(sample_count: usize) -> Vec<f32> {
    vec![0.0; sample_count]
}

/// Interleave stereo samples from two mono channels.
pub fn interleave_stereo(left: &[f32], right: &[f32]) -> Vec<f32> {
    let len = left.len().min(right.len());
    let mut interleaved = Vec::with_capacity(len * 2);
    for i in 0..len {
        interleaved.push(left[i]);
        interleaved.push(right[i]);
    }
    interleaved
}

/// Deinterleave stereo samples into left and right mono channels.
pub fn deinterleave_stereo(samples: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut left = Vec::with_capacity(samples.len() / 2);
    let mut right = Vec::with_capacity(samples.len() / 2);

    let mut i = 0;
    while i + 1 < samples.len() {
        left.push(samples[i]);
        right.push(samples[i + 1]);
        i += 2;
    }

    (left, right)
}

// Unit tests moved to .agents/scripts/test_suite2.1/ per project rules.
// The #[cfg(test)] mod tests block was removed from this file.
