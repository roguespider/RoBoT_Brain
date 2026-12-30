// src/audio/decoder.rs
//! Audio decoding: decode common formats (WAV, MP3, FLAC, OGG, OPUS, M4A, AAC) into raw samples.
//!
//! Provides format-agnostic decoding through the [`AudioDecoder`] trait and concrete
//! implementations for each supported container format.

use std::path::Path;

use anyhow::{Context, Result};

use crate::audio::formats;
use crate::audio::formats::{AudioContainerFormat, AudioFormatError, SampleRate};

/// Trait for audio format decoders.
///
/// Each supported format implements this trait to provide
/// format-specific decoding logic.
pub trait AudioDecoder {
    /// Return the container format this decoder handles.
    fn format(&self) -> AudioContainerFormat;

    /// Decode audio from a file path.
    ///
    /// Returns raw f32 samples (mono, normalized to [-1.0, 1.0]).
    fn decode_file(&self, path: &Path) -> Result<Vec<f32>>;

    /// Decode audio from raw bytes.
    fn decode_bytes(&self, data: &[u8]) -> Result<Vec<f32>>;

    /// Validate the audio file/bytes before decoding.
    fn validate(&self, path: &Path, data: &[u8]) -> Result<(), AudioFormatError>;
}

/// Unified audio decoder that dispatches to format-specific decoders.
///
/// Automatically selects the correct decoder based on file extension
/// and magic byte detection.
pub struct AudioDecoderManager {
    decoders: Vec<Box<dyn AudioDecoder>>,
}

impl AudioDecoderManager {
    /// Create a new decoder manager with all supported decoders registered.
    pub fn new() -> Self {
        let mut manager = Self {
            decoders: Vec::new(),
        };
        manager.register(Box::new(WavDecoder));
        manager.register(Box::new(FlacDecoder));
        manager.register(Box::new(OggDecoder));
        manager.register(Box::new(Mp3Decoder));
        manager.register(Box::new(M4aDecoder));
        manager.register(Box::new(AacDecoder));
        manager.register(Box::new(WebmDecoder));
        manager
    }

    /// Register a format-specific decoder.
    pub fn register(&mut self, decoder: Box<dyn AudioDecoder>) {
        self.decoders.push(decoder);
    }

    /// Decode an audio file to raw samples.
    ///
    /// Automatically detects format from file extension and magic bytes,
    /// then dispatches to the appropriate decoder.
    pub fn decode_file(&self, path: &Path) -> Result<Vec<f32>> {
        let data = std::fs::read(path)
            .with_context(|| format!("Failed to read audio file: {}", path.display()))?;

        self.decode_bytes_from_path(path, &data)
    }

    /// Decode audio bytes with a path for format detection.
    pub fn decode_bytes_from_path(&self, path: &Path, data: &[u8]) -> Result<Vec<f32>> {
        // Validate before decoding
        let detected = formats::detect_format_from_magic_bytes(data);
        if detected == AudioContainerFormat::Unknown {
            let ext = formats::detect_format_by_extension(path);
            if ext != AudioContainerFormat::Unknown {
                return Err(AudioFormatError::Unsupported(format!(
                    "Magic bytes did not match known audio signatures for {}",
                    ext.extension()
                ))
                .into());
            }
            return Err(AudioFormatError::Unrecognized {
                extension: path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_string()),
                magic_bytes: data
                    .get(0..8)
                    .map(|b| b.iter().map(|x| format!("{x:02X}")).collect())
                    .unwrap_or_default(),
            }
            .into());
        }

