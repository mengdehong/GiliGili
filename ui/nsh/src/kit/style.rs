use nsh_core::{element::ImageSrc, prelude::*};

pub use crate::theme::icons::*;
pub use crate::tokens::{
    ACCENT, BG, BORDER as DIVIDER, CHROME as BAR, INK as PRIMARY, MUTED, RAISED,
    SELECTION as ACTIVE,
};

pub fn icon(
    source: &'static str,
    size: f32,
    tint: impl Fn() -> Rgba + 'static,
) -> impl IntoElement {
    svg(ImageSrc::svg_markup(source))
        .size(px(size))
        .flex_none()
        .text_color(tint)
}

pub fn label(
    s: impl IntoReactive<SharedString>,
    size: f32,
    color: impl Into<crate::tokens::Tone>,
) -> Text {
    text(s)
        .text_size(px(size))
        .text_color(color.into())
        .number_of_lines(1)
}

pub fn selection(selected: bool) -> AccessibilityState {
    AccessibilityState {
        selected,
        ..Default::default()
    }
}

pub fn stage_side(left: bool) -> View {
    let column = view()
        .absolute()
        .top_0()
        .bottom_0()
        .justify_center()
        .pointer_events(PointerEvents::BoxNone);
    if left {
        column.left(move || safe_area().left + px(12.))
    } else {
        column.right(move || safe_area().right + px(12.))
    }
}

pub fn transparent() -> Rgba {
    rgb(0).opacity(0.)
}

pub use ui_model::format::{abbreviated_count as number, clock};
