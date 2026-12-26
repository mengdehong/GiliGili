mod heat;

use ui_core::network::{Priority, ReadExecutor};
use std::{cell::Cell, num::NonZeroU64, rc::Rc, sync::Arc};

use gpui_kit::{
    App, Bounds, Context, DispatchPhase, Div, HitboxBehavior, IntoElement, MouseExitEvent,
    MouseMoveEvent, Pixels, Subscription, Window, canvas,
    component::{
        button::Button,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div, fill, point,
    prelude::*,
    px, rgb, size,
};
use ui_kit::ui::{
    Palette,
    player::vod,
    sprite_preview::SpritePreview,
    theme::player as color,
};

use app_core::{
    Application,
    links::Bvid,
    segments::Behavior,
    timeline::{Chapter, Heatmap, Storyboard, TimeRange},
};

use media_core::playback::Status;

use super::{
    DetailView,
    progress::{ProgressViews, STRIP_INSET},
    segments::SegmentMarker,
    timestamp,
};
use heat::HeatLayer;

#[derive(Default)]
pub(super) struct Timeline {
    video: Option<(Bvid, NonZeroU64)>,
    heat: Option<Rc<HeatLayer>>,
    pub(super) chapters: Arc<[Chapter]>,
    requests: Vec<gpui_kit::Task<()>>,
    deferred: Option<Rc<DeferredMetadata>>,
}

struct DeferredMetadata {
    aid: Option<NonZeroU64>,
    scheduled: Cell<bool>,
}

impl Timeline {
    fn take_deferred(
        &mut self,
        expected: Option<&Rc<DeferredMetadata>>,
    ) -> Option<Rc<DeferredMetadata>> {
        self.deferred
            .take_if(|pending| expected.is_none_or(|expected| Rc::ptr_eq(pending, expected)))
    }
}

pub(super) fn chapter_at(chapters: &[Chapter], seconds: f64) -> Option<usize> {
    let end = chapters.partition_point(|chapter| chapter.start <= seconds);
    chapters[..end].iter().rposition(|chapter| seconds < chapter.end)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Appearance {
    #[default]
    Standard,
    Dock {
        hovered: bool,
    },
}

impl Appearance {
    fn for_state(docked: bool, hovered: bool) -> Self {
        if docked {
            Self::Dock { hovered }
        } else {
            Self::Standard
        }
    }

    fn wave_bottom(self) -> f32 {
        match self {
            Self::Standard => vod::WAVE_BOTTOM,
            Self::Dock { .. } => vod::RAIL_TOP,
        }
    }

    fn layer_bounds(self, wave: bool) -> (f32, f32) {
        let height = match (self, wave) {
            (Self::Standard, false) => return (vod::WATCHED_TOP, vod::WATCHED_HEIGHT),
            (Self::Standard, true) => return (vod::WAVE_TOP, vod::WAVE_HEIGHT),
            (Self::Dock { .. }, false) => vod::WATCHED_HEIGHT,
            (Self::Dock { hovered: false }, true) => 11.,
            (Self::Dock { hovered: true }, true) => 19.,
        };
        (self.wave_bottom() - height, height)
    }

    fn heat_finish(self) -> heat::Finish {
        match self {
            Self::Standard => heat::Finish::Standard,
            Self::Dock { .. } => heat::Finish::Dock,
        }
    }
}

#[derive(Default)]
pub(super) struct WatchedLayer {
    duration: f64,
    wave: Option<Rc<HeatLayer>>,
    ranges: Rc<[TimeRange]>,
    accent: u32,
    docked: bool,
    hovered: bool,
}

impl WatchedLayer {
    fn appearance(&self) -> Appearance {
        Appearance::for_state(self.docked, self.hovered)
    }

    pub(super) fn set_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.hovered == hovered {
            return;
        }
        let previous = self.appearance();
        self.hovered = hovered;
        if previous != self.appearance() {
            cx.notify();
        }
    }

    pub(super) fn sync(
        &mut self,
        detail: &DetailView,
        window: &mut Window,
        duration: f64,
        accent: u32,
        seconds_per_pixel: f64,
        cx: &mut Context<Self>,
    ) {
        let ranges = detail.watched_ranges(cx);
        let docked = detail.is_player_fullscreen(window) && !detail.media.audio_only;
        let current_appearance = self.appearance();
        let next_appearance = Appearance::for_state(docked, self.hovered);
        let same_wave = match (&self.wave, &detail.timeline.heat) {
            (Some(current), Some(next)) => Rc::ptr_eq(current, next),
            (None, None) => true,
            _ => false,
        };
        if same_wave
            && self.duration == duration
            && self.accent == accent
            && current_appearance == next_appearance
            && !ranges_moved(&self.ranges, ranges, seconds_per_pixel)
        {
            return;
        }
        let resized = current_appearance != next_appearance
            || self.wave.is_some() != detail.timeline.heat.is_some()
            || (self.duration > 0.) != (duration > 0.);
        self.duration = duration;
        self.wave = detail.timeline.heat.clone();
        if self.ranges.as_ref() != ranges {
            self.ranges = Rc::from(ranges);
        }
        self.accent = accent;
        self.docked = docked;
        if resized || !window.repaint_region(cx.entity_id()) {
            cx.notify();
        }
    }
}

impl Render for WatchedLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let duration = self.duration;
        div()
            .absolute()
            .w_full()
            .when(duration.is_finite() && duration > 0., |layer| {
                let (top, height) = self.appearance().layer_bounds(self.wave.is_some());
                let view = cx.weak_entity();
                layer.top(px(top)).h(px(height)).child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, (), window, cx| {
                            window.paint_region(bounds, cx, move |window, cx| {
                                let Some(view) = view.upgrade() else { return false };
                                let layer = view.read(cx);
                                let accent = rgb(layer.accent);
                                let finish = layer.appearance().heat_finish();
                                match &layer.wave {
                                    Some(wave) => wave.paint(
                                        bounds,
                                        layer.duration,
                                        &layer.ranges,
                                        accent,
                                        finish,
                                        window,
                                    ),
                                    None => heat::paint_flat(
                                        bounds,
                                        layer.duration,
                                        &layer.ranges,
                                        accent,
                                        finish,
                                        window,
                                    ),
                                }
                                false
                            });
                        },
                    )
                    .size_full(),
                )
            })
    }
}

