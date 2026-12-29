mod advanced;
mod color;
mod counter;
mod hover;
#[cfg(target_os = "macos")]
mod raster;

use std::{
    cell::RefCell,
    collections::VecDeque,
    num::{NonZeroU32, NonZeroU64},
    rc::Rc,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

use app_core::danmaku::{
    Advanced, Mode, Part,
    mask::{Coverage, Segment},
};
use gpui_kit::{
    AnyElement, App, Bounds, Context, Entity, EntityId, Font, FontWeight, Hsla, IntoElement, LineLayout,
    ObjectFit, RenderImage, ParentElement, Pixels, Point, Rgba, Size, Styled, TextRun, View, Window,
    canvas, div, point, px, quad, rgb, size,
};
use media_core::danmaku::Clock;
use smallvec::SmallVec;

use advanced::AdvancedText;
use counter::Counter;
use hover::Interaction;
use crate::ui::{Palette, emote};

const POSITION_TOLERANCE: f64 = 0.15;
const PRELOAD_LEAD: f64 = 2.;
const UPCOMING_WAKE_LEAD: f64 = 0.2;
const MAX_PREPARED_ADVANCED: usize = 64;
const MAX_MASSIVE_OVERLAP: usize = 3;
const MAX_MASSIVE_ACTIVE: usize = 200;
const ACTIVE_PRUNE_THRESHOLD: usize = 1024;
const SEGMENT_SECONDS: u64 = 360;

pub const HOVER_HEIGHT: Pixels = px(30.);

pub type JumpAction = Rc<dyn Fn(NonZeroU64, u64, &mut Window, &mut App)>;
pub type HoverActions = Rc<dyn Fn(NonZeroU64, &App) -> Option<AnyElement>>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Occurrence {
    pub id: NonZeroU64,
    pub delay: Duration,
}

#[derive(Clone, PartialEq)]
pub struct Cue {
    pub occurrences: SmallVec<[Occurrence; 1]>,
    pub position: f64,
    pub mode: Mode,
    pub font_size: Option<NonZeroU32>,
    pub color: u32,
    pub colorful: bool,
    pub parts: SmallVec<[Part; 1]>,
    pub advanced: Option<Arc<Advanced>>,
    pub own: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Style {
    pub font_size: f32,
    pub font_weight: u16,
    pub outline: f32,
    pub line_height: f32,
    pub opacity: f32,
    pub area: f32,
    pub scroll_duration: f32,
    pub fixed_duration: f32,
    pub massive: bool,
    pub fixed_to_scroll: bool,
    pub fixed_speed: bool,
}

#[derive(Default)]
pub struct Overlay {
    state: Rc<RefCell<State>>,
}

#[derive(Clone, Copy)]
enum NextPaint {
    Available,
    Resume(f64),
    At(f64),
}

#[derive(Default)]
struct State {
    clock: Clock,
    paints: super::statistics::PaintRate,
    next_paint: Option<NextPaint>,
    seek_revision: u64,
    layout: Option<Layout>,
    interaction: Interaction,
}

pub struct VideoInteraction {
    pub actions: HoverActions,
    pub jump: JumpAction,
}

pub enum Timeline {
    Video {
        duration: f64,
        picture: Size<Pixels>,
        seek_revision: u64,
        interaction: Option<VideoInteraction>,
        mask: Option<VideoMask>,
    },
    Live(Instant),
}

pub struct VideoOverlay {
    pub overlay: Entity<Overlay>,
    pub cues: Arc<Vec<Cue>>,
    pub style: Style,
    pub timeline: Timeline,
}

impl View for VideoOverlay {
    fn entity_id(&self) -> Option<EntityId> {
        Some(self.overlay.entity_id())
    }

    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.overlay.read(cx).element(self.cues, self.style, self.timeline)
    }
}

pub struct VideoMask {
    pub segments: [Option<Arc<Segment>>; 2],
    pub rotation: u16,
}

impl VideoMask {
    fn at(
        &self,
        position: f64,
        viewport: Bounds<Pixels>,
        picture: Size<Pixels>,
    ) -> Option<VisibleMask<'_>> {
        if picture.width <= px(0.) || picture.height <= px(0.) {
            return None;
        }
        let position = Duration::try_from_secs_f64(position).ok()?;
        let coverage = self
            .segments
            .iter()
            .flatten()
            .find_map(|segment| segment.at(position))?;
        Some(VisibleMask {
            coverage,
            picture: Bounds::centered_at(viewport.center(), picture),
            viewport,
            rotation: self.rotation,
        })
    }
}

struct VisibleMask<'a> {
    coverage: &'a Coverage,
    picture: Bounds<Pixels>,
    viewport: Bounds<Pixels>,
    rotation: u16,
}

impl VisibleMask<'_> {
    fn overlaps(&self, text: Bounds<Pixels>) -> bool {
        let text = text.intersect(&self.viewport);
        if text.size.width <= px(0.) || text.size.height <= px(0.) {
            return false;
        }
        let x = |point| (point - self.picture.left()) / self.picture.size.width;
        let y = |point| (point - self.picture.top()) / self.picture.size.height;
        let (left, top, right, bottom) =
            (x(text.left()), y(text.top()), x(text.right()), y(text.bottom()));
        let area = match self.rotation {
            90 => [top, 1. - right, bottom, 1. - left],
            180 => [1. - right, 1. - bottom, 1. - left, 1. - top],
            270 => [1. - bottom, left, 1. - top, right],
            _ => [left, top, right, bottom],
        };
        self.coverage.overlaps(area)
    }
}

impl Overlay {
    pub fn fps(&self) -> Option<f64> {
        self.state.borrow().paints.fps()
    }

    pub fn set_video_clock(&self, clock: Clock, window: &mut Window, cx: &mut Context<Self>) {
        let mut state = self.state.borrow_mut();
        let current = clock.position(Instant::now());
        if state.clock == clock && current.is_none_or(|(_, moving)| !moving) {
            return;
        }
        state.clock = clock;
        if state.next_paint.is_some_and(|next| {
            current.is_some_and(|(position, moving)| match next {
                NextPaint::Available => true,
                NextPaint::Resume(paused_at) => moving || position != paused_at,
                NextPaint::At(target) => {
                    position >= target || (moving && target - position < UPCOMING_WAKE_LEAD)
                }
            })
        }) {
            state.next_paint = None;
            if !window.repaint_region(cx.entity_id()) {
                cx.notify();
            }
        }
    }

    pub fn clear(&self) {
        let mut state = self.state.borrow_mut();
        state.layout = None;
        state.next_paint = None;
        state.interaction.clear();
        state.paints = Default::default();
    }

    pub fn clear_hover(&self) {
        self.state.borrow_mut().interaction.clear();
    }

    pub fn is_hovering(&self, id: NonZeroU64) -> bool {
        self.state
            .borrow()
            .interaction
            .hover
            .is_some_and(|hover| hover.id == id)
    }

    pub fn element(
        &self,
        cues: Arc<Vec<Cue>>,
        style: Style,
        timeline: Timeline,
    ) -> impl IntoElement + use<> {
        let state = self.state.clone();
        let duration = match &timeline {
            Timeline::Video { duration, .. } => *duration,
            Timeline::Live(_) => 0.,
        };
        let callbacks = match &timeline {
            Timeline::Video { interaction, .. } => interaction.as_ref(),
            Timeline::Live(_) => None,
        };
        let interactive = callbacks.is_some();
        let jump = callbacks.map(|callbacks| callbacks.jump.clone());
        let controls =
            callbacks.map(|callbacks| hover::controls(self.state.clone(), callbacks.actions.clone()));
        let hitbox_state = state.clone();
        let content = canvas(
            move |bounds, window, _| {
                interactive.then(|| hitbox_state.borrow_mut().interaction.prepaint(bounds, window))
            },
            move |bounds, hitbox, window, cx| {
                if !window.is_visible() || bounds.intersect(&window.content_mask().bounds).is_empty() {
                    let mut state = state.borrow_mut();
                    state.layout = None;
                    state.interaction.clear();
                    return;
                }
                let font = Font {
                    weight: FontWeight(f32::from(style.font_weight)),
                    ..window.text_style().font()
                };
                let painting = state.clone();
                window.paint_region(bounds, cx, move |window, cx| {
                    let mut frame = painting.borrow_mut();
                    let State {
                        clock,
                        paints,
                        next_paint,
                        seek_revision: current_revision,
                        layout,
                        interaction,
                    } = &mut *frame;
                    if cues.is_empty()
                        || style.opacity <= 0.
                        || bounds.size.width <= px(0.)
                        || bounds.size.height <= px(0.)
                    {
                        *layout = None;
                        interaction.clear();
                        return false;
                    }

                    let frame_time = window.frame_time();
                    let (position, moving, mask) = match timeline {
                        Timeline::Live(start) => {
                            (frame_time.saturating_duration_since(start).as_secs_f64(), true, None)
                        }
                        Timeline::Video { picture, seek_revision, ref mask, .. } => {
                            if *current_revision != seek_revision {
                                *current_revision = seek_revision;
                                *layout = None;
                                interaction.clear();
                            }
                            let Some((position, moving)) = clock.position(frame_time) else {
                                interaction.clear();
                                *next_paint = Some(NextPaint::Available);
                                return false;
                            };
                            let mask = mask.as_ref().and_then(|mask| mask.at(position, bounds, picture));
                            (position, moving, mask)
                        }
                    };

                    let scale = window.scale_factor();
                    if layout.as_ref().is_none_or(|layout| {
                        layout.size != bounds.size
                            || layout.scale != scale
                            || Style { opacity: style.opacity, ..layout.style } != style
                            || layout.font != font
                            || layout.duration != duration
                    }) {
                        *layout = Some(Layout::new(
                            cues.clone(),
                            style,
                            bounds.size,
                            font.clone(),
                            duration,
                            scale,
                        ));
                        interaction.clear();
                    }
                    let Some(layout) = layout.as_mut() else {
                        return false;
                    };
                    if !Arc::ptr_eq(&layout.cues, &cues) {
                        layout.update_cues(cues.clone(), matches!(timeline, Timeline::Live(_)));
                    }
                    let hover = interaction.hover.filter(|_| interactive);
                    layout.update(position, hover.map(|hover| hover.id), window, cx);
                    let has_animation = layout.has_animation();
                    let animate = moving && has_animation;
                    let mut held = None;
                    if interactive {
                        interaction.begin_frame();
                    }
                    for item in layout.draw_cues(bounds) {
                        if hover.is_some_and(|hover| item.id == Some(hover.id)) {
                            held = Some(item);
                        } else {
                            item.paint(
                                bounds,
                                mask.as_ref(),
                                (interactive && (!animate || item.near_pointer(window)))
                                    .then_some(&mut *interaction),
                                window,
                                cx,
                            );
                        }
                    }
                    if let Some(item) = &held {
                        item.paint(
                            bounds,
                            mask.as_ref(),
                            interactive.then_some(&mut *interaction),
                            window,
                            cx,
                        );
                    }
                    #[cfg(target_os = "macos")]
                    if let Some(Some(face)) = layout.raster.get() {
                        face.paint_upcoming(&layout.cues, window);
                    }

                    if animate {
                        paints.record(frame_time);
                    }
                    *next_paint = match timeline {
                        Timeline::Video { .. } if !moving && has_animation => {
                            Some(NextPaint::Resume(position))
                        }
                        Timeline::Video { .. } if !has_animation => {
                            layout.next_visual_change().map(NextPaint::At)
                        }
                        _ => None,
                    };
                    let changed = hitbox.clone().is_some_and(|hitbox| {
                        interaction.finish_frame(hover, held.is_some(), hitbox, window)
                    });
                    if changed {
                        window.request_animation_frame();
                    }
                    animate && !changed
                });
                if let Some(jump) = jump {
                    hover::listen(state, jump, window);
                }
            },
        );
        div()
            .size_full()
            .relative()
            .child(div().size_full().opacity(style.opacity).child(content.size_full()))
            .children(controls)
    }
}

