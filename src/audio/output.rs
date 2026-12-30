// src/audio/output.rs
//! Audio output playback: play audio samples, stream to speakers, handle volume/muting.
//!
//! Provides the [`AudioOutput`] abstraction for playing audio through output devices,
//! along with the [`AudioOutputManager`] for device enumeration and selection.

use anyhow::Result;

use crate::audio::{AudioDevice, AudioFormat};

/// Events emitted during audio playback.
#[derive(Debug, Clone)]
pub enum AudioOutputEvent {
    /// Playback started with the given duration.
    Started { duration_seconds: f32 },
    /// Playback stopped.
    Stopped,
    /// Current playback position updated.
    PositionChanged { position_seconds: f32 },
    /// A volume change occurred.
    VolumeChanged { volume: f32 },
    /// Mute state changed.
    Muted(bool),
    /// An error occurred during playback.
    Error(String),
}

/// Audio output playback session.
///
/// Represents an active playback session on a specific output device.
pub struct AudioOutput {
    device: AudioDevice,
    format: AudioFormat,
    buffer_size: usize,
    volume: f32,
    muted: bool,
    playing: bool,
    current_position: f32,
    total_duration: f32,
}

impl AudioOutput {
    /// Create a new audio output session.
    pub fn new(device: AudioDevice, format: AudioFormat) -> Self {
        Self {
            device,
            format,
            buffer_size: 2048,
            volume: 1.0,
            muted: false,
            playing: false,
            current_position: 0.0,
            total_duration: 0.0,
        }
    }

    /// Get the device associated with this output.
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

    /// Get whether the output is currently muted.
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

    /// Set the buffer size in samples (default: 2048).
    pub fn set_buffer_size(&mut self, size: usize) {
        self.buffer_size = size.max(64);
    }

    /// Check if playback is currently active.
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Get the current playback position in seconds.
    pub fn current_position(&self) -> f32 {
        self.current_position
    }

    /// Get the total duration of the current audio in seconds.
    pub fn total_duration(&self) -> f32 {
        self.total_duration
    }

    /// Get the sample rate of the output device.
    pub fn sample_rate(&self) -> u32 {
        self.device.sample_rate_hz
    }

    /// Calculate the effective volume considering mute state.
    pub fn effective_volume(&self) -> f32 {
        if self.muted { 0.0 } else { self.volume }
    }

    /// Apply volume gain to samples.
    pub fn apply_volume(&self, samples: &[f32]) -> Vec<f32> {
        let gain = self.effective_volume();
        if gain == 0.0 {
            return vec![0.0; samples.len()];
        }
        if gain == 1.0 {
            return samples.to_vec();
        }
        samples.iter().map(|&s| s * gain).collect()
    }

    /// Prepare samples for playback (apply volume, ensure correct format).
    pub fn prepare_samples(&self, samples: &[f32]) -> Vec<f32> {
        self.apply_volume(samples)
    }

    /// Calculate playback duration for a given number of samples.
    pub fn samples_to_duration(&self, num_samples: usize) -> f32 {
        num_samples as f32 / self.device.sample_rate_hz as f32
    }

    /// Calculate the number of samples needed for a given duration.
    pub fn duration_to_samples(&self, duration: f32) -> usize {
        (duration * self.device.sample_rate_hz as f32) as usize
    }

    /// Update the playback position.
    pub fn set_position(&mut self, position_seconds: f32) {
        self.current_position = position_seconds.min(self.total_duration);
    }

    /// Start playback of samples through the output device.
    pub fn start_playback(&mut self, samples: &[f32]) -> Result<()> {
        if self.playing {
            anyhow::bail!("Playback already active on this output");
        }

        if samples.is_empty() {
            self.playing = false;
            return Ok(());
        }

        self.playing = true;
        self.total_duration = self.samples_to_duration(samples.len());
        self.current_position = 0.0;

        tracing::info!(
            "Starting audio playback on device '{}', duration: {:.2}s, samples: {}",
            self.device.name,
            self.total_duration,
            samples.len()
        );

        Ok(())
    }

    /// Stop playback.
    pub fn stop_playback(&mut self) {
        if self.playing {
            tracing::info!("Stopping audio playback on device '{}'", self.device.name);
            self.playing = false;
            self.current_position = 0.0;
        }
    }

    /// Check if playback has completed.
    pub fn is_complete(&self) -> bool {
        !self.playing && self.current_position >= self.total_duration
    }

    /// Advance the playback position by a time delta.
    pub fn advance_position(&mut self, delta_seconds: f32) {
        if self.playing {
            self.current_position += delta_seconds;
            if self.current_position >= self.total_duration {
                self.current_position = self.total_duration;
                self.playing = false;
            }
        }
    }

    /// Simulate playing a batch of samples (for testing).
    ///
    /// In production, this would write to the audio hardware.
    pub fn play_batch(&self, samples_data: &[f32]) -> Result<()> {
        if !self.playing || self.muted {
            return Ok(());
        }

        // Placeholder: in production, this writes to audio hardware
        let sample_count = samples_data.len();
        tracing::debug!(
            "Playing {} samples on device '{}'",
            sample_count,
            self.device.name
        );

        Ok(())
    }
}

/// Manager for audio output devices.
///
/// Handles device enumeration, selection, and output session lifecycle.
pub struct AudioOutputManager {
    devices: Vec<AudioDevice>,
    active_output: Option<AudioOutput>,
    default_output_id: Option<String>,
}

