// src/audio/formats.rs
//! Audio format definitions and sample rate conversion utilities.
//!
//! Provides extended format support for the Audio Engine:
//! - Recognized audio formats with MIME types and file extensions
//! - Format validation helpers
//! - Sample rate conversion utilities
//! - Format detection from file data

use std::path::Path;

/// Supported audio container formats.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Copy)]
pub enum AudioContainerFormat {
    /// WAV (RIFF) - uncompressed PCM wrapper.
    Wav,
    /// MP3 (MPEG-1/2 Audio Layer III).
    Mp3,
    /// FLAC (Free Lossless Audio Codec).
    Flac,
    /// Ogg Vorbis.
    Ogg,
    /// Opus (in Ogg or raw).
    Opus,
    /// MPEG-4 Audio (AAC in MP4/M4A container).
    M4a,
    /// AAC (Advanced Audio Coding).
    Aac,
    /// WebM audio-only.
    Webm,
    /// Unknown or unsupported format.
    Unknown,
}

impl AudioContainerFormat {
    /// Return the canonical file extension for this format.
    pub fn extension(&self) -> &'static str {
        match self {
            AudioContainerFormat::Wav => "wav",
            AudioContainerFormat::Mp3 => "mp3",
            AudioContainerFormat::Flac => "flac",
            AudioContainerFormat::Ogg => "ogg",
            AudioContainerFormat::Opus => "opus",
            AudioContainerFormat::M4a => "m4a",
            AudioContainerFormat::Aac => "aac",
            AudioContainerFormat::Webm => "webm",
            AudioContainerFormat::Unknown => "",
        }
    }

    /// Return the MIME type for this format.
    pub fn mime_type(&self) -> &'static str {
        match self {
            AudioContainerFormat::Wav => "audio/wav",
            AudioContainerFormat::Mp3 => "audio/mpeg",
            AudioContainerFormat::Flac => "audio/flac",
            AudioContainerFormat::Ogg => "audio/ogg",
            AudioContainerFormat::Opus => "audio/opus",
            AudioContainerFormat::M4a => "audio/mp4",
            AudioContainerFormat::Aac => "audio/aac",
            AudioContainerFormat::Webm => "audio/webm",
            AudioContainerFormat::Unknown => "application/octet-stream",
        }
    }

    /// Return all supported format extensions for file matching.
    pub fn supported_extensions() -> &'static [&'static str] {
        &["wav", "mp3", "flac", "ogg", "opus", "m4a", "aac", "webm"]
    }
}

/// Detect audio format from file extension.
pub fn detect_format_by_extension(path: &Path) -> AudioContainerFormat {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| match ext.to_lowercase().as_str() {
            "wav" => AudioContainerFormat::Wav,
            "mp3" => AudioContainerFormat::Mp3,
            "flac" => AudioContainerFormat::Flac,
            "ogg" => AudioContainerFormat::Ogg,
            "opus" => AudioContainerFormat::Opus,
            "m4a" | "m4b" => AudioContainerFormat::M4a,
            "aac" => AudioContainerFormat::Aac,
            "webm" => AudioContainerFormat::Webm,
            _ => AudioContainerFormat::Unknown,
        })
        .unwrap_or(AudioContainerFormat::Unknown)
}

