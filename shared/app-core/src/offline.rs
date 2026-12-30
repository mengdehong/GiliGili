use std::{
    collections::{BTreeSet, HashSet},
    io::{self, Read},
    num::NonZeroU64,
    path::{Path, PathBuf},
    time::Duration,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use http::HeaderValue;
use media_core::{
    source::{LocalMedia, TrackVolume},
    time::Instant,
};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    Application,
    accounts::{AccountReader, AccountScope, AccountSelection, Identity, Purpose, account_cookie},
    download::{Catalog, Episode, EpisodeIndex, Group, GroupKind, Marker, OfflineDownloads, Subtitle},
    links::Bvid,
    streams::VideoQuality,
};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct Key {
    pub bvid: Bvid,
    pub cid: NonZeroU64,
    pub kind: Kind,
}

impl Key {
    pub fn storage_id(&self) -> String {
        match self.kind {
            Kind::Video => self.cid.to_string(),
            Kind::Audio => format!("{}.audio", self.cid),
        }
    }
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Kind {
    Video,
    Audio,
}

impl Kind {
    pub fn key(self, episode: &Episode) -> Key {
        Key {
            bvid: episode.bvid.clone(),
            cid: episode.cid,
            kind: self,
        }
    }

    pub fn available(self, catalog: &Catalog, entries: &[Entry]) -> BTreeSet<EpisodeIndex> {
        let queued: HashSet<_> = entries
            .iter()
            .filter(|entry| entry.options.kind() == self)
            .map(|entry| (&entry.episode.bvid, entry.episode.cid))
            .collect();
        catalog
            .entries()
            .filter_map(|(id, episode)| (!queued.contains(&(&episode.bvid, episode.cid))).then_some(id))
            .collect()
    }

