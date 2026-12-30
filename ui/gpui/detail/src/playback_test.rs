use std::{io, time::Duration};

use ui_core::time::Instant;
use gpui_kit::{Context, Window};
use media_core::playback::Phase;
use media_output::Update;
use super::DetailView;

#[derive(Clone, Copy, Debug)]
pub enum Step {
    Open,
    Forward,
    Backward,
    Refresh,
}

pub struct Sample {
    pub step: Step,
    pub target: f64,
    pub position: Option<f64>,
    pub frames: Vec<Duration>,
    pub av_offsets_ms: Vec<f64>,
    pub(super) player_started: bool,
    started: Instant,
    revision: Option<u64>,
}

impl Sample {
    pub fn window(&self) -> Duration {
        Duration::from_secs(match self.step {
            Step::Open | Step::Refresh => 3,
            Step::Forward | Step::Backward => 2,
        })
    }

    pub(super) fn record(&mut self, update: &Update) {
        if matches!(self.step, Step::Refresh) && !self.player_started {
            return;
        }
        let time = self.started.elapsed();
        if let Some(status) = &update.status
            && status.phase == Phase::Playing
            && self.revision.is_none_or(|revision| status.seek_revision == revision)
            && let Some(position) = status.confirmed_position
        {
            self.position.get_or_insert(position.as_secs_f64());
        }
        if self.revision.is_some() && self.position.is_none() {
            return;
        }
        if update.frame.is_some() {
            self.frames.push(time);
        }
        if let Some(first) = self.frames.first()
            && time - *first <= self.window()
            && let Some(status) = &update.status
            && status.phase == Phase::Playing
            && let Some(offset) = status.stats.av_offset_seconds
        {
            self.av_offsets_ms.push(offset.abs() * 1000.);
        }
    }
}

pub struct ControlSample {
    pub timeline: gpui_kit::Bounds<gpui_kit::Pixels>,
    pub shown: bool,
    pub holding: bool,
    pub pending_click: bool,
    pub dragging: bool,
    pub revision: u64,
}

impl DetailView {
    pub fn sampled_comment_view(&self) -> Option<gpui_kit::Entity<ui_comments::CommentsView>> {
        self.comments.clone()
    }

    pub fn sampled_comments(&self, cx: &gpui_kit::App) -> Option<gpui_kit::ScrollHandle> {
        self.video_comment_count(cx).map(|_| self.scroll.clone())
    }

    pub fn sampled_episodes(&self) -> gpui_kit::ScrollHandle {
        self.episode_scroll_handle()
    }

    pub fn sample_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_fullscreen(super::FullscreenMode::InApp, window, cx);
    }

    pub fn sampled_hint(&self) -> Option<&str> {
        self.hint.active_text()
    }

    pub fn sampled_volume(&self) -> (u16, bool) {
        (
            self.player_volume().level,
            self.control_menu.is_open_for(super::chrome::ControlPanel::Volume),
        )
    }

    pub fn sample_controls(&self, window: &Window, cx: &gpui_kit::App) -> ControlSample {
        ControlSample {
            timeline: self.slider.read(cx).bounds(),
            shown: self.controls_shown(window),
            holding: self.speed_hold.applied(),
            pending_click: self.pending_stage_click.is_some(),
            dragging: self
                .playback
                .active()
                .is_some_and(|active| matches!(active.progress, super::Progress::Dragging(_))),
            revision: self.seek_revision,
        }
    }

    pub fn begin_sample(
        &mut self,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let started = Instant::now();
        let mut revision = None;
        let target = match step {
            Step::Open => {
                if let Some(active) = self.playback.active() {
                    active.player.output_gate().set_video_visible(true);
                }
                0.
            }
            Step::Forward | Step::Backward => {
                let delta = if matches!(step, Step::Forward) { 5. } else { -5. };
                let jump = self
                    .seek_relative(delta, cx)
                    .ok_or_else(|| io::Error::other("无法跳转"))?;
                if (jump.to - jump.from - delta).abs() > 0.001 {
                    return Err(io::Error::other("视频剩余时长不足以跳转 5 秒"));
                }
                revision = Some(self.seek_revision);
                jump.to
            }
            Step::Refresh => {
                if self.refreshing() {
                    return Err(io::Error::other("正在播放时刷新按钮仍在加载"));
                }
                let Some(active) = self.playback.active() else {
                    return Err(io::Error::other("刷新时未在播放"));
                };
                active.status.position
            }
        };
        self.probe = Some(Sample {
            step,
            target,
            revision,
            started,
            player_started: false,
            position: None,
            frames: Vec::new(),
            av_offsets_ms: Vec::new(),
        });
        if matches!(step, Step::Refresh) {
            if !self.is_theater(window) {
                self.toggle_theater(window, cx);
            }
            self.refresh_page(window, cx);
        }
        Ok(())
    }

    pub fn sample_pip(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyWindowHandle> {
        if !self.player_window.in_pip() {
            self.enter_pip(window, cx);
        }
        self.player_window
            .video_window(window, self.surface)
            .filter(|h| *h != window.window_handle())
    }

    pub fn sampled_video(&self) -> Option<&app_core::links::VideoId> {
        self.mode.video_link().map(|link| &link.id)
    }

    pub fn player_running(&self) -> bool {
        self.playback.active().is_some_and(|active| active.player.is_running())
    }

    pub fn sampled_frames(&self) -> usize {
        self.probe.as_ref().map_or(0, |sample| sample.frames.len())
    }

    pub fn take_sample(&mut self) -> io::Result<Option<Sample>> {
        let sample = self.probe.as_ref().ok_or_else(|| io::Error::other("尚未开始采样"))?;
        if self.playback.is_failed() || matches!(self.detail, ui_core::snapshot::Load::Failed(_)) {
            return Err(io::Error::other(format!("{:?} 加载失败", sample.step)));
        }
        if sample.started.elapsed() > Duration::from_secs(30) {
            return Err(io::Error::other(format!(
                "{:?} 超时，收到 {} 帧，确认位置 {:?}",
                sample.step,
                sample.frames.len(),
                sample.position
            )));
        }
        if let [first, .., last] = sample.frames.as_slice()
            && *last - *first >= sample.window()
        {
            return Ok(self.probe.take());
        }
        Ok(None)
    }
}
