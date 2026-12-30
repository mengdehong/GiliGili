use crate::{
    controls::{ButtonVariant, button, loading_spinner},
    icons::{LIST, LOCK, PROFILE, REFRESH, icon},
    tokens::{self, ControlContext},
};
use nsh_core::prelude::*;

pub fn toast(ctx: Memo<impl ControlContext>, message: impl IntoReactive<SharedString>) -> View {
    view()
        .pointer_events(PointerEvents::None)
        .max_w(relative(0.9))
        .px(px(tokens::space::MD))
        .py(px(tokens::space::SM))
        .rounded(px(tokens::radius::MD))
        .bg(tokens::RAISED)
        .border(tokens::hairline_width)
        .border_color(tokens::hairline)
        .child(
            text(message)
                .text_size(move || px(ctx.get().controls().typography.label))
                .text_color(tokens::INK)
                .number_of_lines(2),
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    Loading,
    Empty,
    Restricted,
    Error,
    SignIn,
}

impl Notice {
    pub fn spinner(label: impl IntoReactive<SharedString>) -> View {
        view()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_center()
            .p(px(16.))
            .label(label)
            .child(loading_spinner(22., || tokens::MUTED.rgba()))
    }

    pub fn inline(
        self,
        ctx: Memo<impl ControlContext>,
        title: impl IntoReactive<SharedString>,
    ) -> View {
        let color = if self == Self::Error {
            tokens::status::DANGER
        } else {
            tokens::MUTED
        };
        if self == Self::Loading {
            return view()
                .p(px(12.))
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(loading_spinner(13., move || color.rgba()))
                .child(
                    text(title)
                        .text_color(color)
                        .text_size(move || px(ctx.get().controls().typography.label)),
                );
        }
        view().p(px(12.)).child(
            text(title)
                .text_color(color)
                .text_size(move || px(ctx.get().controls().typography.label)),
        )
    }

    pub fn panel(
        self,
        ctx: Memo<impl ControlContext>,
        title: impl IntoReactive<SharedString>,
        detail: Option<String>,
    ) -> View {
        if self == Self::Loading {
            return notice_panel_inner(
                true,
                move || loading_spinner(22., || tokens::MUTED.rgba()),
                title,
                detail,
                move || {
                    let scale = ctx.get().controls().typography;
                    [scale.body, scale.label]
                },
            );
        }
        let (glyph, color) = match self {
            Self::Loading => unreachable!(),
            Self::Empty => (LIST, tokens::MUTED),
            Self::Restricted => (LOCK, tokens::MUTED),
            Self::Error => (REFRESH, tokens::status::DANGER),
            Self::SignIn => (PROFILE, tokens::ACCENT),
        };
        notice_panel(
            move || icon(glyph, 24., move || color.rgba()),
            title,
            detail,
            move || {
                let scale = ctx.get().controls().typography;
                [scale.body, scale.label]
            },
        )
    }

    pub fn action_variant(self) -> ButtonVariant {
        match self {
            Self::SignIn => ButtonVariant::Primary,
            Self::Loading | Self::Empty | Self::Restricted | Self::Error => ButtonVariant::Outlined,
        }
    }

    pub fn action(
        self,
        ctx: Memo<impl ControlContext>,
        title: impl IntoReactive<SharedString>,
        caption: impl IntoReactive<SharedString>,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        self.panel(ctx, title, None).child(button(
            ctx,
            None,
            caption,
            self.action_variant(),
            focused,
            || false,
            || true,
            press,
        ))
    }
}

pub(crate) fn notice_panel<I: IntoElement>(
    icon: impl Fn() -> I + 'static,
    title: impl IntoReactive<SharedString>,
    detail: Option<String>,
    sizes: impl Fn() -> [f32; 2] + Copy + 'static,
) -> View {
    notice_panel_inner(false, icon, title, detail, sizes)
}

fn notice_panel_inner<I: IntoElement>(
    always_show_icon: bool,
    icon: impl Fn() -> I + 'static,
    title: impl IntoReactive<SharedString>,
    detail: Option<String>,
    sizes: impl Fn() -> [f32; 2] + Copy + 'static,
) -> View {
    let roomy = signal(always_show_icon);
    view()
        .min_w_0()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .child(when(move || always_show_icon || roomy.get(), icon))
        .child(
            text(title)
                .text_center()
                .w_full()
                .max_w(px(tokens::space::SETTINGS_MAX_WIDTH))
                .text_size(move || px(sizes()[0]))
                .number_of_lines(3)
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens::INK),
        )
        .child(detail.map(|message| {
            text(message)
                .text_center()
                .w_full()
                .text_size(move || px(sizes()[1]))
                .max_w(px(400.))
                .text_color(tokens::MUTED)
        }))
        .flex_1()
        .on_layout(move |bounds: &Bounds<Points>| {
            if !always_show_icon {
                roomy.set(bounds.size.height.0 >= 128.);
            }
        })
        .px(px(16.))
}

