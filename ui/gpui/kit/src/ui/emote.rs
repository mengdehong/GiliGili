use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
    sync::{Arc, Weak},
    time::Duration,
};

use ui_core::time::FrameInstant as Instant;

use gpui_kit::{
    AnyWindowHandle, App, Bounds, Element, ElementId, Entity, EntityId, Global, GlobalElementId,
    ImageSource, InspectorElementId, LayoutId, ObjectFit, Pixels, RenderImage, Style, Subscription,
    Task, Window, WindowId, img, prelude::*, px, relative,
};
use image::{
    DynamicImage, ImageFormat, ImageReader,
    codecs::{gif::GifDecoder, webp::WebPDecoder},
};

use super::{
    CoverImage, CoverSource, CoverVariant,
    image_cache::ImageCache,
    raster::{self, AnimationLimits, Fit},
};

const MAX_SOURCE_EDGE: u32 = 2048;
pub(super) const MAX_EDGE: std::num::NonZeroU16 = std::num::NonZeroU16::new(128).unwrap();
const LIMITS: AnimationLimits = AnimationLimits { frames: 100, bytes: 4 * 1024 * 1024 };
const MIN_DELAY: Duration = Duration::from_millis(20);
const MIN_WAKE_DELAY: Duration = Duration::from_millis(1);
const FRAME_CLOCK_COALESCE: Duration = Duration::from_millis(1);

fn source(url: &Arc<str>) -> CoverSource {
    CoverSource { url: url.clone(), variant: CoverVariant::Emote }
}

pub fn warm_static(url: &str, cx: &mut App) {
    if url.ends_with(".png") {
        warm(&Arc::from(url), cx);
    }
}

pub(super) fn warm(url: &Arc<str>, cx: &mut App) {
    ImageCache::warm::<CoverImage>(&source(url), cx);
}

pub fn load(url: &Arc<str>, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    ImageCache::use_image::<CoverImage>(&source(url), window, cx).flatten()
}

pub fn image(url: &str) -> gpui_kit::Div {
    super::cover_image(Some(CoverVariant::Emote.source(url)), ObjectFit::Contain, gpui_kit::px(0.))
}

pub fn inline_source(url: &str) -> ImageSource {
    let url: Arc<str> = url.into();
    ImageSource::Custom(Arc::new(move |window, cx| load(&url, window, cx).map(Ok)))
}

pub fn inline_image(id: impl Into<ElementId>, source: ImageSource) -> impl IntoElement {
    match source {
        ImageSource::Render(image) => AnimatedImage {
            id: id.into(),
            source: AnimatedSource::Ready(image),
            fit: ObjectFit::Contain,
            radius: px(0.),
            playing: None,
        }
        .into_any_element(),
        ImageSource::Custom(_) => AnimatedImage {
            id: id.into(),
            source: AnimatedSource::Lazy(source),
            fit: ObjectFit::Contain,
            radius: px(0.),
            playing: None,
        }
        .into_any_element(),
        other => img(other)
            .id(id)
            .size_full()
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
    }
}

pub(super) fn decode(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let format = image::guess_format(bytes).ok()?;
    let reader = || ImageReader::with_format(Cursor::new(bytes), format);
    let (width, height) = reader().into_dimensions().ok()?;
    if width.max(height) > MAX_SOURCE_EDGE || width.min(height) == 0 {
        return None;
    }
    let size = app_core::CoverSize { width: MAX_EDGE, height: MAX_EDGE };
    match format {
        ImageFormat::Gif => LIMITS.decode(GifDecoder::new(Cursor::new(bytes)).ok()?, size, Fit::Inside),
        ImageFormat::WebP => {
            if let Some(pixels) = raster::webp_bgra_fit(bytes, (width, height), size, Fit::Inside) {
                return Some(raster::render_bgra(pixels));
            }
            let decoder = WebPDecoder::new(Cursor::new(bytes)).ok()?;
            if decoder.has_animation() {
                LIMITS.decode(decoder, size, Fit::Inside)
            } else {
                Some(super::render_cover(raster::resize(
                    DynamicImage::from_decoder(decoder).ok()?,
                    size,
                    Fit::Inside,
                )))
            }
        }
        _ => raster::decode(bytes, |_| (size, Fit::Inside)).map(|decoded| decoded.image),
    }
}

fn frame_duration(image: &RenderImage, index: usize) -> Duration {
    Duration::from(image.delay(index)).max(MIN_DELAY)
}

fn frame_state(image: &RenderImage, elapsed: Duration) -> (usize, Option<Duration>) {
    let count = image.frame_count();
    if count <= 1 {
        return (0, None);
    }
    let delay = |index| frame_duration(image, index).as_nanos();
    let cycle: u128 = (0..count).map(delay).sum();
    if cycle == 0 {
        return (0, None);
    }
    let mut time = elapsed.as_nanos() % cycle;
    for index in 0..count {
        let duration = delay(index);
        if time < duration {
            let remaining = (duration - time).min(u128::from(u64::MAX)) as u64;
            return (index, Some(Duration::from_nanos(remaining)));
        }
        time -= duration;
    }
    (0, Some(frame_duration(image, 0)))
}

pub(crate) fn frame_at(image: &RenderImage, elapsed: Duration) -> usize {
    frame_state(image, elapsed).0
}

