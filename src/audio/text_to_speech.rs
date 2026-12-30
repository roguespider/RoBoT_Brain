// src/audio/text_to_speech.rs
//! Text-to-speech pipeline: text input → voice synthesis → audio output.
//!
//! Per Architecture: Response → Speech Request → TTS Model → Audio Output
//!
//! This module implements the full TTS pipeline:
//! 1. Text normalization and tokenization
//! 2. Voice synthesis via TTS model
//! 3. Audio output generation

use std::sync::Arc;

use anyhow::Result;

use crate::audio::output::AudioOutputManager;
use crate::audio::preprocessing::normalize_samples;

/// Voice characteristics for TTS synthesis.
#[derive(Debug, Clone)]
pub struct VoiceConfig {
    /// Voice identifier (e.g., "alice", "bob").
    pub voice_id: String,
    /// Speaking rate (0.5 = slow, 1.0 = normal, 2.0 = fast).
    pub rate: f32,
    /// Pitch shift in semitones (-12 to +12).
    pub pitch: f32,
    /// Volume level (0.0 to 2.0).
    pub volume: f32,
    /// Stability (0.0 = unstable/expressive, 1.0 = stable/consistent).
    pub stability: f32,
    /// Similarity boost for voice matching (0.0 to 1.0).
    pub similarity_boost: f32,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            voice_id: "default".to_string(),
            rate: 1.0,
            pitch: 0.0,
            volume: 1.0,
            stability: 0.5,
            similarity_boost: 0.75,
        }
    }
}

/// Text-to-speech configuration.
#[derive(Debug, Clone)]
pub struct TtsConfig {
    /// Voice configuration.
    pub voice: VoiceConfig,
    /// Target sample rate in Hz.
    pub sample_rate: u32,
    /// Output audio format.
    pub output_format: TtsOutputFormat,
    /// Maximum output duration in seconds.
    pub max_duration: f32,
    /// Whether to normalize output audio.
    pub normalize_output: bool,
}

impl Default for TtsConfig {
    fn default() -> Self {
        Self {
            voice: VoiceConfig::default(),
            sample_rate: 22050,
            output_format: TtsOutputFormat::Pcm16,
            max_duration: 60.0,
            normalize_output: true,
        }
    }
}

/// Output audio format for TTS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TtsOutputFormat {
    /// 16-bit PCM.
    Pcm16,
    /// 32-bit floating point.
    Float32,
    /// 8-bit unsigned PCM.
    Pcm8,
}

/// TTS synthesis result.
#[derive(Debug, Clone)]
pub struct TtsResult {
    /// Generated audio samples.
    pub samples: Vec<f32>,
    /// Duration of the generated audio in seconds.
    pub duration_seconds: f32,
    /// Voice used for synthesis.
    pub voice_id: String,
    /// Number of characters in the input text.
    pub char_count: usize,
    /// Tokens processed.
    pub tokens_processed: usize,
}

/// Text-to-speech pipeline.
///
/// Orchestrates the full TTS pipeline from text to audio output.
pub struct TextToSpeech {
    config: TtsConfig,
    output_manager: AudioOutputManager,
    tts_model: Option<Arc<TtsModel>>,
}

impl TextToSpeech {
    /// Create a new TTS pipeline with the given configuration.
    pub fn new(config: TtsConfig) -> Self {
        Self {
            config,
            output_manager: AudioOutputManager::new(),
            tts_model: None,
        }
    }

    /// Create with default configuration.
    pub fn with_default_config() -> Self {
        Self::new(TtsConfig::default())
    }

    /// Set the TTS model for synthesis.
    pub fn set_tts_model(&mut self, model: TtsModel) {
        self.tts_model = Some(Arc::new(model));
    }

    /// Get the current configuration.
    pub fn config(&self) -> &TtsConfig {
        &self.config
    }

