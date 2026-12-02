use std::{
    cell::RefCell,
    num::NonZeroU32,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use giligili::bilibili::danmaku::{
    Mode,
    mask::{Coverage, Segment},
};
use gpui_kit::{
    Bounds, ContentMask, Font, FontWeight, Hsla, IntoElement, LineLayout, ParentElement, Pixels,
    Point, Rgba, Size, Styled, TextRun, Window, canvas, div, point, px, quad, rgb, size,
};
use serde_json::Value;

#[derive(Clone, PartialEq)]
pub(crate) struct Cue {
    pub position: f64,
    pub mode: Mode,
    pub font_size: Option<NonZeroU32>,
    pub color: u32,
    pub colorful: bool,
    pub text: String,
    pub count: usize,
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
    sample: Option<Sample>,
    layout: Option<Layout>,
}

#[derive(Clone, Copy)]
struct Sample {
    position: f64,
    observed: Instant,
    playing: bool,
    rate: f64,
}

pub(crate) enum Timeline {
    Video {
        position: f64,
        playing: bool,
        rate: f64,
        mask: Option<VideoMask>,
    },
    Live(Instant),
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
    pub(crate) fn element(
        &self,
        cues: Arc<Vec<Cue>>,
        style: Style,
        timeline: Timeline,
    ) -> impl IntoElement + use<> {
        let state = self.state.clone();
        let content =
            canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| {
                    if cues.is_empty()
                        || style.opacity <= 0.
                        || bounds.size.width <= px(0.)
                        || bounds.size.height <= px(0.)
                    {
                        state.borrow_mut().sample = None;
                        return;
                    }

                    let mut state = state.borrow_mut();
                    let (position, moving, mask) = match timeline {
                        Timeline::Live(start) => (start.elapsed().as_secs_f64(), true, None),
                        Timeline::Video {
                            position,
                            playing,
                            rate,
                            ref mask,
                        } => {
                            let now = Instant::now();
                            let sample = state.sample.get_or_insert(Sample {
                                position,
                                observed: now,
                                playing,
                                rate,
                            });
                            if (sample.position, sample.playing, sample.rate) != (position, playing, rate) {
                                *sample = Sample {
                                    position,
                                    observed: now,
                                    playing,
                                    rate,
                                };
                            }
                            let elapsed = now.duration_since(sample.observed).as_secs_f64();
                            let position = if playing { position + elapsed.min(0.15) * rate } else { position };
                            let mask = mask.as_ref().and_then(|mask| mask.at(position, bounds));
                            (position, playing && elapsed < 0.15, mask)
                        }
                    };

                    let layout_style = Style {
                        opacity: 1.,
                        ..style
                    };
                    if state.layout.as_ref().is_none_or(|layout| {
                        layout.size != bounds.size || layout.style != layout_style
                    }) {
                        state.layout = Some(Layout::new(cues.clone(), layout_style, bounds.size));
                    }
                    let Some(layout) = state.layout.as_mut() else {
                        return;
                    };
                    if !Arc::ptr_eq(&layout.cues, &cues) {
                        layout.update_cues(cues);
                    }
                    layout.update(position, window);
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        for item in &layout.active {
                            let x = item.motion.x(position);
                            if position >= item.motion.start
                                && position < item.motion.end
                                && x < f64::from(bounds.size.width)
                                && x + item.motion.width > 0.
                            {
                                let origin = bounds.origin + point(px(x as f32), px(item.motion.y));
                                if !mask
                                    .as_ref()
                                    .is_some_and(|mask| mask.overlaps(item.text.bounds(origin)))
                                {
                                    item.text.paint(origin, 1., window);
                                }
                            }
                        }
                        for item in &layout.advanced[layout.advanced_visible.clone()] {
                            if let Some(text) = &item.text {
                                let elapsed = position - layout.cues[item.cue].position;
                                let (offset, opacity) = item.motion.sample(bounds.size, elapsed);
                                let origin = bounds.origin + offset;
                                if !mask
                                    .as_ref()
                                    .is_some_and(|mask| mask.overlaps(text.bounds(origin)))
                                {
                                    text.paint(origin, opacity, window, cx);
                                }
                            }
                        }
                    });
                    if moving && layout.has_animation() {
                        window.request_animation_frame();
                    }
                },
            );
        div()
            .size_full()
            .opacity(style.opacity)
            .child(content.size_full())
    }
}

