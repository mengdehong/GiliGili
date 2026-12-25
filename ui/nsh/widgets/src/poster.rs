use crate::{VideoCard, tokens};
use nsh_core::prelude::*;

#[derive(Clone, Copy, PartialEq)]
pub struct PosterCard {
    pub scale: f32,
    pub title_line: f32,
    pub title_height: f32,
    pub title_gap: f32,
    pub subtitle_height: f32,
    pub subtitle_gap: f32,
    pub menu_width: f32,
}

impl PosterCard {
    pub fn cover(art: impl IntoElement, radius: f32) -> View {
        VideoCard::cover(art, radius).aspect_ratio(0.75)
    }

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

    pub fn rating(label: impl IntoReactive<SharedString>, scale: f32) -> View {
        view()
            .absolute()
            .right(px(8. * scale))
            .bottom(px(8. * scale))
            .rounded(px(4. * scale))
            .px(px(4. * scale))
            .bg(rgb(0).opacity(0.65))
            .child(
                text(label)
                    .text_size(px(13. * scale))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(0xffce70)),
            )
    }

    pub fn render(
        self,
        art: impl IntoElement,
        title: impl IntoReactive<SharedString>,
        subtitle: impl IntoReactive<SharedString>,
        opacity: f32,
    ) -> View {
        let title = title.into_reactive();
        let caption = view()
            .w_full()
            .opacity(opacity)
            .child(
                text(title.clone())
                    .mt(px(self.title_gap))
                    .h(px(self.title_height))
                    .number_of_lines(2)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(14. * self.scale))
                    .line_height(px(self.title_line))
                    .text_color(tokens::INK),
            )
            .child(
                text(subtitle)
                    .mt(px(self.subtitle_gap))
                    .mr(px(self.menu_width))
                    .h(px(self.subtitle_height))
                    .text_size(px(12. * self.scale))
                    .line_height(px(self.subtitle_height))
                    .number_of_lines(1)
                    .text_color(tokens::MUTED),
            );
        VideoCard::content(title, art, caption)
    }
}