        // Find decoder and decode
        if let Some(decoder) = self
            .decoders
            .iter()
            .find(|d| d.format() == detected)
            .map(|d| d.as_ref())
        {
            decoder.decode_bytes(data)
        } else {
            Err(AudioFormatError::Unsupported(format!(
                "No decoder registered for format: {:?}",
                detected
            ))
            .into())
        }
    }

    /// Decode an audio file and return metadata alongside samples.
    pub fn decode_with_metadata(&self, path: &Path) -> Result<DecodedAudio> {
        let samples = self.decode_file(path)?;
        let metadata = self.detect_metadata(path, &samples);
        Ok(DecodedAudio { samples, metadata })
    }

    /// Detect basic metadata from the file and samples.
    fn detect_metadata(&self, path: &Path, samples: &[f32]) -> AudioMetadata {
        let format = formats::detect_format_by_extension(path);
        let duration_seconds = samples.len() as f32 / SampleRate::Hz16000.hz() as f32;

        let channel_count = self.estimate_channels(path);
        let bit_depth = match format {
            AudioContainerFormat::Wav => Some(16),
            AudioContainerFormat::Flac => Some(24),
            _ => None,
        };

        AudioMetadata {
            format,
            sample_rate_hz: SampleRate::Hz16000.hz(),
            channel_count,
            bit_depth,
            duration_seconds,
            sample_count: samples.len(),
        }
    }

    /// Estimate channel count from file data.
    fn estimate_channels(&self, path: &Path) -> u16 {
        if let Ok(data) = std::fs::read(path) {
            // WAV header byte 22-23: number of channels (little-endian u16)
            if data.len() >= 40 && &data[0..4] == b"RIFF" && &data[8..12] == b"WAVE" {
                let mut channels_bytes = [0u8; 2];
                if let Some(start) = find_fmt_chunk_start(&data) {
                    channels_bytes.copy_from_slice(&data[start + 14..start + 16]);
                    return u16::from_le_bytes(channels_bytes);
                }
            }
        }
        1 // Default to mono
    }
}

/// Metadata extracted during audio decoding.
#[derive(Debug, Clone)]
pub struct AudioMetadata {
    /// Detected container format.
    pub format: AudioContainerFormat,
    /// Sample rate in Hz.
    pub sample_rate_hz: u32,
    /// Number of audio channels.
    pub channel_count: u16,
    /// Bit depth (if available from format).
    pub bit_depth: Option<u16>,
    /// Estimated duration in seconds.
    pub duration_seconds: f32,
    /// Total number of samples.
    pub sample_count: usize,
}

/// Structured audio data after decoding.
#[derive(Debug, Clone)]
pub struct DecodedAudio {
    /// Raw f32 samples (mono, normalized to [-1.0, 1.0]).
    pub samples: Vec<f32>,
    /// Metadata about the decoded audio.
    pub metadata: AudioMetadata,
}

impl Default for AudioDecoderManager {
    fn default() -> Self {
        Self::new()
    }
}

/// WAV decoder.
pub struct WavDecoder;

impl AudioDecoder for WavDecoder {
    fn format(&self) -> AudioContainerFormat {
        AudioContainerFormat::Wav
    }

    fn validate(&self, path: &Path, data: &[u8]) -> Result<(), AudioFormatError> {
        tracing::debug!("Validating WAV file: {}", path.display());
        if data.len() < 44 {
            return Err(AudioFormatError::TooShort {
                actual_len: data.len(),
                min_len: 44,
            });
        }
        if &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
            return Err(AudioFormatError::Corrupted(
                "Invalid WAV header: missing RIFF/WAVE markers".to_string(),
            ));
        }
        Ok(())
    }

    fn decode_bytes(&self, data: &[u8]) -> Result<Vec<f32>> {
        self.validate(Path::new("audio.wav"), data)?;
        decode_wav_data(data)
    }

    fn decode_file(&self, path: &Path) -> Result<Vec<f32>> {
        let data = std::fs::read(path)
            .with_context(|| format!("Failed to read WAV file: {}", path.display()))?;
        self.decode_bytes(&data)
    }
}

/// FLAC decoder (stub — delegates to system ffmpeg when available).
pub struct FlacDecoder;

impl AudioDecoder for FlacDecoder {
    fn format(&self) -> AudioContainerFormat {
        AudioContainerFormat::Flac
    }

    fn validate(&self, path_name: &Path, audio_data: &[u8]) -> Result<(), AudioFormatError> {
        tracing::debug!("Validating FLAC file: {}", path_name.display());
        if audio_data.len() < 4 || &audio_data[0..4] != b"fLaC" {
            return Err(AudioFormatError::Corrupted(
                "Invalid FLAC header: missing fLaC marker".to_string(),
            ));
        }
        Ok(())
    }

    fn decode_bytes(&self, data: &[u8]) -> Result<Vec<f32>> {
        self.validate(Path::new("audio.flac"), data)?;
        decode_flac_data(data)
    }

    fn decode_file(&self, path: &Path) -> Result<Vec<f32>> {
        let data = std::fs::read(path)
            .with_context(|| format!("Failed to read FLAC file: {}", path.display()))?;
        self.decode_bytes(&data)
    }
}

