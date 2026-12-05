use std::sync::Arc;

use gpui_kit::{
    AsyncWindowContext, Context, Div, Entity, ObjectFit, Pixels, RenderImage, Size, WeakEntity,
    Window, div, img, prelude::*, px, size,
};
use media_core::playback::{BgraImage, Frame, PictureFit, Player, SharedFrame};
use smallvec::smallvec;

pub(crate) fn update_in_owner_window<T: 'static, R>(
    view: &WeakEntity<T>,
    cx: &mut AsyncWindowContext,
    update: impl FnOnce(&mut T, &mut Window, &mut Context<T>) -> R,
) -> gpui_kit::Result<R> {
    cx.update(|window, cx| view.update(cx, |view, cx| update(view, window, cx)))?
}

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

#[derive(Clone, Copy)]
pub(crate) enum FrameOutput<'a> {
    Window(&'a Window),
    Preserve(&'a Window),
}

pub(crate) fn render_frame(
    player: &dyn Player,
    fit: PictureFit,
    display_size: Option<[u32; 2]>,
    frame: &Entity<VideoFrame>,
    available: [f32; 2],
    output: FrameOutput<'_>,
) -> (Div, Size<Pixels>) {
    let window = match output {
        FrameOutput::Window(window) | FrameOutput::Preserve(window) => window,
    };
    let scale = window.scale_factor();
    let (width, height) = video_layout(fit, available, display_size, scale);
    if matches!(output, FrameOutput::Window(_)) && !window.is_fullscreen_transitioning() {
        player.resize(width.min(available[0]), height.min(available[1]), scale);
    }
    let picture = size(px(width), px(height));
    (
        div()
            .flex_none()
            .w(picture.width)
            .h(picture.height)
            .child(frame.clone()),
        picture,
    )
}

fn video_layout(
    mode: PictureFit,
    stage: [f32; 2],
    display: Option<[u32; 2]>,
    scale: f32,
) -> (f32, f32) {
    let [width, height] = stage;
    let [source_width, source_height] = display.unwrap_or([640, 360]);
    let source_width = (source_width as f32 / scale).max(1.);
    let source_height = (source_height as f32 / scale).max(1.);
    match mode {
        PictureFit::Stretch => (width, height),
        PictureFit::Width => (width, width * source_height / source_width),
        PictureFit::Height => (height * source_width / source_height, height),
        PictureFit::Original => (source_width, source_height),
        PictureFit::Auto | PictureFit::Crop | PictureFit::ScaleDown => {
            let x = width / source_width;
            let y = height / source_height;
            let scale = match mode {
                PictureFit::Crop => x.max(y),
                PictureFit::ScaleDown => x.min(y).min(1.),
                _ => x.min(y),
            };
            (source_width * scale, source_height * scale)
        }
        PictureFit::FourThree | PictureFit::SixteenNine => {
            let ratio = if mode == PictureFit::FourThree {
                4. / 3.
            } else {
                crate::ui::player::ASPECT_RATIO
            };
            let height = height.min(width / ratio);
            (height * ratio, height)
        }
    }
}
