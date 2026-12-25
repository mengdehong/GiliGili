//! Adaptive overlay container: opaque elevated Bottom Sheet on Portrait Phone / Medium Tablet,
//! high-opacity obsidian Right Drawer on TV, Expanded Tablet, and Landscape Phone.

mod popover;
use nsh_core::prelude::*;
pub(crate) use popover::step_slider;
pub use popover::{Popover, percent_slider};

use crate::{
    kit::focus::{focus_chrome, shows_focus},
    policy::{UiContext, UiFamily},
    style::{BACK, CHEVRON_RIGHT, CLOSE, DONE, icon, selection},
    tokens::{self, ControlScale, TypeScale},
};

/// Presentation style chosen automatically from [`UiContext`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetPresentation {
    BottomSheet,
    RightDrawer,
}

impl SheetPresentation {
    pub const fn from_context(ctx: UiContext) -> Self {
        if ctx.prefers_bottom_sheet() {
            Self::BottomSheet
        } else {
            Self::RightDrawer
        }
    }
}

/// Visual and semantic configuration for [`adaptive_sheet`].
#[derive(Clone, Debug)]
pub struct SheetConfig {
    pub test_id: &'static str,
    pub title: SharedString,
    pub subtitle: Option<SharedString>,
    /// Use high-opacity obsidian player drawer (`tokens::POPOVER @ TV_DRAWER_ALPHA`) on
    /// Right Drawers. Bottom Sheets always remain opaque (`SHEET_OPAQUE_ALPHA`) so background
    /// media never muddies foreground text.
    pub translucent: bool,
    /// Show a back chevron instead of a close `×` icon (e.g. when inside a sub-panel).
    pub show_back: bool,
    /// Omit the default title header row when the body renders its own top bar (e.g. tabs).
    pub hide_header: bool,
    pub alongside_video: bool,
}

impl SheetConfig {
    pub fn new(test_id: &'static str, title: impl Into<SharedString>) -> Self {
        Self {
            test_id,
            title: title.into(),
            subtitle: None,
            translucent: false,
            show_back: false,
            hide_header: false,
            alongside_video: false,
        }
    }

    pub fn translucent(mut self) -> Self {
        self.translucent = true;
        self
    }

    pub fn with_back(mut self) -> Self {
        self.show_back = true;
        self
    }

    pub fn without_header(mut self) -> Self {
        self.hide_header = true;
        self
    }

    pub fn with_subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }
}

