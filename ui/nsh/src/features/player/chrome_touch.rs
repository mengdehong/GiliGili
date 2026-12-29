use super::*;
use crate::kit::player_chrome::{
    floating_pill_button, hud_bar_container, hud_icon_button, orientation_lock_button,
    status_overlay, top_scrim,
};
use crate::tokens::TypeScale;

impl Player {
    fn progress_meter(self) -> impl IntoElement {
        let height = computed(move || {
            if !self.shell.policy().is_tablet()
                || self.chrome.is_visible()
                || self.audio_only()
                || self.shell.in_pip.get()
                || self.has_error()
                || self.surface.get().hides_progress_meter()
            {
                return None;
            }
            let height = self
                .shell
                .preferences
                .with(|p| ui_model::playlist::progress_height(p.progress_style))?;
            self.with_native(|s| {
                s.is_some_and(|s| {
                    s.foreground && !s.is_released() && s.first_frame && s.duration_ms > 0
                })
                .then_some(height)
            })
        });
        dynamic(move || {
            height.get().map(|h| {
                self.progress_track()
                    .test_id("player-progress-meter")
                    .pointer_events(PointerEvents::None)
                    .absolute()
                    .left_0()
                    .bottom_0()
                    .w_full()
                    .h(px(h))
            })
        })
    }

