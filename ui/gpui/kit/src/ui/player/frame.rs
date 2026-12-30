#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use ui_core::time::FrameInstant as Instant;

use gpui_kit::{
    AnyWindowHandle, App, BackgroundExecutor, Context, Div, Entity, EntityId, ObjectFit, Pixels,
    RenderImage, Size, Subscription, Task, Window, base::ElementExt, canvas, div, img, prelude::*, px,
    size,
};
use media_core::playback::{DisplayTiming, PictureFit, StartupStage, StartupTrace, VideoCommand};
use media_output::{BgraImage, Command, Frame, FrameRelease, OutputGate, Player, SharedFrame};
use smallvec::smallvec;
#[cfg(not(target_arch = "wasm32"))]
use ui_core::export::{
    ScreenshotContext, ScreenshotFormat, format_month_folder, render_screenshot_stem,
    unique_path_candidate,
};
use ui_core::{
    export::{ScreenshotKind, ScreenshotPrefs},
    playback::FrameOutput,
};

use super::statistics::{PaintRate, ViewRates};
use crate::ui::export;

#[derive(Clone)]
pub struct RenderedFrame {
    pub image: Arc<RenderImage>,
    shared: Option<SharedFrame>,
    _release: Option<FrameRelease>,
}

impl RenderedFrame {
    fn new(frame: Frame) -> Self {
        let (image, shared, release) = match frame {
            Frame::Pixels(pixels) => {
                (RenderImage::new(smallvec![image::Frame::new(pixels.into_bgra())]), None, None)
            }
            #[cfg(not(target_arch = "wasm32"))]
            Frame::Shared(frame, release) => {
                (RenderImage::from_video_frame(frame.clone()), Some(frame), release)
            }
            #[cfg(target_arch = "wasm32")]
            Frame::Shared(frame, _) => match frame {},
        };
        Self { image: Arc::new(image), shared, _release: release }
    }

    fn atlas_image(self) -> Option<Arc<RenderImage>> {
        if self.shared.is_some() {
            return None;
        }
        Some(self.image)
    }

    pub fn capture(
        &self,
        player: Option<&dyn Player>,
    ) -> impl Future<Output = Result<BgraImage, String>> + Send + use<> {
        self.capture_within(player, None)
    }

