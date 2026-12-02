use std::time::Duration;

use gpui_kit::{
    ClipboardItem, Context, Div, Task, Window, WindowVisibility, div, prelude::*, px,
    relative, rgb,
};

use media_core::playback::{HoldRate, PictureFit, ProgressStyle};

use media_core::playback::{Command, Phase};
use crate::ui;

use super::{DetailView, FullscreenMode, Playback, StartPosition, options::rate_label};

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
    visible: bool,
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
        let mut current = self.fullscreen.mode;
        FullscreenMode::toggle(&mut current, mode, window);
        self.fullscreen = Fullscreen { mode: current, ..Fullscreen::default() };
        window.focus(&self.focus, cx);
        self.show_controls(window, cx);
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

    pub(super) fn show_controls(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.fullscreen.locked {
            return;
        }
        if !self.fullscreen.visible {
            self.fullscreen.visible = true;
            cx.notify();
        }
        let delay = Duration::from_secs(if self.options.long_controls { 30 } else { 3 });
        self.fullscreen.timer = Some(cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(delay).await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view.is_player_fullscreen(window)
                    && !view.settings_open
                    && !view.info_open
                    && !view.seek_input.open
                    && !view.danmaku_panel_open()
                    && !view.segment_panel_open()
                    && !view.tools.panel_open()
                {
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
            SpeedHold::Waiting { trigger, .. } | SpeedHold::Applied(trigger) if trigger == source => {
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
        if self.player_window.in_pip() {
            return;
        }
        if !visibility.is_visible() {
            self.cancel_player_input(cx);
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

    pub(super) fn fullscreen_overlay(&self, window: &Window, cx: &Context<Self>) -> Div {
        let height = window.viewport_size().height;
        let status = if let Playback::Active {
            status, progress, ..
        } = &self.playback
        {
            Some((status, progress))
        } else {
            None
        };
        let show = !self.fullscreen.locked && self.fullscreen.visible;
        let mut overlay = div().absolute().bottom_0().left_0().right_0()
            .children(status.and_then(|(status, _)| self.subtitle_overlay(status, window, cx)));
        if show {
            overlay = overlay.child(
                div()
                    .bg(rgb(self.palette.surface))
                    .text_color(rgb(self.palette.ink))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .px_4()
                            .pt_2()
                            .child(
                                ui::button(self.palette, "lock-controls", "锁定控件", false)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.toggle_control_lock(window, cx);
                                    })),
                            )
                            .children(
                                (self.options.show_interactions && self.source.video_link().is_some())
                                    .then(|| self.interaction_buttons(cx)),
                            ),
                    )
                    .children(
                        status.map(|(status, progress)| self.controls(status, progress, true, cx)),
                    )
                    .when(status.is_none(), |panel| {
                        panel.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .px_4()
                                .py_2()
                                .gap_2()
                                .when(self.source.video_link().is_some(), |row| row.child(self.danmaku_controls(cx)))
                                .child(self.fullscreen_button(true, cx))
                                .when(self.options.show_screenshot && !self.media.audio_only, |row| {
                                    row.child(self.screenshot_button(cx))
                                })
                                .child(self.settings_button(cx)),
                        )
                    })
                    .child(
                        div()
                            .id("fullscreen-options")
                            .max_h(height * 0.55)
                            .overflow_y_scroll()
                            .when(self.settings_open, |panel| {
                                panel.child(self.settings_panel(cx))
                            })
                            .when(self.info_open, |panel| panel.child(self.info_panel(cx)))
                            .children(self.video_feedback())
                            .children(self.video_panel(cx))
                            .children(self.danmaku_panel(cx))
                            .children(self.segment_panel(cx)),
                    ),
            );
        } else if self.fullscreen.locked {
            overlay = overlay.child(div().flex().justify_end().p_2().child(
                ui::button(self.palette, "unlock-controls", "解锁控件", false).on_click(
                    cx.listener(|view, _, window, cx| {
                        view.toggle_control_lock(window, cx);
                    }),
                ),
            ));
        }
        if !show
            && self.options.progress_style != ProgressStyle::Hidden
            && let Some((status, progress)) = status
            && status.duration > 0.
        {
            let fraction = (progress.position(status.position) / status.duration).clamp(0., 1.);
            let height = if self.options.progress_style == ProgressStyle::Thin {
                2.
            } else {
                5.
            };
            overlay = overlay.child(
                div().w_full().h(px(height)).bg(rgb(0x33363d)).child(
                    div()
                        .h_full()
                        .w(relative(fraction as f32))
                        .bg(rgb(self.palette.accent)),
                ),
            );
        }
        overlay
    }

    fn interaction_buttons(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(self.reaction_buttons(cx))
            .child(
                ui::button(self.palette, "fullscreen-comments", "查看评论", false).on_click(
                    cx.listener(|view, _, window, cx| {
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
                    }),
                ),
            )
            .child(
                ui::button(self.palette, "fullscreen-copy-link", "复制链接", false).on_click(
                    cx.listener(|view, _, _, cx| {
                        if let Some(link) = view.source.video_link() {
                            cx.write_to_clipboard(ClipboardItem::new_string(link.to_url().to_string()));
                        }
                    }),
                ),
            )
    }

    pub(super) fn fullscreen_button(
        &self,
        fullscreen: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let label = if fullscreen { "退出全屏" } else { "全屏" };
        ui::button(self.palette, "toggle-fullscreen", label, false)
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
                        ui::button(self.palette, "copy-playback-info", "复制播放信息", false)
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                            })
                    }))
                    .child(
                        ui::button(self.palette, "reload-video", "重新加载视频", false)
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