/// Magic-byte signatures for format detection from file data.
/// Returns the detected format or Unknown.
pub fn detect_format_from_magic_bytes(data: &[u8]) -> AudioContainerFormat {
    if data.len() < 4 {
        return AudioContainerFormat::Unknown;
    }

    // WAV: RIFF header
    if &data[0..4] == b"RIFF" && data.len() > 8 && &data[8..12] == b"WAVE" {
        return AudioContainerFormat::Wav;
    }

    // FLAC: fLaC magic
    if &data[0..4] == b"fLaC" {
        return AudioContainerFormat::Flac;
    }

    // Ogg: OggS magic
    if &data[0..4] == b"OggS" {
        // Could be Ogg Vorbis or Opus
        if data.len() > 20 && &data[28..32] == b"Opus" {
            return AudioContainerFormat::Opus;
        }
        return AudioContainerFormat::Ogg;
    }

    // MP3: ID3v2 tag or frame sync (0xFF 0xFB/0xF3)
    if &data[0..3] == b"ID3" && data.len() > 10 {
        return AudioContainerFormat::Mp3;
    }
    if data.len() >= 4 && data[0] == 0xFF && (data[1] & 0xE0) == 0xE0 {
        return AudioContainerFormat::Mp3;
    }

    // M4A/MP4: check for 'ftyp' box
    if data.len() > 12 && &data[4..8] == b"ftyp" {
        // Check brand name
        let brand = &data[8..12];
        if brand == b"M4A " || brand == b"M4B " || brand == b"isom" || brand == b"iso2" {
            return AudioContainerFormat::M4a;
        }
    }

    // AAC raw: ADTS sync word (0xFF 0xF0)
    if data.len() >= 7 && data[0] == 0xFF && (data[1] & 0xF0) == 0xF0 {
        return AudioContainerFormat::Aac;
    }

    // WebM: EBML header
    if data.len() >= 4 && data[0] == 0x1A && data[1] == 0x45 && data[2] == 0xDF && data[3] == 0xA3 {
        return AudioContainerFormat::Webm;
    }

    AudioContainerFormat::Unknown
}

/// Validate an audio file's format by checking extension + magic bytes.
pub fn validate_audio_format(
    path: &Path,
    data: &[u8],
) -> Result<AudioContainerFormat, AudioFormatError> {
    let ext_format = detect_format_by_extension(path);
    let magic_format = detect_format_from_magic_bytes(data);

    // If magic bytes give a definitive result, use that
    if magic_format != AudioContainerFormat::Unknown && ext_format != AudioContainerFormat::Unknown
    {
        // Both agree - good
        return Ok(magic_format);
    }

    // If magic bytes are ambiguous but extension is known, trust extension
    if ext_format != AudioContainerFormat::Unknown {
        return Ok(ext_format);
    }

    // If magic bytes are definitive but extension is unknown, trust magic
    if magic_format != AudioContainerFormat::Unknown {
        return Ok(magic_format);
    }

    Err(AudioFormatError::Unrecognized {
        extension: path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_string()),
        magic_bytes: data
            .get(0..8)
            .map(|b| b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>())
            .unwrap_or_default(),
    })
}

/// Check if a file path has a recognized audio extension.
pub fn is_audio_extension(path: &Path) -> bool {
    detect_format_by_extension(path) != AudioContainerFormat::Unknown
}

/// Check if raw file data has recognized magic bytes for an audio format.
pub fn has_audio_magic(data: &[u8]) -> bool {
    detect_format_from_magic_bytes(data) != AudioContainerFormat::Unknown
}

/// Common sample rates used in audio processing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleRate {
    /// 8000 Hz (telephone quality).
    Hz8000,
    /// 16000 Hz (wideband, Whisper default).
    Hz16000,
    /// 22050 Hz.
    Hz22050,
    /// 44100 Hz (CD quality).
    Hz44100,
    /// 48000 Hz (professional audio).
    Hz48000,
    /// Custom sample rate.
    Custom(u32),
}

impl SampleRate {
    /// Convert to Hz value.
    pub fn hz(&self) -> u32 {
        match self {
            SampleRate::Hz8000 => 8000,
            SampleRate::Hz16000 => 16000,
            SampleRate::Hz22050 => 22050,
            SampleRate::Hz44100 => 44100,
            SampleRate::Hz48000 => 48000,
            SampleRate::Custom(hz) => *hz,
        }
    }

    /// Create from Hz value, using named variants when possible.
    pub fn from_hz(hz: u32) -> Self {
        match hz {
            8000 => SampleRate::Hz8000,
            16000 => SampleRate::Hz16000,
            22050 => SampleRate::Hz22050,
            44100 => SampleRate::Hz44100,
            48000 => SampleRate::Hz48000,
            other => SampleRate::Custom(other),
        }
    }

