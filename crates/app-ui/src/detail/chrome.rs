use gpui_kit::{
    Anchor, Context, Div, SharedString, Window,
    component::{
        ActiveTheme, Disableable, Icon, Selectable, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        kbd::Kbd,
        popover::Popover,
        slider::Slider,
    },
    div, linear_color_stop, linear_gradient,
    prelude::*,
    px, relative, rgb,
};
use media_core::playback::{Phase, Status};

use crate::{
    CurrentSettings,
    shortcuts::{PLAYER, Shortcut, display_key},
    ui::{player, theme::player as player_color},
};

use super::{DetailView, Progress, SEEK_SECONDS, options::rate_label, seek};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ControlPanel {
    Speed,
    Settings,
    Volume,
    DanmakuStyle,
    DanmakuSettings,
    More,
    Seek,
    Info,
    Segments,
    DanmakuList,
}

impl ControlPanel {
    fn trigger(self) -> Self {
        match self {
            Self::Seek | Self::Info | Self::Segments | Self::DanmakuList => Self::More,
            panel => panel,
        }
    }
}

impl DetailView {
    pub(super) fn poster_play(&self, hint: Option<String>, cx: &Context<Self>) -> Div {
        let label = hint.as_deref().unwrap_or("播放视频").to_owned();
        let play = Button::new("poster-play")
            .custom(ButtonCustomVariant::new(cx).foreground(rgb(player_color::INK).into()))
            .size(px(72.))
            .px_0()
            .rounded(px(36.))
            .cursor_pointer()
            .group("poster-play")
            .accessibility_label(label)
            .on_click(cx.listener(|view, _, window, cx| view.play(window, cx)))
            .child(
                div()
                    .id("poster-play-surface")
                    .absolute()
                    .inset(px(5.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(player_color::INK).opacity(0.8))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(rgb(player_color::HOVER).opacity(0.48), 0.),
                        linear_color_stop(rgb(player_color::CANVAS).opacity(0.78), 1.),
                    ))
                    .group_hover("poster-play", |circle| circle.inset_0()),
            )
            .child(Icon::empty().path("iconoir/play.svg").size(px(34.)));
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(play)
            .children(hint.map(|hint| {
                div()
                    .absolute()
                    .top(relative(0.5))
                    .mt(px(44.))
                    .max_w_full()
                    .rounded_md()
                    .px(px(8.))
                    .py(px(4.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(rgb(player_color::INK))
                    .bg(rgb(player_color::CANVAS).opacity(0.64))
                    .child(hint)
            }))
    }

    fn has_danmaku_toolbar(&self) -> bool {
        !self.media.audio_only && self.source.video_link().is_some()
    }

    fn stacks_controls(&self, width: f32) -> bool {
        self.has_danmaku_toolbar() && width < 600.
    }

    pub(super) fn controls_height(&self, width: f32) -> f32 {
        if self.stacks_controls(width) {
            player::VOD_STRIP + player::CONTROL_SIZE + 4.
        } else {
            player::VOD_STRIP
        }
    }

    pub(super) fn controls(
        &self,
        active: Option<(&Status, &Progress)>,
        width: f32,
        fullscreen: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let idle = Status::default();
        let (status, position) = active.map_or((&idle, 0.), |(status, progress)| {
            (status, progress.position(status.position))
        });
        let (icon, label) = match active.map(|(status, _)| &status.phase) {
            Some(Phase::Loading | Phase::Playing | Phase::Buffering) => ("pause", "暂停"),
            Some(Phase::Ended) => ("play", "重播"),
            _ => ("play", "播放"),
        };
        let video = !self.media.audio_only;
        let popup_width = (width - 40.).max(1.);
        let stacked = self.stacks_controls(width);
        let danmaku = self
            .has_danmaku_toolbar()
            .then(|| self.danmaku_toolbar(popup_width, stacked, cx));
        let quality_label_width = if danmaku.is_some() && !stacked {
            660.
        } else {
            440.
        };
        let (middle, lower) = if stacked {
            (None, danmaku)
        } else {
            (danmaku, None)
        };
        player::strip(self.controls_height(width), fullscreen)
            .px(px(12.))
            .when(stacked, |strip| strip.pb_1())
            .child(self.timeline(status, window, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                self.control_icon(
                                    "toggle",
                                    icon,
                                    label,
                                    Some(Shortcut::PlayPause),
                                    cx,
                                )
                                .disabled(matches!(self.playback, super::Playback::Resolving))
                                .on_click(
                                    cx.listener(|view, _, window, cx| view.toggle(window, cx)),
                                ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .line_height(px(16.))
                                    .whitespace_nowrap()
                                    .child(format!(
                                        "{} / {}",
                                        display_time(position, status.duration),
                                        display_time(status.duration, status.duration)
                                    )),
                            ),
                    )
                    .children(middle.map(|toolbar| toolbar.flex_1()))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1()
                            .children(self.stream_button(width < quality_label_width, cx))
                            .child(self.speed_menu(popup_width, cx))
                            .child(
                                self.control_popover(
                                    "player-settings-popover",
                                    ControlPanel::Settings,
                                    false,
                                    self.control_icon(
                                        "playback-settings",
                                        "settings",
                                        "播放设置",
                                        None,
                                        cx,
                                    ),
                                    popup_width.min(540.),
                                    (self.control_panel == Some(ControlPanel::Settings))
                                        .then(|| self.settings_panel(cx)),
                                    cx,
                                ),
                            )
                            .child(self.volume_menu(popup_width, cx))
                            .child(self.control_menu(
                                active.map(|(status, _)| status),
                                fullscreen,
                                popup_width,
                                cx,
                            ))
                            .when(self.theater_available(window), |row| {
                                let label = if self.theater {
                                    "退出影院模式"
                                } else {
                                    "影院模式"
                                };
                                row.child(
                                    self.control_icon(
                                        "theater",
                                        "media-video",
                                        label,
                                        Some(Shortcut::Theater),
                                        cx,
                                    )
                                    .selected(self.theater)
                                    .toggled(self.theater)
                                    .on_click(cx.listener(
                                        |view, _, window, cx| {
                                            view.toggle_theater(window, cx);
                                        },
                                    )),
                                )
                            })
                            .when(video, |row| {
                                row.child(self.fullscreen_button(fullscreen, cx))
                            }),
                    ),
            )
            .children(lower.map(|toolbar| toolbar.w_full().mx_auto()))
    }