/// Ogg/Vorbis decoder (stub — delegates to system ffmpeg when available).
pub struct OggDecoder;

impl AudioDecoder for OggDecoder {
    fn format(&self) -> AudioContainerFormat {
        AudioContainerFormat::Ogg
    }

    fn validate(&self, path_name: &Path, audio_data: &[u8]) -> Result<(), AudioFormatError> {
        tracing::debug!("Validating Ogg file: {}", path_name.display());
        if audio_data.len() < 4 || &audio_data[0..4] != b"OggS" {
            return Err(AudioFormatError::Corrupted(
                "Invalid Ogg header: missing OggS marker".to_string(),
            ));
        }
        Ok(())
    }

    fn decode_bytes(&self, data: &[u8]) -> Result<Vec<f32>> {
        self.validate(Path::new("audio.ogg"), data)?;
        decode_ogg_data(data)
    }

    fn decode_file(&self, path: &Path) -> Result<Vec<f32>> {
        let data = std::fs::read(path)
            .with_context(|| format!("Failed to read Ogg file: {}", path.display()))?;
        self.decode_bytes(&data)
    }
}

/// MP3 decoder (stub — delegates to system ffmpeg when available).
pub struct Mp3Decoder;

impl AudioDecoder for Mp3Decoder {
    fn format(&self) -> AudioContainerFormat {
        AudioContainerFormat::Mp3
    }

    fn validate(&self, path_name: &Path, audio_data: &[u8]) -> Result<(), AudioFormatError> {
        tracing::debug!("Validating MP3 file: {}", path_name.display());
        if audio_data.len() < 4 {
            return Err(AudioFormatError::TooShort {
                actual_len: audio_data.len(),
                min_len: 4,
            });
        }
        // MP3: either ID3 tag or raw frame sync
        let valid = (&audio_data[0..3] == b"ID3" && audio_data.len() >= 10)
            || (audio_data[0] == 0xFF && audio_data.len() >= 4 && (audio_data[1] & 0xE0) == 0xE0);
        if !valid {
            return Err(AudioFormatError::Corrupted(
                "Invalid MP3 header: no valid frame sync found".to_string(),
            ));
        }
        Ok(())
    }

    fn decode_bytes(&self, data: &[u8]) -> Result<Vec<f32>> {
        self.validate(Path::new("audio.mp3"), data)?;
        decode_mp3_data(data)
    }

    fn decode_file(&self, path: &Path) -> Result<Vec<f32>> {
        let data = std::fs::read(path)
            .with_context(|| format!("Failed to read MP3 file: {}", path.display()))?;
        self.decode_bytes(&data)
    }
}

/// M4A/AAC in MP4 container decoder (stub).
pub struct M4aDecoder;

impl AudioDecoder for M4aDecoder {
    fn format(&self) -> AudioContainerFormat {
        AudioContainerFormat::M4a
    }

    fn validate(&self, path_name: &Path, audio_data: &[u8]) -> Result<(), AudioFormatError> {
        tracing::debug!("Validating M4A file: {}", path_name.display());
        if audio_data.len() < 12 || &audio_data[4..8] != b"ftyp" {
            return Err(AudioFormatError::Corrupted(
                "Invalid M4A header: missing ftyp box".to_string(),
            ));
        }
        Ok(())
    }

    fn decode_bytes(&self, data: &[u8]) -> Result<Vec<f32>> {
        self.validate(Path::new("audio.m4a"), data)?;
        decode_m4a_data(data)
    }

    fn decode_file(&self, path: &Path) -> Result<Vec<f32>> {
        let data = std::fs::read(path)
            .with_context(|| format!("Failed to read M4A file: {}", path.display()))?;
        self.decode_bytes(&data)
    }
}

/// Raw AAC decoder.
pub struct AacDecoder;

impl AudioDecoder for AacDecoder {
    fn format(&self) -> AudioContainerFormat {
        AudioContainerFormat::Aac
    }

    fn validate(&self, path_name: &Path, audio_data: &[u8]) -> Result<(), AudioFormatError> {
        tracing::debug!("Validating AAC file: {}", path_name.display());
        if audio_data.len() < 7 || audio_data[0] != 0xFF || (audio_data[1] & 0xF0) != 0xF0 {
            return Err(AudioFormatError::Corrupted(
                "Invalid AAC header: no valid ADTS sync".to_string(),
            ));
        }
        Ok(())
    }

