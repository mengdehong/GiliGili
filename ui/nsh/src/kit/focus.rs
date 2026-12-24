//! Distinct Focus Ring vs Active Toggle chrome helpers.
//!
//! Visual contract (restrained single-signal obsidian language):
//! - **Focused** (TV remote or keyboard): crisp `2.5dp` (TV) / `2dp` (pointer) [`tokens::FOCUS_RING`]
//!   outline + gentle neutral [`tokens::FOCUS_SURFACE`] lift. Never shown in
//!   [`crate::policy::InputMode::Touch`].
//! - **Active / Toggle ON (unfocused)**: crisp [`tokens::ACCENT`] ink + whisper-soft borderless
//!   [`tokens::active_fill_rgba`] (`~13%` accent tint). **No heavy border, no redundant dot.**

use nsh_core::prelude::*;

use crate::{policy::UiContext, tokens};

/// Border width (in dp) for focus rings under the current policy.
pub const fn focus_border_width(ctx: UiContext) -> f32 {
    if ctx.is_tv() {
        tokens::focus::TV_BORDER
    } else {
        tokens::focus::POINTER_BORDER
    }
}

/// Whether a focus ring should actually be rendered for an element claiming logical focus.
/// Always returns `false` when `InputMode::Touch` is active.
pub const fn shows_focus(ctx: UiContext, focused: bool) -> bool {
    focused && ctx.shows_focus_ring()
}

pub(crate) fn reveal_focused(
    ctx: Memo<UiContext>,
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
    ctx: Memo<UiContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    radius: f32,
) -> View {
    target
        .rounded(px(radius))
        .border(move || px(focus_border_width(ctx.get())))
        .border_color(move || {
            let policy = ctx.get();
            if shows_focus(policy, focused()) {
                rgb(tokens::FOCUS_RING)
            } else {
                tokens::transparent()
            }
        })
        .bg(move || {
            let policy = ctx.get();
            if shows_focus(policy, focused()) {
                rgb(tokens::FOCUS_SURFACE)
            } else if active() && policy.family() == crate::policy::UiFamily::LargeScreen {
                rgb(tokens::SELECTION)
            } else if active() {
                tokens::active_fill_rgba()
            } else {
                tokens::transparent()
            }
        })
        .hover(|s| s.bg(rgb(tokens::HOVER)))
        .active(|s| s.opacity(0.76))
}

/// Apply focus ring + gentle neutral surface lift to media cards (video, live, social tiles).
pub fn focus_card_chrome(
    target: View,
    ctx: Memo<UiContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    radius: f32,
) -> View {
    target
        .rounded(px(radius))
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
                if ctx.get().family() == crate::policy::UiFamily::LargeScreen {
                    tokens::transparent()
                } else {
                    rgb(tokens::SURFACE)
                }
            }
        })
        .hover(|s| s.bg(rgb(tokens::RAISED)))
        .active(|s| s.opacity(0.80))
}

/// Apply only the focus ring border without altering the view's own background fill.
pub fn focus_ring_only(
    target: View,
    ctx: Memo<UiContext>,
    focused: impl Fn() -> bool + Copy + 'static,
    radius: f32,
) -> View {
    target
        .rounded(px(radius))
        .border(move || px(focus_border_width(ctx.get())))
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                rgb(tokens::FOCUS_RING)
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
    ctx: Memo<UiContext>,
    active: impl Fn() -> bool + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
) -> View {
    view()
        .w(px(52.))
        .h(px(28.))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(tokens::radius::PILL))
        .border(move || px(focus_border_width(ctx.get())))
        .border_color(move || {
            if shows_focus(ctx.get(), focused()) {
                rgb(tokens::FOCUS_RING)
            } else {
                tokens::transparent()
            }
        })
        .bg(move || {
            let policy = ctx.get();
            if shows_focus(policy, focused()) {
                rgb(tokens::FOCUS_SURFACE)
            } else if active() && policy.family() == crate::policy::UiFamily::LargeScreen {
                rgb(tokens::SELECTION)
            } else if active() {
                tokens::active_fill_rgba()
            } else {
                tokens::transparent()
            }
        })
}

/// Compatibility no-op: active controls rely on crisp `ACCENT` ink + whisper-soft
/// borderless tint instead of redundant indicator dots.
pub fn active_dot(_active: impl Fn() -> bool + Copy + 'static) -> impl IntoElement {
    view().size(px(0.)).pointer_events(PointerEvents::None)
}

/// Compatibility no-op: removes redundant bottom dot clutter from nav/HUD items
/// without shifting surrounding layout.
pub fn active_bottom_dot(_active: impl Fn() -> bool + Copy + 'static) -> impl IntoElement {
    view().size(px(0.)).pointer_events(PointerEvents::None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{DeviceKind, InputMode, Inset};

    #[test]
    fn shows_focus_never_renders_in_touch_mode() {
        let touch = UiContext::from_metrics(
            DeviceKind::Handheld,
            InputMode::Touch,
            Size {
                width: px(412.),
                height: px(915.),
            },
            Inset::ZERO,
            Some(412.),
        );
        assert!(!shows_focus(touch, true));
        assert!(!shows_focus(touch, false));
        assert_eq!(focus_border_width(touch), tokens::focus::POINTER_BORDER);

        let kb = UiContext::from_metrics(
            DeviceKind::Handheld,
            InputMode::PointerKeyboard,
            Size {
                width: px(1280.),
                height: px(800.),
            },
            Inset::ZERO,
            Some(800.),
        );
        assert!(shows_focus(kb, true));
        assert!(!shows_focus(kb, false));
        assert_eq!(focus_border_width(kb), tokens::focus::POINTER_BORDER);

        let tv = UiContext::from_metrics(
            DeviceKind::AppleTv,
            InputMode::SiriRemote,
            Size {
                width: px(1038.),
                height: px(584.),
            },
            Inset::ZERO,
            Some(584.),
        );
        assert!(shows_focus(tv, true));
        assert_eq!(focus_border_width(tv), tokens::focus::TV_BORDER);
    }
}
