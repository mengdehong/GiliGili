mod popover;
use nsh_core::prelude::*;
pub(crate) use popover::step_slider;
pub use popover::{Popover, percent_slider};
use ui_nsh_widgets::sheet::{HANDLE_HEIGHT, SheetLayout, modal_backdrop, sheet};
pub use ui_nsh_widgets::sheet::{SheetConfig, SheetPresentation, option_row, sheet_key, sheet_row};
pub(crate) use ui_nsh_widgets::sheet::{back_row, styled_row};

use crate::{
    policy::{Inset, UiContext, UiFamily, WindowClass},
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
                + bottom_sheet_chrome(true)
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
            height: bottom_height.min((policy.viewport.height.0 - pad.top).max(0.)),
            padding: Edges {
                top: tokens::space::SM,
                right: safe.right,
                bottom: pad.bottom,
                left: safe.left,
            },
            dim,
        },
        SheetPresentation::RightDrawer => {
            let top = pad.top.max(safe.top)
                + if policy.window == WindowClass::ShortWide && safe.top > 0. {
                    tokens::space::XS
                } else {
                    0.
                };
            SheetLayout {
                presentation,
                width: drawer_width.min((policy.viewport.width.0 - pad.left).max(0.)),
                height: policy.viewport.height.0,
                padding: Edges {
                    top,
                    right: pad.right,
                    bottom: pad.bottom,
                    left: 0.,
                },
                dim,
            }
        }
    }
}

/// Render an adaptive sheet with scrim backdrop, tap-outside dismiss, and safe/overscan insets.
///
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
    let fixed = config.content_height;
    adaptive_sheet_with_height(ctx, config, move || fixed, on_dismiss, body)
}

pub fn bottom_sheet_chrome(hide_header: bool) -> f32 {
    tokens::space::SM + HANDLE_HEIGHT + if hide_header { 0. } else { 53. }
}

