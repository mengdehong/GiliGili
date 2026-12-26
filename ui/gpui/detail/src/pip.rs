use ui_core::playback::{FrameOutput, PlaybackSurface};
use ui_kit::ui::player::{
    AudioTimeline, BackgroundAudio, MiniPlayerContent, MiniPlayerToggle, frame::render_frame,
};

use ui_core::shortcuts::Shortcut;
use ui_kit::ui::{
    self,
    player::{
        input::PressedKeys,
        pip::{PipAction, PipContent, PipKeyResult, PipPlayback, PipSource, PipTimeline, PlayerWindow},
        volume::VolumeAction,
    },
};
use gpui_kit::{
    App, Context, Div, FocusHandle, KeyDownEvent, KeyUpEvent, Window,
    base::slider::{SliderEvent, SliderValue},
    component::button::Button,
    div,
    prelude::*,
};

use media_core::playback::PictureFit;

use super::{DetailView, MediaCommand, Phase, PlaybackSession, TrackCommand};

impl DetailView {
    pub(super) fn player_pin_button(&self, cx: &Context<Self>) -> Option<Button> {
        let label = self.player_window.parent_pin_label(cx)?;
        let pin = ui::button("pin-player", label, false).on_click(cx.listener(|view, _, window, cx| {
            view.close_control_panel();
            view.toggle_player_pin(window, cx);
        }));
        Some(self.menu_row(pin, "arrow-up", None, cx))
    }

    pub fn player_pinned(&self) -> bool {
        self.player_window.is_pinned()
    }

    pub fn toggle_player_pin(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.player_window.toggle_parent_pin(window, cx);
        #[cfg(target_os = "macos")]
        if let Some(active) = self.playback.active() {
            active
                .media_track
                .update_menu_controls(|controls| controls.pinned = self.player_window.is_pinned());
        }
        cx.notify();
    }

