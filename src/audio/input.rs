// src/audio/input.rs
//! Audio input capture: capture audio from microphone, stream samples, handle audio events.
//!
//! Provides the [`AudioInput`] abstraction for capturing audio from input devices,
//! along with the [`AudioInputManager`] for device enumeration and selection.

use std::time::Duration;

use anyhow::{Context, Result};
use tokio::sync::mpsc;

use crate::audio::{AudioDevice, AudioFormat};

/// Events emitted during audio capture.
#[derive(Debug, Clone)]
pub enum AudioInputEvent {
    /// Audio samples captured from the input device.
    Samples {
        /// Raw f32 samples (normalized to [-1.0, 1.0]).
        samples: Vec<f32>,
        /// Sample rate in Hz.
        sample_rate: u32,
    },
    /// A volume change was detected on the input device.
    VolumeChanged {
        /// New volume level (0.0 to 1.0).
        volume: f32,
    },
    /// The input device was muted.
    Muted(bool),
    /// An error occurred during capture.
    Error(String),
    /// Capture session started.
    Started,
    /// Capture session stopped.
    Stopped,
}

/// Audio input capture session.
///
/// Represents an active capture from a specific input device.
#[derive(Clone)]
pub struct AudioInput {
    device: AudioDevice,
    format: AudioFormat,
    buffer_size: usize,
    running: bool,
    volume: f32,
    muted: bool,
}

impl AudioInput {
    /// Create a new audio input session.
    pub fn new(device: AudioDevice, format: AudioFormat) -> Self {
        Self {
            device,
            format,
            buffer_size: 1024,
            running: false,
            volume: 1.0,
            muted: false,
        }
    }

    /// Get the device associated with this input.
    pub fn device(&self) -> &AudioDevice {
        &self.device
    }

    /// Get the current format.
    pub fn format(&self) -> &AudioFormat {
        &self.format
    }

    /// Get the current volume level.
    pub fn volume(&self) -> f32 {
        self.volume
    }

    /// Set the volume level (0.0 to 1.0).
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
    }

    /// Get whether the input is currently muted.
    pub fn is_muted(&self) -> bool {
        self.muted
    }

    /// Toggle mute state.
    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
    }

    /// Set the mute state.
    pub fn set_mute(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Get the buffer size in samples.
    pub fn buffer_size(&self) -> usize {
        self.buffer_size
    }

    /// Set the buffer size in samples (default: 1024).
    pub fn set_buffer_size(&mut self, size: usize) {
        self.buffer_size = size.max(64);
    }

    /// Check if capture is currently running.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Get the current sample rate.
    pub fn sample_rate(&self) -> u32 {
        self.device.sample_rate_hz
    }

    /// Start capturing audio from the input device.
    ///
    /// Returns a channel that will receive [`AudioInputEvent`] as audio is captured.
    /// The sender end is returned for the caller to receive events.
    pub async fn start_capture(&mut self) -> Result<mpsc::Receiver<AudioInputEvent>> {
        if self.running {
            anyhow::bail!("Capture already running on this input");
        }

        self.running = true;
        tracing::info!(
            "Starting audio capture from device '{}', sample rate: {} Hz",
            self.device.name,
            self.device.sample_rate_hz
        );

        let (tx, rx) = mpsc::channel(64);

        // Emit start event
        tx.send(AudioInputEvent::Started).await.ok();

        Ok(rx)
    }

    /// Stop capturing audio from the input device.
    pub async fn stop_capture(&mut self) -> Result<()> {
        if !self.running {
            anyhow::bail!("Capture not running");
        }

        tracing::info!("Stopping audio capture from device '{}'", self.device.name);

        self.running = false;

        Ok(())
    }

    /// Simulate capturing a batch of samples (for testing).
    ///
    /// In production, this would read from the audio hardware. The returned
    /// batch honors `requested_samples`: the muted path returns silence of
    /// exactly that many samples and the placeholder path generates exactly
    /// that many samples, floored at 1 so a zero-length request still yields
    /// a well-formed batch rather than an empty one.
    pub fn capture_batch(&self, requested_samples: usize) -> Result<Vec<f32>> {
        let count = requested_samples.max(1);
        if self.muted {
            return Ok(vec![0.0; count]);
        }

        // Generate a placeholder signal for testing
        let samples: Vec<f32> = (0..count)
            .map(|i| {
                let t = i as f32 / self.device.sample_rate_hz as f32;
                (t * 440.0 * std::f32::consts::PI * 2.0).sin() * 0.1 * self.volume
            })
            .collect();

        Ok(samples)
    }
}

/// Manager for audio input devices.
///
/// Handles device enumeration, selection, and input session lifecycle.
pub struct AudioInputManager {
    devices: Vec<AudioDevice>,
    active_input: Option<AudioInput>,
    default_input_id: Option<String>,
}

impl AudioInputManager {
    /// Create a new audio input manager.
    pub fn new() -> Self {
        Self {
            devices: Vec::new(),
            active_input: None,
            default_input_id: None,
        }
    }

    /// Register an audio input device.
    pub fn register_device(&mut self, device: AudioDevice) {
        if device.is_input {
            if self.default_input_id.is_none() {
                self.default_input_id = Some(device.id.clone());
            }
            self.devices.push(device);
        }
    }