    /// Synthesize speech from text.
    pub fn synthesize(&self, text: &str) -> Result<TtsResult> {
        if text.is_empty() {
            return Ok(TtsResult {
                samples: Vec::new(),
                duration_seconds: 0.0,
                voice_id: self.config.voice.voice_id.clone(),
                char_count: 0,
                tokens_processed: 0,
            });
        }

        // Step 1: Validate text length
        let char_count = text.chars().count();
        let estimated_duration = estimate_duration(text, self.config.voice.rate);
        if estimated_duration > self.config.max_duration {
            anyhow::bail!(
                "Text too long: estimated {:.2}s exceeds max duration {:.2}s",
                estimated_duration,
                self.config.max_duration
            );
        }

        // Step 2: Normalize text
        let normalized = normalize_text(text);

        // Step 3: Tokenize
        let tokens = tokenize_text(&normalized);
        let tokens_processed = tokens.len();

        // Step 4: Synthesize audio
        let samples = if let Some(ref model) = self.tts_model {
            model.synthesize(&normalized, &self.config.voice)?
        } else {
            // Fallback: generate placeholder audio
            generate_placeholder_audio(&normalized, self.config.sample_rate, &self.config.voice)
        };

        // Step 5: Normalize output
        let samples = if self.config.normalize_output && !samples.is_empty() {
            normalize_samples(&samples, -16.0)
        } else {
            samples
        };

        let duration = samples.len() as f32 / self.config.sample_rate as f32;

        Ok(TtsResult {
            samples,
            duration_seconds: duration,
            voice_id: self.config.voice.voice_id.clone(),
            char_count,
            tokens_processed,
        })
    }

    /// Synthesize speech and play through the default output device.
    pub fn synthesize_and_play(&mut self, text: &str) -> Result<TtsResult> {
        let result = self.synthesize(text)?;

        if !result.samples.is_empty() {
            let default_id = self
                .output_manager
                .default_output_id()
                .map(|s| s.to_string());
            if let Some(id) = default_id {
                let playback_handle = self.output_manager.start_playback(&id, &result.samples)?;
                if playback_handle.is_playing() {
                    tracing::info!(
                        "Playing TTS output: {:.2}s, voice: {}",
                        result.duration_seconds,
                        result.voice_id
                    );
                }
            }
        }

        Ok(result)
    }

    /// Generate audio samples for a given voice ID without text.
    ///
    /// Useful for voice verification or warmup.
    pub fn generate_voice_print(&self, voice_id: &str) -> Result<Vec<f32>> {
        let sample_rate = self.config.sample_rate;
        let duration = 1.0; // 1 second of voice print
        let samples = (duration * sample_rate as f32) as usize;

        let mut output = Vec::with_capacity(samples);
        let voice_seed = hash_voice_id(voice_id);

        // Generate a distinctive tone pattern for the voice
        let base_freq = 200.0 + (voice_seed % 200) as f32;
        for i in 0..samples {
            let t = i as f32 / sample_rate as f32;
            let value = ((t * base_freq * 2.0 * std::f32::consts::PI).sin()
                + (t * base_freq * 3.0 * std::f32::consts::PI).sin() * 0.3)
                * 0.2;
            output.push(value);
        }

        Ok(output)
    }
}

/// Text normalization: convert raw text to a format suitable for TTS.
pub fn normalize_text(text: &str) -> String {
    // Basic text normalization: split_whitespace handles all whitespace including leading/trailing
    text.split_whitespace().collect::<Vec<&str>>().join(" ")
}

/// Estimate the duration of speech for a given text.
///
/// Uses average speaking rate of ~150 words per minute.
pub fn estimate_duration(text: &str, rate: f32) -> f32 {
    let words = text.split_whitespace().count();
    let wpm = 150.0 * rate.clamp(0.5, 2.0);
    (words as f32 / wpm) * 60.0
}

/// Tokenize text for TTS processing.
pub fn tokenize_text(text: &str) -> Vec<String> {
    // Simple word-level tokenization
    // In production, use a proper tokenizer for the TTS model
    text.split_whitespace().map(|w| w.to_lowercase()).collect()
}

