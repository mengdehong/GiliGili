#[cfg(target_os = "linux")]
#[path = "media_session/linux.rs"]
mod platform;
#[cfg(any(target_os = "macos", target_os = "windows"))]
#[path = "media_session/native.rs"]
mod platform;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use async_channel::{Receiver, Sender};
use gpui_kit::{AnyWindowHandle, App, Context, Global, Task, Window};

use crate::{
    playback::{AudioGate, Mode, Phase, Player, Status},
    preferences::media::WindowAudio,
};

pub(crate) enum Command {
    Play,
    Pause,
    Toggle,
    SeekBy(f64),
    SeekTo(f64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Playback {
    Playing,
    Paused,
    Ended,
}

#[derive(Clone)]
struct Snapshot {
    id: u64,
    title: Arc<str>,
    playback: Playback,
    position: Duration,
    duration: Option<Duration>,
    seek_revision: u64,
    controllable: bool,
    seekable: bool,
    #[cfg(target_os = "linux")]
    speed: f64,
}

impl Snapshot {
    fn can_pause(&self) -> bool {
        self.controllable && self.playback != Playback::Ended
    }

    fn can_seek(&self) -> bool {
        self.controllable && self.seekable
    }
}

struct Active {
    id: u64,
    title: Arc<str>,
    mode: Mode,
    commands: Sender<Command>,
    snapshot: Option<Snapshot>,
    audio: AudioGate,
}

#[derive(Default)]
struct Tracks {
    by_focus: Vec<Active>,
    window_audio: WindowAudio,
}

impl Tracks {
    fn sync_audio(&self) {
        if let Some((active, others)) = self.by_focus.split_last() {
            for track in others {
                track
                    .audio
                    .set_muted(self.window_audio == WindowAudio::Foreground);
            }
            active.audio.set_muted(false);
        }
    }
}

#[derive(Clone)]
struct Shared {
    tracks: Arc<Mutex<Tracks>>,
    changed: Sender<()>,
}

impl Shared {
    fn snapshot(&self) -> Option<Snapshot> {
        self.tracks
            .lock()
            .unwrap()
            .by_focus
            .last()?
            .snapshot
            .clone()
    }

    fn dispatch(&self, command: Command, matches_track: impl FnOnce(u64) -> bool) {
        let tracks = self.tracks.lock().unwrap();
        let Some(active) = tracks
            .by_focus
            .last()
            .filter(|active| matches_track(active.id))
        else {
            return;
        };
        let Some(snapshot) = &active.snapshot else {
            return;
        };
        let allowed = match command {
            Command::Play | Command::Toggle => snapshot.controllable,
            Command::Pause => snapshot.can_pause(),
            Command::SeekBy(_) => snapshot.can_seek(),
            Command::SeekTo(position) => {
                snapshot.can_seek()
                    && snapshot
                        .duration
                        .is_some_and(|duration| position <= duration.as_secs_f64())
            }
        };
        if allowed {
            let _ = active.commands.try_send(command);
        }
    }
}

struct Session {
    shared: Shared,
    changes: Receiver<()>,
    last_id: u64,
    backend: Option<(Option<AnyWindowHandle>, Task<()>)>,
}

impl Global for Session {}

pub(crate) fn init(window_audio: WindowAudio, cx: &mut App) {
    let (changed, changes) = async_channel::bounded(1);
    cx.set_global(Session {
        shared: Shared {
            tracks: Arc::new(Mutex::new(Tracks {
                window_audio,
                ..Tracks::default()
            })),
            changed,
        },
        changes,
        last_id: 0,
        backend: None,
    });
}

pub(crate) fn set_window_audio(window_audio: WindowAudio, cx: &App) {
    let mut tracks = cx.global::<Session>().shared.tracks.lock().unwrap();
    tracks.window_audio = window_audio;
    tracks.sync_audio();
}

fn ensure_backend(window: &Window, cx: &mut App) {
    let scope = cfg!(target_os = "windows").then(|| window.window_handle());
    let session = cx.global_mut::<Session>();
    if session
        .backend
        .as_ref()
        .is_none_or(|(window, _)| *window != scope)
    {
        session.backend = None;
        let shared = session.shared.clone();
        let changes = session.changes.clone();
        let backend = platform::start(shared, changes, window, cx);
        cx.global_mut::<Session>().backend = Some((scope, backend));
    }
}

pub(crate) struct Track {
    id: u64,
    shared: Shared,
    _commands: Task<()>,
}

impl Track {
    pub(crate) fn new<T: 'static>(
        title: String,
        mode: Mode,
        player: &Player,
        window: &Window,
        cx: &mut Context<T>,
        handle: fn(&mut T, Command, &mut Window, &mut Context<T>),
    ) -> Self {
        let session = cx.global_mut::<Session>();
        session.last_id += 1;
        let id = session.last_id;
        let shared = session.shared.clone();
        let (commands, receiver) = async_channel::unbounded();
        let track = Active {
            id,
            title: title.into(),
            mode,
            commands,
            snapshot: None,
            audio: player.audio_gate(),
        };
        let foreground = {
            let mut tracks = shared.tracks.lock().unwrap();
            let foreground = tracks.by_focus.is_empty() || window.is_window_active();
            let index = if foreground {
                tracks.by_focus.len()
            } else {
                tracks.by_focus.len() - 1
            };
            tracks.by_focus.insert(index, track);
            tracks.sync_audio();
            foreground
        };
        if foreground {
            ensure_backend(window, cx);
            let _ = shared.changed.try_send(());
        }
        let tracks = shared.tracks.clone();
        let commands = cx.spawn_in(window, async move |view, cx| {
            while let Ok(command) = receiver.recv().await {
                if !tracks
                    .lock()
                    .unwrap()
                    .by_focus
                    .last()
                    .is_some_and(|track| track.id == id)
                {
                    continue;
                }
                if view
                    .update_in(cx, |view, window, cx| handle(view, command, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            id,
            shared,
            _commands: commands,
        }
    }

    pub(crate) fn focus(&self, window: &Window, cx: &mut App) {
        {
            let mut tracks = self.shared.tracks.lock().unwrap();
            let Some(index) = tracks.by_focus.iter().position(|track| track.id == self.id) else {
                return;
            };
            tracks.by_focus[index..].rotate_left(1);
            tracks.sync_audio();
        }
        ensure_backend(window, cx);
        let _ = self.shared.changed.try_send(());
    }

    pub(crate) fn publish(&self, status: &Status, confirmed: Option<Duration>, controllable: bool) {
        let playback = match status.phase {
            Phase::Playing | Phase::Buffering => Playback::Playing,
            Phase::Paused => Playback::Paused,
            Phase::Ended => Playback::Ended,
            Phase::Loading | Phase::Failed(_) => return,
        };
        let mut tracks = self.shared.tracks.lock().unwrap();
        let focused = tracks
            .by_focus
            .last()
            .is_some_and(|track| track.id == self.id);
        let Some(active) = tracks
            .by_focus
            .iter_mut()
            .find(|active| active.id == self.id)
        else {
            return;
        };
        let (duration, position, seek_revision) = match active.mode {
            Mode::Live { .. } => (None, Duration::ZERO, 0),
            Mode::Video | Mode::Audio => {
                let duration = Duration::try_from_secs_f64(status.duration)
                    .ok()
                    .filter(|duration| !duration.is_zero());
                let (position, revision) = confirmed
                    .map(|position| (position, status.seek_revision))
                    .or_else(|| {
                        active
                            .snapshot
                            .as_ref()
                            .map(|snapshot| (snapshot.position, snapshot.seek_revision))
                    })
                    .unwrap_or_default();
                (duration, position, revision)
            }
        };
        active.snapshot = Some(Snapshot {
            id: self.id,
            title: active.title.clone(),
            playback,
            position,
            duration,
            seek_revision,
            controllable,
            seekable: duration.is_some() && status.seekable,
            #[cfg(target_os = "linux")]
            speed: status.speed,
        });
        if focused {
            let _ = self.shared.changed.try_send(());
        }
    }
}

impl Drop for Track {
    fn drop(&mut self) {
        let mut tracks = self.shared.tracks.lock().unwrap();
        if let Some(index) = tracks.by_focus.iter().position(|track| track.id == self.id) {
            let removed = tracks.by_focus.remove(index);
            removed.audio.set_muted(true);
            tracks.sync_audio();
            let _ = self.shared.changed.try_send(());
        }
    }
}