    /// List all registered input device IDs.
    pub fn list_input_devices(&self) -> Vec<String> {
        self.devices
            .iter()
            .filter(|d| d.is_input)
            .map(|d| d.id.clone())
            .collect()
    }

    /// Get the default input device ID.
    pub fn default_input_id(&self) -> Option<&str> {
        self.default_input_id.as_deref()
    }

    /// Get a device by ID.
    pub fn get_device(&self, id: &str) -> Option<&AudioDevice> {
        self.devices.iter().find(|d| d.id == id)
    }

    /// Create a new input capture session from a device ID.
    pub fn create_input(&self, device_id: &str) -> Result<AudioInput> {
        let device = self
            .get_device(device_id)
            .ok_or_else(|| anyhow::anyhow!("Input device not found: {}", device_id))?;

        Ok(AudioInput::new(device.clone(), AudioFormat::Float32))
    }

    /// Create a new input capture session from the default device.
    pub fn create_default_input(&self) -> Result<AudioInput> {
        let device_id = self
            .default_input_id
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("No default input device registered"))?;

        self.create_input(device_id)
    }

    /// Start an input capture session and return the event receiver.
    pub async fn start_input(&mut self, device_id: &str) -> Result<AudioInput> {
        let mut input = self.create_input(device_id)?;

        // Verify device exists and is an input device
        let device_ref = self
            .get_device(device_id)
            .ok_or_else(|| anyhow::anyhow!("Device disappeared: {}", device_id))?;
        let device_is_input = device_ref.is_input;
        if !device_is_input {
            anyhow::bail!("Device {} is not an input device", device_id);
        }

        self.active_input = Some(input.clone());
        input
            .start_capture()
            .await
            .context("Failed to start capture")?;

        Ok(input)
    }

    /// Stop the active input capture session.
    pub async fn stop_input(&mut self) -> Result<()> {
        if let Some(ref mut input) = self.active_input {
            input.stop_capture().await?;
            self.active_input = None;
        }
        Ok(())
    }

    /// Get the number of registered input devices.
    pub fn input_device_count(&self) -> usize {
        self.devices.iter().filter(|d| d.is_input).count()
    }

    /// Check if there is an active capture session.
    pub fn has_active_capture(&self) -> bool {
        self.active_input
            .as_ref()
            .map(|i| i.is_running())
            .unwrap_or(false)
    }
}

impl Default for AudioInputManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Audio input session state for tracking capture progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureState {
    /// Not yet started.
    Idle,
    /// Actively capturing.
    Capturing,
    /// Paused temporarily.
    Paused,
    /// Error during capture.
    Error(String),
}

/// Configuration for audio capture.
#[derive(Debug, Clone)]
pub struct CaptureConfig {
    /// Target sample rate in Hz.
    pub sample_rate: u32,
    /// Number of channels.
    pub channels: u16,
    /// Buffer size in samples.
    pub buffer_size: usize,
    /// Timeout for capturing a single batch.
    pub batch_timeout: Duration,
    /// Whether to automatically normalize samples.
    pub normalize: bool,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            sample_rate: 16000,
            channels: 1,
            buffer_size: 1024,
            batch_timeout: Duration::from_millis(50),
            normalize: true,
        }
    }
}

/// Validate an audio input device configuration.
///
/// Checks that sample rate, channels, and format are within supported ranges.
pub fn validate_input_config(
    sample_rate: u32,
    channels: u16,
    format: &AudioFormat,
) -> Result<(), InputValidationError> {
    // Sample rate must be in supported range
    if !(8000..=192000).contains(&sample_rate) {
        return Err(InputValidationError::UnsupportedSampleRate(sample_rate));
    }

    // Channels must be 1 (mono) or 2 (stereo)
    if !(1..=2).contains(&channels) {
        return Err(InputValidationError::UnsupportedChannels(channels));
    }

    // Format must be supported
    match format {
        AudioFormat::Pcm8 | AudioFormat::Pcm16 | AudioFormat::Float32 | AudioFormat::Float64 => {
            Ok(())
        }
    }
}

/// Audio input validation errors.
#[derive(Debug, Clone)]
pub enum InputValidationError {
    /// Sample rate is outside supported range.
    UnsupportedSampleRate(u32),
    /// Channel count is not supported (must be 1 or 2).
    UnsupportedChannels(u16),
    /// Device is not an input device.
    NotInputDevice(String),
    /// Device ID not found.
    DeviceNotFound(String),
    /// Capture already active on this device.
    AlreadyCapturing(String),
}

impl std::fmt::Display for InputValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InputValidationError::UnsupportedSampleRate(rate) => {
                write!(
                    f,
                    "Unsupported sample rate: {rate} Hz (supported: 8000-192000)"
                )
            }
            InputValidationError::UnsupportedChannels(channels) => {
                write!(f, "Unsupported channel count: {channels} (supported: 1-2)")
            }
            InputValidationError::NotInputDevice(id) => {
                write!(f, "Device is not an input device: {id}")
            }
            InputValidationError::DeviceNotFound(id) => {
                write!(f, "Input device not found: {id}")
            }
            InputValidationError::AlreadyCapturing(id) => {
                write!(f, "Capture already active on device: {id}")
            }
        }
    }
}

impl std::error::Error for InputValidationError {}

// Unit tests moved to .agents/scripts/test_suite2.1/ per project rules.
