// src/audio/preprocessing.rs
//! Audio preprocessing: noise reduction, normalization, VAD (voice activity detection), resampling.
//!
//! Provides preprocessing utilities used by the speech-to-text pipeline:
//! - Noise reduction via spectral gating
//! - Signal normalization
//! - Voice Activity Detection
//! - Sample rate conversion
//! - DC offset removal
//! - Pre-emphasis filtering

use anyhow::{Context, Result};

use crate::audio::formats::resample_samples;

/// Preprocessing pipeline configuration.
#[derive(Debug, Clone)]
pub struct PreprocessingConfig {
    /// Noise reduction strength (0.0 = none, 1.0 = maximum).
    pub noise_reduction_strength: f32,
    /// Target RMS level for normalization (in dBFS).
    pub target_rms_db: f32,
    /// VAD sensitivity threshold (0.0 = least sensitive, 1.0 = most sensitive).
    pub vad_sensitivity: f32,
    /// VAD minimum speech segment duration in seconds.
    pub vad_min_speech_duration: f32,
    /// VAD minimum silence segment duration in seconds.
    pub vad_min_silence_duration: f32,
    /// Apply pre-emphasis filter (typically 0.97 for speech).
    pub pre_emphasis_coeff: Option<f32>,
    /// Target sample rate for resampling (None = no resampling).
    pub target_sample_rate: Option<u32>,
}

impl Default for PreprocessingConfig {
    fn default() -> Self {
        Self {
            noise_reduction_strength: 0.3,
            target_rms_db: -20.0,
            vad_sensitivity: 0.5,
            vad_min_speech_duration: 0.1,
            vad_min_silence_duration: 0.3,
            pre_emphasis_coeff: Some(0.97),
            target_sample_rate: Some(16000),
        }
    }
}

/// Preprocessed audio result.
#[derive(Debug, Clone)]
pub struct PreprocessedAudio {
    /// Preprocessed samples.
    pub samples: Vec<f32>,
    /// Voice activity segments [start, end] in seconds.
    pub voice_segments: Vec<(f32, f32)>,
    /// Whether the audio contains significant speech.
    pub has_speech: bool,
    /// RMS level of the output in dBFS.
    pub output_rms_db: f32,
    /// Number of samples removed by VAD trimming.
    pub trimmed_samples: usize,
}

/// Audio preprocessing pipeline.
///
/// Applies a series of preprocessing steps to raw audio samples:
/// 1. DC offset removal
/// 2. Pre-emphasis filtering
/// 3. Noise reduction
/// 4. Normalization
/// 5. Voice Activity Detection
/// 6. Resampling (if needed)
pub struct AudioPreprocessor {
    config: PreprocessingConfig,
}

impl AudioPreprocessor {
    /// Create a new preprocessor with the given configuration.
    pub fn new(config: PreprocessingConfig) -> Self {
        Self { config }
    }

    /// Create a preprocessor with default settings.
    pub fn with_default_config() -> Self {
        Self::new(PreprocessingConfig::default())
    }

    /// Get the current configuration.
    pub fn config(&self) -> &PreprocessingConfig {
        &self.config
    }

    /// Process raw audio samples through the full preprocessing pipeline.
    ///
    /// Returns preprocessed samples with voice activity metadata.
    pub fn process(&self, samples: &[f32], sample_rate: u32) -> Result<PreprocessedAudio> {
        if samples.is_empty() {
            return Ok(PreprocessedAudio {
                samples: Vec::new(),
                voice_segments: Vec::new(),
                has_speech: false,
                output_rms_db: f32::NEG_INFINITY,
                trimmed_samples: 0,
            });
        }

        let mut processed = samples.to_vec();

        // Step 1: Remove DC offset
        processed = remove_dc_offset(&processed);

        // Step 2: Apply pre-emphasis
        if let Some(coeff) = self.config.pre_emphasis_coeff {
            processed = apply_pre_emphasis(&processed, coeff);
        }

        // Step 3: Noise reduction
        if self.config.noise_reduction_strength > 0.0 {
            processed = apply_noise_reduction(
                &processed,
                sample_rate,
                self.config.noise_reduction_strength,
            );
        }

        // Step 4: Normalize
        processed = normalize_samples(&processed, self.config.target_rms_db);

        // Step 5: Voice Activity Detection
        let vad_result = detect_voice_activity(&processed, sample_rate, &self.config);

        // Step 6: Trim silence based on VAD
        let (trimmed, trimmed_count) = trim_silence(&processed, &vad_result.voice_segments);

        // Step 7: Resample if needed
        let final_samples = if let Some(target_rate) = self.config.target_sample_rate {
            if target_rate != sample_rate {
                resample_samples(&trimmed, sample_rate, target_rate)
                    .with_context(|| "Resampling failed")?
            } else {
                trimmed
            }
        } else {
            trimmed
        };

        let output_rms = calculate_rms_db(&final_samples);

        Ok(PreprocessedAudio {
            samples: final_samples,
            voice_segments: vad_result.voice_segments,
            has_speech: vad_result.has_speech,
            output_rms_db: output_rms,
            trimmed_samples: trimmed_count,
        })
    }