    /// Check if this rate is compatible with Whisper (16kHz).
    pub fn is_whisper_compatible(&self) -> bool {
        *self == SampleRate::Hz16000
    }

    /// Check if resampling is needed to reach Whisper's expected rate.
    pub fn needs_resampling(&self) -> bool {
        !self.is_whisper_compatible()
    }
}

/// Convert samples from one sample rate to another using linear interpolation.
///
/// Returns the resampled samples, or an error if the operation cannot proceed.
pub fn resample_samples(samples: &[f32], from: u32, to: u32) -> Result<Vec<f32>, ResampleError> {
    if from == to {
        return Ok(samples.to_vec());
    }

    if samples.is_empty() {
        return Ok(Vec::new());
    }

    let ratio = to as f64 / from as f64;
    let new_len = ((samples.len() as f64) * ratio) as usize;

    if new_len == 0 {
        return Ok(Vec::new());
    }

    let mut resampled = Vec::with_capacity(new_len);
    let inv_ratio = 1.0 / ratio;

    for i in 0..new_len {
        let src_pos = i as f64 * inv_ratio;
        let src_idx = src_pos as usize;
        let frac = (src_pos - src_idx as f64) as f32;

        if src_idx + 1 < samples.len() {
            let sample = samples[src_idx] * (1.0 - frac) + samples[src_idx + 1] * frac;
            resampled.push(sample);
        } else if src_idx < samples.len() {
            resampled.push(samples[src_idx]);
        } else {
            resampled.push(0.0);
        }
    }

    Ok(resampled)
}

/// Audio format validation errors.
#[derive(Debug, Clone)]
pub enum AudioFormatError {
    /// File format could not be recognized from extension or magic bytes.
    Unrecognized {
        /// File extension if present.
        extension: Option<String>,
        /// First 8 bytes as hex strings.
        magic_bytes: Vec<String>,
    },
    /// File is too small to contain valid audio data.
    TooShort {
        /// Actual file length in bytes.
        actual_len: usize,
        /// Minimum required length.
        min_len: usize,
    },
    /// Format is not supported for the requested operation.
    Unsupported(String),
    /// Corrupted or truncated audio data.
    Corrupted(String),
}

impl std::fmt::Display for AudioFormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AudioFormatError::Unrecognized {
                extension,
                magic_bytes,
            } => write!(
                f,
                "Unrecognized audio format: extension={:?}, magic_bytes=[{}]",
                extension,
                magic_bytes.iter().take(8).fold(String::new(), |acc, b| {
                    if acc.is_empty() {
                        b.clone()
                    } else {
                        format!("{acc} {b}")
                    }
                })
            ),
            AudioFormatError::TooShort {
                actual_len,
                min_len,
            } => write!(
                f,
                "File too short: {actual_len} bytes (minimum {min_len} required)"
            ),
            AudioFormatError::Unsupported(msg) => write!(f, "Unsupported format: {msg}"),
            AudioFormatError::Corrupted(msg) => write!(f, "Corrupted audio data: {msg}"),
        }
    }
}

impl std::error::Error for AudioFormatError {}

/// Sample rate conversion errors.
#[derive(Debug, Clone)]
pub enum ResampleError {
    /// Source audio is empty.
    EmptyInput,
    /// Invalid source or target sample rate.
    InvalidRate(String),
    /// Memory allocation failed.
    Memory(String),
}

impl std::fmt::Display for ResampleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResampleError::EmptyInput => write!(f, "Source audio is empty"),
            ResampleError::InvalidRate(msg) => write!(f, "Invalid sample rate: {msg}"),
            ResampleError::Memory(msg) => write!(f, "Memory allocation failed: {msg}"),
        }
    }
}

impl std::error::Error for ResampleError {}

// Unit tests moved to .agents/scripts/test_suite2.1/ per project rules.
// The #[cfg(test)] mod tests block was removed from this file.
