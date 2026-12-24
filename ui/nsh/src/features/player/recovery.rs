//! Native transport retries run first. One UI timer follows a single playing
//! -> buffering transition and is invalidated by user actions and replacement.
use mobile_client::playback::{Choice, Recovery};

use super::*;

impl Status {
    fn video_error(&self) -> Option<Recovery> {
        if self.phase != "error" || !self.video_failure {
            return None;
        }
        match self.error_category.as_str() {
            "decoder" => Some(Recovery::Decoder),
            "io" => Some(Recovery::Routes),
            // HTTP refusal, authorization, output device and unknown tracks
            // must not start another automatic source.
            _ => None,
        }
    }

    fn stalling(&self) -> bool {
        self.phase == "buffering" && self.first_frame && !self.playing && !self.released
    }
}

impl Player {
    fn allowed(self, state: &Status) -> bool {
        !self.audio_only()
            && state.requested
            && state.foreground
            && self.id.get() == state.id
            && !self.access.get_untracked().is_limited()
            && !self.shell.in_pip.get_untracked()
            && self.menu.get_untracked().is_none()
            && !self.story.open()
            && self.scrub.get_untracked().is_none()
            && untracked(lifecycle) != Lifecycle::Background
    }

    pub(super) fn observe_recovery(self, previous_playing: bool, next: &Status) -> bool {
        let allowed = self.allowed(next);
        if !next.stalling() || !allowed {
            self.stall.cancel();
        }
        if !allowed {
            return false;
        }
        if let Some(reason) = next.video_error() {
            return self.recover(reason, next.position_ms);
        }
        if previous_playing
            && next.stalling()
            && self.pending_seek.get().is_none()
            && let Some(grace) = self
                .catalog
                .with(|session| session.as_mut()?.stall_grace(Instant::now()))
        {
            let id = next.id;
            self.stall.start(async move {
                timer(grace).await;
                let current = self.status.get_untracked();
                if current.id == id
                    && current.stalling()
                    && self.allowed(&current)
                    && self.pending_seek.get().is_none()
                {
                    self.recover(Recovery::Stall, current.position_ms);
                }
            });
        }
        false
    }

    fn recover(self, reason: Recovery, position_ms: u64) -> bool {
        let Some((source, label)) = self.catalog.with(|session| {
            let playback = session.as_mut()?;
            let source = playback.recover(reason, Duration::from_millis(position_ms))?;
            Some((source, playback.current_label()))
        }) else {
            return false;
        };
        self.present(source, true);
        self.message(format!("已自动切换到 {label}"));
        log::info!(
            "media recovery {reason:?} id={} position={position_ms}",
            self.id.get()
        );
        true
    }

    pub(super) fn change_stream(self, choice: Choice) {
        self.stall.cancel();
        let position = Duration::from_millis(self.position());
        let result = self
            .catalog
            .with(|session| Some(session.as_mut()?.choose(choice, position)));
        match result {
            Some(Ok(Some(source))) => {
                let play = self.status.with_untracked(|s| s.requested || s.playing);
                self.present(source, play);
            }
            Some(Ok(None)) => match choice {
                Choice::Automatic => self.message("已开启自动画质"),
                Choice::Video(_) => self.message("已固定当前画质"),
                _ => {}
            },
            _ => self.message("切换失败，已保留当前轨道"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguish_stalls_from_paused_output_errors_and_rejected_requests() {
        let mut state = Status {
            phase: "buffering".into(),
            ..Default::default()
        };
        assert!(!state.stalling());
        state.first_frame = true;
        assert!(state.stalling());
        state.released = true;
        assert!(!state.stalling());
        state.phase = "error".into();
        state.error_category = "decoder".into();
        assert_eq!(state.video_error(), None);
        state.video_failure = true;
        assert_eq!(state.video_error(), Some(Recovery::Decoder));
        state.error_category = "io".into();
        assert_eq!(state.video_error(), Some(Recovery::Routes));
        for category in ["audio_output", "drm", "http", "", "unknown"] {
            state.error_category = category.into();
            assert_eq!(state.video_error(), None);
        }
    }
}