fn visible_in_window(bounds: Bounds<Pixels>, window: &Window) -> bool {
    if bounds.is_empty() {
        return false;
    }
    let viewport = Bounds::new(Default::default(), window.viewport_size());
    let visible = bounds.intersect(&viewport).intersect(&window.content_mask().bounds);
    !visible.is_empty()
}

struct ScheduledEntry {
    view: EntityId,
    deadline: Option<Instant>,
    suspended_at: Option<Instant>,
    alive: Weak<()>,
}

struct WindowSchedule {
    handle: AnyWindowHandle,
    entries: HashMap<u64, ScheduledEntry>,
    rearm_pending: bool,
    armed_at: Option<Instant>,
    generation: u64,
    timer: Option<Task<()>>,
    frame_clock: Option<(Instant, Instant)>,
    #[cfg(feature = "memory-soak")]
    probe_active: bool,
    _observer: Entity<()>,
    _subscriptions: [Subscription; 2],
}

#[derive(Default)]
struct AnimationScheduler {
    next_slot: u64,
    windows: HashMap<WindowId, WindowSchedule>,
}

impl Global for AnimationScheduler {}

impl AnimationScheduler {
    fn try_mut(cx: &mut App) -> Option<&mut Self> {
        cx.has_global::<Self>().then(|| cx.global_mut::<Self>())
    }

