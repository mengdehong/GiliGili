use crate::{
    policy::UiContext,
    style::icon,
    tokens::{self, ControlScale, TypeScale},
};
use nsh_core::prelude::*;
pub use ui_nsh_widgets::controls::*;

pub fn value_indicator(
    ctx: Memo<UiContext>,
    value: impl IntoReactive<SharedString>,
    selector: bool,
) -> View {
    view()
        .when(selector, |v| {
            v.min_h(move || {
                px(if ctx.get().is_tv() {
                    36.
                } else {
                    ui_model::design::TAB_HEIGHT
                })
            })
            .px(px(9.))
            .rounded(px(9.))
            .bg(move || tokens::INK.rgba().opacity(0.045))
        })
        .flex_row()
        .items_center()
        .gap(px(tokens::space::XS))
        .child(
            text(value)
                .max_w(move || {
                    px(if selector {
                        (ctx.get().content_width() * 0.32 - 40.).clamp(52., 180.)
                    } else {
                        (ctx.get().safe_width() * 0.33).min(204.)
                    })
                })
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                .text_color(if selector { tokens::INK } else { tokens::MUTED })
                .number_of_lines(1),
        )
        .child(dynamic(move || {
            let size = ControlScale::for_distance(ctx.get().distance).icon * 0.78;
            icon(
                if selector {
                    tokens::icons::CHEVRON_DOWN
                } else {
                    tokens::icons::CHEVRON_RIGHT
                },
                size,
                || tokens::META.rgba(),
            )
        }))
}

pub(crate) fn send_button(
    id: &'static str,
    ready: impl Fn() -> bool + Copy + 'static,
    send: impl Fn() + 'static,
) -> View {
    view()
        .test_id(id)
        .role(AccessibilityRole::Button)
        .label("发送")
        .h(px(34.))
        .min_w(px(58.))
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .disabled(move || !ready())
        .bg(move || {
            if ready() {
                tokens::ACCENT
            } else {
                tokens::HOVER
            }
            .rgba()
        })
        .on_press(move || {
            if ready() {
                send()
            }
        })
        .child(text("发送").text_size(px(14.)).text_color(move || {
            if ready() {
                tokens::ON_ACCENT
            } else {
                tokens::MUTED
            }
            .rgba()
        }))
}
