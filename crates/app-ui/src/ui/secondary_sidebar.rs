use gpui_kit::{
    App, Div, ElementId, FontWeight,
    assets::IconName,
    component::{
        ActiveTheme, Selectable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb,
};

use super::{Palette, icons::sidebar_icon};

const LAYOUT_MIN: f32 = 720.;
const DEFAULT_WIDTH: f32 = 196.;
pub(crate) const MIN_WIDTH: f32 = 164.;
const MAX_WIDTH: f32 = 280.;
const DETAIL_MIN: f32 = 440.;
pub(crate) const DETAIL_GAP: f32 = 44.;
pub(crate) const SCROLL_INSET: f32 = 16.;

pub(crate) fn width(available: f32, requested: Option<f32>, minimum: f32) -> Option<f32> {
    (available >= LAYOUT_MIN)
        .then(|| clamp_width(available, requested.unwrap_or(DEFAULT_WIDTH), minimum))
}

pub(crate) fn clamp_width(available: f32, width: f32, minimum: f32) -> f32 {
    width.clamp(
        minimum,
        (available - DETAIL_GAP - SCROLL_INSET - DETAIL_MIN).clamp(minimum, MAX_WIDTH),
    )
}

pub(crate) fn panel(width: f32, scale: f32, cx: &App) -> Div {
    div()
        .relative()
        .w(px(width * scale))
        .pr(px(12. * scale))
        .border_r_1()
        .border_color(cx.theme().foreground.alpha(0.08))
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(14. * scale))
}

pub(crate) fn item(
    id: impl Into<ElementId>,
    icon: IconName,
    label: &'static str,
    selected: bool,
    palette: Palette,
    scale: f32,
    cx: &App,
) -> Button {
    Button::new(id)
        .ghost()
        .accessibility_label(label)
        .child(
            div()
                .flex()
                .w_full()
                .items_center()
                .gap(px(10. * scale))
                .child(
                    sidebar_icon(icon)
                        .size(px(16. * scale))
                        .text_color(rgb(if selected { palette.ink } else { palette.muted })),
                )
                .child(div().truncate().text_left().child(label)),
        )
        .flex_none()
        .w_full()
        .h(px(34. * scale))
        .px(px(9. * scale))
        .rounded(px(6. * scale))
        .justify_start()
        .selected(selected)
        .when(selected, |button| {
            button
                .bg(cx.theme().foreground.alpha(0.08))
                .text_color(rgb(palette.ink))
                .font_weight(FontWeight::MEDIUM)
        })
}
