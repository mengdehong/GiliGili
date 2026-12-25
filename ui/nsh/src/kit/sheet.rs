//! Adaptive overlay container: opaque elevated Bottom Sheet on Portrait Phone / Medium Tablet,
//! high-opacity obsidian Right Drawer on TV, Expanded Tablet, and Landscape Phone.

mod popover;
use nsh_core::prelude::*;
pub(crate) use popover::step_slider;
pub use popover::{Popover, percent_slider};
pub use ui_nsh_widgets::sheet::{SheetConfig, SheetPresentation, option_row, sheet_key, sheet_row};
use ui_nsh_widgets::sheet::{SheetLayout, modal_backdrop, sheet};
pub(crate) use ui_nsh_widgets::sheet::{back_row, styled_row};

use crate::{
    policy::{Inset, UiContext, UiFamily},
    tokens::{self, ControlScale, TypeScale},
};

impl From<UiContext> for SheetPresentation {
    fn from(ctx: UiContext) -> Self {
        if ctx.prefers_bottom_sheet() {
            Self::BottomSheet
        } else {
            Self::RightDrawer
        }
    }
}

pub(crate) struct ListSheetMetrics {
    pub max_rows: usize,
    pub header: f32,
    pub min_height: f32,
    pub extra_width: f32,
    pub min_width: f32,
}

impl ListSheetMetrics {
    pub fn layout(
        self,
        ctx: Memo<UiContext>,
        count: impl Fn() -> usize + 'static,
    ) -> Memo<SheetLayout> {
        computed(move || {
            let policy = ctx.get();
            let pad = policy.overscan_padding();
            let height = policy.sheet_row_height() * count().clamp(1, self.max_rows) as f32
                + self.header
                + pad.bottom;
            let max_height =
                (policy.viewport.height.0 * policy.sheet_max_height_ratio()).max(self.min_height);
            let max_width = (policy.viewport.width.0 - pad.left).max(self.min_width);
            let width = (policy.sheet_drawer_width() + self.extra_width + pad.right).min(max_width);
            sheet_layout(policy, policy.into(), width, height.min(max_height), true)
        })
    }
}

fn sheet_layout(
    policy: UiContext,
    presentation: SheetPresentation,
    drawer_width: f32,
    bottom_height: f32,
    dim: bool,
) -> SheetLayout {
    let pad = policy.overscan_padding();
    let safe = policy.safe_area;
    match presentation {
        SheetPresentation::BottomSheet => SheetLayout {
            presentation,
            width: policy.viewport.width.0,
            height: bottom_height,
            padding: Edges {
                top: tokens::space::SM,
                right: safe.right,
                bottom: pad.bottom,
                left: safe.left,
            },
            dim,
        },
        SheetPresentation::RightDrawer => SheetLayout {
            presentation,
            width: drawer_width,
            height: policy.viewport.height.0,
            padding: Edges {
                top: pad.top,
                right: pad.right,
                bottom: pad.bottom,
                left: 0.,
            },
            dim,
        },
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
    let layout = computed(move || {
        let policy = ctx.get();
        let reserved = if config.alongside_video {
            policy.playback_panel_insets()
        } else {
            Inset::ZERO
        };
        let pad = policy.overscan_padding();
        let presentation = if reserved.bottom > 0. {
            SheetPresentation::BottomSheet
        } else {
            policy.into()
        };
        let height = if reserved.bottom > 0. {
            reserved.bottom
        } else {
            (policy.viewport.height.0 * policy.sheet_max_height_ratio())
                .max(200.)
                .min(config.content_height.unwrap_or(f32::INFINITY) + policy.safe_area.bottom)
        };
        let width = if reserved.right > 0. {
            reserved.right
        } else {
            let width = policy.sheet_drawer_width();
            let width = if config.translucent && !policy.is_tv() {
                width.min(320.)
            } else {
                width
            };
            (width + pad.right).min((policy.viewport.width.0 - pad.left).max(240.))
        };
        sheet_layout(policy, presentation, width, height, reserved == Inset::ZERO)
    });
    sheet(
        ctx,
        config,
        layout,
        crate::kit::transition::panel(ctx),
        on_dismiss,
        body,
    )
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
    modal_backdrop(rgb(tokens::player::SCRIM).opacity(0.65), move || {
        press(false)
    })
    .pt(move || px(ctx.get().overscan_padding().top + tokens::space::SM))
    .pb(move || px(ctx.get().overscan_padding().bottom + tokens::space::SM))
    .pl(move || px(ctx.get().overscan_padding().left + tokens::space::LG))
    .pr(move || px(ctx.get().overscan_padding().right + tokens::space::LG))
    .items_center()
    .justify_center()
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
