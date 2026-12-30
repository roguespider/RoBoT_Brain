//! Image loading and format detection for the vision engine.

use serde::{Deserialize, Serialize};

/// Image format detected by magic bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Bmp,
    Gif,
    WebP,
    Other(String),
}

/// Raw image buffer.
#[derive(Debug, Clone)]
pub struct ImageBuffer {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Number of color channels.
    pub channels: u8,
    /// Raw pixel data (RGBA).
    pub data: Vec<u8>,
    /// Detected format.
    pub format: ImageFormat,
}

/// Detect image format from magic bytes.
pub fn detect_format(data: &[u8]) -> ImageFormat {
    if data.len() >= 8 {
        if data[0..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] {
            return ImageFormat::Png;
        }
        if data[0..2] == [0xFF, 0xD8] {
            return ImageFormat::Jpeg;
        }
        if data[0..2] == [0x42, 0x4D] {
            return ImageFormat::Bmp;
        }
        if data[0..4] == [0x47, 0x49, 0x46, 0x38] {
            return ImageFormat::Gif;
        }
        if data[0..4] == [0x52, 0x49, 0x46, 0x46] && &data[8..12] == b"WEBP" {
            return ImageFormat::WebP;
        }
    }
    if data.len() >= 4 {
        if data[0..4] == [0x89, 0x50, 0x4E, 0x47] {
            return ImageFormat::Png;
        }
        if data[0..2] == [0xFF, 0xD8] {
            return ImageFormat::Jpeg;
        }
    }
    ImageFormat::Other("unknown".to_string())
}

/// Load image data from raw bytes.
pub fn load_image(data: &[u8]) -> ImageBuffer {
    let format = detect_format(data);
    ImageBuffer {
        width: 0,
        height: 0,
        channels: 4,
        data: data.to_vec(),
        format,
    }
}

/// Load image from file path.
pub fn load_image_from_path(path: &std::path::Path) -> Option<ImageBuffer> {
    let data = std::fs::read(path).ok()?;
    Some(load_image(&data))
}
