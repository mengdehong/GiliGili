//! Shared interactive buttons, pills, grouped settings surfaces, dividers, headers,
//! and cover scrim atoms.

use nsh_core::prelude::*;

use crate::{
    kit::focus::{focus_border_width, focus_chrome, shows_focus},
    policy::{UiContext, UiFamily},
    style::{icon, selection},
    tokens::{self, ControlScale, TypeScale},
};

/// Adaptive icon button with single-signal active tint and distinct TV/keyboard focus ring.
pub fn icon_button(
    ctx: Memo<UiContext>,
    glyph: &'static str,
    name: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let base = view()
        .size(move || px(ControlScale::for_distance(ctx.get().distance).button))
        .flex_none()
        .flex_col()
        .items_center()
        .justify_center()
        .label(name)
        .role(AccessibilityRole::Button)
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
        .on_press(press)
        .child(dynamic(move || {
            let size = ControlScale::for_distance(ctx.get().distance).icon;
            icon(glyph, size, move || {
                let is_focused = shows_focus(ctx.get(), focused());
                rgb(if is_focused || active() {
                    tokens::ACCENT
                } else {
                    tokens::INK
                })
            })
        }));
    focus_chrome(base, ctx, focused, active, tokens::radius::MD)
}

/// Compact pill button with optional leading icon, single-line text label, and
/// borderless active tint (zero dot clutter).
pub fn pill_button(
    ctx: Memo<UiContext>,
    glyph: Option<&'static str>,
    caption: impl IntoReactive<SharedString>,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let caption = caption.into_reactive();
    let label_for_a11y = caption.clone();
    let base = view()
        .h(move || px(ControlScale::for_distance(ctx.get().distance).pill_height))
        .px(move || {
            px(if ctx.get().is_tv() {
                tokens::space::LG
            } else {
                tokens::space::MD
            })
        })
        .flex_none()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(tokens::space::SM))
        .role(AccessibilityRole::Button)
        .label(move || label_for_a11y.get())
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
        .on_press(press)
        .children(glyph.map(|source| {
            dynamic(move || {
                let icon_size = ControlScale::for_distance(ctx.get().distance).icon * 0.82;
                icon(source, icon_size, move || {
                    let is_focused = shows_focus(ctx.get(), focused());
                    rgb(if is_focused || active() {
                        tokens::ACCENT
                    } else {
                        tokens::INK
                    })
                })
            })
        }))
        .child(
            text(caption)
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                .text_color(move || {
                    let is_focused = shows_focus(ctx.get(), focused());
                    rgb(if is_focused || active() {
                        tokens::ACCENT
                    } else {
                        tokens::INK
                    })
                })
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        );
    focus_chrome(base, ctx, focused, active, tokens::radius::MD)
}

