#[cfg(target_os = "linux")]
#[path = "media_session/linux.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "media_session/macos.rs"]
mod platform;
#[cfg(target_os = "windows")]
#[path = "media_session/windows.rs"]
mod platform;

use std::{sync::Arc, time::Duration};

use async_channel::Receiver;
use gpui_kit::{App, Task, Window};

pub enum Command {
    Play,
    Pause,
    Toggle,
    Previous,
    Next,
    SeekBy(f64),
    SeekTo(f64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    Playing,
    Paused,
    Ended,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Metadata {
    pub title: Arc<str>,
    pub artist: Option<Arc<str>>,
    pub cover_url: Option<Arc<str>>,
}

#[derive(Clone)]
pub struct Snapshot {
    pub id: u64,
    pub metadata: Metadata,
    pub playback: Playback,
    pub position: Duration,
    pub duration: Option<Duration>,
    pub seek_revision: u64,
    pub controllable: bool,
    pub seekable: bool,
    pub can_previous: bool,
    pub can_next: bool,
    pub live: bool,
    pub speed: f64,
}

impl Snapshot {
    pub fn can_pause(&self) -> bool {
        self.controllable && self.playback != Playback::Ended
    }

    pub fn can_seek(&self) -> bool {
        self.controllable && self.seekable
    }
}

pub trait Source: Clone + Send + Sync + 'static {
    #[cfg(target_os = "macos")]
    fn artwork(&self, url: &str) -> Option<Vec<u8>>;
    fn snapshot(&self) -> Option<Snapshot>;
    fn dispatch(&self, command: Command, matches_track: impl FnOnce(u64) -> bool);
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
pub fn start(source: impl Source, changes: Receiver<()>, window: &Window, cx: &App) -> Task<()> {
    platform::start(source, changes, window, cx)
}

#[cfg(target_arch = "wasm32")]
pub fn start(_source: impl Source, _changes: Receiver<()>, _window: &Window, _cx: &App) -> Task<()> {
    Task::ready(())
}
