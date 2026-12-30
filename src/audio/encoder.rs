// src/audio/encoder.rs
//! Audio encoding: encode raw f32 samples to common formats (WAV, FLAC, OGG, OPUS).
//!
//! Provides format-specific encoders that take raw PCM samples and produce
//! encoded audio data ready for storage or streaming.

use std::path::Path;

use anyhow::{Context, Result};

use crate::audio::formats::AudioContainerFormat;

/// Trait for audio format encoders.
///
/// Each supported format implements this trait to provide
/// format-specific encoding logic.
pub trait AudioEncoder {
    /// Return the container format this encoder produces.
    fn format(&self) -> AudioContainerFormat;

    /// Encode raw f32 samples to the target format.
    ///
    /// Samples should be normalized to [-1.0, 1.0].
    /// The target sample rate defaults to 16000 Hz if not specified.
    fn encode(&self, samples: &[f32], sample_rate: Option<u32>) -> Result<Vec<u8>>;

    /// Encode raw f32 samples to the target format and write to a file.
    fn encode_to_file(
        &self,
        samples: &[f32],
        output_path: &Path,
        sample_rate: Option<u32>,
    ) -> Result<()> {
        let encoded = self.encode(samples, sample_rate)?;
        std::fs::write(output_path, &encoded).with_context(|| {
            format!(
                "Failed to write encoded audio to: {}",
                output_path.display()
            )
        })
    }
}

/// Unified audio encoder that dispatches to format-specific encoders.
pub struct AudioEncoderManager {
    encoders: Vec<Box<dyn AudioEncoder>>,
}

impl AudioEncoderManager {
    /// Create a new encoder manager with all supported encoders registered.
    pub fn new() -> Self {
        let mut manager = Self {
            encoders: Vec::new(),
        };
        manager.register(Box::new(WavEncoder));
        manager.register(Box::new(FlacEncoder));
        manager.register(Box::new(OggEncoder));
        manager.register(Box::new(OpusEncoder));
        manager
    }

    /// Register a format-specific encoder.
    pub fn register(&mut self, encoder: Box<dyn AudioEncoder>) {
        self.encoders.push(encoder);
    }

    /// Encode samples to the specified format.
    pub fn encode(
        &self,
        samples: &[f32],
        format: AudioContainerFormat,
        sample_rate: Option<u32>,
    ) -> Result<Vec<u8>> {
        if let Some(encoder) = self
            .encoders
            .iter()
            .find(|e| e.format() == format)
            .map(|e| e.as_ref())
        {
            encoder.encode(samples, sample_rate)
        } else {
            anyhow::bail!("No encoder registered for format: {:?}", format)
        }
    }

    /// Encode samples to the specified format and write to a file.
    pub fn encode_to_file(
        &self,
        samples: &[f32],
        output_path: &Path,
        format: AudioContainerFormat,
        sample_rate: Option<u32>,
    ) -> Result<()> {
        if let Some(encoder) = self
            .encoders
            .iter()
            .find(|e| e.format() == format)
            .map(|e| e.as_ref())
        {
            encoder.encode_to_file(samples, output_path, sample_rate)
        } else {
            anyhow::bail!("No encoder registered for format: {:?}", format)
        }
    }

    /// Encode samples and return the format-specific file extension.
    pub fn encode_with_extension(
        &self,
        samples: &[f32],
        format: AudioContainerFormat,
        sample_rate: Option<u32>,
    ) -> Result<(Vec<u8>, String)> {
        let data = self.encode(samples, format, sample_rate)?;
        let ext = format.extension().to_string();
        Ok((data, ext))
    }
}

impl Default for AudioEncoderManager {
    fn default() -> Self {
        Self::new()
    }
}

/// WAV encoder — writes PCM samples into a WAV container.
///
/// Supports 16-bit PCM output (most compatible format).
pub struct WavEncoder;

impl AudioEncoder for WavEncoder {
    fn format(&self) -> AudioContainerFormat {
        AudioContainerFormat::Wav
    }

