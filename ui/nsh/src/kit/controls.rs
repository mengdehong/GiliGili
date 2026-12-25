//! Shared interactive buttons, pills, grouped settings surfaces, dividers, headers,
//! and cover scrim atoms.

use nsh_core::prelude::*;

use crate::{
    kit::focus::{focus_border_width, focus_chrome, shows_focus},
    policy::{UiContext, UiFamily},
    style::{icon, selection},
    tokens::{self, ControlScale, TypeScale},
};

mod button;
pub use button::{ButtonVariant, action_pill, button, icon_button, pill_button, sized_icon_button};
pub(crate) use button::{
    check_button, checks_fit, icon_button_base, icon_hint, render_icon_button,
};

/// Subtle bottom linear gradient scrim overlaid on video/live covers so duration
/// badges remain legible over bright thumbnails.
pub fn cover_scrim(height: f32) -> View {
    view()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(height))
        .bg_linear_to_t()
        .gradient_from(rgb(tokens::player::SCRIM).opacity(tokens::player::COVER_SCRIM_ALPHA))
        .gradient_to(tokens::transparent())
        .pointer_events(PointerEvents::None)
}

/// Consistent section header label for Settings, Sheets, and Detail panels.
pub fn section_header(title: impl IntoReactive<SharedString>, ctx: Memo<UiContext>) -> View {
    view()
        .px(px(tokens::space::LG))
        .pt(px(tokens::space::LG))
        .pb(px(tokens::space::SM))
        .child(
            text(title)
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                .text_color(tokens::MUTED)
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        )
}

/// Whisper-thin horizontal hairline divider (`~9%` white).
pub fn divider() -> View {
    view().h(px(1.)).w_full().flex_none().bg(tokens::hairline)
}

/// Internal inset hairline divider placed between rows inside [`grouped_surface`].
pub fn inset_divider(inset_left: f32) -> View {
    view()
        .w_full()
        .flex_none()
        .pl(px(inset_left))
        .pr(px(tokens::space::LG))
        .child(view().h(px(1.)).w_full().bg(tokens::hairline))
}

/// Single rounded obsidian card grouping related Settings or menu rows with one outer
/// whisper hairline and a comfortable `720dp` max reading width (eliminating individual boxes).
pub fn grouped_surface(ctx: Memo<UiContext>, content: impl IntoElement + 'static) -> View {
    view()
        .w_full()
        .max_w(px(tokens::space::SETTINGS_MAX_WIDTH))
        .flex_col()
        .rounded(move || {
            px(if ctx.get().family() == UiFamily::LargeScreen {
                tokens::radius::SM
            } else {
                tokens::radius::MD
            })
        })
        .bg(tokens::SURFACE)
        .border_1()
        .border_color(tokens::hairline)
        .overflow_hidden()
        .child(content)
}

/// Borderless row placed inside [`grouped_surface`], separated by an optional inset `1px`
/// hairline and highlighted with a calm neutral surface lift + focus ring only on TV/keyboard.
#[allow(clippy::too_many_arguments)]
pub fn grouped_row(
    ctx: Memo<UiContext>,
    leading_icon: Option<&'static str>,
    title: impl IntoReactive<SharedString>,
    subtitle: Option<SharedString>,
    trailing: impl IntoElement + 'static,
    show_divider: bool,
    divider_inset: f32,
    focused: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let row = control_row(ctx, leading_icon, title, subtitle, trailing, focused)
        .role(AccessibilityRole::Button)
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
        .on_press(on_press);
    row.children(show_divider.then(|| inset_divider(divider_inset).absolute().left_0().bottom_0()))
}

pub fn switch_state(checked: bool, focused: bool, enabled: bool) -> AccessibilityState {
    AccessibilityState {
        checked: Some(if checked {
            nsh_core::Checked::True
        } else {
            nsh_core::Checked::False
        }),
        selected: focused,
        disabled: !enabled,
        ..Default::default()
    }
}

pub fn switch_indicator(ctx: Memo<UiContext>, checked: impl Fn() -> bool + Copy + 'static) -> View {
    let height = move || match ctx.get().family() {
        UiFamily::Phone => 20.,
        UiFamily::LargeScreen if ctx.get().is_tv() => 22.,
        UiFamily::LargeScreen => 16.,
    };
    let travel = move || height() * 0.8;
    view()
        .flex_none()
        .w(move || px(height() + travel()))
        .h(move || px(height()))
        .rounded(px(tokens::radius::PILL))
        .bg(move || {
            if checked() {
                tokens::ACCENT.rgba()
            } else if ctx.get().family() == UiFamily::LargeScreen {
                tokens::MUTED.rgba().opacity(0.35)
            } else {
                tokens::INPUT.rgba()
            }
        })
        .p(px(2.))
        .child(
            view()
                .flex_none()
                .size(move || px(height() - 4.))
                .ml(move || px(if checked() { travel() } else { 0. }))
                .rounded(px(tokens::radius::PILL))
                .bg(move || {
                    if checked() {
                        tokens::ON_ACCENT.rgba()
                    } else {
                        tokens::INK.rgba()
                    }
                }),
        )
}

