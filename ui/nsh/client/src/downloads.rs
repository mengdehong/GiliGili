mod selection;
pub use selection::{Batch, Field, Item, MAX_BATCH, Selection};

use std::{num::NonZeroU32, sync::Arc};

pub use app_core::offline::{Key, Options, Progress, State, UpdateKind};
use app_core::{
    RequestError, VideoDetail,
    offline::{GroupKey, Metadata},
    streams::VideoQuality,
};
use media_core::source::LocalMedia;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NetworkKind {
    #[default]
    Unknown,
    Offline,
    Wifi,
    Cellular,
    Wired,
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetworkState {
    pub kind: NetworkKind,
    pub metered: bool,
}

impl NetworkState {
    pub const fn new(kind: NetworkKind, metered: bool) -> Self {
        Self { kind, metered }
    }

    pub const fn allows_wifi_only(self) -> bool {
        !self.metered && !matches!(self.kind, NetworkKind::Cellular | NetworkKind::Offline)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BackgroundProgress {
    pub active: bool,
    pub background_running: bool,
    pub transferring: bool,
    pub waiting_for_wifi: bool,
    pub active_count: usize,
    pub current_title: Option<String>,
    pub bytes: u64,
    pub total: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BatchReport {
    pub succeeded: usize,
    pub skipped: usize,
    pub failed: usize,
}

pub type BackgroundObserver = Arc<dyn Fn(BackgroundProgress) + Send + Sync>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Updated {
    pub subtitles: usize,
    pub chapters: usize,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Poster(String);

impl Poster {
    pub fn new(uri: String) -> Self {
        Self(uri)
    }

    pub fn uri(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Row {
    pub key: Key,
    pub title: String,
    pub cover: Option<Poster>,
    pub quality: Option<VideoQuality>,
    pub order: (u32, u32),
    pub group: GroupKey,
    pub state: State,
    pub progress: Progress,
    pub duration_ms: u64,
    pub position_ms: u64,
}

pub struct Snapshot {
    pub rows: Vec<Row>,
    pub hidden_complete: Vec<Row>,
    pub notice: Option<String>,
    pub waiting_for_wifi: bool,
}

pub struct OfflinePlayback {
    pub cover: Option<Poster>,
    pub season_kind: Option<app_core::pgc::SeasonKind>,
    pub detail: VideoDetail,
    pub media: LocalMedia,
    pub metadata: Metadata,
    pub position_ms: u64,
}

pub trait Backend: Send + Sync {
    fn media_bytes(&self) -> Result<u64, RequestError>;
    fn snapshot(&self, search: &str) -> Result<Snapshot, RequestError>;
    fn set_background_supported(&self, supported: bool) -> Result<(), RequestError>;
    fn set_background_observer(&self, observer: BackgroundObserver) -> Result<(), RequestError>;
    fn background_progress(&self) -> Result<BackgroundProgress, RequestError>;
    fn suspend_background(&self) -> Result<(), RequestError>;
    fn set_foreground(&self, foreground: bool) -> Result<(), RequestError>;
    fn set_wifi_only(&self, wifi_only: bool) -> Result<(), RequestError>;
    fn set_network(&self, network: NetworkState) -> Result<(), RequestError>;
    fn set_paused(&self, paused: bool) -> Result<(), RequestError>;
    fn pause(&self, key: &Key) -> Result<(), RequestError>;
    fn resume(&self, key: &Key) -> Result<(), RequestError>;
    fn remove(&self, key: &Key) -> Result<(), RequestError>;
    fn remove_many(&self, keys: &[Key]) -> Result<BatchReport, RequestError>;
    fn refresh_entry(
        &self,
        key: &Key,
        kind: UpdateKind,
        sponsor_server: Option<&url::Url>,
    ) -> Result<(), RequestError>;
    fn refresh_entries(
        &self,
        keys: &[Key],
        kind: UpdateKind,
        sponsor_server: Option<&url::Url>,
    ) -> Result<BatchReport, RequestError>;
    fn update_play_info(&self, key: &Key) -> Result<Updated, RequestError>;
    fn local(&self, key: &Key, remember: bool) -> Result<OfflinePlayback, RequestError>;
    fn danmaku(&self, key: &Key) -> Option<app_core::danmaku::Segment>;
    fn clear_positions(&self) -> Result<(), RequestError>;
    fn save_position(
        &self,
        key: &Key,
        position_ms: u64,
        recording: crate::history::Recording,
    ) -> Result<(), RequestError>;
    fn selection(
        &self,
        detail: &crate::catalog::Detail,
        part: NonZeroU32,
        preferred: (u32, Option<u32>),
    ) -> Result<Selection, RequestError>;
    fn enqueue(&self, batch: Batch) -> Result<usize, RequestError>;
}

#[derive(Clone)]
pub struct Downloads(Arc<dyn Backend>);

impl Downloads {
    pub fn new(backend: Arc<dyn Backend>) -> Self {
        Self(backend)
    }

    pub fn media_bytes(&self) -> Result<u64, RequestError> {
        self.0.media_bytes()
    }

    pub fn snapshot(&self, search: &str) -> Result<Snapshot, RequestError> {
        self.0.snapshot(search)
    }

    pub fn set_background_supported(&self, supported: bool) -> Result<(), RequestError> {
        self.0.set_background_supported(supported)
    }

    pub fn set_background_observer(
        &self,
        observer: BackgroundObserver,
    ) -> Result<(), RequestError> {
        self.0.set_background_observer(observer)
    }

    pub fn background_progress(&self) -> Result<BackgroundProgress, RequestError> {
        self.0.background_progress()
    }

    pub fn suspend_background(&self) -> Result<(), RequestError> {
        self.0.suspend_background()
    }

    pub fn set_foreground(&self, foreground: bool) -> Result<(), RequestError> {
        self.0.set_foreground(foreground)
    }

    pub fn set_wifi_only(&self, wifi_only: bool) -> Result<(), RequestError> {
        self.0.set_wifi_only(wifi_only)
    }

    pub fn set_network(&self, network: NetworkState) -> Result<(), RequestError> {
        self.0.set_network(network)
    }

    pub fn set_paused(&self, paused: bool) -> Result<(), RequestError> {
        self.0.set_paused(paused)
    }

    pub fn pause(&self, key: &Key) -> Result<(), RequestError> {
        self.0.pause(key)
    }

    pub fn resume(&self, key: &Key) -> Result<(), RequestError> {
        self.0.resume(key)
    }

    pub fn remove(&self, key: &Key) -> Result<(), RequestError> {
        self.0.remove(key)
    }

    pub fn remove_many(&self, keys: &[Key]) -> Result<BatchReport, RequestError> {
        self.0.remove_many(keys)
    }

    pub fn refresh_entry(
        &self,
        key: &Key,
        kind: UpdateKind,
        sponsor_server: Option<&url::Url>,
    ) -> Result<(), RequestError> {
        self.0.refresh_entry(key, kind, sponsor_server)
    }

    pub fn refresh_entries(
        &self,
        keys: &[Key],
        kind: UpdateKind,
        sponsor_server: Option<&url::Url>,
    ) -> Result<BatchReport, RequestError> {
        self.0.refresh_entries(keys, kind, sponsor_server)
    }

    pub fn update_play_info(&self, key: &Key) -> Result<Updated, RequestError> {
        self.0.update_play_info(key)
    }

    pub fn local(&self, key: &Key, remember: bool) -> Result<OfflinePlayback, RequestError> {
        self.0.local(key, remember)
    }

    pub fn danmaku(&self, key: &Key) -> Option<app_core::danmaku::Segment> {
        self.0.danmaku(key)
    }

    pub fn clear_positions(&self) -> Result<(), RequestError> {
        self.0.clear_positions()
    }

    pub fn save_position(
        &self,
        key: &Key,
        position_ms: u64,
        recording: crate::history::Recording,
    ) -> Result<(), RequestError> {
        self.0.save_position(key, position_ms, recording)
    }

    pub fn selection(
        &self,
        detail: &crate::catalog::Detail,
        part: NonZeroU32,
        preferred: (u32, Option<u32>),
    ) -> Result<Selection, RequestError> {
        self.0.selection(detail, part, preferred)
    }

    pub fn enqueue(&self, batch: Batch) -> Result<usize, RequestError> {
        self.0.enqueue(batch)
    }
}

pub(crate) fn failure(message: &str) -> RequestError {
    RequestError::Retryable(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_policy_distinguishes_unmetered_links_from_cellular_metered_and_offline() {
        for allowed in [
            NetworkState::new(NetworkKind::Wifi, false),
            NetworkState::new(NetworkKind::Wired, false),
            NetworkState::new(NetworkKind::Unknown, false),
            NetworkState::new(NetworkKind::Other, false),
        ] {
            assert!(allowed.allows_wifi_only(), "{allowed:?} should be allowed");
        }
        for blocked in [
            NetworkState::new(NetworkKind::Cellular, false),
            NetworkState::new(NetworkKind::Cellular, true),
            NetworkState::new(NetworkKind::Wifi, true),
            NetworkState::new(NetworkKind::Wired, true),
            NetworkState::new(NetworkKind::Offline, false),
        ] {
            assert!(!blocked.allows_wifi_only(), "{blocked:?} should be blocked");
        }
    }
}
