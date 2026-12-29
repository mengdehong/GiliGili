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
    reveal_focused_inner((move || shows_focus(ctx.get(), focused())).into_reactive())
}

fn reveal_focused_inner(visible: Reactive<bool>) -> ElementRef {
    let target = element_ref();
    effect(move || {
        if visible.get() {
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
    focus_chrome_inner(
        focus_ring_only(target, ctx, focused, radius),
        (move || {
            let policy = ctx.get();
            focus_fill(policy.controls(), shows_focus(policy, focused()), active)
        })
        .into_reactive(),
    )
}

pub(crate) fn focus_fill(
    style: tokens::ControlStyle,
    ring: bool,
    active: impl Fn() -> bool,
) -> Rgba {
    if ring {
        tokens::FOCUS_SURFACE.rgba()
    } else if active() && style.layout != ControlLayout::Phone {
        tokens::SELECTION.rgba()
    } else if active() {
        tokens::active_fill_rgba()
    } else {
        tokens::transparent()
    }
}

pub(crate) fn chrome(
    base: View,
    radius: Reactive<f32>,
    width: Reactive<AbsoluteLength>,
    ring: impl Fn() -> bool + 'static,
    fill: impl Fn() -> Rgba + 'static,
) -> View {
    let color = move || ring_color(ring());
    let base = focus_ring_inner(base, radius, width, color.into_reactive());
    focus_chrome_inner(base, fill.into_reactive())
}

pub(crate) fn feedback(view: View) -> View {
    view.transition_colors()
        .duration(tokens::motion::FEEDBACK_MS)
        .ease_out()
}

fn focus_chrome_inner(target: View, background: Reactive<AdaptiveColor>) -> View {
    target
        .bg(background)
        .hover(|s| s.bg(tokens::HOVER))
        .active(|s| s.bg(tokens::PRESSED))
        .map(feedback)
}

pub fn compact_target(
    target: View,
    content: View,
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
) -> View {
    target
        .group()
        .items_center()
        .justify_center()
        .px(px(2.))
        .active(|s| s.bg(tokens::PRESSED))
        .map(feedback)
        .child(
            content
                .max_w_full()
                .items_center()
                .justify_center()
                .pointer_events(PointerEvents::None)
                .rounded(px(tokens::radius::SM))
                .bg(move || {
                    if shows_focus(ctx.get(), focused()) {
                        tokens::FOCUS_SURFACE.rgba()
                    } else {
                        tokens::transparent()
                    }
                })
                .group_hover(|s| s.bg(tokens::HOVER).opacity(0.85)),
        )
}

pub fn tab_indicator() -> View {
    view()
        .absolute()
        .bottom_0()
        .w(px(28.))
        .h(px(2.))
        .rounded(px(1.))
        .bg(tokens::ACCENT)
        .pointer_events(PointerEvents::None)
}

/// Apply focus ring + gentle neutral surface lift to media cards (video, live, social tiles).
pub fn focus_card_chrome(
    target: View,
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    radius: impl IntoReactive<f32>,
) -> View {
    focus_card_chrome_inner(
        focus_ring_only(target, ctx, focused, radius),
        (move || {
            if shows_focus(ctx.get(), focused()) {
                tokens::FOCUS_SURFACE.rgba()
            } else if ctx.get().controls().layout == ControlLayout::Phone {
                tokens::SURFACE.rgba()
            } else {
                tokens::transparent()
            }
        })
        .into_reactive(),
    )
}

fn focus_card_chrome_inner(target: View, background: Reactive<AdaptiveColor>) -> View {
    target
        .bg(background)
        .hover(|s| s.bg(tokens::RAISED))
        .map(card_feedback)
}

pub(crate) fn card_feedback(target: View) -> View {
    target
        .active(|s| s.opacity(0.9))
        .transition_opacity()
        .duration(tokens::motion::FEEDBACK_MS)
        .ease_out()
}

/// Apply only the focus ring border without altering the view's own background fill.
pub fn focus_ring_only(
    target: View,
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    radius: impl IntoReactive<f32>,
) -> View {
    let color = move || ring_color(shows_focus(ctx.get(), focused()));
    focus_ring_inner(
        target,
        radius.into_reactive(),
        (move || px(focus_border_width(ctx.get()))).into_reactive(),
        color.into_reactive(),
    )
}

fn ring_color(visible: bool) -> Rgba {
    if visible {
        tokens::FOCUS_RING.rgba()
    } else {
        tokens::transparent()
    }
}

fn focus_ring_inner(
    target: View,
    radius: Reactive<f32>,
    width: Reactive<AbsoluteLength>,
    color: Reactive<AdaptiveColor>,
) -> View {
    target
        .rounded(move || px(radius.get()))
        .border(width)
        .border_color(color)
}

pub fn navigation_button(
    base: View,
    ctx: Memo<impl ControlContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
) -> View {
    navigation_button_inner(
        focus_ring_only(base, ctx, focused, move || ctx.get().controls().radii.small),
        (move || {
            if selected() {
                tokens::SELECTION.rgba()
            } else if shows_focus(ctx.get(), focused()) {
                tokens::FOCUS_SURFACE.rgba()
            } else {
                tokens::transparent()
            }
        })
        .into_reactive(),
        (move || {
            if selected() {
                tokens::SELECTION.rgba()
            } else {
                tokens::HOVER.rgba()
            }
        })
        .into_reactive(),
    )
}

fn navigation_button_inner(
    target: View,
    background: Reactive<AdaptiveColor>,
    hover: Reactive<AdaptiveColor>,
) -> View {
    target
        .bg(background)
        .hover(|s| s.bg(hover))
        .active(|s| s.bg(tokens::PRESSED))
        .map(feedback)
}
