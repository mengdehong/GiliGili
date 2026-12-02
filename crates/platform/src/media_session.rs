#[cfg(target_os = "linux")]
#[path = "media_session/linux.rs"]
mod platform;
#[cfg(any(target_os = "macos", target_os = "windows"))]
#[path = "media_session/native.rs"]
mod platform;

use std::{sync::Arc, time::Duration};

use async_channel::Receiver;
use gpui_kit::{App, Task, Window};

pub enum Command {
    Play,
    Pause,
    Toggle,
    SeekBy(f64),
    SeekTo(f64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    Playing,
    Paused,
    Ended,
}

#[derive(Clone)]
pub struct Snapshot {
    pub id: u64,
    pub title: Arc<str>,
    pub playback: Playback,
    pub position: Duration,
    pub duration: Option<Duration>,
    pub seek_revision: u64,
    pub controllable: bool,
    pub seekable: bool,
    #[cfg(target_os = "linux")]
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

pub trait Source: Clone + Send + 'static {
    fn snapshot(&self) -> Option<Snapshot>;
    fn dispatch(&self, command: Command, matches_track: impl FnOnce(u64) -> bool);
}

pub fn start(source: impl Source, changes: Receiver<()>, window: &Window, cx: &App) -> Task<()> {
    platform::start(source, changes, window, cx)
}