#[allow(clippy::too_many_arguments)]
pub fn switch_row(
    ctx: Memo<UiContext>,
    leading_icon: Option<&'static str>,
    title: impl IntoReactive<SharedString>,
    subtitle: Option<SharedString>,
    focused: impl Fn() -> bool + Copy + 'static,
    checked: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    control_row(
        ctx,
        leading_icon,
        title,
        subtitle,
        switch_indicator(ctx, checked),
        focused,
    )
    .role(AccessibilityRole::Switch)
    .disabled(move || !enabled())
    .opacity(move || if enabled() { 1. } else { 0.45_f32 })
    .accessibility_state(move || {
        switch_state(checked(), shows_focus(ctx.get(), focused()), enabled())
    })
    .on_press(on_press)
}

pub(crate) fn control_row(
    ctx: Memo<UiContext>,
    leading_icon: Option<&'static str>,
    title: impl IntoReactive<SharedString>,
    subtitle: Option<SharedString>,
    trailing: impl IntoElement + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
) -> View {
    let title = title.into_reactive();
    let label_a11y = title.clone();
    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::MD))
        .min_h(move || {
            px(if ctx.get().is_tv() {
                56.
            } else if ctx.get().is_tablet() {
                44.
            } else {
                48.
            })
        })
        .px(px(tokens::space::LG - 4.))
        .py(px(6.))
        .rounded(px(tokens::radius::MD))
        .border(move || px(focus_border_width(ctx.get())))
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                tokens::FOCUS_RING.rgba()
            } else {
                tokens::transparent()
            }
        })
        .bg(move || {
            if shows_focus(ctx.get(), focused()) {
                tokens::FOCUS_SURFACE.rgba()
            } else {
                tokens::transparent()
            }
        })
        .hover(|s| s.bg(move || tokens::HOVER.rgba().opacity(0.6)))
        .active(|s| s.bg(move || tokens::PRESSED.rgba().opacity(0.6)))
        .label(move || label_a11y.get())
        .children(leading_icon.map(|source| {
            dynamic(move || {
                let icon_size = ControlScale::for_distance(ctx.get().distance).icon * 0.85;
                icon(source, icon_size, move || {
                    (if shows_focus(ctx.get(), focused()) {
                        tokens::ACCENT
                    } else {
                        tokens::MUTED
                    })
                    .rgba()
                })
            })
        }))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .flex_col()
                .gap(px(2.))
                .child(
                    text(title)
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                        .text_color(tokens::INK)
                        .number_of_lines(1),
                )
                .children(subtitle.map(|sub| {
                    text(sub)
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                        .text_color(tokens::MUTED)
                        .number_of_lines(4)
                })),
        )
        .child(view().flex_none().flex_row().items_center().child(trailing))
}

pub(crate) fn segments_fit(ctx: UiContext, labels: &[String], available: f32) -> bool {
    if !(2..=4).contains(&labels.len()) {
        return false;
    }
    let size = TypeScale::for_distance(ctx.distance).label * font_scale();
    let font = format!("500 {size}px sans-serif");
    let width = labels.iter().fold(4., |total, label| {
        total + (measure_text(&font, label).0.ceil() + 2. * tokens::space::MD + 4.).max(48.)
    });
    width <= available
}

pub(crate) fn segmented(
    ctx: Memo<UiContext>,
    id: &'static str,
    labels: Vec<String>,
    selected: Memo<usize>,
    enabled: impl Fn() -> bool + Copy + 'static,
    choose: impl Fn(usize) + Copy + 'static,
) -> View {
    view()
        .flex_none()
        .flex_row()
        .bg(tokens::POPOVER)
        .rounded(px(tokens::radius::MD))
        .border_1()
        .border_color(tokens::hairline_strong)
        .p(px(1.))
        .children(labels.into_iter().enumerate().map(move |(index, label)| {
            button(
                ctx,
                None,
                label,
                ButtonVariant::Subtle,
                || false,
                move || selected.get() == index,
                enabled,
                move || choose(index),
            )
            .min_w(px(48.))
            .bg(move || {
                if selected.get() == index {
                    tokens::INK.rgba().opacity(0.08)
                } else {
                    tokens::transparent()
                }
            })
            .min_h(px(32.))
            .rounded(px(tokens::radius::SM))
            .test_id(&format!("{id}-option-{index}"))
        }))
}

pub fn value_indicator(
    ctx: Memo<UiContext>,
    value: impl IntoReactive<SharedString>,
    selector: bool,
) -> View {
    let selector = selector && ctx.get_untracked().family() == UiFamily::LargeScreen;
    view()
        .when(selector, |v| {
            v.min_h(move || {
                px(if ctx.get().is_tv() {
                    36.
                } else {
                    ui_model::design::TAB_HEIGHT
                })
            })
            .min_w(move || {
                px(
                    (ctx.get().content_width() * 0.32).min(if ctx.get().is_tv() {
                        176.
                    } else {
                        154.
                    }),
                )
            })
            .justify_between()
            .px(px(7.))
            .rounded(px(tokens::radius::SM))
            .border_1()
            .border_color(tokens::hairline_strong)
            .bg(tokens::POPOVER)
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
