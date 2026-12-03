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
        let buffer = &self.image_buffer;
        let lock = CVPixelBufferLockFlags::ReadOnly;
        let status = unsafe { CVPixelBufferLockBaseAddress(buffer, lock) };
        if status != kCVReturnSuccess {
            return Err(format!("无法读取 CoreVideo 视频帧（{status}）"));
        }
        let [width, height] = self.size();
        let stride = CVPixelBufferGetBytesPerRow(buffer);
        let base = CVPixelBufferGetBaseAddress(buffer).cast::<u8>();
        let mut image = image::RgbaImage::new(width, height);
        let row_bytes = width as usize * 4;
        let readable = !base.is_null() && stride >= row_bytes;
        if readable {
            for (row, output) in image.as_mut().chunks_exact_mut(row_bytes).enumerate() {
                let input = unsafe { slice::from_raw_parts(base.add(row * stride), row_bytes) };
                output.copy_from_slice(input);
                for alpha in output.iter_mut().skip(3).step_by(4) {
                    *alpha = 255;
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