struct Layout {
    #[cfg(target_os = "macos")]
    raster: std::cell::OnceCell<Option<raster::Face>>,
    cues: Arc<Vec<Cue>>,
    indexed_cues: Option<Weak<Vec<Cue>>>,
    advanced_indices: Vec<usize>,
    size: Size<Pixels>,
    style: Style,
    font: Font,
    duration: f64,
    position: f64,
    next: usize,
    warmed: usize,
    prepared: VecDeque<(usize, Option<AdvancedText>)>,
    scale: f32,
    animating_content: bool,
    active: Vec<Item>,
    lanes: LaneIndex,
    advanced: Vec<AdvancedEntry>,
}

fn same_cue(a: &Cue, b: &Cue) -> bool {
    a.position == b.position
        && a.mode == b.mode
        && a.font_size == b.font_size
        && a.color == b.color
        && a.colorful == b.colorful
        && a.own == b.own
        && a.occurrences.first().map(|entry| entry.id) == b.occurrences.first().map(|entry| entry.id)
        && a.parts == b.parts
        && a.advanced == b.advanced
}

fn slice_matches(a: &[Cue], b: &[Cue]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(left, right)| same_cue(left, right))
}

impl Layout {
    fn new(
        cues: Arc<Vec<Cue>>,
        style: Style,
        size: Size<Pixels>,
        font: Font,
        duration: f64,
        scale: f32,
    ) -> Self {
        Self {
            cues,
            indexed_cues: None,
            advanced_indices: Vec::new(),
            size,
            style,
            font,
            duration,
            #[cfg(target_os = "macos")]
            raster: Default::default(),
            position: f64::NEG_INFINITY,
            next: 0,
            warmed: 0,
            prepared: VecDeque::new(),
            scale,
            animating_content: false,
            active: Vec::new(),
            lanes: LaneIndex::new(size.height, style),
            advanced: Vec::new(),
        }
    }

    fn collect_advanced(cues: &[Cue]) -> Vec<usize> {
        cues.iter()
            .enumerate()
            .filter_map(|(index, cue)| cue.advanced.is_some().then_some(index))
            .collect()
    }

    fn sync_advanced_index(&mut self) {
        let valid = self
            .indexed_cues
            .as_ref()
            .is_some_and(|weak| weak.as_ptr() == Arc::as_ptr(&self.cues) && weak.strong_count() > 0);
        if !valid {
            self.advanced_indices = Self::collect_advanced(&self.cues);
            self.indexed_cues = Some(Arc::downgrade(&self.cues));
        }
    }

    fn history(&self) -> f64 {
        let scroll =
            f64::from(self.style.scroll_duration) * if self.style.fixed_speed { 3. } else { 1. };
        scroll.max(f64::from(self.style.fixed_duration))
    }

    fn update_cues(&mut self, cues: Arc<Vec<Cue>>, is_live: bool) {
        if self.position.is_finite() {
            let mut from = self.position - self.history();
            for item in &self.active {
                from = from.min(item.motion.start);
            }
            for entry in &self.advanced {
                from = from.min(entry.start);
            }
            let old = self.cues.partition_point(|cue| cue.position < from);
            let new = cues.partition_point(|cue| cue.position < from);
            let new_next = cues.partition_point(|cue| cue.position <= self.position);
            let old_slice = self.cues.get(old..self.next).unwrap_or(&[]);
            let new_slice = &cues[new..new_next];
            let live_prefix_trimmed = is_live
                && new == 0
                && new_slice.len() < old_slice.len()
                && slice_matches(&old_slice[old_slice.len() - new_slice.len()..], new_slice);
            let earlier_segment_loaded = !is_live
                && old == 0
                && old_slice.len() < new_slice.len()
                && old_slice.first().is_some_and(|first| {
                    first.position >= SEGMENT_SECONDS as f64 && {
                        let first_segment = (first.position as u64) / SEGMENT_SECONDS;
                        let added = new_slice.len() - old_slice.len();
                        new_slice[..added].iter().all(|cue| {
                            !cue.own
                                && cue.position >= 0.
                                && (cue.position as u64) / SEGMENT_SECONDS < first_segment
                        }) && slice_matches(old_slice, &new_slice[added..])
                    }
                });
            let preserved = (old_slice.is_empty() && new_slice.is_empty())
                || (!old_slice.is_empty()
                    && !new_slice.is_empty()
                    && (slice_matches(old_slice, new_slice)
                        || live_prefix_trimmed
                        || earlier_segment_loaded));
            if preserved {
                self.next = new_next;
            } else {
                self.position = f64::NEG_INFINITY;
            }
        }
        self.warmed = 0;
        self.prepared.clear();
        self.indexed_cues = None;
        self.advanced_indices.clear();
        #[cfg(target_os = "macos")]
        if let Some(Some(face)) = self.raster.get_mut() {
            face.reset();
        }
        self.cues = cues;
    }

    fn advance(&mut self, position: f64, hovered: Option<NonZeroU64>) -> (std::ops::Range<usize>, bool) {
        let distance = position - self.position;
        let mut reset = false;
        if !self.position.is_finite()
            || distance < -POSITION_TOLERANCE
            || (distance > self.history() && hovered.is_none() && !self.has_paused_cue())
        {
            #[cfg(target_os = "macos")]
            if let Some(Some(face)) = self.raster.get_mut() {
                face.reset();
            }
            self.active.clear();
            self.lanes.clear();
            self.advanced.clear();
            self.warmed = 0;
            self.prepared.clear();
            let from = position - self.history();
            self.next = self.cues.partition_point(|cue| cue.position < from);
            reset = true;
        }
        let held = |id| hovered.is_some() && hovered == id;
        let mut time_changed = false;
        for item in &mut self.active {
            let was_paused = item.motion.time.paused();
            let old_delay = item.motion.time.delay;
            item.motion.time.sync(held(item.id), self.position, position);
            if was_paused != item.motion.time.paused() || old_delay != item.motion.time.delay {
                time_changed = true;
            }
        }
        if time_changed {
            self.lanes.mark_dirty();
        }
        self.advanced.retain_mut(|entry| {
            entry.time.sync(held(entry.id), self.position, position);
            entry.time.position(position) < entry.start + entry.motion.duration
        });
        self.position = position;
        let upcoming = &self.cues[self.next..];
        let mut end = self.next;
        if upcoming.first().is_some_and(|cue| cue.position <= position) {
            end += upcoming.partition_point(|cue| cue.position <= position);
        }
        (self.next..end, reset)
    }

    fn has_paused_cue(&self) -> bool {
        self.active.iter().any(|item| item.motion.time.paused())
            || self.advanced.iter().any(|entry| entry.time.paused())
    }

    fn prune_active(&mut self, cutoff: f64) {
        if cutoff < self.lanes.min_expires {
            return;
        }
        let before = self.active.len();
        self.active.retain(|item| item.motion.expires() > cutoff);
        if self.active.len() != before {
            self.lanes.rebuild(&self.active);
        }
    }

    fn update(&mut self, position: f64, hovered: Option<NonZeroU64>, window: &mut Window, cx: &mut App) {
        let (pending, reset) = self.advance(position, hovered);
        let end = pending.end;
        let previous_count = self.advanced.len();
        if reset {
            self.sync_advanced_index();
            for &index in &self.advanced_indices {
                if index >= pending.start {
                    break;
                }
                let cue = &self.cues[index];
                if let Some(motion) = &cue.advanced
                    && position < cue.position + motion.duration
                {
                    let text = AdvancedText::new(cue, motion, &self.font, window, cx);
                    self.advanced.push(AdvancedEntry {
                        id: cue.occurrences.first().map(|entry| entry.id),
                        start: cue.position,
                        motion: motion.clone(),
                        time: CueTime::default(),
                        text,
                    });
                }
            }
        }
        #[cfg(target_os = "macos")]
        let keep_since = self
            .raster
            .get()
            .and_then(Option::as_ref)
            .map_or(position, |face| face.keep_since(position) - POSITION_TOLERANCE);
        #[cfg(not(target_os = "macos"))]
        let keep_since = position;
        self.lanes.sync(&self.active);
        let has_paused = self.active.iter().any(|item| item.motion.time.paused());
        for index in pending {
            let cue = &self.cues[index];
            if let Some(motion) = &cue.advanced {
                let prepared = self.prepared.pop_front_if(|(at, _)| *at == index);
                if position < cue.position + motion.duration {
                    let text = prepared
                        .and_then(|(_, text)| text)
                        .unwrap_or_else(|| AdvancedText::new(cue, motion, &self.font, window, cx));
                    self.advanced.push(AdvancedEntry {
                        id: cue.occurrences.first().map(|entry| entry.id),
                        start: cue.position,
                        motion: motion.clone(),
                        time: CueTime::default(),
                        text,
                    });
                }
                continue;
            }
            let Some(mode) = effective_mode(cue.mode, self.style) else {
                continue;
            };
            if self.active.len() >= ACTIVE_PRUNE_THRESHOLD {
                let cutoff = cue.position.min(keep_since);
                self.prune_active(cutoff);
            }
            let cue = &self.cues[index];
            if !self.lanes.can_admit(
                cue,
                mode,
                position,
                self.size.width,
                self.style,
                &self.active,
                has_paused,
            ) {
                continue;
            }
            let Some(mut item) = self.regular(index, window) else {
                continue;
            };
            let cue = &self.cues[index];
            if (cue_size(cue, self.style) - self.style.font_size).abs() <= 1e-3
                && !cue.parts.iter().any(|part| matches!(part, Part::Emote { .. }))
            {
                self.lanes.observe_default_height(item.motion.height);
            }
            if cue.position < position && item.motion.expires() <= position && !cue.own {
                continue;
            }
            if let Some(overlap_row) =
                self.lanes
                    .choose_lane(&mut item.motion, &self.active, self.style, cue.own, has_paused)
            {
                let evicted = if cue.own && !self.style.massive {
                    let before = self.active.len();
                    self.active.retain(|other| {
                        other.motion.time.paused() || !item.motion.overlaps(&other.motion)
                    });
                    self.active.len() != before
                } else {
                    false
                };
                #[cfg(target_os = "macos")]
                if matches!(item.text.bitmap, raster::Bitmap::Native)
                    && item.motion.expires() > position
                    && let Some(Some(face)) = self.raster.get()
                    && face.matches(&item.text, &cue.parts)
                {
                    item.text.bitmap = raster::Bitmap::Pending;
                }
                self.active.push(item);
                if evicted {
                    self.lanes.rebuild(&self.active);
                } else {
                    let active_index = self.active.len() - 1;
                    self.lanes
                        .record(active_index, &self.active[active_index].motion, overlap_row);
                }
            }
        }
        if previous_count != self.advanced.len() {
            self.advanced.sort_by_key(|entry| entry.motion.layer);
        }
        self.next = self.next.max(end);
        #[cfg(target_os = "macos")]
        if let Some(Some(face)) = self.raster.get_mut() {
            face.discard_before(self.next);
        }
        self.prune_active((position - POSITION_TOLERANCE).min(keep_since));

        #[cfg(target_os = "macos")]
        self.prepare_bitmaps(window);
        self.animating_content = false;
        let mut counter_accent = None;
        for item in &mut self.active {
            if item.motion.time.paused() || position >= item.motion.expires() {
                continue;
            }
            let position = item.motion.time.position(position);
            if let Some(counter) = &mut item.text.counter {
                let accent = *counter_accent
                    .get_or_insert_with(|| rgb(Palette::current(window, cx).player().accent));
                self.animating_content |= counter.update(position, cx.reduce_motion(), accent);
            }
            for part in &mut item.text.parts {
                if let Some(emote) = &mut part.emote {
                    let elapsed = Duration::from_secs_f64((position - item.motion.start).max(0.));
                    self.animating_content |= emote.update(elapsed, window, cx, emote::load);
                }
            }
        }
        self.preload(window, cx);
        let mut pending = SmallVec::<[_; 8]>::new();
        pending.extend(self.advanced.iter_mut().filter_map(|entry| entry.text.pending()));
        let mut upcoming = 0;
        for (_, text) in &mut self.prepared {
            if let Some(text) = text {
                pending.extend(text.pending());
            } else {
                upcoming += 1;
            }
        }
        let remaining = pending.len() + upcoming;
        for (index, artwork) in pending.into_iter().enumerate() {
            artwork.start(window, cx, remaining - index);
        }
    }

