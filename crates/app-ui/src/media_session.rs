use std::{
    future::pending,
    sync::{Arc, Mutex},
    time::Duration,
};

use async_channel::{Receiver, Sender};
use gpui_kit::{AnyWindowHandle, App, Context, Global, Task, Window};

use platform::media_session::{self, Snapshot, Source};
pub(crate) use platform::media_session::{Command, Playback};

use crate::{
    desktop::is_wayland, playback::update_in_owner_window, preferences::media::WindowAudio,
};
use media_core::playback::{AudioGate, Mode, Phase, Player, Status};

#[derive(Clone, Copy, PartialEq, Eq, gpui_kit::Action)]
#[action(no_json)]
pub(crate) enum MenuAction {
    PlayPause,
    Mute,
    PictureInPicture,
    #[cfg(target_os = "macos")]
    Danmaku,
    #[cfg(target_os = "macos")]
    Captions,
    #[cfg(target_os = "macos")]
    Rate(u16),
    #[cfg(target_os = "macos")]
    Pin,
    #[cfg(target_os = "macos")]
    Theater,
    #[cfg(target_os = "macos")]
    Repeat,
    #[cfg(target_os = "macos")]
    Screenshot,
    #[cfg(target_os = "macos")]
    Rotate,
    #[cfg(target_os = "macos")]
    CopyTimeLink,
    #[cfg(target_os = "macos")]
    Stats,
}

