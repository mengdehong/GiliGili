use super::{BUFFERED, INK, TRACK};
use crate::tokens;
use nsh_core::{ResizeMode, element::ImageSrc, prelude::*};
use std::fmt::Write;

pub fn fraction(position: f64, duration: f64) -> f32 {
    if duration.is_finite() && duration > 0. && position.is_finite() {
        (position / duration).clamp(0., 1.) as f32
    } else {
        0.
    }
}

pub fn scrub(x: f32, width: f32, duration: u64) -> u64 {
    (f64::from(fraction(x.into(), width.into())) * duration as f64) as u64
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub left: f32,
    pub width: f32,
}

impl Span {
    pub fn new(start: f64, end: f64, duration: f64, min_width: f32) -> Option<Self> {
        if ![start, end, duration].iter().all(|x| x.is_finite())
            || duration <= 0.
            || end < start
            || end < 0.
            || start > duration
            || !min_width.is_finite()
        {
            return None;
        }
        let start = fraction(start, duration);
        let width = (fraction(end, duration) - start).clamp(min_width.clamp(0., 1.), 1.);
        Some(Self {
            left: start.min(1. - width),
            width,
        })
    }

    pub fn view(self, color: Rgba) -> View {
        view()
            .absolute()
            .h_full()
            .left(relative(self.left))
            .w(relative(self.width))
            .bg(color)
            .pointer_events(PointerEvents::None)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MarkKind {
    Chapter,
    Range,
    Full,
    Point,
}
#[derive(Clone, Copy, PartialEq)]
pub struct Mark {
    pub kind: MarkKind,
    pub span: Span,
    pub color: Rgba,
}

pub fn markers(height: f32, marks: impl IntoIterator<Item = Mark>) -> View {
    view()
        .w_full()
        .h(px(height))
        .overflow_hidden()
        .pointer_events(PointerEvents::None)
        .children(marks.into_iter().map(|mark| {
            let (bottom, h) = match mark.kind {
                MarkKind::Chapter => (0., 5.),
                MarkKind::Range => (1., 2.),
                MarkKind::Full => (height - 2., 2.),
                MarkKind::Point => (0., 6.),
            };
            mark.span
                .view(mark.color)
                .min_w(px(2.))
                .bottom(px(bottom))
                .h(px(h))
        }))
}

pub fn chapter_ticks(
    starts: impl IntoIterator<Item = f64>,
    total: f64,
) -> Option<nsh_core::element::Image> {
    if !total.is_finite() || total <= 0. {
        return None;
    }
    let mut path = String::new();
    for start in starts
        .into_iter()
        .filter(|&s| s > 0. && s < total)
        .take(128)
    {
        let x = (start / total * 1000.).round() as u32;
        let _ = write!(&mut path, "M{x} 0v4");
    }
    if path.is_empty() {
        return None;
    }
    let markup = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="4" viewBox="0 0 1000 4" preserveAspectRatio="none"><path d="{path}" stroke="#081018" stroke-width="3"/></svg>"##
    );
    Some(
        image(ImageSrc::svg_markup(&markup))
            .absolute()
            .inset_0()
            .size_full()
            .object_fit(ResizeMode::Stretch)
            .fade_duration(0_f32)
            .pointer_events(PointerEvents::None),
    )
}

pub fn heat_strip(picture: ImageSrc, offset: f32, height: f32) -> impl IntoElement {
    image(picture)
        .absolute()
        .left_0()
        .bottom(px(offset))
        .h(px(height))
        .w_full()
        .object_fit(ResizeMode::Stretch)
        .fade_duration(0_f32)
        .pointer_events(PointerEvents::None)
}

pub fn preview_card(picture: impl IntoElement, caption: impl IntoElement) -> View {
    view()
        .max_w(relative(0.78))
        .items_center()
        .p(px(5.))
        .gap(px(4.))
        .rounded(px(tokens::radius::MD))
        .bg(rgb(tokens::player::SCRIM).opacity(tokens::player::TV_DRAWER_ALPHA))
        .border_1()
        .border_color(tokens::hairline)
        .pointer_events(PointerEvents::None)
        .child(picture)
        .child(caption)
}

#[derive(Clone, Copy, PartialEq)]
pub struct Rail {
    pub height: f32,
    pub track: Rgba,
    pub buffer: Rgba,
    pub accent: Rgba,
    pub radius: f32,
}

impl Rail {
    pub fn playback(height: f32) -> Self {
        Self {
            height,
            track: rgb(TRACK),
            buffer: rgb(BUFFERED),
            accent: tokens::PLAYER_ACCENT.rgba(),
            radius: height / 2.,
        }
    }

