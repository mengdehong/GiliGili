use nsh_core::{element::ImageSrc, prelude::*};

pub const BG: u32 = 0x202329;
pub const BAR: u32 = 0x191c21;
pub const RAISED: u32 = 0x2b3038;
pub const DIVIDER: u32 = 0x373d46;
pub const ACTIVE: u32 = 0x223e56;
pub const PRIMARY: u32 = 0xe9edf2;
pub const MUTED: u32 = 0xa2acb8;
pub const ACCENT: u32 = 0x64bfff;
pub use crate::theme::icons::*;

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

pub fn label(s: impl IntoReactive<SharedString>, size: f32, color: u32) -> Text {
    text(s)
        .text_size(px(size))
        .text_color(rgb(color))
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

pub fn action(
    glyph: &'static str,
    name: &'static str,
    size: f32,
    focused: impl Fn() -> bool + Copy + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    view()
        .size(px(size))
        .flex_none()
        .items_center()
        .justify_center()
        .label(name)
        .role(AccessibilityRole::Button)
        .accessibility_state(move || selection(focused()))
        .rounded(px(7.))
        .border_2()
        .border_color(move || {
            if focused() {
                rgb(ACCENT)
            } else {
                transparent()
            }
        })
        .bg(move || {
            if selected() || focused() {
                rgb(ACTIVE)
            } else {
                transparent()
            }
        })
        .hover(|s| s.bg(rgb(DIVIDER)))
        .active(|s| s.opacity(0.65))
        .on_press(press)
        .child(icon(glyph, size * 0.50, move || {
            rgb(if selected() || focused() {
                ACCENT
            } else {
                PRIMARY
            })
        }))
}

pub fn waiting(message: &'static str) -> View {
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .child(label(message, 16., MUTED))
}

pub fn notice(message: String, retry: Option<(&'static str, impl Fn() + 'static)>) -> View {
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(px(18.))
        .p(px(20.))
        .child(text(message).text_color(rgb(MUTED)).text_size(px(16.)))
        .child(retry.map(|(caption, press)| {
            view()
                .role(AccessibilityRole::Button)
                .label(caption)
                .h(px(48.))
                .px(px(22.))
                .bg(rgb(ACTIVE))
                .rounded(px(7.))
                .border_1()
                .border_color(rgb(ACCENT))
                .justify_center()
                .on_press(press)
                .child(label(caption, 16., ACCENT))
        }))
}

pub fn transparent() -> Rgba {
    rgb(0).opacity(0.)
}

pub use ui_model::format::{abbreviated_count as number, clock};
