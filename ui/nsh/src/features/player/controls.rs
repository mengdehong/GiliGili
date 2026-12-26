use super::*;
use crate::tokens::TypeScale;
use ui_nsh_widgets::player::{
    HudAction, bottom_scrim, hud_action, hud_chip, hud_icon_button, hud_switch, timeline::Rail,
};

impl Player {
    pub(super) fn resume_button(self) -> impl IntoElement {
        let state = computed(move || {
            if self.surface.get() != PlayerSurface::None {
                return None;
            }
            self.with_native(|native| {
                let native = native?;
                if native.is_ended() && !self.playlist.queued() && self.next_season().is_some() {
                    return Some(None);
                }
                if native.output_ready() && native.is_ready() {
                    return self.resume_notice.get().map(Some);
                }
                None
            })
        });
        dynamic(move || {
            let time = state.get()?;
            let tv = self.shell.tv;
            let (name, id, text) = match time {
                Some(time) => {
                    let action = if tv && self.is_fullscreen() {
                        "按左键从头播放"
                    } else {
                        "从头播放"
                    };
                    (
                        "从头播放",
                        "resume-restart",
                        format!("续播至 {}   {action}", clock(time)),
                    )
                }
                None => ("播放下一季", "play-next-season", "播放下一季".into()),
            };
            Some(
                view()
                    .absolute()
                    .left(px(16.))
                    .bottom(px(if tv { 134. } else { 76. }))
                    .rounded(px(tokens::radius::SM))
                    .bg(tokens::player::floating_btn_bg())
                    .px(px(12.))
                    .py(px(10.))
                    .role(AccessibilityRole::Button)
                    .label(name)
                    .test_id(id)
                    .on_press(move || {
                        if time.is_some() {
                            self.restart_resume()
                        } else {
                            self.step(Move::Next)
                        }
                    })
                    .child(label(text, if tv { 18. } else { 14. }, tokens::player::INK)),
            )
        })
    }

    pub(super) fn restart_resume(self) {
        self.resume_notice.set(None);
        self.seek_to(0.);
    }

    pub(super) fn buffering_message(self) -> impl IntoElement {
        let loading = computed(move || {
            self.session.with(|state| match state {
                SessionState::Idle | SessionState::Failed { .. } => false,
                SessionState::CheckingResume { .. } | SessionState::Resolving { .. } => true,
                SessionState::Active { native, .. } => {
                    !native.is_released()
                        && !native.output_ready()
                        && !matches!(native.state, NativeState::Error { .. })
                }
            })
        });
        let buffering = computed(move || {
            self.with_native(|s| {
                s.is_some_and(|s| s.output_ready() && matches!(s.state, NativeState::Buffering))
            })
        });
        when(
            move || (loading.get() || buffering.get()) && self.scrub.with(Option::is_none),
            move || {
                ui_nsh_widgets::player::buffering_message(
                    buffering,
                    move || self.audio_only(),
                    self.shell.tv,
                )
            },
        )
    }

    fn menu_active(self, tool: Tool) -> bool {
        self.active_menu().and_then(|menu| self.menu_tool(menu)) == Some(tool)
    }

    fn hud_focused(self, tool: Tool) -> bool {
        self.tool.get() == Some(tool)
            && (self.shell.family == UiFamily::Phone
                || (self.active_menu().is_none() && !self.more_open()))
    }

    pub(super) fn more_button(self) -> View {
        hud_icon_button(
            self.shell.ui_ctx,
            SETTINGS,
            "更多工具",
            move || self.hud_focused(Tool::More),
            move || self.more_open(),
            move || self.hud_press(Tool::More),
        )
        .element_ref(&self.triggers.more)
        .test_id("player-more")
    }