pub fn adaptive_sheet_with_height(
    ctx: Memo<UiContext>,
    config: SheetConfig,
    content_height: impl Fn() -> Option<f32> + 'static,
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
        let kb = keyboard_height().0;
        let ime_bottom =
            presentation == SheetPresentation::BottomSheet && !config.alongside_video && kb > 0.;
        let desired = content_height().unwrap_or(f32::INFINITY);
        let height = if reserved.bottom > 0. {
            reserved.bottom
        } else if ime_bottom {
            let max_height = (policy.viewport.height.0 - pad.top - 24.).max(200.);
            max_height.min(desired + pad.bottom.max(kb))
        } else {
            (policy.viewport.height.0 * policy.sheet_max_height_ratio())
                .max(200.)
                .min(desired + pad.bottom)
        };
        let width = if reserved.right > 0. {
            reserved.right
        } else if policy.family() == UiFamily::Phone && policy.window == WindowClass::ShortWide {
            policy.phone_landscape_drawer_width()
        } else {
            let width = policy.sheet_drawer_width();
            let width = if config.translucent && !policy.is_tv() {
                width.min(320.)
            } else {
                width
            };
            (width + pad.right).min((policy.viewport.width.0 - pad.left).max(240.))
        };
        let mut layout = sheet_layout(policy, presentation, width, height, reserved == Inset::ZERO);
        if ime_bottom {
            layout.padding.bottom = pad.bottom.max(kb);
        }
        layout
    });
    sheet(
        ctx,
        config,
        layout,
        crate::kit::transition::sheet(ctx, layout.get_untracked().presentation),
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
            .map(crate::kit::transition::dialog(ctx))
            .on_press(|| {})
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
    use crate::policy::{DeviceKind, InputMode, Inset, reactive_context};

    #[test]
    fn short_wide_right_drawer_respects_top_safe_area_and_aligns_over_right_pane() {
        for (device, input, w, h, sw, expected) in [
            (
                DeviceKind::Handheld,
                InputMode::Touch,
                412.,
                915.,
                412.,
                SheetPresentation::BottomSheet,
            ),
            (
                DeviceKind::Handheld,
                InputMode::Touch,
                915.,
                412.,
                412.,
                SheetPresentation::RightDrawer,
            ),
            (
                DeviceKind::Handheld,
                InputMode::Touch,
                800.,
                1280.,
                800.,
                SheetPresentation::RightDrawer,
            ),
            (
                DeviceKind::Handheld,
                InputMode::Touch,
                1280.,
                800.,
                800.,
                SheetPresentation::RightDrawer,
            ),
            (
                DeviceKind::AndroidTv,
                InputMode::DpadRemote,
                960.,
                540.,
                540.,
                SheetPresentation::RightDrawer,
            ),
        ] {
            let ctx = UiContext::from_metrics(
                device,
                input,
                Size {
                    width: px(w),
                    height: px(h),
                },
                Inset::ZERO,
                Some(sw),
            );
            assert_eq!(SheetPresentation::from(ctx), expected);
        }

        let safe = Inset::new(24., 16., 16., 48.);
        let phone_l = UiContext::from_metrics(
            DeviceKind::Handheld,
            InputMode::Touch,
            Size {
                width: px(915.),
                height: px(412.),
            },
            safe,
            Some(412.),
        );
        assert_eq!(phone_l.window, WindowClass::ShortWide);
        let drawer_w = phone_l.phone_landscape_drawer_width();
        let player_w = phone_l.phone_landscape_player_width();
        assert_eq!(915. - drawer_w, safe.left + player_w);
        assert_eq!(
            phone_l.playback_panel_insets(),
            Inset::new(0., drawer_w, 0., 0.)
        );

        let layout = sheet_layout(
            phone_l,
            SheetPresentation::RightDrawer,
            drawer_w,
            260.,
            false,
        );
        assert!(layout.padding.top >= safe.top);
        assert_eq!(layout.padding.top, safe.top + tokens::space::XS);
        assert_eq!(layout.padding.right, safe.right);
        assert_eq!(layout.padding.bottom, safe.bottom);
        assert_eq!(layout.width, drawer_w);
    }

    #[component]
    fn ImeFormSheet() -> impl IntoElement {
        let keys = signal(false);
        let ctx = crate::policy::reactive_context(DeviceKind::Handheld, keys, Some(390.));
        adaptive_sheet(
            ctx,
            SheetConfig::new("ime-sheet", "新建收藏夹"),
            || {},
            view().flex_1().min_h_0().child(
                scroll().flex_1().child(
                    view()
                        .p(px(16.))
                        .gap(px(12.))
                        .child(view().h(px(48.)).test_id("ime-field"))
                        .child(view().h(px(48.)).test_id("ime-intro"))
                        .child(view().h(px(44.)).test_id("ime-save")),
                ),
            ),
        )
    }

    #[test]
    fn bottom_sheet_expands_and_pads_above_soft_keyboard() -> Result<(), String> {
        use nsh_core::platform::Os;
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};

        let mut cfg = EngineConfig::new(windowed_root::<ImeFormSheet>());
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(390.),
            height: px(700.),
        };
        cfg.environment.safe_area = Edges {
            top: px(24.),
            right: px(0.),
            bottom: px(16.),
            left: px(0.),
        };
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.wait_for("id:ime-save")?;
        let before = ui
            .screen()
            .layout("id:ime-save")?
            .ok_or("ime-save before")?
            .bounds;
        assert!(before.origin.y.0 + before.size.height.0 > 350.);

        ui.set_environment("open ime", |env| env.keyboard_height = px(300.))?;
        let after = ui
            .screen()
            .layout("id:ime-save")?
            .ok_or("ime-save after")?
            .bounds;
        assert!(after.origin.y.0 < before.origin.y.0);
        assert!(after.origin.y.0 + after.size.height.0 <= 700. - 300. + 1.);
        assert!(after.origin.y.0 >= 24.);

        ui.set_environment("close ime", |env| env.keyboard_height = px(0.))?;
        let restored = ui
            .screen()
            .layout("id:ime-save")?
            .ok_or("ime-save restored")?
            .bounds;
        assert!((restored.origin.y.0 - before.origin.y.0).abs() < 1.);
        Ok(())
    }

    #[component]
    fn CompactImeFormSheet() -> impl IntoElement {
        let keys = signal(false);
        let ctx = crate::policy::reactive_context(DeviceKind::Handheld, keys, Some(390.));
        let body_height = signal(None::<f32>);
        adaptive_sheet_with_height(
            ctx,
            SheetConfig::new("compact-ime-sheet", "新建收藏夹"),
            move || body_height.get().map(|h| h + bottom_sheet_chrome(false)),
            || {},
            view().flex_1().min_h_0().child(
                scroll().flex_1().child(
                    view()
                        .p(px(16.))
                        .gap(px(12.))
                        .on_layout(move |bounds: &Bounds<Points>| {
                            let h = bounds.size.height.0.ceil();
                            if h > 0.
                                && body_height
                                    .get_untracked()
                                    .is_none_or(|prev| (prev - h).abs() > 0.5)
                            {
                                body_height.set(Some(h));
                            }
                        })
                        .child(view().h(px(44.)).test_id("compact-field"))
                        .child(view().h(px(44.)).test_id("compact-intro"))
                        .child(view().h(px(44.)).test_id("compact-save")),
                ),
            ),
        )
    }

    #[test]
    fn compact_bottom_sheet_hugs_content_without_ime_and_caps_with_ime() -> Result<(), String> {
        use nsh_core::platform::Os;
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};

        let mut cfg = EngineConfig::new(windowed_root::<CompactImeFormSheet>());
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(390.),
            height: px(844.),
        };
        cfg.environment.safe_area = Edges {
            top: px(24.),
            right: px(0.),
            bottom: px(16.),
            left: px(0.),
        };
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.wait_for("id:compact-save")?;

        let closed_save = ui
            .screen()
            .layout("id:compact-save")?
            .ok_or("compact-save closed")?
            .bounds;
        let closed_gap = (844. - 16.) - (closed_save.origin.y.0 + closed_save.size.height.0);
        assert!((14. ..=24.).contains(&closed_gap), "gap={closed_gap}");

        ui.set_environment("open ime", |env| env.keyboard_height = px(300.))?;
        let open_save = ui
            .screen()
            .layout("id:compact-save")?
            .ok_or("compact-save open")?
            .bounds;
        assert!(open_save.origin.y.0 < closed_save.origin.y.0);
        assert!(open_save.origin.y.0 + open_save.size.height.0 <= 844. - 300. + 1.);
        assert!(open_save.origin.y.0 >= 24.);

        ui.set_environment("close ime", |env| env.keyboard_height = px(0.))?;
        let restored = ui
            .screen()
            .layout("id:compact-save")?
            .ok_or("compact-save restored")?
            .bounds;
        assert!((restored.origin.y.0 - closed_save.origin.y.0).abs() < 1.);
        Ok(())
    }

    #[component]
    fn AdaptiveSheetFixture() -> impl IntoElement {
        let keys = signal(false);
        let ctx = reactive_context(DeviceKind::Handheld, keys, Some(412.));
        adaptive_sheet(
            ctx,
            SheetConfig::new("coexist-sheet", "新建收藏夹"),
            || {},
            view().test_id("coexist-body").flex_1().min_h_0().child(
                scroll().flex_1().child(
                    view()
                        .p(px(16.))
                        .gap(px(12.))
                        .child(view().h(px(48.)).test_id("coexist-field"))
                        .child(view().h(px(44.)).test_id("coexist-save")),
                ),
            ),
        )
    }

    #[test]
    fn adaptive_sheet_preserves_ime_bottom_padding_and_short_wide_right_drawer_safe_top()
    -> Result<(), String> {
        use nsh_core::platform::Os;
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};

        let mut cfg = EngineConfig::new(windowed_root::<AdaptiveSheetFixture>());
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(390.),
            height: px(700.),
        };
        cfg.environment.safe_area = Edges {
            top: px(24.),
            right: px(0.),
            bottom: px(16.),
            left: px(0.),
        };
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.wait_for("id:coexist-save")?;
        ui.set_environment("asymmetric insets", |env| {
            env.safe_area.left = px(32.);
            env.safe_area.right = px(8.);
        })?;
        let handle = ui
            .screen()
            .layout("id:sheet-handle")?
            .ok_or("sheet handle")?
            .bounds;
        assert!((handle.origin.x.0 + handle.size.width.0 / 2. - 195.).abs() < 1.);
        let before = ui
            .screen()
            .layout("id:coexist-save")?
            .ok_or("coexist-save before")?
            .bounds;

        ui.set_environment("open ime", |env| env.keyboard_height = px(300.))?;
        let lifted = ui
            .screen()
            .layout("id:coexist-save")?
            .ok_or("coexist-save lifted")?
            .bounds;
        assert!(lifted.origin.y.0 < before.origin.y.0);
        assert!(lifted.origin.y.0 + lifted.size.height.0 <= 700. - 300. + 1.);
        assert!(lifted.origin.y.0 >= 24.);

        ui.set_environment("close ime", |env| env.keyboard_height = px(0.))?;
        let restored = ui
            .screen()
            .layout("id:coexist-save")?
            .ok_or("coexist-save restored")?
            .bounds;
        assert!((restored.origin.y.0 - before.origin.y.0).abs() < 1.);

        ui.set_viewport(Size {
            width: px(915.),
            height: px(412.),
        })?;
        ui.set_environment("landscape safe area", |env| {
            env.safe_area = Edges {
                top: px(24.),
                right: px(16.),
                bottom: px(16.),
                left: px(48.),
            };
        })?;
        assert!(ui.screen().id("id:sheet-handle").is_err());
        let safe = Inset::new(24., 16., 16., 48.);
        let expected_ctx = UiContext::from_metrics(
            DeviceKind::Handheld,
            InputMode::Touch,
            Size {
                width: px(915.),
                height: px(412.),
            },
            safe,
            Some(412.),
        );
        assert_eq!(expected_ctx.window, WindowClass::ShortWide);
        let content_w = 915. - safe.left - safe.right;
        let player_w = (content_w * 0.54)
            .round()
            .clamp(260., (content_w - 240.).max(260.));
        let expected_drawer_w = (content_w - player_w).max(240.) + safe.right;
        let body = ui
            .screen()
            .layout("id:coexist-body")?
            .ok_or("coexist-body drawer")?
            .bounds;
        assert!((body.size.width.0 - (expected_drawer_w - safe.right)).abs() < 2.);
        assert!((body.origin.x.0 - (915. - expected_drawer_w)).abs() < 2.);
        let close = ui
            .screen()
            .layout("label:关闭")?
            .ok_or("close button in drawer")?
            .bounds;
        assert!(close.origin.y.0 >= safe.top + tokens::space::XS);
        let field = ui
            .screen()
            .layout("id:coexist-field")?
            .ok_or("coexist-field drawer")?
            .bounds;
        assert!(field.origin.y.0 > close.origin.y.0);
        Ok(())
    }
}