    fn ensure(cx: &mut App) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
            cx.on_window_closed(|cx, window_id| {
                cx.global_mut::<Self>().windows.remove(&window_id);
            })
            .detach();
        }
    }

    fn allocate_slot(cx: &mut App) -> u64 {
        Self::ensure(cx);
        let scheduler = cx.global_mut::<Self>();
        scheduler.next_slot = scheduler.next_slot.wrapping_add(1);
        scheduler.next_slot
    }

    fn ensure_window(window: &mut Window, cx: &mut App) {
        Self::ensure(cx);
        let window_id = window.window_handle().window_id();
        if cx.global::<Self>().windows.contains_key(&window_id) {
            return;
        }
        let handle = window.window_handle();
        let mut activation = None;
        let observer = cx.new(|cx| {
            activation = Some(cx.observe_window_activation(window, |_, window, cx| {
                Self::sync_window_state(window, cx);
            }));
        });
        let visibility = window.observe_window_visibility(|_, window, cx| {
            Self::sync_window_state(window, cx);
        });
        let Some(activation) = activation else {
            return;
        };
        cx.global_mut::<Self>()
            .windows
            .entry(window_id)
            .or_insert_with(|| WindowSchedule {
                handle,
                entries: HashMap::new(),
                rearm_pending: false,
                armed_at: None,
                generation: 0,
                timer: None,
                frame_clock: None,
                #[cfg(feature = "memory-soak")]
                probe_active: false,
                _observer: observer,
                _subscriptions: [activation, visibility],
            });
    }

    fn frame_now(window: &Window, cx: &mut App) -> Instant {
        let exec_now = cx.background_executor().now();
        let frame_time = window.frame_time();
        let window_id = window.window_handle().window_id();
        let Some(schedule) =
            Self::try_mut(cx).and_then(|scheduler| scheduler.windows.get_mut(&window_id))
        else {
            return exec_now;
        };
        if let Some((last_frame, cached_now)) = schedule.frame_clock
            && last_frame == frame_time
            && exec_now.saturating_duration_since(cached_now) < FRAME_CLOCK_COALESCE
        {
            return cached_now;
        }
        schedule.frame_clock = Some((frame_time, exec_now));
        exec_now
    }

    fn take_suspended_at(window_id: WindowId, slot: u64, cx: &mut App) -> Option<Instant> {
        Self::try_mut(cx)?
            .windows
            .get_mut(&window_id)?
            .entries
            .get_mut(&slot)?
            .suspended_at
            .take()
    }

    fn schedule(
        window: &mut Window,
        slot: u64,
        alive: Weak<()>,
        deadline: Option<Instant>,
        now: Instant,
        cx: &mut App,
    ) {
        Self::ensure_window(window, cx);
        let window_id = window.window_handle().window_id();
        let view = window.current_view();
        let frame_time = window.frame_time();
        if let Some(schedule) =
            Self::try_mut(cx).and_then(|scheduler| scheduler.windows.get_mut(&window_id))
        {
            if schedule
                .frame_clock
                .is_none_or(|(last_frame, _)| last_frame != frame_time)
            {
                schedule.frame_clock = Some((frame_time, now));
            }
            schedule
                .entries
                .insert(slot, ScheduledEntry { view, deadline, suspended_at: None, alive });
        }
        Self::queue_rearm(window_id, cx);
    }

    fn cancel(window_id: WindowId, slot: u64, cx: &mut App) {
        let removed = Self::try_mut(cx)
            .and_then(|scheduler| scheduler.windows.get_mut(&window_id))
            .is_some_and(|schedule| schedule.entries.remove(&slot).is_some());
        if removed {
            Self::queue_rearm(window_id, cx);
        }
    }

    fn queue_rearm(window_id: WindowId, cx: &mut App) {
        let Some(schedule) =
            Self::try_mut(cx).and_then(|scheduler| scheduler.windows.get_mut(&window_id))
        else {
            return;
        };
        if std::mem::replace(&mut schedule.rearm_pending, true) {
            return;
        }
        cx.defer(move |cx| {
            let Some(schedule) =
                Self::try_mut(cx).and_then(|scheduler| scheduler.windows.get_mut(&window_id))
            else {
                return;
            };
            schedule.rearm_pending = false;
            Self::rearm(window_id, cx.background_executor().now(), cx);
        });
    }

    fn rearm(window_id: WindowId, now: Instant, cx: &mut App) {
        let next = {
            let Some(scheduler) = Self::try_mut(cx) else {
                return;
            };
            let Some(schedule) = scheduler.windows.get_mut(&window_id) else {
                return;
            };
            schedule.entries.retain(|_, entry| entry.alive.strong_count() > 0);
            let earliest = schedule.entries.values().filter_map(|entry| entry.deadline).min();
            if schedule.armed_at == earliest {
                return;
            }
            schedule.armed_at = earliest;
            schedule.generation = schedule.generation.wrapping_add(1);
            schedule.timer = None;
            earliest.map(|deadline| (deadline, schedule.generation))
        };
        let Some((deadline, generation)) = next else {
            return;
        };
        let delay = deadline.saturating_duration_since(now).max(MIN_WAKE_DELAY);
        let task = cx.spawn(async move |cx| {
            cx.background_executor().timer(delay).await;
            cx.update(|cx| Self::on_timer_fired(window_id, generation, cx));
        });
        if let Some(schedule) =
            Self::try_mut(cx).and_then(|scheduler| scheduler.windows.get_mut(&window_id))
            && schedule.generation == generation
        {
            schedule.timer = Some(task);
        }
    }

    fn on_timer_fired(window_id: WindowId, generation: u64, cx: &mut App) {
        let handle = {
            let Some(scheduler) = Self::try_mut(cx) else {
                return;
            };
            let Some(schedule) = scheduler.windows.get_mut(&window_id) else {
                return;
            };
            if schedule.generation != generation {
                return;
            }
            schedule.armed_at = None;
            schedule.timer = None;
            schedule.frame_clock = None;
            schedule.handle
        };
        let window_state = handle.update(cx, |_, window, cx| is_window_running(window, cx));
        let now = cx.background_executor().now();
        let Ok(is_active) = window_state else {
            if let Some(scheduler) = Self::try_mut(cx) {
                scheduler.windows.remove(&window_id);
            }
            return;
        };
        if !is_active {
            if let Some(schedule) =
                Self::try_mut(cx).and_then(|scheduler| scheduler.windows.get_mut(&window_id))
            {
                schedule.entries.retain(|_, entry| entry.alive.strong_count() > 0);
                for entry in schedule.entries.values_mut() {
                    entry.deadline = None;
                    entry.suspended_at.get_or_insert(now);
                }
            }
            return;
        }
        let due_views = {
            let Some(scheduler) = Self::try_mut(cx) else {
                return;
            };
            let Some(schedule) = scheduler.windows.get_mut(&window_id) else {
                return;
            };
            if schedule.generation != generation {
                return;
            }
            schedule.entries.retain(|_, entry| entry.alive.strong_count() > 0);
            let mut views = HashSet::new();
            for entry in schedule.entries.values_mut() {
                if entry.deadline.is_some_and(|deadline| deadline <= now) {
                    entry.deadline = None;
                    views.insert(entry.view);
                }
            }
            views
        };
        Self::rearm(window_id, now, cx);
        for view in due_views {
            cx.notify(view);
        }
    }

    fn sync_window_state(window: &mut Window, cx: &mut App) {
        let window_id = window.window_handle().window_id();
        let active = is_window_running(window, cx);
        let now = cx.background_executor().now();
        let views_to_wake = {
            let Some(scheduler) = Self::try_mut(cx) else {
                return;
            };
            let Some(schedule) = scheduler.windows.get_mut(&window_id) else {
                return;
            };
            schedule.entries.retain(|_, entry| entry.alive.strong_count() > 0);
            if !active {
                schedule.armed_at = None;
                schedule.generation = schedule.generation.wrapping_add(1);
                schedule.timer = None;
                schedule.frame_clock = None;
                for entry in schedule.entries.values_mut() {
                    entry.deadline = None;
                    entry.suspended_at.get_or_insert(now);
                }
                return;
            }
            let mut views = HashSet::new();
            for entry in schedule.entries.values() {
                if entry.deadline.is_none() {
                    views.insert(entry.view);
                }
            }
            views
        };
        for view in views_to_wake {
            cx.notify(view);
        }
    }
    #[cfg(feature = "memory-soak")]
    fn is_probe_active(window_id: WindowId, cx: &App) -> bool {
        cx.try_global::<Self>()
            .and_then(|scheduler| scheduler.windows.get(&window_id))
            .is_some_and(|schedule| schedule.probe_active)
    }

    #[cfg(test)]
    fn has_armed_timer(window_id: WindowId, cx: &App) -> bool {
        cx.try_global::<Self>()
            .and_then(|scheduler| scheduler.windows.get(&window_id))
            .is_some_and(|schedule| schedule.timer.is_some())
    }

    #[cfg(test)]
    fn armed_deadline(window_id: WindowId, cx: &App) -> Option<Instant> {
        cx.try_global::<Self>()
            .and_then(|scheduler| scheduler.windows.get(&window_id))
            .and_then(|schedule| schedule.armed_at)
    }

    #[cfg(test)]
    fn tracks_window(window_id: WindowId, cx: &App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|scheduler| scheduler.windows.contains_key(&window_id))
    }
}