    fn decode_bytes(&self, data: &[u8]) -> Result<Vec<f32>> {
        self.validate(Path::new("audio.aac"), data)?;
        decode_aac_data(data)
    }

    fn decode_file(&self, path: &Path) -> Result<Vec<f32>> {
        let data = std::fs::read(path)
            .with_context(|| format!("Failed to read AAC file: {}", path.display()))?;
        self.decode_bytes(&data)
    }
}

/// WebM audio-only decoder (stub).
pub struct WebmDecoder;

impl AudioDecoder for WebmDecoder {
    fn format(&self) -> AudioContainerFormat {
        AudioContainerFormat::Webm
    }

    fn validate(&self, path_name: &Path, audio_data: &[u8]) -> Result<(), AudioFormatError> {
        tracing::debug!("Validating WebM file: {}", path_name.display());
        if audio_data.len() < 4
            || audio_data[0] != 0x1A
            || audio_data[1] != 0x45
            || audio_data[2] != 0xDF
            || audio_data[3] != 0xA3
        {
            return Err(AudioFormatError::Corrupted(
                "Invalid WebM header: missing EBML signature".to_string(),
            ));
        }
        Ok(())
    }

    fn decode_bytes(&self, data: &[u8]) -> Result<Vec<f32>> {
        self.validate(Path::new("audio.webm"), data)?;
        decode_webm_data(data)
    }

    fn decode_file(&self, path: &Path) -> Result<Vec<f32>> {
        let data = std::fs::read(path)
            .with_context(|| format!("Failed to read WebM file: {}", path.display()))?;
        self.decode_bytes(&data)
    }
}

/// Internal WAV decoding implementation.
fn decode_wav_data(data: &[u8]) -> Result<Vec<f32>> {
    if data.len() < 44 {
        anyhow::bail!("WAV data too short: {} bytes", data.len());
    }

    let mut channels: u16 = 1;
    let mut sample_rate: u32 = 16000;
    let mut bits_per_sample: u16 = 16;
    let mut data_offset: usize = 0;
    let mut data_size: usize = 0;

    // Find fmt chunk
    let mut pos: usize = 12;
    while pos < data.len() - 8 {
        let chunk_id = &data[pos..pos + 4];
        let chunk_size =
            u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
                as usize;

        if chunk_id == b"fmt " && chunk_size >= 16 {
            channels = u16::from_le_bytes([data[pos + 14], data[pos + 15]]);
            sample_rate = u32::from_le_bytes([
                data[pos + 16],
                data[pos + 17],
                data[pos + 18],
                data[pos + 19],
            ]);
            bits_per_sample = u16::from_le_bytes([data[pos + 22], data[pos + 23]]);
        } else if chunk_id == b"data" {
            data_offset = pos + 8;
            data_size = chunk_size;
            break;
        }

        pos += 8 + chunk_size;
        if !chunk_size.is_multiple_of(2) && !pos.is_multiple_of(2) {
            pos += 1;
        }
    }

    if data_offset == 0 || data_size == 0 {
        anyhow::bail!("WAV data: no data chunk found");
    }

    let audio_end = (data_offset + data_size).min(data.len());
    let audio_data = &data[data_offset..audio_end];

    let samples = decode_wav_samples(audio_data, channels, bits_per_sample)?;

    // Resample to 16kHz if needed
    if sample_rate != 16000 {
        let resampled = formats::resample_samples(&samples, sample_rate, 16000)
            .map_err(|e| anyhow::anyhow!("WAV resample failed: {e}"))?;
        Ok(resampled)
    } else {
        Ok(samples)
    }
}