fn ranges_moved(previous: &[TimeRange], next: &[TimeRange], seconds_per_pixel: f64) -> bool {
    let edge_moved = |a: f64, b: f64| a != b && (a - b).abs() >= seconds_per_pixel;
    previous.len() != next.len()
        || previous
            .iter()
            .zip(next)
            .any(|(a, b)| edge_moved(a.start(), b.start()) || edge_moved(a.end(), b.end()))
}

#[cfg(test)]
#[test]
fn watched_layers_accumulate_changes_until_an_edge_moves_one_pixel() {
    let previous = [TimeRange::new(10., 20.).unwrap()];
    let subpixel = [TimeRange::new(10., 20.75).unwrap()];
    let pixel = [TimeRange::new(10., 21.).unwrap()];
    assert!(!ranges_moved(&previous, &subpixel, 1.));
    assert!(ranges_moved(&previous, &pixel, 1.));
    assert!(ranges_moved(&previous, &[], 1.));
}

#[cfg(test)]
#[test]
fn dock_wave_grows_upward_from_the_rail_without_moving_the_seam() {
    let (idle_top, idle_height) = (Appearance::Dock { hovered: false }).layer_bounds(true);
    let (hover_top, hover_height) = (Appearance::Dock { hovered: true }).layer_bounds(true);
    let (flat_top, flat_height) = (Appearance::Dock { hovered: true }).layer_bounds(false);
    assert_eq!(idle_top + idle_height, vod::RAIL_TOP);
    assert_eq!(hover_top + hover_height, vod::RAIL_TOP);
    assert_eq!(flat_top + flat_height, vod::RAIL_TOP);
    assert!(hover_height > idle_height);
}

enum Metadata {
    Heat(Heatmap),
    Chapters(Vec<Chapter>),
    Storyboard(Storyboard),
}

#[derive(Clone, Copy, PartialEq)]
struct Hover {
    fraction: f32,
    width: Pixels,
}