    pub(super) fn chrome_touch(
        self,
        height: Signal<f32>,
        bars: impl Fn() -> [View; 2] + Copy + 'static,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let width = self.width;
        let inline = move || {
            self.shell.family == UiFamily::Phone && !self.is_fullscreen() && !self.audio_only()
        };
        let visible = move || {
            let surface = self.surface.get();
            (self.chrome.is_visible() || self.has_error())
                && self.detail_fraction() == 0.
                && !matches!(surface, PlayerSurface::Drawer(_))
                && (surface != PlayerSurface::MoreTools || self.use_popover())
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
                    .when(self.shell.supports_playback_wheel(), |v| {
                        v.on_wheel(move |e: &WheelEvent| self.wheel(e, height.get_untracked()))
                    })
                    .on_context_menu(move |_: &ContextMenuEvent| {
                        if !self.is_locked_untracked() && !self.shell.in_pip.get_untracked() {
                            self.shell.note_touch_input();
                            self.tool.set(None);
                            self.activate(Tool::More);
                        }
                    })
                    .long_press_delay(400.)
                    .on_long_press(move || self.touch_hold())
                    .on_press_up(move || self.release_touch())
                    .on_press(move |e: &PressEvent| {
                        if self.guide.suppress_click() {
                            return;
                        }
                        self.shell.note_touch_input();
                        self.tool.set(None);
                        if untracked(|| self.detail_fraction()) > 0. {
                            self.show_details(false);
                        } else if e.clicks == 2 {
                            let fraction = e.position.x.0 / width.get_untracked().max(1.);
                            if fraction < 0.25 {
                                self.seek_step(false)
                            } else if fraction > 0.75 {
                                self.seek_step(true)
                            } else {
                                self.activate(Tool::Play)
                            }
                        } else if !self.audio_only()
                            && self.chrome.is_visible_untracked()
                            && (self.is_playing_untracked()
                                || untracked(|| self.portrait_fullscreen()))
                        {
                            self.chrome.hide();
                        } else {
                            self.reveal()
                        }
                    })
                    .on_touch(move |e: &TouchEvent| {
                        self.scrub_input(e, None, height.get_untracked())
                    })
                    .on_pinch_end(move |e: &GestureEvent| self.pinch_end_fallback(e.value)),
            )
            .child(self.buffering_message())
            .child(self.partial_ending())
            .child(dynamic(move || {
                let (message, cta) = self.error_snapshot()?.notice();
                Some(status_overlay(
                    ctx,
                    message,
                    Some(cta),
                    Some(Rc::new(move || self.command("play", Value::Null))),
                ))
            }))
            .child(when(visible, move || {
                let portrait = computed(move || self.portrait_fullscreen());
                dynamic(move || {
                    portrait.get();
                    let [top, bottom] = untracked(bars);
                    [
                        top.map(crate::kit::transition::fade(150.)),
                        bottom.map(crate::kit::transition::fade(150.)),
                    ]
                })
            }))
            .child(self.progress_meter())
            .child(self.skip_button())
            .child(when(
                move || {
                    self.detail_fraction() == 1.
                        && width.get() - height.get() * self.inline_aspect()
                            >= 2. * (tokens::MIN_TOUCH_TARGET + 24.)
                },
                move || {
                    [
                        stage_side(true).child(self.play_button()),
                        stage_side(false).child(hud_icon_button(
                            ctx,
                            MAXIMIZE,
                            "收起详情",
                            || false,
                            || false,
                            move || self.show_details(false),
                        )),
                    ]
                },
            ))
            .child(when(
                move || {
                    visible()
                        && self.is_fullscreen()
                        && !self.audio_only()
                        && !self.portrait_fullscreen()
                },
                move || {
                    stage_side(true)
                        .map(crate::kit::transition::fade(150.))
                        .child(
                            floating_pill_button(
                                ctx,
                                tokens::icons::UNLOCK,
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
                        && self.is_fullscreen()
                        && !self.portrait_fullscreen()
                        && !self.audio_only()
                },
                move || {
                    stage_side(false)
                        .map(crate::kit::transition::fade(150.))
                        .gap(px(tokens::space::SM))
                        .child(
                            floating_pill_button(
                                ctx,
                                ROTATE,
                                "切换横竖屏",
                                move || focused(Tool::Rotate),
                                move || touch(Tool::Rotate),
                            )
                            .test_id("rotate-screen"),
                        )
                        .child(orientation_lock_button(
                            ctx,
                            move || focused(Tool::OrientationLock),
                            move || self.shell.orientation_locked(),
                            move || touch(Tool::OrientationLock),
                        ))
                },
            ))
            .child(self.resume_button())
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

    pub(super) fn touch_top_bar(self, bar: Memo<Toolbar>, drawers: impl IntoElement) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move |t: Tool| self.tool.get() == Some(t);
        let touch = move |t: Tool| {
            self.shell.note_touch_input();
            self.tool.set(None);
            self.activate(t);
        };
        let is_full = move || self.is_fullscreen();
        let inset = move |left| {
            let insets = ctx.get().playback_hud_insets();
            px(if !is_full() {
                tokens::space::XS
            } else if left {
                insets.left
            } else {
                insets.right
            })
        };
        let left = move || inset(true);
        let right = move || inset(false);

        view()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .pt(move || {
                px(if is_full() {
                    ctx.get().playback_hud_insets().top
                } else {
                    0.
                })
            })
            .pointer_events(PointerEvents::BoxNone)
            .child(dynamic(move || {
                let height = if is_full() {
                    68. + ctx.get().safe_area.top
                } else {
                    68.
                };
                top_scrim(height)
            }))
            .child(
                hud_bar_container(ctx, false)
                    .pl(left)
                    .pr(right)
                    // Fullscreen: Exit Fullscreen + Title
                    .child(when(is_full, move || {
                        view()
                            .flex_1()
                            .min_w_0()
                            .flex_row()
                            .items_center()
                            .gap(px(tokens::space::SM))
                            .pr(px(16.))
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
                    .child(when(
                        move || {
                            !is_full()
                                && !self.is_theater()
                                && (self.shell.family == UiFamily::Phone
                                    || !ctx.get().detail_two_pane())
                        },
                        move || {
                            hud_icon_button(
                                ctx,
                                BACK,
                                "返回",
                                || false,
                                || false,
                                move || {
                                    self.shell.note_touch_input();
                                    self.trigger_exit_detail();
                                },
                            )
                            .test_id("player-floating-back")
                        },
                    ))
                    // Spacer when inline so right-cluster stays flush right
                    .child(when(
                        move || !is_full(),
                        || view().flex_1().pointer_events(PointerEvents::None),
                    ))
                    .child(self.access_badge())
                    .child(self.shell.sleep.badge(ctx))
                    .child(when(
                        move || {
                            is_full()
                                && self.shell.policy().is_tablet()
                                && self.width.get() >= 660.
                                && self.reactions.get().is_some()
                        },
                        move || {
                            hud_icon_button(
                                ctx,
                                MORE_HORIZ,
                                "视频互动",
                                || false,
                                || false,
                                move || {
                                    if let Some(open) = self.reactions.get() {
                                        open();
                                    }
                                },
                            )
                            .test_id("player-reactions")
                        },
                    ))
                    .child(drawers)
                    .child(when(
                        move || {
                            ctx.get().is_tablet()
                                && !ctx.get().detail_two_pane()
                                && !is_full()
                                && !self.is_theater()
                                && !self.audio_only()
                                && self.theater_toggle.get().is_some()
                        },
                        move || {
                            hud_icon_button(
                                ctx,
                                MEDIA_VIDEO,
                                "影院模式",
                                || false,
                                || false,
                                move || {
                                    self.shell.note_touch_input();
                                    if let Some(toggle) = self.theater_toggle.get() {
                                        toggle();
                                    }
                                },
                            )
                            .test_id("detail-theater")
                        },
                    ))
                    .child(when(
                        move || !bar.get().visible(Tool::Sound) && self.silent(),
                        move || {
                            hud_icon_button(
                                ctx,
                                MUTE,
                                "取消静音",
                                || false,
                                || true,
                                move || touch(Tool::Sound),
                            )
                            .test_id("player-unmute")
                        },
                    ))
                    .child(when(
                        move || self.shell.background_audio && self.audio_only(),
                        move || self.background_button(),
                    ))
                    .child(when(
                        move || {
                            self.shell.pip
                                && !self.audio_only()
                                && (!self.shell.policy().is_tablet()
                                    || is_full()
                                    || self.width.get() < COMPACT_WIDTH)
                        },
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
}
