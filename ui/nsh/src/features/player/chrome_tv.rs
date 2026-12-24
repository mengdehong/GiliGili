//! 10-foot TV player chrome (Android TV + Apple TV).
//!
//! - Fullscreen-first with overscan-safe HUD insets (`ctx.fullscreen_hud_insets()`).
//! - Inline Detail preview: minimalist 16:9 canvas with razor-thin progress hairline
//!   and subtle `按确认全屏` badge when focused (zero bloated inline HUD!).
//! - Fullscreen: clean Title + subtitle over deep smooth top scrim (NO mouse `<` arrow!),
//!   unified borderless translucent pills, subtle heatmap, and automatic hiding of BOTH
//!   top title bar AND bottom HUD whenever ANY right drawer or modal overlay is open.

use super::*;
use crate::kit::player_chrome::{
    bottom_scrim, hud_bar_container, hud_chip, hud_icon_button, status_overlay, top_scrim,
};
use crate::tokens::TypeScale;

impl Player {
    pub(super) fn chrome_tv(self, height: Signal<f32>) -> View {
        let ctx = self.shell.ui_ctx;
        let visible = move || self.tools.get() || self.error.get().is_some();
        let overlay_open = move || {
            self.drawer.get().is_some()
                || self.more_open.get()
                || self.menu.get().is_some()
                || self.statistics.visible.get()
                || self.sleep_menu.showing()
        };
        let is_full = self.full;
        let loading = computed(move || {
            self.status
                .with(|s| !s.released && !s.output_ready() && s.phase != "error")
        });
        let buffering = computed(move || {
            self.status
                .with(|s| s.output_ready() && s.phase == "buffering")
        });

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
            .child(when(
                move || (loading.get() || buffering.get()) && self.scrub.with(Option::is_none),
                move || {
                    view()
                        .absolute()
                        .inset_0()
                        .items_center()
                        .justify_center()
                        .pointer_events(PointerEvents::None)
                        .child(
                            view()
                                .px(px(tokens::space::LG))
                                .py(px(tokens::space::SM + 2.))
                                .rounded_full()
                                .bg(tokens::player::floating_btn_bg())
                                .border_1()
                                .border_color(tokens::hairline_strong())
                                .child(label(
                                    move || {
                                        if buffering.get() {
                                            "正在缓冲…"
                                        } else if self.audio_only() {
                                            "正在加载音频…"
                                        } else {
                                            "正在加载视频…"
                                        }
                                    },
                                    TypeScale::TEN_FOOT.label,
                                    tokens::player::INK,
                                )),
                        )
                },
            ))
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
                move || self.tv_bottom_bar(),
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

    fn tv_bottom_bar(self) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move |t: Tool| self.tool.get() == Some(t);
        let playing = computed(move || self.status.with(|s| s.playing));
        let elapsed = computed(move || {
            self.scrub
                .get()
                .unwrap_or_else(|| self.status.with(|s| s.position_ms))
                / 1000
        });
        let total = computed(move || self.status.with(|s| s.duration_ms) / 1000);
        let press = move |t: Tool| {
            self.tool.set(Some(t));
            self.activate(t);
        };
        let has_episodes = self.has_episodes();
        let detail = self.detail.get();
        let has_related = detail.local().is_none() && detail.series().is_none();
        let has_comments = detail.local().is_none();
        let is_online = detail.local().is_none();

        view()
            .test_id("tv-fullscreen-bottom-bar")
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .pb(move || {
                px(if self.full.get() {
                    ctx.get().fullscreen_hud_insets().bottom
                } else {
                    tokens::space::SM
                })
            })
            .on_layout(move |bounds: &Bounds<Points>| {
                self.controls_height.set(bounds.size.height.0);
            })
            .child(bottom_scrim(176.))
            .child(
                view()
                    .w_full()
                    .flex_col()
                    .gap(px(tokens::space::XS))
                    .child(
                        view()
                            .w_full()
                            .pl(move || {
                                px(if self.full.get() {
                                    ctx.get().fullscreen_hud_insets().left
                                } else {
                                    tokens::space::MD
                                })
                            })
                            .pr(move || {
                                px(if self.full.get() {
                                    ctx.get().fullscreen_hud_insets().right
                                } else {
                                    tokens::space::MD
                                })
                            })
                            .child(self.progress_bar()),
                    )
                    .child(
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .gap(px(tokens::space::SM))
                            .pl(move || {
                                px(if self.full.get() {
                                    ctx.get().fullscreen_hud_insets().left
                                } else {
                                    tokens::space::SM
                                })
                            })
                            .pr(move || {
                                px(if self.full.get() {
                                    ctx.get().fullscreen_hud_insets().right
                                } else {
                                    tokens::space::SM
                                })
                            })
                            .child(
                                when(
                                    move || playing.get(),
                                    move || {
                                        hud_icon_button(
                                            ctx,
                                            PAUSE,
                                            "暂停",
                                            move || focused(Tool::Play),
                                            || false,
                                            move || press(Tool::Play),
                                        )
                                        .test_id("player-pause")
                                    },
                                )
                                .otherwise(move || {
                                    hud_icon_button(
                                        ctx,
                                        PLAY,
                                        "播放",
                                        move || focused(Tool::Play),
                                        || false,
                                        move || press(Tool::Play),
                                    )
                                    .test_id("player-play")
                                }),
                            )
                            .child(when(
                                move || self.audio_only(),
                                move || {
                                    when(
                                        move || self.silent(),
                                        move || {
                                            hud_icon_button(
                                                ctx,
                                                MUTE,
                                                "开启声音",
                                                move || focused(Tool::Sound),
                                                || true,
                                                move || press(Tool::Sound),
                                            )
                                            .test_id("player-unmute")
                                        },
                                    )
                                    .otherwise(move || {
                                        hud_icon_button(
                                            ctx,
                                            SOUND,
                                            "静音",
                                            move || focused(Tool::Sound),
                                            || false,
                                            move || press(Tool::Sound),
                                        )
                                        .test_id("player-mute")
                                    })
                                },
                            ))
                            .child(
                                view()
                                    .test_id("player-time")
                                    .role(AccessibilityRole::Button)
                                    .label("时间与分享")
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(tokens::space::XS))
                                    .justify_center()
                                    .on_press(move || self.show_menu(Menu::Time))
                                    .child(label(
                                        move || {
                                            format!(
                                                "{} / {}",
                                                clock(elapsed.get()),
                                                clock(total.get())
                                            )
                                        },
                                        TypeScale::TEN_FOOT.label,
                                        tokens::player::INK,
                                    )),
                            )
                            // Explicit in-fullscreen drawer triggers (Siri Remote reachable!).
                            .child(when(
                                move || self.full.get() && has_episodes,
                                move || {
                                    hud_chip(
                                        ctx,
                                        if self.playlist.queued() {
                                            "队列"
                                        } else {
                                            "选集"
                                        },
                                        move || focused(Tool::Episodes),
                                        move || {
                                            self.drawer.get() == Some(FullscreenDrawerTab::Episodes)
                                        },
                                        move || press(Tool::Episodes),
                                    )
                                    .test_id("player-drawer-episodes")
                                },
                            ))
                            .child(when(
                                move || self.full.get() && !has_episodes && has_related,
                                move || {
                                    hud_chip(
                                        ctx,
                                        "推荐",
                                        move || focused(Tool::Related),
                                        move || {
                                            self.drawer.get() == Some(FullscreenDrawerTab::Related)
                                        },
                                        move || press(Tool::Related),
                                    )
                                    .test_id("player-drawer-related")
                                },
                            ))
                            .child(when(
                                move || self.full.get() && has_comments,
                                move || {
                                    hud_chip(
                                        ctx,
                                        "评论",
                                        move || focused(Tool::Comments),
                                        move || {
                                            self.drawer.get() == Some(FullscreenDrawerTab::Comments)
                                        },
                                        move || press(Tool::Comments),
                                    )
                                    .test_id("player-drawer-comments")
                                },
                            ))
                            .child(when(
                                move || !self.audio_only(),
                                move || {
                                    hud_icon_button(
                                        ctx,
                                        CHAT,
                                        "弹幕",
                                        move || focused(Tool::Danmaku),
                                        move || self.danmaku.get().enabled(),
                                        move || press(Tool::Danmaku),
                                    )
                                    .test_id("player-danmaku")
                                    .on_long_press(move || self.show_menu(Menu::Comments(None)))
                                },
                            ))
                            .child(is_online.then(|| {
                                hud_chip(
                                    ctx,
                                    move || {
                                        if self.audio_only() {
                                            "音频".into()
                                        } else {
                                            let name = self.quality.get();
                                            name.split_whitespace()
                                                .next()
                                                .unwrap_or("画质")
                                                .to_owned()
                                        }
                                    },
                                    move || focused(Tool::Video),
                                    || false,
                                    move || press(Tool::Video),
                                )
                                .test_id("player-tracks")
                            }))
                            .child(
                                hud_chip(
                                    ctx,
                                    move || format!("{}×", self.speed.get()),
                                    move || focused(Tool::Rate),
                                    move || (self.speed.get() - 1.0).abs() > 0.01,
                                    move || press(Tool::Rate),
                                )
                                .test_id("player-rate"),
                            )
                            .child(
                                hud_chip(
                                    ctx,
                                    "更多",
                                    move || focused(Tool::More),
                                    move || self.more_open.get(),
                                    move || press(Tool::More),
                                )
                                .test_id("player-more"),
                            )
                            .child(when(
                                move || !self.full.get(),
                                move || {
                                    hud_icon_button(
                                        ctx,
                                        BIG,
                                        "全屏",
                                        move || focused(Tool::Expand),
                                        || false,
                                        move || press(Tool::Expand),
                                    )
                                    .test_id("player-fullscreen")
                                },
                            )),
                    ),
            )
    }
}
