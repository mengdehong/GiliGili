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
    pub const FOLLOW_WIDTH: f32 = 84.;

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
                    .fade_duration(0_f32)
                    .on_load(move |_: &Size<DevicePixels>| show_icon.set(false))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ResizeMode::Cover)
            }))
    }

    pub fn reactive_avatar(
        source: impl Fn() -> Option<String> + Copy + 'static,
        size: impl Fn() -> f32 + Copy + 'static,
    ) -> View {
        let url = computed(source);
        let size = computed(size);
        let loaded = signal(None::<String>);
        let show_icon = move || {
            url.with(|src| match src {
                None => true,
                Some(src) => loaded.with(|done| done.as_deref() != Some(src.as_str())),
            })
        };
        view()
            .size(move || px(size.get()))
            .flex_none()
            .overflow_hidden()
            .rounded(move || px(size.get() * 0.5))
            .bg(tokens::RAISED)
            .items_center()
            .justify_center()
            .child(when(show_icon, move || {
                dynamic(move || icon(PROFILE, size.get() * 0.76, || tokens::MUTED.rgba()))
            }))
            .child(when(
                move || url.with(Option::is_some),
                move || {
                    cleanup(move || loaded.set(None));
                    image(move || ImageSrc::from(url.get().unwrap_or_default()))
                        .fade_duration(0_f32)
                        .on_load(move |_: &Size<DevicePixels>| {
                            loaded.set(url.get_untracked());
                        })
                        .on_error(move |_: &str| {
                            loaded.set(None);
                        })
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ResizeMode::Cover)
                },
            ))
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
                                    .flex_shrink(1.)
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

    pub(crate) fn badge(label: impl IntoReactive<SharedString>, color: tokens::Tone) -> View {
        view()
            .flex_none()
            .rounded(px(4.))
            .px(px(3.5))
            .bg(move || color.rgba().opacity(0.10))
            .child(
                text(label)
                    .number_of_lines(1)
                    .text_color(color)
                    .text_size(px(10.5)),
            )
    }

    pub fn follow_width(ctx: impl ControlContext) -> f32 {
        let style = ctx.controls();
        let padding = if style.layout == tokens::ControlLayout::Tv {
            tokens::space::LG
        } else {
            tokens::space::MD
        };
        (style.typography.label * font_scale() * 3.5 + 2. * (padding + 1.))
            .ceil()
            .max(Self::FOLLOW_WIDTH)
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
                } else {
                    crate::follow::follow_label(following())
                }
            },
            ButtonVariant::Ghost,
            || false,
            || false,
            move || enabled() && !busy(),
            press,
        )
        .flex_none()
        .w(move || px(Self::follow_width(ctx.get())))
    }
}
