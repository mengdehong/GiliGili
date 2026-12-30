use crate::{
    UserCard,
    controls::{ButtonVariant, button, icon_hint, phone_hit_slop, selection},
    focus::{focus_border_width, shows_focus},
    icons::icon,
    tokens::{self, ControlContext, ControlLayout},
};
use nsh_core::{element::ImageSrc, prelude::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    pub label: &'static str,
    pub svg: &'static str,
    pub width: u8,
}

pub(crate) fn author_badge(size: f32, tint: tokens::Tone) -> View {
    view()
        .flex_none()
        .min_h(px(size + 5.))
        .px(px(4.))
        .justify_center()
        .rounded(px(tokens::radius::XS))
        .bg(tint)
}

impl Level {
    pub fn view(self, size: f32) -> View {
        let scale = size / 11.;
        author_badge(size, tokens::Tone::AuthorBadgeTint)
            .label(self.label)
            .child(
                svg(ImageSrc::svg_markup(self.svg))
                    .w(px(f32::from(self.width) * scale))
                    .h(px(size))
                    .text_color(tokens::Tone::AuthorBadge),
            )
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub avatar: Option<String>,
    pub level: Option<Level>,
}
impl Identity {
    pub fn view(&self, details: impl IntoElement) -> View {
        let white = rgb(crate::player::INK);
        view()
            .flex_row()
            .min_w_0()
            .items_center()
            .gap(px(12.))
            .child(UserCard::avatar(self.avatar.clone(), 56.))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        view()
                            .flex_row()
                            .min_w_0()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                text(self.name.clone())
                                    .min_w_0()
                                    .flex_shrink(1.)
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .number_of_lines(1)
                                    .text_color(white)
                                    .test_id("creator-name"),
                            )
                            .children(self.level.map(|level| level.view(11.))),
                    )
                    .child(details),
            )
    }
    pub fn reactive_view(
        name: impl IntoReactive<SharedString>,
        avatar: impl Fn() -> Option<String> + Copy + 'static,
        level: impl Fn() -> Option<Level> + Copy + 'static,
        details: impl IntoElement,
    ) -> View {
        let white = rgb(crate::player::INK);
        let level = computed(level);
        view()
            .flex_row()
            .min_w_0()
            .items_center()
            .gap(px(12.))
            .child(UserCard::reactive_avatar(avatar, || 56.))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        view()
                            .flex_row()
                            .min_w_0()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                text(name)
                                    .min_w_0()
                                    .flex_shrink(1.)
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .number_of_lines(1)
                                    .text_color(white)
                                    .test_id("creator-name"),
                            )
                            .child(dynamic(move || level.get().map(|level| level.view(11.)))),
                    )
                    .child(details),
            )
    }
}

fn backdrop(url: Option<String>, deep_scrim: bool) -> View {
    view()
        .w_full()
        .rounded(px(tokens::radius::SM))
        .overflow_hidden()
        .bg(rgb(0x242631))
        .min_h(px(150.))
        .justify_end()
        .child(url.map(|s| {
            image(ImageSrc::from(s))
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ResizeMode::Cover)
        }))
        .child(
            view()
                .absolute()
                .inset_0()
                .bg_linear_to_t()
                .gradient_from(rgb(tokens::player::SCRIM).opacity(0.83))
                .gradient_via(rgb(tokens::player::SCRIM).opacity(0.5))
                .gradient_via_position(Percentage(if deep_scrim { 0.6 } else { 0.35 }))
                .gradient_to(tokens::transparent())
                .pointer_events(PointerEvents::None),
        )
}

pub fn banner(url: Option<String>, narrow: bool, identity: View, actions: Option<View>) -> View {
    let has_actions = actions.is_some();
    backdrop(url, narrow && has_actions).child(profile(narrow, identity, actions))
}

pub fn reactive_banner(
    url: impl Fn() -> Option<String> + Copy + 'static,
    narrow: Memo<bool>,
    identity: View,
    actions: impl IntoElement,
) -> View {
    let url = computed(url);
    view()
        .w_full()
        .rounded(px(tokens::radius::SM))
        .overflow_hidden()
        .bg(rgb(0x242631))
        .min_h(px(150.))
        .justify_end()
        .child(view().absolute().inset_0().child(when(
            move || url.with(Option::is_some),
            move || {
                image(move || ImageSrc::from(url.get().unwrap_or_default()))
                    .size_full()
                    .object_fit(ResizeMode::Cover)
            },
        )))
        .child(
            view()
                .absolute()
                .inset_0()
                .bg_linear_to_t()
                .gradient_from(rgb(tokens::player::SCRIM).opacity(0.83))
                .gradient_via(rgb(tokens::player::SCRIM).opacity(0.5))
                .gradient_via_position(Percentage(0.35))
                .gradient_to(move || {
                    rgb(tokens::player::SCRIM).opacity(if narrow.get() { 0.24 } else { 0. })
                })
                .pointer_events(PointerEvents::None),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .px(move || px(if narrow.get() { 12. } else { 16. }))
                .pb(px(12.))
                .gap(move || px(if narrow.get() { 0. } else { 8. }))
                .child(identity.flex_1())
                .child(actions),
        )
}

