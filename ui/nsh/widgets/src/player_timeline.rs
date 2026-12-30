use super::{BUFFERED, INK, TRACK};
use crate::tokens;
use nsh_core::{ClipInset, ResizeMode, element::ImageSrc, prelude::*};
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

pub fn annotations(watched: impl IntoElement, markers: impl IntoElement) -> View {
    view()
        .absolute()
        .left_0()
        .bottom(relative(1.))
        .mb(px(2.))
        .w_full()
        .gap(px(1.))
        .pointer_events(PointerEvents::None)
        .child(watched)
        .child(markers)
}

pub fn marker_strip(
    segments: Option<View>,
    chapters: Option<nsh_core::element::Image>,
) -> Option<View> {
    (segments.is_some() || chapters.is_some()).then(|| {
        view()
            .test_id("player-marker-strip")
            .w_full()
            .h(px(3.))
            .pointer_events(PointerEvents::None)
            .child(segments)
            .child(chapters)
    })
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
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="4" viewBox="0 0 1000 4" preserveAspectRatio="none"><path d="{path}" stroke="#ffffff" stroke-opacity="0.8" stroke-width="3"/></svg>"##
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

pub fn watched_strip(picture: Option<ImageSrc>, height: f32, watched: Memo<Vec<Span>>) -> View {
    let Some(picture) = picture else {
        return view()
            .test_id("player-watched-ranges")
            .w_full()
            .h(px(3.))
            .bg(rgb(INK).opacity(0.08))
            .pointer_events(PointerEvents::None)
            .child(each(
                move || watched.get(),
                |span| span.left.to_bits(),
                move |span, _| {
                    view()
                        .absolute()
                        .h_full()
                        .left(move || relative(span.get().left))
                        .w(move || relative(span.get().width))
                        .bg(move || tokens::PLAYER_ACCENT.rgba().opacity(0.18))
                        .border_t(px(1.))
                        .border_color(move || tokens::PLAYER_ACCENT.rgba().opacity(0.64))
                },
            ));
    };
    let wave = move || {
        image(picture.clone())
            .absolute()
            .inset_0()
            .size_full()
            .object_fit(ResizeMode::Stretch)
            .fade_duration(0_f32)
            .pointer_events(PointerEvents::None)
    };
    view()
        .test_id("player-heat-strip")
        .h(px(height))
        .w_full()
        .pointer_events(PointerEvents::None)
        .child(wave().opacity(0.33))
        .child(each(
            move || watched.get(),
            |span| span.left.to_bits(),
            move |span, _| {
                wave().tint_color(tokens::PLAYER_ACCENT).clip_path(move || {
                    let span = span.get();
                    ClipInset::new()
                        .left(relative(span.left))
                        .right(relative((1. - span.left - span.width).max(0.)))
                })
            },
        ))
}

pub fn preview_card(tv: bool, picture: impl IntoElement, caption: Text) -> View {
    view()
        .max_w(relative(0.78))
        .items_center()
        .gap(px(4.))
        .when(tv, |v| {
            v.p(px(5.))
                .rounded(px(tokens::radius::MD))
                .bg(rgb(tokens::player::SCRIM).opacity(tokens::player::TV_DRAWER_ALPHA))
                .border_1()
                .border_color(tokens::hairline)
        })
        .pointer_events(PointerEvents::None)
        .child(picture)
        .child(caption.when(!tv, tokens::overlay_text))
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
}
fn write_coord(out: &mut String, value: f32) {
    let tenths = (value * 10.).round() as i32;
    if tenths % 10 == 0 {
        let _ = write!(out, "{}", tenths / 10);
    } else {
        let _ = write!(out, "{}.{}", tenths / 10, (tenths % 10).abs());
    }
}

pub fn heat_graph(values: &[f32], step: f64, seconds: f64) -> Option<String> {
    if !seconds.is_finite() || !step.is_finite() || seconds <= 0. || values.len() < 2 || step <= 0.
    {
        return None;
    }
    const MAX_BINS: usize = 64;
    const TOP: f32 = 1.5;
    const FLOOR: f32 = 28.5;
    let bins = values.len().min(MAX_BINS);
    let mut heights = vec![0.0_f32; bins];
    for (at, value) in values.iter().copied().enumerate() {
        let frac = at as f64 * step / seconds;
        if frac >= 1. {
            break;
        }
        let x = ((frac * bins as f64) as usize).min(bins - 1);
        heights[x] = heights[x].max(value.clamp(0., 1.));
    }
    if bins >= 5 {
        let raw = heights.clone();
        for i in 1..bins - 1 {
            heights[i] = 0.15 * raw[i - 1] + 0.7 * raw[i] + 0.15 * raw[i + 1];
        }
    }
    let y_of = |v: f32| FLOOR - v.clamp(0., 1.) * (FLOOR - TOP);
    let mut points = Vec::with_capacity(bins + 2);
    points.push((0.0_f32, y_of(heights[0])));
    for (i, height) in heights.iter().copied().enumerate() {
        points.push(((i as f32 + 0.5) * 1000. / bins as f32, y_of(height)));
    }
    points.push((1000.0_f32, y_of(heights[bins - 1])));

    let n = points.len();
    let mut slopes = Vec::with_capacity(n - 1);
    for pair in points.windows(2) {
        let dx = pair[1].0 - pair[0].0;
        slopes.push(if dx > 0. {
            (pair[1].1 - pair[0].1) / dx
        } else {
            0.
        });
    }
    let mut tangents = vec![0.0_f32; n];
    for i in 1..n - 1 {
        let d0 = slopes[i - 1];
        let d1 = slopes[i];
        if d0 * d1 > 0. {
            let h0 = points[i].0 - points[i - 1].0;
            let h1 = points[i + 1].0 - points[i].0;
            let w0 = 2. * h1 + h0;
            let w1 = h1 + 2. * h0;
            tangents[i] = (w0 + w1) / (w0 / d0 + w1 / d1);
        }
    }

    let mut curve = String::with_capacity(n * 24);
    let mut i = 0;
    while i + 1 < n {
        let (x0, y0) = points[i];
        let (x1, y1) = points[i + 1];
        if (y0 - y1).abs() < 0.05 && tangents[i].abs() < 1e-4 && tangents[i + 1].abs() < 1e-4 {
            let mut end = i + 1;
            while end + 1 < n
                && (points[end + 1].1 - y0).abs() < 0.05
                && tangents[end].abs() < 1e-4
                && tangents[end + 1].abs() < 1e-4
            {
                end += 1;
            }
            curve.push('L');
            write_coord(&mut curve, points[end].0);
            curve.push(' ');
            write_coord(&mut curve, points[end].1);
            i = end;
            continue;
        }
        let h = x1 - x0;
        let c1x = x0 + h / 3.;
        let c1y = (y0 + tangents[i] * h / 3.).clamp(TOP, FLOOR);
        let c2x = x1 - h / 3.;
        let c2y = (y1 - tangents[i + 1] * h / 3.).clamp(TOP, FLOOR);
        curve.push('C');
        write_coord(&mut curve, c1x);
        curve.push(' ');
        write_coord(&mut curve, c1y);
        curve.push(' ');
        write_coord(&mut curve, c2x);
        curve.push(' ');
        write_coord(&mut curve, c2y);
        curve.push(' ');
        write_coord(&mut curve, x1);
        curve.push(' ');
        write_coord(&mut curve, y1);
        i += 1;
    }

    let mut start_y = String::new();
    write_coord(&mut start_y, points[0].1);
    let fill_alpha = 0.24;
    let stroke_alpha = 0.85;
    Some(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="30" viewBox="0 0 1000 30" preserveAspectRatio="none"><path d="M0 30L0 {start_y}{curve}L1000 30Z" fill="#ffffff" fill-opacity="{fill_alpha:.2}"/><path d="M0 {start_y}{curve}" fill="none" stroke="#ffffff" stroke-opacity="{stroke_alpha:.2}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>"##
    ))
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