pub(super) struct TimelinePreview {
    hover: Option<Hover>,
    drag: Option<f32>,
    drag_width: Pixels,
    duration: f64,
    chapters: Arc<[Chapter]>,
    segments: Rc<[SegmentMarker]>,
    preview: Option<SpritePreview>,
    visible: bool,
    border: u32,
    surface: u32,
    ink: u32,
    _release: Subscription,
}

impl TimelinePreview {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let release = cx.on_release(|view: &mut Self, cx| view.release_sprite(cx));
        Self {
            hover: None,
            drag: None,
            drag_width: px(0.),
            duration: 0.,
            chapters: Arc::default(),
            segments: Rc::default(),
            preview: None,
            visible: false,
            border: 0,
            surface: 0,
            ink: color::INK,
            _release: release,
        }
    }

    pub(super) fn is_active(&self) -> bool {
        self.hover.is_some() || self.drag.is_some()
    }

    fn active_position(&self) -> Option<(f32, Pixels)> {
        if let Some(fraction) = self.drag {
            let width = self
                .hover
                .map(|hover| hover.width)
                .filter(|&width| width > px(0.))
                .unwrap_or(self.drag_width);
            return (width > px(0.)).then_some((fraction, width));
        }
        let hover = self.hover?;
        (hover.width > px(0.)).then_some((hover.fraction, hover.width))
    }

    fn release_sprite(&mut self, cx: &mut App) {
        if let Some(preview) = self.preview.take() {
            preview.release(cx);
        }
    }

    fn seek_sprite(&mut self, cx: &mut Context<Self>) {
        if !self.duration.is_finite() || self.duration <= 0. {
            return;
        }
        let Some((fraction, _)) = self.active_position() else {
            return;
        };
        if let Some(preview) = &mut self.preview {
            preview.seek(f64::from(fraction) * self.duration, cx, |view| view.preview.as_mut());
        }
    }

    fn set_hover(&mut self, hover: Option<Hover>, cx: &mut Context<Self>) -> bool {
        let was_active = self.is_active();
        if let Some(hover) = hover
            && hover.width > px(0.)
        {
            self.drag_width = hover.width;
        }
        if self.hover == hover {
            return false;
        }
        let previous = self.active_position();
        self.hover = hover;
        if self.active_position() != previous {
            self.seek_sprite(cx);
            if self.visible {
                cx.notify();
            }
        }
        was_active != self.is_active()
    }

    fn set_drag(&mut self, drag: Option<f32>, width: Pixels, cx: &mut Context<Self>) -> bool {
        let was_active = self.is_active();
        let previous = self.active_position();
        if width > px(0.) {
            self.drag_width = width;
        }
        self.drag = drag.map(|fraction| fraction.clamp(0., 1.));
        if self.active_position() != previous {
            self.seek_sprite(cx);
            if self.visible {
                cx.notify();
            }
        }
        was_active != self.is_active()
    }

    pub(super) fn clear_hover_if_idle(&mut self, cx: &mut Context<Self>) -> bool {
        if self.drag.is_some() || self.hover.is_none() {
            return false;
        }
        self.hover = None;
        if self.visible {
            cx.notify();
        }
        true
    }

    pub(super) fn set_duration(&mut self, duration: f64, cx: &mut Context<Self>) {
        if self.duration == duration {
            return;
        }
        self.duration = duration;
        self.seek_sprite(cx);
        if self.visible && self.active_position().is_some() {
            cx.notify();
        }
    }

    fn set_chapters(&mut self, chapters: Arc<[Chapter]>, cx: &mut Context<Self>) {
        self.chapters = chapters;
        if self.visible && self.active_position().is_some() {
            cx.notify();
        }
    }

    fn set_storyboard(&mut self, storyboard: Storyboard, cx: &mut Context<Self>) {
        self.release_sprite(cx);
        self.preview = Some(SpritePreview::new(storyboard));
        self.seek_sprite(cx);
        if self.visible && self.active_position().is_some() {
            cx.notify();
        }
    }

    fn clear(&mut self, cx: &mut Context<Self>) -> bool {
        let was_active = self.is_active();
        self.release_sprite(cx);
        self.hover = None;
        self.drag = None;
        self.duration = 0.;
        self.chapters = Arc::default();
        self.segments = Rc::default();
        if was_active && self.visible {
            cx.notify();
        }
        was_active
    }

    fn sync_context(
        &mut self,
        duration: f64,
        chapters: Arc<[Chapter]>,
        segments: Rc<[SegmentMarker]>,
        visible: bool,
        palette: Palette,
    ) {
        self.duration = duration;
        self.chapters = chapters;
        self.segments = segments;
        self.visible = visible;
        self.border = palette.border;
        self.surface = palette.surface;
        self.ink = palette.ink;
    }

    fn caption_at(&self, position: f64) -> String {
        let mut caption = timestamp(position);
        if let Some(index) = chapter_at(&self.chapters, position) {
            let chapter = &self.chapters[index];
            caption.push_str(" · ");
            caption.push_str(&chapter.title);
        }
        if let Some(segment) = self.segments.iter().find(|segment| match segment.behavior {
            Behavior::Skip(interval) | Behavior::Mute(interval) => interval.contains(position),
            Behavior::Poi(point) => (position - point).abs() < self.duration * 0.005,
            Behavior::Full => false,
        }) {
            caption.push_str(" · ");
            caption.push_str(segment.label);
        }
        caption
    }

    fn preview_card(&self) -> Option<Div> {
        if !self.visible || !self.duration.is_finite() || self.duration <= 0. {
            return None;
        }
        let (fraction, bar_width) = self.active_position()?;
        let position = f64::from(fraction) * self.duration;
        let caption = self.caption_at(position);
        let width = px(160.).min(bar_width);
        let left = (bar_width * fraction - width * 0.5).clamp(px(0.), bar_width - width);
        let picture = self
            .preview
            .as_ref()
            .and_then(|preview| preview.picture(position, None));
        Some(
            div()
                .absolute()
                .bottom_full()
                .left(px(STRIP_INSET) + left)
                .mb_1()
                .w(width)
                .overflow_hidden()
                .rounded_md()
                .border_1()
                .border_color(rgb(self.border))
                .bg(rgb(self.surface))
                .shadow_md()
                .children(picture)
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .text_color(rgb(self.ink))
                        .truncate()
                        .child(caption),
                ),
        )
    }
}