    pub(super) fn hud_press(self, tool: Tool) {
        if tool == Tool::More && self.more_open_untracked() && self.use_popover() {
            self.close_more_tools();
            return;
        }
        if self
            .active_menu_untracked()
            .and_then(|m| self.popover_tool(m))
            == Some(tool)
            && tool != Tool::Danmaku
            && !(self.shell.tv && tool == Tool::Sound)
        {
            let hovering = self.triggers.hover.get().is_some();
            self.triggers.pin();
            if !hovering {
                self.set_surface(PlayerSurface::None);
                self.reveal();
            }
            return;
        }
        if self.shell.tv {
            self.tool.set(Some(tool));
        } else {
            self.shell.note_touch_input();
            self.tool.set(None);
        }
        if tool == Tool::Sound && !self.shell.tv {
            self.show_menu(Menu::Sound);
        } else {
            self.activate(tool);
        }
    }

    fn playback_time(self) -> View {
        let ctx = self.shell.ui_ctx;
        let elapsed = computed(move || {
            self.scrub
                .get()
                .unwrap_or_else(|| self.session.with(SessionState::position_ms))
                / 1000
        });
        let total = computed(move || self.duration_ms() / 1000);
        let size = move || {
            px(if ctx.get().is_tv() {
                TypeScale::TEN_FOOT.label
            } else if self.width.get() < 370. {
                12.
            } else {
                13.
            })
        };
        ui_nsh_widgets::player::timeline::time_readout(elapsed, total, size, clock)
            .role(AccessibilityRole::Button)
            .label(Menu::Time.title())
            .tooltip(crate::kit::controls::icon_hint(Menu::Time.title()))
            .flex_1()
            .basis(move || {
                px(
                    if self.shell.family == UiFamily::LargeScreen
                        && self.width.get() >= COMPACT_WIDTH
                    {
                        size().0 * if total.get() >= 3600 { 11. } else { 7.6 }
                    } else {
                        0.
                    },
                )
            })
            .max_w(move || {
                px(if self.width.get() < COMPACT_WIDTH {
                    self.width.get()
                } else if total.get() >= 3600 {
                    size().0 * 11.
                } else {
                    size().0 * 7.6
                })
            })
            .h(px(44.))
            .on_press(move || {
                if !self.shell.tv {
                    self.shell.note_touch_input();
                    self.tool.set(None);
                }
                self.show_menu(Menu::Time);
            })
    }