    pub fn capture_within(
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
pub struct VideoFrame {
    pub current: Option<RenderedFrame>,
    held: Option<(RenderedFrame, Option<[u32; 2]>)>,
    first_paint: Option<Rc<FirstPaint>>,
    display: RefCell<Option<Rc<Display>>>,
    paints: PaintRate,
    #[cfg(feature = "memory-soak")]
    forced_visible: Rc<Cell<Option<bool>>>,
    #[cfg(feature = "memory-soak")]
    received_frames: u64,
}

struct Display {
    window: AnyWindowHandle,
    interval: Option<Duration>,
    gate: OutputGate,
    last_visible: Cell<Option<Instant>>,
    feedback: Cell<FrameFeedback>,
    #[cfg(feature = "memory-soak")]
    forced_visible: Rc<Cell<Option<bool>>>,
    _observers: [Subscription; 2],
}

#[derive(Clone, Copy)]
enum FrameFeedback {
    Native,
    Ready(Instant),
    Pending(Instant),
    Stalled,
}

impl Display {
    fn check_feedback(self: &Rc<Self>, window: &Window, cx: &mut App) {
        let feedback = self.feedback.get();
        if matches!(feedback, FrameFeedback::Native | FrameFeedback::Stalled) {
            return;
        }
        let now = cx.background_executor().now();
        match feedback {
            FrameFeedback::Ready(last) if now.duration_since(last) >= Duration::from_millis(500) => {
                let weak = Rc::downgrade(self);
                let request = |window: &Window| {
                    self.feedback.set(FrameFeedback::Pending(now));
                    window.on_next_frame(move |window, cx| {
                        if let Some(display) = weak.upgrade() {
                            let now = cx.background_executor().now();
                            let previous = display.feedback.replace(FrameFeedback::Ready(now));
                            if matches!(previous, FrameFeedback::Stalled) && window.is_visible() {
                                window.refresh();
                            }
                        }
                    });
                };
                if self.window == window.window_handle() {
                    request(window);
                } else {
                    let _ = self.window.update(cx, |_, window, _| request(window));
                }
            }
            FrameFeedback::Pending(start) if now.duration_since(start) >= Duration::from_millis(250) => {
                self.feedback.set(FrameFeedback::Stalled);
                self.gate.set_video_visible(false);
            }
            _ => {}
        }
    }
}

struct FirstPaint {
    trace: Option<StartupTrace>,
    owner: EntityId,
    scheduled: Cell<bool>,
}

impl VideoFrame {
    pub fn hold(&mut self, display: Option<[u32; 2]>, cx: &mut Context<Self>) {
        self.end_first_paint(StartupStage::PlaybackCancelled);
        if let Some(frame) = self.current.take() {
            self.held = Some((frame, display));
            cx.notify();
        }
    }

    pub fn held(&self, fit: PictureFit, available: [f32; 2], output: FrameOutput<'_>) -> Option<Div> {
        let (frame, display) = self.held.as_ref()?;
        let (FrameOutput::Window(window) | FrameOutput::Preserve(window)) = output;
        let size = frame.image.size(0);
        let source = display.unwrap_or([size.width.into(), size.height.into()]);
        let (width, height) = fit.layout(available, Some(source), window.scale_factor());
        Some(
            div().absolute().inset_0().flex().items_center().justify_center().child(
                img(frame.image.clone())
                    .flex_none()
                    .w(px(width))
                    .h(px(height))
                    .object_fit(ObjectFit::Fill),
            ),
        )
    }

    fn take_image(&mut self) -> Option<RenderedFrame> {
        self.current.take().or_else(|| self.held.take().map(|(frame, _)| frame))
    }

    #[cfg(target_os = "linux")]
    pub fn set_window(frame: &Entity<Self>, player: &dyn Player, window: Option<&Window>, cx: &App) {
        if let Some(window) = window {
            Self::bind_display(frame, player, window, cx);
        } else {
            frame.read(cx).display.borrow_mut().take();
            player.output_gate().set_video_visible(false);
        }
    }

    pub fn bind_display(frame: &Entity<Self>, player: &dyn Player, window: &Window, cx: &App) {
        let handle = window.window_handle();
        let interval = window.refresh_interval(cx);
        let gate = player.output_gate();
        let mut display = frame.read(cx).display.borrow_mut();
        if display
            .as_ref()
            .is_some_and(|d| d.window == handle && d.interval == interval && d.gate.same_player(&gate))
        {
            return;
        }
        let weak = frame.downgrade();
        let observer = window.observe_window_display(move |window, cx| {
            if let Some(frame) = weak.upgrade() {
                frame.read(cx).display.borrow_mut().take();
                window.refresh();
            }
        });
        #[cfg(feature = "memory-soak")]
        let forced = frame.read(cx).forced_visible.clone();
        #[cfg(feature = "memory-soak")]
        let initial_visible = forced.get().unwrap_or_else(|| window.is_visible());
        #[cfg(not(feature = "memory-soak"))]
        let initial_visible = window.is_visible();
        gate.set_video_visible(initial_visible);
        let output = gate.clone();
        #[cfg(feature = "memory-soak")]
        let forced_visibility = forced.clone();
        let visibility = window.observe_window_visibility(move |visibility, window, _| {
            #[cfg(feature = "memory-soak")]
            let visible = forced_visibility.get().unwrap_or_else(|| visibility.is_visible());
            #[cfg(not(feature = "memory-soak"))]
            let visible = visibility.is_visible();
            output.set_video_visible(visible);
            if visible {
                window.refresh();
            }
        });
        *display = Some(Rc::new(Display {
            window: handle,
            interval,
            gate,
            last_visible: Cell::default(),
            feedback: Cell::new(if ui_core::window::is_wayland(cx) {
                FrameFeedback::Ready(cx.background_executor().now())
            } else {
                FrameFeedback::Native
            }),
            #[cfg(feature = "memory-soak")]
            forced_visible: forced,
            _observers: [observer, visibility],
        }));
        #[cfg(not(target_arch = "wasm32"))]
        let sample = window.frame_time();
        #[cfg(target_arch = "wasm32")]
        let sample = ui_core::time::now();
        player.send(Command::Video(VideoCommand::SetDisplay(
            interval.map(|interval| DisplayTiming { interval, sample }),
        )));
    }

    #[cfg(feature = "memory-soak")]
    pub fn force_video_visible(
        &mut self,
        visible: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.forced_visible.set(visible);
        if let Some(display) = self.display.get_mut() {
            let effective = visible.unwrap_or_else(|| window.is_visible());
            display.gate.set_video_visible(effective);
            if effective {
                window.refresh();
                cx.notify();
            }
        }
    }

    #[cfg(feature = "memory-soak")]
    pub fn received_frame_count(&self) -> u64 {
        self.received_frames
    }

    pub fn visible(&self) -> bool {
        self.display
            .borrow()
            .as_ref()
            .is_none_or(|display| display.gate.video_visible())
    }

    pub fn rates(&self, danmaku: Option<f64>) -> ViewRates {
        ViewRates {
            interval: self.display.borrow().as_ref().and_then(|d| d.interval),
            ui: self.paints.fps(),
            danmaku,
        }
    }

    pub fn replace(&mut self, frame: Option<Frame>, window: &mut Window, cx: &mut Context<Self>) {
        if frame.is_none() {
            self.clear(Some(window), cx);
            return;
        }
        if let Some(display) = self.display.get_mut()
            && display.gate.video_visible()
        {
            display.check_feedback(window, cx);
        }
        let new = frame.map(RenderedFrame::new);
        let presented = self.visible()
            && self.first_paint.is_none()
            && self
                .current
                .as_ref()
                .zip(new.as_ref())
                .is_some_and(|(old, new)| cx.present_video_image(&old.image, &new.image, window));
        self.swap_image(new, window, cx);
        #[cfg(feature = "memory-soak")]
        {
            self.received_frames = self.received_frames.saturating_add(1);
        }
        if !presented {
            cx.notify();
        }
    }

    pub fn replace_for_layout(&mut self, frame: Frame, window: &mut Window, cx: &mut Context<Self>) {
        self.swap_image(Some(RenderedFrame::new(frame)), window, cx);
        cx.notify();
    }

    fn swap_image(&mut self, new: Option<RenderedFrame>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(image) = self.take_image().and_then(RenderedFrame::atlas_image) {
            cx.drop_image(image, Some(window));
        }
        self.current = new;
    }

    pub fn clear(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.display.get_mut().take();
        self.paints = PaintRate::default();
        let tracking = self.first_paint.take().is_some();
        if let Some(old) = self.take_image() {
            if let Some(image) = old.atlas_image() {
                cx.drop_image(image, window);
            }
            cx.notify();
        } else if tracking {
            cx.notify();
        }
    }

    pub fn waiting_for_first_paint(&self) -> bool {
        self.current.is_none() || self.first_paint.is_some()
    }

    pub fn track_first_paint(&mut self, trace: Option<StartupTrace>, owner: EntityId) {
        self.first_paint = Some(Rc::new(FirstPaint { trace, owner, scheduled: Cell::default() }));
    }

    pub fn end_first_paint(&mut self, stage: StartupStage) {
        if let Some(paint) = self.first_paint.take()
            && !paint.scheduled.get()
            && let Some(trace) = paint.trace
        {
            trace.mark(stage);
        }
    }
}

impl Render for VideoFrame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let display = self
            .display
            .get_mut()
            .as_ref()
            .filter(|d| d.window == window.window_handle())
            .map(Rc::downgrade);
        if display.is_some() {
            self.paints.record(window.frame_time());
        }
        let frame = cx.weak_entity();
        div()
            .relative()
            .size_full()
            .on_prepaint(move |bounds, window, cx| {
                let Some(output) = display.as_ref().and_then(std::rc::Weak::upgrade) else {
                    return;
                };
                if !window.is_visible() {
                    return;
                }
                #[cfg(feature = "memory-soak")]
                if let Some(forced) = output.forced_visible.get() {
                    if output.gate.video_visible() != forced {
                        output.gate.set_video_visible(forced);
                    }
                    return;
                }
                let now = window.frame_time();
                if !bounds.intersect(&window.content_mask().bounds).is_empty() {
                    output.last_visible.set(Some(now));
                    if matches!(output.feedback.get(), FrameFeedback::Ready(_)) {
                        output.feedback.set(FrameFeedback::Ready(now));
                    }
                    if !output.gate.video_visible() {
                        output.gate.set_video_visible(true);
                    }
                } else if output.gate.video_visible() {
                    let weak = Rc::downgrade(&output);
                    window.defer(cx, move |_, _| {
                        if let Some(output) = weak.upgrade()
                            && output.last_visible.get() != Some(now)
                        {
                            output.gate.set_video_visible(false);
                        }
                    });
                }
            })
            .children(
                self.current
                    .as_ref()
                    .map(|frame| img(frame.image.clone()).size_full().object_fit(ObjectFit::Fill)),
            )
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

#[derive(Default)]
pub struct Brightness(f32);

impl Brightness {
    pub fn adjust(&mut self, delta: f32) -> String {
        self.0 = (self.0 - delta).clamp(0., 0.9);
        format!("亮度 {:.0}%", (1. - self.0) * 100.)
    }

    pub fn shade(&self) -> Option<Div> {
        (self.0 > 0.).then(|| div().absolute().inset_0().bg(gpui_kit::black().opacity(self.0)))
    }
}

pub fn render_frame(
    player: &dyn Player,
    fit: PictureFit,
    display_size: Option<[u32; 2]>,
    frame: &Entity<VideoFrame>,
    available: [f32; 2],
    output: FrameOutput<'_>,
    cx: &App,
) -> (Div, Size<Pixels>) {
    let window = match output {
        FrameOutput::Window(window) | FrameOutput::Preserve(window) => window,
    };
    let scale = window.scale_factor();
    let (width, height) = fit.layout(available, display_size, scale);
    if matches!(output, FrameOutput::Window(_)) {
        VideoFrame::bind_display(frame, player, window, cx);
        if !window.is_fullscreen_transitioning() {
            player.resize(width.min(available[0]), height.min(available[1]), scale);
        }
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

#[derive(Clone, Debug, Default)]
pub struct ScreenshotCapture {
    pub title: Option<String>,
    pub author: Option<String>,
    pub id: Option<String>,
    pub position: Option<Duration>,
    pub kind: ScreenshotKind,
}

#[cfg(not(target_arch = "wasm32"))]
impl ScreenshotCapture {
    fn as_context(&self) -> ScreenshotContext<'_> {
        ScreenshotContext {
            title: self.title.as_deref(),
            author: self.author.as_deref(),
            id: self.id.as_deref(),
            position: self.position,
            kind: self.kind,
        }
    }
}

pub fn notify_screenshot_saved(path: PathBuf, window: &mut Window, cx: &mut App) {
    export::notify_saved("截图", &path, window, cx);
}

pub fn save_screenshot(
    frame: RenderedFrame,
    player: Option<&dyn Player>,
    mut prefs: ScreenshotPrefs,
    capture: ScreenshotCapture,
    executor: &BackgroundExecutor,
) -> Task<Result<PathBuf, String>> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (frame, player, &mut prefs, capture, executor);
        Task::ready(Err("Web 端暂不支持直接保存本地截图文件。".into()))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        prefs.normalize();
        let image = frame.capture(player);
        let now = chrono::Local::now().naive_local();
        executor.spawn(async move { write_screenshot(image.await?, &prefs, &capture, now) })
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn write_screenshot(
    image: BgraImage,
    prefs: &ScreenshotPrefs,
    capture: &ScreenshotCapture,
    now: chrono::NaiveDateTime,
) -> Result<PathBuf, String> {
    let root = export::screenshot_directory(prefs.directory.as_deref())?;
    write_screenshot_in(&root, image, prefs, capture, now)
}

#[cfg(not(target_arch = "wasm32"))]
fn write_screenshot_in(
    root: &Path,
    image: BgraImage,
    prefs: &ScreenshotPrefs,
    capture: &ScreenshotCapture,
    now: chrono::NaiveDateTime,
) -> Result<PathBuf, String> {
    if root.exists() && !root.is_dir() {
        return Err("截图保存路径不是文件夹。".into());
    }
    let directory = root.join(format_month_folder(now));
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let stem = render_screenshot_stem(prefs.effective_template(), &capture.as_context(), now);
    let extension = prefs.format.extension();
    let mut file = tempfile::NamedTempFile::new_in(&directory).map_err(|error| error.to_string())?;
    encode_screenshot(image, prefs.format, prefs.quality, file.as_file_mut())?;
    for index in 0..1000_u32 {
        let path = unique_path_candidate(&directory, &stem, extension, index);
        match file.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                file = error.file;
            }
            Err(error) => return Err(error.error.to_string()),
        }
    }
    Err("无法生成不重复的截图文件名。".into())
}

#[cfg(not(target_arch = "wasm32"))]
fn bgra_to_rgb(bgra: &[u8]) -> Vec<u8> {
    let (chunks, _) = bgra.as_chunks::<4>();
    let mut rgb = Vec::with_capacity(chunks.len() * 3);
    for &[b, g, r, _] in chunks {
        rgb.extend_from_slice(&[r, g, b]);
    }
    rgb
}

#[cfg(not(target_arch = "wasm32"))]
fn encode_screenshot(
    image: BgraImage,
    format: ScreenshotFormat,
    quality: u8,
    writer: &mut fs::File,
) -> Result<(), String> {
    use image::{
        ExtendedColorType, ImageEncoder,
        codecs::{
            jpeg::JpegEncoder,
            png::{CompressionType, FilterType, PngEncoder},
        },
    };
    let bgra = image.into_bgra();
    let (width, height) = bgra.dimensions();
    match format {
        ScreenshotFormat::Png => {
            let rgb = bgra_to_rgb(bgra.as_raw());
            let mut buffered = io::BufWriter::with_capacity(256 * 1024, writer);
            PngEncoder::new_with_quality(&mut buffered, CompressionType::Fast, FilterType::Sub)
                .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(|error| error.to_string())?;
            buffered.flush().map_err(|error| error.to_string())
        }
        ScreenshotFormat::Jpeg => {
            let rgb = bgra_to_rgb(bgra.as_raw());
            let mut buffered = io::BufWriter::with_capacity(256 * 1024, writer);
            JpegEncoder::new_with_quality(&mut buffered, quality)
                .encode(&rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(|error| error.to_string())?;
            buffered.flush().map_err(|error| error.to_string())
        }
        ScreenshotFormat::Webp => encode_webp(&bgra, quality, writer),
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct PictureGuard(libwebp_sys::WebPPicture);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for PictureGuard {
    fn drop(&mut self) {
        unsafe { libwebp_sys::WebPPictureFree(&mut self.0) };
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct WriterGuard(libwebp_sys::WebPMemoryWriter);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for WriterGuard {
    fn drop(&mut self) {
        unsafe { libwebp_sys::WebPMemoryWriterClear(&mut self.0) };
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn encode_webp(bgra: &image::RgbaImage, quality: u8, writer: &mut fs::File) -> Result<(), String> {
    use libwebp_sys::{
        WebPConfig, WebPEncode, WebPMemoryWrite, WebPMemoryWriter, WebPMemoryWriterInit, WebPPicture,
        WebPPictureImportBGRX, WebPPreset,
    };
    let width = i32::try_from(bgra.width()).map_err(|_| "截图尺寸超出 WebP 编码范围。")?;
    let height = i32::try_from(bgra.height()).map_err(|_| "截图尺寸超出 WebP 编码范围。")?;
    let stride = width.checked_mul(4).ok_or("截图尺寸超出 WebP 编码范围。")?;
    let mut config = WebPConfig::new_with_preset(WebPPreset::WEBP_PRESET_DEFAULT, f32::from(quality))
        .map_err(|()| "无法初始化 WebP 编码配置。")?;
    config.method = 2;
    config.thread_level = 1;
    let mut picture = PictureGuard(WebPPicture::new().map_err(|()| "无法初始化 WebP 图像。")?);
    picture.0.width = width;
    picture.0.height = height;
    picture.0.use_argb = 0;
    let imported = unsafe { WebPPictureImportBGRX(&mut picture.0, bgra.as_raw().as_ptr(), stride) };
    if imported == 0 {
        return Err("WebP 图像导入失败。".into());
    }
    let mut memory = WriterGuard(WebPMemoryWriter {
        mem: std::ptr::null_mut(),
        size: 0,
        max_size: 0,
        pad: [0; 1],
    });
    unsafe { WebPMemoryWriterInit(&mut memory.0) };
    picture.0.writer = Some(WebPMemoryWrite);
    picture.0.custom_ptr = (&mut memory.0 as *mut WebPMemoryWriter).cast();
    let encoded = unsafe { WebPEncode(&config, &mut picture.0) };
    if encoded == 0 || memory.0.mem.is_null() || memory.0.size == 0 {
        return Err("WebP 编码失败。".into());
    }
    let bytes = unsafe { std::slice::from_raw_parts(memory.0.mem, memory.0.size) };
    writer.write_all(bytes).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use gpui_kit::{DisplayId, TestAppContext, TestDispatcher};
    use super::*;

    #[test]
    fn software_images_still_reach_atlas_cleanup_when_current_or_held() {
        for held in [false, true] {
            let pixels = BgraImage::from_bgra(image::RgbaImage::new(2, 2));
            let frame = RenderedFrame::new(Frame::Pixels(pixels));
            let image = Arc::downgrade(&frame.image);
            let mut video = VideoFrame::default();
            if held {
                video.held = Some((frame, None));
            } else {
                video.current = Some(frame);
            }
            let atlas = video.take_image().unwrap().atlas_image().unwrap();
            assert!(Arc::ptr_eq(&atlas, &image.upgrade().unwrap()));
            drop(atlas);
            assert!(image.upgrade().is_none());
            assert!(video.take_image().is_none());
        }
    }

    #[test]
    fn brightness_preserves_a_visible_picture_and_can_restore_full_output() {
        let mut light = Brightness::default();
        assert!(light.shade().is_none());
        assert_eq!(light.adjust(-0.4), "亮度 60%");
        assert_eq!(light.adjust(-1.), "亮度 10%");
        assert!(light.shade().is_some());
        assert_eq!(light.adjust(1.), "亮度 100%");
        assert!(light.shade().is_none());
    }

    #[derive(Default)]
    struct Playback {
        gate: OutputGate,
        intervals: RefCell<Vec<Option<Duration>>>,
    }

    impl Player for Playback {
        fn output_gate(&self) -> OutputGate {
            self.gate.clone()
        }

        fn send(&self, command: Command) {
            if let Command::Video(VideoCommand::SetDisplay(timing)) = command {
                self.intervals.borrow_mut().push(timing.map(|t| t.interval));
            }
        }

        fn resize(&self, _: f32, _: f32, _: f32) {}
    }

    #[test]
    fn stalled_wayland_output_waits_for_one_callback_and_resumes_when_painted() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let player = Playback::default();
        let (frame, cx) = app.add_window_view(|_, _| VideoFrame::default());
        let display = cx.update(|window, cx| {
            VideoFrame::bind_display(&frame, &player, window, cx);
            let display = frame.read(cx).display.borrow().as_ref().unwrap().clone();
            display
                .feedback
                .set(FrameFeedback::Ready(cx.background_executor().now()));
            display.check_feedback(window, cx);
            assert_eq!(window.simulate_next_frame(cx), 0);
            display
        });
        cx.dispatcher.advance_clock(Duration::from_secs(1));
        cx.update(|window, cx| {
            display.check_feedback(window, cx);
            display.check_feedback(window, cx);
            assert!(player.gate.video_visible());
        });
        cx.dispatcher.advance_clock(Duration::from_secs(1));
        cx.update(|window, cx| {
            display.check_feedback(window, cx);
            assert!(!player.gate.video_visible());
            assert_eq!(window.simulate_next_frame(cx), 1);
            window.draw(cx).clear(cx);
            assert!(player.gate.video_visible());
            assert_eq!(window.simulate_next_frame(cx), 0);
        });
    }

    #[test]
    fn only_the_current_video_window_controls_output() {
        use gpui_kit::WindowVisibility::{Hidden, Visible};

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let player = Playback::default();
        let parent = app.add_empty_window();
        let (frame, handle) = parent.update(|window, cx| {
            let frame = cx.new(|_| VideoFrame::default());
            VideoFrame::bind_display(&frame, &player, window, cx);
            (frame, window.window_handle())
        });
        parent.simulate_visibility_change(Hidden);
        assert!(!player.gate.video_visible());
        let pip = app.add_empty_window();
        pip.update(|window, cx| VideoFrame::bind_display(&frame, &player, window, cx));
        assert!(player.gate.video_visible());
        pip.simulate_window_visibility_change(handle, Visible);
        pip.simulate_window_visibility_change(handle, Hidden);
        assert!(player.gate.video_visible());
        pip.simulate_visibility_change(Hidden);
        assert!(!player.gate.video_visible());
        pip.simulate_visibility_change(Visible);
        assert!(player.gate.video_visible());
    }

    #[test]
    fn refresh_changes_rebind_without_resizing_or_overriding_the_main_view() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let cx = app.add_empty_window();
        let player = Playback::default();
        let frame = cx.update(|_, cx| cx.new(|_| VideoFrame::default()));
        let draw = |output: FrameOutput<'_>, cx: &App| {
            render_frame(&player, PictureFit::Auto, None, &frame, [640., 360.], output, cx);
        };
        cx.update(|window, cx| {
            draw(FrameOutput::Window(window), cx);
            draw(FrameOutput::Window(window), cx);
        });
        let interval = Duration::from_secs(1) / 120;
        cx.simulate_display_refresh_interval_change(DisplayId::new(1), Some(interval));
        cx.update(|window, cx| {
            draw(FrameOutput::Preserve(window), cx);
            assert_eq!(player.intervals.borrow().len(), 1);
            draw(FrameOutput::Window(window), cx);
        });
        cx.simulate_display_refresh_interval_change(DisplayId::new(1), None);
        cx.update(|window, cx| draw(FrameOutput::Window(window), cx));
        assert_eq!(
            player.intervals.take(),
            [Some(Duration::from_secs(1) / 60), Some(interval), None]
        );
    }

    #[test]
    fn screenshot_notice_with_directory_action_expires() {
        use gpui_kit::{
            Empty,
            component::{Root, WindowExt},
        };

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (_, cx) = app.add_window_view(|window, cx| {
            crate::ui::theme::apply(&Default::default(), window, "System", cx);
            Root::new(cx.new(|_| Empty), window, cx)
        });
        cx.update(|window, cx| {
            notify_screenshot_saved("Pictures/frame.png".into(), window, cx);
            assert_eq!(window.notifications(cx).len(), 1);
        });
        cx.dispatcher.advance_clock(Duration::from_secs(3));
        cx.update(|window, cx| assert!(window.notifications(cx).is_empty()));
    }

    #[test]
    fn screenshots_encode_png_jpeg_webp_in_monthly_folder_with_accurate_channels() {
        let dir = tempfile::tempdir().unwrap();
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 26)
            .unwrap()
            .and_hms_opt(2, 15, 30)
            .unwrap();
        let capture = ScreenshotCapture {
            title: Some("测试画面".into()),
            author: Some("测试作者".into()),
            id: Some("BV1xx411c7mD".into()),
            position: Some(Duration::from_secs(83)),
            kind: ScreenshotKind::Video,
        };
        let make_frame = || {
            let mut img = image::RgbaImage::new(16, 12);
            for pixel in img.pixels_mut() {
                *pixel = image::Rgba([40, 120, 220, 255]);
            }
            BgraImage::from_bgra(img)
        };
        for format in ScreenshotFormat::ALL {
            let prefs = ScreenshotPrefs {
                directory: Some(dir.path().to_path_buf()),
                format,
                quality: 90,
                template: "{title}_{pos}".into(),
            };
            let first = write_screenshot_in(dir.path(), make_frame(), &prefs, &capture, now).unwrap();
            let second = write_screenshot_in(dir.path(), make_frame(), &prefs, &capture, now).unwrap();
            assert_eq!(first.parent().unwrap().file_name().unwrap(), "2026-12");
            assert_eq!(
                first.file_name().unwrap(),
                format!("测试画面_01-23.{}", format.extension()).as_str()
            );
            assert_eq!(
                second.file_name().unwrap(),
                format!("测试画面_01-23_2.{}", format.extension()).as_str()
            );
            let decoded = image::open(&first).unwrap().to_rgb8();
            assert_eq!(decoded.dimensions(), (16, 12));
            let sample = decoded.get_pixel(8, 6).0;
            assert!(
                sample[0] > 180 && sample[2] < 80,
                "expected red-dominant RGB from BGRA, got {sample:?}"
            );
        }
    }

    #[cfg(feature = "memory-soak")]
    #[test]
    fn forced_visibility_overrides_prepaint_and_counts_received_frames() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let player = Playback::default();
        let (frame, cx) = app.add_window_view(|_, _| VideoFrame::default());
        cx.update(|window, cx| {
            VideoFrame::bind_display(&frame, &player, window, cx);
            assert!(player.gate.video_visible());
            assert_eq!(frame.read(cx).received_frame_count(), 0);
            frame.update(cx, |video, cx| {
                video.replace(
                    Some(Frame::Pixels(BgraImage::from_bgra(image::RgbaImage::new(2, 2)))),
                    window,
                    cx,
                );
                video.force_video_visible(Some(false), window, cx);
            });
            assert!(!player.gate.video_visible());
            assert_eq!(frame.read(cx).received_frame_count(), 1);
            window.draw(cx).clear(cx);
            assert!(!player.gate.video_visible());
            frame.update(cx, |video, cx| video.force_video_visible(None, window, cx));
            assert!(player.gate.video_visible());
            frame.update(cx, |video, cx| {
                video.replace(
                    Some(Frame::Pixels(BgraImage::from_bgra(image::RgbaImage::new(2, 2)))),
                    window,
                    cx,
                );
            });
            assert_eq!(frame.read(cx).received_frame_count(), 2);
        });
    }
}
