#[cfg(target_os = "linux")]
pub mod linux;

use image::RgbaImage;
#[cfg(target_os = "linux")]
use std::sync::Arc;
use std::sync::OnceLock;

#[derive(Clone)]
pub enum Target {
    #[cfg(target_os = "linux")]
    DmaBuf(linux::Target),
}

#[derive(Clone)]
pub enum SharedFrame {
    #[cfg(target_os = "linux")]
    DmaBuf(Arc<linux::Frame>),
}

impl SharedFrame {
    pub fn reject_import(&self, _reason: impl FnOnce() -> String) {
        match *self {
            #[cfg(target_os = "linux")]
            Self::DmaBuf(ref frame) => frame.reject_import(_reason),
        }
    }

    pub fn size(&self) -> [u32; 2] {
        match *self {
            #[cfg(target_os = "linux")]
            Self::DmaBuf(ref frame) => [frame.buffer.width, frame.buffer.height],
        }
    }
}

#[derive(Default)]
pub struct ImportFeedback(OnceLock<String>);

impl ImportFeedback {
    pub fn failure(&self) -> Option<&str> {
        self.0.get().map(String::as_str)
    }

    pub fn reject(&self, reason: impl FnOnce() -> String) {
        self.0.get_or_init(reason);
    }
}

pub struct BgraImage(RgbaImage);

impl BgraImage {
    pub fn from_bgra(image: RgbaImage) -> Self {
        Self(image)
    }

    pub fn into_bgra(self) -> RgbaImage {
        self.0
    }

    pub fn into_rgba(mut self) -> RgbaImage {
        for pixel in self.0.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        self.0
    }
}
