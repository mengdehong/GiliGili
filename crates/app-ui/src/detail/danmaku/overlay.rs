mod hover;

use std::{
    cell::RefCell,
    num::{NonZeroU32, NonZeroU64},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use app_core::danmaku::{
    Advanced, Mode,
    mask::{Coverage, Segment},
};
use gpui_kit::{
    App, Bounds, ContentMask, Context, Entity, EntityId, Font, FontWeight, Hsla, IntoElement,
    LineLayout, ParentElement, Pixels, Point, Rgba, Size, Styled, TextRun, View, WeakEntity,
    Window, canvas, div, point, px, quad, rgb, size,
};
use media_core::danmaku::Clock;
use smallvec::SmallVec;

use super::DetailView;
use hover::Interaction;

#[derive(Clone, PartialEq)]
pub(crate) struct Cue {
    pub ids: SmallVec<[NonZeroU64; 1]>,
    pub position: f64,
    pub mode: Mode,
    pub font_size: Option<NonZeroU32>,
    pub color: u32,
    pub colorful: bool,
    pub text: String,
    pub advanced: Option<Arc<Advanced>>,
    pub own: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Style {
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
pub(crate) struct Overlay {
    state: Rc<RefCell<State>>,
}

#[derive(Default)]
struct State {
    clock: Clock,
    next_paint: Option<f64>,
    seek_revision: u64,
    layout: Option<Layout>,
    interaction: Interaction,
}

pub(crate) enum Timeline {
    Video {
        seek_revision: u64,
        interaction: Option<WeakEntity<DetailView>>,
        mask: Option<VideoMask>,
    },
    Live(Instant),
}

pub(super) struct VideoOverlay {
    pub(super) overlay: Entity<Overlay>,
    pub(super) cues: Arc<Vec<Cue>>,
    pub(super) style: Style,
    pub(super) timeline: Timeline,
}

impl View for VideoOverlay {
    fn entity_id(&self) -> Option<EntityId> {
        Some(self.overlay.entity_id())
    }

    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.overlay
            .read(cx)
            .element(self.cues, self.style, self.timeline)
    }
}

pub(crate) struct VideoMask {
    pub(super) segments: [Option<Arc<Segment>>; 2],
    pub(super) picture: Size<Pixels>,
    pub(super) rotation: u16,
}

impl VideoMask {
    fn at(&self, position: f64, viewport: Bounds<Pixels>) -> Option<VisibleMask<'_>> {
        if self.picture.width <= px(0.) || self.picture.height <= px(0.) {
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
            picture: Bounds::centered_at(viewport.center(), self.picture),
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
        let (left, top, right, bottom) = (
            x(text.left()),
            y(text.top()),
            x(text.right()),
            y(text.bottom()),
        );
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
    pub(super) fn set_video_clock(&self, clock: Clock, cx: &mut Context<Self>) {
        let mut state = self.state.borrow_mut();
        state.clock = clock;
        if state.next_paint.is_some_and(|next| {
            clock
                .position(Instant::now())
                .is_some_and(|(position, _)| position >= next)
        }) {
            state.next_paint = None;
            cx.notify();
        }
    }

    pub(super) fn clear_hover(&self) {
        self.state.borrow_mut().interaction.clear();
    }

    pub(super) fn is_hovering(&self, id: NonZeroU64) -> bool {
        self.state
            .borrow()
            .interaction
            .hover
            .is_some_and(|hover| hover.id == id)
    }

    pub(crate) fn element(
        &self,
        cues: Arc<Vec<Cue>>,
        style: Style,
        timeline: Timeline,
    ) -> impl IntoElement + use<> {
        let state = self.state.clone();
        let owner = match &timeline {
            Timeline::Video { interaction, .. } => interaction.clone(),
            Timeline::Live(_) => None,
        };
        let interactive = owner.is_some();
        let controls = owner.map(|owner| hover::controls(self.state.clone(), owner));
        let hitbox_state = state.clone();
        let content = canvas(
            move |bounds, window, _| {
                interactive.then(|| {
                    hitbox_state
                        .borrow_mut()
                        .interaction
                        .prepaint(bounds, window)
                })
            },
            move |bounds, hitbox, window, cx| {
                let mut frame = state.borrow_mut();
                let State {
                    clock,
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
                    interaction.clear();
                    return;
                }

                let frame_time = window.frame_time();
                let (position, moving, mask, stabilize_scrolling) = match timeline {
                    Timeline::Live(start) => (
                        frame_time.saturating_duration_since(start).as_secs_f64(),
                        true,
                        None,
                        false,
                    ),
                    Timeline::Video {
                        seek_revision,
                        ref mask,
                        ..
                    } => {
                        if *current_revision != seek_revision {
                            *current_revision = seek_revision;
                            *layout = None;
                            interaction.clear();
                        }
                        let Some((position, moving)) = clock.position(frame_time) else {
                            interaction.clear();
                            return;
                        };
                        let mask = mask.as_ref().and_then(|mask| mask.at(position, bounds));
                        (position, moving, mask, true)
                    }
                };

                let layout_style = Style {
                    opacity: 1.,
                    ..style
                };
                let font = Font {
                    weight: FontWeight(f32::from(style.font_weight)),
                    ..window.text_style().font()
                };
                if layout.as_ref().is_none_or(|layout| {
                    layout.size != bounds.size
                        || layout.style != layout_style
                        || layout.font != font
                }) {
                    *layout = Some(Layout::new(cues.clone(), layout_style, bounds.size, font));
                    interaction.clear();
                }
                let Some(layout) = layout.as_mut() else {
                    return;
                };
                if !Arc::ptr_eq(&layout.cues, &cues) {
                    layout.update_cues(cues);
                }
                layout.update(position, window);
                let hover = interaction.hover.filter(|_| interactive);
                let mut held = None;
                if interactive {
                    interaction.begin_frame();
                }
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    for item in layout.draw_cues(position, bounds, stabilize_scrolling) {
                        if let Some(hover) = hover.filter(|hover| item.id == Some(hover.id)) {
                            held = Some(DrawCue {
                                placement: hover.placement,
                                ..item
                            });
                        } else {
                            item.paint(
                                bounds,
                                mask.as_ref(),
                                interactive.then_some(&mut *interaction),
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
                });
                let animate = moving && layout.has_animation();
                *next_paint = match timeline {
                    Timeline::Video { .. } if !animate => layout.next_visual_change(),
                    _ => None,
                };
                let changed = hitbox.is_some_and(|hitbox| {
                    interaction.finish_frame(hover, held.is_some(), hitbox, window)
                });
                drop(frame);
                if interactive {
                    hover::listen(state, window);
                }
                if animate && cfg!(target_os = "macos") {
                    window.request_animation_frame_while_inactive();
                } else if changed || animate {
                    window.request_animation_frame();
                }
            },
        );
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .size_full()
                    .opacity(style.opacity)
                    .child(content.size_full()),
            )
            .children(controls)
    }
}

struct Layout {
    cues: Arc<Vec<Cue>>,
    size: Size<Pixels>,
    style: Style,
    font: Font,
    position: f64,
    next: usize,
    active: Vec<Item>,
    advanced: Vec<AdvancedEntry>,
    advanced_visible: std::ops::Range<usize>,
}

impl Layout {
    fn new(cues: Arc<Vec<Cue>>, style: Style, size: Size<Pixels>, font: Font) -> Self {
        let advanced = advanced_entries(&cues);
        Self {
            cues,
            size,
            style,
            font,
            position: f64::NEG_INFINITY,
            next: 0,
            active: Vec::new(),
            advanced,
            advanced_visible: 0..0,
        }
    }

    fn history(&self) -> f64 {
        let cycles = if self.style.fixed_speed { 10. } else { 2. };
        f64::from(self.style.scroll_duration * cycles)
            .max(f64::from(self.style.fixed_duration) * 2.)
    }

    fn update_cues(&mut self, cues: Arc<Vec<Cue>>) {
        let from = self.position - self.history();
        let old = self.cues.partition_point(|cue| cue.position < from);
        let new = cues.partition_point(|cue| cue.position < from);
        let new_next = cues.partition_point(|cue| cue.position <= self.position);
        if self.cues.get(old..self.next) == Some(&cues[new..new_next]) {
            self.next = new_next;
        } else {
            self.position = f64::NEG_INFINITY;
        }
        self.advanced = advanced_entries(&cues);
        self.advanced_visible = 0..0;
        self.cues = cues;
    }

    fn update(&mut self, position: f64, window: &Window) {
        let distance = position - self.position;
        if distance < -0.15 || distance > self.history() {
            self.active.clear();
            let from = position - self.history();
            self.next = self.cues.partition_point(|cue| cue.position < from);
        }
        self.position = position;
        let end = self.cues.partition_point(|cue| cue.position <= position);
        for index in self.next..end {
            let cue = &self.cues[index];
            let mode = match cue.mode {
                Mode::Top | Mode::Bottom if self.style.fixed_to_scroll => Mode::Scroll,
                Mode::Top | Mode::Bottom | Mode::Scroll | Mode::Reverse => cue.mode,
                Mode::Advanced | Mode::Other(_) => continue,
            };
            self.active.retain(|item| item.motion.end > cue.position);
            let text = Text::regular(cue, self.style, &self.font, window);
            let mut motion = Motion::new(cue.position, mode, &text, self.size.width, self.style);
            if choose_lane(
                &mut motion,
                &self.active,
                self.size.height,
                self.style,
                cue.own,
            ) {
                if cue.own && !self.style.massive {
                    self.active.retain(|item| !motion.overlaps(&item.motion));
                }
                self.active.push(Item {
                    id: cue.ids.first().copied(),
                    text,
                    motion,
                });
            }
        }
        self.next = self.next.max(end);
        self.active.retain(|item| item.motion.end > position - 0.15);

        let first = self
            .advanced
            .partition_point(|entry| entry.latest_end <= position);
        let last = self
            .advanced
            .partition_point(|entry| self.cues[entry.cue].position <= position);
        let visible = first..last;
        for index in self.advanced_visible.clone() {
            if !visible.contains(&index) {
                self.advanced[index].text = None;
            }
        }
        for entry in &mut self.advanced[visible.clone()] {
            let cue = &self.cues[entry.cue];
            if position >= cue.position + entry.motion.duration {
                entry.text = None;
            } else if entry.text.is_none() {
                entry.text = Some(AdvancedText::new(
                    cue,
                    &entry.motion,
                    self.style,
                    &self.font,
                    window,
                ));
            }
        }
        self.advanced_visible = visible;
    }

    fn draw_cues(
        &self,
        position: f64,
        viewport: Bounds<Pixels>,
        stabilize_scrolling: bool,
    ) -> impl Iterator<Item = DrawCue<'_>> {
        let regular = self.active.iter().filter_map(move |item| {
            let motion = &item.motion;
            if position < motion.start || position >= motion.end {
                return None;
            }
            Some(DrawCue {
                id: item.id,
                placement: Placement {
                    origin: viewport.origin + point(px(motion.x(position) as f32), px(motion.y)),
                    opacity: 1.,
                },
                text: DrawText::Regular {
                    text: &item.text,
                    stable_glyphs: stabilize_scrolling && motion.velocity != 0.,
                },
            })
        });
        let advanced = self.advanced[self.advanced_visible.clone()]
            .iter()
            .filter_map(move |item| {
                let text = item.text.as_ref()?;
                let cue = &self.cues[item.cue];
                let ([x, y], opacity) = item.motion.sample(position - cue.position);
                Some(DrawCue {
                    id: cue.ids.first().copied(),
                    placement: Placement {
                        origin: viewport.origin
                            + point(viewport.size.width * x, viewport.size.height * y),
                        opacity,
                    },
                    text: DrawText::Advanced(text),
                })
            });
        regular.chain(advanced)
    }

    fn next_visual_change(&self) -> Option<f64> {
        self.cues
            .get(self.next)
            .map(|cue| cue.position)
            .into_iter()
            .chain(self.active.iter().map(|item| item.motion.end))
            .filter(|next| *next > self.position)
            .reduce(f64::min)
    }

    fn has_animation(&self) -> bool {
        self.active
            .iter()
            .any(|item| item.motion.velocity != 0. && item.motion.end > self.position)
            || self.advanced[self.advanced_visible.clone()]
                .iter()
                .any(|item| item.text.is_some())
            || self
                .cues
                .get(self.next)
                .is_some_and(|cue| cue.position - self.position < 0.2)
    }
}

struct Item {
    id: Option<NonZeroU64>,
    text: Text,
    motion: Motion,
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
    fn paint(
        &self,
        viewport: Bounds<Pixels>,
        mask: Option<&VisibleMask<'_>>,
        interaction: Option<&mut Interaction>,
        window: &mut Window,
        cx: &App,
    ) {
        let Placement { origin, opacity } = self.placement;
        if opacity <= 0. {
            return;
        }
        let text_bounds = match self.text {
            DrawText::Regular { text, .. } => {
                if origin.x >= viewport.right() || origin.x + text.width <= viewport.left() {
                    return;
                }
                text.bounds(origin)
            }
            DrawText::Advanced(text) => text.bounds(origin),
        };
        if mask.is_some_and(|mask| mask.overlaps(text_bounds)) {
            return;
        }
        let paint = |window: &mut Window| match self.text {
            DrawText::Regular {
                text,
                stable_glyphs,
            } => text.paint(origin, opacity, stable_glyphs, window),
            DrawText::Advanced(text) => text.paint(origin, opacity, window, cx),
        };
        if let Some(interaction) = interaction {
            interaction.record(self.id, self.placement, window, paint);
        } else {
            paint(window);
        }
    }
}

struct Motion {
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
        let viewport = f64::from(viewport);
        let width = f64::from(text.width);
        let mut duration = f64::from(style.scroll_duration).max(0.01);
        let distance = viewport + width;
        let speed = if style.fixed_speed {
            viewport
        } else {
            distance
        } / duration;
        let (left, velocity) = match mode {
            Mode::Scroll => (viewport, -speed),
            Mode::Reverse => (-width, speed),
            _ => ((viewport - width) / 2., 0.),
        };
        if velocity == 0. {
            duration = f64::from(style.fixed_duration).max(0.01);
        } else {
            duration = distance / speed;
        }
        Self {
            mode,
            start,
            end: start + duration,
            left,
            velocity,
            width,
            y: 0.,
            height: f32::from(text.height),
        }
    }

    fn x(&self, position: f64) -> f64 {
        self.left + (position - self.start) * self.velocity
    }

    fn overlaps(&self, other: &Self) -> bool {
        let start = self.start.max(other.start);
        let end = self.end.min(other.end);
        if start >= end || self.y >= other.y + other.height || other.y >= self.y + self.height {
            return false;
        }
        let at_start = self.x(start) - other.x(start);
        let at_end = self.x(end) - other.x(end);
        at_start.max(at_end) > -self.width - 2. && at_start.min(at_end) < other.width + 2.
    }
}

fn choose_lane(
    motion: &mut Motion,
    active: &[Item],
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
            .iter()
            .filter(|other| motion.overlaps(&other.motion))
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

struct Text {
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
    gradient: bool,
}

impl Text {
    fn regular(cue: &Cue, style: Style, font: &Font, window: &Window) -> Self {
        let font_size = cue_size(cue, style);
        let text = cue.text.replace(['\n', '\r'], " ");
        let count = (cue.ids.len() > 1).then(|| format!("({})", cue.ids.len()));
        let color = rgb(cue.color).into();
        let body = shape(text, font_size, font, window);
        let count = count.map(|text| shape(text, font_size * 0.6, font, window));
        let padding_x = px(style.outline + if cue.own { 2. } else { 0. });
        let width = body.width + count.as_ref().map_or(px(0.), |line| line.width);
        let height = (body.ascent + body.descent).max(px(font_size));
        let baseline = (height + body.ascent - body.descent) / 2. + px(style.outline);
        let mut parts = Vec::with_capacity(if count.is_some() { 2 } else { 1 });
        if let Some(count) = count {
            parts.push(TextPart {
                line: count,
                offset: point(px(0.), baseline),
                color,
                gradient: false,
            });
        }
        let leading_width = width - body.width;
        parts.push(TextPart {
            line: body,
            offset: point(leading_width, baseline),
            color,
            gradient: cue.colorful,
        });
        Self {
            parts,
            width: width + padding_x * 2.,
            height: height + px(style.outline * 2.),
            padding_x,
            outline: style.outline,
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
        if stable_glyphs {
            window.with_glyph_translation(point(origin.x, px(0.)), |window| {
                self.paint_text(point(px(0.), origin.y), origin.x, opacity, window);
            });
        } else {
            self.paint_text(origin, px(0.), opacity, window);
        }
    }

    fn paint_text(
        &self,
        origin: Point<Pixels>,
        offset_x: Pixels,
        opacity: f32,
        window: &mut Window,
    ) {
        let mask = window.content_mask().bounds;
        for part in &self.parts {
            let origin = origin + part.offset + point(self.padding_x, px(0.));
            let line = &part.line;
            if origin.y < mask.top() - line.font_size || origin.y > mask.bottom() + line.font_size {
                continue;
            }
            let glyphs = || {
                line.runs.iter().flat_map(|run| {
                    run.glyphs.iter().filter_map(move |glyph| {
                        let at = origin + glyph.position;
                        let x = at.x + offset_x;
                        (x >= mask.left() - line.font_size && x <= mask.right() + line.font_size)
                            .then_some((run.font_id, glyph, at))
                    })
                })
            };
            if self.outline > 0. {
                for (font, glyph, at) in glyphs().filter(|(_, glyph, _)| !glyph.is_emoji) {
                    let _ = window.paint_glyph_outline(
                        at,
                        font,
                        glyph.id,
                        line.font_size,
                        px(self.outline),
                        opacity,
                    );
                }
            }
            for (font, glyph, at) in glyphs() {
                if glyph.is_emoji {
                    let _ = window.paint_emoji(at, font, glyph.id, line.font_size);
                    continue;
                }
                let color = if part.gradient {
                    vip_color(glyph.position.x / line.width.max(px(1.)))
                } else {
                    part.color
                };
                let _ =
                    window.paint_glyph(at, font, glyph.id, line.font_size, color.opacity(opacity));
            }
        }
    }
}

fn shape(text: String, size: f32, font: &Font, window: &Window) -> Arc<LineLayout> {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        ..Default::default()
    };
    window
        .text_system()
        .layout_line(text, px(size), &[run], None)
}

fn cue_size(cue: &Cue, style: Style) -> f32 {
    let size = cue.font_size.map_or(25, NonZeroU32::get);
    (style.font_size * (size as f32 / 25.)).clamp(1., 256.)
}

fn vip_color(fraction: f32) -> Hsla {
    let start = rgb(0xf2509e);
    let end = rgb(0x308bcd);
    let mix = |a: f32, b: f32| a + (b - a) * fraction.clamp(0., 1.);
    Rgba {
        r: mix(start.r, end.r),
        g: mix(start.g, end.g),
        b: mix(start.b, end.b),
        a: 1.,
    }
    .into()
}

struct AdvancedEntry {
    cue: usize,
    latest_end: f64,
    motion: Arc<Advanced>,
    text: Option<AdvancedText>,
}

fn advanced_entries(cues: &[Cue]) -> Vec<AdvancedEntry> {
    let mut latest_end = 0_f64;
    cues.iter()
        .enumerate()
        .filter_map(|(index, cue)| {
            let motion = cue.advanced.clone()?;
            latest_end = latest_end.max(cue.position + motion.duration);
            Some(AdvancedEntry {
                cue: index,
                latest_end,
                motion,
                text: None,
            })
        })
        .collect()
}

enum AdvancedText {
    Plain(Text),
    Rotated(RotatedText),
}

impl AdvancedText {
    fn new(cue: &Cue, motion: &Advanced, style: Style, font: &Font, window: &Window) -> Self {
        let font_size = cue_size(cue, style);
        let outline = if motion.outline { style.outline } else { 0. };
        let line_height = px(font_size * style.line_height);
        let color = rgb(cue.color).into();
        let mut width = px(0.);
        let mut height = px(0.);
        let mut parts = Vec::new();
        for text in motion.text.lines() {
            let line = shape(text.to_owned(), font_size, font, window);
            let height_here = (line.ascent + line.descent).max(line_height);
            let baseline = (height_here + line.ascent - line.descent) / 2. + height;
            width = width.max(line.width);
            height += height_here;
            parts.push(TextPart {
                line,
                offset: point(px(0.), baseline),
                color,
                gradient: false,
            });
        }
        let text = Text {
            parts,
            width,
            height,
            padding_x: px(0.),
            outline,
            own: false,
        };
        if motion.rotation == 0. && motion.horizontal_scale == 1. {
            Self::Plain(text)
        } else {
            Self::Rotated(RotatedText::new(
                &text,
                motion,
                font_size,
                style.font_weight,
                color,
            ))
        }
    }

    fn bounds(&self, origin: Point<Pixels>) -> Bounds<Pixels> {
        match self {
            Self::Plain(text) => text.bounds(origin),
            Self::Rotated(text) => Bounds::new(origin + text.bounds.origin, text.bounds.size),
        }
    }

    fn paint(&self, origin: Point<Pixels>, opacity: f32, window: &mut Window, cx: &gpui_kit::App) {
        match self {
            Self::Plain(text) => text.paint(origin, opacity, false, window),
            Self::Rotated(text) => text.paint(origin, opacity, window, cx),
        }
    }
}

struct RotatedText {
    bounds: Bounds<Pixels>,
    color: Hsla,
    fill: SvgMask,
    stroke: Option<SvgMask>,
}

impl RotatedText {
    fn new(text: &Text, motion: &Advanced, font_size: f32, weight: u16, color: Hsla) -> Self {
        let rotation = motion.rotation;
        let scale = motion.horizontal_scale;
        let (sin, cos) = rotation.to_radians().sin_cos();
        let width = f32::from(text.width);
        let height = f32::from(text.height);
        let outline = text.outline;
        let mut min = point(0_f32, 0_f32);
        let mut max = min;
        for (x, y) in [(0., height), (width, 0.), (width, height)] {
            let x = x * scale;
            let at = point(x * cos - y * sin, x * sin + y * cos);
            min = point(min.x.min(at.x), min.y.min(at.y));
            max = point(max.x.max(at.x), max.y.max(at.y));
        }
        let padding = outline + 2.;
        let left = min.x - padding;
        let top = min.y - padding;
        let width = (max.x - min.x + padding * 2.).ceil();
        let height = (max.y - min.y + padding * 2.).ceil();
        let bounds = Bounds::new(point(px(left), px(top)), size(px(width), px(height)));
        let mut lines = String::new();
        for (line, part) in motion.text.lines().zip(&text.parts) {
            use std::fmt::Write as _;
            let baseline = f32::from(part.offset.y);
            let _ = write!(lines, "<text x=\"0\" y=\"{baseline}\">");
            for character in line.chars() {
                match character {
                    '&' => lines.push_str("&amp;"),
                    '<' => lines.push_str("&lt;"),
                    '>' => lines.push_str("&gt;"),
                    character if !character.is_control() => lines.push(character),
                    _ => lines.push(' '),
                }
            }
            lines.push_str("</text>");
        }
        let mask = |paint: &str| {
            SvgMask::new(format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="{left} {top} {width} {height}"><g transform="rotate({rotation}) scale({scale} 1)" font-family="sans-serif" font-size="{font_size}" font-weight="{weight}" {paint}>{lines}</g></svg>"#
            ))
        };
        let fill = mask("fill=\"white\"");
        let stroke = (outline > 0.).then(|| {
            mask(&format!(
                r#"fill="none" stroke="white" stroke-width="{}" stroke-linejoin="round""#,
                outline * 2.
            ))
        });
        Self {
            bounds,
            color,
            fill,
            stroke,
        }
    }

    fn paint(&self, origin: Point<Pixels>, opacity: f32, window: &mut Window, cx: &gpui_kit::App) {
        if opacity <= 0. {
            return;
        }
        let bounds = Bounds::new(origin + self.bounds.origin, self.bounds.size);
        if !bounds.intersects(&window.content_mask().bounds) {
            return;
        }
        if let Some(stroke) = &self.stroke {
            stroke.paint(bounds, gpui_kit::black().opacity(opacity), window, cx);
        }
        self.fill
            .paint(bounds, self.color.opacity(opacity), window, cx);
    }
}

struct SvgMask {
    key: gpui_kit::SharedString,
    data: String,
}

impl SvgMask {
    fn new(data: String) -> Self {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        data.hash(&mut hash);
        let key = format!("advanced-danmaku-{:016x}", hash.finish()).into();
        Self { key, data }
    }

    fn paint(&self, bounds: Bounds<Pixels>, color: Hsla, window: &mut Window, cx: &gpui_kit::App) {
        let _ = window.paint_svg(
            bounds,
            self.key.clone(),
            Some(self.data.as_bytes()),
            gpui_kit::TransformationMatrix::unit(),
            color,
            cx,
        );
    }
}