    /// Process audio and return only the preprocessed samples (no VAD metadata).
    pub fn process_simple(&self, samples: &[f32], sample_rate: u32) -> Result<Vec<f32>> {
        let result = self.process(samples, sample_rate)?;
        Ok(result.samples)
    }

    /// Check if audio contains speech based on VAD analysis.
    pub fn has_speech(&self, samples: &[f32], sample_rate: u32) -> Result<bool> {
        let vad = detect_voice_activity(samples, sample_rate, &self.config);
        Ok(vad.has_speech)
    }
}

/// Remove DC offset from audio samples.
///
/// Subtracts the mean value from all samples to center the waveform at zero.
pub fn remove_dc_offset(samples: &[f32]) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }

    let mean: f32 = samples.iter().sum::<f32>() / samples.len() as f32;
    samples.iter().map(|&s| s - mean).collect()
}

/// Apply pre-emphasis filtering to audio samples.
///
/// Pre-emphasis amplifies high frequencies, which improves speech recognition
/// accuracy. Uses the formula: y[n] = x[n] - alpha * x[n-1].
pub fn apply_pre_emphasis(samples: &[f32], coefficient: f32) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }

    let mut output = vec![samples[0]];
    for i in 1..samples.len() {
        let val = samples[i] - coefficient * samples[i - 1];
        output.push(val);
    }
    output
}

/// Apply spectral noise reduction to audio samples.
///
/// Uses a simple spectral gating approach: estimate noise from silent periods,
/// then subtract the noise floor from the signal.
pub fn apply_noise_reduction(samples: &[f32], sample_rate: u32, strength: f32) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }

    // Estimate noise floor from the quietest 10% of frames
    let frame_size = (sample_rate as f64 * 0.025).ceil() as usize; // 25ms frames
    if frame_size == 0 || samples.len() < frame_size {
        return samples.to_vec();
    }

    let mut frame_rms: Vec<f32> = Vec::new();
    for frame in samples.chunks(frame_size) {
        let rms = (frame.iter().map(|&s| s * s).sum::<f32>() / frame.len() as f32).sqrt();
        frame_rms.push(rms);
    }

    if frame_rms.is_empty() {
        return samples.to_vec();
    }

    // Noise floor: average of lowest 10% of frame RMS values
    let mut sorted_rms = frame_rms.clone();
    sorted_rms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let noise_threshold_index = (sorted_rms.len() * 10 / 100).max(1);
    let noise_floor: f32 =
        sorted_rms[..noise_threshold_index].iter().sum::<f32>() / noise_threshold_index as f32;

    // Apply spectral gating
    let strength = strength.clamp(0.0, 1.0);
    samples
        .iter()
        .enumerate()
        .map(|(i, &sample)| {
            let frame_idx = i / frame_size;
            let frame_rms_val = *frame_rms.get(frame_idx).unwrap_or(&0.0);
            let ratio = (frame_rms_val - noise_floor).max(0.0) / (frame_rms_val + 1e-10);
            sample * (1.0 - strength * (1.0 - ratio))
        })
        .collect()
}

/// Normalize audio samples to a target RMS level.
///
/// Scales all samples so that the RMS energy matches the target dBFS level.
pub fn normalize_samples(samples: &[f32], target_rms_db: f32) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }

    let current_rms = samples.iter().map(|&s| s * s).sum::<f32>() / samples.len() as f32;
    let current_rms_linear = current_rms.sqrt();

    let target_linear = 10.0_f32.powf(target_rms_db / 20.0);

    if current_rms_linear < 1e-10 {
        return samples.to_vec();
    }

    let gain = target_linear / (current_rms_linear + 1e-10);
    samples.iter().map(|&s| s * gain).collect()
}