struct Layout {
    cues: Arc<Vec<Cue>>,
    size: Size<Pixels>,
    style: Style,
    position: f64,
    next: usize,
    active: Vec<Item>,
    advanced: Vec<AdvancedEntry>,
    advanced_visible: std::ops::Range<usize>,
}

impl Layout {
    fn new(cues: Arc<Vec<Cue>>, style: Style, size: Size<Pixels>) -> Self {
        let advanced = advanced_entries(&cues);
        Self {
            cues,
            size,
            style,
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
        let font = Font {
            weight: FontWeight(f32::from(self.style.font_weight)),
            ..window.text_style().font()
        };
        let end = self.cues.partition_point(|cue| cue.position <= position);
        for index in self.next..end {
            let cue = &self.cues[index];
            let mode = match cue.mode {
                Mode::Top | Mode::Bottom if self.style.fixed_to_scroll => Mode::Scroll,
                Mode::Top | Mode::Bottom | Mode::Scroll | Mode::Reverse => cue.mode,
                Mode::Advanced | Mode::Other(_) => continue,
            };
            self.active.retain(|item| item.motion.end > cue.position);
            let text = Text::regular(cue, self.style, &font, window);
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
                self.active.push(Item { text, motion });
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
                    &font,
                    window,
                ));
            }
        }
        self.advanced_visible = visible;
    }

    fn has_animation(&self) -> bool {
        self.active.iter().any(|item| item.motion.velocity != 0.)
            || !self.advanced_visible.is_empty()
            || self
                .cues
                .get(self.next)
                .is_some_and(|cue| cue.position - self.position < 0.2)
    }
}

struct Item {
    text: Text,
    motion: Motion,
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
        let count = (cue.count > 1).then(|| format!("({})", cue.count));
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