    fn regular(&mut self, index: usize, window: &Window) -> Option<Item> {
        #[cfg(target_os = "macos")]
        {
            self.raster.get_or_init(|| raster::Face::new(&self.font));
            if let Some(Some(face)) = self.raster.get_mut()
                && let Some(item) = face.take(index)
            {
                return Some(item);
            }
        }
        Item::new(
            &self.cues[index],
            self.style,
            self.duration,
            &self.font,
            self.size.width,
            window,
        )
    }

    fn preload(&mut self, window: &mut Window, cx: &mut App) {
        let until = self.position + PRELOAD_LEAD;
        self.warmed = self.warmed.max(self.next);
        while let Some(cue) = self.cues.get(self.warmed).filter(|cue| cue.position <= until) {
            if cue.advanced.is_some() && self.prepared.len() < MAX_PREPARED_ADVANCED {
                self.prepared.push_back((self.warmed, None));
            }
            for part in &cue.parts {
                if let Part::Emote { url, .. } = part {
                    emote::warm(url, cx);
                }
            }
            self.warmed += 1;
        }
        if self.prepared.back().is_none_or(|(_, text)| text.is_some()) {
            return;
        }
        let pending = self.prepared.partition_point(|(_, text)| text.is_some());
        let (index, slot) = &mut self.prepared[pending];
        let cue = &self.cues[*index];
        if let Some(motion) = &cue.advanced {
            let text = AdvancedText::new(cue, motion, &self.font, window, cx);
            *slot = Some(text);
        }
        self.animating_content |= pending + 1 < self.prepared.len();
    }

    fn draw_cues(&self, viewport: Bounds<Pixels>) -> impl Iterator<Item = DrawCue<'_>> {
        let position = self.position;
        let regular = self.active.iter().filter_map(move |item| {
            let motion = &item.motion;
            let visible = position >= motion.start && position < motion.expires();
            if !visible && !item.text.has_bitmap() {
                return None;
            }
            Some(DrawCue {
                id: item.id.filter(|_| visible),
                placement: Placement {
                    origin: viewport.origin + point(px(motion.x(position) as f32), px(motion.y)),
                    opacity: if visible { 1. } else { 0. },
                },
                text: DrawText::Regular {
                    text: &item.text,
                    stable_glyphs: motion.velocity != 0.,
                },
            })
        });
        let advanced = self.advanced.iter().filter_map(move |item| {
            let elapsed = item.time.position(position) - item.start;
            if elapsed < 0. {
                return None;
            }
            let ([x, y], opacity) = item.motion.sample(
                elapsed,
                [viewport.size.width.into(), viewport.size.height.into()],
                item.text.extent(),
            );
            Some(DrawCue {
                id: item.id,
                placement: Placement {
                    origin: viewport.origin + point(px(x), px(y)),
                    opacity,
                },
                text: DrawText::Advanced(&item.text),
            })
        });
        regular.chain(advanced)
    }

    fn next_visual_change(&self) -> Option<f64> {
        self.cues
            .get(self.next)
            .map(|cue| cue.position)
            .into_iter()
            .chain(self.cues.get(self.warmed).map(|cue| cue.position - PRELOAD_LEAD))
            .chain(self.active.iter().map(|item| item.motion.expires()))
            .chain(self.advanced.iter().map(|item| {
                let elapsed = item.time.position(self.position) - item.start;
                let next = item
                    .motion
                    .movement_start()
                    .filter(|start| *start > elapsed)
                    .unwrap_or(item.motion.duration);
                item.time.deadline(item.start + next)
            }))
            .chain(self.active.iter().filter_map(|item| {
                Some(item.motion.time.deadline(item.text.counter.as_ref()?.next_change()?))
            }))
            .filter(|next| next.is_finite() && *next > self.position)
            .reduce(f64::min)
    }

    fn has_animation(&self) -> bool {
        self.animating_content
            || self.active.iter().any(|item| {
                item.motion.velocity != 0.
                    && !item.motion.time.paused()
                    && item.motion.expires() > self.position
            })
            || self.advanced.iter().any(|item| {
                !item.time.paused()
                    && item.motion.animating(item.time.position(self.position) - item.start)
            })
            || self
                .cues
                .get(self.next)
                .is_some_and(|cue| cue.position - self.position < UPCOMING_WAKE_LEAD)
    }
}

struct Item {
    id: Option<NonZeroU64>,
    text: Text,
    motion: Motion,
}

impl Item {
    fn new(
        cue: &Cue,
        style: Style,
        duration: f64,
        font: &Font,
        width: Pixels,
        window: &Window,
    ) -> Option<Self> {
        let mode = match cue.mode {
            Mode::Top | Mode::Bottom if style.fixed_to_scroll => Mode::Scroll,
            Mode::Top | Mode::Bottom | Mode::Scroll | Mode::Reverse => cue.mode,
            Mode::Advanced | Mode::Other(_) => return None,
        };
        let font_size = cue_size(cue, style);
        let mut text = Text::regular(cue, font_size, style.outline, duration, |text, size| {
            shape(text, size, font, window)
        });
        if cue.occurrences.len() > 1 {
            let counter_font = Font {
                features: crate::ui::tabular_numbers(),
                weight: FontWeight::MEDIUM,
                ..font.clone()
            };
            text.add_counter(cue, font_size, |label, size| shape(label, size, &counter_font, window));
        }
        let motion = Motion::new(cue.position, mode, &text, width, style);
        if let Some(counter) = &mut text.counter {
            counter.fit_duration(motion.start, motion.end);
        }
        Some(Self {
            id: cue.occurrences.first().map(|entry| entry.id),
            text,
            motion,
        })
    }
}

#[derive(Clone, Copy)]
struct Placement {
    origin: Point<Pixels>,
    opacity: f32,
}

struct DrawCue<'a> {
    id: Option<NonZeroU64>,
    placement: Placement,
    text: DrawText<'a>,
}

enum DrawText<'a> {
    Regular { text: &'a Text, stable_glyphs: bool },
    Advanced(&'a AdvancedText),
}

impl DrawCue<'_> {
    fn near_pointer(&self, window: &Window) -> bool {
        let DrawText::Regular { text, stable_glyphs: true } = self.text else {
            return true;
        };
        text.bounds(self.placement.origin)
            .dilate(text.height)
            .contains(&window.mouse_position())
    }

    fn paint(
        &self,
        viewport: Bounds<Pixels>,
        mask: Option<&VisibleMask<'_>>,
        interaction: Option<&mut Interaction>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Placement { origin, opacity } = self.placement;
        match self.text {
            DrawText::Regular { text, .. } => {
                if opacity <= 0.
                    || origin.x >= viewport.right()
                    || origin.x + text.width <= viewport.left()
                    || origin.y >= viewport.bottom()
                    || origin.y + text.height <= viewport.top()
                    || mask.is_some_and(|mask| mask.overlaps(text.bounds(origin)))
                {
                    #[cfg(target_os = "macos")]
                    if let raster::Bitmap::Visible(line) = &text.bitmap {
                        line.park(window);
                    }
                    return;
                }
            }
            DrawText::Advanced(text) => {
                if opacity <= 0. || mask.is_some_and(|mask| text.overlaps(origin, mask)) {
                    return;
                }
            }
        }
        let mut paint = |window: &mut Window| match self.text {
            DrawText::Regular { text, stable_glyphs } => {
                text.paint(origin, opacity, stable_glyphs, window)
            }
            DrawText::Advanced(text) => text.paint(origin, opacity, window, cx),
        };
        if let Some(interaction) = interaction {
            let target = match self.text {
                DrawText::Regular { text, .. } => text.jump.as_ref().map(|jump| jump.seconds),
                DrawText::Advanced(_) => None,
            };
            interaction.record(self.id, target, window, paint);
        } else {
            paint(window);
        }
    }
}

#[derive(Default)]
struct CueTime {
    delay: f64,
    paused_at: Option<f64>,
}

impl CueTime {
    fn sync(&mut self, hovered: bool, previous: f64, position: f64) {
        if hovered {
            self.paused_at.get_or_insert(previous - self.delay);
        } else if let Some(paused_at) = self.paused_at.take() {
            self.delay = position - paused_at;
        }
    }

    fn paused(&self) -> bool {
        self.paused_at.is_some()
    }

    fn position(&self, position: f64) -> f64 {
        self.paused_at.unwrap_or(position - self.delay)
    }

    fn deadline(&self, position: f64) -> f64 {
        if self.paused() {
            f64::INFINITY
        } else {
            position + self.delay
        }
    }
}

struct Motion {
    time: CueTime,
    mode: Mode,
    start: f64,
    end: f64,
    left: f64,
    velocity: f64,
    width: f64,
    y: f32,
    height: f32,
}

impl Motion {
    fn new(start: f64, mode: Mode, text: &Text, viewport: Pixels, style: Style) -> Self {
        Self::from_dimensions(
            start,
            mode,
            f64::from(text.width),
            f32::from(text.height),
            viewport,
            style,
        )
    }

    fn zero_width(start: f64, mode: Mode, height: f32, viewport: Pixels, style: Style) -> Self {
        Self::from_dimensions(start, mode, 0., height, viewport, style)
    }

    fn from_dimensions(
        start: f64,
        mode: Mode,
        width: f64,
        height: f32,
        viewport: Pixels,
        style: Style,
    ) -> Self {
        let viewport = f64::from(viewport);
        let motion = danmaku_core::motion::Trajectory::new(
            mode,
            viewport,
            width,
            f64::from(style.scroll_duration).max(0.01),
            f64::from(style.fixed_duration).max(0.01),
            style.fixed_speed,
        );
        Self {
            time: CueTime::default(),
            mode,
            start,
            end: start + motion.duration,
            left: motion.left,
            velocity: motion.velocity,
            width,
            y: 0.,
            height,
        }
    }

    fn expires(&self) -> f64 {
        self.time.deadline(self.end)
    }

    fn x(&self, position: f64) -> f64 {
        self.left + (self.time.position(position) - self.start) * self.velocity
    }

    fn overlaps(&self, other: &Self) -> bool {
        let start = self.start.max(other.start);
        let end = self.expires().min(other.expires());
        if start >= end || self.y >= other.y + other.height || other.y >= self.y + self.height {
            return false;
        }
        let at_start = self.x(start) - other.x(start);
        let at_end = self.x(end) - other.x(end);
        danmaku_core::motion::swept_overlap(at_start, at_end, self.width, other.width)
    }
}

fn effective_mode(mode: Mode, style: Style) -> Option<Mode> {
    match mode {
        Mode::Top | Mode::Bottom if style.fixed_to_scroll => Some(Mode::Scroll),
        Mode::Top | Mode::Bottom | Mode::Scroll | Mode::Reverse => Some(mode),
        Mode::Advanced | Mode::Other(_) => None,
    }
}

fn max_width_bound(cue: &Cue, font_size: f32, outline: f32) -> f64 {
    let mut width = 0.0f64;
    let size = f64::from(font_size);
    for part in &cue.parts {
        match part {
            Part::Text(text) => width += (text.chars().count() as f64) * size * 2.0,
            Part::Emote { .. } => width += size * 2.2,
        }
    }
    if cue.occurrences.len() > 1 {
        width += size * 4.5;
    }
    width + f64::from(outline + if cue.own { 2. } else { 0. }) * 2.
}

#[derive(Clone, Copy)]
struct LaneTail {
    scroll_blocked_until: f64,
    reverse_blocked_until: f64,
    top_blocked_until: f64,
    bottom_blocked_until: f64,
    last_scroll_start: f64,
    last_massive_overlap: f64,
}