/// Calculate RMS level of audio samples in dBFS.
pub fn calculate_rms_db(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return f32::NEG_INFINITY;
    }

    let rms = samples.iter().map(|&s| s * s).sum::<f32>() / samples.len() as f32;

    20.0 * (rms.sqrt() + 1e-10).log10()
}

/// Voice Activity Detection result.
#[derive(Debug, Clone)]
pub struct VadResult {
    /// Voice activity segments as [start, end] in seconds.
    pub voice_segments: Vec<(f32, f32)>,
    /// Whether significant speech was detected.
    pub has_speech: bool,
}

/// Detect voice activity in audio samples.
///
/// Uses energy-based VAD: frames above the energy threshold are considered
/// speech. Consecutive speech frames are merged into segments.
pub fn detect_voice_activity(
    samples: &[f32],
    sample_rate: u32,
    config: &PreprocessingConfig,
) -> VadResult {
    if samples.is_empty() {
        return VadResult {
            voice_segments: Vec::new(),
            has_speech: false,
        };
    }

    let frame_size = (sample_rate as f64 * 0.025).ceil() as usize; // 25ms frames
    if frame_size == 0 {
        return VadResult {
            voice_segments: Vec::new(),
            has_speech: false,
        };
    }

    let min_speech_frames = (config.vad_min_speech_duration / 0.025).ceil() as usize;
    let min_silence_frames = (config.vad_min_silence_duration / 0.025).ceil() as usize;

    // Calculate energy for each frame
    let energy_threshold = energy_threshold_from_sensitivity(config.vad_sensitivity);

    let mut frame_energy: Vec<f32> = Vec::new();
    for frame in samples.chunks(frame_size) {
        let energy = frame.iter().map(|&s| s * s).sum::<f32>() / frame.len() as f32;
        frame_energy.push(energy);
    }

    if frame_energy.is_empty() {
        return VadResult {
            voice_segments: Vec::new(),
            has_speech: false,
        };
    }

    // Identify speech and non-speech frames
    let is_speech: Vec<bool> = frame_energy.iter().map(|&e| e > energy_threshold).collect();

    // Merge consecutive speech frames into segments
    let mut segments: Vec<(f32, f32)> = Vec::new();
    let mut in_speech = false;
    let mut segment_start = 0usize;
    let mut consecutive_speech = 0usize;
    let mut consecutive_silence = 0usize;

    for (i, &speech) in is_speech.iter().enumerate() {
        if speech {
            if !in_speech {
                segment_start = i;
                consecutive_speech = 1;
                consecutive_silence = 0;
                in_speech = true;
            } else {
                consecutive_speech += 1;
                consecutive_silence = 0;
            }
        } else {
            if in_speech {
                consecutive_silence += 1;
            }
            // Check if we should close the segment
            if consecutive_silence >= min_silence_frames {
                if consecutive_speech >= min_speech_frames {
                    let start_sec = segment_start as f32 * 0.025;
                    let end_sec = (i + 1) as f32 * 0.025;
                    segments.push((start_sec, end_sec));
                }
                in_speech = false;
                consecutive_speech = 0;
                consecutive_silence = 0;
            }
        }
    }

    // Handle segment that extends to end of audio
    if in_speech && consecutive_speech >= min_speech_frames {
        let start_sec = segment_start as f32 * 0.025;
        let end_sec = frame_energy.len() as f32 * 0.025;
        segments.push((start_sec, end_sec));
    }

    let has_speech = !segments.is_empty();

    VadResult {
        voice_segments: segments,
        has_speech,
    }
}

/// Calculate energy threshold from sensitivity setting.
fn energy_threshold_from_sensitivity(sensitivity: f32) -> f32 {
    // sensitivity 0.0 = high threshold (fewer false positives)
    // sensitivity 1.0 = low threshold (more sensitive)
    let base_threshold = 0.01;
    let range = 0.1 - base_threshold;
    base_threshold + range * (1.0 - sensitivity)
}