fn profile(narrow: bool, identity: View, actions: Option<View>) -> View {
    let has_actions = actions.is_some();
    view()
        .w_full()
        .px(px(if narrow { 12. } else { 16. }))
        .pb(px(12.))
        .when(has_actions, |v| v.gap(px(if narrow { 4. } else { 8. })))
        .when(!narrow, |v| v.flex_row().items_center())
        .child(identity.when(!narrow, |v| v.flex_1()))
        .child(actions)
}

pub fn profile_card(
    attached: impl Fn() -> bool + Copy + 'static,
    banner: View,
    footer: impl IntoElement,
) -> View {
    view()
        .w_full()
        .rounded(px(tokens::radius::SM))
        .overflow_hidden()
        .bg(move || {
            if attached() {
                tokens::SURFACE.rgba()
            } else {
                tokens::transparent()
            }
        })
        .border(move || px(if attached() { 1. } else { 0. }))
        .border_color(move || {
            if attached() {
                tokens::hairline()
            } else {
                tokens::transparent()
            }
        })
        .child(banner)
        .child(footer)
}

pub fn attached_footer() -> View {
    view()
        .w_full()
        .bg(tokens::SURFACE)
        .border_t_1()
        .border_color(tokens::hairline)
        .px(px(12.))
        .py(px(10.))
        .gap(px(8.))
}

pub fn scrim_actions() -> View {
    view()
        .flex_none()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::XS))
}

pub fn scrim_divider() -> View {
    view()
        .flex_none()
        .w(px(1.))
        .h(px(14.))
        .mx(px(2.))
        .bg(rgb(0xffffff).opacity(0.18))
}

#[allow(clippy::too_many_arguments)]
pub fn follow_button(
    ctx: Memo<impl ControlContext>,
    caption: impl IntoReactive<SharedString>,
    following: impl Fn() -> bool + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let caption = caption.into_reactive();
    let label = caption.clone();
    let ring = move || enabled() && shows_focus(ctx.get(), focused());
    let ink = move || {
        if ring() {
            tokens::ACCENT.rgba()
        } else if following() {
            tokens::MUTED.rgba()
        } else {
            tokens::INK.rgba()
        }
    };
    view()
        .flex_row()
        .items_center()
        .justify_center()
        .h(move || px(ctx.get().controls().scale.pill_height))
        .px(move || {
            px(if ctx.get().controls().layout == ControlLayout::Tv {
                tokens::space::LG
            } else {
                tokens::space::MD
            })
        })
        .rounded(move || px(ctx.get().controls().radii.small))
        .hit_slop(move || phone_hit_slop(ctx.get()))
        .role(AccessibilityRole::Button)
        .label(move || label.get())
        .disabled(move || !enabled())
        .opacity(move || if enabled() { 1. } else { 0.45_f32 })
        .accessibility_state(move || AccessibilityState {
            disabled: !enabled(),
            ..selection(following() || ring())
        })
        .bg(move || {
            if ring() {
                tokens::FOCUS_SURFACE.rgba()
            } else if following() {
                tokens::SURFACE.rgba()
            } else {
                tokens::HOVER.rgba()
            }
        })
        .border(move || {
            px(if ring() {
                focus_border_width(ctx.get())
            } else {
                1.
            })
        })
        .border_color(move || {
            if ring() {
                tokens::FOCUS_RING.rgba()
            } else if following() {
                tokens::hairline()
            } else {
                tokens::BORDER.rgba()
            }
        })
        .hover(|s| s.bg(tokens::PRESSED))
        .active(|s| s.opacity(0.76))
        .on_press(move || {
            if enabled() {
                press();
            }
        })
        .child(
            text(caption)
                .text_size(move || px(ctx.get().controls().typography.label))
                .text_color(ink)
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        )
}

