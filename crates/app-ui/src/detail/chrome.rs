use gpui_kit::{
    Anchor, Context, Div, SharedString, Window,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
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
            .then(|| self.danmaku_toolbar(popup_width, stacked, fullscreen, cx));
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
        if self.control_panel == Some(ControlPanel::Segments) {
            self.close_segment_panel();
        }
        self.control_panel = None;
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
            _ => Anchor::BottomCenter,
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
                    view.open_control_panel(panel, window, cx);
                    if panel == ControlPanel::DanmakuStyle {
                        view.load_danmaku_membership(cx);
                    }
                } else if view
                    .control_panel
                    .is_some_and(|active| active.trigger() == panel)
                {
                    view.close_control_panel();
                    view.show_controls(window, cx);
                    cx.notify();
                }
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
