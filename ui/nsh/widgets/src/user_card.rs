use crate::{
    controls::{ButtonVariant, button},
    icons::{PROFILE, icon},
    tokens::{self, ControlContext},
};
use nsh_core::{element::ImageSrc, prelude::*};

#[derive(Clone, Copy, PartialEq)]
pub struct UserCard {
    pub diameter: f32,
    pub name_size: f32,
    pub meta_size: f32,
    pub gap: f32,
    pub line_gap: f32,
    pub name_color: tokens::Tone,
    pub name_weight: FontWeight,
}

impl UserCard {
    pub fn new(diameter: f32, name_size: f32, meta_size: f32) -> Self {
        Self {
            diameter,
            name_size,
            meta_size,
            gap: diameter * 7. / 44.,
            line_gap: 0.,
            name_color: tokens::INK,
            name_weight: FontWeight(600),
        }
    }

    pub fn avatar(source: Option<String>, size: f32) -> View {
        let show_icon = signal(true);
        view()
            .size(px(size))
            .flex_none()
            .overflow_hidden()
            .rounded(px(size * 0.5))
            .bg(tokens::RAISED)
            .items_center()
            .justify_center()
            .child(when(show_icon, move || {
                icon(PROFILE, size * 0.76, || tokens::MUTED.rgba())
            }))
            .child(source.map(|s| {
                image(ImageSrc::from(s))
                    .on_load(move |_: &Size<DevicePixels>| show_icon.set(false))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ResizeMode::Cover)
            }))
    }

    pub fn identity(
        self,
        avatar: impl IntoElement,
        name: impl IntoReactive<SharedString>,
        meta: Option<Text>,
        bio: Option<Text>,
        badges: Option<impl IntoElement>,
    ) -> View {
        let name = name.into_reactive();
        view()
            .flex_row()
            .min_w_0()
            .items_center()
            .gap(px(self.gap))
            .role(AccessibilityRole::Button)
            .label(name.clone())
            .child(view().size(px(self.diameter)).flex_none().child(avatar))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(self.line_gap))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(self.gap / 2.))
                            .min_w_0()
                            .child(
                                text(name)
                                    .min_w_0()
                                    .number_of_lines(1)
                                    .text_size(px(self.name_size))
                                    .font_weight(self.name_weight)
                                    .text_color(self.name_color),
                            )
                            .children(badges),
                    )
                    .children(meta.map(|t| {
                        t.number_of_lines(1)
                            .text_size(px(self.meta_size))
                            .text_color(tokens::MUTED)
                    }))
                    .children(bio.map(|t| {
                        t.number_of_lines(2)
                            .text_size(px(self.meta_size))
                            .text_color(tokens::INK)
                    })),
            )
    }

    pub fn badge(
        label: impl IntoReactive<SharedString>,
        color: tokens::Tone,
        scale: f32,
        alpha: f32,
    ) -> View {
        view()
            .flex_none()
            .rounded(px(4. * scale))
            .px(px(3.5 * scale))
            .bg(move || color.rgba().opacity(0.10 * alpha))
            .child(
                text(label)
                    .number_of_lines(1)
                    .text_color(color)
                    .text_size(px(10.5 * scale)),
            )
    }

    pub fn follow_button(
        ctx: Memo<impl ControlContext>,
        following: impl Fn() -> bool + Copy + 'static,
        busy: impl Fn() -> bool + Copy + 'static,
        enabled: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        button(
            ctx,
            None,
            move || {
                if busy() {
                    "处理中"
                } else if following() {
                    "已关注"
                } else {
                    "＋ 关注"
                }
            },
            ButtonVariant::Ghost,
            || false,
            move || !following(),
            move || enabled() && !busy(),
            press,
        )
    }
}
