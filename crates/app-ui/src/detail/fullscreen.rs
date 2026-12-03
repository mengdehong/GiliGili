use std::time::Duration;

use gpui_kit::{
    ClipboardItem, Context, Div, FocusHandle, Task, Window, WindowVisibility, div, prelude::*, px,
    relative, rgb,
};

use media_core::playback::{HoldRate, PictureFit, ProgressStyle};

use crate::ui::{self, player as chrome, theme::player as color};
use media_core::playback::{Command, Phase};

use super::{
    DetailView, FullscreenMode, Playback, StartPosition, options::rate_label, video::ActionSite,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HoldTrigger {
    Pointer,
    Keyboard,
}

#[derive(Default)]
pub(super) enum SpeedHold {
    #[default]
    Released,
    Waiting {
        trigger: HoldTrigger,
        _timer: Task<()>,
    },
    Applied(HoldTrigger),
}

impl SpeedHold {
    pub(super) fn applied(&self) -> bool {
        matches!(self, Self::Applied(_))
    }
}

#[derive(Default)]
pub(super) struct Fullscreen {
    pub(super) pending: bool,
    mode: Option<FullscreenMode>,
    locked: bool,
    pub(super) visible: bool,
    hovered: bool,
    origin: Option<FocusHandle>,
    pub(super) hint: chrome::Hint,
    timer: Option<Task<()>>,
}

impl DetailView {
    pub(crate) fn is_player_fullscreen(&self, window: &Window) -> bool {
        FullscreenMode::active(self.fullscreen.mode, window)
    }

    pub(super) fn controls_locked(&self, window: &Window) -> bool {
        self.is_player_fullscreen(window) && self.fullscreen.locked
    }

    pub fn toggle_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_fullscreen(FullscreenMode::Native, window, cx);
    }

    pub(super) fn change_fullscreen(
        &mut self,
        mode: FullscreenMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.player_window.in_pip() {
            return;
        }
        self.cancel_player_input(cx);
        if self.tools.panel_open() {
            self.dismiss_video_panel(window, cx);
        }
        let active = self.is_player_fullscreen(window);
        let origin = if active {
            self.fullscreen.origin.take()
        } else {
            window.focused(cx)
        };
        let mut current = self.fullscreen.mode;
        FullscreenMode::toggle(&mut current, mode, window);
        self.fullscreen = Fullscreen {
            mode: current,
            origin: current.and(origin.clone()),
            ..Fullscreen::default()
        };
        if current.is_some() {
            window.focus(&self.focus, cx);
            self.show_controls(window, cx);
            self.player_hint("按 Esc 退出全屏", window, cx);
        } else {
            window.focus(origin.as_ref().unwrap_or(&self.focus), cx);
        }
        cx.notify();
    }

    pub(super) fn toggle_control_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fullscreen.locked = !self.fullscreen.locked;
        if self.fullscreen.locked {
            self.fullscreen.timer.take();
            self.settings_open = false;
            self.info_open = false;
            self.seek_input.open = false;
            self.close_danmaku_panel();
            self.close_segment_panel();
            self.tools.close_panel();
            self.cancel_player_input(cx);
        } else {
            self.show_controls(window, cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn exit_fullscreen_on_completion(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.options.exit_fullscreen && self.is_player_fullscreen(window) {
            self.toggle_fullscreen(window, cx);
        }
    }

    fn keep_controls(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.fullscreen.hovered
            || window.focused(cx).is_some_and(|focus| focus != self.focus)
            || !matches!(&self.playback, Playback::Active {
                status, progress: super::Progress::Following | super::Progress::Seeking { .. }, ..
            } if status.phase == Phase::Playing)
            || self.settings_open
            || self.info_open
            || self.seek_input.open
            || self.danmaku_panel_open()
            || self.segment_panel_open()
            || self.tools.panel_open()
    }

    pub(super) fn player_hint(
        &mut self,
        text: impl Into<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.fullscreen.hint = chrome::Hint::show(
            |view: &mut Self| &mut view.fullscreen.hint,
            text,
            window,
            cx,
        );
        cx.notify();
    }

    pub(super) fn show_controls(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.fullscreen.locked
            || (!self.is_player_fullscreen(window) && self.fullscreen.mode.is_none())
        {
            return;
        }
        if !self.fullscreen.visible {
            self.fullscreen.visible = true;
            cx.notify();
        }
        self.fullscreen.timer.take();
        if self.keep_controls(window, cx) || !window.visibility().is_visible() {
            return;
        }
        let delay = chrome::control_delay(self.options.long_controls);
        self.fullscreen.timer = Some(cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(delay).await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.fullscreen.timer.take();
                if view.is_player_fullscreen(window) && !view.keep_controls(window, cx) {
                    view.fullscreen.visible = false;
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn begin_speed_hold(
        &mut self,
        trigger: HoldTrigger,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.controls_locked(window)
            || !matches!(&self.playback, Playback::Active { status, .. } if status.phase == Phase::Playing)
        {
            return;
        }
        self.release_speed_hold(cx);
        self.speed_hold = SpeedHold::Waiting {
            trigger,
            _timer: cx.spawn_in(window, async move |view, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                let _ = view.update_in(cx, |view, window, cx| {
                    if !view.controls_locked(window)
                        && let Playback::Active { player, status, .. } = &view.playback
                        && status.phase == Phase::Playing
                    {
                        player.send(Command::SetSpeed(f64::from(view.hold_rate()) / 100.));
                        view.speed_hold = SpeedHold::Applied(trigger);
                        cx.notify();
                    }
                });
            }),
        };
    }

    pub(super) fn hold_rate(&self) -> u16 {
        match self.options.hold_rate {
            HoldRate::Fixed(rate) => rate,
            HoldRate::Double => self.video_options().rate * 2,
        }
    }

    pub(super) fn release_speed_hold_from(
        &mut self,
        source: HoldTrigger,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.speed_hold {
            SpeedHold::Waiting { trigger, .. } | SpeedHold::Applied(trigger)
                if trigger == source =>
            {
                let applied = self.speed_hold.applied();
                self.release_speed_hold(cx);
                applied
            }
            _ => false,
        }
    }

    pub(super) fn release_speed_hold(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.speed_hold).applied() {
            if let Playback::Active { player, .. } = &self.playback {
                player.send(Command::SetSpeed(
                    f64::from(self.video_options().rate) / 100.,
                ));
            }
            cx.notify();
        }
    }

    pub fn visibility_changed(&mut self, visibility: WindowVisibility, cx: &mut Context<Self>) {
        if !visibility.is_visible() {
            self.sync_online_viewers(false, cx);
        } else {
            cx.notify();
        }
        if self.player_window.in_pip() {
            return;
        }
        if !visibility.is_visible() {
            self.cancel_player_input(cx);
            self.fullscreen.timer.take();
            self.fullscreen.hint.clear();
        }
        let Playback::Active { player, status, .. } = &self.playback else {
            self.paused_while_hidden = false;
            return;
        };
        if visibility.is_visible() {
            if std::mem::take(&mut self.paused_while_hidden) {
                player.send(Command::SetPaused(false));
            }
        } else if self.options.pause_hidden
            && !self.paused_while_hidden
            && matches!(status.phase, Phase::Playing | Phase::Buffering)
        {
            self.paused_while_hidden = true;
            player.send(Command::SetPaused(true));
        }
    }

    pub(super) fn fullscreen_overlay(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let viewport = window.viewport_size();
        let active = match &self.playback {
            Playback::Active {
                status, progress, ..
            } => Some((status, progress)),
            _ => None,
        };
        let show =
            !self.fullscreen.locked && (self.fullscreen.visible || self.keep_controls(window, cx));
        let keyboard = window.last_input_was_keyboard()
            && window.focused(cx).is_some_and(|focus| focus != self.focus);
        let presence = chrome::presence("vod-controls", show, keyboard, window, cx);
        let mut overlay = div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .children(active.and_then(|(status, _)| self.subtitle_overlay(status, window, cx)));
        if presence.should_render() {
            overlay = overlay.child(
                div()
                    .id("fullscreen-player-controls")
                    .opacity(presence.progress)
                    .block_mouse_except_scroll()
                    .on_hover(cx.listener(|view, hovered, window, cx| {
                        view.fullscreen.hovered = *hovered;
                        view.show_controls(window, cx);
                    }))
                    .child(
                        div()
                            .id("fullscreen-options")
                            .max_h(viewport.height * 0.55)
                            .overflow_y_scroll()
                            .when(self.settings_open, |panel| {
                                panel.child(self.settings_panel(cx))
                            })
                            .when(self.info_open, |panel| panel.child(self.info_panel(cx)))
                            .when(self.seek_input.open, |panel| {
                                panel.child(self.seek_editor(cx))
                            })
                            .children(self.video_feedback())
                            .children(self.video_panel(ActionSite::Fullscreen, cx))
                            .children(self.danmaku_panel(cx))
                            .children(self.segment_panel(cx)),
                    )
                    .when(
                        self.options.show_interactions && self.source.video_link().is_some(),
                        |overlay| {
                            overlay.child(
                                div()
                                    .bg(gpui_kit::rgba(color::OVERLAY))
                                    .px_3()
                                    .py_1()
                                    .child(self.interaction_buttons(cx)),
                            )
                        },
                    )
                    .child(self.controls(active, f32::from(viewport.width), true, window, cx)),
            );
        } else if self.fullscreen.locked {
            overlay = overlay.child(div().flex().justify_end().p_2().child(
                chrome::text_button("unlock-controls", "解锁控件", cx).on_click(
                    cx.listener(|view, _, window, cx| view.toggle_control_lock(window, cx)),
                ),
            ));
        }
        if !presence.should_render()
            && self.options.progress_style != ProgressStyle::Hidden
            && let Some((status, progress)) = active
            && status.duration > 0.
        {
            let fraction = (progress.position(status.position) / status.duration).clamp(0., 1.);
            let height = if self.options.progress_style == ProgressStyle::Thin {
                2.
            } else {
                4.
            };
            overlay = overlay.child(
                div().w_full().h(px(height)).bg(rgb(color::TRACK)).child(
                    div()
                        .h_full()
                        .w(relative(fraction as f32))
                        .bg(rgb(color::INK)),
                ),
            );
        }
        overlay.children(self.reaction_confirmation(ActionSite::Fullscreen, cx))
    }

    fn interaction_buttons(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(self.reaction_buttons(ActionSite::Fullscreen, cx))
            .children(self.dislike_button(cx))
            .children(self.collection_subscription(cx))
            .child(
                ui::button("fullscreen-comments", "查看评论", false).on_click(cx.listener(
                    |view, _, window, cx| {
                        view.toggle_fullscreen(window, cx);
                        let view = cx.weak_entity();
                        window.on_next_frame(move |window, cx| {
                            let _ = view.update(cx, |view, cx| {
                                let width = view.content_width.min(1000.);
                                if let Some(comments) = view.comments_for_video(width, window, cx) {
                                    comments.update(cx, |comments, cx| {
                                        comments.scroll_to_top(window, cx);
                                    });
                                }
                            });
                        });
                    },
                )),
            )
            .child(
                ui::button("fullscreen-copy-link", "复制链接", false).on_click(cx.listener(
                    |view, _, _, cx| {
                        if let Some(link) = view.source.video_link() {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                link.to_url().to_string(),
                            ));
                        }
                    },
                )),
            )
    }

    pub(super) fn fullscreen_button(
        &self,
        fullscreen: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let label = if fullscreen { "退出全屏" } else { "全屏" };
        chrome::icon_button(
            "toggle-fullscreen",
            if fullscreen { "collapse" } else { "expand" },
            label,
            cx,
        )
        .track_focus(&self.fullscreen_focus)
        .on_click(cx.listener(|view, _, window, cx| view.toggle_fullscreen(window, cx)))
    }

    pub(super) fn info_panel(&self, cx: &Context<Self>) -> Div {
        let text = if let Playback::Active { status, .. } = &self.playback
            && let Some(info) = &status.info
        {
            let resolution = info.resolution.map_or_else(
                || "未报告".to_owned(),
                |[width, height]| format!("{width} × {height}"),
            );
            let mut rows = vec![
                format!("分辨率 {resolution}"),
                format!("倍速 {}", rate_label((status.speed * 100.).round() as u16)),
                format!("解码 {}", info.hwdec),
            ];
            if let Some(sync) = &info.sync {
                rows.push(format!("音视频同步 {sync}"));
            }
            if let Some(volume) = status.volume {
                rows.push(format!("播放器音量 {volume}%"));
            }
            if let Some(buffer) = info.buffer {
                rows.push(format!("缓冲 {} MiB · {} 秒", buffer.mib, buffer.seconds));
            }
            if let Some(host) = &info.video_cdn {
                rows.push(format!("视频 CDN {host}"));
            }
            if let Some(host) = &info.audio_cdn {
                rows.push(format!("音频 CDN {host}"));
            }
            if status.super_resolution != media_core::playback::SuperResolution::Off {
                rows.push(format!("超分辨率 {}", status.super_resolution.label()));
            }
            rows.extend(info.tracks.iter().cloned());
            Some(rows)
        } else {
            None
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(rgb(self.palette.border))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .children(text.as_ref().map(|rows| {
                        let text = rows.join("\n");
                        ui::button("copy-playback-info", "复制播放信息", false).on_click(
                            move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                            },
                        )
                    }))
                    .child(
                        ui::button("reload-video", "重新加载视频", false)
                            .on_click(cx.listener(|view, _, window, cx| view.reload(window, cx))),
                    ),
            )
            .children(
                text.into_iter()
                    .flatten()
                    .map(|text| div().text_sm().child(text)),
            )
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = match (&self.playback, &self.detail) {
            (Playback::Active { checkpoint, .. }, super::Load::Ready(video)) => {
                video.start.as_ref().ok().copied().map(|mut start| {
                    let position = checkpoint.position.or_else(|| start.position.time());
                    start.position = StartPosition::Resume(position.unwrap_or_default());
                    start
                })
            }
            _ => None,
        };
        let private = self.private_playback;
        self.stop(Some(window), cx);
        if let Some(start) = current
            && let super::Load::Ready(video) = &mut self.detail
        {
            video.start = Ok(start);
            if self.cached.is_none() && self.season.is_none() {
                self.update_lists();
            }
        }
        self.play(window, cx);
        self.private_playback |= private && current.is_some();
    }
}

pub(crate) fn video_layout(
    mode: PictureFit,
    stage: [f32; 2],
    display: Option<[u32; 2]>,
    scale: f32,
) -> (f32, f32) {
    let [width, height] = stage;
    let [source_width, source_height] = display.unwrap_or([640, 360]);
    let source_width = (source_width as f32 / scale).max(1.);
    let source_height = (source_height as f32 / scale).max(1.);
    match mode {
        PictureFit::Stretch => (width, height),
        PictureFit::Width => (width, width * source_height / source_width),
        PictureFit::Height => (height * source_width / source_height, height),
        PictureFit::Original => (source_width, source_height),
        PictureFit::Auto | PictureFit::Crop | PictureFit::ScaleDown => {
            let x = width / source_width;
            let y = height / source_height;
            let scale = match mode {
                PictureFit::Crop => x.max(y),
                PictureFit::ScaleDown => x.min(y).min(1.),
                _ => x.min(y),
            };
            (source_width * scale, source_height * scale)
        }
        PictureFit::FourThree | PictureFit::SixteenNine => {
            let ratio = if mode == PictureFit::FourThree {
                4. / 3.
            } else {
                16. / 9.
            };
            let height = height.min(width / ratio);
            (height * ratio, height)
        }
    }
}