impl Default for LaneTail {
    fn default() -> Self {
        Self {
            scroll_blocked_until: f64::NEG_INFINITY,
            reverse_blocked_until: f64::NEG_INFINITY,
            top_blocked_until: f64::NEG_INFINITY,
            bottom_blocked_until: f64::NEG_INFINITY,
            last_scroll_start: f64::NEG_INFINITY,
            last_massive_overlap: f64::NEG_INFINITY,
        }
    }
}

struct LaneIndex {
    base_step: f32,
    area: f32,
    buckets: Vec<SmallVec<[usize; 8]>>,
    tails: Vec<LaneTail>,
    min_expires: f64,
    default_height: Option<f32>,
    max_active_height: f32,
    tracked_len: usize,
    dirty: bool,
}

impl LaneIndex {
    fn new(height: Pixels, style: Style) -> Self {
        let area = f32::from(height) * style.area;
        let base_step = (style.font_size * style.line_height).max(1.);
        let count = if area > 0. {
            (area / base_step).ceil().max(1.) as usize
        } else {
            0
        };
        Self {
            base_step,
            area,
            buckets: vec![SmallVec::new(); count],
            tails: vec![LaneTail::default(); count],
            min_expires: f64::INFINITY,
            default_height: None,
            max_active_height: 0.,
            tracked_len: 0,
            dirty: false,
        }
    }

    fn observe_default_height(&mut self, height: f32) {
        self.default_height = Some(self.default_height.map_or(height, |prev| prev.max(height)));
    }

    fn clear(&mut self) {
        for bucket in &mut self.buckets {
            bucket.clear();
        }
        for tail in &mut self.tails {
            *tail = LaneTail::default();
        }
        self.min_expires = f64::INFINITY;
        self.max_active_height = 0.;
        self.tracked_len = 0;
        self.dirty = false;
    }

    fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    fn sync(&mut self, active: &[Item]) {
        if self.dirty || self.tracked_len != active.len() {
            self.rebuild(active);
        }
    }

    fn rebuild(&mut self, active: &[Item]) {
        for bucket in &mut self.buckets {
            bucket.clear();
        }
        for tail in &mut self.tails {
            tail.scroll_blocked_until = f64::NEG_INFINITY;
            tail.reverse_blocked_until = f64::NEG_INFINITY;
            tail.top_blocked_until = f64::NEG_INFINITY;
            tail.bottom_blocked_until = f64::NEG_INFINITY;
        }
        self.min_expires = f64::INFINITY;
        self.max_active_height = 0.;
        self.tracked_len = 0;
        self.dirty = false;
        for (index, item) in active.iter().enumerate() {
            self.record(index, &item.motion, None);
        }
    }

    fn bucket_range(&self, y: f32, height: f32) -> Option<std::ops::RangeInclusive<usize>> {
        if self.buckets.is_empty() || height <= 0. {
            return None;
        }
        let max_bucket = self.buckets.len() - 1;
        let first = ((y.max(0.) / self.base_step).floor() as usize).min(max_bucket);
        let bottom = (y + height).max(0.);
        let last = if bottom <= 0. {
            0
        } else {
            (((bottom / self.base_step).ceil() as usize).saturating_sub(1)).min(max_bucket)
        };
        (first <= last).then_some(first..=last)
    }

    fn record(&mut self, index: usize, motion: &Motion, overlap_row: Option<usize>) {
        if let Some(range) = self.bucket_range(motion.y, motion.height) {
            for bucket in range {
                self.buckets[bucket].push(index);
            }
        }
        self.min_expires = self.min_expires.min(motion.expires());
        self.max_active_height = self.max_active_height.max(motion.height);
        self.tracked_len = self.tracked_len.max(index + 1);
        if !motion.time.paused() && motion.height <= self.base_step + 1e-3 {
            match motion.mode {
                Mode::Scroll | Mode::Reverse | Mode::Top => {
                    let row = (motion.y / self.base_step).round().max(0.) as usize;
                    if (motion.y - row as f32 * self.base_step).abs() <= 1e-2
                        && let Some(tail) = self.tails.get_mut(row)
                    {
                        match motion.mode {
                            Mode::Scroll if motion.velocity < 0. => {
                                let clear = (motion.start + (motion.width + 2.) / (-motion.velocity))
                                    .min(motion.end);
                                tail.scroll_blocked_until = tail.scroll_blocked_until.max(clear);
                                tail.last_scroll_start = tail.last_scroll_start.max(motion.start);
                            }
                            Mode::Reverse if motion.velocity > 0. => {
                                let clear = (motion.start + (motion.width + 2.) / motion.velocity)
                                    .min(motion.end);
                                tail.reverse_blocked_until = tail.reverse_blocked_until.max(clear);
                                tail.last_scroll_start = tail.last_scroll_start.max(motion.start);
                            }
                            Mode::Top => {
                                tail.top_blocked_until = tail.top_blocked_until.max(motion.end);
                            }
                            _ => {}
                        }
                    }
                }
                Mode::Bottom => {
                    let offset = self.area - motion.height - motion.y;
                    let row = (offset / self.base_step).round().max(0.) as usize;
                    if (offset - row as f32 * self.base_step).abs() <= 1e-2
                        && let Some(tail) = self.tails.get_mut(row)
                    {
                        tail.bottom_blocked_until = tail.bottom_blocked_until.max(motion.end);
                    }
                }
                Mode::Advanced | Mode::Other(_) => {}
            }
        }
        if let Some(row) = overlap_row
            && let Some(tail) = self.tails.get_mut(row)
        {
            tail.last_massive_overlap = tail.last_massive_overlap.max(motion.start);
        }
    }

    fn row_tail_blocked(&self, row: usize, mode: Mode, start: f64) -> bool {
        let Some(tail) = self.tails.get(row) else {
            return false;
        };
        match mode {
            Mode::Scroll => start < tail.scroll_blocked_until,
            Mode::Reverse => start < tail.reverse_blocked_until,
            Mode::Top => start < tail.top_blocked_until,
            Mode::Bottom => start < tail.bottom_blocked_until,
            Mode::Advanced | Mode::Other(_) => true,
        }
    }

    fn massive_spacings(&self, style: Style, lanes: usize) -> (f64, f64) {
        if lanes == 0 {
            return (f64::INFINITY, f64::INFINITY);
        }
        let duration = f64::from(style.scroll_duration).max(0.01);
        let free_spacing = if lanes > 24 {
            let free_per_lane = (MAX_MASSIVE_ACTIVE / lanes).max(3) as f64;
            duration / free_per_lane
        } else {
            0.
        };
        let overlap_per_lane = (MAX_MASSIVE_ACTIVE / (lanes * 2).max(1)).clamp(2, 6) as f64;
        (free_spacing, duration / overlap_per_lane)
    }

    fn count_conflicts(&self, motion: &Motion, active: &[Item], limit: usize) -> usize {
        if limit == 0 {
            return 0;
        }
        let Some(range) = self.bucket_range(motion.y, motion.height) else {
            return 0;
        };
        let first = *range.start();
        let last = *range.end();
        if first == last {
            let mut count = 0;
            for &idx in &self.buckets[first] {
                if motion.overlaps(&active[idx].motion) {
                    count += 1;
                    if count >= limit {
                        break;
                    }
                }
            }
            return count;
        }
        let mut seen = SmallVec::<[usize; 16]>::new();
        for bucket in range {
            for &idx in &self.buckets[bucket] {
                if !seen.contains(&idx) && motion.overlaps(&active[idx].motion) {
                    seen.push(idx);
                    if seen.len() >= limit {
                        return seen.len();
                    }
                }
            }
        }
        seen.len()
    }

    #[allow(clippy::too_many_arguments)]
    fn can_admit(
        &self,
        cue: &Cue,
        mode: Mode,
        position: f64,
        viewport: Pixels,
        style: Style,
        active: &[Item],
        has_paused: bool,
    ) -> bool {
        if cue.own {
            return true;
        }
        let font_size = cue_size(cue, style);
        let min_height = font_size + style.outline * 2.;
        if min_height > self.area {
            return false;
        }
        if cue.position < position {
            let max_duration = match mode {
                Mode::Top | Mode::Bottom => f64::from(style.fixed_duration).max(0.01),
                _ if !style.fixed_speed => f64::from(style.scroll_duration).max(0.01),
                _ => {
                    f64::from(style.scroll_duration).max(0.01)
                        * (1.
                            + max_width_bound(cue, font_size, style.outline)
                                / f64::from(viewport).max(1.))
                }
            };
            if cue.position + max_duration <= position {
                return false;
            }
        }
        let scaled_height = self.default_height.map(|height| {
            (height - style.outline * 2.).max(0.) * (font_size / style.font_size.max(1.))
                + style.outline * 2.
        });
        if has_paused
            || min_height > self.base_step + 1e-3
            || self.max_active_height > self.base_step + 1e-3
            || scaled_height.is_none_or(|height| height > self.base_step + 1e-3)
            || cue.parts.iter().any(|part| matches!(part, Part::Emote { .. }))
        {
            return true;
        }
        let lanes = ((self.area - min_height) / self.base_step) as usize + 1;
        let allow_massive = style.massive && !matches!(mode, Mode::Top | Mode::Bottom);
        let (free_spacing, overlap_spacing) = if allow_massive {
            self.massive_spacings(style, lanes)
        } else {
            (0., f64::INFINITY)
        };
        let mut probe = Motion::zero_width(cue.position, mode, min_height, viewport, style);
        for row in 0..lanes {
            let tail_blocked = self.row_tail_blocked(row, mode, cue.position);
            if !allow_massive {
                if tail_blocked {
                    continue;
                }
                probe.y = if mode == Mode::Bottom {
                    self.area - min_height - row as f32 * self.base_step
                } else {
                    row as f32 * self.base_step
                };
                if self.count_conflicts(&probe, active, 1) == 0 {
                    return true;
                }
            } else {
                let tail = self.tails.get(row).copied().unwrap_or_default();
                let eligible_free = !tail_blocked
                    && (free_spacing <= 0. || cue.position >= tail.last_scroll_start + free_spacing);
                let eligible_overlap = cue.position >= tail.last_massive_overlap + overlap_spacing;
                if !eligible_free && !eligible_overlap {
                    continue;
                }
                probe.y = row as f32 * self.base_step;
                if eligible_free && self.count_conflicts(&probe, active, 1) == 0 {
                    return true;
                }
                if eligible_overlap
                    && self.count_conflicts(&probe, active, MAX_MASSIVE_OVERLAP) < MAX_MASSIVE_OVERLAP
                {
                    return true;
                }
            }
        }
        false
    }

    fn choose_lane(
        &self,
        motion: &mut Motion,
        active: &[Item],
        style: Style,
        own: bool,
        has_paused: bool,
    ) -> Option<Option<usize>> {
        if motion.height > self.area {
            return None;
        }
        let step = self.base_step.max(motion.height);
        let aligned = !has_paused && (step - self.base_step).abs() <= 1e-3;
        let lanes = ((self.area - motion.height) / step) as usize + 1;
        let allow_massive = !own && style.massive && motion.velocity != 0.;
        let (free_spacing, overlap_spacing) = if allow_massive {
            self.massive_spacings(style, lanes)
        } else {
            (0., f64::INFINITY)
        };
        let mut best: Option<(usize, f32, Option<usize>)> = None;
        for row in 0..lanes {
            let offset = row as f32 * step;
            motion.y = if motion.mode == Mode::Bottom {
                self.area - motion.height - offset
            } else {
                offset
            };
            if !own && !allow_massive {
                if aligned && self.row_tail_blocked(row, motion.mode, motion.start) {
                    continue;
                }
                if self.count_conflicts(motion, active, 1) == 0 {
                    return Some(None);
                }
            } else if own {
                let limit = best.map_or(usize::MAX, |(conflicts, _, _)| conflicts);
                let conflicts = self.count_conflicts(motion, active, limit);
                if conflicts == 0 {
                    return Some(None);
                }
                if conflicts < limit {
                    best = Some((conflicts, motion.y, None));
                }
            } else {
                let tail = self.tails.get(row).copied().unwrap_or_default();
                let eligible_free = !(aligned && self.row_tail_blocked(row, motion.mode, motion.start))
                    && (free_spacing <= 0. || motion.start >= tail.last_scroll_start + free_spacing);
                let eligible_overlap = motion.start >= tail.last_massive_overlap + overlap_spacing;
                if !eligible_free && !eligible_overlap {
                    continue;
                }
                let limit = if eligible_overlap {
                    best.map_or(MAX_MASSIVE_OVERLAP, |(conflicts, _, _)| conflicts)
                } else {
                    1
                };
                let conflicts = self.count_conflicts(motion, active, limit);
                if conflicts == 0 && eligible_free {
                    return Some(None);
                }
                if eligible_overlap && conflicts < limit {
                    best = Some((conflicts, motion.y, Some(row)));
                }
            }
        }
        if let Some((_, y, overlap_row)) = best {
            motion.y = y;
            Some(overlap_row)
        } else {
            None
        }
    }
}