    pub(super) fn enter_pip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.player_window.in_pip()
            || self.surface == PlaybackSurface::Embedded
            || self.is_player_fullscreen(window)
            || !self.playback.is_active()
        {
            return;
        }
        if self.pip_display_size(cx).is_some() {
            self.cancel_player_input(cx);
        }
        self.player_window.enter(window, cx);
    }

    pub(super) fn pip_placeholder(&self, cx: &Context<Self>) -> Div {
        self.player_window.placeholder(cx)
    }

    pub(super) fn player_window_notice(&self) -> Option<Div> {
        self.player_window.notice(self.palette.player())
    }

    pub(super) fn stop_player_window(&mut self, window: Option<&Window>, cx: &mut Context<Self>) {
        self.player_window.reset(window, cx);
    }

    pub fn mini_player(&self, available: [f32; 2], window: &Window, cx: &App) -> MiniPlayerContent {
        let notice = match &self.playback {
            PlaybackSession::PendingAutoplay => Some("正在加载视频…"),
            PlaybackSession::Resolving { .. } => Some(self.loading_label("正在加载视频…")),
            PlaybackSession::Active { .. } if self.interaction_waiting() => Some("返回播放页继续互动"),
            PlaybackSession::Active { active, .. } => match active.status.phase {
                Phase::Loading => Some("正在加载视频…"),
                Phase::Buffering => Some("正在缓冲…"),
                Phase::Ended => Some("播放已结束"),
                Phase::Failed(_) => Some("无法播放视频"),
                Phase::Paused if self.media.audio_only => Some("音频已暂停"),
                Phase::Playing if self.media.audio_only => Some("正在播放音频"),
                Phase::Paused | Phase::Playing => None,
            },
            PlaybackSession::Failed { .. } => Some("无法播放视频"),
            PlaybackSession::Idle
            | PlaybackSession::PendingRestart(_)
            | PlaybackSession::HistoryDeferred { .. }
            | PlaybackSession::SuspendedHot { .. } => None,
        };
        MiniPlayerContent {
            stage: self.compact_stage(
                available,
                self.video_options().fit,
                FrameOutput::Window(window),
                cx,
            ),
            notice,
            playback: self.mini_player_toggle(),
        }
    }

    pub fn rewind_audio(&mut self, cx: &mut Context<Self>) {
        self.seek(-self.settings.seek_seconds, cx);
    }

    pub fn previous_audio(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step_episode(super::input::Direction::Backward, window, cx);
    }

    pub fn next_audio(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step_episode(super::input::Direction::Forward, window, cx);
    }

    pub(super) fn audio_status(&self) -> Option<&'static str> {
        if !self.media.audio_only || self.player_window.in_pip() {
            return None;
        }
        Some(match &self.playback {
            PlaybackSession::Active { active, .. } => match active.status.phase {
                Phase::Loading => "加载中",
                Phase::Buffering => "缓冲中",
                Phase::Paused => "已暂停",
                Phase::Playing => "正在播放",
                Phase::Ended => "播放结束",
                Phase::Failed(_) => "播放失败",
            },
            PlaybackSession::PendingAutoplay => "加载中",
            PlaybackSession::Resolving { .. } => self.loading_label("加载中"),
            PlaybackSession::Idle
            | PlaybackSession::PendingRestart(_)
            | PlaybackSession::HistoryDeferred { .. }
            | PlaybackSession::SuspendedHot { .. }
            | PlaybackSession::Failed { .. } => return None,
        })
    }

    pub fn background_audio(&self) -> Option<BackgroundAudio> {
        let status = self.audio_status()?;
        let (title, subtitle) = self.audio_titles();
        Some(BackgroundAudio {
            episode_label: self.audio_episode_label(),
            rate: Some(if self.speed_hold.applied() {
                self.hold_rate()
            } else {
                self.video_options().rate
            }),
            volume: self.player_volume().level,
            timeline: self
                .playback
                .active()
                .filter(|active| active.status.duration > 0.)
                .map(|active| AudioTimeline {
                    elapsed: active.progress.position(active.status.position) as u64,
                    total: active.status.duration.ceil() as u64,
                    buffered: super::audio::buffered_until(&active.status),
                    step: self.settings.seek_seconds,
                    seekable: super::seek::can_seek(&active.status),
                }),
            episodes: self.media_episode_neighbors(),
            restore: self.can_toggle_audio(),
            title,
            subtitle,
            status,
            toggle: self.mini_player_toggle(),
        })
    }

    pub(super) fn mini_player_toggle(&self) -> Option<MiniPlayerToggle> {
        if self.interaction_waiting() {
            return None;
        }
        let active = self.playback.active()?;
        match active.status.phase {
            Phase::Paused | Phase::Ended => Some(MiniPlayerToggle::Resume),
            Phase::Playing | Phase::Buffering => Some(MiniPlayerToggle::Pause),
            Phase::Loading | Phase::Failed(_) => None,
        }
    }

    pub fn toggle_mini_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mini_player_toggle().is_some() {
            self.toggle(window, cx);
        }
    }

    fn compact_stage(
        &self,
        available: [f32; 2],
        fit: PictureFit,
        output: FrameOutput<'_>,
        cx: &App,
    ) -> Div {
        let held = self.frame.read(cx).held(fit, available, output);
        let background =
            (!self.media.audio_only && held.is_none() && self.frame.read(cx).current.is_none())
                .then(|| self.player_poster(self.player_cover(), false));
        let stage = div()
            .size_full()
            .relative()
            .overflow_hidden()
            .children(held)
            .children(background);
        let Some(active) = self.playback.active() else {
            let failed =
                self.playback.is_failed() || matches!(self.detail, super::Load::Failed(_));
            return stage.when(failed, |stage| {
                stage.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui_kit::rgba(ui::theme::player::OVERLAY))
                        .text_sm()
                        .text_color(gpui_kit::rgb(ui::theme::player::INK))
                        .child("播放失败"),
                )
            });
        };
        let (frame, picture) = render_frame(
            active.player.as_ref(),
            fit,
            active.status.display_size,
            &self.frame,
            available,
            output,
            cx,
        );
        stage.flex().items_center().justify_center().child(frame).children(
            self.danmaku_overlay(&active.status, &active.progress, false, picture, None, cx)
                .map(|overlay| div().absolute().inset_0().child(overlay)),
        )
    }
}

impl PipSource for DetailView {
    fn pip_activated(&self, window: &Window, cx: &mut Context<Self>) {
        self.focus_player(window, cx);
    }

    fn pip_changed(&mut self, window: &Window, cx: &App) {
        self.sync_playback_resources(window, cx);
        self.sync_menu_controls(window, cx);
    }

    fn pip_window(&self) -> &PlayerWindow<Self> {
        &self.player_window
    }

    fn pip_window_mut(&mut self) -> &mut PlayerWindow<Self> {
        &mut self.player_window
    }

    fn playback_page_visible(&self) -> bool {
        self.surface == PlaybackSurface::Page
    }

    fn pip_focus(&self) -> &FocusHandle {
        &self.focus
    }

    fn pip_display_size(&self, cx: &App) -> Option<[u32; 2]> {
        let active = self.playback.active()?;
        self.frame.read(cx).current.as_ref()?;
        active.status.display_size
    }