    pub(super) fn close_control_panel(&mut self) {
        if self.control_panel == Some(ControlPanel::Segments) {
            self.close_segment_panel();
        }
        if self.control_panel == Some(ControlPanel::DanmakuSettings) {
            self.clear_danmaku_rule_editor();
        }
        self.control_panel = None;
    }

    pub(super) fn control_icon(
        &self,
        id: &'static str,
        icon: &'static str,
        label: impl Into<SharedString>,
        shortcut: Option<Shortcut>,
        cx: &Context<Self>,
    ) -> Button {
        let label = label.into();
        player::icon_control(id, icon, label.clone(), cx).when(
            self.control_panel.is_none(),
            |button| {
                if let Some(key) = shortcut.and_then(|shortcut| self.shortcut_label(shortcut, cx)) {
                    button.tooltip(format!("{label}  [{key}]"))
                } else {
                    button.tooltip(label)
                }
            },
        )
    }

    pub(super) fn shortcut_label(&self, shortcut: Shortcut, cx: &Context<Self>) -> Option<String> {
        let defaults = PLAYER.iter().find(|(id, _, _)| *id == shortcut)?.2;
        let key = cx
            .global::<CurrentSettings>()
            .0
            .shortcuts
            .keys(shortcut, defaults)
            .next()?;
        Some(display_key(key, cx.platform_info().os))
    }

    pub(super) fn control_popover(
        &self,
        id: &'static str,
        panel: ControlPanel,
        lower_row: bool,
        trigger: Button,
        width: f32,
        content: Option<Div>,
        cx: &Context<Self>,
    ) -> Popover {
        let open = self
            .control_panel
            .is_some_and(|active| active.trigger() == panel);
        let anchor = match panel {
            ControlPanel::DanmakuStyle | ControlPanel::DanmakuSettings => Anchor::BottomLeft,
            _ => Anchor::BottomRight,
        };
        let gap = if lower_row {
            player::CONTROL_SIZE + 10.
        } else {
            6.
        };
        Popover::new(id)
            .anchor(anchor)
            .offset(px(gap))
            .open(open)
            .when(panel == ControlPanel::DanmakuStyle, |popover| {
                popover.track_focus(&self.danmaku_style_focus)
            })
            .trigger(trigger.aria_expanded(open))
            .on_open_change(cx.listener(move |view, opening: &bool, window, cx| {
                if *opening {
                    view.close_control_panel();
                    view.control_panel = Some(panel);
                    if panel == ControlPanel::DanmakuStyle {
                        view.load_danmaku_membership(cx);
                    }
                } else if view
                    .control_panel
                    .is_some_and(|active| active.trigger() == panel)
                {
                    view.close_control_panel();
                }
                view.show_controls(window, cx);
                cx.notify();
            }))
            .children(content.map(|content| {
                div()
                    .id("control-popover-scroll")
                    .w(px(width))
                    .max_w_full()
                    .max_h(px(self.content_height * 0.55))
                    .overflow_y_scroll()
                    .when(panel == ControlPanel::DanmakuStyle, |content| {
                        content.track_focus(&self.danmaku_style_focus)
                    })
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .child(content)
            }))
    }