pub(crate) enum TrackCommand {
    System(Command),
    Menu(MenuAction),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct MenuControls {
    pub muted: bool,
    pub pip: Option<bool>,
    pub danmaku: Option<bool>,
    pub captions: Option<bool>,
    pub rate: Option<u16>,
    #[cfg(target_os = "macos")]
    pub pinned: bool,
    #[cfg(target_os = "macos")]
    pub repeat: Option<bool>,
    #[cfg(target_os = "macos")]
    pub copy_time_link: bool,
    #[cfg(target_os = "macos")]
    pub video: Option<VideoMenuControls>,
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct VideoMenuControls {
    pub theater: Option<bool>,
    pub screenshot: bool,
    pub stats: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuItemState {
    Unavailable,
    Command,
    Toggle(bool),
}

impl MenuControls {
    pub(crate) fn item(&self, action: MenuAction) -> MenuItemState {
        use MenuItemState::{Command, Toggle, Unavailable};

        let toggle = |state: Option<bool>| state.map_or(Unavailable, Toggle);
        #[cfg(target_os = "macos")]
        let command = |available: bool| if available { Command } else { Unavailable };
        match action {
            MenuAction::PlayPause => Command,
            MenuAction::Mute => Toggle(self.muted),
            MenuAction::PictureInPicture => toggle(self.pip),
            #[cfg(target_os = "macos")]
            MenuAction::Danmaku => toggle(self.danmaku),
            #[cfg(target_os = "macos")]
            MenuAction::Captions => toggle(self.captions),
            #[cfg(target_os = "macos")]
            MenuAction::Rate(rate) => toggle(self.rate.map(|current| rate == current)),
            #[cfg(target_os = "macos")]
            MenuAction::Pin => Toggle(self.pinned),
            #[cfg(target_os = "macos")]
            MenuAction::Theater => toggle(self.video.and_then(|video| video.theater)),
            #[cfg(target_os = "macos")]
            MenuAction::Repeat => toggle(self.repeat),
            #[cfg(target_os = "macos")]
            MenuAction::Screenshot => command(self.video.is_some_and(|video| video.screenshot)),
            #[cfg(target_os = "macos")]
            MenuAction::Rotate => command(self.video.is_some()),
            #[cfg(target_os = "macos")]
            MenuAction::CopyTimeLink => command(self.copy_time_link),
            #[cfg(target_os = "macos")]
            MenuAction::Stats => command(self.video.is_some_and(|video| video.stats)),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct MenuPlayback {
    pub id: u64,
    pub title: Arc<str>,
    pub playback: Playback,
    pub controls: MenuControls,
}

struct Active {
    id: u64,
    title: Arc<str>,
    commands: Sender<TrackCommand>,
    snapshot: Option<Snapshot>,
    controls: MenuControls,
    audio: AudioGate,
}

impl Active {
    fn menu_playback(&self) -> Option<MenuPlayback> {
        let snapshot = self.snapshot.as_ref()?;
        Some(MenuPlayback {
            id: self.id,
            title: self.title.clone(),
            playback: snapshot.playback,
            controls: self.controls,
        })
    }
}

#[derive(Default)]
struct Tracks {
    by_focus: Vec<Active>,
    window_audio: WindowAudio,
}

impl Tracks {
    fn menu_track(&self) -> Option<&Active> {
        self.by_focus.iter().rev().find(|track| {
            track
                .snapshot
                .as_ref()
                .is_some_and(|state| state.controllable)
        })
    }

    fn menu_playback(&self) -> Option<MenuPlayback> {
        self.menu_track()?.menu_playback()
    }

    fn menu_track_for(&self, id: u64, action: MenuAction) -> Option<&Active> {
        self.menu_track().filter(|track| {
            track.id == id && track.controls.item(action) != MenuItemState::Unavailable
        })
    }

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
    menu_changed: Sender<()>,
}

impl Shared {
    fn insert(&self, track: Active, window: &Window, cx: &mut App) {
        let foreground = {
            let mut tracks = self.tracks.lock().unwrap();
            let foreground = tracks.by_focus.is_empty() || window.is_window_active();
            let before = tracks.menu_playback();
            let index = tracks.by_focus.len() - usize::from(!foreground);
            tracks.by_focus.insert(index, track);
            tracks.sync_audio();
            if before != tracks.menu_playback() {
                let _ = self.menu_changed.try_send(());
            }
            foreground
        };
        if foreground {
            ensure_backend(window, cx);
            let _ = self.changed.try_send(());
        }
    }

    fn remove(&self, id: u64) -> Option<Active> {
        let mut tracks = self.tracks.lock().unwrap();
        let index = tracks.by_focus.iter().position(|track| track.id == id)?;
        let before = tracks.menu_playback();
        let track = tracks.by_focus.remove(index);
        track.audio.set_muted(true);
        tracks.sync_audio();
        let _ = self.changed.try_send(());
        if before != tracks.menu_playback() {
            let _ = self.menu_changed.try_send(());
        }
        Some(track)
    }
}

impl Source for Shared {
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
            let _ = active.commands.try_send(TrackCommand::System(command));
        }
    }
}

struct Session {
    shared: Shared,
    changes: Receiver<()>,
    menu_changes: Receiver<()>,
    last_id: u64,
    backend: Option<(Option<AnyWindowHandle>, Task<()>)>,
}

impl Global for Session {}

pub(crate) fn init(window_audio: WindowAudio, cx: &mut App) {
    let (changed, changes) = async_channel::bounded(1);
    let (menu_changed, menu_changes) = async_channel::bounded(1);
    cx.set_global(Session {
        shared: Shared {
            tracks: Arc::new(Mutex::new(Tracks {
                window_audio,
                ..Tracks::default()
            })),
            changed,
            menu_changed,
        },
        changes,
        menu_changes,
        last_id: 0,
        backend: None,
    });
}

pub(crate) fn menu_changes(cx: &App) -> Receiver<()> {
    cx.global::<Session>().menu_changes.clone()
}

pub(crate) fn menu_playback(cx: &App) -> Option<MenuPlayback> {
    let tracks = cx.global::<Session>().shared.tracks.lock().unwrap();
    tracks.menu_playback()
}

pub(crate) fn run_menu_action(id: u64, action: MenuAction, cx: &App) {
    let tracks = cx.global::<Session>().shared.tracks.lock().unwrap();
    if let Some(active) = tracks.menu_track_for(id, action) {
        let _ = active.commands.try_send(TrackCommand::Menu(action));
    }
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
        let backend = media_session::start(shared, changes, window, cx);
        cx.global_mut::<Session>().backend = Some((scope, backend));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IdleSleepTarget {
    System,
    Window(AnyWindowHandle),
}

struct IdleSleepInhibition {
    target: IdleSleepTarget,
    _task: Task<()>,
}

impl IdleSleepInhibition {
    fn start(target: IdleSleepTarget, cx: &App) -> Self {
        let task = cx.spawn(async move |cx| {
            let _guard = match target {
                IdleSleepTarget::System => {
                    let inhibition = cx.update(|cx| cx.prevent_idle_sleep("GiliGili 正在播放媒体"));
                    match inhibition.await {
                        Ok(guard) => guard,
                        Err(error) => {
                            eprintln!("无法阻止播放期间的系统自动休眠（{error:#}）。");
                            return;
                        }
                    }
                }
                IdleSleepTarget::Window(window) => {
                    let Ok(Some(guard)) =
                        window.update(cx, |_, window, _| window.prevent_idle_while_visible())
                    else {
                        return;
                    };
                    guard
                }
            };
            pending::<()>().await;
        });
        Self {
            target,
            _task: task,
        }
    }
}

pub(crate) struct Track {
    id: u64,
    mode: Mode,
    shared: Shared,
    suspended: Option<Active>,
    idle_sleep_inhibition: Option<IdleSleepInhibition>,
    _commands: Task<()>,
}

impl Track {
    pub(crate) fn update_menu_controls(&self, update: impl FnOnce(&mut MenuControls)) {
        let mut tracks = self.shared.tracks.lock().unwrap();
        let before = tracks.menu_playback();
        if let Some(active) = tracks
            .by_focus
            .iter_mut()
            .find(|active| active.id == self.id)
        {
            update(&mut active.controls);
            if before != tracks.menu_playback() {
                let _ = self.shared.menu_changed.try_send(());
            }
        }
    }

    pub(crate) fn new<T: 'static>(
        title: String,
        mode: Mode,
        player: &dyn Player,
        window: &Window,
        cx: &mut Context<T>,
        handle: fn(&mut T, TrackCommand, &mut Window, &mut Context<T>),
    ) -> Self {
        let session = cx.global_mut::<Session>();
        session.last_id += 1;
        let id = session.last_id;
        let shared = session.shared.clone();
        let (commands, receiver) = async_channel::unbounded();
        let track = Active {
            id,
            title: title.into(),
            commands,
            snapshot: None,
            controls: MenuControls::default(),
            audio: player.audio_gate(),
        };
        shared.insert(track, window, cx);
        let tracks = shared.tracks.clone();
        let commands = cx.spawn_in(window, async move |view, cx| {
            while let Ok(command) = receiver.recv().await {
                let selected = {
                    let tracks = tracks.lock().unwrap();
                    match command {
                        TrackCommand::System(_) => {
                            tracks.by_focus.last().is_some_and(|track| track.id == id)
                        }
                        TrackCommand::Menu(action) => tracks.menu_track_for(id, action).is_some(),
                    }
                };
                if !selected {
                    continue;
                }
                let dispatched = update_in_owner_window(&view, cx, |view, window, cx| {
                    handle(view, command, window, cx);
                });
                if dispatched.is_err() {
                    break;
                }
            }
        });
        Self {
            id,
            mode,
            shared,
            suspended: None,
            idle_sleep_inhibition: None,
            _commands: commands,
        }
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn sync_idle_sleep_inhibition(
        &mut self,
        status: &Status,
        video_window: Option<AnyWindowHandle>,
        cx: &App,
    ) {
        let target = if self.suspended.is_some()
            || !matches!(status.phase, Phase::Playing | Phase::Buffering)
        {
            None
        } else if is_wayland(cx) {
            video_window
                .filter(|_| {
                    matches!(self.mode, Mode::Video | Mode::Live { audio_only: false })
                        && status.display_size.is_some()
                })
                .map(IdleSleepTarget::Window)
        } else {
            Some(IdleSleepTarget::System)
        };
        if self
            .idle_sleep_inhibition
            .as_ref()
            .map(|active| active.target)
            != target
        {
            self.idle_sleep_inhibition =
                target.map(|target| IdleSleepInhibition::start(target, cx));
        }
    }

    pub(crate) fn release_idle_sleep_inhibition(&mut self) {
        self.idle_sleep_inhibition = None;
    }

    pub(crate) fn suspend(&mut self) {
        self.release_idle_sleep_inhibition();
        if self.suspended.is_none() {
            self.suspended = self.shared.remove(self.id);
        }
    }

    pub(crate) fn resume(&mut self, window: &Window, cx: &mut App) {
        if let Some(track) = self.suspended.take() {
            self.shared.insert(track, window, cx);
        }
    }

    pub(crate) fn focus(&self, window: &Window, cx: &mut App) {
        {
            let mut tracks = self.shared.tracks.lock().unwrap();
            let Some(index) = tracks.by_focus.iter().position(|track| track.id == self.id) else {
                return;
            };
            let before = tracks.menu_playback();
            tracks.by_focus[index..].rotate_left(1);
            tracks.sync_audio();
            if before != tracks.menu_playback() {
                let _ = self.shared.menu_changed.try_send(());
            }
        }
        ensure_backend(window, cx);
        let _ = self.shared.changed.try_send(());
    }

    pub(crate) fn publish(
        &self,
        status: &Status,
        confirmed: Option<Duration>,
        controllable: bool,
        controls: MenuControls,
    ) {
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
        let before = tracks.menu_playback();
        let Some(active) = tracks
            .by_focus
            .iter_mut()
            .find(|active| active.id == self.id)
        else {
            return;
        };
        let (duration, position, seek_revision) = match self.mode {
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
        active.controls = controls;
        if focused {
            let _ = self.shared.changed.try_send(());
        }
        if before != tracks.menu_playback() {
            let _ = self.shared.menu_changed.try_send(());
        }
    }
}

impl Drop for Track {
    fn drop(&mut self) {
        self.shared.remove(self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u64, controllable: Option<bool>) -> Active {
        let title: Arc<str> = format!("Track {id}").into();
        Active {
            id,
            title: title.clone(),
            commands: async_channel::unbounded().0,
            snapshot: controllable.map(|controllable| Snapshot {
                id,
                title,
                playback: Playback::Playing,
                position: Duration::ZERO,
                duration: None,
                seek_revision: 0,
                controllable,
                seekable: false,
                #[cfg(target_os = "linux")]
                speed: 1.,
            }),
            controls: MenuControls::default(),
            audio: AudioGate::default(),
        }
    }

    #[test]
    fn playback_menu_skips_pending_and_uncontrollable_tracks() {
        let mut tracks = Tracks {
            by_focus: vec![track(1, Some(true)), track(2, Some(false)), track(3, None)],
            ..Tracks::default()
        };
        assert_eq!(tracks.menu_playback().map(|state| state.id), Some(1));
        assert!(tracks.menu_track_for(1, MenuAction::Mute).is_some());
        assert!(
            tracks
                .menu_track_for(1, MenuAction::PictureInPicture)
                .is_none()
        );

        tracks.by_focus.push(track(4, Some(true)));
        assert_eq!(tracks.menu_playback().map(|state| state.id), Some(4));
        assert!(tracks.menu_track_for(1, MenuAction::Mute).is_none());
    }
}
