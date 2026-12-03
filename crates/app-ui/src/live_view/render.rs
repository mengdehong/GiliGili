use app_core::messages::{ShareCard, ShareSource};
use gpui_kit::component::button::Button;
use gpui_kit::{
    Anchor, App, ClipboardItem, Context, Div, FontWeight, MouseButton, Render, ScrollEvent, Window,
    component::{Disableable, popover::Popover},
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    ShareMessage,
    detail::{
        FITS,
        input::{FullscreenMode, PressedKeys},
        pip::{
            PipAction, PipContent, PipControls, PipKeyResult, PipPlayback, PipSource, PlayerWindow,
            render_frame,
        },
    },
    preferences::media::{LiveDisplay, MediaChange, SuperChatDisplay},
    shortcuts::{Shortcut, ShortcutBindings},
    ui::{
        self, Palette, player,
        split::{HandleEdge, horizontal_split_handle},
        theme::player as color,
    },
    volume_control,
};

use super::{AvailableStreams, CdnChoice, LiveView, Panel, Phase, State};

impl Render for LiveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fullscreen = self.is_player_fullscreen(window);
        let palette = if fullscreen {
            Palette::DARK
        } else {
            self.palette
        };
        let root = div()
            .id("live-room")
            .track_focus(&self.focus)
            .on_key_down(
                cx.listener(|view, event: &gpui_kit::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "tab"
                        && view.is_player_fullscreen(window)
                        && !view.controls_visible
                        && !view.controls_locked
                    {
                        view.show_controls(window, cx);
                        let shift = event.keystroke.modifiers.shift;
                        window.on_next_frame(move |window, cx| {
                            if shift {
                                window.focus_prev(cx);
                            } else {
                                window.focus_next(cx);
                            }
                        });
                        cx.stop_propagation();
                        return;
                    }
                    if !view.focus.is_focused(window) || view.player_window.in_pip() {
                        return;
                    }
                    let Some(shortcut) = ShortcutBindings::resolve(&event.keystroke, cx) else {
                        return;
                    };
                    if !view.pressed_keys.accept(event, shortcut, cx)
                        || view.playback_key(shortcut, window, cx)
                    {
                        cx.stop_propagation();
                    }
                }),
            )
            .on_key_up(cx.listener(|view, event, _, cx| {
                if view.pressed_keys.release(event) {
                    cx.stop_propagation();
                }
            }))
            .flex_1()
            .min_h_0();
        if fullscreen {
            let viewport = window.viewport_size();
            let available = [f32::from(viewport.width), f32::from(viewport.height)];
            let show =
                !self.controls_locked && (self.controls_visible || self.keep_controls(window, cx));
            let keyboard = window.last_input_was_keyboard()
                && window.focused(cx).is_some_and(|focus| focus != self.focus);
            let fade = player::presence("live-controls", show, keyboard, window, cx);
            return root
                .relative()
                .overflow_hidden()
                .bg(rgb(color::CANVAS))
                .on_mouse_move(cx.listener(|view, _, window, cx| view.show_controls(window, cx)))
                .child(self.interactive_stage(available, true, window, cx))
                .children(self.hint.render(window, cx))
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .when(fade.should_render(), |overlay| {
                            overlay.child(
                                div()
                                    .id("live-fullscreen-controls")
                                    .opacity(fade.progress)
                                    .on_hover(cx.listener(|view, hovered, window, cx| {
                                        view.controls_hovered = *hovered;
                                        view.show_controls(window, cx);
                                    }))
                                    .child(
                                        div()
                                            .id("live-fullscreen-options")
                                            .max_h(viewport.height * 0.55)
                                            .overflow_y_scroll()
                                            .children(self.playback_panel(palette, cx)),
                                    )
                                    .child(self.controls(true, palette, cx)),
                            )
                        })
                        .when(self.controls_locked, |overlay| {
                            overlay.child(
                                div().flex().justify_end().p_2().child(
                                    player::text_button("live-unlock-controls", "解锁控件", cx)
                                        .on_click(cx.listener(|view, _, window, cx| {
                                            view.toggle_control_lock(window, cx)
                                        })),
                                ),
                            )
                        }),
                )
                .into_any_element();
        }

        let scale = cx.global::<crate::CurrentSettings>().0.scale();
        let inset = crate::navigation::chrome::INSET * scale;
        let layout = player::MediaLayout::Live;
        let (player_width, sidebar) = layout.columns(self.width, scale, self.chat_width);
        let stage_height = if sidebar.is_some() {
            player_width * 9. / 16.
        } else {
            (player_width * 9. / 16.)
                .min(self.height * 0.5)
                .min((self.height - 280.).max(140.))
        };
        let chat_height = if sidebar.is_some() {
            (self.height - 2. * inset).max(240.)
        } else {
            (self.height - stage_height - player::LIVE_STRIP - 2. * inset - 58.).max(180.)
        };
        let pip = self.player_window.in_pip();
        let status = match &self.state {
            State::Offline => Some(("未开播", None)),
            State::Active(_) => Some(("直播中", Some(palette.danger))),
            _ => None,
        };
        let main = div()
            .w(px(player_width))
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .max_w_full()
                            .text_size(px(20.))
                            .line_height(px(30.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.title()),
                    )
                    .children(status.map(|(label, tone)| ui::badge(palette, label, tone, false)))
                    .child(self.rank_button(cx)),
            )
            .child(
                div()
                    .when(pip, |content| {
                        content.child(self.player_window.placeholder(cx))
                    })
                    .when(!pip, |content| {
                        content
                            .child(self.interactive_stage(
                                [player_width, stage_height],
                                false,
                                window,
                                cx,
                            ))
                            .child(self.controls(false, palette, cx))
                    })
                    .children(self.playback_panel(palette, cx))
                    .children(self.player_window.notice(palette)),
            )
            .children(self.super_chat_list(cx));
        let chat = self.chat_panel(
            sidebar.unwrap_or(player_width),
            chat_height,
            sidebar.is_some(),
            cx,
        );
        let chat = chat.when_some(sidebar, |chat, width| {
            chat.relative().child(horizontal_split_handle(
                "live-chat-split",
                px(width),
                HandleEdge::Leading,
                window,
                cx,
                move |view: &mut Self, width, _, cx| {
                    if layout.resize_sidebar(view.width, scale, *width, &mut view.chat_width) {
                        cx.notify();
                    }
                },
            ))
        });
        root.px(px(inset))
            .py(px(inset))
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap(px(inset))
                    .when(sidebar.is_none(), |content| content.flex_col().gap_3())
                    .child(main)
                    .child(chat),
            )
            .map(|content| ui::scroll_area(&self.scroll, content))
            .into_any_element()
    }
}