    fn speed_menu(&self, width: f32, cx: &Context<Self>) -> Popover {
        let selected = self.video_options().rate;
        let label = if selected == 100 {
            "倍速".into()
        } else {
            rate_label(selected)
        };
        let content = (self.control_panel == Some(ControlPanel::Speed)).then(|| {
            div()
                .flex()
                .flex_col()
                .children(self.options.rates.iter().map(|&rate| {
                    crate::ui::chip(
                        ("player-rate", rate as usize),
                        rate_label(rate),
                        rate == selected,
                        self.palette,
                    )
                    .w_full()
                    .justify_start()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.close_control_panel();
                        view.set_shortcut_rate(rate, cx);
                        view.show_controls(window, cx);
                    }))
                }))
        });
        self.control_popover(
            "player-speed-popover",
            ControlPanel::Speed,
            false,
            player::text_button("speed-menu", label, cx)
                .w(px(42.))
                .px_0()
                .when(self.control_panel.is_none(), |button| {
                    button.tooltip("播放倍速")
                }),
            width.min(128.),
            content,
            cx,
        )
    }

    fn volume_menu(&self, width: f32, cx: &Context<Self>) -> Popover {
        let volume = self.player_volume();
        let muted = volume.level == 0;
        let label = format!("音量 {}%", volume.level);
        let trigger = self.control_icon(
            "player-volume-button",
            if muted { "sound-off" } else { "sound-high" },
            label.clone(),
            Some(Shortcut::Mute),
            cx,
        );
        let content = (self.control_panel == Some(ControlPanel::Volume)).then(|| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .font_features(crate::ui::tabular_numbers())
                .child(label)
                .child(
                    Slider::new(&self.volume_slider)
                        .horizontal()
                        .accessibility_label("音量"),
                )
                .child(
                    crate::ui::chip(
                        "player-mute",
                        if muted { "取消静音" } else { "静音" },
                        muted,
                        self.palette,
                    )
                    .on_click(
                        cx.listener(|view, _, window, cx| view.toggle_player_mute(window, cx)),
                    ),
                )
        });
        self.control_popover(
            "player-volume",
            ControlPanel::Volume,
            false,
            trigger,
            width.min(180.),
            content,
            cx,
        )
    }

    fn control_menu(
        &self,
        status: Option<&Status>,
        fullscreen: bool,
        width: f32,
        cx: &Context<Self>,
    ) -> Popover {
        let (panel_width, content) = match self.control_panel {
            Some(ControlPanel::More) => {
                (252., Some(self.control_menu_body(status, fullscreen, cx)))
            }
            Some(ControlPanel::Info) => (380., Some(self.info_panel(cx))),
            Some(ControlPanel::Seek) => (280., Some(self.seek_editor(cx))),
            Some(ControlPanel::Segments) => (540., self.segment_panel(cx)),
            Some(ControlPanel::DanmakuList) => (420., self.danmaku_list(cx)),
            _ => (252., None),
        };
        self.control_popover(
            "player-controls-menu",
            ControlPanel::More,
            false,
            self.control_icon("more-player", "more-horiz", "更多播放操作", None, cx),
            width.min(panel_width),
            content,
            cx,
        )
    }

    pub(super) fn menu_row(
        &self,
        button: Button,
        icon: &'static str,
        shortcut: Option<Shortcut>,
        cx: &Context<Self>,
    ) -> Button {
        button
            .ghost()
            .small()
            .w_full()
            .justify_start()
            .icon(
                Icon::empty()
                    .path(format!("iconoir/{icon}.svg"))
                    .size(px(16.)),
            )
            .child(div().flex_1())
            .when_some(
                shortcut.and_then(|shortcut| self.shortcut_label(shortcut, cx)),
                |button, key| button.child(Kbd::label(key)),
            )
    }

    fn control_menu_body(
        &self,
        status: Option<&Status>,
        fullscreen: bool,
        cx: &Context<Self>,
    ) -> Div {
        let row = |button, icon, shortcut| self.menu_row(button, icon, shortcut, cx);
        let button = |id, label| crate::ui::button(id, label, false);
        let group = || div().flex().flex_col().gap(px(1.));
        let has_video = !self.media.audio_only;
        let can_list = has_video && self.cached.is_none() && self.source.video_link().is_some();
        div()
            .flex()
            .flex_col()
            .child(
                group()
                    .when(status.is_some(), |group| {
                        group.children(
                            [
                                (
                                    "rewind",
                                    "快退 10 秒",
                                    "skip-prev",
                                    Shortcut::SeekBackward,
                                    -SEEK_SECONDS,
                                ),
                                (
                                    "forward",
                                    "快进 10 秒",
                                    "skip-next",
                                    Shortcut::SeekForward,
                                    SEEK_SECONDS,
                                ),
                            ]
                            .map(
                                |(id, label, icon, shortcut, delta)| {
                                    row(
                                        button(id, label).on_click(cx.listener(
                                            move |view, _, window, cx| {
                                                view.close_control_panel();
                                                view.seek(delta, cx);
                                                view.show_controls(window, cx);
                                                cx.notify();
                                            },
                                        )),
                                        icon,
                                        Some(shortcut),
                                    )
                                },
                            ),
                        )
                    })
                    .when(status.is_some_and(seek::can_seek), |group| {
                        group.child(row(self.seek_button(cx), "clock", None))
                    })
                    .children(status.and_then(|status| self.chapter_button(status, cx)))
                    .children(
                        self.segments_button(cx)
                            .map(|button| row(button, "list-video", None)),
                    )
                    .children(
                        self.manual_segment_button(cx)
                            .map(|button| row(button, "skip-next", Some(Shortcut::SkipOrCompose))),
                    )
                    .when(self.source.video_link().is_some() && has_video, |group| {
                        group.child(row(self.subtitle_button(cx), "subtitles", None))
                    })
                    .when(can_list, |group| {
                        group.child(row(
                            self.danmaku_list_button(fullscreen, cx),
                            "chat-lines",
                            None,
                        ))
                    })
                    .children(
                        self.translation_button(cx)
                            .map(|button| row(button, "sound-high", None)),
                    )
                    .children(self.media_buttons(cx)),
            )
            .child(
                group()
                    .mt_1()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgb(self.palette.border))
                    .when(
                        has_video && (!fullscreen || self.options.show_screenshot),
                        |group| {
                            group.child(row(
                                self.screenshot_button(cx),
                                "camera",
                                fullscreen.then_some(Shortcut::Screenshot),
                            ))
                        },
                    )
                    .when(fullscreen, |group| {
                        group.child(row(
                            button("lock-controls", "锁定控件").on_click(cx.listener(
                                |view, _, window, cx| view.toggle_control_lock(window, cx),
                            )),
                            "shield",
                            Some(Shortcut::Lock),
                        ))
                    })
                    .when(!fullscreen && has_video, |group| {
                        group.children(self.player_window_buttons(cx)).child(row(
                            button("in-app-fullscreen", "应用内全屏").on_click(cx.listener(
                                |view, _, window, cx| {
                                    view.change_fullscreen(super::FullscreenMode::InApp, window, cx)
                                },
                            )),
                            "expand",
                            Some(Shortcut::InAppFullscreen),
                        ))
                    })
                    .child(row(
                        button("playback-information", "播放信息").on_click(cx.listener(
                            |view, _, _, cx| {
                                view.control_panel = Some(ControlPanel::Info);
                                cx.notify();
                            },
                        )),
                        "info-circle",
                        None,
                    )),
            )
            .when(can_list, |menu| {
                menu.child(
                    group()
                        .mt_1()
                        .pt_1()
                        .border_t_1()
                        .border_color(rgb(self.palette.border))
                        .children(
                            self.cast_buttons(cx)
                                .map(|button| row(button, "media-video", None)),
                        ),
                )
            })
    }
}

fn display_time(seconds: f64, duration: f64) -> String {
    let seconds = seconds.max(0.) as u64;
    if duration >= 3600. {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}