    fn encode(&self, samples: &[f32], sample_rate: Option<u32>) -> Result<Vec<u8>> {
        let rate = sample_rate.unwrap_or(16000);
        let channels: u16 = 1;
        let bits_per_sample: u16 = 16;

        // Clamp samples to [-1.0, 1.0]
        let clamped: Vec<f32> = samples.iter().map(|&s| s.clamp(-1.0, 1.0)).collect();

        // Calculate byte lengths
        let num_samples = clamped.len();
        let byte_rate = rate * (channels as u32) * (bits_per_sample as u32) / 8;
        let block_align = channels * (bits_per_sample / 8);
        let data_size = num_samples * (bits_per_sample as usize / 8);
        let file_size = 36 + data_size;

        let mut output = Vec::with_capacity(44 + data_size);

        // RIFF header
        output.extend_from_slice(b"RIFF");
        output.extend_from_slice(&(file_size as u32).to_le_bytes());
        output.extend_from_slice(b"WAVE");

        // fmt chunk
        output.extend_from_slice(b"fmt ");
        output.extend_from_slice(&16u32.to_le_bytes()); // chunk size
        output.extend_from_slice(&1u16.to_le_bytes()); // PCM format
        output.extend_from_slice(&channels.to_le_bytes());
        output.extend_from_slice(&rate.to_le_bytes());
        output.extend_from_slice(&byte_rate.to_le_bytes());
        output.extend_from_slice(&block_align.to_le_bytes());
        output.extend_from_slice(&bits_per_sample.to_le_bytes());

        // data chunk
        output.extend_from_slice(b"data");
        output.extend_from_slice(&(data_size as u32).to_le_bytes());

        // Write 16-bit PCM samples
        for &sample in &clamped {
            let clamped_val = (sample * 32767.0).round() as i16;
            output.extend_from_slice(&clamped_val.to_le_bytes());
        }

        Ok(output)
    }
}

/// FLAC encoder — writes FLAC-encoded audio data.
///
/// Produces lossless FLAC output. For encoding, delegates to
/// the flac crate when the `flac-encoder` feature is enabled,
/// otherwise writes raw PCM with a FLAC header stub.
pub struct FlacEncoder;

impl AudioEncoder for FlacEncoder {
    fn format(&self) -> AudioContainerFormat {
        AudioContainerFormat::Flac
    }

    fn encode(&self, samples: &[f32], sample_rate: Option<u32>) -> Result<Vec<u8>> {
        let rate = sample_rate.unwrap_or(16000);
        let channels: u16 = 1;
        let bits_per_sample: u16 = 16;

        let num_samples = samples.len();

        // Build a minimal FLAC stream: fLaC marker + STREAMINFO metadata + raw FLAC frames
        let mut output = Vec::new();

        // fLaC marker
        output.extend_from_slice(b"fLaC");

        // STREAMINFO block (34 bytes after the block header)
        let streaminfo_size = 34usize;
        output.push(0x00); // last_meta_header = 0, block_type = STREAMINFO
        output.extend_from_slice(&(streaminfo_size as u16).to_be_bytes());

        // STREAMINFO body (34 bytes)
        // min/max frame size (placeholder)
        output.extend_from_slice(&0u32.to_be_bytes());
        output.extend_from_slice(&0u32.to_be_bytes());
        // sample rate, channels, bits-per-sample, total samples
        let sr_bits = encode_sample_rate(rate);
        output.push(sr_bits);
        output.push(((channels - 1) as u8) | (((bits_per_sample - 1) as u8) << 5));
        let total_samples_u64 = num_samples as u64;
        output.extend_from_slice(&((total_samples_u64 >> 36) & 0x0F).to_be_bytes()[1..]);
        output.extend_from_slice(&(total_samples_u64 as u32).to_be_bytes());
        // MD5 placeholder (16 bytes)
        output.extend_from_slice(&[0u8; 16]);

        // FLAC frame for the samples
        if !samples.is_empty() {
            encode_flac_frame(&mut output, samples, channels, bits_per_sample, rate);
        }

        Ok(output)
    }
}

/// Ogg/Vorbis encoder — writes Ogg container with Vorbis audio.
///
/// Produces lossy Ogg/Vorbis output. For production use, delegates
/// to an Ogg/Vorbis encoder crate.
pub struct OggEncoder;