#[cfg(target_os = "macos")]
fn choose_lane<'a>(
    motion: &mut Motion,
    active: impl Iterator<Item = &'a Item> + Clone,
    height: Pixels,
    style: Style,
    own: bool,
) -> bool {
    let area = f32::from(height) * style.area;
    let step = (style.font_size * style.line_height).max(motion.height);
    if motion.height > area {
        return false;
    }
    let mut best = (usize::MAX, 0.);
    for row in 0..=((area - motion.height) / step) as usize {
        let offset = row as f32 * step;
        motion.y = if motion.mode == Mode::Bottom {
            area - motion.height - offset
        } else {
            offset
        };
        let conflicts = active
            .clone()
            .filter(|other| motion.overlaps(&other.motion))
            .take(if own || (style.massive && motion.velocity != 0.) {
                best.0
            } else {
                1
            })
            .count();
        if conflicts == 0 {
            return true;
        }
        if conflicts < best.0 {
            best = (conflicts, motion.y);
        }
    }
    motion.y = best.1;
    own || (style.massive && motion.velocity != 0.)
}

struct Jump {
    seconds: u64,
    underline: Bounds<Pixels>,
    color: Hsla,
}

fn jump_time(text: &str, duration: f64) -> Option<(std::ops::Range<usize>, u64)> {
    if duration <= 0. || !text.contains([':', '：']) {
        return None;
    }
    let (range, seconds) = ui_core::content_links::danmaku_timecode(text)?;
    ((seconds as f64) < duration).then_some((range, seconds))
}

struct Text {
    #[cfg(target_os = "macos")]
    bitmap: raster::Bitmap,
    jump: Option<Jump>,
    counter: Option<Box<Counter>>,
    parts: Vec<TextPart>,
    width: Pixels,
    height: Pixels,
    padding_x: Pixels,
    outline: f32,
    own: bool,
}

struct TextPart {
    line: Arc<LineLayout>,
    offset: Point<Pixels>,
    color: Hsla,
    gradient_width: Option<Pixels>,
    edge: color::Edge,
    emote: Option<Box<Emote>>,
}

struct Emote {
    url: Arc<str>,
    bounds: Bounds<Pixels>,
    image: Option<Arc<RenderImage>>,
    frame: usize,
}

impl TextPart {
    fn has_emoji(&self) -> bool {
        self.line
            .runs
            .iter()
            .any(|run| run.glyphs.iter().any(|glyph| glyph.is_emoji))
    }
}

impl Emote {
    fn update(
        &mut self,
        elapsed: Duration,
        window: &mut Window,
        cx: &mut App,
        load: impl FnOnce(&Arc<str>, &mut Window, &mut App) -> Option<Arc<RenderImage>>,
    ) -> bool {
        if self.image.is_none() {
            self.image = load(&self.url, window, cx);
        }
        self.frame = 0;
        let Some(image) = &self.image else { return false };
        if image.frame_count() <= 1 || cx.reduce_motion() {
            return false;
        }
        self.frame = emote::frame_at(image, elapsed);
        true
    }

    fn paint(&self, origin: Point<Pixels>, window: &mut Window) -> bool {
        let Some(image) = &self.image else { return false };
        let scale = window.scale_factor();
        let bounds = snap_image_bounds(origin + self.bounds.origin, self.bounds.size, scale);
        if !bounds.intersects(&window.content_mask().bounds) {
            return true;
        }
        let fit = ObjectFit::Contain.get_bounds(bounds, image.size(self.frame));
        let fit = snap_image_bounds(fit.origin, fit.size, scale);
        window
            .paint_image(bounds, fit, Default::default(), image.clone(), self.frame, false)
            .is_ok()
    }
}

fn snap_image_bounds(origin: Point<Pixels>, extent: Size<Pixels>, scale: f32) -> Bounds<Pixels> {
    let snap = |value: Pixels| px((f32::from(value) * scale).round() / scale);
    let extent = size(
        px((f32::from(extent.width) * scale).round().max(1.) / scale),
        px((f32::from(extent.height) * scale).round().max(1.) / scale),
    );
    Bounds::new(point(snap(origin.x), snap(origin.y)), extent)
}

impl Text {
    fn has_bitmap(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            matches!(self.bitmap, raster::Bitmap::Visible(_))
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    fn regular(
        cue: &Cue,
        font_size: f32,
        outline: f32,
        duration: f64,
        mut layout: impl FnMut(String, f32) -> Arc<LineLayout>,
    ) -> Self {
        let color: Hsla = rgb(cue.color).into();
        let padding_x = px(outline + if cue.own { 2. } else { 0. });
        let mut width = px(0.);
        let mut height = px(font_size);
        let mut parts = Vec::with_capacity(cue.parts.len());
        let mut jump = None;
        for part in &cue.parts {
            let (text, url) = match part {
                Part::Text(text) => (text.as_str(), None),
                Part::Emote { label, url } if label.is_empty() && cue.parts.len() == 1 => {
                    ("[表情]", Some(url))
                }
                Part::Emote { label, url } => (label.as_str(), Some(url)),
            };
            let mut line = layout(text.replace(['\n', '\r'], " "), font_size);
            let mut offset = point(width, px(0.));
            let emote = if let Some(url) = url {
                let side = px(font_size * 1.35);
                let slot = line.width.clamp(side, side * 1.6);
                let bounds = Bounds::new(point(width, px(0.)), size(slot, side));
                if line.width > slot {
                    line = layout(text.replace(['\n', '\r'], " "), font_size * (slot / line.width));
                }
                offset.x += (slot - line.width) / 2.;
                height = height.max(side);
                width += slot;
                Some(Box::new(Emote { url: url.clone(), bounds, image: None, frame: 0 }))
            } else {
                if let Some((range, seconds)) = jump_time(text, duration) {
                    let start = line.x_for_index(range.start);
                    let end = line.x_for_index(range.end);
                    jump = Some(Jump {
                        seconds,
                        underline: Bounds::new(
                            point(padding_x + width + start, px(0.)),
                            size(end - start, px((font_size / 16.).max(1.))),
                        ),
                        color,
                    });
                }
                width += line.width;
                None
            };
            height = height.max(line.ascent + line.descent);
            parts.push(TextPart {
                edge: color::Edge::new(line.font_size.into(), outline, cue.color, cue.colorful),
                line,
                offset,
                color,
                gradient_width: None,
                emote,
            });
        }
        let center = height / 2. + px(outline);
        for part in &mut parts {
            part.gradient_width = cue.colorful.then_some(width);
            part.offset.y = center + (part.line.ascent - part.line.descent) / 2.;
            if let Some(emote) = &mut part.emote {
                emote.bounds.origin.y = center - emote.bounds.size.height / 2.;
            }
        }
        if let Some(jump) = &mut jump {
            jump.underline.origin.y = center + px(font_size * 0.45);
        }
        Self {
            #[cfg(target_os = "macos")]
            bitmap: Default::default(),
            jump,
            counter: None,
            parts,
            width: width + padding_x * 2.,
            height: height + px(outline * 2.),
            padding_x,
            outline,
            own: cue.own,
        }
    }

    fn bounds(&self, origin: Point<Pixels>) -> Bounds<Pixels> {
        Bounds::new(origin, size(self.width, self.height)).dilate(px(self.outline + 1.))
    }

    fn paint(&self, origin: Point<Pixels>, opacity: f32, stable_glyphs: bool, window: &mut Window) {
        if opacity <= 0. {
            return;
        }
        if self.own {
            window.paint_quad(quad(
                Bounds::new(origin, size(self.width, self.height)),
                px(2.),
                gpui_kit::transparent_black(),
                px(self.outline.max(1.)),
                rgb(0x49d687).opacity(opacity),
                gpui_kit::BorderStyle::Solid,
            ));
        }
        if let Some(jump) = &self.jump {
            window.paint_quad(gpui_kit::fill(
                Bounds::new(origin + jump.underline.origin, jump.underline.size),
                jump.color.opacity(opacity),
            ));
        }
        if stable_glyphs {
            window.with_glyph_translation(point(origin.x, px(0.)), |window| {
                self.paint_text(point(px(0.), origin.y), origin.x, opacity, window);
            });
        } else {
            self.paint_text(origin, px(0.), opacity, window);
        }
    }

    fn paint_text(&self, origin: Point<Pixels>, offset_x: Pixels, opacity: f32, window: &mut Window) {
        let mask = window.content_mask().bounds;
        if let Some(counter) = &self.counter {
            counter.paint(origin, offset_x, opacity, window);
        }
        #[cfg(target_os = "macos")]
        if let raster::Bitmap::Visible(line) = &self.bitmap
            && line.paint(origin + point(offset_x, px(0.)), window)
        {
            return;
        }
        for part in &self.parts {
            if let Some(emote) = &part.emote
                && emote.paint(origin + point(self.padding_x + offset_x, px(0.)), window)
            {
                continue;
            }
            let origin = origin + part.offset + point(self.padding_x, px(0.));
            let line = &part.line;
            if origin.y < mask.top() - line.font_size || origin.y > mask.bottom() + line.font_size {
                continue;
            }
            let left = mask.left() - line.font_size - offset_x;
            let right = mask.right() + line.font_size - offset_x;
            let glyphs = || {
                line.runs.iter().flat_map(|run| {
                    run.glyphs.iter().filter_map(move |glyph| {
                        let at = origin + glyph.position;
                        (at.x >= left && at.x <= right).then_some((run.font_id, glyph, at))
                    })
                })
            };
            let glyph_color = |position: Pixels| {
                let color = if let Some(span) = part.gradient_width {
                    vip_color((part.offset.x + position + line.font_size * 0.5) / span.max(px(1.)))
                } else {
                    part.color
                };
                color.opacity(opacity)
            };
            if self.outline > 0. {
                let edge = part.edge;
                window.paint_layer(|window| {
                    for (font, glyph, at) in glyphs().filter(|(_, glyph, _)| !glyph.is_emoji) {
                        if edge.halo {
                            let halo = Hsla::from(rgb(0xffffff)).opacity(edge.stroke_alpha * opacity);
                            for (x, y) in [(-1., 0.), (1., 0.), (0., -1.), (0., 1.)] {
                                let offset = point(px(edge.width * x), px(edge.width * y));
                                let _ = window.paint_glyph(
                                    at + offset,
                                    font,
                                    glyph.id,
                                    line.font_size,
                                    halo,
                                );
                            }
                        } else {
                            let _ = window.paint_glyph_outline(
                                at,
                                font,
                                glyph.id,
                                line.font_size,
                                px(edge.width),
                                glyph_color(glyph.position.x).opacity(edge.stroke_alpha),
                            );
                        }
                    }
                });
            }
            window.paint_layer(|window| {
                for (font, glyph, at) in glyphs() {
                    if glyph.is_emoji {
                        let _ = window.paint_emoji(at, font, glyph.id, line.font_size);
                        continue;
                    }
                    let color = glyph_color(glyph.position.x);
                    let _ = window.paint_glyph(at, font, glyph.id, line.font_size, color);
                }
            });
        }
    }
}

fn shape(text: String, size: f32, font: &Font, window: &Window) -> Arc<LineLayout> {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        ..Default::default()
    };
    window.text_system().layout_line(text, px(size), &[run], None)
}