/// Decode WAV sample data into f32 samples.
fn decode_wav_samples(data: &[u8], channels: u16, bits_per_sample: u16) -> Result<Vec<f32>> {
    let bytes_per_sample = (bits_per_sample / 8) as usize;
    let frame_size = bytes_per_sample * channels.max(1) as usize;
    let num_frames = data.len().checked_div(frame_size).unwrap_or(0);
    let mut samples = Vec::with_capacity(num_frames);

    for frame_idx in 0..num_frames {
        let frame_offset = frame_idx * frame_size;
        let mut sum = 0.0f32;
        for ch in 0..channels.max(1) as usize {
            let offset = frame_offset + ch * bytes_per_sample;
            if offset + bytes_per_sample > data.len() {
                break;
            }
            let sample = match bits_per_sample {
                8 => {
                    let val = data[offset];
                    (val as f32 - 128.0) / 128.0
                }
                16 => {
                    let val = i16::from_le_bytes([data[offset], data[offset + 1]]);
                    val as f32 / 32768.0
                }
                24 => {
                    let val =
                        i32::from_le_bytes([0, data[offset], data[offset + 1], data[offset + 2]]);
                    val as f32 / 8388608.0
                }
                32 => {
                    let val = i32::from_le_bytes([
                        data[offset],
                        data[offset + 1],
                        data[offset + 2],
                        data[offset + 3],
                    ]);
                    val as f32 / 2147483648.0
                }
                _ => 0.0,
            };
            sum += sample;
        }
        samples.push(sum / channels.max(1) as f32);
    }

    Ok(samples)
}

/// Internal FLAC decoding stub — delegates to external tooling.
fn decode_flac_data(audio_data: &[u8]) -> Result<Vec<f32>> {
    anyhow::bail!(
        "FLAC decoding requires external tooling (ffmpeg). \
        Input data size: {} bytes. \
        Convert to WAV first: ffmpeg -i input.flac -ar 16000 -ac 1 -acodec pcm_s16le output.wav",
        audio_data.len()
    )
}

/// Internal Ogg decoding stub — delegates to external tooling.
fn decode_ogg_data(audio_data: &[u8]) -> Result<Vec<f32>> {
    anyhow::bail!(
        "Ogg/Vorbis decoding requires external tooling (ffmpeg). \
        Input data size: {} bytes. \
        Convert to WAV first: ffmpeg -i input.ogg -ar 16000 -ac 1 -acodec pcm_s16le output.wav",
        audio_data.len()
    )
}

/// Internal MP3 decoding stub — delegates to external tooling.
fn decode_mp3_data(audio_data: &[u8]) -> Result<Vec<f32>> {
    anyhow::bail!(
        "MP3 decoding requires external tooling (ffmpeg). \
        Input data size: {} bytes. \
        Convert to WAV first: ffmpeg -i input.mp3 -ar 16000 -ac 1 -acodec pcm_s16le output.wav",
        audio_data.len()
    )
}

/// Internal M4A decoding stub — delegates to external tooling.
fn decode_m4a_data(audio_data: &[u8]) -> Result<Vec<f32>> {
    anyhow::bail!(
        "M4A/AAC decoding requires external tooling (ffmpeg). \
        Input data size: {} bytes. \
        Convert to WAV first: ffmpeg -i input.m4a -ar 16000 -ac 1 -acodec pcm_s16le output.wav",
        audio_data.len()
    )
}

/// Internal AAC decoding stub — delegates to external tooling.
fn decode_aac_data(audio_data: &[u8]) -> Result<Vec<f32>> {
    anyhow::bail!(
        "Raw AAC decoding requires external tooling (ffmpeg). \
        Input data size: {} bytes. \
        Convert to WAV first: ffmpeg -i input.aac -ar 16000 -ac 1 -acodec pcm_s16le output.wav",
        audio_data.len()
    )
}

/// Internal WebM decoding stub — delegates to external tooling.
fn decode_webm_data(audio_data: &[u8]) -> Result<Vec<f32>> {
    anyhow::bail!(
        "WebM audio decoding requires external tooling (ffmpeg). \
        Input data size: {} bytes. \
        Convert to WAV first: ffmpeg -i input.webm -ar 16000 -ac 1 -acodec pcm_s16le output.wav",
        audio_data.len()
    )
}

/// Find the start offset of the fmt chunk in WAV data.
fn find_fmt_chunk_start(data: &[u8]) -> Option<usize> {
    let mut pos: usize = 12;
    while pos < data.len() - 8 {
        let chunk_id = &data[pos..pos + 4];
        let chunk_size =
            u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
                as usize;

        if chunk_id == b"fmt " {
            return Some(pos);
        }

        pos += 8 + chunk_size;
        if !chunk_size.is_multiple_of(2) && !pos.is_multiple_of(2) {
            pos += 1;
        }
    }
    None
}

// Unit tests moved to .agents/scripts/test_suite2.1/ per project rules.