impl LiveView {
    fn interactive_stage(
        &self,
        available: [f32; 2],
        fullscreen: bool,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        self.stage(available, fullscreen, window)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _, window, cx| {
                    window.focus(&view.focus, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|view, _, window, cx| {
                    if !view.audio_only {
                        view.change_fullscreen(FullscreenMode::InApp, window, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|view, _, window, cx| {
                    if !view.audio_only {
                        view.toggle_fullscreen(window, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .on_scroll(cx.listener(move |view, event: &ScrollEvent, window, cx| {
                if event.source.is_trackpad() {
                    window.prevent_default();
                }
                if view.player_scroll(event, available, window, cx) {
                    cx.stop_propagation();
                }
            }))
    }

    fn stage(&self, available: [f32; 2], fullscreen: bool, window: &mut Window) -> Div {
        let active = self.active();
        let waiting = match &self.state {
            State::Idle | State::Loading { retry: 0, .. } => Some("正在获取直播地址…"),
            State::Loading { .. } => Some("正在重新连接…"),
            State::Active(active) => match active.status.phase {
                Phase::Loading => Some("正在加载直播…"),
                Phase::Buffering => Some("正在缓冲…"),
                _ => None,
            },
            _ => None,
        };
        let status = match &self.state {
            State::Offline => Some(ui::status(
                Palette::DARK,
                ui::Notice::Empty,
                "直播间未开播",
                Some("主播开播后可在这里观看。"),
            )),
            State::Failed(error) => Some(ui::status(
                Palette::DARK,
                ui::Notice::Error,
                "无法播放直播",
                Some(&error.to_string()),
            )),
            State::Active(active) if self.audio_only && waiting.is_none() => Some(ui::notice(
                Palette::DARK,
                if active.paused {
                    "直播音频已暂停"
                } else {
                    "正在播放直播音频"
                },
                None,
            )),
            _ => None,
        };
        div()
            .relative()
            .w(px(available[0]))
            .h(px(available[1]))
            .overflow_hidden()
            .bg(rgb(color::CANVAS))
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(active.filter(|_| !self.audio_only).map(|active| {
                        render_frame(
                            active.player.as_ref(),
                            self.fit,
                            active.status.display_size,
                            &self.frame,
                            available,
                            window.scale_factor(),
                        )
                        .0
                    })),
            )
            .children(waiting.map(player::Waiting))
            .children(status.map(|status| div().absolute().inset_0().child(status.size_full())))
            .children(
                (active.is_some() && !self.audio_only)
                    .then(|| div().absolute().inset_0().children(self.danmaku_overlay())),
            )
            .children(
                fullscreen
                    .then(|| self.fullscreen_super_chat(available[0]))
                    .flatten(),
            )
    }

    fn controls(&self, fullscreen: bool, palette: Palette, cx: &Context<Self>) -> Div {
        let active = self.active();
        let playing = active.is_some_and(|active| !active.paused);
        let weak = cx.weak_entity();
        player::strip(player::LIVE_STRIP, fullscreen)
            .flex_row()
            .items_center()
            .gap_1()
            .px_3()
            .child(
                player::icon_button(
                    "live-play-toggle",
                    if playing { "pause" } else { "play" },
                    if playing { "暂停" } else { "播放" },
                    cx,
                )
                .disabled(active.is_none())
                .on_click(cx.listener(|view, _, window, cx| {
                    view.toggle_pause(cx);
                    view.show_controls(window, cx);
                })),
            )
            .child(volume_control::popover(
                self.player_volume(),
                &self.volume_slider,
                Self::toggle_player_mute,
                cx,
            ))
            .child(
                player::icon_button(
                    "live-toggle-danmaku",
                    "chat-lines",
                    if self.prefs.live_display.danmaku {
                        "关闭弹幕"
                    } else {
                        "开启弹幕"
                    },
                    cx,
                )
                .on_click(cx.listener(|view, _, _, cx| view.toggle_danmaku(cx))),
            )
            .child(div().flex_1())
            .children(self.streams.as_ref().map(|_| {
                player::text_button("live-stream", "线路与清晰度", cx).on_click(cx.listener(
                    |view, _, window, cx| {
                        view.panel = (view.panel != Some(Panel::Stream)).then_some(Panel::Stream);
                        view.show_controls(window, cx);
                        cx.notify();
                    },
                ))
            }))
            .child(
                Popover::new("live-more")
                    .anchor(Anchor::BottomRight)
                    .trigger(player::icon_button(
                        "live-more-trigger",
                        "more-horiz",
                        "更多直播操作",
                        cx,
                    ))
                    .content(move |_, _, cx| {
                        weak.update(cx, |view, cx| view.more_controls(fullscreen, palette, cx))
                            .unwrap_or_else(|_| div())
                    }),
            )
            .when(!self.audio_only, |row| {
                row.child(
                    player::icon_button(
                        "live-fullscreen",
                        if fullscreen { "collapse" } else { "expand" },
                        if fullscreen { "退出全屏" } else { "全屏" },
                        cx,
                    )
                    .track_focus(&self.fullscreen_button_focus)
                    .on_click(
                        cx.listener(|view, _, window, cx| view.toggle_fullscreen(window, cx)),
                    ),
                )
            })
    }

    fn more_controls(&self, fullscreen: bool, palette: Palette, cx: &Context<Self>) -> Div {
        let active = self.active();
        let buttons = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                ui::button("refresh-live", "刷新直播", false)
                    .on_click(cx.listener(|view, _, window, cx| view.load(window, cx))),
            )
            .children(self.has_notice().then(|| {
                ui::button("dismiss-live-notice", "关闭提示", false)
                    .on_click(cx.listener(|view, _, _, cx| view.dismiss_notice(cx)))
            }))
            .children((active.is_some() || self.audio_only).then(|| {
                ui::button("live-audio", "仅播放音频", self.audio_only).on_click(cx.listener(
                    |view, _, window, cx| {
                        view.audio_only = !view.audio_only;
                        if view.audio_only && view.is_player_fullscreen(window) {
                            view.toggle_fullscreen(window, cx);
                        }
                        view.load(window, cx);
                    },
                ))
            }))
            .children(active.map(|_| {
                self.panel_button(Panel::Picture, "live-picture", "画面比例", palette, cx)
            }))
            .children(fullscreen.then(|| {
                ui::button("live-lock-controls", "锁定控件", false).on_click(
                    cx.listener(|view, _, window, cx| view.toggle_control_lock(window, cx)),
                )
            }))
            .children(
                (!fullscreen && active.is_some() && !self.audio_only).then(|| {
                    ui::button("live-pip", "画中画", false).on_click(
                        cx.listener(|view, _, window, cx| view.player_window.enter(window, cx)),
                    )
                }),
            )
            .child(self.panel_button(Panel::Display, "live-display", "显示设置", palette, cx))
            .child(self.panel_button(
                Panel::Timer,
                "live-timer",
                &self.timer.read(cx).label(),
                palette,
                cx,
            ))
            .children(
                active
                    .map(|_| self.panel_button(Panel::Info, "live-info", "播放信息", palette, cx)),
            )
            .child(self.panel_button(Panel::Share, "live-share", "分享", palette, cx));
        #[cfg(target_os = "linux")]
        let buttons = buttons.children(
            (active.is_some() || self.media_notification.is_some()).then(|| {
                ui::button(
                    "live-notification",
                    "媒体通知",
                    self.media_notification.is_some(),
                )
                .on_click(
                    cx.listener(|view, _, window, cx| view.toggle_media_notification(window, cx)),
                )
            }),
        );
        buttons.w(px(276.)).p_1()
    }

    fn playback_panel(&self, palette: Palette, cx: &Context<Self>) -> Option<Div> {
        if self.panel.is_none() && self.feedback.is_none() {
            return None;
        }
        Some(
            div()
                .p_3()
                .bg(rgb(palette.popover))
                .text_color(rgb(palette.ink))
                .flex()
                .flex_col()
                .gap_2()
                .children(match self.panel {
                    Some(Panel::Stream) => self
                        .streams
                        .as_ref()
                        .map(|streams| self.stream_panel(streams, palette, cx)),
                    Some(Panel::Picture) => Some(self.picture_panel(palette, cx)),
                    Some(Panel::Display) => Some(self.display_panel(palette, cx)),
                    Some(Panel::Timer) => Some(div().child(self.timer.clone())),
                    Some(Panel::Info) => Some(self.info_panel(palette)),
                    Some(Panel::Share) => Some(self.share_panel(palette, cx)),
                    None => None,
                })
                .children(self.feedback.clone().map(|message| {
                    div()
                        .text_sm()
                        .text_color(rgb(palette.muted))
                        .child(message)
                })),
        )
    }

    fn panel_button(
        &self,
        panel: Panel,
        id: &'static str,
        label: &str,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Button {
        ui::button(id, label, self.panel == Some(panel)).on_click(cx.listener(
            move |view, _, _, cx| {
                view.panel = (view.panel != Some(panel)).then_some(panel);
                if view.panel == Some(Panel::Timer) {
                    view.timer
                        .update(cx, |timer, cx| timer.set_layout(palette, true, cx));
                }
                cx.notify();
            },
        ))
    }

    fn stream_panel(
        &self,
        streams: &AvailableStreams,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let preferred = self.selected_host();
        let current = self
            .active()
            .and_then(|active| active.status.info.as_ref())
            .and_then(|info| info.video_cdn.as_deref().or(info.audio_cdn.as_deref()));
        let quality = streams.qualities.iter().map(|(code, label)| {
            let code = *code;
            ui::button(
                ("live-quality", code as usize),
                label,
                streams.quality == code,
            )
            .on_click(cx.listener(move |view, _, window, cx| {
                view.quality = Some(code);
                view.load(window, cx);
            }))
        });
        let hosts = std::iter::once(None)
            .chain(streams.hosts.iter().map(String::as_str).map(Some))
            .enumerate()
            .map(|(index, host)| {
                let button = ui::button(
                    ("live-line", index),
                    host.unwrap_or("自动"),
                    host == preferred,
                );
                let host = host.map(str::to_owned);
                button.on_click(cx.listener(move |view, _, window, cx| {
                    view.cdn = host.clone().map_or(CdnChoice::Automatic, CdnChoice::Host);
                    view.load(window, cx);
                }))
            });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child("清晰度")
                    .children(quality),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child("播放线路")
                    .children(hosts),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(palette.muted))
                            .child(format!(
                                "当前线路 {} · 默认 {}",
                                current.unwrap_or("未连接"),
                                self.prefs.live_cdn.as_deref().unwrap_or("自动"),
                            )),
                    )
                    .child(
                        ui::button("default-live-line", "将所选线路设为默认", false).on_click(
                            cx.listener(|view, _, _, cx| {
                                view.prefs.live_cdn = view.selected_host().map(str::to_owned);
                                cx.emit(MediaChange::LiveCdn(view.prefs.live_cdn.clone()));
                                cx.notify();
                            }),
                        ),
                    ),
            )
    }

    fn picture_panel(&self, _palette: Palette, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .children(FITS.map(|(fit, label)| {
                ui::button(("live-fit", fit as usize), label, fit == self.fit).on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.fit = fit;
                        cx.notify();
                    }),
                )
            }))
    }

    fn display_panel(&self, palette: Palette, cx: &Context<Self>) -> Div {
        let prefs = self.prefs.live_display;
        let values = |id: &'static str,
                      label: &'static str,
                      suffix: &'static str,
                      current: u16,
                      choices: [u16; 4],
                      set: fn(&mut LiveDisplay, u16)| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(label)
                .children(choices.map(|value| {
                    ui::button(
                        (id, value as usize),
                        &format!("{value}{suffix}"),
                        value == current,
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.edit_display(|prefs| set(prefs, value), cx)
                    }))
                }))
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(self.message_error().map(|error| {
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(error.to_owned())
            }))
            .child(values(
                "live-dm-opacity",
                "弹幕不透明度",
                "%",
                prefs.danmaku_opacity,
                [25, 50, 80, 100],
                |prefs, value| prefs.danmaku_opacity = value,
            ))
            .child(values(
                "live-dm-size",
                "弹幕字号",
                "",
                prefs.danmaku_size,
                [16, 22, 28, 34],
                |prefs, value| prefs.danmaku_size = value,
            ))
            .child(values(
                "live-dm-area",
                "弹幕显示区域",
                "%",
                prefs.danmaku_area,
                [25, 50, 75, 100],
                |prefs, value| prefs.danmaku_area = value,
            ))
            .child(values(
                "live-dm-duration",
                "弹幕滚动时长",
                " 秒",
                prefs.danmaku_duration,
                [4, 7, 10, 14],
                |prefs, value| prefs.danmaku_duration = value,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child("SuperChat")
                    .children(SuperChatDisplay::ALL.map(|(mode, label)| {
                        ui::button(
                            ("superchat-mode", mode as usize),
                            label,
                            prefs.super_chat == mode,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit_display(|prefs| prefs.super_chat = mode, cx)
                        }))
                    }))
                    .child(
                        ui::button(
                            "superchat-fullscreen",
                            "全屏显示",
                            prefs.super_chat_fullscreen,
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.edit_display(
                                |prefs| {
                                    prefs.super_chat_fullscreen = !prefs.super_chat_fullscreen;
                                },
                                cx,
                            )
                        })),
                    ),
            )
            .child(values(
                "superchat-width",
                "SuperChat 全屏宽度",
                "",
                prefs.super_chat_width,
                [200, 280, 360, 420],
                |prefs, value| prefs.super_chat_width = value,
            ))
            .child(values(
                "superchat-opacity",
                "SuperChat 全屏不透明度",
                "%",
                prefs.super_chat_opacity,
                [30, 60, 90, 100],
                |prefs, value| prefs.super_chat_opacity = value,
            ))
            .child(values(
                "superchat-scale",
                "SuperChat 缩放",
                "%",
                prefs.super_chat_scale,
                [75, 100, 125, 150],
                |prefs, value| prefs.super_chat_scale = value,
            ))
    }

    fn info_panel(&self, palette: Palette) -> Div {
        let info = div()
            .flex()
            .flex_col()
            .gap_1()
            .text_sm()
            .text_color(rgb(palette.muted));
        let Some(info_data) = self.active().and_then(|active| active.status.info.as_ref()) else {
            return info.child("正在读取播放信息…");
        };
        info.children(
            info_data
                .resolution
                .map(|[width, height]| format!("视频分辨率 {width} × {height}")),
        )
        .child(format!(
            "解码 {} · 音视频同步 {}",
            info_data.hwdec,
            info_data.sync.as_deref().unwrap_or("未报告")
        ))
        .children(
            info_data
                .buffer
                .map(|buffer| format!("缓冲 {} MiB · {} 秒", buffer.mib, buffer.seconds)),
        )
        .children(
            info_data
                .video_cdn
                .as_ref()
                .map(|host| format!("视频 CDN {host}")),
        )
        .children(
            info_data
                .audio_cdn
                .as_ref()
                .map(|host| format!("音频 CDN {host}")),
        )
        .children(info_data.tracks.iter().cloned())
    }

    fn share_panel(&self, palette: Palette, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.muted))
                    .child(self.url()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        ui::button("copy-live-link", "复制直播间链接", true).on_click(cx.listener(
                            |view, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(view.url()));
                                view.feedback = Some("已复制直播间链接。".into());
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        ui::button("open-live-browser", "在浏览器中打开", false).on_click(
                            cx.listener(|view, _, _, cx| {
                                cx.open_url(&view.url());
                            }),
                        ),
                    )
                    .child(
                        ui::button("share-live-text", "复制分享文案", false).on_click(cx.listener(
                            |view, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(format!(
                                    "{}\n{}",
                                    view.title(),
                                    view.url()
                                )));
                                view.feedback = Some("已复制分享文案。".into());
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        ui::button("share-live-message", "分享至站内私信", false).on_click(
                            cx.listener(|view, _, window, cx| {
                                let card = ShareCard {
                                    title: view.title(),
                                    description: String::new(),
                                    cover: view.info.as_ref().and_then(|info| info.cover.clone()),
                                    url: view.url(),
                                    source: ShareSource::Live,
                                };
                                window.dispatch_action(Box::new(ShareMessage(card)), cx);
                            }),
                        ),
                    ),
            )
    }
}

