use std::{slice, sync::Arc};

use objc2_core_foundation::CFRetained;
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVReturnSuccess,
};

use crate::{BgraImage, ImportFeedback};

#[derive(Debug)]
pub struct Frame {
    image_buffer: CFRetained<CVPixelBuffer>,
    feedback: Arc<ImportFeedback>,
}

unsafe impl Send for Frame {}
unsafe impl Sync for Frame {}

impl Frame {
    pub fn new(image_buffer: CFRetained<CVPixelBuffer>, feedback: Arc<ImportFeedback>) -> Self {
        Self {
            image_buffer,
            feedback,
        }
    }

    pub fn image_buffer(&self) -> &CFRetained<CVPixelBuffer> {
        &self.image_buffer
    }

    pub fn size(&self) -> [u32; 2] {
        [
            CVPixelBufferGetWidth(&self.image_buffer) as u32,
            CVPixelBufferGetHeight(&self.image_buffer) as u32,
        ]
    }

    pub fn reject_import(&self, reason: impl FnOnce() -> String) {
        self.feedback.reject(reason);
    }

    pub fn capture(&self) -> Result<BgraImage, String> {
        self.capture_within(self.size())
    }

    pub fn capture_within(&self, [max_width, max_height]: [u32; 2]) -> Result<BgraImage, String> {
        let [width, height] = self.size();
        if width == 0 || height == 0 || max_width == 0 || max_height == 0 {
            return Err("视频帧尺寸无效".into());
        }
        let ratio = (f64::from(max_width) / f64::from(width))
            .min(f64::from(max_height) / f64::from(height))
            .min(1.);
        let output_width = ((f64::from(width) * ratio).round() as u32).max(1);
        let output_height = ((f64::from(height) * ratio).round() as u32).max(1);
        let buffer = &self.image_buffer;
        let lock = CVPixelBufferLockFlags::ReadOnly;
        let status = unsafe { CVPixelBufferLockBaseAddress(buffer, lock) };
        if status != kCVReturnSuccess {
            return Err(format!("无法读取 CoreVideo 视频帧（{status}）"));
        }
        let stride = CVPixelBufferGetBytesPerRow(buffer);
        let base = CVPixelBufferGetBaseAddress(buffer).cast::<u8>();
        let mut image = image::RgbaImage::new(output_width, output_height);
        let row_bytes = width as usize * 4;
        let readable = !base.is_null() && stride >= row_bytes;
        if readable {
            let output_row_bytes = output_width as usize * 4;
            for (row, output) in image
                .as_mut()
                .chunks_exact_mut(output_row_bytes)
                .enumerate()
            {
                let source_y = row * height as usize / output_height as usize;
                let input =
                    unsafe { slice::from_raw_parts(base.add(source_y * stride), row_bytes) };
                if output_width == width {
                    output.copy_from_slice(input);
                    for alpha in output.iter_mut().skip(3).step_by(4) {
                        *alpha = 255;
                    }
                } else {
                    for (column, pixel) in output.chunks_exact_mut(4).enumerate() {
                        let offset = column * width as usize / output_width as usize * 4;
                        pixel.copy_from_slice(&[
                            input[offset],
                            input[offset + 1],
                            input[offset + 2],
                            255,
                        ]);
                    }
                }
            }
        }
        let status = unsafe { CVPixelBufferUnlockBaseAddress(buffer, lock) };
        if !readable || status != kCVReturnSuccess {
            return Err(format!("无法读取 CoreVideo 视频帧（{status}）"));
        }
        Ok(BgraImage::from_bgra(image))
    }
}
