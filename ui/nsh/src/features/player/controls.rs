use super::*;
use crate::tokens::TypeScale;
use ui_model::format::PartialSource;
use ui_nsh_widgets::player::{
    HudAction, bottom_scrim, hud_action, hud_chip, hud_icon_button, hud_switch, timeline::Rail,
};

impl Player {
    pub(super) fn access_badge(self) -> impl IntoElement {
        dynamic(move || {
            let access = self.access.get();
            if !access.is_limited() {
                return None;
            }
            let source = PartialSource::from_access(access);
            let tv = self.shell.ui_ctx.get().is_tv();
            let size = if tv { TypeScale::TEN_FOOT.badge } else { 12. };
            let caption = source.map_or("试看", PartialSource::badge);
            Some(
                view()
                    .when_some(source, |badge, source| {
                        badge
                            .test_id("partial-source")
                            .label(source.label())
                            .when(!tv, |badge| {
                                badge.role(AccessibilityRole::Button).on_press(move || {
                                    self.message(format!(
                                        "{} · {}",
                                        source.label(),
                                        source.duration()
                                    ));
                                })
                            })
                    })
                    .px(px(tokens::space::SM))
                    .py(px(if tv { tokens::space::XS } else { 2. }))
                    .rounded(px(tokens::radius::XS))
                    .bg(tokens::status::WARNING_TINT)
                    .child(label(caption, size, tokens::status::WARNING)),
            )
        })
    }

    pub(super) fn partial_ending(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        dynamic(move || {
            let source = PartialSource::from_access(self.access.get())?;
            if self.surface.get() != PlayerSurface::None || !self.video_ended() {
                return None;
            }
            let message = format!("{} · {}", source.ending(), source.duration());
            let action = if ctx.get().is_tv() {
                None
            } else if source.is_preview() {
                self.detail
                    .get()
                    .share_address(self.part.get(), None)
                    .map(|url| {
                        (
                            "在 B 站查看",
                            Rc::new(move || {
                                self.shell.open_web(
                                    crate::features::web::WebRequest::bilibili(url.clone())
                                        .title("在 B 站查看")
                                        .on_error(move |msg| self.message(msg.to_owned())),
                                );
                            }) as Rc<dyn Fn()>,
                        )
                    })
            } else {
                Some((
                    "重新获取",
                    Rc::new(move || self.reload_video()) as Rc<dyn Fn()>,
                ))
            };
            let (caption, callback) = action.unzip();
            Some(
                crate::kit::player_chrome::status_overlay(ctx, message, caption, callback)
                    .test_id("partial-ending"),
            )
        })
    }