/// Render an adaptive sheet with scrim backdrop, tap-outside dismiss, and safe/overscan insets.
///
/// - **BottomSheet** (Phone / Medium Tablet): opaque `POPOVER` (`0.98`) + drag handle pill +
///   whisper top hairline + dimmed `0.62` backdrop.
/// - **RightDrawer** (TV / Landscape): high-opacity obsidian (`0.95` when translucent, `CHROME`
///   when opaque) + whisper left hairline; omits the mouse `×` close button on TV.
///
/// Pair with [`sheet_key`] in the page's key handler to enforce consistent focus trapping and
/// back-dismiss semantics while the sheet is visible.
pub fn adaptive_sheet(
    ctx: Memo<UiContext>,
    config: SheetConfig,
    on_dismiss: impl Fn() + Copy + 'static,
    body: impl IntoElement + 'static,
) -> View {
    let reserved = move || {
        if config.alongside_video {
            ctx.get().playback_panel_insets()
        } else {
            crate::policy::Inset::ZERO
        }
    };
    let translucent = config.translucent;
    let show_back = config.show_back;
    let hide_header = config.hide_header;
    let glyph = if show_back { BACK } else { CLOSE };
    let dismiss_label = if show_back { "返回" } else { "关闭" };
    let title = config.title;
    let subtitle = config.subtitle;

    let presentation = move || {
        if reserved().bottom > 0. {
            SheetPresentation::BottomSheet
        } else {
            SheetPresentation::from_context(ctx.get())
        }
    };
    let panel_bg = move || match presentation() {
        SheetPresentation::BottomSheet => tokens::POPOVER
            .rgba()
            .opacity(tokens::player::SHEET_OPAQUE_ALPHA),
        SheetPresentation::RightDrawer => {
            if translucent {
                tokens::POPOVER
                    .rgba()
                    .opacity(tokens::player::TV_DRAWER_ALPHA)
            } else {
                tokens::CHROME.rgba()
            }
        }
    };

    let header = view()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::SM))
        .min_h(move || px(if ctx.get().is_tv() { 60. } else { 52. }))
        .px(px(tokens::space::MD))
        .border_b(move || px(1. / pixel_ratio().max(1.)))
        .border_b_color(tokens::hairline)
        // Omit the mouse `×` close button on TV top-level drawers (TV closes via Back/Menu).
        .child(when(
            move || show_back || !ctx.get().is_tv(),
            move || {
                view()
                    .size(move || px(ControlScale::for_distance(ctx.get().distance).button))
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded(px(tokens::radius::MD))
                    .role(AccessibilityRole::Button)
                    .label(dismiss_label)
                    .hover(|s| s.bg(tokens::HOVER))
                    .active(|s| s.opacity(0.75))
                    .on_press(on_dismiss)
                    .child(dynamic(move || {
                        let size = ControlScale::for_distance(ctx.get().distance).icon;
                        icon(glyph, size, || tokens::INK.rgba())
                    }))
            },
        ))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .pl(move || {
                    px(if !show_back && ctx.get().is_tv() {
                        tokens::space::XS
                    } else {
                        0.
                    })
                })
                .flex_col()
                .gap(px(2.))
                .child(
                    text(title)
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).section))
                        .text_color(tokens::INK)
                        .font_weight(FontWeight::SEMIBOLD)
                        .number_of_lines(1),
                )
                .children(subtitle.map(|sub| {
                    text(sub)
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                        .text_color(tokens::MUTED)
                        .number_of_lines(1)
                })),
        );

    let panel = view()
        .flex_col()
        .bg(panel_bg)
        .overflow_hidden()
        .border_l(move || {
            px(match presentation() {
                SheetPresentation::RightDrawer => 1. / pixel_ratio().max(1.),
                SheetPresentation::BottomSheet => 0.,
            })
        })
        .border_l_color(tokens::hairline)
        .border_t(move || {
            px(match presentation() {
                SheetPresentation::BottomSheet => 1. / pixel_ratio().max(1.),
                SheetPresentation::RightDrawer => 0.,
            })
        })
        .border_t_color(tokens::hairline)
        .w(move || {
            let policy = ctx.get();
            match presentation() {
                SheetPresentation::BottomSheet => px(policy.viewport.width.0),
                SheetPresentation::RightDrawer => {
                    if reserved().right > 0. {
                        return px(reserved().right);
                    }
                    let pad = policy.overscan_padding();
                    let max_w = (policy.viewport.width.0 - pad.left).max(240.);
                    let width = policy.sheet_drawer_width();
                    let width = if translucent && !policy.is_tv() {
                        width.min(320.)
                    } else {
                        width
                    };
                    px((width + pad.right).min(max_w))
                }
            }
        })
        .h(move || {
            let policy = ctx.get();
            match presentation() {
                SheetPresentation::BottomSheet => {
                    if reserved().bottom > 0. {
                        return px(reserved().bottom);
                    }
                    px((policy.viewport.height.0 * policy.sheet_max_height_ratio()).max(200.))
                }
                SheetPresentation::RightDrawer => px(policy.viewport.height.0),
            }
        })
        .rounded_t(move || {
            px(match presentation() {
                SheetPresentation::BottomSheet => tokens::radius::SHEET,
                SheetPresentation::RightDrawer => 0.,
            })
        })
        .rounded_l(move || {
            px(match presentation() {
                SheetPresentation::BottomSheet => 0.,
                SheetPresentation::RightDrawer => 0.,
            })
        })
        .pt(move || {
            let policy = ctx.get();
            match presentation() {
                SheetPresentation::BottomSheet => px(tokens::space::SM),
                SheetPresentation::RightDrawer => px(policy.overscan_padding().top),
            }
        })
        .pb(move || {
            let policy = ctx.get();
            px(policy.overscan_padding().bottom)
        })
        .pr(move || {
            let policy = ctx.get();
            match presentation() {
                SheetPresentation::BottomSheet => px(policy.safe_area.right),
                SheetPresentation::RightDrawer => px(policy.overscan_padding().right),
            }
        })
        .pl(move || {
            let policy = ctx.get();
            match presentation() {
                SheetPresentation::BottomSheet => px(policy.safe_area.left),
                SheetPresentation::RightDrawer => px(0.),
            }
        })
        // Top drag handle pill on BottomSheet presentation.
        .child(when(
            move || {
                ctx.get().family() == UiFamily::Phone
                    && presentation() == SheetPresentation::BottomSheet
            },
            || {
                view()
                    .w_full()
                    .items_center()
                    .pb(px(tokens::space::SM))
                    .child(
                        view()
                            .w(px(36.))
                            .h(px(4.))
                            .rounded_full()
                            .bg(rgb(0xffffff).opacity(0.20)),
                    )
            },
        ))
        .children((!hide_header).then_some(header))
        .child(view().flex_1().min_h_0().child(body));

    view()
        .test_id(config.test_id)
        .absolute()
        .inset_0()
        .bg(move || {
            if reserved() == crate::policy::Inset::ZERO {
                rgb(tokens::player::SCRIM).opacity(tokens::player::BACKDROP_ALPHA)
            } else {
                tokens::transparent()
            }
        })
        .justify_end()
        .items_end()
        // Backdrop press dismisses the sheet without letting taps fall through.
        .child(view().absolute().inset_0().on_press(on_dismiss))
        .child(panel)
}