impl PipSource for LiveView {
    fn pip_activated(&self, window: &Window, cx: &mut Context<Self>) {
        self.focus_player(window, cx);
    }

    fn pip_window(&self) -> &PlayerWindow<Self> {
        &self.player_window
    }

    fn pip_window_mut(&mut self) -> &mut PlayerWindow<Self> {
        &mut self.player_window
    }

    fn pip_focus(&self) -> &gpui_kit::FocusHandle {
        &self.focus
    }

    fn pip_display_size(&self, cx: &App) -> Option<[u32; 2]> {
        let active = self.active()?;
        self.frame.read(cx).current.as_ref()?;
        Some(active.status.display_size.unwrap_or([16, 9]))
    }

    fn pip_content(&self, available: [f32; 2], window: &mut Window, _: &App) -> PipContent {
        let playback = match &self.state {
            State::Active(active) if active.paused => Some(PipPlayback::Paused),
            State::Active(_) => Some(PipPlayback::Playing),
            _ if self.has_notice() => Some(PipPlayback::Notice),
            _ => None,
        };
        PipContent {
            stage: self.stage(available, false, window),
            controls: PipControls::Live {
                playback,
                danmaku: self.prefs.live_display.danmaku,
            },
        }
    }

    fn pip_action(&mut self, action: PipAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            PipAction::PlayPause => self.toggle_pause(cx),
            PipAction::Refresh => self.load(window, cx),
            PipAction::ToggleDanmaku => self.toggle_danmaku(cx),
            PipAction::Dismiss => self.dismiss_notice(cx),
        }
    }

    fn pip_fullscreen(&self, window: &Window) -> bool {
        self.is_player_fullscreen(window)
    }

    fn pip_keys(&mut self) -> &mut PressedKeys {
        &mut self.pressed_keys
    }

    fn pip_key_down(
        &mut self,
        shortcut: Shortcut,
        _: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PipKeyResult {
        if self.playback_key(shortcut, window, cx) {
            PipKeyResult::Handled
        } else {
            PipKeyResult::Ignored
        }
    }

    fn pip_scroll(
        &mut self,
        event: &gpui_kit::ScrollEvent,
        size: [f32; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.player_scroll(event, size, window, cx)
    }
}
