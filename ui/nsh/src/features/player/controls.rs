use super::*;
use crate::kit::player_chrome::{bottom_scrim, hud_chip, hud_icon_button};
use crate::tokens::TypeScale;

impl Player {
    pub(super) fn buffering_message(self) -> impl IntoElement {
        let loading = computed(move || {
            self.status
                .with(|s| !s.released && !s.output_ready() && s.phase != "error")
        });
        let buffering = computed(move || {
            self.status
                .with(|s| s.output_ready() && s.phase == "buffering")
        });
        when(
            move || (loading.get() || buffering.get()) && self.scrub.with(Option::is_none),
            move || {
                view()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .pointer_events(PointerEvents::None)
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
                        if self.shell.tv {
                            TypeScale::TEN_FOOT.label
                        } else {
                            14.
                        },
                        0xffffff,
                    ))
            },
        )
    }

    pub(super) fn more_button(self) -> View {
        hud_icon_button(
            self.shell.ui_ctx,
            SETTINGS,
            "更多工具",
            move || self.tool.get() == Some(Tool::More),
            move || self.more_open.get(),
            move || self.hud_press(Tool::More),
        )
        .test_id("player-more")
    }

    pub(super) fn hud_press(self, tool: Tool) {
        if self.shell.tv {
            self.tool.set(Some(tool));
        } else {
            self.shell.note_touch_input();
            self.tool.set(None);
        }
        self.activate(tool);
    }

    fn playback_time(self) -> View {
        let ctx = self.shell.ui_ctx;
        let elapsed = computed(move || {
            self.scrub
                .get()
                .unwrap_or_else(|| self.status.with(|s| s.position_ms))
                / 1000
        });
        let total = computed(move || self.status.with(|s| s.duration_ms) / 1000);
        let size = move || {
            px(if ctx.get().is_tv() {
                TypeScale::TEN_FOOT.label
            } else if self.width.get() < 370. {
                12.
            } else {
                13.
            })
        };
        let available = signal(0.);
        view()
            .test_id("player-time")
            .role(AccessibilityRole::Button)
            .label("时间与分享")
            .flex_1()
            .max_w(move || {
                px(if self.width.get() < COMPACT_WIDTH {
                    self.width.get()
                } else if total.get() >= 3600 {
                    size().0 * 11.
                } else {
                    size().0 * 7.6
                })
            })
            .min_w_0()
            .h(px(44.))
            .flex_row()
            .items_center()
            .gap(px(3.))
            .on_layout(move |bounds: &Bounds<Points>| available.set(bounds.size.width.0))
            .on_press(move || {
                if !self.shell.tv {
                    self.shell.note_touch_input();
                    self.tool.set(None);
                }
                self.show_menu(Menu::Time);
            })
            .child(
                text(move || clock(elapsed.get()))
                    .text_size(size)
                    .number_of_lines(1)
                    .text_color(rgb(0xffffff)),
            )
            .child(when(
                move || {
                    let count = if total.get() >= 3600 { 10. } else { 6.8 };
                    available.get() >= size().0 * count
                },
                move || {
                    [
                        text("/")
                            .text_size(size)
                            .text_color(rgb(0xffffff).opacity(0.4)),
                        text(move || clock(total.get()))
                            .text_size(size)
                            .number_of_lines(1)
                            .text_color(rgb(0xffffff).opacity(0.7)),
                    ]
                },
            ))
    }

    pub(super) fn layout(self) -> Memo<Toolbar> {
        computed(move || {
            self.width.get();
            self.full.get();
            self.mode.get();
            self.shell.ui_ctx.get();
            self.toolbar()
        })
    }
    pub(super) fn action_icon(
        self,
        tool: Tool,
        glyph: &'static str,
        name: &'static str,
        id: &'static str,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        hud_icon_button(
            ctx,
            glyph,
            name,
            move || self.tool.get() == Some(tool),
            move || match tool {
                Tool::Danmaku => self.danmaku.get().enabled(),
                Tool::Subtitles => self.captions.active.get().is_some(),
                _ => false,
            },
            move || self.hud_press(tool),
        )
        .test_id(id)
    }
    pub(super) fn transport_row(self) -> View {
        let playing = computed(move || self.status.with(|s| s.playing));
        let play = move |active| {
            let (source, name, id) = if active {
                (PAUSE, "暂停", "player-pause")
            } else {
                (PLAY, "播放", "player-play")
            };
            self.action_icon(Tool::Play, source, name, id)
                .on_long_press(move || {
                    self.shell.note_touch_input();
                    self.end_options();
                })
        };

        view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(if self.shell.tv { 4. } else { 0. }))
            .child(when(playing, move || play(true)).otherwise(move || play(false)))
            .child(self.playback_time())
    }
    pub(super) fn bottom_panel(self, row: View) -> View {
        let ctx = self.shell.ui_ctx;
        let tv = self.shell.tv;
        let inset = move |left| {
            let insets = ctx.get().fullscreen_hud_insets();
            px(if !self.full.get() {
                4.
            } else if left {
                insets.left
            } else {
                insets.right
            })
        };
        view()
            .test_id(if tv {
                "tv-fullscreen-bottom-bar"
            } else {
                "player-bottom-bar"
            })
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .pb(move || {
                px(if self.full.get() {
                    ctx.get().fullscreen_hud_insets().bottom
                } else {
                    0.
                })
            })
            .pl(move || inset(true))
            .pr(move || inset(false))
            .pointer_events(PointerEvents::BoxNone)
            .on_layout(move |bounds: &Bounds<Points>| {
                self.controls_height
                    .set((bounds.size.height.0 - 26.).max(0.))
            })
            .child(bottom_scrim(if tv { 152. } else { 108. }))
            .child(view().w_full().px(px(7.)).child(self.progress_bar()))
            .child(row)
    }
    pub(super) fn playback_actions(self, row: View, bar: Memo<Toolbar>) -> View {
        let ctx = self.shell.ui_ctx;
        let tv = self.shell.tv;
        let sound = move |muted| {
            let (source, name, id) = if muted {
                (MUTE, "开启声音", "player-unmute")
            } else {
                (SOUND, "静音", "player-mute")
            };
            self.action_icon(Tool::Sound, source, name, id)
                .on_long_press(move || {
                    self.shell.note_touch_input();
                    self.show_menu(Menu::Sound);
                })
        };

        row.child(when(
            move || bar.get().visible(Tool::Danmaku),
            move || {
                let toggle = move |enabled| {
                    self.action_icon(
                        Tool::Danmaku,
                        if enabled { CHAT } else { CHAT_OFF },
                        "弹幕",
                        "player-danmaku",
                    )
                    .role(AccessibilityRole::Switch)
                    .accessibility_state(move || {
                        crate::kit::controls::switch_state(
                            enabled,
                            self.tool.get() == Some(Tool::Danmaku),
                            true,
                        )
                    })
                    .on_long_press(move || {
                        if !tv {
                            self.shell.note_touch_input();
                            self.tool.set(None);
                        }
                        self.show_menu(Menu::Comments(None));
                    })
                };
                when(move || self.danmaku.get().enabled(), move || toggle(true))
                    .otherwise(move || toggle(false))
            },
        ))
        .child(when(
            move || !bar.get().compact,
            || {
                view()
                    .flex_1()
                    .min_w_0()
                    .pointer_events(PointerEvents::None)
            },
        ))
        .child(when(
            move || bar.get().visible(Tool::Video),
            move || {
                hud_chip(
                    ctx,
                    move || {
                        if self.audio_only() {
                            "音频".into()
                        } else {
                            self.quality
                                .get()
                                .split_whitespace()
                                .next()
                                .unwrap_or("画质")
                                .to_owned()
                        }
                    },
                    move || self.tool.get() == Some(Tool::Video),
                    || false,
                    move || self.hud_press(Tool::Video),
                )
                .max_w(px(if tv { 110. } else { 72. }))
                .test_id("player-tracks")
            },
        ))
        .child(when(
            move || bar.get().visible(Tool::Rate),
            move || {
                hud_chip(
                    ctx,
                    move || format!("{}×", self.speed.get()),
                    move || self.tool.get() == Some(Tool::Rate),
                    || false,
                    move || self.hud_press(Tool::Rate),
                )
                .test_id("player-rate")
            },
        ))
        .child(when(
            move || bar.get().visible(Tool::Subtitles),
            move || self.action_icon(Tool::Subtitles, SUBTITLE, "字幕", "player-captions"),
        ))
        .child(when(
            move || bar.get().visible(Tool::Sound),
            move || {
                when(move || self.silent(), move || sound(true)).otherwise(move || sound(false))
            },
        ))
        .child(when(
            move || tv || !bar.get().compact,
            move || self.more_button(),
        ))
        .child(when(
            move || bar.get().visible(Tool::Expand),
            move || {
                when(self.full, move || {
                    self.action_icon(Tool::Expand, SMALL, "退出全屏", "player-collapse")
                })
                .otherwise(move || self.action_icon(Tool::Expand, BIG, "全屏", "player-fullscreen"))
            },
        ))
    }
    fn progress_bar(self) -> View {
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
            .h(px(44.))
            .pb(px(6.))
            .justify_end()
            .pointer_events(PointerEvents::BoxOnly)
            .on_layout(move |bounds: &Bounds<Points>| {
                bar.replace(bounds.size.width.0.max(1.));
            })
            .test_id("player-progress")
            .on_touch(move |event: &TouchEvent| self.scrub_input(event, Some(bar.get()), 0.))
            .child(when(
                move || self.scrub.with(Option::is_some),
                move || self.heat_strip(8.),
            ))
            .child(
                view()
                    .h(px(3.))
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
                            .opacity(move || {
                                if self.scrub.with(Option::is_some) {
                                    1.
                                } else {
                                    0_f32
                                }
                            })
                            .ml(px(-5.))
                            .top(px(-3.))
                            .size(px(10.))
                            .rounded_full()
                            .bg(rgb(tokens::ACCENT)),
                    ),
            )
    }
}
