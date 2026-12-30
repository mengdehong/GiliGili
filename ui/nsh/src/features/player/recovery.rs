//! Native transport retries run first. One UI timer follows a single playing
//! -> buffering transition and is invalidated by user actions and replacement.
use nsh_client::playback::{Choice, Recovery};

use super::*;

impl NativeStatus {
    fn video_error(&self) -> Option<Recovery> {
        match self.state {
            NativeState::Error {
                category: NativeErrorCategory::Decoder,
                video_failure: true,
                ..
            } => Some(Recovery::Decoder),
            NativeState::Error {
                category: NativeErrorCategory::Io,
                video_failure: true,
                ..
            } => Some(Recovery::Routes),
            NativeState::Error { .. }
            | NativeState::Loading
            | NativeState::Buffering
            | NativeState::Playing
            | NativeState::Paused
            | NativeState::Ended { .. }
            | NativeState::Released => None,
        }
    }

    fn stalling(&self) -> bool {
        matches!(self.state, NativeState::Buffering) && self.first_frame && !self.playing
    }
}

impl Player {
    fn allowed(self, state: &NativeStatus) -> bool {
        !self.audio_only()
            && state.requested
            && state.foreground
            && self.session_id() == Some(state.id)
            && !self.access.get_untracked().is_limited()
            && !self.shell.in_pip.get_untracked()
            && !self.surface.get_untracked().blocks_recovery()
            && self.scrub.get_untracked().is_none()
            && untracked(lifecycle) != Lifecycle::Background
    }

    pub(super) fn observe_recovery(self, previous_playing: bool, next: &NativeStatus) -> bool {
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
            && self
                .session
                .with_untracked(SessionState::pending_seek)
                .is_none()
            && let Some(grace) =
                self.with_catalog_mut(|session| session?.stall_grace(crate::media_now()))
        {
            let id = next.id;
            self.stall.start(async move {
                timer(grace).await;
                let current = self.session.with_untracked(|state| match state {
                    SessionState::Active {
                        session_id,
                        native,
                        pending_seek: None,
                        ..
                    } if *session_id == id => Some(native.clone()),
                    SessionState::Active { .. }
                    | SessionState::Idle
                    | SessionState::CheckingResume { .. }
                    | SessionState::Resolving { .. }
                    | SessionState::Failed { .. } => None,
                });
                if let Some(current) = current
                    && current.stalling()
                    && self.allowed(&current)
                {
                    self.recover(Recovery::Stall, current.position_ms);
                }
            });
        }
        false
    }

    fn recover(self, reason: Recovery, position_ms: u64) -> bool {
        let Some((source, label)) = self.with_catalog_mut(|session| {
            let playback = session?;
            let source = playback.recover(reason, Duration::from_millis(position_ms))?;
            Some((source, playback.current_label()))
        }) else {
            return false;
        };
        self.present(source, true);
        self.message(format!("已自动切换到 {label}"));
        log::info!(
            "media recovery {reason:?} id={:?} position={position_ms}",
            self.session_id()
        );
        true
    }

    pub(super) fn change_stream(self, choice: Choice) {
        self.stall.cancel();
        let position = Duration::from_millis(self.position());
        let result = self.with_catalog_mut(|session| Some(session?.choose(choice, position)));
        match result {
            Some(Ok(Some(source))) => {
                let play = self
                    .session
                    .with_untracked(|s| s.is_requested() || s.is_playing());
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
        let mut raw = RawStatus {
            phase: "buffering".into(),
            ..Default::default()
        };
        assert!(!NativeStatus::from(raw.clone()).stalling());
        raw.first_frame = true;
        assert!(NativeStatus::from(raw.clone()).stalling());
        raw.released = true;
        assert!(!NativeStatus::from(raw.clone()).stalling());
        raw.phase = "error".into();
        raw.error_category = "decoder".into();
        assert_eq!(NativeStatus::from(raw.clone()).video_error(), None);
        raw.video_failure = true;
        assert_eq!(
            NativeStatus::from(raw.clone()).video_error(),
            Some(Recovery::Decoder)
        );
        raw.error_category = "io".into();
        assert_eq!(
            NativeStatus::from(raw.clone()).video_error(),
            Some(Recovery::Routes)
        );
        for category in ["audio_output", "drm", "http", "", "unknown"] {
            raw.error_category = category.into();
            assert_eq!(NativeStatus::from(raw.clone()).video_error(), None);
        }
    }
}