    fn paint(&self, origin: Point<Pixels>, opacity: f32, window: &mut Window) {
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
        let mask = window.content_mask().bounds;
        let outline_offsets: &[(f32, f32)] = if self.outline > 0. {
            &[
                (1., 0.),
                (-1., 0.),
                (0., 1.),
                (0., -1.),
                (0.707, 0.707),
                (-0.707, 0.707),
                (0.707, -0.707),
                (-0.707, -0.707),
            ]
        } else {
            &[]
        };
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
                        (at.x >= mask.left() - line.font_size
                            && at.x <= mask.right() + line.font_size)
                            .then_some((run.font_id, glyph, at))
                    })
                })
            };
            if !outline_offsets.is_empty() {
                let color = gpui_kit::black().opacity(opacity);
                for (font, glyph, at) in glyphs().filter(|(_, glyph, _)| !glyph.is_emoji) {
                    for &(dx, dy) in outline_offsets {
                        let offset = point(px(dx * self.outline), px(dy * self.outline));
                        let _ =
                            window.paint_glyph(at + offset, font, glyph.id, line.font_size, color);
                    }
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
    motion: Advanced,
    text: Option<AdvancedText>,
}

fn advanced_entries(cues: &[Cue]) -> Vec<AdvancedEntry> {
    let mut latest_end = 0_f64;
    cues.iter()
        .enumerate()
        .filter_map(|(index, cue)| {
            if cue.mode != Mode::Advanced {
                return None;
            }
            let motion = Advanced::parse(&cue.text)?;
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

struct Advanced {
    text: String,
    from: Point<f32>,
    to: Point<f32>,
    alpha: (f32, f32),
    duration: f64,
    travel: f64,
    delay: f64,
    ease_in: bool,
    outline: bool,
    rotation: f32,
    horizontal_scale: f32,
}

pub(super) fn advanced_text(content: &str) -> Option<String> {
    Advanced::parse(content).map(|motion| motion.text)
}

impl Advanced {
    fn parse(content: &str) -> Option<Self> {
        let values: Vec<Value> = serde_json::from_str(content)
            .or_else(|_| serde_json::from_str(&content.replace('\n', "\\n").replace('\r', "\\r")))
            .ok()?;
        let number = |index| {
            let value: &Value = values.get(index)?;
            value
                .as_f64()
                .or_else(|| value.as_str()?.trim().parse().ok())
                .filter(|value: &f64| value.is_finite())
        };
        let coordinate = |index, extent| {
            let value = number(index)?;
            let absolute = value.abs() > 1.
                || matches!(values.get(index), Some(Value::String(raw)) if !raw.contains('.'));
            let fraction = if absolute { value / extent } else { value };
            Some((fraction as f32).clamp(-100., 100.))
        };
        let (start_x, end_x) = endpoints(coordinate(0, 1920.), coordinate(7, 1920.));
        let (start_y, end_y) = endpoints(coordinate(1, 1080.), coordinate(8, 1080.));
        let alpha_at = |value: &str| {
            value
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|alpha| alpha.is_finite())
                .map(|alpha| alpha.clamp(0., 1.))
        };
        let alpha = if let Some(raw) = values.get(2)?.as_str() {
            if let Some((start, end)) = raw.split_once('-') {
                (alpha_at(start)?, alpha_at(end)?)
            } else {
                let alpha = alpha_at(raw)?;
                (alpha, alpha)
            }
        } else {
            let alpha = number(2)?.clamp(0., 1.) as f32;
            (alpha, alpha)
        };
        let duration = number(3).filter(|duration| *duration > 0.)?;
        let text = values.get(4)?.as_str()?.trim_end();
        if text.trim().is_empty() {
            return None;
        }
        let outline = values.get(11).is_some_and(|value| {
            value.as_bool() == Some(true)
                || value.as_str() == Some("true")
                || number(11) == Some(1.)
        });
        let degrees = |index| (number(index).unwrap_or(0.) % 360.) as f32;
        Some(Self {
            text: text.to_owned(),
            from: point(start_x, start_y),
            to: point(end_x, end_y),
            alpha,
            duration,
            travel: (number(9).map_or(duration, |time| time / 1000.)).max(0.),
            delay: number(10).map_or(0., |time| time / 1000.).max(0.),
            ease_in: number(13) == Some(1.),
            outline,
            rotation: degrees(5),
            horizontal_scale: degrees(6).to_radians().cos(),
        })
    }

    fn sample(&self, viewport: Size<Pixels>, elapsed: f64) -> (Point<Pixels>, f32) {
        let fraction = if elapsed <= self.delay {
            0.
        } else if self.travel == 0. {
            1.
        } else {
            ((elapsed - self.delay) / self.travel).clamp(0., 1.) as f32
        };
        let fraction = if self.ease_in {
            fraction.powi(3)
        } else {
            fraction
        };
        let offset = self.from + (self.to - self.from) * fraction;
        let fade = (elapsed / self.duration).clamp(0., 1.) as f32;
        let opacity = self.alpha.0 + (self.alpha.1 - self.alpha.0) * fade;
        (
            point(viewport.width * offset.x, viewport.height * offset.y),
            opacity,
        )
    }
}

fn endpoints(start: Option<f32>, end: Option<f32>) -> (f32, f32) {
    (
        start.or(end).unwrap_or_default(),
        end.or(start).unwrap_or_default(),
    )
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
            Self::Plain(text) => text.paint(origin, opacity, window),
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