/// Generate placeholder audio for a given text.
///
/// This is a fallback when no TTS model is available.
fn generate_placeholder_audio(text: &str, sample_rate: u32, voice: &VoiceConfig) -> Vec<f32> {
    let duration = estimate_duration(text, voice.rate);
    let num_samples = (duration * sample_rate as f32) as usize;
    let voice_seed = hash_voice_id(&voice.voice_id);
    let mut samples = Vec::with_capacity(num_samples);

    // Generate speech-like pattern
    let base_freq = 150.0 + (voice_seed % 100) as f32 + voice.pitch * 5.0;
    let amplitude = voice.volume * 0.5;

    for i in 0..num_samples {
        let t = i as f32 / sample_rate as f32;
        // Simulate speech prosody with amplitude modulation
        let prosody = 0.5 + 0.5 * (t * 4.0).sin().abs();
        let value = (t * base_freq * 2.0 * std::f32::consts::PI).sin() * prosody * amplitude;
        samples.push(value);
    }

    samples
}

/// Hash a voice ID to a deterministic seed.
fn hash_voice_id(voice_id: &str) -> u32 {
    let mut hash: u32 = 5381;
    for byte in voice_id.bytes() {
        hash = hash.wrapping_mul(33).wrapping_add(byte as u32);
    }
    hash
}

/// TTS model interface for synthesis.
///
/// The actual implementation delegates to the AI Runtime.
pub struct TtsModel {
    /// Model identifier.
    pub model_id: String,
    /// Supported languages.
    pub languages: Vec<String>,
    /// Sample rate the model was trained at.
    pub sample_rate: u32,
}

impl TtsModel {
    /// Create a new TTS model instance.
    pub fn new(model_id: &str, sample_rate: u32) -> Self {
        Self {
            model_id: model_id.to_string(),
            languages: vec!["en".to_string()],
            sample_rate,
        }
    }

    /// Synthesize speech from text using the TTS model.
    pub fn synthesize(&self, text: &str, voice: &VoiceConfig) -> Result<Vec<f32>> {
        if self.model_id.is_empty() {
            anyhow::bail!("TTS model not loaded");
        }

        let estimated_duration = estimate_duration(text, voice.rate);
        tracing::info!(
            "Synthesizing {:.2}s of speech with model '{}', voice: {}",
            estimated_duration,
            self.model_id,
            voice.voice_id
        );

        // In production, this would call the actual TTS model inference
        Ok(generate_placeholder_audio(text, self.sample_rate, voice))
    }

    /// Check if this model supports a given language.
    pub fn supports_language(&self, language: &str) -> bool {
        self.languages.iter().any(|l| l == language)
    }

    /// List available voices for this model.
    pub fn available_voices(&self) -> Vec<String> {
        vec![self.model_id.clone()]
    }
}

/// TTS synthesis errors.
#[derive(Debug, Clone)]
pub enum TtsError {
    /// Text is empty.
    EmptyText,
    /// Text exceeds maximum duration.
    TooLong {
        estimated_duration: f32,
        max_duration: f32,
    },
    /// Model inference failed.
    Inference(String),
    /// Unsupported language.
    UnsupportedLanguage(String),
    /// Unsupported voice.
    UnsupportedVoice(String),
}

impl std::fmt::Display for TtsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TtsError::EmptyText => write!(f, "Input text is empty"),
            TtsError::TooLong {
                estimated_duration,
                max_duration,
            } => write!(
                f,
                "Text too long: estimated {:.2}s (maximum: {:.2}s)",
                estimated_duration, max_duration
            ),
            TtsError::Inference(msg) => write!(f, "Synthesis failed: {msg}"),
            TtsError::UnsupportedLanguage(lang) => {
                write!(f, "Unsupported language: {lang}")
            }
            TtsError::UnsupportedVoice(voice) => write!(f, "Unsupported voice: {voice}"),
        }
    }
}

impl std::error::Error for TtsError {}

/// Convenience function to synthesize text to speech.
pub fn synthesize_text(text: &str) -> Result<TtsResult> {
    let tts = TextToSpeech::with_default_config();
    tts.synthesize(text)
}
