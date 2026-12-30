use gpui_kit::{Context, Window};
use media_core::playback::Phase;
use media_output::Command;

use ui_core::playback::ResumeScope;

use super::{ActiveVisibility, DetailView, PlaybackSession, PlaybackSurface, Progress, RestartPlayback};

impl DetailView {
    pub(super) fn suspend_for_history(
        &mut self,
        restart: RestartPlayback,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.playback_kind().is_offline()
            || self.media.access().is_limited()
            || self.previewing_segment()
            || self.playback_scope != Some(ResumeScope::read(cx))
        {
            return false;
        }
        let can_suspend = self.playback.active().is_some_and(|active| {
            matches!(active.progress, Progress::Following)
                && active.player.is_running()
                && active.status.confirmed_position.is_some()
                && matches!(active.status.phase, Phase::Playing | Phase::Paused)
        });
        if !can_suspend {
            return false;
        }
        let PlaybackSession::Active { mut active, .. } =
            std::mem::replace(&mut self.playback, PlaybackSession::Idle)
        else {
            return false;
        };
        let position = active.checkpoint.latest;
        active.media_track.suspend();
        if matches!(active.start_notice, Some(super::StartNotice::QualitySwitch(_))) {
            active.start_notice = None;
        }
        active.player.send(Command::Suspend);
        self.playback = PlaybackSession::SuspendedHot { active, restart };
        self.watched.break_continuity();
        self.detach_player_surface(Some(window), cx);
        self.danmaku.clear_overlay(cx);
        self.frame.update(cx, |frame, cx| frame.clear(Some(window), cx));
        self.watch.flush(cx);
        if let Some(position) = position {
            self.save_position(position, cx);
        }
        true
    }

    pub fn is_suspended_for_history(&self) -> bool {
        matches!(
            &self.playback,
            PlaybackSession::SuspendedHot { active, .. } if active.player.is_running()
        )
    }

    pub fn resume_suspended(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !matches!(self.playback, PlaybackSession::SuspendedHot { .. }) {
            return;
        }
        let PlaybackSession::SuspendedHot { mut active, restart } =
            std::mem::replace(&mut self.playback, PlaybackSession::Idle)
        else {
            return;
        };
        if restart.private {
            self.watch.mark_private();
        }
        active.media_track.resume(window, cx);
        active.player.send(Command::Resume { paused: restart.start.paused });
        self.playback = PlaybackSession::Active { active, visibility: ActiveVisibility::Normal };
        self.surface = PlaybackSurface::Page;
        if self.layout.is_theater() {
            self.player_sidebar.request_theater_restore();
        }
    }
}