/// Standard interactive row inside [`adaptive_sheet`].
#[allow(clippy::too_many_arguments)]
pub fn sheet_row(
    ctx: Memo<UiContext>,
    leading_icon: Option<&'static str>,
    title: impl IntoReactive<SharedString>,
    detail: Option<SharedString>,
    focused: impl Fn() -> bool + Copy + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
    has_submenu: bool,
    enabled: bool,
    on_press: impl Fn() + 'static,
) -> View {
    option_row(
        ctx,
        leading_icon,
        title,
        detail.unwrap_or_default(),
        focused,
        selected,
        has_submenu,
        move || enabled,
        on_press,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn option_row(
    ctx: Memo<UiContext>,
    leading_icon: Option<&'static str>,
    title: impl IntoReactive<SharedString>,
    detail: impl IntoReactive<SharedString>,
    focused: impl Fn() -> bool + Copy + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
    has_submenu: bool,
    enabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let detail = detail.into_reactive();
    let detail_a11y = detail.clone();
    let has_detail = detail.clone();
    let title = title.into_reactive();
    let label_a11y = title.clone();
    let base = view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(tokens::space::MD))
        .min_h(move || px(ctx.get().sheet_row_height()))
        .px(px(tokens::space::MD))
        .disabled(move || !enabled())
        .opacity(move || if enabled() { 1. } else { 0.45_f32 })
        .role(AccessibilityRole::Button)
        .label(move || {
            let summary = detail_a11y.get();
            if summary.is_empty() {
                label_a11y.get()
            } else {
                SharedString::from(format!("{} {}", label_a11y.get(), summary))
            }
        })
        .accessibility_state(move || AccessibilityState {
            disabled: !enabled(),
            ..selection(shows_focus(ctx.get(), focused()) || selected())
        })
        .on_press(move || {
            if enabled() {
                on_press();
            }
        })
        .children(leading_icon.map(|source| {
            dynamic(move || {
                let icon_size = ControlScale::for_distance(ctx.get().distance).icon * 0.85;
                icon(source, icon_size, move || {
                    let is_focused = shows_focus(ctx.get(), focused());
                    (if is_focused || selected() {
                        tokens::ACCENT
                    } else {
                        tokens::MUTED
                    })
                    .rgba()
                })
            })
        }))
        .child(
            text(title)
                .flex_1()
                .min_w_0()
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                .text_color(move || {
                    let is_focused = shows_focus(ctx.get(), focused());
                    (if is_focused {
                        tokens::INK
                    } else if selected() {
                        tokens::ACCENT
                    } else {
                        tokens::INK
                    })
                    .rgba()
                })
                .number_of_lines(1),
        )
        .child(when(
            move || !has_detail.get().is_empty(),
            move || {
                text(detail.clone())
                    .flex_shrink(1.)
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                    .text_color(tokens::MUTED)
                    .number_of_lines(1)
            },
        ))
        .child(when(selected, move || {
            dynamic(move || {
                let size = ControlScale::for_distance(ctx.get().distance).icon * 0.85;
                icon(DONE, size, || tokens::ACCENT.rgba())
            })
        }))
        .children(has_submenu.then(|| {
            dynamic(move || {
                let size = ControlScale::for_distance(ctx.get().distance).icon * 0.78;
                icon(CHEVRON_RIGHT, size, || tokens::MUTED.rgba())
            })
        }));

    focus_chrome(base, ctx, focused, selected, tokens::radius::MD)
}

/// Focus-trapped vertical key handler for sheets and drawers.
///
/// Consumes all directional/confirm/back keys so they never leak to the background page.
pub fn sheet_key(
    key: &str,
    focus: Signal<usize>,
    count: usize,
    on_dismiss: impl FnOnce(),
    on_select: impl FnOnce(usize),
) -> bool {
    let current = focus.get_untracked();
    match key {
        "back" | "left" => {
            on_dismiss();
            true
        }
        "ok" | "right" if current < count => {
            on_select(current);
            true
        }
        "up" | "shiftTab" if count > 0 => {
            focus.set(current.saturating_sub(1));
            true
        }
        "down" | "tab" if count > 0 => {
            focus.set((current + 1).min(count - 1));
            true
        }
        "pageUp" if count > 0 => {
            focus.set(current.saturating_sub(5));
            true
        }
        "pageDown" if count > 0 => {
            focus.set((current + 5).min(count - 1));
            true
        }
        // Trap other navigation keys while sheet is active.
        "up" | "down" | "ok" | "right" | "pageUp" | "pageDown" | "tab" | "shiftTab" => true,
        _ => false,
    }
}

pub fn confirmation_key(key: &str, focus: Signal<bool>, choose: impl Fn(bool)) {
    match key {
        "left" | "shiftTab" => focus.set(false),
        "right" | "tab" => focus.set(true),
        "back" => choose(false),
        "ok" => choose(focus.get_untracked()),
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
pub fn confirmation_dialog(
    input: impl Into<super::InputContext>,
    title: impl IntoReactive<SharedString>,
    message: Option<SharedString>,
    action: &'static str,
    destructive: bool,
    focus: Signal<bool>,
    enabled: impl Fn() -> bool + Copy + 'static,
    choose: impl Fn(bool) + Copy + 'static,
) -> View {
    use super::controls::{ButtonVariant, button};
    let input = input.into();
    let ctx = input.ui_ctx;
    let press = move |confirm: bool| {
        input.note_touch();
        choose(confirm);
    };
    let actions = view()
        .flex_row()
        .gap(px(tokens::space::SM))
        .children([false, true].map(move |confirm| {
            let style = if !confirm {
                ButtonVariant::Outlined
            } else if destructive {
                ButtonVariant::Destructive
            } else {
                ButtonVariant::Primary
            };
            button(
                ctx,
                None,
                if confirm { action } else { "取消" },
                style,
                move || input.keys.get() && focus.get() == confirm,
                || false,
                move || !confirm || enabled(),
                move || press(confirm),
            )
            .flex_1()
            .h(move || px(ControlScale::for_distance(ctx.get().distance).button))
        }));
    view()
        .absolute()
        .inset_0()
        .bg(rgb(tokens::player::SCRIM).opacity(0.65))
        .pt(move || px(ctx.get().overscan_padding().top + tokens::space::SM))
        .pb(move || px(ctx.get().overscan_padding().bottom + tokens::space::SM))
        .pl(move || px(ctx.get().overscan_padding().left + tokens::space::LG))
        .pr(move || px(ctx.get().overscan_padding().right + tokens::space::LG))
        .items_center()
        .justify_center()
        .child(view().absolute().inset_0().on_press(move || press(false)))
        .child(
            view()
                .w_full()
                .max_w(move || px(if ctx.get().is_tv() { 504. } else { 420. }))
                .p(px(tokens::space::LG))
                .gap(px(tokens::space::MD))
                .rounded(move || {
                    px(if ctx.get().family() == UiFamily::LargeScreen {
                        tokens::radius::SM
                    } else {
                        tokens::radius::XL
                    })
                })
                .bg(tokens::POPOVER)
                .border_1()
                .border_color(tokens::hairline)
                .child(
                    text(title)
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).section))
                        .text_color(tokens::INK)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .children(message.map(|body| {
                    text(body)
                        .text_color(tokens::MUTED)
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                }))
                .child(actions),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{DeviceKind, InputMode, Inset};

    #[test]
    fn sheet_presentation_matches_form_factors() {
        let phone_p = UiContext::from_metrics(
            DeviceKind::Handheld,
            InputMode::Touch,
            Size {
                width: px(412.),
                height: px(915.),
            },
            Inset::ZERO,
            Some(412.),
        );
        assert_eq!(
            SheetPresentation::from_context(phone_p),
            SheetPresentation::BottomSheet
        );

        let phone_l = UiContext::from_metrics(
            DeviceKind::Handheld,
            InputMode::Touch,
            Size {
                width: px(915.),
                height: px(412.),
            },
            Inset::ZERO,
            Some(412.),
        );
        assert_eq!(
            SheetPresentation::from_context(phone_l),
            SheetPresentation::RightDrawer
        );

        let tablet_p = UiContext::from_metrics(
            DeviceKind::Handheld,
            InputMode::Touch,
            Size {
                width: px(800.),
                height: px(1280.),
            },
            Inset::ZERO,
            Some(800.),
        );
        assert_eq!(
            SheetPresentation::from_context(tablet_p),
            SheetPresentation::RightDrawer
        );

        let tablet_l = UiContext::from_metrics(
            DeviceKind::Handheld,
            InputMode::Touch,
            Size {
                width: px(1280.),
                height: px(800.),
            },
            Inset::ZERO,
            Some(800.),
        );
        assert_eq!(
            SheetPresentation::from_context(tablet_l),
            SheetPresentation::RightDrawer
        );

        let tv = UiContext::from_metrics(
            DeviceKind::AndroidTv,
            InputMode::DpadRemote,
            Size {
                width: px(960.),
                height: px(540.),
            },
            Inset::ZERO,
            Some(540.),
        );
        assert_eq!(
            SheetPresentation::from_context(tv),
            SheetPresentation::RightDrawer
        );
    }
}