    pub(super) fn layout(self) -> Memo<Toolbar> {
        computed(move || {
            self.width.get();
            self.part.get();
            self.order_changed.get();
            self.is_fullscreen();
            self.mode.get();
            self.shell.ui_ctx.get();
            self.toolbar()
        })
    }
    pub(super) fn seek_button(self, tool: Tool, glyph: &'static str, name: &'static str) -> View {
        hud_action(
            self.shell.ui_ctx,
            move || {
                let seconds = self.shell.preferences.with(|p| p.skip_seconds);
                HudAction::new(glyph, format!("{name} {seconds} 秒"))
            },
            move || self.hud_focused(tool),
            || false,
            move || self.hud_press(tool),
        )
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
            move || self.hud_focused(tool),
            move || {
                self.menu_active(tool)
                    || (tool == Tool::Subtitles && self.captions.active.get().is_some())
            },
            move || self.hud_press(tool),
        )
        .test_id(id)
    }
    pub(super) fn transport_row(self, bar: Memo<Toolbar>) -> View {
        let playing = computed(move || self.is_playing());
        let play = hud_action(
            self.shell.ui_ctx,
            move || HudAction::playback(playing.get()),
            move || self.hud_focused(Tool::Play),
            || false,
            move || self.hud_press(Tool::Play),
        )
        .bind_test_id(move || {
            if playing.get() {
                "player-pause".to_owned()
            } else {
                "player-play".to_owned()
            }
        })
        .on_long_press(move || {
            self.shell.note_touch_input();
            self.end_options();
        });

        view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(if self.shell.tv { 4. } else { 0. }))
            .child(play)
            .child(when(
                move || bar.get().visible(Tool::Next),
                move || self.action_icon(Tool::Next, NEXT, "播放下一个", "player-next"),
            ))
            .child(self.playback_time())
    }
    pub(super) fn bottom_panel(self, row: View) -> View {
        let ctx = self.shell.ui_ctx;
        let tv = self.shell.tv;
        let inset = move |left| {
            let insets = ctx.get().playback_hud_insets();
            px(if !self.is_fullscreen() {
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
                px(if self.is_fullscreen() {
                    ctx.get().playback_hud_insets().bottom
                } else {
                    0.
                })
            })
            .pl(move || inset(true))
            .pr(move || inset(false))
            .pointer_events(PointerEvents::BoxNone)
            .on_layout(move |bounds: &Bounds<Points>| {
                self.controls_height.set(bounds.size.height.0)
            })
            .child(dynamic(move || {
                if tv {
                    bottom_scrim(152.)
                } else {
                    let height = if self.is_fullscreen() {
                        136. + ctx.get().safe_area.bottom
                    } else if ctx.get().is_tablet() {
                        132.
                    } else {
                        104.
                    };
                    bottom_scrim(height)
                        .gradient_from(rgb(tokens::player::SCRIM).opacity(0.92))
                        .gradient_via(rgb(tokens::player::SCRIM).opacity(0.62))
                }
            }))
            .child(view().w_full().px(px(7.)).child(self.progress_bar()))
            .child(row)
    }
    pub(super) fn playback_actions(self, row: View, bar: Memo<Toolbar>) -> View {
        let ctx = self.shell.ui_ctx;
        let tv = self.shell.tv;
        let spacing = move || {
            px(
                if ctx.get().is_tablet() && !self.is_fullscreen() && self.width.get() >= 680. {
                    4.
                } else {
                    0.
                },
            )
        };
        row.child(when(
            move || {
                let bar = bar.get();
                !bar.tv && !bar.phone && !bar.full && !bar.compact && bar.visible(Tool::Danmaku)
            },
            || {
                view()
                    .flex_1()
                    .min_w_0()
                    .pointer_events(PointerEvents::None)
            },
        ))
        .child(when(
            move || bar.get().visible(Tool::Danmaku),
            move || {
                let enabled = move || self.danmaku.get().enabled();
                self.menu_trigger(
                    hud_switch(
                        ctx,
                        move || HudAction::new(if enabled() { CHAT } else { CHAT_OFF }, "弹幕"),
                        move || self.hud_focused(Tool::Danmaku),
                        enabled,
                        move || self.hud_press(Tool::Danmaku),
                    )
                    .test_id("player-danmaku")
                    .on_long_press(move || {
                        if !tv {
                            self.shell.note_touch_input();
                            self.tool.set(None);
                        }
                        self.show_menu(Menu::Comments(None));
                    }),
                    Tool::Danmaku,
                    Menu::Comments(None),
                )
            },
        ))
        .child(when(
            move || bar.get().visible(Tool::DanmakuSettings),
            move || {
                self.menu_trigger(
                    self.action_icon(
                        Tool::DanmakuSettings,
                        FILTER,
                        "弹幕设置",
                        "player-danmaku-settings",
                    ),
                    Tool::DanmakuSettings,
                    Menu::Comments(None),
                )
            },
        ))
        .child(when(
            move || {
                let bar = bar.get();
                !bar.tv
                    && (!bar.compact || bar.phone)
                    && !bar.offline
                    && !bar.audio_only
                    && self.compose.get().is_some()
            },
            move || {
                hud_icon_button(
                    ctx,
                    EDIT,
                    "发送弹幕",
                    || false,
                    || false,
                    move || {
                        if let Some(open) = self.compose.get() {
                            open();
                        }
                    },
                )
                .test_id("player-compose")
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
                self.menu_trigger(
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
                        move || self.hud_focused(Tool::Video),
                        move || self.menu_active(Tool::Video),
                        move || self.hud_press(Tool::Video),
                    )
                    .max_w(px(if tv { 110. } else { 72. }))
                    .tooltip(crate::kit::controls::icon_hint(Menu::Video.title()))
                    .test_id("player-tracks"),
                    Tool::Video,
                    Menu::Video,
                )
            },
        ))
        .child(when(
            move || bar.get().visible(Tool::Rate),
            move || {
                self.menu_trigger(
                    hud_chip(
                        ctx,
                        move || format!("{}×", self.speed.get()),
                        move || self.hud_focused(Tool::Rate),
                        move || self.menu_active(Tool::Rate),
                        move || self.hud_press(Tool::Rate),
                    )
                    .tooltip(crate::kit::controls::icon_hint(Menu::Speed.title()))
                    .test_id("player-rate"),
                    Tool::Rate,
                    Menu::Speed,
                )
            },
        ))
        .child(when(
            move || {
                let b = bar.get();
                b.visible(Tool::Picture) && !b.phone && !b.full && !b.compact
            },
            move || self.action_icon(Tool::Picture, PICTURE, "画中画", "player-pip"),
        ))
        .child(when(
            move || bar.get().visible(Tool::Subtitles),
            move || {
                self.menu_trigger(
                    self.action_icon(Tool::Subtitles, SUBTITLE, "字幕", "player-captions"),
                    Tool::Subtitles,
                    Menu::Caption(captions::Panel::Tracks),
                )
            },
        ))
        .child(when(
            move || bar.get().visible(Tool::Sound),
            move || {
                let muted = computed(move || self.silent());
                self.menu_trigger(
                    hud_switch(
                        ctx,
                        move || HudAction::audio(muted.get()),
                        move || self.hud_focused(Tool::Sound),
                        move || muted.get() || self.menu_active(Tool::Sound),
                        move || self.hud_press(Tool::Sound),
                    )
                    .ml(spacing)
                    .bind_test_id(move || {
                        if muted.get() {
                            "player-unmute".to_owned()
                        } else {
                            "player-mute".to_owned()
                        }
                    })
                    .on_long_press(move || {
                        self.shell.note_touch_input();
                        self.show_menu(Menu::Sound);
                    }),
                    Tool::Sound,
                    Menu::Sound,
                )
            },
        ))
        .child(when(
            move || tv || !bar.get().compact,
            move || self.more_button().ml(spacing),
        ))
        .child(when(
            move || bar.get().visible(Tool::Expand),
            move || {
                when(
                    move || self.is_fullscreen(),
                    move || self.action_icon(Tool::Expand, SMALL, "退出全屏", "player-collapse"),
                )
                .otherwise(move || {
                    self.action_icon(Tool::Expand, BIG, "全屏", "player-fullscreen")
                        .ml(spacing)
                })
            },
        ))
    }

    pub(super) fn played_fraction(self) -> f32 {
        self.session.with(|state| {
            let duration = state.duration_ms();
            self.scrub
                .get()
                .unwrap_or_else(|| state.position_ms())
                .min(duration) as f32
                / duration.max(1) as f32
        })
    }

    pub(super) fn progress_track(self) -> View {
        let buffer = move || {
            self.with_native(|s| {
                s.map_or(0., |s| {
                    s.buffered_ms.min(s.duration_ms) as f32 / s.duration_ms.max(1) as f32
                })
            })
        };
        Rail::playback(3.).view(move || self.played_fraction(), buffer)
    }

    fn progress_bar(self) -> View {
        let inline = move || self.shell.policy().is_tablet() && !self.is_fullscreen();
        let bar = stored(1.0_f32);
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
                move || inline() || self.scrub.with(Option::is_some),
                move || self.heat_strip(8.),
            ))
            .child(
                self.progress_track()
                    .h(px(3.))
                    .child(self.credit_marks())
                    .child(self.chapter_ticks())
                    .child(
                        view()
                            .absolute()
                            .left(move || relative(self.played_fraction()))
                            .opacity(move || {
                                if inline() || self.scrub.with(Option::is_some) {
                                    1.
                                } else {
                                    0_f32
                                }
                            })
                            .ml(px(-5.))
                            .top(px(-3.))
                            .size(px(10.))
                            .rounded_full()
                            .bg(tokens::ACCENT),
                    ),
            )
    }
}