impl Render for TimelinePreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.preview_card()
            .unwrap_or_else(|| div().absolute().size_0())
    }
}

impl DetailView {
    pub(super) fn sync_timeline_preview_for_render(
        &self,
        status: Option<&Status>,
        fullscreen: bool,
        cx: &mut Context<Self>,
    ) {
        let duration = status.map_or(0., |status| status.duration);
        let docked = fullscreen && !self.media.audio_only;
        let visible = self.control_menu.active().is_none()
            && (!docked || !self.fullscreen_reaction_feedback_visible());
        let chapters = self.timeline.chapters.clone();
        let segments: Rc<[SegmentMarker]> = if duration.is_finite() && duration > 0. {
            self.segment_markers(duration).collect()
        } else {
            Rc::default()
        };
        let palette = self.palette.player();
        self.timeline_preview.update(cx, |preview, _| {
            preview.sync_context(duration, chapters, segments, visible, palette);
        });
    }

    #[cfg(feature = "memory-soak")]
    pub fn probe_timeline_hover(&mut self, fraction: Option<f32>, cx: &mut Context<Self>) {
        let width = {
            let slider_width = self.slider.read(cx).bounds().size.width;
            if slider_width > px(0.) {
                slider_width
            } else {
                px(self.controls.read(cx).width.max(400.))
            }
        };
        let hover = fraction.map(|fraction| Hover {
            fraction: fraction.clamp(0., 1.),
            width,
        });
        self.set_timeline_hover(hover, cx);
    }

    fn set_timeline_hover(&mut self, hover: Option<Hover>, cx: &mut Context<Self>) {
        if hover.is_some() && self.playback.is_active() {
            self.load_deferred_timeline(None, Priority::Interactive, cx);
        }
        let active_changed = self
            .timeline_preview
            .update(cx, |preview, cx| preview.set_hover(hover, cx));
        if active_changed {
            let active = self.timeline_preview.read(cx).is_active();
            self.sync_timeline_hover_layers(active, cx);
        }
    }

