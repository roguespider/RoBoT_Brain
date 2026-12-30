//! Image preprocessing for the vision engine.

use crate::vision::image_loader::ImageBuffer;
use anyhow::Result;

/// Resize options for image preprocessing.
#[derive(Debug, Clone)]
pub struct ImageResizeOptions {
    pub target_width: u32,
    pub target_height: u32,
    pub maintain_aspect: bool,
}

/// Preprocessed image data.
#[derive(Debug, Clone)]
pub struct PreprocessedImage {
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub data: Vec<f32>,
    pub normalized: bool,
}

/// Image preprocessor.
pub struct ImagePreprocessor {
    resize_options: Option<ImageResizeOptions>,
    normalize: bool,
    grayscale: bool,
}

impl ImagePreprocessor {
    /// Create a new image preprocessor.
    pub fn new() -> Self {
        Self {
            resize_options: None,
            normalize: true,
            grayscale: false,
        }
    }

    /// Set resize options.
    pub fn with_resize(mut self, options: ImageResizeOptions) -> Self {
        self.resize_options = Some(options);
        self
    }

    /// Set normalization flag.
    pub fn with_normalization(mut self, enabled: bool) -> Self {
        self.normalize = enabled;
        self
    }

    /// Set grayscale flag.
    pub fn with_grayscale(mut self, enabled: bool) -> Self {
        self.grayscale = enabled;
        self
    }

    /// Process an image buffer.
    pub fn process(&self, image: &ImageBuffer) -> Result<PreprocessedImage> {
        let processed_data = if self.grayscale {
            Self::to_grayscale(&image.data)
        } else {
            Self::raw_to_f32(&image.data)
        };
        let final_data = if self.normalize {
            Self::normalize_bytes(&processed_data)
        } else {
            processed_data
        };
        Ok(PreprocessedImage {
            width: image.width,
            height: image.height,
            channels: if self.grayscale { 1 } else { image.channels },
            data: final_data,
            normalized: self.normalize,
        })
    }

    fn to_grayscale(data: &[u8]) -> Vec<f32> {
        let mut result = Vec::new();
        let chunks = data.chunks(4);
        for chunk in chunks.take(data.len().div_ceil(4)) {
            if chunk.len() >= 3 {
                let r = chunk[0] as f32;
                let g = chunk[1] as f32;
                let b = chunk[2] as f32;
                let gray = 0.299 * r + 0.587 * g + 0.114 * b;
                result.push(gray / 255.0);
            }
        }
        result
    }

    fn normalize_bytes(data: &[f32]) -> Vec<f32> {
        data.to_vec()
    }

    fn raw_to_f32(data: &[u8]) -> Vec<f32> {
        data.iter().map(|b| *b as f32 / 255.0).collect()
    }
}

impl Default for ImagePreprocessor {
    fn default() -> Self {
        Self::new()
    }
}
