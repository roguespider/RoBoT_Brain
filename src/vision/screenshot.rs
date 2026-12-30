//! Screenshot capture for the vision engine.

use crate::vision::image_loader::ImageBuffer;
use anyhow::Result;

/// Capture mode for screenshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureMode {
    FullScreen,
    Window,
    Region {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
}

/// Captured screenshot.
#[derive(Debug, Clone)]
pub struct Screenshot {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub mode: CaptureMode,
}

/// Capture a screenshot.
pub fn capture_screen(mode: CaptureMode) -> Result<Screenshot> {
    let (width, height) = match mode {
        CaptureMode::FullScreen => (1920, 1080),
        CaptureMode::Window => (800, 600),
        CaptureMode::Region { width, height, .. } => (width, height),
    };
    let pixels = vec![0u8; (width * height * 4) as usize];
    Ok(Screenshot {
        pixels,
        width,
        height,
        mode,
    })
}

/// Capture screen to ImageBuffer.
pub fn capture_to_image_buffer(mode: CaptureMode) -> Result<ImageBuffer> {
    let screenshot = capture_screen(mode)?;
    Ok(ImageBuffer {
        width: screenshot.width,
        height: screenshot.height,
        channels: 4,
        data: screenshot.pixels,
        format: crate::vision::image_loader::ImageFormat::Other("screenshot".to_string()),
    })
}
