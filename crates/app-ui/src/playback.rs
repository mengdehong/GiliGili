use std::sync::Arc;

use gpui_kit::RenderImage;
use media_core::playback::Frame;
use smallvec::smallvec;

pub(crate) fn render_frame(frame: Frame) -> Arc<RenderImage> {
    Arc::new(match frame {
        Frame::Pixels(image) => RenderImage::new(smallvec![image::Frame::new(image)]),
        #[cfg(target_os = "linux")]
        Frame::Shared(frame) => RenderImage::from_video_frame(frame),
    })
}