fn is_window_running(window: &Window, _cx: &App) -> bool {
    #[cfg(feature = "memory-soak")]
    if AnimationScheduler::is_probe_active(window.window_handle().window_id(), _cx) {
        return true;
    }
    window.is_window_active() && window.is_visible()
}

#[cfg(feature = "memory-soak")]
pub fn probe_animation(frame_delay_ms: u32, frames: usize) -> Arc<RenderImage> {
    let count = frames.max(2);
    let delay = image::Delay::from_numer_denom_ms(frame_delay_ms.max(20), 1);
    Arc::new(RenderImage::new(
        (0..count)
            .map(|index| {
                let shade = ((index * 63) % 255) as u8;
                image::Frame::from_parts(
                    image::RgbaImage::from_pixel(16, 16, image::Rgba([shade, 140, 220, 255])),
                    0,
                    0,
                    delay,
                )
            })
            .collect::<Vec<_>>(),
    ))
}

#[cfg(feature = "memory-soak")]
pub fn probe_animated_image(
    id: impl Into<ElementId>,
    image: Arc<RenderImage>,
    playing: bool,
) -> impl IntoElement {
    animated_image(id, image, ObjectFit::Contain, px(0.), playing)
}

#[cfg(feature = "memory-soak")]
pub fn set_probe_window_active(window: &mut Window, active: bool, cx: &mut App) {
    AnimationScheduler::ensure_window(window, cx);
    let window_id = window.window_handle().window_id();
    if let Some(schedule) =
        AnimationScheduler::try_mut(cx).and_then(|scheduler| scheduler.windows.get_mut(&window_id))
    {
        schedule.probe_active = active;
    }
    AnimationScheduler::sync_window_state(window, cx);
}

struct Playback {
    elapsed: Duration,
    resumed_at: Option<Instant>,
    slot: Option<u64>,
    token: Arc<()>,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            elapsed: Duration::ZERO,
            resumed_at: None,
            slot: None,
            token: Arc::new(()),
        }
    }
}

impl Playback {
    fn advance(
        &mut self,
        image: &RenderImage,
        active: bool,
        now: Instant,
        suspended_at: Option<Instant>,
    ) -> (usize, Option<Duration>) {
        if let Some(resumed) = self.resumed_at {
            let end = suspended_at.map_or(now, |paused| paused.min(now));
            self.elapsed = self.elapsed.saturating_add(end.saturating_duration_since(resumed));
        }
        self.resumed_at = active.then_some(now);
        let (frame, remaining) = frame_state(image, self.elapsed);
        (frame, active.then_some(remaining).flatten())
    }
}

fn cancel_element_playback(global_id: Option<&GlobalElementId>, window: &mut Window, cx: &mut App) {
    let Some(global_id) = global_id else {
        return;
    };
    let window_id = window.window_handle().window_id();
    window.with_optional_element_state(Some(global_id), |state: Option<Option<Option<Playback>>>, _| {
        let Some(mut playback) = state.flatten().flatten() else {
            return ((), Some(None));
        };
        let now = cx.background_executor().now();
        if let Some(resumed) = playback.resumed_at.take() {
            let suspended_at = playback
                .slot
                .and_then(|slot| AnimationScheduler::take_suspended_at(window_id, slot, cx));
            let end = suspended_at.map_or(now, |paused| paused.min(now));
            playback.elapsed = playback.elapsed.saturating_add(end.saturating_duration_since(resumed));
        }
        if let Some(slot) = playback.slot {
            AnimationScheduler::cancel(window_id, slot, cx);
        }
        ((), Some(Some(playback)))
    });
}

enum AnimatedSource {
    Ready(Arc<RenderImage>),
    Lazy(ImageSource),
}

pub(crate) struct AnimatedImage {
    id: ElementId,
    source: AnimatedSource,
    fit: ObjectFit,
    radius: Pixels,
    playing: Option<bool>,
}

pub(crate) fn animated_image(
    id: impl Into<ElementId>,
    image: Arc<RenderImage>,
    fit: ObjectFit,
    radius: Pixels,
    playing: bool,
) -> AnimatedImage {
    AnimatedImage {
        id: id.into(),
        source: AnimatedSource::Ready(image),
        fit,
        radius,
        playing: Some(playing),
    }
}

