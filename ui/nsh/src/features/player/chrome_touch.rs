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
            .child(when(visible, move || {
                [self.touch_top_bar(), self.bottom_controls()]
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
            .child(top_scrim(76.))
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
                    .child(when(
                        move || self.width.get() < COMPACT_WIDTH,
                        move || self.more_button(),
                    )),
            )
    }

    fn more_button(self) -> View {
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

    fn hud_press(self, tool: Tool) {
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

    pub(super) fn bottom_controls(self) -> View {
        let ctx = self.shell.ui_ctx;
        let tv = self.shell.tv;
        let bar = computed(move || {
            self.width.get();
            self.full.get();
            self.mode.get();
            ctx.get();
            self.toolbar()
        });
        let playing = computed(move || self.status.with(|s| s.playing));
        let button = move |tool: Tool, glyph, name, id: &'static str| {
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
        };
        let play = move |active| {
            let (source, name, id) = if active {
                (PAUSE, "暂停", "player-pause")
            } else {
                (PLAY, "播放", "player-play")
            };
            button(Tool::Play, source, name, id).on_long_press(move || {
                self.shell.note_touch_input();
                self.end_options();
            })
        };
        let sound = move |muted| {
            let (source, name, id) = if muted {
                (MUTE, "开启声音", "player-unmute")
            } else {
                (SOUND, "静音", "player-mute")
            };
            button(Tool::Sound, source, name, id).on_long_press(move || {
                self.shell.note_touch_input();
                self.show_menu(Menu::Sound);
            })
        };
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
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(if tv { 4. } else { 0. }))
                    .child(when(playing, move || play(true)).otherwise(move || play(false)))
                    .child(self.playback_time())
                    .child(when(
                        move || bar.get().visible(Tool::Rewind),
                        move || {
                            [
                                button(Tool::Rewind, REWIND, "后退 15 秒", "player-rewind"),
                                button(Tool::Forward, SKIP, "前进 15 秒", "player-forward"),
                            ]
                        },
                    ))
                    .child(tv.then(|| self.drawer_buttons(move |tool| self.hud_press(tool))))
                    .child(when(
                        move || bar.get().phone && bar.get().visible(Tool::Episodes),
                        move || {
                            hud_chip(
                                ctx,
                                if self.playlist.queued() {
                                    "队列"
                                } else {
                                    "选集"
                                },
                                move || self.tool.get() == Some(Tool::Episodes),
                                move || self.drawer.get() == Some(FullscreenDrawerTab::Episodes),
                                move || self.hud_press(Tool::Episodes),
                            )
                            .test_id("player-drawer-episodes")
                        },
                    ))
                    .child(when(
                        move || bar.get().visible(Tool::Danmaku),
                        move || {
                            let toggle = move |enabled| {
                                button(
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
                        move || button(Tool::Subtitles, SUBTITLE, "字幕", "player-captions"),
                    ))
                    .child(when(
                        move || bar.get().visible(Tool::Sound),
                        move || {
                            when(move || self.silent(), move || sound(true))
                                .otherwise(move || sound(false))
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
                                button(Tool::Expand, SMALL, "退出全屏", "player-collapse")
                            })
                            .otherwise(move || {
                                button(Tool::Expand, BIG, "全屏", "player-fullscreen")
                            })
                        },
                    )),
            )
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
