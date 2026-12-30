//! OCR (Optical Character Recognition) for the vision engine.

use crate::vision::preprocessing::PreprocessedImage;
use anyhow::Result;

/// Detected text region.
#[derive(Debug, Clone)]
pub struct TextRegion {
    pub text: String,
    pub confidence: f32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// OCR result.
#[derive(Debug, Clone)]
pub struct OcrResult {
    pub regions: Vec<TextRegion>,
    pub full_text: String,
}

/// OCR engine.
pub struct OcrEngine;

impl OcrEngine {
    /// Create a new OCR engine.
    pub fn new() -> Self {
        Self
    }

    /// Extract text from a preprocessed image.
    pub fn extract_text(&self, image: &PreprocessedImage) -> Result<OcrResult> {
        tracing::debug!("extract_text: {}x{}", image.width, image.height);
        Ok(OcrResult {
            regions: Vec::new(),
            full_text: String::new(),
        })
    }

    pub fn extract_text_from_bytes(&self, data: &[u8]) -> Result<OcrResult> {
        tracing::debug!("extract_text_from_bytes: {} bytes", data.len());
        Ok(OcrResult {
            regions: Vec::new(),
            full_text: String::new(),
        })
    }
}

impl Default for OcrEngine {
    fn default() -> Self {
        Self::new()
    }
}
