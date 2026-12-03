use std::sync::Arc;

use gpui_kit::{Context, ObjectFit, RenderImage, Window, div, img, prelude::*};
use media_core::playback::{BgraImage, Frame, Player, SharedFrame};
use smallvec::smallvec;

#[derive(Clone)]
pub(crate) struct RenderedFrame {
    pub(crate) image: Arc<RenderImage>,
    shared: Option<SharedFrame>,
}

impl RenderedFrame {
    fn new(frame: Frame) -> Self {
        let (image, shared) = match frame {
            Frame::Pixels(pixels) => (
                RenderImage::new(smallvec![image::Frame::new(pixels.into_bgra())]),
                None,
            ),
            Frame::Shared(frame) => (RenderImage::from_video_frame(frame.clone()), Some(frame)),
        };
        Self {
            image: Arc::new(image),
            shared,
        }
    }

    pub(crate) fn capture(
        &self,
        player: Option<&dyn Player>,
    ) -> impl Future<Output = Result<BgraImage, String>> + Send + use<> {
        let capture = self
            .shared
            .as_ref()
            .map(|frame| Ok::<_, &str>(player.ok_or("播放器已关闭。")?.capture(frame.clone())));
        let image = self.image.clone();
        async move {
            if let Some(capture) = capture {
                return capture?.await;
            }
            let size = image.size(0);
            let bytes = image.as_bytes(0).ok_or("截图中没有画面。")?;
            image::RgbaImage::from_raw(size.width.into(), size.height.into(), bytes.to_vec())
                .map(BgraImage::from_bgra)
                .ok_or_else(|| "截图尺寸无效。".into())
        }
    }
}

#[derive(Default)]
pub(crate) struct VideoFrame {
    pub(crate) current: Option<RenderedFrame>,
    contained: bool,
}

impl VideoFrame {
    pub(crate) fn contained() -> Self {
        Self {
            contained: true,
            ..Self::default()
        }
    }

    pub(crate) fn replace(
        &mut self,
        frame: Option<Frame>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(old) = std::mem::replace(&mut self.current, frame.map(RenderedFrame::new)) {
            cx.drop_image(old.image, Some(window));
        }
        cx.notify();
    }
}

impl Render for VideoFrame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .children(self.current.as_ref().map(|frame| {
                let fit = if self.contained {
                    ObjectFit::Contain
                } else {
                    ObjectFit::Fill
                };
                img(frame.image.clone()).size_full().object_fit(fit)
            }))
    }
}