/// Trim silence from audio based on VAD voice segments.
///
/// Returns the trimmed samples and the number of samples removed.
pub fn trim_silence(samples: &[f32], voice_segments: &[(f32, f32)]) -> (Vec<f32>, usize) {
    if samples.is_empty() || voice_segments.is_empty() {
        return (Vec::new(), samples.len());
    }

    let sample_rate = 16000; // Assume 16kHz for this calculation
    let start_idx = (voice_segments[0].0 * sample_rate as f32) as usize;
    let end_idx = (voice_segments[voice_segments.len() - 1].1 * sample_rate as f32) as usize;

    let actual_end = end_idx.min(samples.len());
    let trimmed: Vec<f32> = samples[start_idx..actual_end].to_vec();
    let removed = samples.len() - trimmed.len();

    (trimmed, removed)
}

/// Detect silence regions in audio.
///
/// Returns [start, end] segments (in seconds) where the audio is silent.
pub fn detect_silence(
    samples: &[f32],
    sample_rate: u32,
    silence_threshold_db: f32,
    frame_duration: f32,
) -> Vec<(f32, f32)> {
    if samples.is_empty() || sample_rate == 0 {
        return Vec::new();
    }

    let frame_size = ((sample_rate as f32) * frame_duration).ceil() as usize;
    if frame_size == 0 {
        return Vec::new();
    }

    let mut silence_segments: Vec<(f32, f32)> = Vec::new();
    let mut in_silence = false;
    let mut segment_start = 0.0;

    for (i, frame) in samples.chunks(frame_size).enumerate() {
        let rms_db = calculate_rms_db(frame);
        let is_silent = rms_db <= silence_threshold_db;

        if is_silent && !in_silence {
            in_silence = true;
            segment_start = i as f32 * frame_duration;
        } else if !is_silent && in_silence {
            in_silence = false;
            let end = (i + 1) as f32 * frame_duration;
            silence_segments.push((segment_start, end));
        }
    }

    if in_silence {
        let end = samples.len() as f32 / sample_rate as f32;
        silence_segments.push((segment_start, end));
    }

    silence_segments
}

/// Pad audio with silence to a target duration.
pub fn pad_to_duration(samples: &[f32], sample_rate: u32, target_duration: f32) -> Vec<f32> {
    let target_samples = (target_duration * sample_rate as f32) as usize;
    if samples.len() >= target_samples {
        return samples.to_vec();
    }

    let padding = vec![0.0; target_samples - samples.len()];
    let mut padded = samples.to_vec();
    padded.extend(padding);
    padded
}

/// Crossfade between two audio segments for smooth transitions.
pub fn crossfade(a: &[f32], b: &[f32], overlap: usize) -> Result<Vec<f32>> {
    if a.is_empty() || b.is_empty() {
        return if a.is_empty() {
            Ok(b.to_vec())
        } else {
            Ok(a.to_vec())
        };
    }

    let overlap = overlap.min(a.len()).min(b.len());
    let output_len = a.len() + b.len() - overlap;
    let mut output = Vec::with_capacity(output_len);

    // First part of A (before overlap)
    let a_before = &a[..a.len() - overlap];
    output.extend(a_before);

    // Crossfade region
    for i in 0..overlap {
        let fade_in = i as f32 / overlap as f32;
        let fade_out = 1.0 - fade_in;
        let val = a[a.len() - overlap + i] * fade_out + b[i] * fade_in;
        output.push(val);
    }

    // Second part of B (after overlap)
    let b_after = &b[overlap..];
    output.extend(b_after);

    Ok(output)
}

/// Audio preprocessing errors.
#[derive(Debug, Clone)]
pub enum PreprocessingError {
    /// Input samples are empty.
    EmptyInput,
    /// Sample rate is invalid.
    InvalidSampleRate(u32),
    /// Resampling failed.
    Resample(String),
    /// VAD analysis failed.
    VadFailed(String),
}

impl std::fmt::Display for PreprocessingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PreprocessingError::EmptyInput => write!(f, "Input samples are empty"),
            PreprocessingError::InvalidSampleRate(rate) => {
                write!(f, "Invalid sample rate: {rate} Hz")
            }
            PreprocessingError::Resample(msg) => write!(f, "Resample failed: {msg}"),
            PreprocessingError::VadFailed(msg) => write!(f, "VAD failed: {msg}"),
        }
    }
}

impl std::error::Error for PreprocessingError {}

// Unit tests moved to .agents/scripts/test_suite2.1/ per project rules.
// The #[cfg(test)] mod tests block was removed from this file.