/// Tactile rounded-pill action button for Detail actions (`收藏`, `下载`, `分享`, `UP主页`).
///
/// Resting: `SURFACE` fill + whisper `hairline()` border.
/// Active: `active_fill_rgba()` fill + `ACCENT` ink.
/// Focused (TV/keyboard only): `FOCUS_SURFACE` lift + crisp `FOCUS_RING` outline.
pub fn action_pill(
    ctx: Memo<UiContext>,
    icon_svg: &'static str,
    label: impl IntoReactive<SharedString>,
    active: impl Fn() -> bool + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let caption = label.into_reactive();
    let label_for_a11y = caption.clone();
    view()
        .h(move || px(ControlScale::for_distance(ctx.get().distance).pill_height))
        .px(move || {
            px(if ctx.get().is_tv() {
                tokens::space::LG
            } else {
                tokens::space::MD
            })
        })
        .flex_none()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(tokens::space::XS + 2.))
        .rounded(move || {
            px(if ctx.get().family() == UiFamily::LargeScreen {
                tokens::radius::SM
            } else {
                tokens::radius::PILL
            })
        })
        .border(move || {
            px(if shows_focus(ctx.get(), focused()) {
                focus_border_width(ctx.get())
            } else {
                1.
            })
        })
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                rgb(tokens::FOCUS_RING)
            } else if active() {
                rgb(tokens::ACCENT).opacity(0.24)
            } else {
                tokens::hairline()
            }
        })
        .bg(move || {
            let policy = ctx.get();
            if shows_focus(policy, focused()) {
                rgb(tokens::FOCUS_SURFACE)
            } else if active() {
                tokens::active_fill_rgba()
            } else {
                rgb(tokens::SURFACE)
            }
        })
        .hover(|s| s.bg(rgb(tokens::HOVER)))
        .active(|s| s.opacity(0.76))
        .role(AccessibilityRole::Button)
        .label(move || label_for_a11y.get())
        .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
        .on_press(on_press)
        .child(dynamic(move || {
            let icon_size = ControlScale::for_distance(ctx.get().distance).icon * 0.78;
            icon(icon_svg, icon_size, move || {
                let is_focused = shows_focus(ctx.get(), focused());
                rgb(if is_focused || active() {
                    tokens::ACCENT
                } else {
                    tokens::INK
                })
            })
        }))
        .child(
            text(caption)
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                .text_color(move || {
                    let is_focused = shows_focus(ctx.get(), focused());
                    rgb(if is_focused || active() {
                        tokens::ACCENT
                    } else {
                        tokens::INK
                    })
                })
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        )
}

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
                .text_color(rgb(tokens::MUTED))
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        )
}

/// Whisper-thin horizontal hairline divider (`~9%` white).
pub fn divider() -> View {
    view().h(px(1.)).w_full().flex_none().bg(tokens::hairline())
}

/// Internal inset hairline divider placed between rows inside [`grouped_surface`].
pub fn inset_divider(inset_left: f32) -> View {
    view()
        .w_full()
        .flex_none()
        .pl(px(inset_left))
        .pr(px(tokens::space::LG))
        .child(view().h(px(1.)).w_full().bg(tokens::hairline()))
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
        .bg(rgb(tokens::SURFACE))
        .border_1()
        .border_color(tokens::hairline())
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
                rgb(tokens::ACCENT).opacity(if ctx.get().family() == UiFamily::LargeScreen {
                    0.72
                } else {
                    1.
                })
            } else if ctx.get().family() == UiFamily::LargeScreen {
                rgb(tokens::MUTED).opacity(0.35)
            } else {
                rgb(tokens::INPUT)
            }
        })
        .p(px(2.))
        .child(
            view()
                .flex_none()
                .size(move || px(height() - 4.))
                .ml(move || px(if checked() { travel() } else { 0. }))
                .rounded(px(tokens::radius::PILL))
                .bg(rgb(tokens::INK)),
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

fn control_row(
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
                rgb(tokens::FOCUS_RING)
            } else {
                tokens::transparent()
            }
        })
        .bg(move || {
            if shows_focus(ctx.get(), focused()) {
                rgb(tokens::FOCUS_SURFACE)
            } else {
                tokens::transparent()
            }
        })
        .hover(|s| s.bg(rgb(tokens::HOVER).opacity(0.6)))
        .active(|s| s.bg(rgb(tokens::PRESSED).opacity(0.6)))
        .label(move || label_a11y.get())
        .children(leading_icon.map(|source| {
            dynamic(move || {
                let icon_size = ControlScale::for_distance(ctx.get().distance).icon * 0.85;
                icon(source, icon_size, move || {
                    rgb(if shows_focus(ctx.get(), focused()) {
                        tokens::ACCENT
                    } else {
                        tokens::MUTED
                    })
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
                        .text_color(rgb(tokens::INK))
                        .number_of_lines(1),
                )
                .children(subtitle.map(|sub| {
                    text(sub)
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                        .text_color(rgb(tokens::MUTED))
                        .number_of_lines(4)
                })),
        )
        .child(view().flex_none().flex_row().items_center().child(trailing))
}
