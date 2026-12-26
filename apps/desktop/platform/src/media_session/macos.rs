use std::{
    future::pending,
    ptr::NonNull,
    time::{Duration, Instant},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use async_channel::Receiver;
use block2::RcBlock;
use futures_util::future::{Either, select};
use gpui_kit::{App, Task, Window};
use objc2::{AnyThread, rc::Retained, runtime::AnyObject};
use objc2_app_kit::NSImage;
use objc2_foundation::{NSData, NSMutableDictionary, NSNumber, NSString};
use objc2_media_player::*;

use super::{Command, Playback, Snapshot, Source};

enum NowPlayingState {
    Inactive,
    Active {
        session: Session,
        last_published: (Snapshot, Instant),
    },
}

enum ArtworkState {
    Empty,
    Loading {
        url: String,
        task: Task<Option<Vec<u8>>>,
    },
    Ready {
        url: String,
        artwork: Retained<MPMediaItemArtwork>,
    },
    Failed {
        url: String,
    },
}

impl ArtworkState {
    fn url(&self) -> Option<&str> {
        match self {
            Self::Empty => None,
            Self::Loading { url, .. } | Self::Ready { url, .. } | Self::Failed { url } => Some(url),
        }
    }

    fn artwork(&self) -> Option<&MPMediaItemArtwork> {
        match self {
            Self::Ready { artwork, .. } => Some(artwork),
            Self::Empty | Self::Loading { .. } | Self::Failed { .. } => None,
        }
    }
}

pub(super) fn start(source: impl Source, changes: Receiver<()>, _: &Window, cx: &App) -> Task<()> {
    cx.spawn(async move |cx| {
        let mut now_playing = NowPlayingState::Inactive;
        let mut artwork = ArtworkState::Empty;
        loop {
            let result = {
                let loaded = async {
                    match &mut artwork {
                        ArtworkState::Loading { task, .. } => task.await,
                        ArtworkState::Empty
                        | ArtworkState::Ready { .. }
                        | ArtworkState::Failed { .. } => pending::<Option<Vec<u8>>>().await,
                    }
                };
                let changed = changes.recv();
                futures_util::pin_mut!(loaded, changed);
                match select(changed, loaded).await {
                    Either::Left((Err(_), _)) => break,
                    Either::Left((Ok(()), _)) => None,
                    Either::Right((bytes, _)) => Some(bytes),
                }
            };
            let next = source.snapshot();
            let next_url = next.as_ref().and_then(|state| state.metadata.cover_url.as_deref());
            let mut artwork_changed = false;
            if next_url != artwork.url() {
                artwork = match next_url {
                    Some(url) => {
                        let url = url.to_owned();
                        let fetch_url = url.clone();
                        let source = source.clone();
                        let task = cx
                            .background_executor()
                            .spawn(async move { source.artwork(&fetch_url) });
                        ArtworkState::Loading { url, task }
                    }
                    None => ArtworkState::Empty,
                };
            } else if let Some(bytes) = result
                && let ArtworkState::Loading { url, .. } =
                    std::mem::replace(&mut artwork, ArtworkState::Empty)
            {
                artwork = match bytes.as_deref().and_then(make_artwork) {
                    Some(image) => {
                        artwork_changed = true;
                        ArtworkState::Ready { url, artwork: image }
                    }
                    None => ArtworkState::Failed { url },
                };
            }
            now_playing = match (now_playing, next) {
                (NowPlayingState::Inactive, None) | (NowPlayingState::Active { .. }, None) => {
                    NowPlayingState::Inactive
                }
                (NowPlayingState::Inactive, Some(next)) => {
                    let session = Session::new(source.clone());
                    let now = Instant::now();
                    session.publish(&next, artwork.artwork());
                    NowPlayingState::Active { session, last_published: (next, now) }
                }
                (NowPlayingState::Active { session, mut last_published }, Some(next)) => {
                    let now = Instant::now();
                    if artwork_changed
                        || changed(&last_published.0, &next, now.duration_since(last_published.1))
                    {
                        session.publish(&next, artwork.artwork());
                        last_published = (next, now);
                    }
                    NowPlayingState::Active { session, last_published }
                }
            };
        }
    })
}

fn changed(old: &Snapshot, next: &Snapshot, elapsed: Duration) -> bool {
    old.id != next.id
        || old.metadata != next.metadata
        || old.playback != next.playback
        || old.duration != next.duration
        || old.live != next.live
        || old.controllable != next.controllable
        || old.seek_revision != next.seek_revision
        || old.speed != next.speed
        || old.can_seek() != next.can_seek()
        || old.can_previous != next.can_previous
        || old.can_next != next.can_next
        || timeline_drifted(old, next, elapsed)
}

fn timeline_drifted(old: &Snapshot, next: &Snapshot, elapsed: Duration) -> bool {
    if next.live || next.duration.is_none() {
        return false;
    }
    if next.playback != Playback::Playing {
        return old.position != next.position;
    }
    let expected = old.position.as_secs_f64() + elapsed.as_secs_f64() * old.speed;
    (next.position.as_secs_f64() - expected).abs() >= 1.0
}

struct Binding {
    command: Retained<MPRemoteCommand>,
    target: Retained<AnyObject>,
}

impl Binding {
    fn new(
        command: Retained<MPRemoteCommand>,
        source: impl Source,
        track: Arc<AtomicU64>,
        map: fn(&MPRemoteCommandEvent) -> Option<Command>,
    ) -> Self {
        let block = RcBlock::new(move |event: NonNull<MPRemoteCommandEvent>| {
            let id = track.load(Ordering::Acquire);
            if let Some(command) = map(unsafe { event.as_ref() }) {
                source.dispatch(command, |track| track == id);
                MPRemoteCommandHandlerStatus::Success
            } else {
                MPRemoteCommandHandlerStatus::CommandFailed
            }
        });
        let target = unsafe { command.addTargetWithHandler(&block) };
        Self { command, target }
    }

    fn enable(&self, enabled: bool) {
        unsafe { self.command.setEnabled(enabled) }
    }
}

impl Drop for Binding {
    fn drop(&mut self) {
        self.enable(false);
        unsafe { self.command.removeTarget(Some(&self.target)) }
    }
}

struct Session {
    info: Retained<MPNowPlayingInfoCenter>,
    track: Arc<AtomicU64>,
    play: Binding,
    pause: Binding,
    toggle: Binding,
    previous: Binding,
    next: Binding,
    seek: Binding,
}

impl Session {
    fn new(source: impl Source) -> Self {
        let track = Arc::new(AtomicU64::new(0));
        let bind = |command, map| Binding::new(command, source.clone(), track.clone(), map);
        unsafe {
            let center = MPRemoteCommandCenter::sharedCommandCenter();
            Self {
                info: MPNowPlayingInfoCenter::defaultCenter(),
                play: bind(center.playCommand(), |_| Some(Command::Play)),
                pause: bind(center.pauseCommand(), |_| Some(Command::Pause)),
                toggle: bind(center.togglePlayPauseCommand(), |_| Some(Command::Toggle)),
                previous: bind(center.previousTrackCommand(), |_| Some(Command::Previous)),
                next: bind(center.nextTrackCommand(), |_| Some(Command::Next)),
                seek: bind(center.changePlaybackPositionCommand().into_super(), |event| {
                    let event = event.downcast_ref::<MPChangePlaybackPositionCommandEvent>()?;
                    Some(Command::SeekTo(event.positionTime()))
                }),
                track,
            }
        }
    }

    fn publish(&self, snapshot: &Snapshot, artwork: Option<&MPMediaItemArtwork>) {
        self.track.store(snapshot.id, Ordering::Release);
        self.play.enable(snapshot.controllable);
        self.toggle.enable(snapshot.controllable);
        self.pause.enable(snapshot.can_pause());
        self.previous.enable(snapshot.can_previous);
        self.next.enable(snapshot.can_next);
        self.seek.enable(snapshot.can_seek());

        let info = now_playing_info(snapshot, artwork);
        unsafe {
            self.info.setNowPlayingInfo(Some(&info));
            self.info.setPlaybackState(match snapshot.playback {
                Playback::Playing => MPNowPlayingPlaybackState::Playing,
                Playback::Paused => MPNowPlayingPlaybackState::Paused,
                Playback::Ended => MPNowPlayingPlaybackState::Stopped,
            });
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.track.store(0, Ordering::Release);
        unsafe {
            self.info.setPlaybackState(MPNowPlayingPlaybackState::Stopped);
            self.info.setNowPlayingInfo(None);
        }
    }
}

fn now_playing_info(
    snapshot: &Snapshot,
    artwork: Option<&MPMediaItemArtwork>,
) -> Retained<NSMutableDictionary<NSString, AnyObject>> {
    let info = NSMutableDictionary::<NSString, AnyObject>::new();
    let title = NSString::from_str(&snapshot.metadata.title);
    let rate = if snapshot.playback == Playback::Playing {
        snapshot.speed
    } else {
        0.
    };
    unsafe {
        info.insert(MPMediaItemPropertyTitle, &title);
        if let Some(artist) = &snapshot.metadata.artist {
            info.insert(MPMediaItemPropertyArtist, &NSString::from_str(artist));
        }
        if let Some(artwork) = artwork {
            info.insert(MPMediaItemPropertyArtwork, artwork);
        }
        info.insert(MPNowPlayingInfoPropertyPlaybackRate, &NSNumber::numberWithDouble(rate));
        if snapshot.live {
            info.insert(MPNowPlayingInfoPropertyIsLiveStream, &NSNumber::numberWithBool(true));
        } else if let Some(duration) = snapshot.duration {
            info.insert(
                MPMediaItemPropertyPlaybackDuration,
                &NSNumber::numberWithDouble(duration.as_secs_f64()),
            );
            info.insert(
                MPNowPlayingInfoPropertyElapsedPlaybackTime,
                &NSNumber::numberWithDouble(snapshot.position.as_secs_f64()),
            );
        }
    }
    info
}

fn make_artwork(bytes: &[u8]) -> Option<Retained<MPMediaItemArtwork>> {
    let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes))?;
    let size = image.size();
    let handler = RcBlock::new(move |_| NonNull::from(image.as_ref()));
    Some(unsafe {
        MPMediaItemArtwork::initWithBoundsSize_requestHandler(
            MPMediaItemArtwork::alloc(),
            size,
            &handler,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media_session::Metadata;

    fn playing() -> Snapshot {
        Snapshot {
            id: 1,
            metadata: Metadata {
                title: "Test video".into(),
                artist: Some("Test author".into()),
                cover_url: None,
            },
            playback: Playback::Playing,
            position: Duration::from_secs(13),
            duration: Some(Duration::from_secs(60)),
            seek_revision: 1,
            controllable: true,
            seekable: true,
            can_previous: true,
            can_next: true,
            live: false,
            speed: 1.5,
        }
    }

    #[test]
    fn system_clock_tracks_speed_and_reanchors_on_drift_and_seeks() {
        let old = playing();
        let elapsed = Duration::from_secs(2);
        let mut next = old.clone();
        next.position += Duration::from_secs(3);
        assert!(!changed(&old, &next, elapsed));
        assert!(changed(&old, &next, elapsed * 2));
        next.seek_revision += 1;
        assert!(changed(&old, &next, elapsed));
        next.seek_revision = old.seek_revision;
        next.playback = Playback::Paused;
        assert!(changed(&old, &next, elapsed));
    }

    #[test]
    fn now_playing_dictionary_omits_live_timeline_and_uses_confirmed_vod_position() {
        let mut snapshot = playing();
        let number = |info: &NSMutableDictionary<NSString, AnyObject>, key: &NSString| {
            info.objectForKey(key)
                .and_then(|value| value.downcast_ref::<NSNumber>().map(NSNumber::doubleValue))
        };
        let info = now_playing_info(&snapshot, None);
        unsafe {
            assert_eq!(number(&info, MPMediaItemPropertyPlaybackDuration), Some(60.));
            assert_eq!(number(&info, MPNowPlayingInfoPropertyElapsedPlaybackTime), Some(13.));
            assert_eq!(number(&info, MPNowPlayingInfoPropertyPlaybackRate), Some(1.5));
            assert!(info.objectForKey(MPMediaItemPropertyArtist).is_some());
        }
        snapshot.playback = Playback::Paused;
        snapshot.live = true;
        snapshot.duration = None;
        let info = now_playing_info(&snapshot, None);
        unsafe {
            assert_eq!(number(&info, MPMediaItemPropertyPlaybackDuration), None);
            assert_eq!(number(&info, MPNowPlayingInfoPropertyElapsedPlaybackTime), None);
            assert_eq!(number(&info, MPNowPlayingInfoPropertyIsLiveStream), Some(1.));
            assert_eq!(number(&info, MPNowPlayingInfoPropertyPlaybackRate), Some(0.));
        }
    }
}