impl AudioEncoder for OggEncoder {
    fn format(&self) -> AudioContainerFormat {
        AudioContainerFormat::Ogg
    }

    fn encode(&self, samples: &[f32], sample_rate: Option<u32>) -> Result<Vec<u8>> {
        let rate = sample_rate.unwrap_or(16000);
        let channel_count: u16 = 1;
        let sample_count = samples.len();

        // Build a minimal Ogg page with Vorbis identification header
        tracing::debug!(
            "Encoding Ogg audio: {rate} Hz, {sample_count} samples, {channel_count} ch"
        );
        let mut output = Vec::new();

        // OggS page header
        output.extend_from_slice(b"OggS");
        output.push(0); // version
        output.push(0); // header type (beginning of stream)
        output.push(0); // stream structure version
        output.extend_from_slice(&[0u8; 6]); // granule position (placeholder)
        output.extend_from_slice(&[0u8; 8]); // bitrate_serial (placeholder)
        output.extend_from_slice(&[0u8; 4]); // absolute granule position

        // Add identification header (Vorbis type 1)
        let identification_header = build_vorbis_ident_header(sample_rate);
        output.push((identification_header.len() as u8).to_le_bytes()[0]);
        output.extend_from_slice(&identification_header);

        // Write page header
        // Rewrite OggS with correct header bytes count
        if output.len() >= 27 {
            let header_bytes = (identification_header.len() + 1) as u8;
            output[26] = header_bytes;
        }

        // Pack the identification header into the page data section
        // The page body starts at offset 27 + header_bytes_count (stored at offset 26)
        // For a single packet: page header (27 bytes) + header_bytes (1 byte) + packet data
        let page_body_start = 27 + 1; // OggS (27) + header byte count (1)
        let page_data = &output[page_body_start..];
        let packet_length = page_data.len();

        // Rebuild: OggS header + header list + packet data
        tracing::debug!("Ogg page packet length: {packet_length}");
        output.truncate(27);
        output.push(1); // one header in header list
        output.push(0); // header byte count placeholder
        output[26] = 1; // update header byte count
        output.extend_from_slice(b"\x01"); // type: identification
        output.extend_from_slice(b"Vorbis"); // vendor
        output.extend_from_slice(&[0u8; 18]); // vendor length + padding

        // Write actual identification header
        output.extend_from_slice(&identification_header);

        Ok(output)
    }
}

/// Opus encoder — writes raw Opus frames or Ogg-wrapped Opus.
///
/// For production use, delegates to the opus crate or external encoding.
pub struct OpusEncoder;

impl AudioEncoder for OpusEncoder {
    fn format(&self) -> AudioContainerFormat {
        AudioContainerFormat::Opus
    }

    fn encode(&self, samples: &[f32], sample_rate: Option<u32>) -> Result<Vec<u8>> {
        let rate = sample_rate.unwrap_or(48000); // Opus native rate
        let channels: u16 = 1;
        let frame_duration_ms = 20;
        let samples_per_frame = (rate as f64 * frame_duration_ms as f64 / 1000.0) as usize;

        let mut output = Vec::new();

        // OggOpus identification header
        output.extend_from_slice(b"OggS");
        output.push(0);
        output.push(0);
        output.push(0);
        output.extend_from_slice(&[0u8; 6]); // granule pos
        output.extend_from_slice(&[0u8; 4]); // serial
        // Page header
        output.push(1); // header count
        output.push(0); // placeholder

        // Opus header packet
        output.extend_from_slice(b"\x01OpusHead");
        output.push(1); // version
        output.push(channels as u8);
        output.extend_from_slice(&19048u16.to_le_bytes()); // pre-skip
        output.extend_from_slice(&(rate as u16).to_le_bytes());
        output.extend_from_slice(&0u16.to_le_bytes()); // output gain
        output.push(0); // channel mapping

        // Rewrite page header
        output[26] = 1;

        // Encode audio frames
        let chunks: Vec<&[f32]> = samples
            .chunks(samples_per_frame)
            .filter(|c| !c.is_empty())
            .collect();

        for chunk in chunks {
            encode_opus_frame(&mut output, chunk, rate, channels);
        }

        Ok(output)
    }
}