    pub(super) fn set_timeline_drag(&mut self, drag: Option<f32>, cx: &mut Context<Self>) {
        if drag.is_some() && self.playback.is_active() {
            self.load_deferred_timeline(None, Priority::Interactive, cx);
        }
        let width = self.slider.read(cx).bounds().size.width;
        let active_changed = self
            .timeline_preview
            .update(cx, |preview, cx| preview.set_drag(drag, width, cx));
        if active_changed {
            let active = self.timeline_preview.read(cx).is_active();
            self.sync_timeline_hover_layers(active, cx);
        }
    }

    fn sync_timeline_hover_layers(&self, hovered: bool, cx: &mut App) {
        self.controls.update(cx, |controls, cx| {
            controls.progress.set_hovered(hovered, cx);
        });
    }

    pub(super) fn load_cached_timeline(&mut self, cx: &mut Context<Self>) {
        let Some(cached) = self.mode.cached() else {
            return;
        };
        let key = cached.playlist.current();
        let video = (key.bvid.clone(), key.cid);
        let chapters: Arc<[Chapter]> = cached
            .info
            .chapters
            .iter()
            .filter(|chapter| chapter.start < chapter.end && !chapter.title.trim().is_empty())
            .map(|chapter| Chapter {
                start: chapter.start,
                end: chapter.end,
                title: chapter.title.clone(),
            })
            .collect();
        self.select_timeline(video, cx);
        self.timeline.chapters = chapters.clone();
        self.timeline_preview
            .update(cx, |preview, cx| preview.set_chapters(chapters, cx));
    }

    pub(super) fn load_timeline(
        &mut self,
        bvid: Bvid,
        cid: NonZeroU64,
        aid: Option<NonZeroU64>,
        cx: &mut Context<Self>,
    ) {
        self.select_timeline((bvid, cid), cx);
        self.timeline.deferred = Some(Rc::new(DeferredMetadata { aid, scheduled: Cell::new(false) }));
        if self.media.audio_only {
            self.load_deferred_timeline(None, Priority::Background, cx);
        }
    }

    pub(super) fn load_timeline_after_draw(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(pending) = self.timeline.deferred.clone() else {
            return;
        };
        if pending.scheduled.replace(true) {
            return;
        }
        let view = cx.weak_entity();
        ui_kit::ui::after_next_draw(window, move |_, cx| {
            let _ = view.update(cx, |view, cx| {
                view.load_deferred_timeline(Some(&pending), Priority::Background, cx)
            });
        });
    }

    fn load_deferred_timeline(
        &mut self,
        expected: Option<&Rc<DeferredMetadata>>,
        preview_priority: Priority,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.timeline.take_deferred(expected) else {
            return;
        };
        let identity = ui_core::feed::BrowseIdentity::playback(cx);
        self.request_timeline(cx, Priority::Interactive, move |api, bvid, cid| {
            api.timeline()
                .video_chapters(bvid, cid, identity.cookie(api).ok()?.as_ref())
                .ok()
                .map(Metadata::Chapters)
        });
        if let Some(aid) = pending.aid {
            self.request_timeline(cx, Priority::Background, move |api, bvid, cid| {
                api.timeline()
                    .video_heat(bvid, cid, aid)
                    .ok()
                    .flatten()
                    .map(Metadata::Heat)
            });
        }
        self.request_timeline(cx, preview_priority, move |api, bvid, cid| {
            api.timeline()
                .video_storyboard(bvid, cid, identity.cookie(api).ok()?.as_ref())
                .map(Metadata::Storyboard)
        });
    }

    fn select_timeline(&mut self, video: (Bvid, NonZeroU64), cx: &mut Context<Self>) {
        self.clear_timeline(cx);
        self.timeline.video = Some(video);
    }

    pub(super) fn clear_timeline(&mut self, cx: &mut Context<Self>) {
        self.timeline = Timeline::default();
        let active_changed = self
            .timeline_preview
            .update(cx, |preview, cx| preview.clear(cx));
        if active_changed {
            self.sync_timeline_hover_layers(false, cx);
        }
    }

