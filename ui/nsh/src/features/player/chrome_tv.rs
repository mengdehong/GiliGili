//! 10-foot TV player chrome (Android TV + Apple TV).
//!
//! - Fullscreen-first with overscan-safe HUD insets (`ctx.fullscreen_hud_insets()`).
//! - Inline Detail preview: minimalist 16:9 canvas with razor-thin progress hairline
//!   and subtle `按确认全屏` badge when focused (zero bloated inline HUD!).
//! - Fullscreen: clean Title + subtitle over deep smooth top scrim (NO mouse `<` arrow!),
//!   unified borderless translucent pills, subtle heatmap, and automatic hiding of BOTH
//!   top title bar AND bottom HUD whenever ANY right drawer or modal overlay is open.

use super::*;
use crate::kit::player_chrome::{hud_bar_container, status_overlay, top_scrim};
use crate::tokens::TypeScale;

impl Player {
    pub(super) fn chrome_tv(self, height: Signal<f32>) -> View {
        let ctx = self.shell.ui_ctx;
        let visible = move || self.tools.get() || self.error.get().is_some();
        let overlay_open = move || {
            self.drawer.get().is_some()
                || (self.more_open.get() && !self.use_popover())
                || self
                    .menu
                    .get()
                    .is_some_and(|m| self.popover_tool(m).is_none())
                || self.statistics.visible.get()
                || self.sleep_menu.showing()
        };
        let is_full = self.full;
        view()
            .absolute()
            .inset_0()
            .child(
                view()
                    .test_id("player-stage")
                    .absolute()
                    .inset_0()
                    .label("播放区域")
                    .on_wheel(move |e: &WheelEvent| self.wheel(e, height.get_untracked()))
                    .on_press(move || {
                        if !is_full.get_untracked() {
                            self.set_full(true);
                        } else if !self.audio_only()
                            && self.tools.get_untracked()
                            && self.status.with_untracked(|s| s.playing)
                        {
                            self.tools.set(false);
                        } else {
                            self.reveal();
                        }
                    }),
            )
            .child(self.buffering_message())
            .child(dynamic(move || {
                let (message, cta) = self.error.get()?.notice();
                Some(status_overlay(
                    ctx,
                    message,
                    Some(cta),
                    Some(Rc::new(move || self.command("play", Value::Null))),
                ))
            }))
            // Minimalist TV inline preview state: thin progress hairline + subtle focus badge.
            .child(when(
                move || !is_full.get() && self.error.get().is_none(),
                move || self.tv_inline_preview_chrome(),
            ))
            // Fullscreen: hide BOTH top title bar AND bottom HUD whenever ANY drawer/overlay is open.
            .child(when(
                move || is_full.get() && tv_overlay_visible(visible(), overlay_open()),
                move || self.tv_top_bar(),
            ))
            .child(when(
                move || is_full.get() && tv_overlay_visible(visible(), overlay_open()),
                move || self.large_controls(),
            ))
            .child(self.skip_button())
            .child(dynamic(move || {
                let PlaybackAccess::Partial { available, total } = self.access.get() else {
                    return None;
                };
                (is_full.get() && tv_overlay_visible(visible(), overlay_open())).then(|| {
                    view()
                        .test_id("partial-source")
                        .absolute()
                        .pointer_events(PointerEvents::None)
                        .top(move || px(ctx.get().fullscreen_hud_insets().top + 68.))
                        .left(move || px(ctx.get().fullscreen_hud_insets().left))
                        .bg(tokens::player::floating_btn_bg())
                        .border_1()
                        .border_color(tokens::hairline())
                        .rounded(px(tokens::radius::SM))
                        .px(px(tokens::space::SM))
                        .py(px(tokens::space::XS))
                        .child(label(
                            ui_model::format::partial_source(available, total),
                            TypeScale::TEN_FOOT.meta,
                            tokens::player::INK,
                        ))
                })
            }))
            .child(dynamic(move || self.hold.indicator()))
            .child(dynamic(move || self.levels.indicator()))
            .child(dynamic(move || {
                self.hint.get().map(|s| {
                    view()
                        .absolute()
                        .inset_0()
                        .items_center()
                        .justify_center()
                        .pointer_events(PointerEvents::None)
                        .child(
                            view()
                                .rounded_full()
                                .px(px(tokens::space::XL))
                                .py(px(tokens::space::SM + 2.))
                                .bg(tokens::player::floating_btn_bg())
                                .border_1()
                                .border_color(tokens::hairline_strong())
                                .child(label(s, TypeScale::TEN_FOOT.label, tokens::player::INK)),
                        )
                })
            }))
            .child(when(
                move || self.preview_mounted(),
                move || self.preview_card(),
            ))
    }