impl Element for AnimatedImage {
    type RequestLayoutState = ();
    type PrepaintState = Option<(Arc<RenderImage>, usize)>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let visible = visible_in_window(bounds, window);
        let image = match &self.source {
            AnimatedSource::Ready(image) => Some(image.clone()),
            AnimatedSource::Lazy(ImageSource::Render(image)) => Some(image.clone()),
            AnimatedSource::Lazy(ImageSource::Custom(loader)) if visible => {
                loader(window, cx).and_then(Result::ok)
            }
            AnimatedSource::Lazy(_) => None,
        };
        let Some(image) = image else {
            cancel_element_playback(global_id, window, cx);
            return None;
        };
        let frame_count = image.frame_count();
        if frame_count == 0 {
            cancel_element_playback(global_id, window, cx);
            return None;
        }
        if frame_count == 1 {
            cancel_element_playback(global_id, window, cx);
            return visible.then_some((image, 0));
        }
        let playing = self.playing.unwrap_or_else(|| !cx.reduce_motion());
        let wants_play = playing && visible;
        let window_active = is_window_running(window, cx);
        let active = wants_play && window_active;
        let window_id = window.window_handle().window_id();
        let now = AnimationScheduler::frame_now(window, cx);
        let frame = window.with_optional_element_state(
            global_id,
            |state: Option<Option<Option<Playback>>>, window| {
                let has_id = state.is_some();
                let mut playback = state.flatten().flatten().unwrap_or_default();
                let suspended_at = playback
                    .slot
                    .and_then(|slot| AnimationScheduler::take_suspended_at(window_id, slot, cx));
                let (frame, remaining) = playback.advance(&image, active, now, suspended_at);
                if has_id {
                    if wants_play {
                        let slot = *playback
                            .slot
                            .get_or_insert_with(|| AnimationScheduler::allocate_slot(cx));
                        let deadline = remaining.map(|delay| now + delay);
                        AnimationScheduler::schedule(
                            window,
                            slot,
                            Arc::downgrade(&playback.token),
                            deadline,
                            now,
                            cx,
                        );
                    } else if let Some(slot) = playback.slot {
                        AnimationScheduler::cancel(window_id, slot, cx);
                    }
                }
                (frame, has_id.then_some(Some(playback)))
            },
        );
        visible.then_some((image, frame))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        state: &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        let Some((image, frame)) = state else {
            return;
        };
        let image_bounds = self.fit.get_bounds(bounds, image.size(*frame));
        let _ =
            window.paint_image(bounds, image_bounds, self.radius.into(), image.clone(), *frame, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::{Context, TestAppContext, TestDispatcher, VisualTestContext, WindowVisibility, div};
    use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};

    fn gif(frames: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        GifEncoder::new(&mut bytes)
            .encode_frames((0..frames).map(|index| {
                Frame::from_parts(
                    RgbaImage::from_pixel(1, 1, Rgba([255, 0, index as u8, 255])),
                    0,
                    0,
                    Delay::from_numer_denom_ms(if index == 0 { 40 } else { 80 }, 1),
                )
            }))
            .unwrap();
        bytes
    }

    fn animation_with_delays(delays_ms: &[u32]) -> Arc<RenderImage> {
        Arc::new(RenderImage::new(
            delays_ms
                .iter()
                .enumerate()
                .map(|(index, &ms)| {
                    Frame::from_parts(
                        RgbaImage::from_pixel(4, 4, Rgba([index as u8, 128, 255, 255])),
                        0,
                        0,
                        Delay::from_numer_denom_ms(ms, 1),
                    )
                })
                .collect::<Vec<_>>(),
        ))
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn has_frame(cx: &mut VisualTestContext, image: &RenderImage, frame: usize) -> bool {
        let id = image.id;
        cx.update(|window, _| window.has_image_frame_atlas_entry(id, frame))
    }

    fn next_frame_callbacks(cx: &mut VisualTestContext) -> usize {
        cx.update(|window, cx| window.simulate_next_frame(cx))
    }

    fn window_id(cx: &mut VisualTestContext) -> WindowId {
        cx.update(|window, _| window.window_handle().window_id())
    }

    fn has_armed_timer(cx: &mut VisualTestContext) -> bool {
        let id = window_id(cx);
        cx.update(|_, cx| AnimationScheduler::has_armed_timer(id, cx))
    }

    fn observe_notifies<T: 'static>(entity: &Entity<T>, cx: &mut VisualTestContext) -> Rc<Cell<usize>> {
        let count = Rc::new(Cell::new(0));
        cx.update({
            let entity = entity.clone();
            let count = count.clone();
            move |_, cx| {
                cx.observe(&entity, move |_, _| count.set(count.get() + 1)).detach();
            }
        });
        count
    }

    struct SingleHost {
        image: Option<Arc<RenderImage>>,
        playing: bool,
        top: Pixels,
        clip_height: Option<Pixels>,
    }