    fn request_timeline(
        &mut self,
        cx: &mut Context<Self>,
        priority: Priority,
        fetch: impl FnOnce(&Application, &Bvid, NonZeroU64) -> Option<Metadata> + Send + 'static,
    ) {
        let Some((bvid, cid)) = self.timeline.video.clone() else {
            return;
        };
        let api = self.api.clone();
        self.timeline.requests.push(cx.spawn(async move |view, cx| {
            let data = cx
                .background_executor()
                .spawn_read(priority, async move { fetch(&api, &bvid, cid) })
                .await;
            let Some(data) = data else { return };
            let _ = view.update(cx, |view, cx| match data {
                Metadata::Heat(heat) => {
                    view.timeline.heat = Some(Rc::new(HeatLayer::new(heat)));
                    cx.notify();
                }
                Metadata::Chapters(chapters) => {
                    let chapters: Arc<[Chapter]> = chapters.into();
                    view.timeline.chapters = chapters.clone();
                    view.timeline_preview
                        .update(cx, |preview, cx| preview.set_chapters(chapters, cx));
                    cx.notify();
                }
                Metadata::Storyboard(storyboard) => {
                    view.timeline_preview
                        .update(cx, |preview, cx| preview.set_storyboard(storyboard, cx));
                }
            });
        }));
    }

    pub(super) fn timeline(
        &self,
        status: &Status,
        progress: &ProgressViews,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let duration = status.duration;
        progress.sync_watched(self, window, cx);
        let has_duration = duration.is_finite() && duration > 0.;
        let view = cx.weak_entity();
        let cursor = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let cancel = view.clone();
                ui_kit::ui::player::input::on_touch_drag_cancel(window, move |window, cx| {
                    let _ = cancel.update(cx, |view, cx| {
                        if let Some(active) = view.playback.active_mut()
                            && matches!(active.progress, super::Progress::Dragging(_))
                        {
                            let progress = &mut active.progress;
                            *progress = super::Progress::Following;
                            view.set_timeline_drag(None, cx);
                            view.sync_progress(true, window, cx);
                            view.refresh_controls(window, cx);
                            cx.notify();
                        }
                    });
                });
                let moving = view.clone();
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = view.update(cx, |view, cx| {
                            view.set_timeline_hover(None, cx);
                        });
                    }
                });
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let width = bounds.size.width;
                    let hover = (width > px(0.) && hitbox.is_hovered(window)).then(|| Hover {
                        fraction: ((event.position.x - bounds.left()) / width).clamp(0., 1.),
                        width,
                    });
                    let _ = moving.update(cx, |view, cx| {
                        view.set_timeline_hover(hover, cx);
                    });
                });
            },
        )
        .absolute()
        .size_full();

        let chapters = self.timeline.chapters.clone();
        let segments = self.segment_markers(duration).collect::<Vec<_>>();
        let marker = rgb(color::INK);
        let docked = self.is_player_fullscreen(window) && !self.media.audio_only;
        let wave_bottom = Appearance::for_state(docked, false).wave_bottom();
        div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .child(cursor)
            .child(progress.watched.clone())
            .when(has_duration && (!chapters.is_empty() || !segments.is_empty()), move |bar| {
                bar.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, (), window, _| {
                            for segment in &segments {
                                let [start, end] = segment.behavior.times(duration);
                                let x = bounds.left() + bounds.size.width * (start / duration) as f32;
                                let width =
                                    (bounds.size.width * ((end - start) / duration) as f32).max(px(2.));
                                let (y, height) = match segment.behavior {
                                    Behavior::Skip(_) | Behavior::Mute(_) => {
                                        (bounds.bottom() - px(3.), px(2.))
                                    }
                                    Behavior::Full => (bounds.top(), px(2.)),
                                    Behavior::Poi(_) => (bounds.bottom() - px(6.), px(6.)),
                                };
                                let left = x.min(bounds.right() - px(2.)).max(bounds.left());
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(left, y),
                                        size(width.min(bounds.right() - left), height),
                                    ),
                                    segment.color,
                                ));
                            }
                            for chapter in chapters.iter().filter(|chapter| chapter.start < duration) {
                                let x = bounds.left()
                                    + bounds.size.width * (chapter.start / duration) as f32;
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(x, bounds.bottom() - px(5.)),
                                        size(px(2.), px(5.)),
                                    ),
                                    marker,
                                ));
                            }
                        },
                    )
                    .absolute()
                    .top_0()
                    .w_full()
                    .h(px(wave_bottom)),
                )
            })
            .child(progress.track.clone())
    }

    pub(super) fn chapter_button(
        &self,
        status: &Status,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let duration = status.duration;
        let chapters = self.timeline.chapters.clone();
        if !chapters.iter().any(|chapter| chapter.start < duration) {
            return None;
        }
        let view = cx.weak_entity();
        let video = self.timeline.video.clone();
        Some(
            self.menu_row(Button::new("video-chapters").label("视频分段"), "list-video", None, cx)
                .dropdown_menu_with_anchor(gpui_kit::Anchor::TopCenter, move |mut menu, _, _| {
                    for chapter in chapters.iter().filter(|chapter| chapter.start < duration) {
                        let start = chapter.start;
                        let view = view.clone();
                        let video = video.clone();
                        menu = menu.item(
                            PopupMenuItem::new(format!("{} · {}", timestamp(start), chapter.title))
                                .on_click(move |_, window, cx| {
                                    let _ = view.update(cx, |view, cx| {
                                        if view.timeline.video == video {
                                            view.close_control_panel();
                                            view.seek_to(start);
                                            window.focus(&view.focus, cx);
                                            cx.notify();
                                        }
                                    });
                                }),
                        );
                    }
                    menu.max_h(px(300.)).scrollable(true)
                }),
        )
    }
}