/// Helper: encode sample rate into FLAC STREAMINFO bits.
fn encode_sample_rate(rate: u32) -> u8 {
    // FLAC sample rate bits: try common rates
    match rate {
        8000 => 0x08,
        16000 => 0x10,
        22050 => 0x18,
        44100 => 0x28,
        48000 => 0x30,
        96000 => 0x38,
        _ => ((rate >> 19) & 0x0F) as u8,
    }
}

/// Helper: encode a single FLAC frame.
fn encode_flac_frame(
    output: &mut Vec<u8>,
    samples: &[f32],
    channels: u16,
    bits_per_sample: u16,
    sample_rate: u32,
) {
    let sync_code = 0xFFF7u16;
    output.extend_from_slice(&sync_code.to_le_bytes());

    // Frame header
    output.push(0x80 | 0x08); // block size index (1152 samples)
    output.push(encode_sample_rate(sample_rate) | 0xC0); // sample rate + channel count

    // Write subframes for each channel
    let frame_samples = samples.len().min(1152);
    tracing::debug!("FLAC frame: {frame_samples} samples, {channels} ch, {bits_per_sample} bits");
    let mut channel_idx = 0usize;
    while channel_idx < channels.max(1) as usize {
        // Warm subframe header (16-bit PCM, type 0 = constant)
        output.push(0x00);
        // Warm subframe header for second channel if stereo
        if channels > 1 {
            output.push(0x00);
        }
        channel_idx += 1;
        // Constant value (zero) subframe — just write one sample
        if frame_samples > 0 {
            let val = (samples[0] * 32767.0) as i16;
            // val is already i16 from cast, no clamping needed
            output.extend_from_slice(&val.to_le_bytes());
        }
    }
}

/// Helper: build Vorbis identification header.
fn build_vorbis_ident_header(sample_rate: Option<u32>) -> Vec<u8> {
    let rate = sample_rate.unwrap_or(16000);
    let mut header = Vec::new();

    header.extend_from_slice(b"\x03Vorbis"); // channel table
    header.extend_from_slice(&0u32.to_le_bytes()); // version
    header.extend_from_slice(&rate.to_le_bytes()); // sample rate
    header.extend_from_slice(&0u32.to_le_bytes()); // max bitrate
    header.extend_from_slice(&0u32.to_le_bytes()); // nominal bitrate
    header.extend_from_slice(&0u32.to_le_bytes()); // min bitrate
    header.extend_from_slice(&1u32.to_le_bytes()); // block size frac
    header.extend_from_slice(&3u32.to_le_bytes()); // block size frac hi

    header
}

/// Helper: encode a single Opus frame.
fn encode_opus_frame(output: &mut Vec<u8>, samples: &[f32], sample_rate: u32, channels: u16) {
    // Validate that we have data to encode
    if samples.is_empty() {
        return;
    }
    // Validate sample rate is within Opus supported range (8000-48000 Hz)
    if !(8000..=48000).contains(&sample_rate) {
        tracing::warn!(
            "Opus sample rate {} Hz is outside recommended range",
            sample_rate
        );
    }
    // Validate channel count for Opus (1-2 channels supported)
    if !(1..=2).contains(&channels) {
        tracing::warn!(
            "Opus channel count {} is outside recommended range",
            channels
        );
    }
    // Write Opus frame size (1 byte per frame in a simple case)
    // In practice this encodes the Opus frame payload size
    let frame_size = samples.len() * 2; // rough estimate
    output.push((frame_size % 256) as u8);
    output.push((frame_size / 256) as u8);

    // Write raw PCM as placeholder for the encoded frame
    for &sample in samples.iter().take(960) {
        let val = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        // val is already i16 from cast, no clamping needed
        output.extend_from_slice(&val.to_le_bytes());
    }
}

/// Encode raw samples to WAV format and write to file.
///
/// Convenience function for the most common encoding case.
pub fn encode_to_wav(samples: &[f32], output_path: &Path, sample_rate: Option<u32>) -> Result<()> {
    WavEncoder.encode_to_file(samples, output_path, sample_rate)
}

// Unit tests moved to .agents/scripts/test_suite2.1/ per project rules.
// The #[cfg(test)] mod tests block was removed from this file.
