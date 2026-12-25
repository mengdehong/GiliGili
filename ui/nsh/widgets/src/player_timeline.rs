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