    pub(super) fn touch_prompt(self) -> View {
        view()
            .absolute()
            .role(AccessibilityRole::Button)
            .min_h(px(tokens::MIN_TOUCH_TARGET))
            .justify_center()
            .rounded(px(tokens::radius::XS))
            .hover(|s| {
                s.bg(rgb(tokens::player::SCRIM).opacity(tokens::player::COVER_ICON_BG_ALPHA))
            })
            .active(|s| s.opacity(0.72))
            .bottom(move || {
                let inset = if self.is_fullscreen() {
                    self.shell.ui_ctx.get().playback_hud_insets().bottom
                } else {
                    0.
                };
                if self.chrome.is_visible() {
                    px(self
                        .controls_height
                        .get()
                        .max(2. * tokens::MIN_TOUCH_TARGET + inset))
                } else {
                    px(inset + tokens::space::SM)
                }
            })
            .pt(move || {
                px(if self.chrome.is_visible() {
                    tokens::space::LG
                } else {
                    0.
                })
            })
    }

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
            let ctx = self.shell.ui_ctx.get();
            let full = self.is_fullscreen();
            let size = if tv {
                18.
            } else {
                TypeScale::for_distance(ctx.distance).label
            };
            let button = if tv {
                view()
                    .absolute()
                    .role(AccessibilityRole::Button)
                    .bg(tokens::player::floating_btn_bg())
                    .px(px(tokens::space::MD))
                    .py(px(10.))
                    .bottom(move || {
                        let height = self.controls_height.get();
                        px(if time.is_some() && height > 0. {
                            height + tokens::space::SM
                        } else {
                            134.
                        })
                    })
            } else {
                self.touch_prompt()
            }
            .left(px(if tv && time.is_none() {
                tokens::space::LG
            } else if full {
                ctx.playback_hud_insets().left
            } else {
                tokens::space::MD
            }));
            let Some(time) = time else {
                return Some(
                    button
                        .rounded(px(tokens::radius::SM))
                        .label("播放下一季")
                        .test_id("play-next-season")
                        .on_press(move || self.step(Move::Next))
                        .child(
                            label("播放下一季", size, tokens::player::INK)
                                .when(!tv, tokens::overlay_text),
                        ),
                );
            };
            if self.shell.in_pip.get() || self.is_locked() || self.scrub.get().is_some() {
                return None;
            }
            let action = if tv && full {
                "按左键从头播放"
            } else {
                "从头播放"
            };
            Some(
                button
                    .test_id("resume-restart")
                    .label("从头播放")
                    .on_press(move || self.restart_resume())
                    .rounded(px(tokens::radius::XS))
                    .flex_row()
                    .items_center()
                    .min_h(px(tokens::MIN_TOUCH_TARGET))
                    .gap(px(if tv {
                        tokens::space::MD
                    } else {
                        tokens::space::SM
                    }))
                    .child(
                        label(
                            format!("续播至 {}", clock(time)),
                            size,
                            if tv {
                                tokens::player::MUTED
                            } else {
                                tokens::player::INK
                            },
                        )
                        .when(!tv, tokens::overlay_text),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(tokens::space::XS))
                            .child(icon(tokens::icons::RESTART, size, || {
                                tokens::PLAYER_ACCENT.rgba()
                            }))
                            .child(
                                label(action, size, tokens::PLAYER_ACCENT)
                                    .when(!tv, tokens::overlay_text),
                            ),
                    ),
            )
        })
    }

    pub(super) fn restart_resume(self) {
        self.resume_notice.set(None);
        self.seek_to(0.);
    }

    pub(super) fn buffering_message(self) -> impl IntoElement {
        const WAIT_DELAY: Duration = Duration::from_millis(200);
        let loading = computed(move || {
            self.session.with(|state| match state {
                SessionState::Idle | SessionState::Failed { .. } => false,
                SessionState::CheckingResume { .. } | SessionState::Resolving { .. } => true,
                SessionState::Active { native, .. } => {
                    !native.is_released()
                        && !native.is_ended()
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
        let pending = computed(move || {
            (loading.get() || buffering.get()) && self.scrub.with(Option::is_none)
        });
        let visible = signal(false);
        let delay = Task::new();
        cleanup(move || delay.cancel());
        effect(move || {
            if pending.get() {
                if !visible.get_untracked() {
                    delay.start(async move {
                        timer(WAIT_DELAY).await;
                        if pending.get_untracked() {
                            visible.set(true);
                        }
                    });
                }
            } else {
                delay.cancel();
                visible.set(false);
            }
        });
        when(
            move || visible.get() && pending.get(),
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

    pub(super) fn hud_focused(self, tool: Tool) -> bool {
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

    pub(super) fn playback_time(self) -> View {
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
        let width = move || px(size().0 * if total.get() >= 3600 { 11. } else { 7.6 });
        ui_nsh_widgets::player::timeline::time_readout(elapsed, total, size, clock)
            .role(AccessibilityRole::Button)
            .label(Menu::Time.title())
            .tooltip(crate::kit::controls::icon_hint(Menu::Time.title()))
            .flex_grow(0.)
            .flex_shrink(1.)
            .basis(width)
            .max_w(width)
            .h(px(tokens::MIN_TOUCH_TARGET))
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
            if self.shell.ui_ctx.get().is_tablet() {
                self.triggers.pointer_inside.get();
                self.surface.get();
            }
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
    pub(super) fn play_button(self) -> View {
        let playing = computed(move || self.is_playing());
        hud_action(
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
        })
    }

    pub(super) fn transport_row(self, bar: Memo<Toolbar>) -> View {
        view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(if self.shell.tv { 4. } else { 0. }))
            .child(self.play_button())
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
                    bottom_scrim(116.)
                } else {
                    let height = if self.is_fullscreen() {
                        98. + ctx.get().safe_area.bottom
                    } else if ctx.get().is_tablet() {
                        96.
                    } else {
                        84.
                    };
                    bottom_scrim(height)
                }
            }))
            .child(
                view()
                    .w_full()
                    .h(px(tokens::MIN_TOUCH_TARGET))
                    .px(px(7.))
                    .pointer_events(PointerEvents::BoxNone)
                    .child(when(
                        move || tv || !self.has_error(),
                        move || self.progress_bar(),
                    )),
            )
            .child(row)
    }
    pub(super) fn centered_danmaku_compose(self) -> bool {
        self.centered_danmaku_compose_for(self.toolbar())
    }

    pub(super) fn centered_danmaku_compose_for(self, bar: Toolbar) -> bool {
        bar.phone
            && bar.full
            && !bar.offline
            && !bar.audio_only
            && self.compose.get().is_some()
            && self.width.get() >= 560.
    }

    fn danmaku_compose_pill(self) -> View {
        let ctx = self.shell.ui_ctx;
        let tv = self.shell.tv;
        let enabled = move || self.danmaku.get().enabled();
        let focused = move || self.hud_focused(Tool::Danmaku);
        let toggle = self.menu_trigger(
            view()
                .test_id("player-danmaku")
                .h_full()
                .px(px(10.))
                .flex_none()
                .items_center()
                .justify_center()
                .bg(move || {
                    if enabled() {
                        tokens::PLAYER_ACCENT.rgba().opacity(0.14)
                    } else {
                        tokens::transparent()
                    }
                })
                .hover(|s| s.bg(rgb(0xffffff).opacity(0.10)))
                .active(|s| s.bg(rgb(0xffffff).opacity(0.18)))
                .role(AccessibilityRole::Switch)
                .label("弹幕")
                .accessibility_state(move || {
                    ui_nsh_widgets::controls::switch_state(
                        enabled(),
                        crate::kit::focus::shows_focus(ctx.get(), focused()),
                        true,
                    )
                })
                .on_press(move || self.hud_press(Tool::Danmaku))
                .on_long_press(move || {
                    if !tv {
                        self.shell.note_touch_input();
                        self.tool.set(None);
                    }
                    self.show_menu(Menu::Comments(None));
                })
                .child(tokens::icons::toggle_icon(
                    move || if enabled() { DANMAKU_ON } else { DANMAKU_OFF },
                    move || {
                        if enabled() {
                            tokens::icons::ToggleMotion::Pulse
                        } else {
                            tokens::icons::ToggleMotion::RejectShake
                        }
                    },
                    16.,
                    move || {
                        if enabled() {
                            tokens::PLAYER_ACCENT.rgba()
                        } else {
                            rgb(tokens::player::INK).opacity(0.65)
                        }
                    },
                )),
            Tool::Danmaku,
            Menu::Comments(None),
        );
        let settings_active = move || self.menu_active(Tool::DanmakuSettings);
        let settings = self.menu_trigger(
            view()
                .test_id("player-danmaku-settings")
                .h_full()
                .px(px(8.))
                .flex_none()
                .items_center()
                .justify_center()
                .bg(move || {
                    if settings_active() {
                        tokens::PLAYER_ACCENT.rgba().opacity(0.14)
                    } else {
                        tokens::transparent()
                    }
                })
                .hover(|s| s.bg(rgb(0xffffff).opacity(0.10)))
                .active(|s| s.bg(rgb(0xffffff).opacity(0.18)))
                .role(AccessibilityRole::Button)
                .label("弹幕设置")
                .tooltip(crate::kit::controls::icon_hint("弹幕设置"))
                .accessibility_state(move || crate::kit::controls::selection(settings_active()))
                .on_press(move || self.hud_press(Tool::DanmakuSettings))
                .child(icon(DANMAKU_SETTINGS, 16., move || {
                    if settings_active() {
                        tokens::PLAYER_ACCENT.rgba()
                    } else {
                        rgb(tokens::player::INK).opacity(0.82)
                    }
                })),
            Tool::DanmakuSettings,
            Menu::Comments(None),
        );
        let compose = view()
            .test_id("player-compose")
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(10.))
            .flex_row()
            .items_center()
            .hover(|s| s.bg(rgb(0xffffff).opacity(0.08)))
            .active(|s| s.bg(rgb(0xffffff).opacity(0.14)))
            .role(AccessibilityRole::Button)
            .label("发送弹幕")
            .on_press(move || {
                if let Some(open) = self.compose.get() {
                    open();
                }
            })
            .child(
                text("输入弹幕…")
                    .text_size(px(12.5))
                    .text_color(rgb(tokens::player::INK).opacity(0.68))
                    .number_of_lines(1)
                    .flex_1()
                    .min_w_0(),
            );
        view()
            .flex_1()
            .min_w_0()
            .h(px(tokens::MIN_TOUCH_TARGET))
            .px(px(4.))
            .flex_row()
            .items_center()
            .justify_start()
            .child(
                view()
                    .test_id("player-danmaku-pill")
                    .flex_1()
                    .min_w(px(120.))
                    .max_w(px(300.))
                    .h(px(32.))
                    .rounded(px(tokens::radius::SM))
                    .bg(rgb(0xffffff).opacity(0.12))
                    .border_1()
                    .border_color(rgb(0xffffff).opacity(0.14))
                    .flex_row()
                    .items_center()
                    .overflow_hidden()
                    .child(toggle)
                    .child(settings)
                    .child(
                        view()
                            .w(px(1.))
                            .h(px(16.))
                            .flex_none()
                            .bg(rgb(0xffffff).opacity(0.14)),
                    )
                    .child(compose),
            )
    }

    pub(super) fn playback_actions(self, row: View, bar: Memo<Toolbar>) -> View {
        let ctx = self.shell.ui_ctx;
        let tv = self.shell.tv;
        let centered_compose = move || self.centered_danmaku_compose_for(bar.get());
        let spacing = move || {
            px(
                if ctx.get().is_tablet() && !self.is_fullscreen() && self.width.get() >= 680. {
                    4.
                } else {
                    0.
                },
            )
        };
        row.child(when(centered_compose, move || self.danmaku_compose_pill()))
            .child(when(
                move || !centered_compose() && bar.get().visible(Tool::Danmaku),
                move || {
                    let enabled = move || self.danmaku.get().enabled();
                    self.menu_trigger(
                        hud_switch(
                            ctx,
                            move || HudAction::danmaku(enabled()),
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
                            DANMAKU_SETTINGS,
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
                    !centered_compose()
                        && !bar.tv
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
                move || !centered_compose(),
                || {
                    view()
                        .flex_1()
                        .min_w_0()
                        .pointer_events(PointerEvents::None)
                },
            ))
            .child(when(
                move || {
                    let b = bar.get();
                    b.phone && b.visible(Tool::Episodes)
                },
                move || {
                    hud_chip(
                        ctx,
                        if self.playlist.queued() {
                            "队列"
                        } else {
                            "选集"
                        },
                        move || self.tool.get() == Some(Tool::Episodes),
                        move || self.drawer_tab() == Some(FullscreenDrawerTab::Episodes),
                        move || self.hud_press(Tool::Episodes),
                    )
                    .test_id("player-drawer-episodes")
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
                        .max_w(px(if tv { 110. } else { QUALITY_WIDTH }))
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
                move || bar.get().visible(Tool::Fullscreen),
                move || {
                    hud_action(
                        ctx,
                        move || {
                            if self.is_fullscreen() {
                                HudAction::new(SMALL, "退出全屏")
                            } else {
                                HudAction::new(BIG, "进入全屏")
                            }
                        },
                        move || self.hud_focused(Tool::Fullscreen),
                        || false,
                        move || self.hud_press(Tool::Fullscreen),
                    )
                    .bind_test_id(move || {
                        if self.is_fullscreen() {
                            "player-collapse".to_owned()
                        } else {
                            "player-fullscreen".to_owned()
                        }
                    })
                },
            ))
    }

    pub(super) fn capture_screenshot(self) {
        if !self.shell.screenshot || self.audio_only() {
            return;
        }
        let Some(id) = self.session_id() else {
            self.message("开始播放后可截图");
            return;
        };
        let ready = self.with_native_untracked(|s| {
            s.is_some_and(|s| s.first_frame && !s.is_released() && !s.is_error())
        });
        if !ready {
            self.message("画面加载完成后可截图");
            return;
        }
        self.message("正在截图…");
        self.video.command(
            "captureFrame",
            json!({
                "id": id,
                "title": self.playback_title(),
            }),
        );
    }

    pub(in crate::features) fn played_fraction(self) -> f32 {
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

    pub(super) fn progress_bar(self) -> View {
        let inline = move || self.shell.policy().is_tablet() && !self.is_fullscreen();
        let bar = stored(1.0_f32);
        view()
            .w_full()
            .h_full()
            .pb(px(0.))
            .justify_end()
            .pointer_events(PointerEvents::BoxOnly)
            .on_layout(move |bounds: &Bounds<Points>| {
                bar.replace(bounds.size.width.0.max(1.));
            })
            .test_id("player-progress")
            .on_touch(move |event: &TouchEvent| self.scrub_input(event, Some(bar.get()), 0.))
            .child(self.heat_strip(3.))
            .child(
                self.progress_track()
                    .h(px(3.))
                    .child(self.watched_marks())
                    .child(self.credit_marks())
                    .child(self.chapter_ticks())
                    .child(
                        view()
                            .absolute()
                            .left(move || relative(self.played_fraction()))
                            .opacity(move || {
                                if inline()
                                    || self.portrait_fullscreen()
                                    || self.scrub.with(Option::is_some)
                                {
                                    1.
                                } else {
                                    0_f32
                                }
                            })
                            .ml(px(-5.))
                            .top(px(-3.5))
                            .size(px(10.))
                            .rounded_full()
                            .bg(tokens::ACCENT),
                    ),
            )
    }
}
