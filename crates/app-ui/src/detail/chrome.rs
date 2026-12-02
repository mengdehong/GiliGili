use gpui_kit::{
    Anchor, Context, Div, Window,
    component::{
        Disableable,
        menu::{DropdownMenu, PopupMenuItem},
        popover::Popover,
    },
    div,
    prelude::*,
    px,
};
use media_core::playback::{Phase, Status};

use crate::{ui::player, volume_control};

use super::{DetailView, Progress, SEEK_SECONDS, options::rate_label, seek};

impl DetailView {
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
        let danmaku = video && self.source.video_link().is_some();
        let left_width = 144.;
        let right_width = if danmaku {
            176.
        } else if video {
            144.
        } else {
            112.
        };
        let input_width = (width - left_width - right_width - 48.).min(360.);
        player::strip(player::VOD_STRIP, fullscreen)
            .px(px(12.))
            .child(self.timeline(status, window, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w(px(left_width))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                player::icon_button("toggle", icon, label, cx)
                                    .disabled(matches!(self.playback, super::Playback::Resolving))
                                    .on_click(
                                        cx.listener(|view, _, window, cx| view.toggle(window, cx)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .child(
                                        div()
                                            .w(px(49.))
                                            .text_right()
                                            .child(display_time(position, status.duration)),
                                    )
                                    .child("/")
                                    .child(
                                        div()
                                            .w(px(49.))
                                            .child(display_time(status.duration, status.duration)),
                                    ),
                            ),
                    )
                    .when(
                        danmaku && self.cached.is_none() && input_width >= 160.,
                        |row| {
                            row.children(self.inline_danmaku().map(|input| {
                                div()
                                    .flex_1()
                                    .min_w(px(160.))
                                    .max_w(px(input_width))
                                    .child(input)
                            }))
                        },
                    )
                    .when(
                        danmaku && self.cached.is_none() && input_width < 160.,
                        |row| {
                            row.child(
                                player::text_button("compact-danmaku", "发弹幕", cx).on_click(
                                    cx.listener(|view, _, window, cx| {
                                        view.open_danmaku_composer(window, cx)
                                    }),
                                ),
                            )
                        },
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_1()
                            .min_w_0()
                            .ml_auto()
                            .child(volume_control::popover(
                                self.player_volume(),
                                &self.volume_slider,
                                Self::toggle_player_mute,
                                cx,
                            ))
                            .when(danmaku, |row| {
                                row.child(
                                    player::icon_button(
                                        "toggle-danmaku",
                                        "chat-lines",
                                        self.danmaku_toggle_label(),
                                        cx,
                                    )
                                    .on_click(
                                        cx.listener(|view, _, _, cx| view.toggle_danmaku(cx)),
                                    ),
                                )
                            })
                            .child(self.speed_menu(cx))
                            .child(self.control_menu(
                                active.map(|(status, _)| status),
                                fullscreen,
                                cx,
                            ))
                            .when(video, |row| {
                                row.child(self.fullscreen_button(fullscreen, cx))
                            }),
                    ),
            )
    }

    fn speed_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let rates = self.options.rates.clone();
        let selected = self.video_options().rate;
        player::text_button("speed-menu", rate_label(selected), cx)
            .tooltip("播放倍速")
            .w(px(42.))
            .px_0()
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |mut menu, _, _| {
                for &rate in &rates {
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(rate_label(rate))
                            .checked(rate == selected)
                            .on_click(move |_, _, cx| {
                                let _ =
                                    weak.update(cx, |view, cx| view.set_shortcut_rate(rate, cx));
                            }),
                    );
                }
                menu
            })
    }

    fn control_menu(
        &self,
        status: Option<&Status>,
        fullscreen: bool,
        cx: &Context<Self>,
    ) -> Popover {
        let weak = cx.weak_entity();
        let status = status.cloned();
        Popover::new("player-controls-menu")
            .anchor(Anchor::BottomRight)
            .trigger(player::icon_button(
                "more-player",
                "more-horiz",
                "更多播放操作",
                cx,
            ))
            .content(move |_, _, cx| {
                weak.update(cx, |view, cx| {
                    view.control_menu_body(status.as_ref(), fullscreen, cx)
                })
                .unwrap_or_else(|_| div())
            })
    }

    fn control_menu_body(
        &self,
        status: Option<&Status>,
        fullscreen: bool,
        cx: &Context<Self>,
    ) -> Div {
        let active = status.is_some();
        div()
            .w(px(286.))
            .p_1()
            .flex()
            .flex_wrap()
            .gap_2()
            .when(active, |menu| {
                menu.child(
                    crate::ui::button("rewind", "快退 10 秒", false)
                        .on_click(cx.listener(|view, _, _, cx| view.seek(-SEEK_SECONDS, cx))),
                )
                .child(
                    crate::ui::button("forward", "快进 10 秒", false)
                        .on_click(cx.listener(|view, _, _, cx| view.seek(SEEK_SECONDS, cx))),
                )
            })
            .when(status.is_some_and(seek::can_seek), |menu| {
                menu.child(self.seek_button(cx))
            })
            .children(status.and_then(|status| self.chapter_button(status, cx)))
            .children(self.segments_button(cx))
            .children(self.manual_segment_button(cx))
            .when(
                self.source.video_link().is_some() && !self.media.audio_only,
                |menu| {
                    menu.child(self.subtitle_button(cx))
                        .child(self.danmaku_controls(cx))
                },
            )
            .children(self.translation_button(cx))
            .children(self.media_buttons(cx))
            .when(
                !self.media.audio_only && (!fullscreen || self.options.show_screenshot),
                |menu| menu.child(self.screenshot_button(cx)),
            )
            .when(fullscreen, |menu| {
                menu.child(
                    crate::ui::button("lock-controls", "锁定控件", false).on_click(
                        cx.listener(|view, _, window, cx| view.toggle_control_lock(window, cx)),
                    ),
                )
            })
            .when(!fullscreen && !self.media.audio_only, |menu| {
                menu.children(self.player_window_buttons(cx))
            })
            .when(
                !self.media.audio_only
                    && self.cached.is_none()
                    && self.source.video_link().is_some(),
                |menu| menu.children(self.cast_buttons(cx)),
            )
            .child(
                crate::ui::button("playback-information", "播放信息", self.info_open).on_click(
                    cx.listener(|view, _, window, cx| {
                        view.info_open = !view.info_open;
                        view.show_controls(window, cx);
                        cx.notify();
                    }),
                ),
            )
            .child(self.settings_button(cx))
            .when(!fullscreen && !self.media.audio_only, |menu| {
                menu.child(
                    crate::ui::button("in-app-fullscreen", "应用内全屏", false).on_click(
                        cx.listener(|view, _, window, cx| {
                            view.change_fullscreen(super::FullscreenMode::InApp, window, cx);
                        }),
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
