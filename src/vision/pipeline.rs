//! Vision pipeline for orchestrating image processing.

use crate::vision::image_loader::{load_image, load_image_from_path};
use crate::vision::preprocessing::{ImagePreprocessor, PreprocessedImage};
use anyhow::Result;
use std::path::Path;

/// Pipeline result.
pub struct PipelineResult {
    pub width: u32,
    pub height: u32,
    pub processed: PreprocessedImage,
    pub metadata: Vec<String>,
}

/// Vision pipeline orchestrator.
pub struct VisionPipeline {
    preprocessor: ImagePreprocessor,
}

impl VisionPipeline {
    /// Create a new vision pipeline.
    pub fn new() -> Self {
        Self {
            preprocessor: ImagePreprocessor::new(),
        }
    }

    /// Run pipeline on an image file.
    pub fn run(&self, path: &Path) -> Result<PipelineResult> {
        let image = load_image_from_path(path)
            .ok_or_else(|| anyhow::anyhow!("Failed to load image from path"))?;
        let processed = self.preprocessor.process(&image)?;
        let metadata = vec![
            format!("width={}", image.width),
            format!("height={}", image.height),
        ];
        Ok(PipelineResult {
            width: image.width,
            height: image.height,
            processed,
            metadata,
        })
    }

    /// Run pipeline on raw bytes.
    pub fn run_from_bytes(&self, data: &[u8]) -> Result<PipelineResult> {
        let image = load_image(data);
        let processed = self.preprocessor.process(&image)?;
        let metadata = vec![
            format!("width={}", image.width),
            format!("height={}", image.height),
        ];
        Ok(PipelineResult {
            width: image.width,
            height: image.height,
            processed,
            metadata,
        })
    }
}

impl Default for VisionPipeline {
    fn default() -> Self {
        Self::new()
    }
}
