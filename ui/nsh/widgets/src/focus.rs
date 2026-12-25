use crate::tokens::{self, ControlContext, ControlLayout};
use nsh_core::prelude::*;

pub fn focus_border_width(ctx: impl ControlContext) -> f32 {
    ctx.controls().scale.focus_border
}

pub fn shows_focus(ctx: impl ControlContext, focused: bool) -> bool {
    focused && ctx.controls().focus_visible
}

pub fn reveal_focused(
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + 'static,
) -> ElementRef {
    let target = element_ref();
    effect(move || {
        if shows_focus(ctx.get(), focused()) {
            target.reveal(
                RevealOptions::default()
                    .vertical(ScrollAlignment::Nearest)
                    .animated(false),
            );
        }
    });
    target
}

/// Apply distinct Focus Ring vs borderless Active Toggle chrome to an interactive button,
/// chip, or row.
pub fn focus_chrome(
    target: View,
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    radius: impl IntoReactive<f32>,
) -> View {
    focus_ring_only(target, ctx, focused, radius)
        .bg(move || {
            let policy = ctx.get();
            if shows_focus(policy, focused()) {
                tokens::FOCUS_SURFACE.rgba()
            } else if active() && policy.controls().layout != ControlLayout::Phone {
                tokens::SELECTION.rgba()
            } else if active() {
                tokens::active_fill_rgba()
            } else {
                tokens::transparent()
            }
        })
        .hover(|s| s.bg(tokens::HOVER))
        .active(|s| s.opacity(0.76))
}

/// Apply focus ring + gentle neutral surface lift to media cards (video, live, social tiles).
pub fn focus_card_chrome(
    target: View,
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    radius: impl IntoReactive<f32>,
) -> View {
    focus_ring_only(target, ctx, focused, radius)
        .bg(move || {
            if shows_focus(ctx.get(), focused()) {
                tokens::FOCUS_SURFACE.rgba()
            } else if ctx.get().controls().layout == ControlLayout::Phone {
                tokens::SURFACE.rgba()
            } else {
                tokens::transparent()
            }
        })
        .hover(|s| s.bg(tokens::RAISED))
        .active(|s| s.opacity(0.80))
}

/// Apply only the focus ring border without altering the view's own background fill.
pub fn focus_ring_only(
    target: View,
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    radius: impl IntoReactive<f32>,
) -> View {
    let radius = radius.into_reactive();
    target
        .rounded(move || px(radius.get()))
        .border(move || px(focus_border_width(ctx.get())))
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                tokens::FOCUS_RING.rgba()
            } else {
                tokens::transparent()
            }
        })
}

/// Compact Material 3 / PiliPlus `52×28dp` pill capsule wrapping a bottom-nav icon ONLY.
///
/// Renders [`tokens::active_fill_rgba`] when `active`, and [`tokens::FOCUS_RING`] +
/// [`tokens::FOCUS_SURFACE`] only when [`shows_focus`] is true (never stuck on touch).
pub fn nav_icon_pill(
    ctx: Memo<impl ControlContext>,
    active: impl Fn() -> bool + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
) -> View {
    let pill = view()
        .w(px(52.))
        .h(px(28.))
        .flex_none()
        .items_center()
        .justify_center();
    focus_chrome(pill, ctx, focused, active, tokens::radius::PILL)
}

pub fn navigation_button(
    base: View,
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
) -> View {
    focus_ring_only(base, ctx, focused, move || ctx.get().controls().radii.small)
        .bg(move || {
            if selected() {
                tokens::SELECTION.rgba()
            } else if shows_focus(ctx.get(), focused()) {
                tokens::FOCUS_SURFACE.rgba()
            } else {
                tokens::transparent()
            }
        })
        .hover(|s| {
            s.bg(move || {
                if selected() {
                    tokens::SELECTION.rgba()
                } else {
                    tokens::HOVER.rgba()
                }
            })
        })
        .active(|s| s.bg(tokens::PRESSED))
}
