//! Touch and Pointer/Keyboard player chrome (Phone Portrait, Phone Landscape,
//! Tablet Portrait/Split-Screen, Tablet Landscape) plus shared adaptive sheets
//! for all player menus.
//!
//! - Phone Portrait inline: floating Back button on top-left scrim (reclaiming
//!   54dp top Detail header), minimal top-right (`PiP` + `···` More Tools Bottom
//!   Sheet), and 5 crisp bottom controls (Play/Pause, Time/Scrubber, Danmaku,
//!   Quality/Speed, Fullscreen) — zero HUD occlusion.
//! - Tablet & Fullscreen: clean cutout-safe chrome, skip buttons when stage >= 560dp,
//!   left-edge Lock and right-edge Rotate in fullscreen.
//! - Shared `popup_sheet`: renders inside `kit::sheet::adaptive_sheet` with
//!   `kit::sheet::sheet_row` (`shows_focus_ring()` guarded — zero stuck touch rings).

use super::*;
use crate::kit::controls::switch_row;
use crate::kit::player_chrome::{
    bottom_scrim, floating_back_button, floating_pill_button, hud_bar_container, hud_chip,
    hud_icon_button, status_overlay, top_scrim,
};
use crate::kit::sheet::{SheetConfig, adaptive_sheet, sheet_row};
use crate::tokens::TypeScale;