    pub fn options(self, video: Option<u32>, audio: Option<u32>, play_info: bool) -> Option<Options> {
        match self {
            Self::Video => Some(Options::Video { video: video?, audio, play_info }),
            Self::Audio => Some(Options::Audio { audio_quality: audio? }),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Options {
    Video { video: u32, audio: Option<u32>, play_info: bool },
    Audio { audio_quality: u32 },
}

impl Options {
    pub fn kind(self) -> Kind {
        match self {
            Self::Video { .. } => Kind::Video,
            Self::Audio { .. } => Kind::Audio,
        }
    }

    pub fn request_quality(self) -> u32 {
        match self {
            Self::Video { video, .. } => video,
            Self::Audio { .. } => VideoQuality::P8k.code(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Queued,
    Downloading,
    Paused,
    Failed(String),
    Complete,
    Removing,
    DeleteFailed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub bytes: u64,
    pub total: Option<u64>,
}

fn is_empty_progress(progress: &Progress) -> bool {
    *progress == Progress::default()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub episode: Episode,
    pub options: Options,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account: Option<Identity>,
    pub state: State,
    pub position_ms: u64,
    root: PathBuf,
    #[serde(default, skip_serializing_if = "is_empty_progress")]
    pub progress: Progress,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GroupKey {
    Album(GroupKind, NonZeroU64),
    Video(Bvid),
}

pub struct Query(String);

impl Query {
    pub fn new(text: &str) -> Self {
        Self(text.trim().to_lowercase())
    }

    pub fn matches(&self, entry: &Entry) -> bool {
        let episode = &entry.episode;
        self.0.is_empty()
            || [
                episode.title.as_str(),
                episode.video_title.as_str(),
                episode.bvid.as_str(),
                entry.group_title(),
            ]
            .into_iter()
            .any(|text| text.to_lowercase().contains(&self.0))
    }
}

impl Entry {
    pub fn group_key(&self) -> GroupKey {
        self.episode.group.as_ref().map_or_else(
            || GroupKey::Video(self.episode.bvid.clone()),
            |group| GroupKey::Album(group.kind, group.id),
        )
    }

    pub fn group_title(&self) -> &str {
        self.episode
            .group
            .as_ref()
            .map_or(&self.episode.video_title, |group| group.title.as_str())
    }

    pub fn episode_order(&self) -> (u32, u32) {
        (
            self.episode.group.as_ref().map_or(0, |group| group.order),
            self.episode.part.get(),
        )
    }

    pub fn key(&self) -> Key {
        self.options.kind().key(&self.episode)
    }

    pub fn has_key(&self, key: &Key) -> bool {
        self.episode.cid == key.cid && self.episode.bvid == key.bvid && self.options.kind() == key.kind
    }

    pub fn new(episode: Episode, options: Options, account: Identity, root: PathBuf) -> Self {
        Self {
            episode,
            options,
            account: Some(account),
            state: State::Queued,
            position_ms: 0,
            root,
            progress: Progress::default(),
        }
    }

    pub fn directory(&self) -> PathBuf {
        self.root
            .join("giligili-cache")
            .join(self.episode.bvid.as_str())
            .join(self.key().storage_id())
    }

    pub fn recover(&mut self, cached_duration: impl FnOnce() -> Result<Option<u64>, String>) -> bool {
        if matches!(self.state, State::Complete | State::Removing | State::DeleteFailed(_)) {
            return false;
        }
        let (state, duration) = match cached_duration() {
            Ok(Some(duration)) => (State::Complete, Some(duration)),
            Ok(None) if self.state == State::Downloading => (State::Queued, None),
            Ok(None) => return false,
            Err(error) => (State::Failed(error), None),
        };
        if state == self.state {
            return false;
        }
        self.state = state;
        if let Some(duration) = duration {
            self.episode.duration_ms = duration;
        }
        true
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Metadata {
    pub subtitles: Vec<Subtitle>,
    pub chapters: Vec<Marker>,
    pub clips: Vec<Marker>,
    pub volume: Option<TrackVolume>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateKind {
    Danmaku,
    Sponsor,
    Group,
    Volume,
    PlayInfo,
}

impl UpdateKind {
    pub const ALL: [Self; 5] = [Self::Danmaku, Self::Sponsor, Self::Group, Self::Volume, Self::PlayInfo];

    pub fn label(self) -> &'static str {
        match self {
            Self::Danmaku => "弹幕",
            Self::Sponsor => "空降片段",
            Self::Group => "合集信息",
            Self::Volume => "音量均衡",
            Self::PlayInfo => "字幕和分段信息",
        }
    }
}

#[derive(Clone, Copy)]
pub enum MediaContent {
    Full(Option<u64>),
    Partial { start: u64, end: u64, total: u64 },
}

impl MediaContent {
    pub fn size(self) -> Option<u64> {
        match self {
            Self::Full(size) => size,
            Self::Partial { total, .. } => Some(total),
        }
    }
}

pub struct MediaResponse {
    pub content: MediaContent,
    pub etag: Option<String>,
    pub body: Box<dyn Read>,
}

pub trait MediaTransport {
    fn request(
        &self,
        url: &str,
        referer: &str,
        start: u64,
        end: Option<u64>,
    ) -> Result<MediaResponse, String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaAvailability {
    Available { bytes: u64 },
    Incomplete,
    ReadError(io::ErrorKind),
}

#[derive(Default)]
pub struct DownloadBandwidth {
    transfers: AtomicUsize,
    playing: AtomicUsize,
    buffering: AtomicUsize,
}

pub struct OnlinePlayback {
    bandwidth: Arc<DownloadBandwidth>,
    demand: Option<Demand>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Demand {
    Playing,
    Buffering,
}

impl OnlinePlayback {
    pub fn update(&mut self, phase: &media_core::playback::Phase) {
        use media_core::playback::Phase;
        self.set(match phase {
            Phase::Playing => Some(Demand::Playing),
            Phase::Loading | Phase::Buffering => Some(Demand::Buffering),
            Phase::Paused | Phase::Ended | Phase::Failed(_) => None,
        });
    }

    pub fn suspend(&mut self) {
        self.set(None);
    }

    fn set(&mut self, demand: Option<Demand>) {
        if self.demand == demand {
            return;
        }
        let count = |mode| match mode {
            Demand::Playing => &self.bandwidth.playing,
            Demand::Buffering => &self.bandwidth.buffering,
        };
        if let Some(next) = demand {
            count(next).fetch_add(1, Ordering::Relaxed);
        }
        if let Some(previous) = self.demand {
            count(previous).fetch_sub(1, Ordering::Relaxed);
        }
        self.demand = demand;
    }
}

impl Drop for OnlinePlayback {
    fn drop(&mut self) {
        self.suspend();
    }
}

struct BandwidthShare<'a>(&'a AtomicUsize);

impl Drop for BandwidthShare<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl DownloadBandwidth {
    fn share(&self) -> BandwidthShare<'_> {
        self.transfers.fetch_add(1, Ordering::Relaxed);
        BandwidthShare(&self.transfers)
    }

    fn target_time(&self, bytes: usize) -> Duration {
        let bytes_per_second = if self.buffering.load(Ordering::Relaxed) > 0 {
            64 * 1024
        } else if self.playing.load(Ordering::Relaxed) > 0 {
            512 * 1024
        } else {
            return Duration::ZERO;
        };
        let transfers = self.transfers.load(Ordering::Relaxed).max(1);
        Duration::try_from_secs_f64(bytes as f64 * transfers as f64 / f64::from(bytes_per_second))
            .unwrap_or(Duration::ZERO)
    }

    pub fn pace(&self, start: Instant, bytes: usize, cancelled: &AtomicBool) {
        while !cancelled.load(Ordering::Relaxed) {
            let remaining = self.target_time(bytes).saturating_sub(start.elapsed());
            if remaining.is_zero() {
                break;
            }
            #[cfg(not(target_arch = "wasm32"))]
            std::thread::sleep(remaining.min(Duration::from_millis(50)));
            #[cfg(target_arch = "wasm32")]
            break;
        }
    }
}

pub struct FetchContext<'a> {
    pub cookie: Option<&'a HeaderValue>,
    pub sponsor_server: Option<&'a Url>,
}

pub trait OfflineFiles: Send + Sync {
    fn open_queue(&self) -> Result<Box<dyn QueueStore>, String>;
    fn default_path(&self) -> Result<PathBuf, String>;
    fn prepare_directory(&self, path: &Path) -> io::Result<PathBuf>;
    fn cover(&self, entry: &Entry) -> Option<PathBuf>;
    fn metadata(&self, entry: &Entry) -> io::Result<Metadata>;
    fn media(&self, entry: &Entry) -> io::Result<LocalMedia>;
    fn danmaku(&self, entry: &Entry) -> io::Result<Vec<u8>>;

    fn media_availability(&self, entry: &Entry) -> MediaAvailability;

    fn download(
        &self,
        remote: &dyn OfflineDownloads,
        entry: &Entry,
        fetch: FetchContext<'_>,
        bandwidth: &DownloadBandwidth,
        cancelled: &AtomicBool,
        report: &mut dyn FnMut(Progress),
    ) -> Result<u64, String>;

    fn refresh(
        &self,
        remote: &dyn OfflineDownloads,
        entry: &Entry,
        kind: UpdateKind,
        fetch: FetchContext<'_>,
    ) -> Result<RefreshChange, String>;
}

pub enum RefreshChange {
    Metadata,
    Group(Option<Group>),
}

pub enum TransferEvent {
    Progress(Progress),
    Finished(Result<u64, String>),
}

impl Application {
    pub fn offline(&self) -> &dyn OfflineFiles {
        self.offline.as_ref()
    }

    pub fn online_playback(&self) -> OnlinePlayback {
        let mut playback = OnlinePlayback { bandwidth: self.bandwidth.clone(), demand: None };
        playback.set(Some(Demand::Buffering));
        playback
    }

    pub fn download_offline(
        &self,
        entry: &Entry,
        sponsor_server: Option<&Url>,
        cancelled: &AtomicBool,
        mut report: impl FnMut(Progress),
    ) -> Result<u64, String> {
        let accounts = self.accounts()?;
        let cookie = download_cookie(accounts.as_ref(), entry.account)?;
        crate::network::ReadContext::background(|| {
            let _share = self.bandwidth.share();
            self.offline.download(
                self.remote.as_ref(),
                entry,
                FetchContext { cookie: cookie.as_ref(), sponsor_server },
                &self.bandwidth,
                cancelled,
                &mut report,
            )
        })
    }

    pub fn refresh_offline(
        &self,
        entry: &Entry,
        kind: UpdateKind,
        fetch: FetchContext<'_>,
    ) -> Result<RefreshChange, String> {
        self.offline.refresh(self.remote.as_ref(), entry, kind, fetch)
    }

    /// Resolve the same credentials as the original transfer. Keep the
    /// caller's read context so navigation can cancel a pending refresh.
    pub fn refresh_download(&self, entry: &Entry, kind: UpdateKind) -> Result<RefreshChange, String> {
        let accounts = self.accounts()?;
        let cookie = download_cookie(accounts.as_ref(), entry.account)?;
        self.refresh_offline(entry, kind, FetchContext { cookie: cookie.as_ref(), sponsor_server: None })
    }
}

fn download_cookie(
    accounts: &dyn AccountReader,
    queued_as: Option<Identity>,
) -> Result<Option<HeaderValue>, String> {
    let identity = match queued_as {
        Some(identity) => identity,
        None => accounts.selected(Purpose::Playback)?,
    };
    let (session, buvid) =
        AccountSelection::read_identity(accounts, identity, AccountScope::IncludeGuest)?
            .require_saved("下载任务的取流账号已移除，请登录原账号或重新添加任务。")?;
    Ok(account_cookie(session.as_ref(), buvid.as_ref()))
}

pub trait QueueStore: Send {
    fn entries(&self) -> &[Entry];
    fn get(&self, key: &Key) -> Option<&Entry> {
        self.entries().iter().find(|entry| entry.has_key(key))
    }
    fn enqueue(
        &mut self,
        episodes: Vec<Episode>,
        options: Options,
        account: Identity,
        root: &Path,
    ) -> Result<usize, String>;
    fn replace(&mut self, entry: Entry) -> Result<(), String>;
    fn replace_async(&mut self, entry: Entry, on_done: Box<dyn FnOnce(Result<(), String>) + Send>) {
        let result = self.replace(entry);
        on_done(result);
    }
    fn last_write_failed(&self, _key: &Key) -> bool {
        false
    }
    fn flush_handle(&self) -> Option<Box<dyn FnOnce() + Send>> {
        None
    }
    /// Apply the matching transitions in one transaction, preserving queue order.
    fn update_entries(&mut self, change: fn(&Entry) -> Option<Entry>) -> Result<(), String>;
    fn progress(&mut self, key: &Key, progress: Progress);
    fn refresh_progress(&mut self, key: &Key);
    fn finish_removal(&mut self, key: &Key) -> Result<(), String>;
}

pub struct Scheduler {
    limit: usize,
    active: Vec<Running>,
    next: Option<Key>,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::with_limit(1)
    }
}

struct Running {
    key: Key,
    stop: Arc<AtomicBool>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Scheduler {
    pub fn with_limit(limit: usize) -> Self {
        Self {
            limit: limit.max(1),
            active: Vec::new(),
            next: None,
        }
    }

    pub fn priority(&self) -> Option<&Key> {
        self.next.as_ref()
    }

    fn stop(&self, key: &Key) -> bool {
        let Some(running) = self.active.iter().find(|running| running.key == *key) else {
            return false;
        };
        running.stop.store(true, Ordering::Relaxed);
        true
    }

    fn stop_all(&self) {
        for running in &self.active {
            running.stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn hold_active(&mut self, queue: &mut dyn QueueStore) -> Result<(), String> {
        self.stop_all();
        if let Some(entry) = queue.entries().iter().find(|entry| entry.state == State::Downloading) {
            self.next = Some(entry.key());
        }
        queue.update_entries(|entry| {
            (entry.state == State::Downloading).then(|| Entry { state: State::Queued, ..entry.clone() })
        })
    }

    /// Pausing is also a lifecycle boundary. Cancel active I/O even when
    /// the disk is full. Resuming never retries failed or removed entries.
    pub fn set_paused(&mut self, queue: &mut dyn QueueStore, paused: bool) -> Result<(), String> {
        if paused {
            self.stop_all();
            self.next = None;
            queue.update_entries(|e| {
                matches!(e.state, State::Queued | State::Downloading)
                    .then(|| Entry { state: State::Paused, ..e.clone() })
            })
        } else {
            queue.update_entries(|e| {
                (e.state == State::Paused).then(|| Entry { state: State::Queued, ..e.clone() })
            })
        }
    }

    pub fn clear_positions(queue: &mut dyn QueueStore) -> Result<(), String> {
        queue.update_entries(|e| (e.position_ms != 0).then(|| Entry { position_ms: 0, ..e.clone() }))
    }

    pub fn start(
        &mut self,
        queue: &mut dyn QueueStore,
    ) -> Result<Option<(Entry, Arc<AtomicBool>)>, String> {
        if self.active.len() >= self.limit {
            return Ok(None);
        }
        let ready = |entry: &Entry| {
            entry.state == State::Queued
                && !self.active.iter().any(|running| entry.has_key(&running.key))
        };
        let Some(entry) = self
            .next
            .as_ref()
            .and_then(|key| queue.get(key))
            .filter(|entry| ready(entry))
            .or_else(|| queue.entries().iter().find(|entry| ready(entry)))
            .cloned()
        else {
            return Ok(None);
        };

        let key = entry.key();
        edit(queue, &key, |entry| entry.state = State::Downloading)?;
        if self.next.as_ref() == Some(&key) {
            self.next = None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.active.push(Running { key, stop: stop.clone() });
        Ok(Some((entry, stop)))
    }

    pub fn activate(&mut self, queue: &mut dyn QueueStore, key: &Key) -> Result<bool, String> {
        let Some(entry) = queue.get(key) else {
            return Ok(false);
        };
        match entry.state {
            State::Downloading => {
                edit(queue, key, |entry| entry.state = State::Paused)?;
                self.stop(key);
                Ok(true)
            }
            State::Queued | State::Paused | State::Failed(_) => self.prioritize(queue, key),
            State::Complete | State::Removing | State::DeleteFailed(_) => Ok(false),
        }
    }

    pub fn retry_cached(&mut self, queue: &mut dyn QueueStore, key: &Key) -> Result<bool, String> {
        if !queue.get(key).is_some_and(|entry| entry.state == State::Complete) {
            return Ok(false);
        }
        self.prioritize(queue, key)
    }

    fn prioritize(&mut self, queue: &mut dyn QueueStore, key: &Key) -> Result<bool, String> {
        edit(queue, key, |entry| entry.state = State::Queued)?;
        self.next = Some(key.clone());
        Ok(true)
    }

    pub fn remove(&mut self, queue: &mut dyn QueueStore, key: &Key) -> Result<(), String> {
        edit(queue, key, |entry| entry.state = State::Removing)?;
        if self.next.as_ref() == Some(key) {
            self.next = None;
        }
        if !self.stop(key) {
            queue.finish_removal(key)?;
        }
        Ok(())
    }

    fn position_update(queue: &dyn QueueStore, key: &Key, position_ms: u64) -> Option<Entry> {
        let entry = queue.get(key)?;
        if entry.state != State::Complete
            || (entry.position_ms == position_ms && !queue.last_write_failed(key))
        {
            return None;
        }
        let mut update = entry.clone();
        update.position_ms = position_ms;
        Some(update)
    }

    pub fn save_position(
        queue: &mut dyn QueueStore,
        key: &Key,
        position_ms: u64,
    ) -> Result<bool, String> {
        let Some(entry) = Self::position_update(queue, key, position_ms) else {
            return Ok(false);
        };
        queue.replace(entry)?;
        Ok(true)
    }

    pub fn save_position_async(
        queue: &mut dyn QueueStore,
        key: &Key,
        position_ms: u64,
        on_done: Box<dyn FnOnce(Result<(), String>) + Send>,
    ) -> bool {
        let Some(entry) = Self::position_update(queue, key, position_ms) else {
            return false;
        };
        queue.replace_async(entry, on_done);
        true
    }

    pub fn finish(
        &mut self,
        queue: &mut dyn QueueStore,
        key: &Key,
        result: Result<u64, String>,
    ) -> Result<(), String> {
        let Some(index) = self.active.iter().position(|running| running.key == *key) else {
            return Ok(());
        };
        self.active.swap_remove(index);
        queue.refresh_progress(key);
        if matches!(queue.get(key).map(|entry| &entry.state), Some(State::Removing)) {
            queue.finish_removal(key)
        } else {
            edit(queue, key, |entry| match result {
                Ok(duration) => {
                    entry.episode.duration_ms = duration;
                    entry.state = State::Complete;
                }
                Err(message) if entry.state == State::Downloading => {
                    entry.state = State::Failed(message)
                }
                Err(_) => {}
            })
        }
    }

    pub fn report_progress(&self, queue: &mut dyn QueueStore, key: &Key, progress: Progress) {
        if self
            .active
            .iter()
            .any(|running| running.key == *key && !running.stop.load(Ordering::Relaxed))
        {
            queue.progress(key, progress);
        }
    }

    pub fn transfer_event(
        &mut self,
        queue: &mut dyn QueueStore,
        key: &Key,
        event: TransferEvent,
    ) -> Result<(), String> {
        match event {
            TransferEvent::Progress(progress) => {
                self.report_progress(queue, key, progress);
                Ok(())
            }
            TransferEvent::Finished(result) => self.finish(queue, key, result),
        }
    }

    pub fn refresh_entries(queue: &dyn QueueStore, keys: &[Key]) -> Vec<Entry> {
        keys.iter()
            .filter_map(|key| queue.get(key))
            .filter(|entry| entry.state == State::Complete)
            .cloned()
            .collect()
    }

    pub fn record_refresh(
        queue: &mut dyn QueueStore,
        key: &Key,
        change: RefreshChange,
    ) -> Result<(), String> {
        if let RefreshChange::Group(group) = change {
            return edit(queue, key, |entry| entry.episode.group = group);
        }
        Ok(())
    }
}

fn edit(queue: &mut dyn QueueStore, key: &Key, change: impl FnOnce(&mut Entry)) -> Result<(), String> {
    if let Some(mut entry) = queue.get(key).cloned() {
        change(&mut entry);
        queue.replace(entry)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{Account, Buvid, Cookies, LoginMethod, Session};

    #[test]
    fn offline_index_matches_series_episode_and_identity_independently_of_download_kind() {
        let episode = Episode {
            bvid: Bvid::parse("BV1B7411m7LV").unwrap(),
            aid: None,
            cid: NonZeroU64::MIN,
            part: std::num::NonZeroU32::MIN,
            episode_id: None,
            video_title: "Rust 教程".into(),
            title: "第 1 集".into(),
            cover: None,
            duration_ms: 1000,
            group: Some(Group {
                kind: GroupKind::Collection,
                season_kind: None,
                id: NonZeroU64::MIN,
                title: "编程 · 入门".into(),
                order: 27,
            }),
        };
        let entry = Entry::new(
            episode,
            Options::Audio { audio_quality: 30280 },
            Identity::Guest,
            PathBuf::new(),
        );
        for term in ["", "  rUsT  ", "BV1b7411m7lv", "入门", "1 集"] {
            assert!(Query::new(term).matches(&entry));
        }
        assert!(!Query::new("第 2 集").matches(&entry));
        assert_eq!(entry.group_key(), GroupKey::Album(GroupKind::Collection, NonZeroU64::MIN));
        assert_eq!(entry.episode_order(), (27, 1));
        assert_eq!(entry.group_title(), "编程 · 入门");
        assert_eq!(entry.key().storage_id(), "1.audio");
    }

    #[test]
    fn downloads_yield_to_the_most_demanding_online_player_until_it_stops() {
        use media_core::playback::Phase;
        let bandwidth = Arc::new(DownloadBandwidth::default());
        let player = || OnlinePlayback { bandwidth: bandwidth.clone(), demand: None };
        let delay = || bandwidth.target_time(64 * 1024);
        let mut vod = player();
        assert_eq!(delay(), Duration::ZERO);
        vod.update(&Phase::Playing);
        let _first = bandwidth.share();
        let playing = delay();
        assert!(playing > Duration::ZERO);
        let second = bandwidth.share();
        assert_eq!(delay(), playing * 2);
        drop(second);
        assert_eq!(delay(), playing);
        let mut live = player();
        live.update(&Phase::Loading);
        assert!(delay() > playing);
        live.update(&Phase::Paused);
        assert_eq!(delay(), playing);
        vod.update(&Phase::Buffering);
        assert!(delay() > playing);
        vod.suspend();
        assert_eq!(delay(), Duration::ZERO);
        live.update(&Phase::Playing);
        drop(live);
        assert_eq!(delay(), Duration::ZERO);
    }

    struct PlaybackAccounts {
        selected: Identity,
        sessions: Vec<Session>,
    }

    impl AccountReader for PlaybackAccounts {
        fn selected(&self, purpose: Purpose) -> Result<Identity, String> {
            assert_eq!(purpose, Purpose::Playback);
            Ok(self.selected)
        }

        fn session(&self, uid: NonZeroU64) -> Result<Option<Session>, String> {
            Ok(self
                .sessions
                .iter()
                .find(|session| session.account().mid == uid)
                .cloned())
        }

        fn buvid(&self, identity: Identity) -> Result<Option<Buvid>, String> {
            match identity {
                Identity::Saved(uid) if self.session(uid)?.is_none() => Err("未知账号".into()),
                _ => Ok(None),
            }
        }
    }

    #[test]
    fn queued_download_resolves_credentials_for_its_original_account() {
        let original = NonZeroU64::new(41).unwrap();
        let current = NonZeroU64::new(42).unwrap();
        let session = |mid, cookie| {
            Session::new(
                Account {
                    mid,
                    name: String::new(),
                    method: LoginMethod::Cookie,
                },
                Cookies::parse(cookie).unwrap(),
                None,
            )
        };
        let mut accounts = PlaybackAccounts {
            selected: Identity::Saved(current),
            sessions: vec![
                session(original, "SESSDATA=original; bili_jct=test"),
                session(current, "SESSDATA=current; bili_jct=test"),
            ],
        };
        assert_eq!(
            download_cookie(&accounts, Some(Identity::Saved(original)))
                .unwrap()
                .unwrap(),
            "SESSDATA=original; bili_jct=test"
        );
        assert_eq!(
            download_cookie(&accounts, None).unwrap().unwrap(),
            "SESSDATA=current; bili_jct=test"
        );
        assert!(download_cookie(&accounts, Some(Identity::Guest)).unwrap().is_none());

        accounts.sessions.retain(|session| session.account().mid == current);
        assert!(
            download_cookie(&accounts, Some(Identity::Saved(original)))
                .unwrap_err()
                .contains("已移除")
        );
    }

    #[derive(Default)]
    struct MemoryQueue {
        entries: Vec<Entry>,
        refreshed: Vec<Key>,
        removed: Vec<Key>,
    }

    impl MemoryQueue {
        fn with_cids(cids: &[u64]) -> Self {
            let mut queue = Self::default();
            let episodes = cids
                .iter()
                .map(|&cid| Episode {
                    bvid: Bvid::parse("BV1B7411m7LV").unwrap(),
                    aid: None,
                    cid: NonZeroU64::new(cid).unwrap(),
                    part: std::num::NonZeroU32::MIN,
                    episode_id: None,
                    video_title: "video".into(),
                    title: format!("ep {cid}"),
                    cover: None,
                    duration_ms: 1_000,
                    group: None,
                })
                .collect();
            queue
                .enqueue(
                    episodes,
                    Options::Audio { audio_quality: 30280 },
                    Identity::Guest,
                    Path::new("/tmp"),
                )
                .unwrap();
            queue
        }
    }

    impl QueueStore for MemoryQueue {
        fn entries(&self) -> &[Entry] {
            &self.entries
        }

        fn enqueue(
            &mut self,
            episodes: Vec<Episode>,
            options: Options,
            account: Identity,
            root: &Path,
        ) -> Result<usize, String> {
            let mut added = 0;
            for episode in episodes {
                let entry = Entry::new(episode, options, account, root.to_path_buf());
                if self.get(&entry.key()).is_none() {
                    self.entries.push(entry);
                    added += 1;
                }
            }
            Ok(added)
        }

        fn replace(&mut self, entry: Entry) -> Result<(), String> {
            let key = entry.key();
            if let Some(slot) = self.entries.iter_mut().find(|item| item.has_key(&key)) {
                *slot = entry;
            }
            Ok(())
        }

        fn update_entries(&mut self, change: fn(&Entry) -> Option<Entry>) -> Result<(), String> {
            for slot in &mut self.entries {
                if let Some(updated) = change(slot) {
                    *slot = updated;
                }
            }
            Ok(())
        }

        fn progress(&mut self, key: &Key, progress: Progress) {
            if let Some(slot) = self.entries.iter_mut().find(|item| item.has_key(key)) {
                slot.progress = progress;
            }
        }

        fn refresh_progress(&mut self, key: &Key) {
            self.refreshed.push(key.clone());
        }

        fn finish_removal(&mut self, key: &Key) -> Result<(), String> {
            self.removed.push(key.clone());
            self.entries.retain(|item| !item.has_key(key));
            Ok(())
        }
    }

    #[test]
    fn parallel_transfers_fill_free_slots_without_preempting_running_entries() {
        let mut queue = MemoryQueue::with_cids(&[1, 2, 3, 4]);
        let mut scheduler = Scheduler::with_limit(2);
        let (first, first_stop) = scheduler.start(&mut queue).unwrap().unwrap();
        let (second, second_stop) = scheduler.start(&mut queue).unwrap().unwrap();
        assert_ne!(first.key(), second.key());
        let fourth = queue.entries()[3].key();
        scheduler.activate(&mut queue, &fourth).unwrap();
        assert!(scheduler.start(&mut queue).unwrap().is_none());
        assert!(!first_stop.load(Ordering::Relaxed));
        assert!(!second_stop.load(Ordering::Relaxed));
        scheduler.finish(&mut queue, &second.key(), Ok(123)).unwrap();
        let (next, _) = scheduler.start(&mut queue).unwrap().unwrap();
        assert_eq!(next.key(), fourth);
        let progress = Progress { bytes: 128, total: Some(1024) };
        scheduler
            .transfer_event(&mut queue, &first.key(), TransferEvent::Progress(progress))
            .unwrap();
        assert_eq!(queue.entries()[0].progress, progress);
        assert_eq!(queue.entries()[1].state, State::Complete);
        assert_eq!(queue.entries()[2].state, State::Queued);
        scheduler.finish(&mut queue, &fourth, Err("failed".into())).unwrap();
        assert_eq!(
            scheduler.start(&mut queue).unwrap().unwrap().0.key(),
            queue.entries()[2].key()
        );
    }

    #[test]
    fn network_hold_keeps_the_interrupted_transfer_first_and_ignores_late_progress() {
        let mut queue = MemoryQueue::with_cids(&[1, 2]);
        let mut scheduler = Scheduler::default();
        let second = queue.entries()[1].key();
        scheduler.activate(&mut queue, &second).unwrap();
        let (entry, stop) = scheduler.start(&mut queue).unwrap().unwrap();
        assert_eq!(entry.key(), second);
        scheduler.hold_active(&mut queue).unwrap();
        assert!(stop.load(Ordering::Relaxed));
        scheduler.report_progress(&mut queue, &second, Progress { bytes: 12, total: None });
        assert_eq!(queue.entries()[1].progress, Progress::default());
        assert!(scheduler.start(&mut queue).unwrap().is_none());
        scheduler.finish(&mut queue, &second, Err("stopped".into())).unwrap();
        assert_eq!(scheduler.start(&mut queue).unwrap().unwrap().0.key(), second);
    }

    #[test]
    fn stopping_transfers_keep_their_slots_and_cannot_restart_over_the_same_file() {
        let mut queue = MemoryQueue::with_cids(&[1, 2, 3]);
        let mut scheduler = Scheduler::with_limit(2);
        let (first, stop) = scheduler.start(&mut queue).unwrap().unwrap();
        let (second, other) = scheduler.start(&mut queue).unwrap().unwrap();
        scheduler.activate(&mut queue, &first.key()).unwrap();
        scheduler.activate(&mut queue, &first.key()).unwrap();
        assert!(stop.load(Ordering::Relaxed));
        assert!(!other.load(Ordering::Relaxed));
        assert!(scheduler.start(&mut queue).unwrap().is_none());
        scheduler.remove(&mut queue, &second.key()).unwrap();
        assert!(other.load(Ordering::Relaxed));
        scheduler
            .finish(&mut queue, &second.key(), Err("cancelled".into()))
            .unwrap();
        assert_eq!(queue.removed, [second.key()]);
        let (third, third_stop) = scheduler.start(&mut queue).unwrap().unwrap();
        assert_eq!(third.episode.cid.get(), 3);
        scheduler
            .finish(&mut queue, &first.key(), Err("cancelled".into()))
            .unwrap();
        let (resumed, resumed_stop) = scheduler.start(&mut queue).unwrap().unwrap();
        assert_eq!(resumed.key(), first.key());
        scheduler.set_paused(&mut queue, true).unwrap();
        assert!(resumed_stop.load(Ordering::Relaxed));
        assert!(third_stop.load(Ordering::Relaxed));
        assert!(queue.entries().iter().all(|entry| entry.state == State::Paused));
    }

    #[test]
    fn stale_finish_for_other_key_does_not_cancel_or_clear_active_transfer() {
        let mut queue = MemoryQueue::with_cids(&[1, 2]);
        let first = queue.entries()[0].key();
        let second = queue.entries()[1].key();
        let mut scheduler = Scheduler::default();

        let (started, stop) = scheduler.start(&mut queue).unwrap().unwrap();
        assert_eq!(started.key(), first);
        assert!(!stop.load(Ordering::Relaxed));

        scheduler
            .transfer_event(
                &mut queue,
                &second,
                TransferEvent::Progress(Progress { bytes: 512, total: Some(1024) }),
            )
            .unwrap();
        assert_eq!(queue.get(&second).unwrap().progress, Progress::default());

        scheduler.finish(&mut queue, &second, Ok(9_999)).unwrap();
        scheduler.finish(&mut queue, &second, Err("stale".into())).unwrap();

        assert!(!stop.load(Ordering::Relaxed));
        assert!(scheduler.start(&mut queue).unwrap().is_none());
        assert_eq!(queue.get(&first).unwrap().state, State::Downloading);
        assert_eq!(queue.get(&second).unwrap().state, State::Queued);
        assert_eq!(queue.get(&second).unwrap().episode.duration_ms, 1_000);
        assert!(queue.refreshed.is_empty());

        scheduler.finish(&mut queue, &first, Ok(2_500)).unwrap();
        assert_eq!(queue.get(&first).unwrap().state, State::Complete);
        assert_eq!(queue.get(&first).unwrap().episode.duration_ms, 2_500);
        assert_eq!(queue.refreshed, vec![first]);

        let (next, next_stop) = scheduler.start(&mut queue).unwrap().unwrap();
        assert_eq!(next.key(), second);
        assert!(!next_stop.load(Ordering::Relaxed));
    }

    #[test]
    fn finish_while_idle_does_not_mutate_unrelated_entry() {
        let mut queue = MemoryQueue::with_cids(&[1]);
        let first = queue.entries()[0].key();
        let mut scheduler = Scheduler::default();

        scheduler.finish(&mut queue, &first, Ok(5_000)).unwrap();
        assert_eq!(queue.get(&first).unwrap().state, State::Queued);
        assert_eq!(queue.get(&first).unwrap().episode.duration_ms, 1_000);
        assert!(queue.refreshed.is_empty());
    }

    #[test]
    fn stale_finish_does_not_interrupt_stopping_transfer_waiting_for_removal() {
        let mut queue = MemoryQueue::with_cids(&[1, 2]);
        let first = queue.entries()[0].key();
        let second = queue.entries()[1].key();
        let mut scheduler = Scheduler::default();

        let (_, stop) = scheduler.start(&mut queue).unwrap().unwrap();
        scheduler.remove(&mut queue, &first).unwrap();
        assert!(stop.load(Ordering::Relaxed));
        assert_eq!(queue.get(&first).unwrap().state, State::Removing);
        assert!(queue.removed.is_empty());

        scheduler.finish(&mut queue, &second, Ok(3_000)).unwrap();
        assert!(scheduler.start(&mut queue).unwrap().is_none());
        assert_eq!(queue.get(&first).unwrap().state, State::Removing);
        assert_eq!(queue.get(&second).unwrap().state, State::Queued);
        assert!(queue.removed.is_empty());

        scheduler.finish(&mut queue, &first, Err("cancelled".into())).unwrap();
        assert!(queue.get(&first).is_none());
        assert_eq!(queue.removed, vec![first]);

        let (next, _) = scheduler.start(&mut queue).unwrap().unwrap();
        assert_eq!(next.key(), second);
    }
}