#[cfg(test)]
#[test]
fn a_replaced_timeline_ignores_the_previous_frames_deferred_requests() {
    let previous = Rc::new(DeferredMetadata { aid: None, scheduled: Cell::new(true) });
    let current = Rc::new(DeferredMetadata {
        aid: Some(NonZeroU64::MIN),
        scheduled: Cell::new(false),
    });
    let mut timeline = Timeline {
        deferred: Some(current.clone()),
        ..Timeline::default()
    };
    assert!(timeline.take_deferred(Some(&previous)).is_none());
    let pending = timeline.take_deferred(Some(&current)).unwrap();
    assert_eq!(pending.aid, Some(NonZeroU64::MIN));
    assert!(timeline.take_deferred(Some(&current)).is_none());
}

#[cfg(test)]
#[test]
fn timeline_hover_consumes_pending_metadata_before_the_first_frame_callback() {
    let pending = Rc::new(DeferredMetadata { aid: None, scheduled: Cell::new(true) });
    let mut timeline = Timeline {
        deferred: Some(pending.clone()),
        ..Timeline::default()
    };
    assert!(timeline.take_deferred(None).is_some());
    assert!(timeline.take_deferred(Some(&pending)).is_none());
}

#[cfg(test)]
mod isolation_tests {
    use super::*;
    use app_core::segments::Interval;
    use gpui_kit::{AppContext, Entity, TestAppContext, TestDispatcher};
    use ui_kit::ui::player::CachedPanel;