#[allow(clippy::too_many_arguments)]
pub fn scrim_button(
    ctx: Memo<impl ControlContext>,
    glyph: Option<&'static str>,
    caption: impl IntoReactive<SharedString>,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let caption = caption.into_reactive();
    let label = caption.clone();
    let ring = move || enabled() && shows_focus(ctx.get(), focused());
    let ink = move || {
        if ring() {
            tokens::ACCENT.rgba()
        } else {
            rgb(crate::player::INK)
        }
    };
    view()
        .flex_none()
        .flex_row()
        .items_center()
        .justify_center()
        .h(move || {
            px(ctx
                .get()
                .controls()
                .scale
                .pill_height
                .max(tokens::MIN_TOUCH_TARGET))
        })
        .px(move || {
            px(if ctx.get().controls().layout == ControlLayout::Tv {
                tokens::space::LG
            } else {
                tokens::space::SM
            })
        })
        .gap(px(tokens::space::XS))
        .rounded(move || px(ctx.get().controls().radii.small))
        .role(AccessibilityRole::Button)
        .label(move || label.get())
        .disabled(move || !enabled())
        .opacity(move || if enabled() { 1. } else { 0.45_f32 })
        .accessibility_state(move || AccessibilityState {
            disabled: !enabled(),
            ..selection(active() || ring())
        })
        .bg(move || {
            if ring() {
                tokens::FOCUS_SURFACE.rgba()
            } else if active() {
                rgb(0xffffff).opacity(0.14)
            } else {
                tokens::transparent()
            }
        })
        .border(move || {
            px(if ring() {
                focus_border_width(ctx.get())
            } else {
                0.
            })
        })
        .border_color(move || {
            if ring() {
                tokens::FOCUS_RING.rgba()
            } else {
                tokens::transparent()
            }
        })
        .hover(|s| s.bg(rgb(0xffffff).opacity(0.16)))
        .active(|s| s.opacity(0.76))
        .on_press(move || {
            if enabled() {
                press();
            }
        })
        .children(glyph.map(|source| {
            dynamic(move || icon(source, ctx.get().controls().scale.icon * 0.82, ink))
        }))
        .child(
            text(caption)
                .text_size(move || px(ctx.get().controls().typography.label))
                .text_color(ink)
                .map(tokens::overlay_text)
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        )
}

pub fn scrim_icon_button(
    ctx: Memo<impl ControlContext>,
    glyph: &'static str,
    name: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let ring = move || shows_focus(ctx.get(), focused());
    let ink = move || {
        if ring() {
            tokens::ACCENT.rgba()
        } else {
            rgb(crate::player::INK)
        }
    };
    view()
        .flex_none()
        .size(move || {
            px(ctx
                .get()
                .controls()
                .scale
                .pill_height
                .max(tokens::MIN_TOUCH_TARGET))
        })
        .items_center()
        .justify_center()
        .rounded(move || px(ctx.get().controls().radii.small))
        .role(AccessibilityRole::Button)
        .label(name)
        .tooltip(icon_hint(name))
        .accessibility_state(move || selection(ring()))
        .bg(move || {
            if ring() {
                tokens::FOCUS_SURFACE.rgba()
            } else {
                tokens::transparent()
            }
        })
        .border(move || {
            px(if ring() {
                focus_border_width(ctx.get())
            } else {
                0.
            })
        })
        .border_color(move || {
            if ring() {
                tokens::FOCUS_RING.rgba()
            } else {
                tokens::transparent()
            }
        })
        .hover(|s| s.bg(rgb(0xffffff).opacity(0.16)))
        .active(|s| s.opacity(0.76))
        .on_press(press)
        .child(dynamic(move || {
            icon(glyph, ctx.get().controls().scale.icon * 0.9, ink)
        }))
}

pub fn outlined_icon_button(
    ctx: Memo<impl ControlContext>,
    glyph: &'static str,
    name: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let ring = move || shows_focus(ctx.get(), focused());
    let ink = move || {
        if ring() {
            tokens::ACCENT.rgba()
        } else {
            tokens::INK.rgba()
        }
    };
    view()
        .flex_none()
        .size(move || px(ctx.get().controls().scale.pill_height))
        .items_center()
        .justify_center()
        .rounded(move || px(ctx.get().controls().radii.small))
        .hit_slop(move || phone_hit_slop(ctx.get()))
        .role(AccessibilityRole::Button)
        .label(name)
        .tooltip(icon_hint(name))
        .accessibility_state(move || selection(ring()))
        .bg(move || {
            if ring() {
                tokens::FOCUS_SURFACE.rgba()
            } else {
                tokens::SURFACE.rgba()
            }
        })
        .border(move || {
            px(if ring() {
                focus_border_width(ctx.get())
            } else {
                1.
            })
        })
        .border_color(move || {
            if ring() {
                tokens::FOCUS_RING.rgba()
            } else {
                tokens::BORDER.rgba()
            }
        })
        .hover(|s| s.bg(tokens::HOVER))
        .active(|s| s.opacity(0.76))
        .on_press(press)
        .child(dynamic(move || {
            icon(glyph, ctx.get().controls().scale.icon * 0.9, ink)
        }))
}

pub fn whisper_button(
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    button(
        ctx,
        None,
        "私信",
        ButtonVariant::Ghost,
        focused,
        || false,
        || true,
        press,
    )
}

#[derive(Default)]
pub struct Stats {
    pub following: Option<u64>,
    pub fans: Option<u64>,
    pub likes: Option<u64>,
}
impl Stats {
    pub fn summary(&self, sign: &str, format: impl Fn(u64) -> String) -> String {
        [
            (self.fans, "粉丝"),
            (self.following, "关注"),
            (self.likes, "获赞"),
        ]
        .into_iter()
        .filter_map(|(value, label)| value.map(|n| format!("{} {label}", format(n))))
        .chain((!sign.trim().is_empty()).then(|| sign.to_owned()))
        .collect::<Vec<_>>()
        .join("   ·   ")
    }
}