fn cue_size(cue: &Cue, style: Style) -> f32 {
    let size = cue.font_size.map_or(25, NonZeroU32::get);
    (style.font_size * (size as f32 / 25.)).clamp(1., 256.)
}

pub fn vip_color(fraction: f32) -> Hsla {
    let [pink, violet, blue] = color::VIP.map(rgb);
    let (start, end, fraction) = if fraction < 0.5 {
        (pink, violet, fraction * 2.)
    } else {
        (violet, blue, fraction * 2. - 1.)
    };
    let t = fraction.clamp(0., 1.);
    let mix = |a: f32, b: f32| a * (1. - t) + b * t;
    Rgba {
        r: mix(start.r, end.r),
        g: mix(start.g, end.g),
        b: mix(start.b, end.b),
        a: 1.,
    }
    .into()
}

struct AdvancedEntry {
    id: Option<NonZeroU64>,
    start: f64,
    time: CueTime,
    motion: Arc<Advanced>,
    text: AdvancedText,
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::danmaku::{Coordinate, Layer, Trajectory};

    #[cfg(target_os = "macos")]
    pub(super) fn apple_app() -> gpui::TestAppContext {
        gpui::TestAppContext::build_with_text_system(
            gpui::TestDispatcher::new(0),
            None,
            Arc::new(gpui_platform_macos::AppleTextSystem::new()),
        )
    }

    #[cfg(target_os = "macos")]
    pub(super) fn fading_vip() -> Cue {
        let center = [Coordinate::Relative(0.5); 2];
        Cue {
            occurrences: Default::default(),
            position: 0.,
            mode: Mode::Advanced,
            font_size: None,
            color: 0xffffff,
            colorful: true,
            parts: Default::default(),
            own: false,
            advanced: Some(Arc::new(Advanced {
                layer: Layer { segment: 1, order: 0 },
                text: "VIP MWMW".into(),
                family: None,
                trajectory: Trajectory::Line { from: center, to: center },
                alpha: (1., 0.),
                duration: 6.,
                travel: 0.,
                delay: 0.,
                ease_in: false,
                outline: true,
                rotation: 225.,
                horizontal_scale: -0.8,
            })),
        }
    }

    #[test]
    fn jumps_only_to_a_single_time_inside_the_video() {
        for (text, label, expected) in [
            ("前方高能，空降 02:35", "02:35", 155),
            ("指路1：02：03！", "1：02：03", 3723),
            ("00:00", "00:00", 0),
            ("123:45", "123:45", 7425),
        ] {
            let (range, seconds) = jump_time(text, 7500.).unwrap();
            assert_eq!((&text[range], seconds), (label, expected));
        }
        for text in [
            "01:25 到 02:32",
            "1:60",
            "1:02:64",
            "1：02：64",
            "1：60：01",
            "1234:56",
            "空降 155",
            "https://example.com/0:12",
            "2:30",
            "2:31",
        ] {
            assert_eq!(jump_time(text, 150.), None, "{text}");
        }
        assert_eq!(jump_time("0:00", 0.), None);
    }

    pub(super) fn layout() -> Layout {
        let style = Style {
            font_size: 20.,
            font_weight: 400,
            outline: 0.,
            line_height: 1.,
            opacity: 1.,
            area: 1.,
            scroll_duration: 6.,
            fixed_duration: 4.,
            massive: false,
            fixed_to_scroll: false,
            fixed_speed: false,
        };
        let mut layout =
            Layout::new(Arc::default(), style, size(px(500.), px(200.)), Font::default(), 0., 1.);
        layout.position = 2.;
        layout
    }

    #[test]
    fn scrolling_overlay_leaves_stationary_controls_untouched_and_stops_when_paused() {
        use gpui_kit::{AppContext, Render, TestAppContext, TestDispatcher, ViewElement};

        struct Player {
            overlay: Entity<Overlay>,
            cues: Arc<Vec<Cue>>,
            renders: usize,
        }

        impl Render for Player {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                self.renders += 1;
                div()
                    .size_full()
                    .children((0..300).map(|i| div().id(i).absolute().size(px(8.)).bg(rgb(0x123456))))
                    .child(ViewElement::new(VideoOverlay {
                        overlay: self.overlay.clone(),
                        cues: self.cues.clone(),
                        style: Style { outline: color::STANDARD_OUTLINE, ..layout().style },
                        timeline: Timeline::Video {
                            duration: 120.,
                            picture: size(px(608.), px(1080.)),
                            seek_revision: 0,
                            interaction: None,
                            mask: None,
                        },
                    }))
            }
        }