    struct Host {
        preview: Entity<TimelinePreview>,
        watched: Entity<WatchedLayer>,
        panel: CachedPanel<Self>,
        panel_draws: usize,
        preview_updates: usize,
        watched_updates: usize,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(self.watched.clone())
                .child(self.preview.clone())
                .child(self.panel.element())
        }
    }

    #[test]
    fn timeline_hover_and_drag_stay_isolated_from_cached_panels() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let (host, cx) = app.add_window_view(|_, cx| {
            let preview = cx.new(TimelinePreview::new);
            let watched = cx.new(|_| WatchedLayer {
                duration: 120.,
                docked: true,
                ..WatchedLayer::default()
            });
            cx.observe(&preview, |host: &mut Host, _, _| host.preview_updates += 1)
                .detach();
            cx.observe(&watched, |host: &mut Host, _, _| host.watched_updates += 1)
                .detach();
            Host {
                preview,
                watched,
                panel: CachedPanel::new(cx, |view, _, _| {
                    view.panel_draws += 1;
                    div().size_full()
                }),
                panel_draws: 0,
                preview_updates: 0,
                watched_updates: 0,
            }
        });
        cx.run_until_parked();

        let chapters: Arc<[Chapter]> = Arc::from([Chapter {
            start: 30.,
            end: 60.,
            title: "正片".into(),
        }]);
        let segments: Rc<[SegmentMarker]> = Rc::from([SegmentMarker {
            behavior: Behavior::Skip(Interval::new(40., 50.).unwrap()),
            label: "恰饭",
            color: rgb(0x00ff00),
        }]);
        let (preview, watched, baseline_panel_draws) = cx.update(|_, cx| {
            let (preview, watched, draws) = {
                let host = host.read(cx);
                (host.preview.clone(), host.watched.clone(), host.panel_draws)
            };
            preview.update(cx, |preview, _| {
                preview.sync_context(120., chapters.clone(), segments.clone(), true, Palette::DARK);
            });
            (preview, watched, draws)
        });
        assert!(baseline_panel_draws > 0);

        let entered = cx.update(|_, cx| {
            preview.update(cx, |preview, cx| {
                preview.set_hover(Some(Hover { fraction: 0.25, width: px(400.) }), cx)
            })
        });
        assert!(entered);
        cx.update(|_, cx| watched.update(cx, |layer, cx| layer.set_hovered(true, cx)));
        cx.run_until_parked();

        let (after_enter_preview, after_enter_watched) = cx.update(|_, cx| {
            let host = host.read(cx);
            assert_eq!(host.panel_draws, baseline_panel_draws);
            assert!(host.preview_updates > 0);
            assert_eq!(host.watched_updates, 1);
            assert_eq!(preview.read(cx).caption_at(45.), "00:45 · 正片 · 恰饭");
            (host.preview_updates, host.watched_updates)
        });

        for fraction in [0.30_f32, 0.35, 0.40, 0.45] {
            let active_changed = cx.update(|_, cx| {
                preview.update(cx, |preview, cx| {
                    preview.set_hover(Some(Hover { fraction, width: px(400.) }), cx)
                })
            });
            assert!(!active_changed);
        }
        cx.run_until_parked();
        cx.update(|_, cx| {
            let host = host.read(cx);
            assert_eq!(host.panel_draws, baseline_panel_draws);
            assert!(host.preview_updates > after_enter_preview);
            assert_eq!(host.watched_updates, after_enter_watched);
        });

        let drag_started = cx.update(|_, cx| {
            preview.update(cx, |preview, cx| preview.set_drag(Some(0.5), px(400.), cx))
        });
        assert!(!drag_started);
        let left_hitbox_while_dragging = cx.update(|_, cx| {
            preview.update(cx, |preview, cx| preview.set_hover(None, cx))
        });
        assert!(!left_hitbox_while_dragging);
        cx.update(|_, cx| {
            let preview = preview.read(cx);
            assert!(preview.is_active());
            assert_eq!(preview.active_position(), Some((0.5, px(400.))));
        });

        let drag_moved = cx.update(|_, cx| {
            preview.update(cx, |preview, cx| preview.set_drag(Some(0.75), px(400.), cx))
        });
        assert!(!drag_moved);
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert_eq!(host.read(cx).panel_draws, baseline_panel_draws);
            assert_eq!(preview.read(cx).active_position(), Some((0.75, px(400.))));
        });

        let drag_ended = cx.update(|_, cx| {
            preview.update(cx, |preview, cx| preview.set_drag(None, px(400.), cx))
        });
        assert!(drag_ended);
        cx.update(|_, cx| watched.update(cx, |layer, cx| layer.set_hovered(false, cx)));
        cx.run_until_parked();
        cx.update(|_, cx| {
            let host = host.read(cx);
            assert_eq!(host.panel_draws, baseline_panel_draws);
            assert!(!preview.read(cx).is_active());
            assert_eq!(preview.read(cx).active_position(), None);
            assert_eq!(host.watched_updates, after_enter_watched + 1);
        });
    }

    #[test]
    fn standard_watched_layer_does_not_notify_on_hover() {
        let app = TestAppContext::build(TestDispatcher::new(0), None);
        let (watched, updates) = app.update(|cx| {
            let watched = cx.new(|_| WatchedLayer {
                duration: 120.,
                docked: false,
                ..WatchedLayer::default()
            });
            let updates = Rc::new(Cell::new(0usize));
            let count = updates.clone();
            cx.observe(&watched, move |_, _| count.set(count.get() + 1))
                .detach();
            (watched, updates)
        });
        app.update(|cx| {
            watched.update(cx, |layer, cx| layer.set_hovered(true, cx));
            watched.update(cx, |layer, cx| layer.set_hovered(false, cx));
        });
        app.run_until_parked();
        assert_eq!(updates.get(), 0);
    }
}