    fn pip_content(&self, available: [f32; 2], window: &mut Window, cx: &App) -> PipContent {
        let waiting = self.interaction_waiting();
        let (playback, volume, timeline) = match &self.playback {
            PlaybackSession::Active { active, .. } => (
                match active.status.phase {
                    Phase::Playing | Phase::Buffering if !waiting => Some(PipPlayback::Playing),
                    Phase::Paused | Phase::Ended if !waiting => Some(PipPlayback::Paused),
                    Phase::Playing
                    | Phase::Buffering
                    | Phase::Paused
                    | Phase::Ended
                    | Phase::Loading
                    | Phase::Failed(_) => None,
                },
                Some(self.player_volume().level),
                (!waiting && super::seek::can_seek(&active.status)).then(|| {
                    PipTimeline::new(
                        active.progress.position(active.status.position),
                        active.status.duration,
                    )
                }),
            ),
            PlaybackSession::Failed { error, .. } if error.can_retry() => {
                (Some(PipPlayback::Retry), None, None)
            }
            PlaybackSession::Idle
            | PlaybackSession::PendingAutoplay
            | PlaybackSession::PendingRestart(_)
            | PlaybackSession::HistoryDeferred { .. }
                if matches!(&self.detail, super::Load::Failed(error) if error.can_retry()) =>
            {
                (Some(PipPlayback::Retry), None, None)
            }
            PlaybackSession::Idle
            | PlaybackSession::PendingAutoplay
            | PlaybackSession::PendingRestart(_)
            | PlaybackSession::HistoryDeferred { .. }
            | PlaybackSession::Resolving { .. }
            | PlaybackSession::SuspendedHot { .. }
            | PlaybackSession::Failed { .. } => (None, None, None),
        };
        PipContent {
            stage: self.compact_stage(
                available,
                PictureFit::Stretch,
                self.player_window.pip_output(window),
                cx,
            ),
            playback,
            danmaku: Some(self.danmaku_enabled()),
            volume,
            timeline,
            can_refresh: false,
        }
    }

    fn pip_volume(&self) -> ui_kit::ui::player::VolumeHint {
        self.volume_hint()
    }

    fn pip_action(&mut self, action: PipAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            PipAction::PlayPause if self.playback.is_active() => self.toggle(window, cx),
            PipAction::Pause => {
                if self.playback.active().is_some_and(|active| {
                    matches!(active.status.phase, Phase::Playing | Phase::Buffering)
                }) {
                    self.media_command(TrackCommand::System(MediaCommand::Pause), window, cx);
                }
            }
            PipAction::Skip(seconds) => {
                if self
                    .playback
                    .active()
                    .is_some_and(|active| super::seek::can_seek(&active.status))
                    && self.seek_relative(seconds, cx).is_some()
                {
                    self.sync_progress(true, window, cx);
                }
            }
            PipAction::Seek(fraction) => {
                if self
                    .playback
                    .active()
                    .is_some_and(|active| super::seek::can_seek(&active.status))
                {
                    self.scrub(&SliderEvent::Release(SliderValue::Single(fraction)), cx);
                    self.sync_progress(true, window, cx);
                }
            }
            PipAction::Refresh if matches!(self.detail, super::Load::Failed(_)) => {
                self.fetch_detail(window, cx)
            }
            PipAction::Refresh if self.playback.is_failed() => self.play(window, cx),
            PipAction::ToggleDanmaku => self.toggle_danmaku(cx),
            PipAction::ToggleMute => self.on_volume_action(VolumeAction::ToggleMute, window, cx),
            PipAction::VolumeStep(delta) => self.on_volume_action(VolumeAction::Step(delta), window, cx),
            _ => {}
        }
    }

    fn pip_fullscreen(&self, window: &Window) -> bool {
        self.is_player_fullscreen(window)
    }

    fn pip_key_down(
        &mut self,
        shortcut: Shortcut,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PipKeyResult {
        match shortcut {
            _ if !self.player_window.in_pip() && self.playback_key(shortcut, event, window, cx) => {
                PipKeyResult::Handled
            }
            Shortcut::ComposeDanmaku
                if !event.is_held && !self.playback_kind().is_offline() && !self.media.audio_only =>
            {
                PipKeyResult::RestoreParent
            }
            Shortcut::PreviousEpisode | Shortcut::NextEpisode if !event.is_held => {
                let parent = window.window_handle();
                let entity = cx.weak_entity();
                let event = event.clone();
                cx.defer(move |cx| {
                    let _ = parent.update(cx, |_, window, cx| {
                        let _ = entity
                            .update(cx, |view, cx| view.playback_key(shortcut, &event, window, cx));
                    });
                });
                PipKeyResult::Handled
            }
            Shortcut::Coin | Shortcut::Favorite if !event.is_held => PipKeyResult::RestoreParent,
            _ if self.playback_key(shortcut, event, window, cx) => PipKeyResult::Handled,
            _ => PipKeyResult::Ignored,
        }
    }

    fn pip_keys(&mut self) -> &mut PressedKeys {
        &mut self.pressed_keys
    }

    fn pip_key_up(&mut self, event: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.on_key_up(event, window, cx)
    }

    fn pip_cancel_input(&mut self, cx: &mut Context<Self>) {
        self.cancel_player_input(cx);
    }
}