impl AudioOutputManager {
    /// Create a new audio output manager.
    pub fn new() -> Self {
        Self {
            devices: Vec::new(),
            active_output: None,
            default_output_id: None,
        }
    }

    /// Register an audio output device.
    pub fn register_device(&mut self, device: AudioDevice) {
        if device.is_output {
            if self.default_output_id.is_none() {
                self.default_output_id = Some(device.id.clone());
            }
            self.devices.push(device);
        }
    }

    /// List all registered output device IDs.
    pub fn list_output_devices(&self) -> Vec<String> {
        self.devices
            .iter()
            .filter(|d| d.is_output)
            .map(|d| d.id.clone())
            .collect()
    }

    /// Get the default output device ID.
    pub fn default_output_id(&self) -> Option<&str> {
        self.default_output_id.as_deref()
    }

    /// Get a device by ID.
    pub fn get_device(&self, id: &str) -> Option<&AudioDevice> {
        self.devices.iter().find(|d| d.id == id)
    }

    /// Create a new output playback session from a device ID.
    pub fn create_output(&self, device_id: &str) -> Result<AudioOutput> {
        let device = self
            .get_device(device_id)
            .ok_or_else(|| anyhow::anyhow!("Output device not found: {}", device_id))?;

        Ok(AudioOutput::new(device.clone(), AudioFormat::Float32))
    }

    /// Create a new output playback session from the default device.
    pub fn create_default_output(&self) -> Result<AudioOutput> {
        let device_id = self
            .default_output_id
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("No default output device registered"))?;

        self.create_output(device_id)
    }

    /// Start playback on the specified device.
    pub fn start_playback(&mut self, device_id: &str, samples: &[f32]) -> Result<&AudioOutput> {
        let mut output = self.create_output(device_id)?;

        if let Some(ref mut active) = self.active_output {
            active.stop_playback();
        }

        output.start_playback(samples)?;
        self.active_output = Some(output);

        match self.active_output.as_ref() {
            Some(active) => Ok(active),
            None => anyhow::bail!("Active output unexpectedly empty after start"),
        }
    }

    /// Stop active playback.
    pub fn stop_playback(&mut self) {
        if let Some(ref mut output) = self.active_output {
            output.stop_playback();
        }
    }

    /// Get the number of registered output devices.
    pub fn output_device_count(&self) -> usize {
        self.devices.iter().filter(|d| d.is_output).count()
    }

    /// Check if there is an active playback session.
    pub fn has_active_playback(&self) -> bool {
        self.active_output
            .as_ref()
            .map(|o| o.is_playing())
            .unwrap_or(false)
    }

    /// Update the playback position of the active session.
    pub fn update_position(&mut self, delta_seconds: f32) {
        if let Some(ref mut output) = self.active_output {
            output.advance_position(delta_seconds);
        }
    }
}

impl Default for AudioOutputManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Playback state for tracking active sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackState {
    /// Not currently playing.
    Idle,
    /// Actively playing audio.
    Playing,
    /// Paused temporarily.
    Paused,
    /// Error during playback.
    Error(String),
}

/// Configuration for audio playback.
#[derive(Debug, Clone)]
pub struct PlaybackConfig {
    /// Target sample rate in Hz.
    pub sample_rate: u32,
    /// Number of channels.
    pub channels: u16,
    /// Buffer size in samples for audio device writes.
    pub buffer_size: usize,
    /// Initial volume level (0.0 to 1.0).
    pub initial_volume: f32,
    /// Whether to automatically clamp output levels.
    pub clamp_output: bool,
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            sample_rate: 16000,
            channels: 1,
            buffer_size: 2048,
            initial_volume: 1.0,
            clamp_output: true,
        }
    }
}

/// Validate an audio output device configuration.
pub fn validate_output_config(
    sample_rate: u32,
    channels: u16,
) -> Result<(), OutputValidationError> {
    if !(8000..=192000).contains(&sample_rate) {
        return Err(OutputValidationError::UnsupportedSampleRate(sample_rate));
    }

    if !(1..=2).contains(&channels) {
        return Err(OutputValidationError::UnsupportedChannels(channels));
    }

    Ok(())
}

/// Audio output validation errors.
#[derive(Debug, Clone)]
pub enum OutputValidationError {
    /// Sample rate is outside supported range.
    UnsupportedSampleRate(u32),
    /// Channel count is not supported.
    UnsupportedChannels(u16),
    /// Device is not an output device.
    NotOutputDevice(String),
    /// Device ID not found.
    DeviceNotFound(String),
}

impl std::fmt::Display for OutputValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OutputValidationError::UnsupportedSampleRate(rate) => {
                write!(
                    f,
                    "Unsupported sample rate: {rate} Hz (supported: 8000-192000)"
                )
            }
            OutputValidationError::UnsupportedChannels(channels) => {
                write!(f, "Unsupported channel count: {channels} (supported: 1-2)")
            }
            OutputValidationError::NotOutputDevice(id) => {
                write!(f, "Device is not an output device: {id}")
            }
            OutputValidationError::DeviceNotFound(id) => {
                write!(f, "Output device not found: {id}")
            }
        }
    }
}

impl std::error::Error for OutputValidationError {}

// Unit tests moved to .agents/scripts/test_suite2.1/ per project rules.
