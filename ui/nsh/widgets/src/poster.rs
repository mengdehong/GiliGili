use crate::tokens;
use nsh_core::prelude::*;

pub struct PosterCard;

impl PosterCard {
    pub fn badge(label: impl IntoReactive<SharedString>, scale: f32) -> View {
        let label = label.into_reactive();
        let caption = label.clone();
        let vip = computed(move || label.get().contains("会员"));
        view()
            .absolute()
            .bottom(px(8. * scale))
            .left(px(8. * scale))
            .min_h(px(18. * scale))
            .justify_center()
            .px(px(4. * scale))
            .rounded(px(4. * scale))
            .bg(move || {
                if vip.get() {
                    tokens::status::WARNING_TINT.rgba()
                } else {
                    rgb(0).opacity(0.65)
                }
            })
            .border(move || px(if vip.get() { 0. } else { 1. }))
            .border_color(rgb(0xffffff).opacity(0.14))
            .child(
                text(move || {
                    let value = caption.get();
                    if value.as_ref() == "会员" {
                        SharedString::from("大会员")
                    } else {
                        value
                    }
                })
                .number_of_lines(1)
                .text_size(px(11. * scale))
                .line_height(px(16. * scale))
                .text_color(move || {
                    if vip.get() {
                        tokens::status::WARNING.rgba()
                    } else {
                        rgb(0xffffff).opacity(0.92)
                    }
                }),
            )
    }
}