    impl Render for SingleHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let content = self.image.as_ref().map(|image| {
                div()
                    .absolute()
                    .top(self.top)
                    .left(px(0.))
                    .size(px(32.))
                    .child(animated_image(
                        "single-emote",
                        image.clone(),
                        ObjectFit::Contain,
                        px(0.),
                        self.playing,
                    ))
            });
            let mut root = div().relative().size_full();
            if let Some(height) = self.clip_height {
                root =
                    root.child(div().relative().w_full().h(height).overflow_hidden().children(content));
            } else {
                root = root.children(content);
            }
            root
        }
    }

    struct ChildEmoteView {
        id: &'static str,
        image: Arc<RenderImage>,
        playing: bool,
    }

    impl Render for ChildEmoteView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size(px(32.)).child(animated_image(
                self.id,
                self.image.clone(),
                ObjectFit::Contain,
                px(0.),
                self.playing,
            ))
        }
    }

    struct DualViewHost {
        first: Entity<ChildEmoteView>,
        second: Entity<ChildEmoteView>,
    }

    impl Render for DualViewHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .child(self.first.clone())
                .child(self.second.clone())
        }
    }

    struct InlineEmoteHost {
        image: Arc<RenderImage>,
        top: Pixels,
        use_custom: bool,
    }

    impl Render for InlineEmoteHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let source = if self.use_custom {
                let image = self.image.clone();
                ImageSource::Custom(Arc::new(move |_, _| Some(Ok(image.clone()))))
            } else {
                ImageSource::Render(self.image.clone())
            };
            div().relative().size_full().child(
                div()
                    .absolute()
                    .top(self.top)
                    .left(px(0.))
                    .size(px(32.))
                    .child(inline_image("inline-test", source)),
            )
        }
    }

    #[test]
    fn animated_emotes_preserve_delays_and_use_bgra_pixels() {
        let image = decode(&gif(2)).unwrap();
        assert_eq!(image.frame_count(), 2);
        assert_eq!(image.as_bytes(0).unwrap(), [0, 0, 255, 255]);
        for (ms, frame) in [(0, 0), (39, 0), (40, 1), (119, 1), (120, 0), (280, 1)] {
            assert_eq!(frame_at(&image, Duration::from_millis(ms)), frame);
        }
    }

    #[test]
    fn static_webp_emotes_decode_and_scale_to_bgra() {
        let pixels = RgbaImage::from_pixel(256, 128, Rgba([255, 0, 0, 255]));
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(pixels)
            .write_to(&mut bytes, ImageFormat::WebP)
            .unwrap();
        let image = decode(&bytes.into_inner()).unwrap();
        assert_eq!(image.frame_count(), 1);
        let size = image.size(0);
        assert_eq!((u32::from(size.width), u32::from(size.height)), (128, 64));
        assert_eq!(&image.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
    }

    #[test]
    fn invalid_images_fall_back_and_oversized_animations_keep_only_the_first_frame() {
        assert!(decode(b"broken").is_none());
        assert_eq!(decode(&gif(LIMITS.frames + 1)).unwrap().frame_count(), 1);
    }

    #[test]
    fn playback_clock_pauses_in_place_and_resumes_without_jumping() {
        let image = decode(&gif(2)).unwrap();
        let start = Instant::now();
        let mut playback = Playback::default();
        assert_eq!(playback.advance(&image, false, start, None), (0, None));
        assert_eq!(
            playback.advance(&image, false, start + Duration::from_secs(5), None),
            (0, None)
        );
        assert_eq!(
            playback.advance(&image, true, start + Duration::from_secs(5), None),
            (0, Some(Duration::from_millis(40)))
        );
        assert_eq!(
            playback.advance(&image, false, start + Duration::from_millis(5050), None),
            (1, None)
        );
        assert_eq!(
            playback.advance(&image, false, start + Duration::from_secs(10), None),
            (1, None)
        );
        assert_eq!(
            playback.advance(&image, true, start + Duration::from_secs(10), None),
            (1, Some(Duration::from_millis(70)))
        );
        assert_eq!(
            playback.advance(&image, true, start + Duration::from_millis(10080), None),
            (0, Some(Duration::from_millis(30)))
        );
    }

    #[test]
    fn animated_image_waits_for_frame_delay_instead_of_requesting_immediate_vsync() {
        let clock = TestDispatcher::new(0);
        let mut app = TestAppContext::build(clock.clone(), None);
        let image = animation_with_delays(&[100, 200]);
        let (view, cx) = app.add_window_view({
            let image = image.clone();
            move |window, _| {
                window.activate_window();
                SingleHost {
                    image: Some(image),
                    playing: true,
                    top: px(0.),
                    clip_height: None,
                }
            }
        });
        let notifies = observe_notifies(&view, cx);

        draw(cx);
        assert_eq!(next_frame_callbacks(cx), 0);
        assert!(has_armed_timer(cx));
        assert!(has_frame(cx, &image, 0));
        assert!(!has_frame(cx, &image, 1));
        let before = notifies.get();

        clock.advance_clock(Duration::from_millis(50));
        clock.run_until_parked();
        assert_eq!(notifies.get(), before);
        assert_eq!(next_frame_callbacks(cx), 0);

        clock.advance_clock(Duration::from_millis(50));
        clock.run_until_parked();
        assert_eq!(notifies.get(), before + 1);
        draw(cx);
        assert!(has_frame(cx, &image, 1));
        assert_eq!(next_frame_callbacks(cx), 0);

        let after_second = notifies.get();
        clock.advance_clock(Duration::from_millis(190));
        clock.run_until_parked();
        assert_eq!(notifies.get(), after_second);

        clock.advance_clock(Duration::from_millis(10));
        clock.run_until_parked();
        assert_eq!(notifies.get(), after_second + 1);
        draw(cx);
        assert_eq!(next_frame_callbacks(cx), 0);
    }

    #[test]
    fn multiple_animated_images_coalesce_wakeups_to_earliest_deadline() {
        let clock = TestDispatcher::new(0);
        let mut app = TestAppContext::build(clock.clone(), None);
        let slow = animation_with_delays(&[200, 200]);
        let fast = animation_with_delays(&[60, 180]);
        let (view, cx) = app.add_window_view({
            let slow = slow.clone();
            let fast = fast.clone();
            move |window, cx| {
                window.activate_window();
                let first = cx.new(|_| ChildEmoteView { id: "slow-emote", image: slow, playing: true });
                let second = cx.new(|_| ChildEmoteView { id: "fast-emote", image: fast, playing: true });
                DualViewHost { first, second }
            }
        });
        let (slow_view, fast_view) =
            view.read_with(cx, |host, _| (host.first.clone(), host.second.clone()));
        let slow_notifies = observe_notifies(&slow_view, cx);
        let fast_notifies = observe_notifies(&fast_view, cx);

        let start = cx.update(|_, cx| cx.background_executor().now());
        draw(cx);
        assert_eq!(next_frame_callbacks(cx), 0);
        let id = window_id(cx);
        assert_eq!(
            cx.update(|_, cx| AnimationScheduler::armed_deadline(id, cx)),
            Some(start + Duration::from_millis(60))
        );
        assert_eq!(
            cx.update(|_, cx| cx.global::<AnimationScheduler>().windows[&id].generation),
            1
        );
        let initial_slow = slow_notifies.get();
        let initial_fast = fast_notifies.get();

        clock.advance_clock(Duration::from_millis(50));
        clock.run_until_parked();
        assert_eq!(slow_notifies.get(), initial_slow);
        assert_eq!(fast_notifies.get(), initial_fast);

        clock.advance_clock(Duration::from_millis(10));
        clock.run_until_parked();
        assert_eq!(fast_notifies.get(), initial_fast + 1);
        assert_eq!(slow_notifies.get(), initial_slow);
        assert_eq!(
            cx.update(|_, cx| AnimationScheduler::armed_deadline(id, cx)),
            Some(start + Duration::from_millis(200))
        );
        draw(cx);
        assert!(has_frame(cx, &fast, 1));
        assert!(!has_frame(cx, &slow, 1));

        clock.advance_clock(Duration::from_millis(130));
        clock.run_until_parked();
        assert_eq!(slow_notifies.get(), initial_slow);
        assert_eq!(fast_notifies.get(), initial_fast + 1);

        clock.advance_clock(Duration::from_millis(10));
        clock.run_until_parked();
        assert_eq!(slow_notifies.get(), initial_slow + 1);
        assert_eq!(fast_notifies.get(), initial_fast + 1);
        draw(cx);
        assert!(has_frame(cx, &slow, 1));

        fast_view.update(cx, |child, cx| {
            child.playing = false;
            cx.notify();
        });
        draw(cx);
        assert_eq!(
            cx.update(|_, cx| AnimationScheduler::armed_deadline(id, cx)),
            Some(start + Duration::from_millis(400))
        );
    }

    #[test]
    fn offscreen_clipped_and_paused_animated_images_schedule_zero_wakeups() {
        let clock = TestDispatcher::new(0);
        let mut app = TestAppContext::build(clock.clone(), None);
        let image = animation_with_delays(&[80, 80]);
        let (view, cx) = app.add_window_view({
            let image = image.clone();
            move |window, _| {
                window.activate_window();
                SingleHost {
                    image: Some(image),
                    playing: true,
                    top: px(2000.),
                    clip_height: None,
                }
            }
        });
        let notifies = observe_notifies(&view, cx);

        draw(cx);
        assert_eq!(next_frame_callbacks(cx), 0);
        assert!(!has_armed_timer(cx));
        assert!(!has_frame(cx, &image, 0));

        view.update(cx, |host, cx| {
            host.top = px(120.);
            host.clip_height = Some(px(80.));
            cx.notify();
        });
        draw(cx);
        assert_eq!(next_frame_callbacks(cx), 0);
        assert!(!has_armed_timer(cx));

        view.update(cx, |host, cx| {
            host.top = px(0.);
            host.clip_height = None;
            host.playing = false;
            cx.notify();
        });
        draw(cx);
        assert!(has_frame(cx, &image, 0));
        assert!(!has_frame(cx, &image, 1));
        assert_eq!(next_frame_callbacks(cx), 0);
        assert!(!has_armed_timer(cx));

        let before_idle = notifies.get();
        clock.advance_clock(Duration::from_secs(1));
        clock.run_until_parked();
        assert_eq!(notifies.get(), before_idle);

        view.update(cx, |host, cx| {
            host.playing = true;
            cx.notify();
        });
        draw(cx);
        assert!(has_armed_timer(cx));
        clock.advance_clock(Duration::from_millis(80));
        clock.run_until_parked();
        draw(cx);
        assert!(has_frame(cx, &image, 1));

        view.update(cx, |host, cx| {
            host.top = px(2000.);
            cx.notify();
        });
        draw(cx);
        assert_eq!(next_frame_callbacks(cx), 0);
        assert!(!has_armed_timer(cx));
        let after_scroll_out = notifies.get();
        clock.advance_clock(Duration::from_secs(1));
        clock.run_until_parked();
        assert_eq!(notifies.get(), after_scroll_out);
    }

    #[test]
    fn window_visibility_deactivation_unmount_and_close_stop_timers_cleanly() {
        let clock = TestDispatcher::new(0);
        let mut app = TestAppContext::build(clock.clone(), None);
        let image = animation_with_delays(&[100, 100]);
        let (view, cx) = app.add_window_view({
            let image = image.clone();
            move |window, _| {
                window.activate_window();
                SingleHost {
                    image: Some(image),
                    playing: true,
                    top: px(0.),
                    clip_height: None,
                }
            }
        });
        let notifies = observe_notifies(&view, cx);
        let id = window_id(cx);

        draw(cx);
        assert!(has_armed_timer(cx));
        clock.advance_clock(Duration::from_millis(30));
        clock.run_until_parked();

        cx.simulate_visibility_change(WindowVisibility::Hidden);
        assert!(!has_armed_timer(cx));

        let while_hidden = notifies.get();
        clock.advance_clock(Duration::from_secs(5));
        clock.run_until_parked();
        assert_eq!(notifies.get(), while_hidden);
        assert!(!has_frame(cx, &image, 1));

        cx.simulate_visibility_change(WindowVisibility::Visible);
        assert_eq!(notifies.get(), while_hidden + 1);
        draw(cx);
        assert!(!has_frame(cx, &image, 1));
        assert!(has_armed_timer(cx));

        let after_resume = notifies.get();
        clock.advance_clock(Duration::from_millis(60));
        clock.run_until_parked();
        assert_eq!(notifies.get(), after_resume);

        clock.advance_clock(Duration::from_millis(10));
        clock.run_until_parked();
        assert_eq!(notifies.get(), after_resume + 1);
        draw(cx);
        assert!(has_frame(cx, &image, 1));

        cx.deactivate_window();
        assert!(!has_armed_timer(cx));
        let while_inactive = notifies.get();
        clock.advance_clock(Duration::from_secs(2));
        clock.run_until_parked();
        assert_eq!(notifies.get(), while_inactive);

        cx.update(|window, _| window.activate_window());
        clock.run_until_parked();
        draw(cx);
        assert!(has_armed_timer(cx));

        view.update(cx, |host, cx| {
            host.image = None;
            cx.notify();
        });
        draw(cx);
        let after_unmount = notifies.get();
        clock.advance_clock(Duration::from_secs(1));
        clock.run_until_parked();
        assert_eq!(notifies.get(), after_unmount);
        assert!(!has_armed_timer(cx));

        view.update(cx, |host, cx| {
            host.image = Some(image.clone());
            cx.notify();
        });
        draw(cx);
        assert!(has_armed_timer(cx));
        cx.update(|window, _| window.remove_window());
        clock.run_until_parked();
        assert!(!app.read(|cx| AnimationScheduler::tracks_window(id, cx)));
    }

    #[test]
    fn short_delays_clamp_and_inline_image_uses_frame_delay_scheduling() {
        let clock = TestDispatcher::new(0);
        let mut app = TestAppContext::build(clock.clone(), None);
        app.update(|cx| cx.set_reduce_motion(false));
        let image = animation_with_delays(&[5, 60]);
        let (view, cx) = app.add_window_view({
            let image = image.clone();
            move |window, _| {
                window.activate_window();
                InlineEmoteHost { image, top: px(0.), use_custom: true }
            }
        });
        let notifies = observe_notifies(&view, cx);

        draw(cx);
        assert_eq!(next_frame_callbacks(cx), 0);
        assert!(has_armed_timer(cx));
        assert!(has_frame(cx, &image, 0));
        assert!(!has_frame(cx, &image, 1));

        let before = notifies.get();
        clock.advance_clock(Duration::from_millis(15));
        clock.run_until_parked();
        assert_eq!(notifies.get(), before);

        clock.advance_clock(Duration::from_millis(5));
        clock.run_until_parked();
        assert_eq!(notifies.get(), before + 1);
        draw(cx);
        assert!(has_frame(cx, &image, 1));

        view.update(cx, |host, cx| {
            host.top = px(2000.);
            host.use_custom = false;
            cx.notify();
        });
        draw(cx);
        assert!(!has_armed_timer(cx));

        view.update(cx, |host, cx| {
            host.top = px(0.);
            cx.set_reduce_motion(true);
            cx.notify();
        });
        draw(cx);
        assert!(!has_armed_timer(cx));

        let static_image = animation_with_delays(&[100]);
        view.update(cx, |host, cx| {
            host.image = static_image.clone();
            cx.set_reduce_motion(false);
            cx.notify();
        });
        draw(cx);
        assert!(has_frame(cx, &static_image, 0));
        assert!(!has_armed_timer(cx));
    }

    #[cfg(feature = "memory-soak")]
    #[test]
    fn probe_window_active_drives_visible_animation_even_when_unfocused() {
        let clock = TestDispatcher::new(0);
        let mut app = TestAppContext::build(clock.clone(), None);
        let image = probe_animation(200, 4);
        let (view, cx) = app.add_window_view({
            let image = image.clone();
            move |window, cx| {
                set_probe_window_active(window, true, cx);
                SingleHost {
                    image: Some(image),
                    playing: true,
                    top: px(0.),
                    clip_height: None,
                }
            }
        });
        let notifies = observe_notifies(&view, cx);
        draw(cx);
        assert!(has_armed_timer(cx));
        let before = notifies.get();
        clock.advance_clock(Duration::from_millis(200));
        clock.run_until_parked();
        assert_eq!(notifies.get(), before + 1);
    }
}
