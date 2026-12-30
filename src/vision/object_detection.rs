//! Object detection for the vision engine.

use crate::vision::preprocessing::PreprocessedImage;
use anyhow::Result;

/// Bounding box for detected objects.
#[derive(Debug, Clone)]
pub struct BoundingBox {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Detected object.
#[derive(Debug, Clone)]
pub struct DetectedObject {
    pub id: String,
    pub label: String,
    pub confidence: f32,
    pub bbox: BoundingBox,
}

/// Object detector.
pub struct ObjectDetector;

impl ObjectDetector {
    /// Create a new object detector.
    pub fn new() -> Self {
        Self
    }

    /// Detect objects in a preprocessed image.
    pub fn detect(&self, image: &PreprocessedImage) -> Result<Vec<DetectedObject>> {
        tracing::debug!("detect: checking {}x{}", image.width, image.height);
        Ok(Vec::new())
    }

    pub fn detect_from_bytes(&self, data: &[u8]) -> Result<Vec<DetectedObject>> {
        tracing::debug!("detect_from_bytes: {} bytes", data.len());
        Ok(Vec::new())
    }
}

impl Default for ObjectDetector {
    fn default() -> Self {
        Self::new()
    }
}