    pub fn audio(expansion: f32) -> Self {
        Self {
            height: 2. + 2. * expansion.clamp(0., 1.),
            track: tokens::INK.rgba().opacity(0.09),
            buffer: tokens::INK.rgba().opacity(0.25),
            accent: tokens::ACCENT.rgba(),
            radius: 0.,
        }
    }

    pub fn view(
        self,
        played: impl Fn() -> f32 + 'static,
        buffered: impl Fn() -> f32 + 'static,
    ) -> View {
        let fill = |color: Rgba| {
            view()
                .absolute()
                .left_0()
                .h_full()
                .rounded(px(self.radius))
                .bg(color)
        };
        view()
            .w_full()
            .h(px(self.height))
            .rounded(px(self.radius))
            .bg(self.track)
            .pointer_events(PointerEvents::None)
            .child(fill(self.buffer).w(move || relative(fraction(buffered().into(), 1.))))
            .child(
                fill(self.accent)
                    .test_id("player-progress-played")
                    .w(move || relative(fraction(played().into(), 1.))),
            )
    }

    pub fn thumb(
        self,
        played: impl Fn() -> f32 + 'static,
        diameter: f32,
        outline: f32,
        border: Rgba,
        focus: bool,
    ) -> View {
        let radius = diameter / 2. + outline;
        view()
            .absolute()
            .left(move || relative(fraction(played().into(), 1.)))
            .ml(px(-radius))
            .top(px(self.height / 2. - radius))
            .size(px(2. * radius))
            .rounded_full()
            .bg(border)
            .child(
                view()
                    .absolute()
                    .inset(px(outline))
                    .rounded_full()
                    .bg(self.accent),
            )
            .when(focus, |v| {
                v.child(
                    view()
                        .absolute()
                        .inset(px(-3.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(INK)),
                )
            })
    }
}
pub fn heat_graph(values: &[f32], step: f64, seconds: f64) -> Option<String> {
    if !seconds.is_finite() || !step.is_finite() || seconds <= 0. || values.len() < 2 || step <= 0.
    {
        return None;
    }
    let bins = values.len().min(250);
    let mut heights = vec![0_u8; bins];
    for (at, value) in values.iter().copied().enumerate() {
        let x = (at as f64 * step / seconds * bins as f64) as usize;
        let Some(height) = heights.get_mut(x) else {
            break;
        };
        *height = (*height).max((value.clamp(0., 1.) * 29.).round() as u8);
    }
    let mut path = "M0 30".to_owned();
    for (i, height) in heights.into_iter().enumerate() {
        let x = (i * 1000 + 500) / bins;
        let _ = write!(&mut path, "L{x} {}", 30 - height);
    }
    let alpha = 0.22;
    Some(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="30" viewBox="0 0 1000 30" preserveAspectRatio="none"><path d="{path}L1000 30Z" fill="#a4d9ff" fill-opacity="{alpha:.2}"/></svg>"##
    ))
}
#[derive(PartialEq, Clone, Copy)]
pub enum Track {
    Audio {
        expansion: f32,
    },
    Pip {
        expanded: bool,
        accent: u32,
    },
    Scrub {
        hovered: bool,
        focused: bool,
        enabled: bool,
        accent: u32,
    },
}

impl Track {
    pub fn view(
        self,
        played: impl Fn() -> f32 + Copy + 'static,
        buffered: impl Fn() -> f32 + 'static,
    ) -> View {
        let (rail, opacity, diameter, border, outline, focus) = match self {
            Track::Audio { expansion } => (
                Rail::audio(expansion),
                expansion,
                10.,
                tokens::CHROME.rgba(),
                1.,
                false,
            ),
            Track::Pip { expanded, accent } => {
                let height = if expanded { 4. } else { 2. };
                (
                    Rail {
                        track: rgb(0x14171b).opacity(0.86),
                        accent: rgb(accent),
                        ..Rail::playback(height)
                    },
                    if expanded { 1. } else { 0. },
                    10.,
                    rgb(INK),
                    0.,
                    false,
                )
            }
            Track::Scrub {
                hovered,
                focused,
                enabled,
                accent,
            } => (
                Rail {
                    accent: rgb(accent),
                    buffer: rgb(INK).opacity(0.25),
                    ..Rail::playback(4.)
                },
                if enabled { 1. } else { 0. },
                if hovered { 11. } else { 8. },
                rgb(0x14171b),
                1.5,
                focused,
            ),
        };
        let base = rail.view(played, buffered);
        if opacity <= 0. {
            return base;
        }
        let thumb = if matches!(self, Track::Pip { .. }) {
            Rail {
                accent: border,
                ..rail
            }
        } else {
            rail
        };
        base.child(
            thumb
                .thumb(played, diameter, outline, border, focus)
                .opacity(opacity),
        )
    }
}
const SPREAD_SPEED: f32 = 1.5;

pub const EDGE_SAMPLE: f32 = 79. / SPREAD_SPEED;
pub const SAMPLES: usize = EDGE_SAMPLE as usize + 3;

fn smoothstep(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

pub fn wave_height(samples: &[f32; SAMPLES], distance: f32) -> f32 {
    let distance = distance.clamp(0., 1.);
    let index = distance * EDGE_SAMPLE;
    let j = index.floor() as usize;
    let t = index.fract();
    let u = 1. - t;
    let inner_weight = |x: f32| 4. - 6. * x * x + 3. * x.powi(3);
    let height = (smoothstep(samples[j.abs_diff(1)]) * u.powi(3)
        + smoothstep(samples[j]) * inner_weight(t)
        + smoothstep(samples[j + 1]) * inner_weight(u)
        + smoothstep(samples[j + 2]) * t.powi(3))
        / 6.;
    height * (1. - distance.powi(4))
}

pub fn heat_curve(start: [f32; 2], end: [f32; 2], fraction: f32) -> [[f32; 2]; 3] {
    let [x, y] = start;
    let [end_x, end_y] = end;
    let dx = (end_x - x) / 3.;
    let dy = end_y - y;
    let f = fraction.clamp(0., 1.);
    [
        [end_x, y + dy * smoothstep(f)],
        [x + dx, y],
        [end_x - dx, y + dy * (f * f)],
    ]
}

pub fn preview_position(width: f32, at: f32, bubble: f32) -> f32 {
    if !width.is_finite() || !bubble.is_finite() {
        return 0.;
    }
    let size = bubble.max(0.);
    (width * fraction(at.into(), 1.) - size / 2.).clamp(0., (width - size).max(0.))
}

pub fn preview_caption(caption: impl IntoReactive<SharedString>, scale: f32, center: bool) -> View {
    view()
        .w_full()
        .px(px(7. * scale))
        .py(px(3.5 * scale))
        .pointer_events(PointerEvents::None)
        .when(center, |v| v.items_center())
        .child(
            text(caption)
                .number_of_lines(1)
                .text_color(tokens::INK)
                .text_size(px(11. * scale))
                .font_feature_settings("tnum"),
        )
}

pub fn time_readout(
    elapsed: Memo<u64>,
    total: Memo<u64>,
    size: impl Fn() -> Points + Copy + 'static,
    clock: fn(u64) -> String,
) -> View {
    let available = signal(0.);
    view()
        .test_id("player-time")
        .overflow_hidden()
        .min_w_0()
        .flex_row()
        .items_center()
        .gap(px(3.))
        .on_layout(move |bounds: &Bounds<Points>| available.set(bounds.size.width.0))
        .child(when(
            move || available.get() >= size().0 * if elapsed.get() >= 3600 { 5. } else { 3.4 },
            move || {
                text(move || clock(elapsed.get()))
                    .text_size(size)
                    .number_of_lines(1)
                    .text_color(rgb(INK))
            },
        ))
        .child(when(
            move || {
                let count = if total.get() >= 3600 { 10. } else { 6.8 };
                available.get() >= size().0 * count
            },
            move || {
                [
                    text("/").text_size(size).text_color(rgb(INK).opacity(0.4)),
                    text(move || clock(total.get()))
                        .text_size(size)
                        .number_of_lines(1)
                        .text_color(rgb(INK).opacity(0.7)),
                ]
            },
        ))
}
