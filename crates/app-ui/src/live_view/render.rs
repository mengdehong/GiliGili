use app_core::messages::{ShareCard, ShareSource};
use gpui_kit::{
    App, ClipboardItem, Context, Div, FontWeight, MouseButton, Render, Stateful, Window, div,
    prelude::*, px, rgb,
};

use crate::{
    Back, ShareMessage,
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
    ui::{self, Palette},
    volume_control,
};

use super::{AvailableStreams, CdnChoice, LiveView, Panel, Phase, State};

const STAGE: u32 = 0x0e121a;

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
            .on_key_down(cx.listener(|view, event: &gpui_kit::KeyDownEvent, window, cx| {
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
            }))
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
            return root
                .relative()
                .overflow_hidden()
                .bg(rgb(STAGE))
                .child(self.interactive_stage(available, true, window, cx))
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .max_h(px((available[1] * 0.65).max(1.)))
                        .child(
                            div()
                                .id("live-fullscreen-controls")
                                .max_h_full()
                                .overflow_y_scroll()
                                .bg(rgb(palette.surface))
                                .text_color(rgb(palette.ink))
                                .when(self.controls_locked, |panel| {
                                    panel.child(div().flex().justify_end().p_2().child(
                                        ui::button(palette, "live-unlock-controls", "解锁控件", false)
                                            .on_click(cx.listener(|view, _, window, cx| view.toggle_control_lock(window, cx))),
                                    ))
                                })
                                .when(!self.controls_locked, |panel| panel.child(self.controls(true, palette, cx))),
                        ),
                );
        }

        let width = (self.width - 40.).clamp(1., 1380.);
        let side_by_side = width >= 820.;
        let chat_width = if side_by_side { 342. } else { width };
        let player_width = if side_by_side {
            width - chat_width - 12.
        } else {
            width
        };
        let pip = self.player_window.in_pip();
        root.overflow_y_scroll().track_scroll(&self.scroll).px_5().py_4().child(
            div()
                .w(px(width))
                .mx_auto()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .text_xl()
                                .font_weight(FontWeight::SEMIBOLD)
                                .line_clamp(2)
                                .child(self.title()),
                        )
                        .child(self.rank_button(cx))
                        .child(
                            ui::button(palette, "leave-live", "退出直播间", false).on_click(
                                |_, window, cx| window.dispatch_action(Box::new(Back), cx),
                            ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .when(!side_by_side, |content| content.flex_col())
                        .gap_3()
                        .items_start()
                        .child(
                            div()
                                .w(px(player_width))
                                .rounded_lg()
                                .border_1()
                                .border_color(rgb(palette.border))
                                .bg(rgb(palette.surface))
                                .overflow_hidden()
                                .when(pip, |content| {
                                    content.child(self.player_window.placeholder(palette, cx))
                                })
                                .when(!pip, |content| {
                                    content
                                        .child(self.interactive_stage(
                                            [player_width, player_width * 9. / 16.],
                                            false,
                                            window,
                                            cx,
                                        ))
                                        .child(self.controls(false, palette, cx))
                                })
                                .children(self.player_window.notice(palette)),
                        )
                        .child(self.chat_panel(chat_width, cx)),
                )
                .children(self.super_chat_list(cx)),
        )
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
            .on_mouse_down(MouseButton::Left, cx.listener(|view, _, window, cx| {
                window.focus(&view.focus, cx);
            }))
            .on_mouse_up(MouseButton::Right, cx.listener(|view, _, window, cx| {
                if !view.audio_only {
                    view.change_fullscreen(FullscreenMode::InApp, window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_up(MouseButton::Middle, cx.listener(|view, _, window, cx| {
                if !view.audio_only {
                    view.toggle_fullscreen(window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_scroll(cx.listener(move |view, event, window, cx| {
                if view.player_scroll(event, available, window, cx) {
                    cx.stop_propagation();
                }
            }))
    }

    fn stage(&self, available: [f32; 2], fullscreen: bool, window: &mut Window) -> Div {
        let active = self.active();
        let label = match &self.state {
            State::Idle | State::Loading { retry: 0, .. } => Some("正在获取直播地址…".to_owned()),
            State::Loading { .. } => Some("直播连接中断，正在重新连接…".to_owned()),
            State::Offline => Some("此直播间当前未开播。".to_owned()),
            State::Failed(error) => Some(format!("无法播放直播\n{error}")),
            State::Dismissed => None,
            State::Active(active) => match active.status.phase {
                Phase::Loading => Some("正在加载直播…".into()),
                Phase::Buffering => Some("正在缓冲…".into()),
                _ if self.audio_only && active.paused => Some("直播音频已暂停".into()),
                _ if self.audio_only => Some("正在播放直播音频".into()),
                _ => None,
            },
        };
        div()
            .relative()
            .w(px(available[0]))
            .h(px(available[1]))
            .overflow_hidden()
            .bg(rgb(STAGE))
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
                        ).0
                    })),
            )
            .children(label.map(|label| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_3()
                    .text_color(rgb(0xffffff))
                    .text_center()
                    .child(label)
            }))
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
        let buttons = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .children(active.map(|active| {
                ui::button(
                    palette,
                    "live-pause",
                    if active.paused { "播放" } else { "暂停" },
                    true,
                )
                .on_click(cx.listener(|view, _, _, cx| view.toggle_pause(cx)))
            }))
            .child(
                ui::button(palette, "refresh-live", "刷新直播", false)
                    .on_click(cx.listener(|view, _, window, cx| view.load(window, cx))),
            )
            .children(self.has_notice().then(|| {
                ui::button(palette, "dismiss-live-notice", "关闭提示", false)
                    .on_click(cx.listener(|view, _, _, cx| view.dismiss_notice(cx)))
            }))
            .children(
                active.map(|_| {
                    volume_control::render(self.player_volume(), &self.volume_slider, palette)
                }),
            )
            .children(self.streams.as_ref().map(|_| {
                self.panel_button(Panel::Stream, "live-stream", "清晰度与线路", palette, cx)
            }))
            .children((active.is_some() || self.audio_only).then(|| {
                ui::button(palette, "live-audio", "仅播放音频", self.audio_only).on_click(
                    cx.listener(|view, _, window, cx| {
                        view.audio_only = !view.audio_only;
                        if view.audio_only && view.is_player_fullscreen(window) {
                            view.toggle_fullscreen(window, cx);
                        }
                        view.load(window, cx);
                    }),
                )
            }))
            .children(active.map(|_| {
                self.panel_button(Panel::Picture, "live-picture", "画面比例", palette, cx)
            }))
            .children((fullscreen || active.is_some() && !self.audio_only).then(|| {
                ui::button(
                    palette,
                    "live-fullscreen",
                    if fullscreen { "退出全屏" } else { "全屏" },
                    false,
                )
                .on_click(cx.listener(|view, _, window, cx| view.toggle_fullscreen(window, cx)))
            }))
            .children(fullscreen.then(|| {
                ui::button(palette, "live-lock-controls", "锁定控件", false)
                    .on_click(cx.listener(|view, _, window, cx| view.toggle_control_lock(window, cx)))
            }))
            .children(
                (!fullscreen && active.is_some() && !self.audio_only).then(|| {
                    ui::button(palette, "live-pip", "画中画", false).on_click(
                        cx.listener(|view, _, window, cx| view.player_window.enter(window, cx)),
                    )
                }),
            )
            .child(
                ui::button(
                    palette,
                    "live-danmaku",
                    if self.prefs.live_display.danmaku {
                        "关闭弹幕"
                    } else {
                        "开启弹幕"
                    },
                    self.prefs.live_display.danmaku,
                )
                .on_click(cx.listener(|view, _, _, cx| view.toggle_danmaku(cx))),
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
                    palette,
                    "live-notification",
                    "媒体通知",
                    self.media_notification.is_some(),
                )
                .on_click(
                    cx.listener(|view, _, window, cx| view.toggle_media_notification(window, cx)),
                )
            }),
        );
        div()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(buttons)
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
            }))
    }

    fn panel_button(
        &self,
        panel: Panel,
        id: &'static str,
        label: &str,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        ui::button(palette, id, label, self.panel == Some(panel)).on_click(cx.listener(
            move |view, _, _, cx| {
                view.panel = (view.panel != Some(panel)).then_some(panel);
                if view.panel == Some(Panel::Timer) {
                    view.timer.update(cx, |timer, cx| timer.set_layout(palette, true, cx));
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
                palette,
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
                    palette,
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
                        ui::button(palette, "default-live-line", "将所选线路设为默认", false)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.prefs.live_cdn = view.selected_host().map(str::to_owned);
                                cx.emit(MediaChange::LiveCdn(view.prefs.live_cdn.clone()));
                                cx.notify();
                            })),
                    ),
            )
    }

    fn picture_panel(&self, palette: Palette, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .children(FITS.map(|(fit, label)| {
                ui::button(palette, ("live-fit", fit as usize), label, fit == self.fit).on_click(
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
                        palette,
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
                            palette,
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
                            palette,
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
                        ui::button(palette, "copy-live-link", "复制直播间链接", true).on_click(
                            cx.listener(|view, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(view.url()));
                                view.feedback = Some("已复制直播间链接。".into());
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        ui::button(palette, "open-live-browser", "在浏览器中打开", false).on_click(
                            cx.listener(|view, _, _, cx| {
                                cx.open_url(&view.url());
                            }),
                        ),
                    )
                    .child(
                        ui::button(palette, "share-live-text", "复制分享文案", false).on_click(
                            cx.listener(|view, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(format!(
                                    "{}\n{}",
                                    view.title(),
                                    view.url()
                                )));
                                view.feedback = Some("已复制分享文案。".into());
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        ui::button(palette, "share-live-message", "分享至站内私信", false)
                            .on_click(cx.listener(|view, _, window, cx| {
                                let card = ShareCard {
                                    title: view.title(),
                                    description: String::new(),
                                    cover: view.info.as_ref().and_then(|info| info.cover.clone()),
                                    url: view.url(),
                                    source: ShareSource::Live,
                                };
                                window.dispatch_action(Box::new(ShareMessage(card)), cx);
                            })),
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
        self.frame.read(cx).image.as_ref()?;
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