        use gpui_kit::InteractiveElement;
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let (player, cx) = app.add_window_view(|_, cx| Player {
            overlay: cx.new(|_| {
                let overlay = Overlay::default();
                overlay.state.borrow_mut().clock.observe(1., true, 1., Instant::now());
                overlay
            }),
            cues: Arc::new(vec![Cue {
                occurrences: Default::default(),
                position: 0.,
                mode: Mode::Scroll,
                font_size: None,
                color: 0xffffff,
                colorful: true,
                parts: smallvec::smallvec![Part::Text("moving".into())],
                advanced: None,
                own: false,
            }]),
            renders: 0,
        });
        cx.run_until_parked();
        let (overlay, initial) = cx.update(|_, cx| {
            let player = player.read(cx);
            (player.overlay.clone(), player.renders)
        });
        let line = cx.update(|window, cx| {
            let state = overlay.read(cx).state.borrow();
            let layout = state.layout.as_ref().unwrap();
            assert_eq!(layout.size, window.viewport_size());
            assert_eq!(layout.active[0].motion.x(0.), f64::from(window.viewport_size().width));
            let part = &layout.active[0].text.parts[0];
            assert_eq!(part.gradient_width, Some(part.line.width));
            part.line.clone()
        });
        for tick in 1..=60 {
            cx.update(|window, cx| {
                let mut clock = Clock::default();
                clock.observe(1. + f64::from(tick) / 60., tick < 60, 1., Instant::now());
                overlay.update(cx, |overlay, cx| overlay.set_video_clock(clock, window, cx));
                assert_eq!(window.simulate_next_frame(cx), 1);
            });
            cx.run_until_parked();
        }
        cx.update(|window, cx| {
            assert_eq!(window.simulate_next_frame(cx), 0);
            let state = overlay.read(cx).state.borrow();
            let layout = state.layout.as_ref().unwrap();
            assert_eq!(layout.position, 2.);
            assert!(Arc::ptr_eq(&line, &layout.active[0].text.parts[0].line));
            assert_eq!(player.read(cx).renders - initial, 0);
        });
    }

    fn sample_text() -> Text {
        Text {
            #[cfg(target_os = "macos")]
            bitmap: Default::default(),
            jump: None,
            counter: None,
            parts: Vec::new(),
            width: px(100.),
            height: px(20.),
            padding_x: px(0.),
            outline: 0.,
            own: false,
        }
    }

    #[test]
    fn hover_pauses_only_the_target_and_preserves_its_remaining_travel() {
        let mut layout = layout();
        let target = NonZeroU64::new(1);
        let viewport = Bounds::new(Point::default(), layout.size);
        for id in [target, NonZeroU64::new(2)] {
            let text = sample_text();
            let motion = Motion::new(0., Mode::Scroll, &text, layout.size.width, layout.style);
            layout.active.push(Item { id, text, motion });
        }
        let positions = |layout: &Layout| {
            layout
                .draw_cues(viewport)
                .map(|cue| cue.placement.origin.x)
                .collect::<Vec<_>>()
        };
        layout.advance(3., target);
        assert_eq!(positions(&layout), [px(300.), px(200.)]);
        layout.advance(7., target);
        assert_eq!(positions(&layout), [px(300.)]);
        assert!(!layout.has_animation());
        assert_eq!(layout.next_visual_change(), None);
        layout.advance(60., None);
        assert_eq!(positions(&layout), [px(300.)]);
        assert!(layout.has_animation());
        layout.advance(61., None);
        assert_eq!(positions(&layout), [px(200.)]);
        layout.advance(62., target);
        layout.advance(65., None);
        assert_eq!(positions(&layout), [px(200.)]);
        assert_eq!(layout.next_visual_change(), Some(68.));
        layout.advance(68., None);
        assert!(positions(&layout).is_empty());
    }

    fn advanced_entry(id: Option<NonZeroU64>) -> AdvancedEntry {
        AdvancedEntry {
            id,
            start: 0.,
            time: CueTime::default(),
            motion: Arc::new(Advanced {
                layer: Layer { segment: 1, order: 0 },
                text: "测试".into(),
                family: None,
                trajectory: Trajectory::Line {
                    from: [Coordinate::Absolute(0.); 2],
                    to: [Coordinate::Relative(1.), Coordinate::Absolute(0.)],
                },
                alpha: (1., 0.),
                duration: 8.,
                travel: 8.,
                delay: 0.,
                ease_in: false,
                outline: false,
                rotation: 0.,
                horizontal_scale: 1.,
            }),
            text: AdvancedText::Plain(sample_text()),
        }
    }

    #[test]
    fn advanced_preload_is_bounded_and_discarded_when_the_timeline_changes() {
        let mut app = gpui_kit::TestAppContext::build(gpui_kit::TestDispatcher::new(0), None);
        let cx = app.add_empty_window();
        cx.draw(Point::default(), size(px(500.), px(200.)), |_, _| {
            canvas(
                |_, _, _| (),
                |_, _, window, cx| {
                    let mut layout = layout();
                    let mut motion = advanced_entry(None).motion;
                    Arc::make_mut(&mut motion).alpha = (1., 1.);
                    let cue = Cue {
                        occurrences: Default::default(),
                        position: 3.,
                        mode: Mode::Advanced,
                        font_size: None,
                        color: 0xffffff,
                        colorful: false,
                        parts: Default::default(),
                        advanced: Some(motion),
                        own: false,
                    };
                    layout.cues = Arc::new(vec![cue; MAX_PREPARED_ADVANCED + 1]);
                    layout.update(2., None, window, cx);
                    assert_eq!(layout.prepared.len(), MAX_PREPARED_ADVANCED);
                    assert!(layout.prepared[0].1.is_some());
                    assert!(layout.prepared[1].1.is_none());
                    assert!(layout.has_animation());
                    layout.update_cues(layout.cues.clone(), false);
                    assert!(layout.prepared.is_empty());
                    layout.update(2., None, window, cx);
                    layout.update(3., None, window, cx);
                    assert_eq!(layout.advanced.len(), MAX_PREPARED_ADVANCED + 1);
                    assert!(layout.prepared.is_empty());
                    layout.update(2., None, window, cx);
                    assert!(!layout.prepared.is_empty());
                    layout.advance(0., None);
                    assert!(layout.prepared.is_empty());
                },
            )
        });
    }

    #[test]
    fn advanced_refresh_tracks_delay_motion_fade_and_hover_expiry() {
        let mut layout = layout();
        let id = NonZeroU64::new(1);
        let mut entry = advanced_entry(id);
        let motion = Arc::make_mut(&mut entry.motion);
        motion.alpha = (1., 1.);
        motion.delay = 3.;
        motion.travel = 1.;
        layout.advanced.push(entry);
        assert!(!layout.has_animation());
        assert_eq!(layout.next_visual_change(), Some(3.));
        layout.advance(3., None);
        assert!(layout.has_animation());
        layout.advance(4., None);
        assert!(!layout.has_animation());
        assert_eq!(layout.next_visual_change(), Some(8.));
        layout.advance(5., id);
        assert_eq!(layout.next_visual_change(), None);
        layout.advance(6., None);
        assert_eq!(layout.next_visual_change(), Some(10.));
        Arc::make_mut(&mut layout.advanced[0].motion).alpha = (1., 0.);
        assert!(layout.has_animation());
        layout.advance(10., None);
        assert!(!layout.has_animation());
        assert!(layout.advanced.is_empty());
    }

    #[test]
    fn fixed_and_advanced_cues_keep_their_remaining_time_after_hover() {
        let mut layout = layout();
        let fixed = NonZeroU64::new(1);
        let advanced = NonZeroU64::new(2);
        let text = sample_text();
        let motion = Motion::new(0., Mode::Top, &text, layout.size.width, layout.style);
        layout.active.push(Item { id: fixed, motion, text });
        layout.advanced.push(advanced_entry(advanced));
        let stage = Bounds::new(point(px(10.), px(20.)), size(px(500.), px(400.)));
        let positions: Vec<_> = layout.draw_cues(stage).map(|cue| cue.placement.origin).collect();
        assert_eq!(positions, [point(px(210.), px(20.)), point(px(228.75), px(20.))]);
        let viewport = Bounds::new(Point::default(), layout.size);
        layout.advance(6., fixed);
        assert_eq!(layout.draw_cues(viewport).count(), 2);
        layout.advance(7., advanced);
        assert_eq!(layout.next_visual_change(), Some(9.));
        layout.advance(20., advanced);
        let frame = layout.draw_cues(viewport).next().unwrap().placement;
        assert_eq!(frame.origin.x, px(468.75));
        assert_eq!(frame.opacity, 0.25);
        layout.advance(21., None);
        layout.advance(22., None);
        assert_eq!(layout.draw_cues(viewport).next().unwrap().placement.opacity, 0.125);
        layout.advance(23., None);
        assert!(layout.advanced.is_empty());
    }

    #[test]
    fn static_emote_paints_on_load_and_reuses_the_same_image() {
        use gpui::{TestAppContext, TestDispatcher};
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let cx = app.add_empty_window();
        cx.draw(Default::default(), size(px(100.), px(100.)), |_, _| {
            canvas(
                |_, _, _| (),
                |bounds, _, window, cx| {
                    let mut emote = Emote { url: "local".into(), bounds, image: None, frame: 0 };
                    let image = Arc::new(RenderImage::new([image::Frame::new(
                        image::RgbaImage::from_pixel(8, 8, image::Rgba([255; 4])),
                    )]));
                    assert!(!emote.update(Duration::ZERO, window, cx, |_, _, _| None));
                    assert!(!emote.paint(Default::default(), window));
                    assert!(!emote.update(Duration::ZERO, window, cx, |_, _, _| Some(image.clone())));
                    assert!(emote.paint(Default::default(), window));
                    assert!(window.has_image_atlas_entry(&image));
                    assert!(
                        !emote.update(Duration::from_secs(1), window, cx, |_, _, _| panic!(
                            "loaded twice"
                        ))
                    );
                    assert!(Arc::ptr_eq(emote.image.as_ref().unwrap(), &image));
                },
            )
            .size_full()
        });
    }

    #[test]
    fn counts_follow_body_and_emotes_and_contribute_to_lane_width() {
        let cue = Cue {
            occurrences: [1, 2]
                .into_iter()
                .filter_map(NonZeroU64::new)
                .map(|id| Occurrence { id, delay: Duration::ZERO })
                .collect(),
            position: 0.,
            mode: Mode::Scroll,
            font_size: None,
            color: 0xffffff,
            colorful: false,
            parts: smallvec::smallvec![
                Part::Text("妈妈！".into()),
                Part::Emote {
                    label: "喵".into(),
                    url: "https://i0.hdslb.com/cat".into()
                },
            ],
            advanced: None,
            own: false,
        };
        let mut shaped = Vec::new();
        let mut layout = |label: String, size: f32| {
            let line = LineLayout {
                font_size: px(size),
                width: px(size * label.chars().count() as f32),
                ascent: px(size * 0.8),
                descent: px(size * 0.2),
                runs: Vec::new(),
                len: label.len(),
            };
            shaped.push(label);
            Arc::new(line)
        };
        let mut text = Text::regular(&cue, 20., 1., 0., &mut layout);
        let body_width = text.width;
        text.add_counter(&cue, 20., layout);
        assert_eq!(shaped, ["妈妈！", "喵", "×", "2"]);
        let image = text.parts[1].emote.as_ref().unwrap();
        assert_eq!(image.bounds.left(), text.parts[0].line.width);
        assert!(text.width > body_width);
        assert_eq!(body_width, image.bounds.right() + px(2.));
        assert!(text.height >= image.bounds.size.height);
    }

    #[test]
    fn overlay_resumes_painting_when_clock_resumes_below_stalled_limit() {
        use gpui_kit::{AppContext, Render, TestAppContext, TestDispatcher, ViewElement};

        struct Player {
            overlay: Entity<Overlay>,
            cues: Arc<Vec<Cue>>,
        }

        impl Render for Player {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full().child(ViewElement::new(VideoOverlay {
                    overlay: self.overlay.clone(),
                    cues: self.cues.clone(),
                    style: Style { outline: color::STANDARD_OUTLINE, ..layout().style },
                    timeline: Timeline::Video {
                        duration: 120.,
                        picture: size(px(608.), px(1080.)),
                        seek_revision: 0,
                        interaction: None,
                        mask: None,
                    },
                }))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let stalled_at = Instant::now() - Duration::from_secs(1);
        let (player, cx) = app.add_window_view(|_, cx| Player {
            overlay: cx.new(|_| {
                let overlay = Overlay::default();
                overlay.state.borrow_mut().clock.observe(1., true, 1., stalled_at);
                overlay
            }),
            cues: Arc::new(vec![Cue {
                occurrences: Default::default(),
                position: 0.,
                mode: Mode::Scroll,
                font_size: None,
                color: 0xffffff,
                colorful: false,
                parts: smallvec::smallvec![Part::Text("moving".into())],
                advanced: None,
                own: false,
            }]),
        });
        cx.run_until_parked();
        let overlay = cx.update(|_, cx| player.read(cx).overlay.clone());
        cx.update(|window, cx| {
            assert_eq!(window.simulate_next_frame(cx), 0);
            let mut resumed = Clock::default();
            resumed.observe(1.05, true, 1., Instant::now());
            overlay.update(cx, |overlay, cx| overlay.set_video_clock(resumed, window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let state = overlay.read(cx).state.borrow();
            let layout = state.layout.as_ref().unwrap();
            assert!(layout.position < 1.14);
            drop(state);
            assert_eq!(window.simulate_next_frame(cx), 1);
        });
    }

    #[test]
    fn scrolling_image_bounds_preserve_device_size_and_monotonic_position() {
        let round_half_toward_zero = |value: f32| {
            let truncated = value.trunc();
            let frac = value - truncated;
            if frac.abs() > 0.5 {
                truncated + value.signum()
            } else {
                truncated
            }
        };
        for scale in [1., 1.25, 1.5, 2., 3.] {
            let width_dp = 137.;
            let height_dp = 31.;
            let extent = size(px(width_dp / scale), px(height_dp / scale));
            let mut previous_left = f32::NEG_INFINITY;
            for step in -40..=500 {
                let x = step as f32 * 0.37 / scale;
                let y = 17.43 / scale;
                let bounds = snap_image_bounds(point(px(x), px(y)), extent, scale);
                let left = round_half_toward_zero(f32::from(bounds.left()) * scale);
                let right = round_half_toward_zero(f32::from(bounds.right()) * scale);
                let top = round_half_toward_zero(f32::from(bounds.top()) * scale);
                let bottom = round_half_toward_zero(f32::from(bounds.bottom()) * scale);
                assert_eq!(right - left, width_dp, "width drifted at scale={scale}, x={x}");
                assert_eq!(bottom - top, height_dp, "height drifted at scale={scale}, y={y}");
                assert!(left >= previous_left, "moved backwards at scale={scale}, x={x}");
                previous_left = left;
            }
        }
    }

    #[test]
    fn live_and_video_scrolling_cues_enable_stable_glyphs_while_fixed_cues_do_not() {
        let mut layout = layout();
        let viewport = Bounds::new(Point::default(), layout.size);
        for mode in [Mode::Scroll, Mode::Reverse, Mode::Top, Mode::Bottom] {
            let text = sample_text();
            let motion = Motion::new(0., mode, &text, layout.size.width, layout.style);
            layout.active.push(Item { id: None, text, motion });
        }
        let flags: Vec<bool> = layout
            .draw_cues(viewport)
            .map(|cue| match cue.text {
                DrawText::Regular { stable_glyphs, .. } => stable_glyphs,
                DrawText::Advanced(_) => unreachable!(),
            })
            .collect();
        assert_eq!(flags, [true, true, false, false]);
    }

    #[test]
    fn overlay_wakes_from_empty_clock_and_before_upcoming_cue_start() {
        use gpui_kit::{AppContext, Render, TestAppContext, TestDispatcher, ViewElement};

        struct Player {
            overlay: Entity<Overlay>,
            cues: Arc<Vec<Cue>>,
        }

        impl Render for Player {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full().child(ViewElement::new(VideoOverlay {
                    overlay: self.overlay.clone(),
                    cues: self.cues.clone(),
                    style: Style { outline: color::STANDARD_OUTLINE, ..layout().style },
                    timeline: Timeline::Video {
                        duration: 120.,
                        picture: size(px(608.), px(1080.)),
                        seek_revision: 0,
                        interaction: None,
                        mask: None,
                    },
                }))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let (player, cx) = app.add_window_view(|_, cx| Player {
            overlay: cx.new(|_| Overlay::default()),
            cues: Arc::new(vec![Cue {
                occurrences: Default::default(),
                position: 10.05,
                mode: Mode::Scroll,
                font_size: None,
                color: 0xffffff,
                colorful: false,
                parts: smallvec::smallvec![Part::Text("upcoming".into())],
                advanced: None,
                own: false,
            }]),
        });
        cx.run_until_parked();
        let overlay = cx.update(|_, cx| player.read(cx).overlay.clone());

        cx.update(|window, cx| {
            assert_eq!(window.simulate_next_frame(cx), 0);
            let mut clock = Clock::default();
            clock.observe(9., true, 1., Instant::now());
            overlay.update(cx, |overlay, cx| overlay.set_video_clock(clock, window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let state = overlay.read(cx).state.borrow();
            assert!(state.layout.as_ref().is_some_and(|layout| layout.position >= 9.));
            drop(state);
            assert_eq!(window.simulate_next_frame(cx), 0);

            let mut approaching = Clock::default();
            approaching.observe(10., true, 1., Instant::now());
            overlay.update(cx, |overlay, cx| overlay.set_video_clock(approaching, window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert_eq!(window.simulate_next_frame(cx), 1);
        });
    }

    #[test]
    fn update_cues_preserves_active_items_across_segment_extensions_and_resets_on_filter_removal() {
        let mut app = gpui_kit::TestAppContext::build(gpui_kit::TestDispatcher::new(0), None);
        let cx = app.add_empty_window();
        cx.draw(Point::default(), size(px(800.), px(400.)), |_, _| {
            canvas(
                |_, _, _| (),
                |_, _, window, cx| {
                    let cue = |id: u64, position: f64, text: &str| Cue {
                        occurrences: smallvec::smallvec![Occurrence {
                            id: NonZeroU64::new(id).unwrap(),
                            delay: Duration::ZERO,
                        }],
                        position,
                        mode: Mode::Scroll,
                        font_size: None,
                        color: 0xffffff,
                        colorful: false,
                        parts: smallvec::smallvec![Part::Text(text.into())],
                        advanced: None,
                        own: false,
                    };
                    let seg1 = vec![cue(1, 357., "first"), cue(2, 358., "second")];
                    let seg2 = vec![cue(3, 361., "third"), cue(4, 362., "fourth")];
                    let mut layout = Layout::new(
                        Arc::new(seg1.clone()),
                        layout().style,
                        size(px(800.), px(400.)),
                        Font::default(),
                        720.,
                        1.,
                    );
                    layout.update(358.5, None, window, cx);
                    assert_eq!(layout.active.len(), 2);

                    let mut extended = seg1.clone();
                    extended.extend(seg2.clone());
                    extended[1].occurrences.push(Occurrence {
                        id: NonZeroU64::new(99).unwrap(),
                        delay: Duration::from_secs(3),
                    });
                    layout.update_cues(Arc::new(extended.clone()), false);
                    assert_eq!(layout.position, 358.5);
                    assert_eq!(layout.active.len(), 2);

                    let mut seg2_layout = Layout::new(
                        Arc::new(seg2),
                        layout.style,
                        size(px(800.), px(400.)),
                        Font::default(),
                        720.,
                        1.,
                    );
                    seg2_layout.update(362.5, None, window, cx);
                    assert_eq!(seg2_layout.active.len(), 2);
                    seg2_layout.update_cues(Arc::new(extended), false);
                    assert_eq!(seg2_layout.position, 362.5);
                    assert_eq!(seg2_layout.active.len(), 2);

                    let filtered = vec![cue(1, 357., "first"), cue(3, 361., "third")];
                    layout.update_cues(Arc::new(filtered), false);
                    assert!(!layout.position.is_finite());

                    let early = vec![cue(10, 1., "early1"), cue(11, 2., "early2")];
                    let mut early_layout = Layout::new(
                        Arc::new(early.clone()),
                        layout.style,
                        size(px(800.), px(400.)),
                        Font::default(),
                        720.,
                        1.,
                    );
                    early_layout.update(2.5, None, window, cx);
                    assert_eq!(early_layout.active.len(), 2);
                    early_layout.update_cues(Arc::new(vec![cue(11, 2., "early2")]), false);
                    assert!(!early_layout.position.is_finite());

                    early_layout.update(2.5, None, window, cx);
                    let mut with_unblocked = vec![cue(9, 0.5, "unblocked")];
                    with_unblocked.extend(early.clone());
                    early_layout.update_cues(Arc::new(with_unblocked), false);
                    assert!(!early_layout.position.is_finite());

                    early_layout.update_cues(Arc::new(early.clone()), false);
                    early_layout.update(2.5, None, window, cx);
                    let mut sent = cue(12, 0.8, "own");
                    sent.own = true;
                    early_layout.update_cues(
                        Arc::new(vec![sent, cue(10, 1., "early1"), cue(11, 2., "early2")]),
                        false,
                    );
                    assert!(!early_layout.position.is_finite());

                    let mut hovered_layout = Layout::new(
                        Arc::new(vec![cue(20, 1., "held")]),
                        layout.style,
                        size(px(800.), px(400.)),
                        Font::default(),
                        720.,
                        1.,
                    );
                    hovered_layout.update(2., NonZeroU64::new(20), window, cx);
                    hovered_layout.update(20., NonZeroU64::new(20), window, cx);
                    assert_eq!(hovered_layout.active.len(), 1);
                    hovered_layout.update_cues(Arc::new(Vec::new()), false);
                    assert!(!hovered_layout.position.is_finite());

                    let mut live_layout = Layout::new(
                        Arc::new(vec![cue(30, 1., "live1"), cue(31, 2., "live2")]),
                        layout.style,
                        size(px(800.), px(400.)),
                        Font::default(),
                        0.,
                        1.,
                    );
                    live_layout.update(2.5, None, window, cx);
                    live_layout.update_cues(Arc::new(vec![cue(31, 2., "live2")]), true);
                    assert_eq!(live_layout.position, 2.5);
                    assert_eq!(live_layout.active.len(), 2);

                    let mut adv_motion = advanced_entry(NonZeroU64::new(40)).motion;
                    let adv = |motion: Arc<Advanced>| Cue {
                        occurrences: smallvec::smallvec![Occurrence {
                            id: NonZeroU64::new(40).unwrap(),
                            delay: Duration::ZERO,
                        }],
                        position: 1.,
                        mode: Mode::Advanced,
                        font_size: None,
                        color: 0xffffff,
                        colorful: false,
                        parts: Default::default(),
                        advanced: Some(motion),
                        own: false,
                    };
                    let mut adv_layout = Layout::new(
                        Arc::new(vec![adv(adv_motion.clone())]),
                        layout.style,
                        size(px(800.), px(400.)),
                        Font::default(),
                        120.,
                        1.,
                    );
                    adv_layout.update(2., None, window, cx);
                    Arc::make_mut(&mut adv_motion).text.push('!');
                    adv_layout.update_cues(Arc::new(vec![adv(adv_motion)]), false);
                    assert!(!adv_layout.position.is_finite());
                },
            )
        });
    }

    #[test]
    fn sync_advanced_index_rebuilds_across_cue_replacements_without_stale_indices() {
        let mut app = gpui_kit::TestAppContext::build(gpui_kit::TestDispatcher::new(0), None);
        let cx = app.add_empty_window();
        cx.draw(Point::default(), size(px(500.), px(200.)), |_, _| {
            canvas(
                |_, _, _| (),
                |_, _, window, cx| {
                    let regular = |pos: f64| Cue {
                        occurrences: Default::default(),
                        position: pos,
                        mode: Mode::Scroll,
                        font_size: None,
                        color: 0xffffff,
                        colorful: false,
                        parts: smallvec::smallvec![Part::Text("r".into())],
                        advanced: None,
                        own: false,
                    };
                    let mut motion = advanced_entry(NonZeroU64::new(1)).motion;
                    Arc::make_mut(&mut motion).duration = 20.;
                    let advanced_cue = |pos: f64| Cue {
                        occurrences: smallvec::smallvec![Occurrence {
                            id: NonZeroU64::new(999).unwrap(),
                            delay: Duration::ZERO,
                        }],
                        position: pos,
                        mode: Mode::Advanced,
                        font_size: None,
                        color: 0xffffff,
                        colorful: false,
                        parts: Default::default(),
                        advanced: Some(motion.clone()),
                        own: false,
                    };

                    let mut initial: Vec<Cue> = (0..50).map(|i| regular(i as f64 * 0.01)).collect();
                    initial.push(advanced_cue(1.));
                    let mut layout = Layout::new(
                        Arc::new(initial),
                        layout().style,
                        size(px(500.), px(200.)),
                        Font::default(),
                        120.,
                        1.,
                    );
                    layout.update(10., None, window, cx);
                    assert_eq!(layout.advanced.len(), 1);

                    for _ in 0..8 {
                        let short = Arc::new(vec![advanced_cue(2.), regular(5.)]);
                        layout.cues = short;
                        layout.position = f64::NEG_INFINITY;
                        layout.update(12., None, window, cx);
                        assert_eq!(layout.advanced.len(), 1);
                        assert_eq!(layout.advanced[0].start, 2.);
                    }
                },
            )
        });
    }

    #[test]
    fn can_admit_does_not_drop_placeable_cues_when_line_height_exceeds_step_or_text_is_narrow() {
        let mut app = gpui_kit::TestAppContext::build(gpui_kit::TestDispatcher::new(0), None);
        let cx = app.add_empty_window();
        cx.draw(Point::default(), size(px(500.), px(78.)), |_, _| {
            canvas(
                |_, _, _| (),
                |_, _, window, cx| {
                    let cue = |id: u64, position: f64, text: &str| Cue {
                        occurrences: smallvec::smallvec![Occurrence {
                            id: NonZeroU64::new(id).unwrap(),
                            delay: Duration::ZERO,
                        }],
                        position,
                        mode: Mode::Scroll,
                        font_size: None,
                        color: 0xffffff,
                        colorful: false,
                        parts: smallvec::smallvec![Part::Text(text.into())],
                        advanced: None,
                        own: false,
                    };

                    let tight_style = Style {
                        font_size: 20.,
                        line_height: 1.,
                        outline: 0.,
                        area: 1.,
                        scroll_duration: 6.,
                        fixed_duration: 4.,
                        massive: false,
                        fixed_speed: false,
                        ..layout().style
                    };
                    let mut tight = Layout::new(
                        Arc::new(vec![cue(1, 0., "a"), cue(2, 0., "b"), cue(3, 0., "c")]),
                        tight_style,
                        size(px(500.), px(78.)),
                        Font::default(),
                        60.,
                        1.,
                    );
                    tight.update(1., None, window, cx);
                    assert_eq!(tight.active.len(), 3);

                    let single_lane = Style {
                        font_size: 20.,
                        line_height: 1.6,
                        outline: 0.,
                        area: 1.,
                        scroll_duration: 6.,
                        fixed_duration: 4.,
                        massive: false,
                        fixed_speed: false,
                        ..layout().style
                    };
                    let mut narrow = Layout::new(
                        Arc::new(vec![cue(1, 0., "x"), cue(2, 0.25, "i")]),
                        single_lane,
                        size(px(500.), px(32.)),
                        Font::default(),
                        60.,
                        1.,
                    );
                    narrow.update(1., None, window, cx);
                    assert_eq!(narrow.active.len(), 2);
                },
            )
        });
    }

    #[test]
    fn lane_index_prevents_overlap_in_standard_mode_and_bounds_massive_bursts_while_admitting_own() {
        let mut app = gpui_kit::TestAppContext::build(gpui_kit::TestDispatcher::new(0), None);
        let cx = app.add_empty_window();
        cx.draw(Point::default(), size(px(1200.), px(400.)), |_, _| {
            canvas(
                |_, _, _| (),
                |_, _, window, cx| {
                    let make_cues = |count: usize, own_last: bool| -> Arc<Vec<Cue>> {
                        Arc::new(
                            (0..count)
                                .map(|i| Cue {
                                    occurrences: smallvec::smallvec![Occurrence {
                                        id: NonZeroU64::new(i as u64 + 1).unwrap(),
                                        delay: Duration::ZERO,
                                    }],
                                    position: 10. + (i as f64) * 0.005,
                                    mode: match i % 4 {
                                        0 => Mode::Scroll,
                                        1 => Mode::Reverse,
                                        2 => Mode::Top,
                                        _ => Mode::Bottom,
                                    },
                                    font_size: None,
                                    color: 0xffffff,
                                    colorful: false,
                                    parts: smallvec::smallvec![Part::Text(format!("弹幕内容 {i}"))],
                                    advanced: None,
                                    own: own_last && i + 1 == count,
                                })
                                .collect(),
                        )
                    };

                    for fixed_speed in [false, true] {
                        let style = Style {
                            font_size: 21.,
                            line_height: 1.6,
                            area: 0.75,
                            scroll_duration: 7.,
                            fixed_duration: 4.,
                            massive: false,
                            fixed_speed,
                            ..layout().style
                        };
                        let mut standard = Layout::new(
                            make_cues(400, false),
                            style,
                            size(px(1200.), px(400.)),
                            Font::default(),
                            120.,
                            1.,
                        );
                        standard.update(12., None, window, cx);
                        assert!(!standard.active.is_empty());
                        for (i, a) in standard.active.iter().enumerate() {
                            for b in &standard.active[i + 1..] {
                                assert!(!a.motion.overlaps(&b.motion));
                            }
                        }
                    }

                    let massive_style = Style {
                        font_size: 21.,
                        line_height: 1.6,
                        area: 0.75,
                        scroll_duration: 7.,
                        fixed_duration: 4.,
                        massive: true,
                        fixed_speed: false,
                        ..layout().style
                    };
                    let cues = make_cues(1500, true);
                    let own_id = cues.last().unwrap().occurrences[0].id;
                    let mut massive = Layout::new(
                        cues,
                        massive_style,
                        size(px(1200.), px(400.)),
                        Font::default(),
                        120.,
                        1.,
                    );
                    massive.update(17.5, None, window, cx);
                    assert!(massive.active.len() < 300);
                    assert!(massive.active.iter().any(|item| item.id == Some(own_id)));
                },
            )
        });
    }
}
