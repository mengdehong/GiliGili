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
        let danmaku =
            (video && self.source.video_link().is_some()).then(|| self.danmaku_toolbar(cx));
        let stacked = danmaku.is_some() && width < 600.;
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
        player::strip(player::VOD_STRIP, fullscreen)
            .px(px(12.))
            .when(stacked, |strip| {
                strip
                    .h(px(player::VOD_STRIP + player::CONTROL_SIZE + 4.))
                    .pb_1()
            })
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
                                player::icon_button("toggle", icon, label, cx)
                                    .disabled(matches!(self.playback, super::Playback::Resolving))
                                    .on_click(
                                        cx.listener(|view, _, window, cx| view.toggle(window, cx)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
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
                            .child(self.speed_menu(cx))
                            .child(self.settings_button(cx))
                            .child(volume_control::popover(
                                self.player_volume(),
                                &self.volume_slider,
                                Self::toggle_player_mute,
                                cx,
                            ))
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
            .children(lower.map(|toolbar| toolbar.w_full().mx_auto()))
    }

    fn speed_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let rates = self.options.rates.clone();
        let selected = self.video_options().rate;
        let label = if selected == 100 {
            "倍速".into()
        } else {
            rate_label(selected)
        };
        player::text_button("speed-menu", label, cx)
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
                        .when(self.cached.is_none(), |menu| {
                            menu.child(self.danmaku_list_button(cx))
                        })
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
