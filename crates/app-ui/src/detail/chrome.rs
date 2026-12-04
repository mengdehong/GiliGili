use gpui_kit::{
    Anchor, Context, Div, ElementId, SharedString, Window,
    component::{
        ActiveTheme, Disableable, Icon,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        kbd::Kbd,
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
    volume_control,
};

use super::{DetailView, Progress};

mod speed;
mod tools;

pub(super) use speed::SpeedWheel;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ControlPanel {
    Speed,
    Tools,
    Quality,
    Cdn,
    Subtitles,
    Timer,
    Audio,
    Translation,
    Volume,
    DanmakuStyle,
    DanmakuSettings,
    OtherTools,
    Seek,
    Info,
    Segments,
    DanmakuList,
}

impl ControlPanel {
    fn trigger(self) -> Self {
        match self {
            Self::Cdn => Self::Quality,
            Self::Seek
            | Self::Info
            | Self::Segments
            | Self::DanmakuList
            | Self::OtherTools
            | Self::Timer
            | Self::Audio
            | Self::Translation => Self::Tools,
            panel => panel,
        }
    }

    fn opens_on_hover(self) -> bool {
        matches!(
            self,
            Self::Quality | Self::Speed | Self::Subtitles | Self::Volume | Self::Tools
        )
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
        self.has_danmaku_toolbar() && width < 715.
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
            .then(|| self.danmaku_toolbar(popup_width, stacked, fullscreen, window, cx));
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
                player::control_row()
                    .child(
                        player::control_group()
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
                        player::control_group()
                            .children(self.stream_menu(popup_width, cx))
                            .child(self.speed_menu(popup_width, cx))
                            .when(video, |row| row.child(self.subtitle_menu(popup_width, cx)))
                            .child(div().w(px(1.)).h(px(16.)).bg(rgb(self.palette.border)))
                            .child(self.volume_menu(popup_width, cx))
                            .child(self.tools_menu(
                                active.map(|(status, _)| status),
                                fullscreen,
                                self.theater_available(window),
                                popup_width,
                                cx,
                            ))
                            .when(video && !fullscreen, |row| {
                                row.child(
                                    self.control_icon(
                                        "enter-pip",
                                        "window-restore",
                                        "小窗",
                                        Some(Shortcut::Pip),
                                        cx,
                                    )
                                    .disabled(active.is_none())
                                    .on_click(cx.listener(
                                        |view, _, window, cx| {
                                            view.close_control_panel();
                                            view.enter_pip(window, cx);
                                            cx.notify();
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
        self.control_menu_hover = None;
        if self.control_panel == Some(ControlPanel::Segments) {
            self.close_segment_panel();
        }
        self.control_panel = None;
    }

    fn dismiss_control_menu(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.close_control_panel();
        self.show_controls(window, cx);
        cx.notify();
    }

    pub(in crate::detail) fn open_control_panel(
        &mut self,
        panel: ControlPanel,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.control_panel != Some(panel) {
            self.close_control_panel();
            self.control_panel = Some(panel);
        }
        if panel == ControlPanel::Timer {
            self.timer
                .update(cx, |timer, cx| timer.set_layout(self.palette, false, cx));
        }
        self.show_controls(window, cx);
        cx.notify();
    }

    fn hover_control_menu(
        &mut self,
        panel: ControlPanel,
        event: player::MenuEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if event == player::MenuEvent::Trigger(true)
            && self.control_panel.map(ControlPanel::trigger) != Some(panel)
            && window.is_window_active()
            && !self.controls_locked(window)
        {
            let hover = player::MenuHover::begin(
                self.control_menu_hover.as_ref(),
                self.control_panel.is_some(),
                &self.focus,
                window,
                cx,
            );
            self.open_control_panel(panel, window, cx);
            self.control_menu_hover = Some(hover);
        } else if self.control_panel == Some(panel) {
            player::MenuHover::update(
                &mut self.control_menu_hover,
                event,
                window,
                cx,
                Self::dismiss_control_menu,
            );
        }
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
    ) -> impl IntoElement {
        let open = self
            .control_panel
            .is_some_and(|active| active.trigger() == panel);
        let hoverable = panel.opens_on_hover();
        let hover_focus = self
            .control_menu_hover
            .as_ref()
            .filter(|_| self.control_panel == Some(panel))
            .map(|hover| &hover.focus);
        let popover = player::control_popover(id, trigger, open)
            .when(
                matches!(
                    panel,
                    ControlPanel::DanmakuStyle | ControlPanel::DanmakuSettings
                ),
                |popover| popover.anchor(Anchor::BottomLeft),
            )
            .when(lower_row, |popover| {
                popover.offset(px(player::CONTROL_SIZE + 10.))
            })
            .when_some(hover_focus, |popover, focus| popover.track_focus(focus))
            .when(panel == ControlPanel::DanmakuStyle, |popover| {
                popover.track_focus(&self.danmaku_style_focus)
            })
            .on_open_change(cx.listener(move |view, opening: &bool, window, cx| {
                if *opening {
                    view.open_control_panel(panel, window, cx);
                    if panel == ControlPanel::DanmakuStyle {
                        view.load_danmaku_membership(cx);
                    }
                } else if view
                    .control_panel
                    .is_some_and(|active| active.trigger() == panel)
                {
                    view.dismiss_control_menu(window, cx);
                }
            }));
        let content = content.map(|content| {
            player::popover_scroll("control-popover-scroll", width, self.content_height * 0.55)
                .when(panel == ControlPanel::DanmakuStyle, |content| {
                    content.track_focus(&self.danmaku_style_focus)
                })
                .child(content)
        });
        if hoverable {
            player::hover_popover(
                id,
                popover,
                content,
                move |view, event, window, cx| view.hover_control_menu(panel, *event, window, cx),
                cx,
            )
        } else {
            div()
                .id((ElementId::from("control-menu"), id))
                .child(popover.children(
                    content.map(|content| div().id("control-popover-content").child(content)),
                ))
        }
    }

    fn volume_menu(&self, width: f32, cx: &Context<Self>) -> impl IntoElement {
        let volume = self.player_volume();
        let muted = volume.level == 0;
        let open = self.control_panel == Some(ControlPanel::Volume);
        let scroll = || {
            volume_control::scroll_listener(
                self.media_prefs.wheel_volume,
                Self::step_player_volume,
                cx,
            )
        };
        let trigger = self
            .control_icon(
                "player-volume-button",
                if muted { "sound-off" } else { "sound-high" },
                volume_control::label(volume),
                Some(Shortcut::Mute),
                cx,
            )
            .when(open, |trigger| trigger.on_scroll(scroll()));
        let content = open.then(|| {
            volume_control::menu(
                volume,
                &self.volume_slider,
                self.palette,
                Self::toggle_player_mute,
                cx,
            )
            .on_scroll(scroll())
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

    pub(super) fn menu_row(
        &self,
        button: Button,
        icon: &'static str,
        shortcut: Option<Shortcut>,
        cx: &Context<Self>,
    ) -> Button {
        player::menu_row(button, icon).when_some(
            shortcut.and_then(|shortcut| self.shortcut_label(shortcut, cx)),
            |button, key| button.child(Kbd::label(key)),
        )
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
