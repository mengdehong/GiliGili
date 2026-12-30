use std::{
    num::NonZeroU64,
    sync::{Arc, Mutex},
};

use app_core::{Application, links::Bvid, pgc::PlaybackEpisode, streams::VideoQuality};

pub use app_core::cast::{Device, Protocol, Session};

use crate::{catalog, playback};

#[derive(Clone)]
pub struct Target {
    pub bvid: Bvid,
    pub cid: NonZeroU64,
    pub episode: Option<PlaybackEpisode>,
    pub title: String,
    pub quality: u32,
}

impl Target {
    pub fn from_playback(
        detail: &catalog::Detail,
        clip: &catalog::Clip,
        playback: &playback::Playback,
    ) -> Option<Self> {
        if detail.local().is_some()
            || detail.video.interactive
            || playback.audio_only()
            || playback.is_limited()
        {
            return None;
        }
        let cid = clip.cid(detail).ok()?;
        let episode = match detail.series() {
            Some(series) => Some(
                crate::series::episode(&series.info, series.selected)
                    .ok()?
                    .playback(series.info.kind)?,
            ),
            None if detail.is_upload() => None,
            None => return None,
        };
        let quality = playback
            .current_video_quality()
            .unwrap_or_else(|| VideoQuality::default().code());
        Some(Self {
            bvid: detail.video.bvid.clone(),
            cid,
            episode,
            title: detail.video.title.clone(),
            quality,
        })
    }
}

pub fn discover(app: &Application, protocol: Protocol) -> Result<Vec<Device>, String> {
    app.casting().discover_cast_devices(protocol)
}

pub fn start(
    app: &Application,
    target: &Target,
    device: Device,
    position: f64,
) -> Result<Session, String> {
    let account = app.playback_account().map_err(|error| error.to_string())?;
    let media = app
        .casting()
        .cast_media(
            &target.bvid,
            target.cid,
            target.episode,
            target.quality,
            account.cookie.as_ref(),
        )
        .map_err(|error| error.to_string())?;
    device.start(media, &target.title, position.max(0.))
}

#[derive(Clone)]
pub struct ActiveSession {
    device: Device,
    inner: Arc<Mutex<Option<Session>>>,
}

impl ActiveSession {
    pub fn new(session: Session) -> Self {
        let device = session.device().clone();
        Self {
            device,
            inner: Arc::new(Mutex::new(Some(session))),
        }
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    pub fn play(&self) -> Result<(), String> {
        let guard = self
            .inner
            .lock()
            .map_err(|_| "投屏会话不可用。".to_owned())?;
        let Some(session) = guard.as_ref() else {
            return Err("投屏已停止。".into());
        };
        session.play()
    }

    pub fn pause(&self) -> Result<(), String> {
        let guard = self
            .inner
            .lock()
            .map_err(|_| "投屏会话不可用。".to_owned())?;
        let Some(session) = guard.as_ref() else {
            return Err("投屏已停止。".into());
        };
        session.pause()
    }

    pub fn seek(&self, position: f64) -> Result<(), String> {
        let guard = self
            .inner
            .lock()
            .map_err(|_| "投屏会话不可用。".to_owned())?;
        let Some(session) = guard.as_ref() else {
            return Err("投屏已停止。".into());
        };
        session.seek(position)
    }

    pub fn set_volume(&self, volume: u8) -> Result<(), String> {
        let guard = self
            .inner
            .lock()
            .map_err(|_| "投屏会话不可用。".to_owned())?;
        let Some(session) = guard.as_ref() else {
            return Err("投屏已停止。".into());
        };
        session.set_volume(volume)
    }

    pub fn stop(&self) -> Result<(), String> {
        let session = self
            .inner
            .lock()
            .map_err(|_| "投屏会话不可用。".to_owned())?
            .take();
        match session {
            Some(session) => session.stop(),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

    use app_core::cast::{DeviceId, Receiver, ReceiverPlayback};
    use media_core::source::Media;

    use super::*;

    struct StubPlayback {
        paused: Arc<AtomicBool>,
        volume: Arc<AtomicU8>,
        stopped: Arc<AtomicBool>,
    }

    impl ReceiverPlayback for StubPlayback {
        fn play(&self) -> Result<(), String> {
            self.paused.store(false, Ordering::SeqCst);
            Ok(())
        }

        fn pause(&self) -> Result<(), String> {
            self.paused.store(true, Ordering::SeqCst);
            Ok(())
        }

        fn seek(&self, _position: f64) -> Result<(), String> {
            Ok(())
        }

        fn set_volume(&self, volume: u8) -> Result<(), String> {
            self.volume.store(volume, Ordering::SeqCst);
            Ok(())
        }

        fn stop(self: Box<Self>) -> Result<(), String> {
            self.stopped.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    struct StubReceiver {
        paused: Arc<AtomicBool>,
        volume: Arc<AtomicU8>,
        stopped: Arc<AtomicBool>,
    }

    impl Receiver for StubReceiver {
        fn start(
            &self,
            _media: Media,
            _title: &str,
            _position: f64,
        ) -> Result<Box<dyn ReceiverPlayback>, String> {
            Ok(Box::new(StubPlayback {
                paused: self.paused.clone(),
                volume: self.volume.clone(),
                stopped: self.stopped.clone(),
            }))
        }
    }

    #[test]
    fn active_session_controls_and_stops_cleanly() {
        let paused = Arc::new(AtomicBool::new(false));
        let volume = Arc::new(AtomicU8::new(50));
        let stopped = Arc::new(AtomicBool::new(false));
        let device = Device::new(
            DeviceId::Dlna("uuid:test".into()),
            "客厅电视".into(),
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            StubReceiver {
                paused: paused.clone(),
                volume: volume.clone(),
                stopped: stopped.clone(),
            },
        );
        let session = device
            .start(
                Media {
                    audio_key: None,
                    volume: None,
                    candidates: vec![],
                    referer: String::new(),
                },
                "测试",
                0.,
            )
            .unwrap();
        let active = ActiveSession::new(session);
        assert_eq!(active.device().name, "客厅电视");
        active.pause().unwrap();
        assert!(paused.load(Ordering::SeqCst));
        active.play().unwrap();
        assert!(!paused.load(Ordering::SeqCst));
        active.seek(42.).unwrap();
        active.set_volume(80).unwrap();
        assert_eq!(volume.load(Ordering::SeqCst), 80);
        active.stop().unwrap();
        assert!(stopped.load(Ordering::SeqCst));
        assert!(active.pause().is_err());
        active.stop().unwrap();
    }
}