    /// Minimalist inline TV video preview chrome: only a 3dp bottom progress hairline
    /// and a subtle `按确认全屏` badge when the preview canvas holds remote focus.
    fn tv_inline_preview_chrome(self) -> View {
        let progress = move || {
            self.status.with(|s| {
                self.scrub.get().unwrap_or(s.position_ms).min(s.duration_ms) as f32
                    / s.duration_ms.max(1) as f32
            })
        };
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::None)
            .child(when(
                move || self.inline_focused.get(),
                move || {
                    view()
                        .test_id("tv-inline-fullscreen-hint")
                        .absolute()
                        .right(px(tokens::space::MD))
                        .bottom(px(tokens::space::MD))
                        .px(px(tokens::space::MD))
                        .py(px(tokens::space::XS + 2.))
                        .rounded_full()
                        .bg(tokens::player::floating_btn_bg())
                        .border_1()
                        .border_color(tokens::hairline_strong())
                        .flex_row()
                        .items_center()
                        .gap(px(tokens::space::XS + 2.))
                        .child(icon(BIG, 14., || rgb(tokens::player::INK)))
                        .child(label(
                            "按确认全屏",
                            TypeScale::TEN_FOOT.badge,
                            tokens::player::INK,
                        ))
                },
            ))
            .child(
                view()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(3.))
                    .bg(rgb(tokens::player::TRACK).opacity(0.65))
                    .child(
                        view()
                            .h_full()
                            .bg(rgb(tokens::ACCENT))
                            .w(move || relative(progress().clamp(0., 1.))),
                    ),
            )
    }

    /// Cinema-grade TV fullscreen top bar: clean Title + subtle `UP主 · 分集` subtitle
    /// over deep smooth top scrim — ZERO mouse-style `<` back arrow.
    fn tv_top_bar(self) -> View {
        let ctx = self.shell.ui_ctx;
        let subtitle = move || {
            self.order_changed.get();
            let detail = self.detail.get();
            let mut parts = Vec::new();
            if detail.local().is_some() {
                parts.push("离线播放".to_owned());
            } else if !detail.video.owner.is_empty() {
                parts.push(detail.video.owner.clone());
            }
            if let Some((row, total)) = self.playlist.queue_position() {
                parts.push(format!("{} / {total}", row + 1));
            } else if detail.video.parts.len() > 1 {
                parts.push(format!(
                    "P{} / {}",
                    self.part.get(),
                    detail.video.parts.len()
                ));
            }
            parts.join("  ·  ")
        };
        view()
            .test_id("tv-fullscreen-top-bar")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .pt(move || px(ctx.get().fullscreen_hud_insets().top))
            .child(top_scrim(132.))
            .child(
                hud_bar_container(ctx, true)
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                text(move || self.display_title())
                                    .text_size(px(TypeScale::TEN_FOOT.page_title - 2.))
                                    .text_color(rgb(tokens::player::INK))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .number_of_lines(1),
                            )
                            .child(when(
                                move || !subtitle().is_empty(),
                                move || {
                                    text(subtitle)
                                        .text_size(px(TypeScale::TEN_FOOT.meta))
                                        .text_color(rgb(tokens::player::MUTED))
                                        .number_of_lines(1)
                                },
                            )),
                    )
                    .child(when(
                        move || matches!(self.access.get(), PlaybackAccess::Preview { .. }),
                        || {
                            view()
                                .px(px(tokens::space::SM))
                                .py(px(tokens::space::XS))
                                .rounded(px(tokens::radius::XS))
                                .bg(rgb(tokens::status::WARNING_TINT))
                                .child(label(
                                    "试看",
                                    TypeScale::TEN_FOOT.badge,
                                    tokens::status::WARNING,
                                ))
                        },
                    ))
                    .child(self.shell.sleep.badge(ctx)),
            )
    }
}