pub fn pull_refresh_height() -> f32 {
    if try_os() == Some(nsh_core::platform::Os::Android) {
        30.
    } else {
        44.
    }
}

const PULL_REFRESH_WIDTH: f32 = 144.;
const PULL_REFRESH_CURVE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 144 44" preserveAspectRatio="none" fill="none"><path d="M3 0C21 0 24 43 48 43H96C120 43 123 0 141 0" stroke="currentColor" stroke-width="1" stroke-linecap="round"/></svg>"#;

pub fn pull_refresh_indicator(pull: AnimatedValue, refreshing: impl IntoReactive<bool>) -> View {
    let refreshing = refreshing.into_reactive();
    let is_refreshing = computed(move || refreshing.get());
    let turn = animated_value(0.0);
    let spin = Animation::timing(&turn, 360.0, Timing::new(800.0, Easing::Linear)).looped(None);
    let running = spin.clone();
    effect(move || {
        if is_refreshing.get() && !reduce_motion() {
            turn.set(0.0);
            let _ = running.start();
        } else {
            running.stop();
        }
    });
    cleanup(move || spin.stop());

    let h = pull_refresh_height();
    let fade = pull.interpolate(&[0.0, h * 0.25, h * 0.5, h], &[0.0, 0.5, 0.71, 1.0]);
    let curve_scale = pull.interpolate(&[0.0, h], &[0.0, 1.0]);
    let icon_y = pull.interpolate(&[0.0, h], &[-h * 0.5, 0.0]);
    let pull_rotate = pull.interpolate(&[0.0, h], &[0.0, 360.0]);
    let muted_alpha = pull.interpolate(&[0.0, h - 2.0, h], &[1.0, 1.0, 0.0]);
    let armed_alpha = pull.interpolate(&[0.0, h - 2.0, h], &[0.0, 0.0, 1.0]);

    let curve_layer = |tint: tokens::Tone| {
        svg(nsh_core::element::ImageSrc::svg_markup(PULL_REFRESH_CURVE))
            .w(px(PULL_REFRESH_WIDTH))
            .h(px(h))
            .text_color(move || tint.rgba().opacity(0.68))
    };

    view()
        .test_id("pull-refresh-indicator")
        .pointer_events(PointerEvents::None)
        .accessibility_elements_hidden(true)
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(h))
        .overflow_hidden()
        .items_center()
        .justify_center()
        .bind_opacity(&fade)
        .child(
            view()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(h))
                .items_center()
                .origin_top()
                .bind_transform(nsh_core::TransformKind::ScaleY, &curve_scale)
                .child(
                    view()
                        .absolute()
                        .top_0()
                        .opacity(move || if is_refreshing.get() { 0.0_f32 } else { 1.0 })
                        .child(
                            view()
                                .bind_opacity(&muted_alpha)
                                .child(curve_layer(tokens::MUTED)),
                        ),
                )
                .child(
                    view()
                        .absolute()
                        .top_0()
                        .opacity(move || if is_refreshing.get() { 0.0_f32 } else { 1.0 })
                        .child(
                            view()
                                .bind_opacity(&armed_alpha)
                                .child(curve_layer(tokens::ACCENT)),
                        ),
                )
                .child(
                    view()
                        .absolute()
                        .top_0()
                        .opacity(move || if is_refreshing.get() { 1.0_f32 } else { 0.0 })
                        .child(curve_layer(tokens::ACCENT)),
                ),
        )
        .child(
            view()
                .size(px(17.))
                .items_center()
                .justify_center()
                .bind_translate_y(&icon_y)
                .child(
                    view()
                        .absolute()
                        .opacity(move || if is_refreshing.get() { 0.0_f32 } else { 1.0 })
                        .when(!reduce_motion(), |v| v.bind_rotate(&pull_rotate))
                        .child(view().absolute().bind_opacity(&muted_alpha).child(icon(
                            REFRESH,
                            17.,
                            || tokens::MUTED.rgba(),
                        )))
                        .child(
                            view()
                                .bind_opacity(&armed_alpha)
                                .child(icon(REFRESH, 17., || tokens::ACCENT.rgba())),
                        ),
                )
                .child(
                    view()
                        .absolute()
                        .opacity(move || if is_refreshing.get() { 1.0_f32 } else { 0.0 })
                        .bind_rotate(&turn)
                        .child(icon(REFRESH, 17., || tokens::ACCENT.rgba())),
                ),
        )
}