impl Player {
    pub(super) fn chrome_touch(self, height: Signal<f32>) -> View {
        let ctx = self.shell.ui_ctx;
        let width = self.width;
        let inline = move || ctx.get().is_phone() && !self.full.get() && !self.audio_only();
        let visible = move || {
            (self.tools.get() || self.error.get().is_some())
                && self.drawer.get().is_none()
                && !self.more_open.get()
                && !(inline() && keyboard_height().0 > ctx.get().safe_area.bottom)
        };
        let loading = computed(move || {
            self.status
                .with(|s| !s.released && !s.output_ready() && s.phase != "error")
        });
        let buffering = computed(move || {
            self.status
                .with(|s| s.output_ready() && s.phase == "buffering")
        });
        let touch = move |t: Tool| {
            self.shell.note_touch_input();
            self.tool.set(None);
            self.activate(t);
        };
        let focused = move |t: Tool| self.tool.get() == Some(t);

        view()
            .absolute()
            .inset_0()
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .label("播放区域")
                    .test_id("player-stage")
                    .on_wheel(move |e: &WheelEvent| self.wheel(e, height.get_untracked()))
                    .long_press_delay(400.)
                    .on_long_press(move || self.touch_hold())
                    .on_press_up(move || self.release_touch())
                    .on_press(move |e: &PressEvent| {
                        if self.guide.suppress_click() {
                            return;
                        }
                        self.shell.note_touch_input();
                        self.tool.set(None);
                        if e.clicks == 2 {
                            let fraction = e.position.x.0 / width.get_untracked().max(1.);
                            if fraction < 0.35 {
                                self.seek(
                                    -1000
                                        * i64::from(
                                            self.shell.preferences.get_untracked().skip_seconds,
                                        ),
                                )
                            } else if fraction > 0.65 {
                                self.seek(
                                    1000 * i64::from(
                                        self.shell.preferences.get_untracked().skip_seconds,
                                    ),
                                )
                            } else {
                                self.command("toggle", Value::Null)
                            }
                        } else if !self.audio_only()
                            && self.tools.get_untracked()
                            && self.status.with_untracked(|s| s.playing)
                        {
                            self.tools.set(false);
                        } else {
                            self.reveal()
                        }
                    })
                    .on_touch(move |e: &TouchEvent| {
                        self.scrub_input(e, None, height.get_untracked())
                    }),
            )
            .child(when(
                move || (loading.get() || buffering.get()) && self.scrub.with(Option::is_none),
                move || {
                    let message = move || {
                        if buffering.get() {
                            "正在缓冲…"
                        } else if self.audio_only() {
                            "正在加载音频…"
                        } else {
                            "正在加载视频…"
                        }
                    };
                    view()
                        .absolute()
                        .inset_0()
                        .items_center()
                        .justify_center()
                        .pointer_events(PointerEvents::None)
                        .child(
                            when(inline, move || label(message, 14., 0xffffff)).otherwise(
                                move || {
                                    view()
                                        .px(px(tokens::space::LG))
                                        .py(px(tokens::space::SM))
                                        .rounded_full()
                                        .bg(tokens::player::floating_btn_bg())
                                        .border_1()
                                        .border_color(tokens::hairline_strong())
                                        .child(label(message, 15., tokens::player::INK))
                                },
                            ),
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
            .child(when(visible, move || {
                when(inline, move || self.phone_controls())
                    .otherwise(move || [self.touch_top_bar(), self.touch_bottom_bar()])
            }))
            .child(self.skip_button())
            // Fullscreen edge Lock (left) and Rotate (right) inside cutout-safe insets.
            .child(when(
                move || visible() && self.full.get() && !self.audio_only(),
                move || {
                    stage_side(true).child(
                        floating_pill_button(
                            ctx,
                            tokens::icons::LOCK,
                            "锁定控件",
                            move || focused(Tool::Lock),
                            move || touch(Tool::Lock),
                        )
                        .test_id("lock-controls"),
                    )
                },
            ))
            .child(when(
                move || {
                    visible()
                        && self.shell.can_rotate.get()
                        && self.full.get()
                        && !self.audio_only()
                },
                move || {
                    stage_side(false).child(
                        floating_pill_button(
                            ctx,
                            ROTATE,
                            "旋转屏幕",
                            move || focused(Tool::Rotate),
                            move || touch(Tool::Rotate),
                        )
                        .test_id("rotate-screen"),
                    )
                },
            ))
            .child(dynamic(move || {
                let PlaybackAccess::Partial { available, total } = self.access.get() else {
                    return None;
                };
                visible().then(|| {
                    view()
                        .test_id("partial-source")
                        .absolute()
                        .pointer_events(PointerEvents::None)
                        .top(move || px(if self.full.get() { 64. } else { 52. }))
                        .left(px(tokens::space::MD))
                        .bg(tokens::player::floating_btn_bg())
                        .border_1()
                        .border_color(tokens::hairline())
                        .rounded(px(tokens::radius::XS))
                        .px(px(tokens::space::SM))
                        .py(px(tokens::space::XS))
                        .child(label(
                            ui_model::format::partial_source(available, total),
                            13.,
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
                                .rounded(px(tokens::radius::MD))
                                .px(px(tokens::space::LG))
                                .py(px(tokens::space::SM))
                                .bg(rgb(tokens::player::SCRIM).opacity(0.84))
                                .child(label(s, 16., tokens::player::INK)),
                        )
                })
            }))
            .child(when(
                move || self.preview_mounted(),
                move || self.preview_card(),
            ))
    }

    fn phone_button(self, tool: Tool, name: &'static str) -> View {
        let ctx = self.shell.ui_ctx;
        crate::kit::focus::focus_ring_only(
            view()
                .size(px(44.))
                .flex_none()
                .items_center()
                .justify_center(),
            ctx,
            move || self.tool.get() == Some(tool),
            tokens::radius::SM,
        )
        .active(|s| s.opacity(0.66))
        .role(AccessibilityRole::Button)
        .label(name)
        .on_press(move || {
            self.shell.note_touch_input();
            self.tool.set(None);
            self.activate(tool);
        })
    }

    fn phone_controls(self) -> View {
        let playing = computed(move || self.status.with(|s| s.playing));
        let elapsed = computed(move || {
            self.scrub
                .get()
                .unwrap_or_else(|| self.status.with(|s| s.position_ms))
                / 1000
        });
        let total = computed(move || self.status.with(|s| s.duration_ms) / 1000);
        let glyph = |source| icon(source, 21., || rgb(0xffffff));
        let play = move |active| {
            let (name, id, source) = if active {
                ("暂停", "player-pause", PAUSE)
            } else {
                ("播放", "player-play", PLAY)
            };
            self.phone_button(Tool::Play, name)
                .test_id(id)
                .on_long_press(move || {
                    self.shell.note_touch_input();
                    self.end_options();
                })
                .child(glyph(source))
        };
        let row = || {
            view()
                .absolute()
                .left_0()
                .right_0()
                .flex_row()
                .items_center()
                .pointer_events(PointerEvents::BoxNone)
        };
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::BoxNone)
            .child(top_scrim(64.))
            .child(bottom_scrim(64.))
            .child(
                row()
                    .top_0()
                    .child(
                        view()
                            .size(px(44.))
                            .items_center()
                            .justify_center()
                            .role(AccessibilityRole::Button)
                            .label("返回")
                            .test_id("player-floating-back")
                            .active(|s| s.opacity(0.66))
                            .on_press(move || {
                                self.shell.note_touch_input();
                                self.trigger_exit_detail();
                            })
                            .child(glyph(BACK)),
                    )
                    .child(view().flex_1().pointer_events(PointerEvents::None))
                    .child(when(
                        move || matches!(self.access.get(), PlaybackAccess::Preview { .. }),
                        || label("试看", 12., tokens::status::WARNING),
                    ))
                    .child(self.shell.sleep.badge(self.shell.ui_ctx))
                    .child(self.shell.pip.then(|| {
                        self.phone_button(Tool::Picture, "画中画")
                            .test_id("player-pip")
                            .child(glyph(PICTURE))
                    }))
                    .child(
                        self.phone_button(Tool::More, "更多工具")
                            .test_id("player-more")
                            .child(glyph(tokens::icons::MORE_HORIZ)),
                    ),
            )
            .child(
                row()
                    .bottom_0()
                    .child(when(playing, move || play(true)).otherwise(move || play(false)))
                    .child(
                        view()
                            .test_id("player-time")
                            .role(AccessibilityRole::Button)
                            .label("时间与分享")
                            .flex_none()
                            .h(px(44.))
                            .justify_center()
                            .on_press(move || {
                                self.shell.note_touch_input();
                                self.tool.set(None);
                                self.show_menu(Menu::Time);
                            })
                            .child(
                                text(move || {
                                    let separator =
                                        if self.width.get() < 360. && total.get() >= 3600 {
                                            "\n"
                                        } else {
                                            "/"
                                        };
                                    format!(
                                        "{}{separator}{}",
                                        clock(elapsed.get()),
                                        clock(total.get())
                                    )
                                })
                                .number_of_lines(2)
                                .text_color(rgb(0xffffff))
                                .text_size(px(12.)),
                            ),
                    )
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .ml(px(10.))
                            .mr(px(5.))
                            .child(self.timeline_bar(44.)),
                    )
                    .child(
                        self.phone_button(Tool::Danmaku, "弹幕")
                            .test_id("player-danmaku")
                            .role(AccessibilityRole::Switch)
                            .accessibility_state(move || {
                                crate::kit::controls::switch_state(
                                    self.danmaku.get().enabled(),
                                    self.tool.get() == Some(Tool::Danmaku),
                                    true,
                                )
                            })
                            .on_long_press(move || {
                                self.shell.note_touch_input();
                                self.tool.set(None);
                                self.show_menu(Menu::Comments(None));
                            })
                            .child(
                                when(move || self.danmaku.get().enabled(), move || glyph(CHAT))
                                    .otherwise(move || glyph(CHAT_OFF)),
                            ),
                    )
                    .child(if self.detail.get().local().is_none() {
                        self.phone_button(Tool::Video, "画质")
                            .w(px(50.))
                            .test_id("player-tracks")
                            .child(label(
                                move || {
                                    self.quality
                                        .get()
                                        .split_whitespace()
                                        .next()
                                        .unwrap_or("画质")
                                        .to_owned()
                                },
                                13.,
                                0xffffff,
                            ))
                    } else {
                        self.phone_button(Tool::Rate, "倍速")
                            .w(px(50.))
                            .test_id("player-rate")
                            .child(label(
                                move || format!("{}×", self.speed.get()),
                                13.,
                                0xffffff,
                            ))
                    })
                    .child(
                        self.phone_button(Tool::Expand, "全屏")
                            .test_id("player-fullscreen")
                            .child(glyph(BIG)),
                    ),
            )
    }

    fn touch_top_bar(self) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move |t: Tool| self.tool.get() == Some(t);
        let touch = move |t: Tool| {
            self.shell.note_touch_input();
            self.tool.set(None);
            self.activate(t);
        };
        let is_full = self.full;

        view()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .pt(move || {
                px(if is_full.get() {
                    ctx.get().fullscreen_hud_insets().top
                } else {
                    tokens::space::XS
                })
            })
            .pointer_events(PointerEvents::BoxNone)
            .child(top_scrim(104.))
            .child(
                hud_bar_container(ctx, false)
                    .pl(move || {
                        px(if is_full.get() {
                            ctx.get().fullscreen_hud_insets().left
                        } else {
                            tokens::space::SM
                        })
                    })
                    .pr(move || {
                        px(if is_full.get() {
                            ctx.get().fullscreen_hud_insets().right
                        } else {
                            tokens::space::SM
                        })
                    })
                    // Fullscreen: Exit Fullscreen + Title
                    .child(when(is_full, move || {
                        view()
                            .flex_1()
                            .min_w_0()
                            .flex_row()
                            .items_center()
                            .gap(px(tokens::space::SM))
                            .child(
                                hud_icon_button(
                                    ctx,
                                    BACK,
                                    "退出全屏",
                                    || false,
                                    || false,
                                    move || {
                                        self.shell.note_touch_input();
                                        self.set_full(false);
                                    },
                                )
                                .test_id("player-exit-fullscreen"),
                            )
                            .child(
                                text(move || {
                                    self.order_changed.get();
                                    let title = self.display_title();
                                    match self.playlist.queue_position() {
                                        Some((row, total)) => {
                                            format!("{} / {total}   {title}", row + 1)
                                        }
                                        None => title,
                                    }
                                })
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).body)
                                })
                                .text_color(rgb(tokens::player::INK))
                                .font_weight(FontWeight::MEDIUM)
                                .number_of_lines(1)
                                .flex_1()
                                .min_w_0(),
                            )
                    }))
                    // Portrait Phone Inline: Floating Back button (reclaims 54dp top Detail header!)
                    .child(when(
                        move || !is_full.get() && !ctx.get().detail_shows_top_header(),
                        move || {
                            floating_back_button(
                                ctx,
                                || false,
                                move || {
                                    self.shell.note_touch_input();
                                    self.trigger_exit_detail();
                                },
                            )
                        },
                    ))
                    // Spacer when inline so right-cluster stays flush right
                    .child(when(
                        move || !is_full.get(),
                        || view().flex_1().pointer_events(PointerEvents::None),
                    ))
                    .child(when(
                        move || matches!(self.access.get(), PlaybackAccess::Preview { .. }),
                        || {
                            view()
                                .px(px(tokens::space::SM))
                                .py(px(2.))
                                .rounded(px(tokens::radius::XS))
                                .bg(rgb(tokens::status::WARNING_TINT))
                                .child(label("试看", 12., tokens::status::WARNING))
                        },
                    ))
                    .child(self.shell.sleep.badge(ctx))
                    .child(self.drawer_buttons(touch))
                    .child(when(
                        move || self.shell.background_audio && self.audio_only(),
                        move || self.background_button(),
                    ))
                    .child(when(
                        move || self.shell.pip && !self.audio_only(),
                        move || {
                            hud_icon_button(
                                ctx,
                                PICTURE,
                                "画中画",
                                move || focused(Tool::Picture),
                                || false,
                                move || touch(Tool::Picture),
                            )
                            .test_id("player-pip")
                        },
                    ))
                    .child(
                        hud_icon_button(
                            ctx,
                            tokens::icons::MORE_HORIZ,
                            "更多工具",
                            move || focused(Tool::More),
                            move || self.more_open.get(),
                            move || touch(Tool::More),
                        )
                        .test_id("player-more"),
                    ),
            )
    }

    fn touch_bottom_bar(self) -> View {
        let ctx = self.shell.ui_ctx;
        let width = self.width;
        let focused = move |t: Tool| self.tool.get() == Some(t);
        let playing = computed(move || self.status.with(|s| s.playing));
        let elapsed = computed(move || {
            self.scrub
                .get()
                .unwrap_or_else(|| self.status.with(|s| s.position_ms))
                / 1000
        });
        let total = computed(move || self.status.with(|s| s.duration_ms) / 1000);
        let touch = move |t: Tool| {
            self.shell.note_touch_input();
            self.tool.set(None);
            self.activate(t);
        };
        let is_phone_inline = computed(move || ctx.get().is_phone() && !self.full.get());
        let shows_skip = computed(move || ctx.get().player_shows_skip_buttons(width.get()));
        let has_episodes = self.has_episodes();
        let is_online = self.detail.get().local().is_none();

        let play_btn = move || {
            when(
                move || playing.get(),
                move || {
                    hud_icon_button(
                        ctx,
                        PAUSE,
                        "暂停",
                        move || focused(Tool::Play),
                        || false,
                        move || touch(Tool::Play),
                    )
                    .test_id("player-pause")
                    .on_long_press(move || {
                        self.shell.note_touch_input();
                        self.end_options();
                    })
                },
            )
            .otherwise(move || {
                hud_icon_button(
                    ctx,
                    PLAY,
                    "播放",
                    move || focused(Tool::Play),
                    || false,
                    move || touch(Tool::Play),
                )
                .test_id("player-play")
                .on_long_press(move || {
                    self.shell.note_touch_input();
                    self.end_options();
                })
            })
        };

        let sound_btn = move || {
            when(
                move || self.silent(),
                move || {
                    hud_icon_button(
                        ctx,
                        MUTE,
                        "开启声音",
                        move || focused(Tool::Sound),
                        || true,
                        move || touch(Tool::Sound),
                    )
                    .test_id("player-unmute")
                    .on_long_press(move || {
                        self.shell.note_touch_input();
                        self.show_menu(Menu::Sound);
                    })
                },
            )
            .otherwise(move || {
                hud_icon_button(
                    ctx,
                    SOUND,
                    "静音",
                    move || focused(Tool::Sound),
                    || false,
                    move || touch(Tool::Sound),
                )
                .test_id("player-mute")
                .on_long_press(move || {
                    self.shell.note_touch_input();
                    self.show_menu(Menu::Sound);
                })
            })
        };

        view()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .pb(move || {
                px(if self.full.get() {
                    ctx.get().fullscreen_hud_insets().bottom
                } else {
                    tokens::space::XS
                })
            })
            .on_layout(move |bounds: &Bounds<Points>| {
                self.controls_height.set(bounds.size.height.0);
            })
            .child(bottom_scrim(132.))
            .child(
                view()
                    .w_full()
                    .flex_col()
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
                            .gap(px(tokens::space::XS))
                            .pl(move || {
                                px(if self.full.get() {
                                    ctx.get().fullscreen_hud_insets().left
                                } else {
                                    tokens::space::XS
                                })
                            })
                            .pr(move || {
                                px(if self.full.get() {
                                    ctx.get().fullscreen_hud_insets().right
                                } else {
                                    tokens::space::XS
                                })
                            })
                            // 1. Play/Pause
                            .child(play_btn())
                            // Tablet / wide skip buttons
                            .child(when(
                                move || shows_skip.get(),
                                move || {
                                    hud_icon_button(
                                        ctx,
                                        REWIND,
                                        "后退 15 秒",
                                        move || focused(Tool::Rewind),
                                        || false,
                                        move || touch(Tool::Rewind),
                                    )
                                },
                            ))
                            .child(when(
                                move || shows_skip.get(),
                                move || {
                                    hud_icon_button(
                                        ctx,
                                        SKIP,
                                        "前进 15 秒",
                                        move || focused(Tool::Forward),
                                        || false,
                                        move || touch(Tool::Forward),
                                    )
                                },
                            ))
                            // Sound button: shown on Tablet, Landscape Fullscreen, or Audio-Only
                            // (omitted on Phone Portrait inline to keep strict 5-item bar!)
                            .child(when(
                                move || !is_phone_inline.get() || self.audio_only(),
                                sound_btn,
                            ))
                            // 2. Time label (tappable for Time & Share)
                            .child(
                                view()
                                    .test_id("player-time")
                                    .role(AccessibilityRole::Button)
                                    .label("时间与分享")
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(tokens::space::XS))
                                    .justify_center()
                                    .on_press(move || {
                                        self.shell.note_touch_input();
                                        self.tool.set(None);
                                        self.show_menu(Menu::Time);
                                    })
                                    .child(
                                        text(move || {
                                            format!(
                                                "{} / {}",
                                                clock(elapsed.get()),
                                                clock(total.get())
                                            )
                                        })
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance).meta)
                                        })
                                        .text_color(rgb(tokens::player::INK))
                                        .number_of_lines(1),
                                    ),
                            )
                            // 3. Danmaku toggle
                            .child(when(
                                move || !self.audio_only(),
                                move || {
                                    hud_icon_button(
                                        ctx,
                                        CHAT,
                                        "弹幕",
                                        move || focused(Tool::Danmaku),
                                        move || self.danmaku.get().enabled(),
                                        move || touch(Tool::Danmaku),
                                    )
                                    .test_id("player-danmaku")
                                    .on_long_press(move || {
                                        self.shell.note_touch_input();
                                        self.tool.set(None);
                                        self.show_menu(Menu::Comments(None));
                                    })
                                },
                            ))
                            // Captions button on Tablet / wide fullscreen
                            .child(when(
                                move || !self.audio_only() && shows_skip.get(),
                                move || {
                                    hud_icon_button(
                                        ctx,
                                        SUBTITLE,
                                        "字幕",
                                        move || focused(Tool::Subtitles),
                                        move || self.captions.active.get().is_some(),
                                        move || touch(Tool::Subtitles),
                                    )
                                    .test_id("player-captions")
                                },
                            ))
                            // Fullscreen Episodes drawer trigger (multi-episode Phone Landscape / Tablet).
                            .child(when(
                                move || self.full.get() && ctx.get().is_phone() && has_episodes,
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
                                        move || touch(Tool::Episodes),
                                    )
                                    .test_id("player-drawer-episodes")
                                },
                            ))
                            // 4. Quality chip (or Speed chip when offline)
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
                                    move || touch(Tool::Video),
                                )
                                .test_id("player-tracks")
                            }))
                            // Speed chip: shown on Tablet / Fullscreen / Offline / Audio-Only
                            .child(when(
                                move || !is_phone_inline.get() || !is_online || self.audio_only(),
                                move || {
                                    hud_chip(
                                        ctx,
                                        move || format!("{}×", self.speed.get()),
                                        move || focused(Tool::Rate),
                                        move || (self.speed.get() - 1.0).abs() > 0.01,
                                        move || touch(Tool::Rate),
                                    )
                                    .test_id("player-rate")
                                },
                            ))
                            // 5. Fullscreen toggle
                            .child(
                                when(self.full, move || {
                                    hud_icon_button(
                                        ctx,
                                        SMALL,
                                        "退出全屏",
                                        move || focused(Tool::Expand),
                                        || false,
                                        move || touch(Tool::Expand),
                                    )
                                })
                                .otherwise(move || {
                                    hud_icon_button(
                                        ctx,
                                        BIG,
                                        "全屏",
                                        move || focused(Tool::Expand),
                                        || false,
                                        move || touch(Tool::Expand),
                                    )
                                    .test_id("player-fullscreen")
                                }),
                            ),
                    ),
            )
    }

    pub(super) fn progress_bar(self) -> View {
        self.timeline_bar(26.)
    }

    fn timeline_bar(self, height: f32) -> View {
        let bar = stored(1.0_f32);
        let play = move || {
            self.status.with(|s| {
                self.scrub.get().unwrap_or(s.position_ms).min(s.duration_ms) as f32
                    / s.duration_ms.max(1) as f32
            })
        };
        let buffer = move || {
            self.status
                .with(|s| s.buffered_ms.min(s.duration_ms) as f32 / s.duration_ms.max(1) as f32)
        };
        view()
            .w_full()
            .h(px(height))
            .justify_center()
            .pointer_events(PointerEvents::BoxOnly)
            .on_layout(move |bounds: &Bounds<Points>| {
                bar.replace(bounds.size.width.0.max(1.));
            })
            .test_id("player-progress")
            .on_touch(move |event: &TouchEvent| self.scrub_input(event, Some(bar.get()), 0.))
            .child(self.heat_strip(height / 2.))
            .child(
                view()
                    .h(px(4.))
                    .rounded_full()
                    .bg(rgb(tokens::player::TRACK))
                    .child(
                        view()
                            .absolute()
                            .left_0()
                            .h_full()
                            .w(move || relative(buffer()))
                            .bg(rgb(tokens::player::BUFFERED))
                            .rounded_full(),
                    )
                    .child(
                        view()
                            .absolute()
                            .left_0()
                            .h_full()
                            .w(move || relative(play()))
                            .bg(rgb(tokens::ACCENT))
                            .rounded_full(),
                    )
                    .child(self.credit_marks())
                    .child(self.chapter_ticks())
                    .child(
                        view()
                            .absolute()
                            .left(move || relative(play()))
                            .ml(px(-5.))
                            .top(px(-3.))
                            .size(px(10.))
                            .rounded_full()
                            .bg(rgb(tokens::ACCENT)),
                    ),
            )
    }

    /// Adaptive player options sheet (Bottom Sheet on Portrait Phone / Medium Tablet,
    /// translucent Right Drawer on TV / Landscape Tablet / Landscape Phone).
    /// Focus rings are strictly guarded by `ctx.shows_focus_ring()` (fixes stuck touch rings).
    pub(super) fn popup_sheet(self, menu: Menu) -> View {
        let ctx = self.shell.ui_ctx;
        let options = self.menu_labels;
        let selected = self.checked.get();
        let title = match menu {
            Menu::Video if self.audio_only() => "音质与画面",
            Menu::Video if self.can_listen() => "画质与音频",
            Menu::Sound if self.levels.light.get_untracked().is_some() && !self.audio_only() => {
                "声音与亮度"
            }
            _ => menu.title(),
        };
        let is_sub = matches!(menu, Menu::Audio | Menu::Order | Menu::Comments(Some(_)));
        let mut config = SheetConfig::new("player-options", title).translucent();
        if is_sub {
            config = config.with_back();
        }
        let dismiss = move || {
            self.menu_back(menu);
        };
        let body = list(options.with(|o| o.len()), move |at| {
            dynamic(move || {
                let index = at.index();
                let focused = move || self.item.get() == index;
                let press = move || {
                    self.shell.note_touch_input();
                    self.choose(menu, index);
                };
                let title = options.with(|rows| rows.get(index).cloned().unwrap_or_default());
                let control = if menu == Menu::Comments(None) {
                    Control::ALL.get(index).copied()
                } else {
                    None
                };
                let row = if let Some(c) = control.filter(|c| c.toggle()) {
                    let status = if c == Control::Subjects && self.danmaku.get().avoid_subjects() {
                        self.layers.subjects.status().map(SharedString::from)
                    } else {
                        None
                    };
                    switch_row(
                        ctx,
                        None,
                        title,
                        status,
                        focused,
                        move || c.selected(&self.danmaku.get()) == 1,
                        || true,
                        press,
                    )
                } else if menu == Menu::Fit && index == picture::MIRROR {
                    switch_row(
                        ctx,
                        None,
                        title,
                        None,
                        focused,
                        move || self.picture.get().mirrored(),
                        || true,
                        press,
                    )
                } else if menu == Menu::Sound && index == 0 {
                    switch_row(
                        ctx,
                        None,
                        title,
                        None,
                        focused,
                        move || self.silent(),
                        || true,
                        press,
                    )
                } else {
                    let detail = control.map(|c| SharedString::from(c.value(&self.danmaku.get())));
                    sheet_row(
                        ctx,
                        None,
                        title,
                        detail,
                        focused,
                        move || {
                            !matches!(menu, Menu::Comments(None) | Menu::Time) && index == selected
                        },
                        control.is_some(),
                        true,
                        press,
                    )
                };
                row.test_id(&format!("player-choice-{index}"))
            })
        })
        .flex_1()
        .element_ref(&self.menu_list)
        .initial_scroll_index(self.item.get_untracked())
        .content_padding(px(tokens::space::SM))
        .row_gap(px(tokens::space::XS))
        .estimated_item_size(px(ctx.get_untracked().sheet_row_height()));

        adaptive_sheet(ctx, config, dismiss, body)
    }
}
