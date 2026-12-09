use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui_kit::{
    AsyncWindowContext, Context, Div, Entity, EntityId, ObjectFit, Pixels, RenderImage, Size,
    WeakEntity, Window, canvas, div, img, prelude::*, px, size,
};
use media_core::playback::{
    BgraImage, Frame, PictureFit, Player, SharedFrame, StartupStage, StartupTrace,
};
use smallvec::smallvec;

mod preview;
mod suspended;
pub(crate) use preview::start_muted_preview;
pub(crate) use suspended::{ResumeScope, SuspendedPlayback};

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
        self.capture_within(player, None)
    }

    pub(crate) fn capture_within(
        &self,
        player: Option<&dyn Player>,
        bounds: Option<[u32; 2]>,
    ) -> impl Future<Output = Result<BgraImage, String>> + Send + use<> {
        #[cfg(target_os = "macos")]
        let core_video = self.shared.clone();
        #[cfg(not(target_os = "macos"))]
        let capture = self
            .shared
            .as_ref()
            .map(|frame| Ok::<_, &str>(player.ok_or("播放器已关闭。")?.capture(frame.clone())));
        #[cfg(target_os = "macos")]
        let _ = player;
        #[cfg(not(target_os = "macos"))]
        let _ = bounds;
        let image = self.image.clone();
        async move {
            #[cfg(target_os = "macos")]
            if let Some(SharedFrame::CoreVideo(frame)) = core_video {
                return match bounds {
                    Some(bounds) => frame.capture_within(bounds),
                    None => frame.capture(),
                };
            }
            #[cfg(not(target_os = "macos"))]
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
    first_paint: Option<Rc<FirstPaint>>,
}

struct FirstPaint {
    trace: Option<StartupTrace>,
    owner: EntityId,
    scheduled: Cell<bool>,
}

impl VideoFrame {
    pub(crate) fn replace(
        &mut self,
        frame: Option<Frame>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if frame.is_none() {
            self.clear(Some(window), cx);
            return;
        }
        let new = frame.map(RenderedFrame::new);
        let presented = self.first_paint.is_none()
            && self
                .current
                .as_ref()
                .zip(new.as_ref())
                .is_some_and(|(old, new)| cx.present_video_image(&old.image, &new.image, window));
        self.swap_image(new, window, cx);
        if !presented {
            cx.notify();
        }
    }

    pub(crate) fn replace_for_layout(
        &mut self,
        frame: Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.swap_image(Some(RenderedFrame::new(frame)), window, cx);
        cx.notify();
    }

    fn swap_image(
        &mut self,
        new: Option<RenderedFrame>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(old) = std::mem::replace(&mut self.current, new) {
            cx.drop_image(old.image, Some(window));
        }
    }

    pub(crate) fn clear(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let tracking = self.first_paint.take().is_some();
        if let Some(old) = self.current.take() {
            cx.drop_image(old.image, window);
            cx.notify();
        } else if tracking {
            cx.notify();
        }
    }

    pub(crate) fn waiting_for_first_paint(&self) -> bool {
        self.current.is_none() || self.first_paint.is_some()
    }

    pub(crate) fn track_first_paint(&mut self, trace: Option<StartupTrace>, owner: EntityId) {
        self.first_paint = Some(Rc::new(FirstPaint {
            trace,
            owner,
            scheduled: Cell::default(),
        }));
    }

    pub(crate) fn end_first_paint(&mut self, stage: StartupStage) {
        if let Some(paint) = self.first_paint.take()
            && !paint.scheduled.get()
            && let Some(trace) = paint.trace
        {
            trace.mark(stage);
        }
    }
}

impl Render for VideoFrame {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = cx.weak_entity();
        div()
            .relative()
            .size_full()
            .children(self.current.as_ref().map(|frame| {
                img(frame.image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Fill)
            }))
            .children(self.first_paint.clone().map(|paint| {
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        if paint.scheduled.replace(true) {
                            return;
                        }
                        if let Some(trace) = paint.trace {
                            trace.mark(StartupStage::FirstFramePaintPass);
                        }
                        window.on_next_frame(move |_, cx| {
                            let completed = frame
                                .update(cx, |frame, _| {
                                    if frame
                                        .first_paint
                                        .as_ref()
                                        .is_some_and(|current| Rc::ptr_eq(current, &paint))
                                    {
                                        frame.first_paint = None;
                                        return true;
                                    }
                                    false
                                })
                                .unwrap_or(false);
                            if completed {
                                cx.notify(paint.owner);
                            }
                        });
                    },
                )
                .absolute()
                .inset_0()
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
