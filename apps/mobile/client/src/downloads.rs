mod selection;
pub use selection::{Batch, Field, Item, MAX_BATCH, Selection};

use std::{
    collections::BTreeSet,
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub use app_core::offline::{Key, Options, Progress, State, UpdateKind};
use app_core::{
    Application, RequestError, VideoDetail,
    offline::{Entry, FetchContext, GroupKey, Metadata, Query, QueueStore, Scheduler},
    streams::VideoQuality,
};
use media_core::source::{LocalMedia, LocalTracks};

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

type BackgroundObserver = Arc<dyn Fn(BackgroundProgress) + Send + Sync>;

#[derive(Clone)]
pub struct Downloads(Arc<Owner>);

struct Owner {
    shared: Arc<Shared>,
    app: Application,
    root: PathBuf,
    #[cfg(any(test, feature = "test-fixtures"))]
    worker: Option<thread::JoinHandle<()>>,
    legacy_progress_hydrated: AtomicBool,
}

struct Shared {
    state: Mutex<Queue>,
    wake: Condvar,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum QueueLifecycle {
    Background,
    Foreground { updating: BTreeSet<Key> },
    Shutdown,
}

impl QueueLifecycle {
    fn is_foreground(&self) -> bool {
        matches!(self, Self::Foreground { .. })
    }

    fn is_shutdown(&self) -> bool {
        matches!(self, Self::Shutdown)
    }

    fn is_updating(&self, key: &Key) -> bool {
        match self {
            Self::Foreground { updating } => updating.contains(key),
            Self::Background | Self::Shutdown => false,
        }
    }

    fn is_any_updating(&self) -> bool {
        match self {
            Self::Foreground { updating } => !updating.is_empty(),
            Self::Background | Self::Shutdown => false,
        }
    }

    fn set_foreground(&mut self, foreground: bool) {
        match (&mut *self, foreground) {
            (Self::Shutdown, _) => {}
            (Self::Background, true) => {
                *self = Self::Foreground {
                    updating: BTreeSet::new(),
                }
            }
            (Self::Foreground { .. }, true) => {}
            (Self::Foreground { .. } | Self::Background, false) => *self = Self::Background,
        }
    }

    fn begin_updates(&mut self, keys: impl IntoIterator<Item = Key>) -> Result<(), RequestError> {
        match self {
            Self::Foreground { updating } if updating.is_empty() => {
                updating.extend(keys);
                Ok(())
            }
            Self::Foreground { .. } => Err(failure("已有更新正在进行，请稍后重试。")),
            Self::Background | Self::Shutdown => Err(failure("请在前台更新离线信息。")),
        }
    }

    fn end_update(&mut self) {
        match self {
            Self::Foreground { updating } => updating.clear(),
            Self::Background | Self::Shutdown => {}
        }
    }

    fn shutdown(&mut self) {
        *self = Self::Shutdown;
    }
}

struct Queue {
    store: Box<dyn QueueStore>,
    scheduler: Scheduler,
    lifecycle: QueueLifecycle,
    background_supported: bool,
    background_active: bool,
    wifi_only: bool,
    network: NetworkState,
    notice: Option<String>,
    observer: Option<BackgroundObserver>,
    last_emit: Option<Instant>,
}

impl Queue {
    fn wifi_blocked(&self) -> bool {
        self.wifi_only && !self.network.allows_wifi_only()
    }

    fn has_active_transfers(&self) -> bool {
        self.store
            .entries()
            .iter()
            .any(|entry| matches!(entry.state, State::Queued | State::Downloading))
    }

    fn waiting_for_wifi(&self) -> bool {
        self.wifi_blocked() && self.has_active_transfers()
    }

    fn background_download_active(&self) -> bool {
        self.background_supported && self.background_active && !self.lifecycle.is_shutdown()
    }

    fn can_start(&self) -> bool {
        (self.lifecycle.is_foreground() || self.background_download_active())
            && !self.wifi_blocked()
    }

    fn background_progress(&self) -> BackgroundProgress {
        if self.lifecycle.is_shutdown() {
            return BackgroundProgress::default();
        }
        let mut active_count = 0usize;
        let mut current: Option<&Entry> = None;
        for entry in self.store.entries() {
            if matches!(entry.state, State::Queued | State::Downloading) {
                active_count += 1;
                if entry.state == State::Downloading || current.is_none() {
                    current = Some(entry);
                }
            }
        }
        let active = active_count > 0;
        let current_title = current.map(|entry| {
            if entry.episode.title.is_empty() || entry.episode.title == entry.episode.video_title {
                entry.episode.video_title.clone()
            } else {
                format!("{} · {}", entry.episode.title, entry.episode.video_title)
            }
        });
        BackgroundProgress {
            active,
            background_running: active
                && !self.lifecycle.is_foreground()
                && self.background_download_active(),
            waiting_for_wifi: self.waiting_for_wifi(),
            active_count,
            current_title,
            bytes: current.map_or(0, |entry| entry.progress.bytes),
            total: current.and_then(|entry| entry.progress.total),
        }
    }

    fn take_notification(
        &mut self,
        throttled: bool,
    ) -> Option<(BackgroundObserver, BackgroundProgress)> {
        let observer = self.observer.clone()?;
        if throttled
            && self
                .last_emit
                .is_some_and(|at| at.elapsed() < Duration::from_millis(500))
        {
            return None;
        }
        self.last_emit = Some(Instant::now());
        Some((observer, self.background_progress()))
    }
}

/// Reserve only the affected entry. Never hold the queue lock over HTTP.
/// Other entries can transfer, update progress or be removed concurrently.
struct UpdateGuard<'a>(&'a Shared);

impl Drop for UpdateGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut queue) = self.0.lock() {
            queue.lifecycle.end_update();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Updated {
    pub subtitles: usize,
    pub chapters: usize,
}

/// A local image candidate. Never use the remote URL from the download
/// catalog when rendering offline content.
#[derive(Clone, PartialEq, Eq)]
pub struct Poster(String);

impl Poster {
    pub fn uri(&self) -> &str {
        &self.0
    }

    fn for_entry(entry: &Entry, root: &Path, host: &Path) -> Option<Self> {
        if entry.state != State::Complete || entry.episode.cover.is_none() {
            return None;
        }
        let path = host_path(&storage::offline::cover_path(entry), root, host).ok()?;
        url::Url::from_file_path(path)
            .ok()
            .map(|url| Self(url.into()))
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

fn failure(message: &str) -> RequestError {
    RequestError::Retryable(message.into())
}

fn safe_error(message: String) -> String {
    if message.contains("://")
        || message.contains("SESSDATA")
        || message.contains("access_key")
        || message.contains("bili_jct")
        || message.len() > 512
    {
        "离线操作失败，请检查网络、可用空间和内容访问权限后重试。".into()
    } else {
        message
    }
}

fn queue_error(message: String) -> RequestError {
    failure(&safe_error(message))
}

impl Shared {
    fn start_update(&self, key: &Key) -> Result<(Entry, UpdateGuard<'_>), RequestError> {
        let (mut entries, guard) = self.start_updates(std::slice::from_ref(key))?;
        let entry = entries
            .pop()
            .ok_or_else(|| failure("任务尚未完成或已删除。"))?;
        Ok((entry, guard))
    }

    fn start_updates(&self, keys: &[Key]) -> Result<(Vec<Entry>, UpdateGuard<'_>), RequestError> {
        let mut queue = self.lock()?;
        if !queue.lifecycle.is_foreground() {
            return Err(failure("请在前台更新离线信息。"));
        }
        if queue.lifecycle.is_any_updating() {
            return Err(failure("已有更新正在进行，请稍后重试。"));
        }
        let entries = Scheduler::refresh_entries(queue.store.as_ref(), keys);
        if entries.is_empty() {
            return Err(failure("所选任务尚未完成或已删除。"));
        }
        queue
            .lifecycle
            .begin_updates(entries.iter().map(Entry::key))?;
        Ok((entries, UpdateGuard(self)))
    }

    fn lock(&self) -> Result<MutexGuard<'_, Queue>, RequestError> {
        self.state
            .lock()
            .map_err(|_| failure("离线队列暂时不可用。"))
    }
}

fn emit_background(notification: Option<(BackgroundObserver, BackgroundProgress)>) {
    if let Some((observer, progress)) = notification {
        observer(progress);
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let notification = if let Ok(mut queue) = self.shared.state.lock() {
            let _ = pause_all(&mut queue);
            queue.background_active = false;
            queue.lifecycle.shutdown();
            queue.take_notification(false)
        } else {
            None
        };
        self.shared.wake.notify_all();
        #[cfg(any(test, feature = "test-fixtures"))]
        if let Some(worker) = self.worker.take()
            && worker.thread().id() != thread::current().id()
        {
            let _ = worker.join();
        }
        emit_background(notification);
    }
}

fn pause_all(queue: &mut Queue) -> Result<(), String> {
    queue.scheduler.set_paused(queue.store.as_mut(), true)
}

fn hold_active(queue: &mut Queue) -> Result<(), String> {
    queue.scheduler.hold_active(queue.store.as_mut())
}

// Android may bind-mount the same files under /data/data and /data/user/… .
// Storage uses the canonical directory. Hand the host its own spelling of it.
fn host_path(path: &Path, canonical: &Path, host: &Path) -> Result<PathBuf, RequestError> {
    let invalid = || failure("离线文件不在本机下载目录中。");
    let relative = path.strip_prefix(canonical).map_err(|_| invalid())?;
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(invalid());
    }
    Ok(host.join(relative))
}

impl Downloads {
    pub fn open(app: Application) -> Result<Self, RequestError> {
        let root = app.offline().default_path().map_err(queue_error)?;
        let root = app
            .offline()
            .prepare_directory(&root)
            .map_err(|_| failure("无法创建应用私有离线目录。"))?;
        let store = app.offline().open_queue().map_err(queue_error)?;
        if store
            .entries()
            .iter()
            .any(|entry| !entry.directory().starts_with(root.join("giligili-cache")))
        {
            return Err(failure("离线索引引用了应用私有目录以外的位置。"));
        }
        Self::from_store(app, root, store)
    }

    #[cfg(test)]
    pub(crate) fn open_in(app: Application, root: PathBuf) -> Result<Self, RequestError> {
        let store = storage::offline::Queue::open(&root).map_err(queue_error)?;
        Self::from_store(app, root, Box::new(store))
    }

    fn from_store(
        app: Application,
        root: PathBuf,
        store: Box<dyn QueueStore>,
    ) -> Result<Self, RequestError> {
        let mut queue = Queue {
            store,
            scheduler: Scheduler::default(),
            lifecycle: QueueLifecycle::Background,
            background_supported: false,
            background_active: false,
            wifi_only: false,
            network: NetworkState::default(),
            notice: None,
            observer: None,
            last_emit: None,
        };
        pause_all(&mut queue).map_err(queue_error)?;
        let shared = Arc::new(Shared {
            state: Mutex::new(queue),
            wake: Condvar::new(),
        });
        let worker = shared.clone();
        let remote = app.clone();
        let handle = thread::Builder::new()
            .name("giligili-download".into())
            .spawn(move || run(worker, remote))
            .map_err(|_| failure("无法启动离线工作线程。"))?;
        #[cfg(not(any(test, feature = "test-fixtures")))]
        let _ = handle;
        Ok(Self(Arc::new(Owner {
            shared,
            app,
            root,
            #[cfg(any(test, feature = "test-fixtures"))]
            worker: Some(handle),
            legacy_progress_hydrated: AtomicBool::new(false),
        })))
    }

    fn hydrate_legacy_progress(&self, queue: &mut Queue) {
        if self.0.legacy_progress_hydrated.swap(true, Ordering::AcqRel) {
            return;
        }
        let missing: Vec<Key> = queue
            .store
            .entries()
            .iter()
            .filter(|entry| {
                entry.state == State::Complete
                    && entry.progress.bytes == 0
                    && entry.progress.total.is_none()
            })
            .map(Entry::key)
            .collect();
        for key in missing {
            queue.store.refresh_progress(&key);
        }
    }

    pub fn media_bytes(&self) -> Result<u64, RequestError> {
        let mut queue = self.0.shared.lock()?;
        self.hydrate_legacy_progress(&mut queue);
        Ok(queue.store.entries().iter().fold(0u64, |bytes, entry| {
            bytes.saturating_add(entry.progress.bytes)
        }))
    }

    pub fn snapshot(&self, search: &str) -> Result<Snapshot, RequestError> {
        let search = Query::new(search);
        let host = storage::offline::media_root().map_err(queue_error)?;
        let media = self.0.root.join("giligili-cache");
        let mut queue = self.0.shared.lock()?;
        self.hydrate_legacy_progress(&mut queue);
        let mut rows = Vec::new();
        let mut hidden_complete = Vec::new();
        for entry in queue.store.entries() {
            let target = if search.matches(entry) {
                &mut rows
            } else if entry.state == State::Complete {
                &mut hidden_complete
            } else {
                continue;
            };
            target.push(Row {
                key: entry.key(),
                title: if entry.episode.title.is_empty()
                    || entry.episode.title == entry.episode.video_title
                {
                    entry.episode.video_title.clone()
                } else {
                    format!("{} · {}", entry.episode.title, entry.episode.video_title)
                },
                cover: Poster::for_entry(entry, &media, &host),
                quality: match entry.options {
                    Options::Video { video, .. } => VideoQuality::from_code(video),
                    Options::Audio { .. } => None,
                },
                order: entry.episode_order(),
                group: entry.group_key(),
                state: match &entry.state {
                    State::Failed(message) => State::Failed(safe_error(message.clone())),
                    State::DeleteFailed(message) => {
                        State::DeleteFailed(safe_error(message.clone()))
                    }
                    state => state.clone(),
                },
                progress: entry.progress,
                duration_ms: entry.episode.duration_ms,
                position_ms: entry.position_ms,
            });
        }
        Ok(Snapshot {
            rows,
            hidden_complete,
            notice: queue.notice.clone(),
            waiting_for_wifi: queue.waiting_for_wifi(),
        })
    }

    pub fn set_background_supported(&self, supported: bool) -> Result<(), RequestError> {
        let mut queue = self.0.shared.lock()?;
        queue.background_supported = supported;
        if !supported && queue.background_active {
            queue.background_active = false;
            pause_all(&mut queue).map_err(queue_error)?;
        }
        let notification = queue.take_notification(false);
        drop(queue);
        self.0.shared.wake.notify_one();
        emit_background(notification);
        Ok(())
    }

    pub fn set_background_observer(
        &self,
        observer: BackgroundObserver,
    ) -> Result<(), RequestError> {
        let mut queue = self.0.shared.lock()?;
        queue.observer = Some(observer);
        queue.last_emit = None;
        let notification = queue.take_notification(false);
        drop(queue);
        emit_background(notification);
        Ok(())
    }

    pub fn background_progress(&self) -> Result<BackgroundProgress, RequestError> {
        let queue = self.0.shared.lock()?;
        Ok(queue.background_progress())
    }

    pub fn suspend_background(&self) -> Result<(), RequestError> {
        let mut queue = self.0.shared.lock()?;
        queue.background_active = false;
        pause_all(&mut queue).map_err(queue_error)?;
        let notification = queue.take_notification(false);
        drop(queue);
        self.0.shared.wake.notify_one();
        emit_background(notification);
        Ok(())
    }

    pub fn set_foreground(&self, foreground: bool) -> Result<(), RequestError> {
        let mut queue = self.0.shared.lock()?;
        queue.lifecycle.set_foreground(foreground);
        if foreground {
            queue.background_active = false;
        } else if queue.background_supported && queue.has_active_transfers() {
            queue.background_active = true;
        } else {
            queue.background_active = false;
            pause_all(&mut queue).map_err(queue_error)?;
        }
        let notification = queue.take_notification(false);
        drop(queue);
        self.0.shared.wake.notify_one();
        emit_background(notification);
        Ok(())
    }

    pub fn set_wifi_only(&self, wifi_only: bool) -> Result<(), RequestError> {
        let mut queue = self.0.shared.lock()?;
        if queue.wifi_only == wifi_only {
            return Ok(());
        }
        queue.wifi_only = wifi_only;
        if queue.wifi_blocked() {
            hold_active(&mut queue).map_err(queue_error)?;
        }
        let notification = queue.take_notification(false);
        drop(queue);
        self.0.shared.wake.notify_one();
        emit_background(notification);
        Ok(())
    }

    pub fn set_network(&self, network: NetworkState) -> Result<(), RequestError> {
        let mut queue = self.0.shared.lock()?;
        if queue.network == network {
            return Ok(());
        }
        queue.network = network;
        if queue.wifi_blocked() {
            hold_active(&mut queue).map_err(queue_error)?;
        }
        let notification = queue.take_notification(false);
        drop(queue);
        self.0.shared.wake.notify_one();
        emit_background(notification);
        Ok(())
    }

    pub fn set_paused(&self, paused: bool) -> Result<(), RequestError> {
        let mut queue = self.0.shared.lock()?;
        if !paused && !queue.lifecycle.is_foreground() && !queue.background_download_active() {
            return Err(failure("请返回应用前台后继续下载。"));
        }
        let Queue {
            scheduler, store, ..
        } = &mut *queue;
        scheduler
            .set_paused(store.as_mut(), paused)
            .map_err(queue_error)?;
        if paused && !queue.lifecycle.is_foreground() {
            queue.background_active = false;
        }
        let notification = queue.take_notification(false);
        drop(queue);
        self.0.shared.wake.notify_one();
        emit_background(notification);
        Ok(())
    }

    pub fn pause(&self, key: &Key) -> Result<(), RequestError> {
        let mut queue = self.0.shared.lock()?;
        let Some(mut entry) = queue.store.get(key).cloned() else {
            return Err(failure("离线任务不存在。"));
        };
        if entry.state == State::Downloading {
            let Queue {
                scheduler, store, ..
            } = &mut *queue;
            scheduler
                .activate(store.as_mut(), key)
                .map_err(queue_error)?;
        } else if entry.state == State::Queued {
            entry.state = State::Paused;
            queue.store.replace(entry).map_err(queue_error)?;
        }
        if !queue.lifecycle.is_foreground() && !queue.has_active_transfers() {
            queue.background_active = false;
        }
        let notification = queue.take_notification(false);
        drop(queue);
        emit_background(notification);
        Ok(())
    }

    pub fn resume(&self, key: &Key) -> Result<(), RequestError> {
        let mut queue = self.0.shared.lock()?;
        if !queue.lifecycle.is_foreground() && !queue.background_download_active() {
            return Err(failure("请返回应用前台后继续下载。"));
        }
        let state = queue
            .store
            .get(key)
            .map(|entry| entry.state.clone())
            .ok_or_else(|| failure("离线任务不存在。"))?;
        let Queue {
            scheduler, store, ..
        } = &mut *queue;
        match state {
            State::Paused | State::Failed(_) | State::Queued => {
                scheduler
                    .activate(store.as_mut(), key)
                    .map_err(queue_error)?;
            }
            State::Downloading => {}
            State::Complete => {
                return Err(failure("此任务已完成。"));
            }
            State::Removing | State::DeleteFailed(_) => {
                return Err(failure("请先完成任务删除。"));
            }
        }
        let notification = queue.take_notification(false);
        drop(queue);
        self.0.shared.wake.notify_one();
        emit_background(notification);
        Ok(())
    }

    pub fn remove(&self, key: &Key) -> Result<(), RequestError> {
        let mut queue = self.0.shared.lock()?;
        if queue.lifecycle.is_updating(key) {
            return Err(failure("正在更新这条视频的离线数据，请稍后再试。"));
        }
        let Queue {
            scheduler, store, ..
        } = &mut *queue;
        scheduler.remove(store.as_mut(), key).map_err(queue_error)?;
        if !queue.lifecycle.is_foreground() && !queue.has_active_transfers() {
            queue.background_active = false;
        }
        let notification = queue.take_notification(false);
        drop(queue);
        emit_background(notification);
        Ok(())
    }

    pub fn remove_many(&self, keys: &[Key]) -> Result<BatchReport, RequestError> {
        if keys.is_empty() {
            return Err(failure("请先选择要删除的离线任务。"));
        }
        let mut report = BatchReport::default();
        let mut seen = BTreeSet::new();
        for key in keys {
            if !seen.insert(key) {
                continue;
            }
            match self.remove(key) {
                Ok(()) => report.succeeded += 1,
                Err(_) => report.failed += 1,
            }
        }
        Ok(report)
    }

    fn refresh_one(
        &self,
        entry: &Entry,
        kind: UpdateKind,
        sponsor_server: Option<&url::Url>,
    ) -> Result<(), RequestError> {
        let change = if kind == UpdateKind::Sponsor && entry.episode.episode_id.is_none() {
            self.0
                .app
                .refresh_offline(
                    entry,
                    kind,
                    FetchContext {
                        cookie: None,
                        sponsor_server,
                    },
                )
                .map_err(queue_error)?
        } else {
            self.0
                .app
                .refresh_download(entry, kind)
                .map_err(queue_error)?
        };
        if matches!(change, app_core::offline::RefreshChange::Group(_)) {
            let mut queue = self.0.shared.lock()?;
            Scheduler::record_refresh(queue.store.as_mut(), &entry.key(), change)
                .map_err(queue_error)?;
        }
        Ok(())
    }

    pub fn refresh_entry(
        &self,
        key: &Key,
        kind: UpdateKind,
        sponsor_server: Option<&url::Url>,
    ) -> Result<(), RequestError> {
        if kind == UpdateKind::PlayInfo && key.kind != app_core::offline::Kind::Video {
            return Err(RequestError::Unavailable(
                "仅音频任务不下载字幕和分段。".into(),
            ));
        }
        let (entry, _guard) = self.0.shared.start_update(key)?;
        self.refresh_one(&entry, kind, sponsor_server)
    }

    pub fn refresh_entries(
        &self,
        keys: &[Key],
        kind: UpdateKind,
        sponsor_server: Option<&url::Url>,
    ) -> Result<BatchReport, RequestError> {
        if keys.is_empty() {
            return Err(failure("请先选择要更新的离线任务。"));
        }
        let (entries, _guard) = self.0.shared.start_updates(keys)?;
        let mut report = BatchReport::default();
        for entry in entries {
            if kind == UpdateKind::PlayInfo
                && entry.options.kind() != app_core::offline::Kind::Video
            {
                report.skipped += 1;
                continue;
            }
            match self.refresh_one(&entry, kind, sponsor_server) {
                Ok(()) => report.succeeded += 1,
                Err(_) => report.failed += 1,
            }
        }
        Ok(report)
    }

    pub fn update_play_info(&self, key: &Key) -> Result<Updated, RequestError> {
        if key.kind != app_core::offline::Kind::Video {
            return Err(RequestError::Unavailable(
                "仅音频任务不下载字幕和分段。".into(),
            ));
        }
        let (entry, _guard) = self.0.shared.start_update(key)?;
        self.0
            .app
            .refresh_download(&entry, UpdateKind::PlayInfo)
            .map_err(|_| failure("字幕和分段信息未能完整更新，原有内容已保留。"))?;
        let metadata = self
            .0
            .app
            .offline()
            .metadata(&entry)
            .map_err(|_| failure("无法读取更新后的离线信息。"))?;
        Ok(Updated {
            subtitles: metadata.subtitles.len(),
            chapters: metadata.chapters.len(),
        })
    }

    pub fn local(&self, key: &Key, remember: bool) -> Result<OfflinePlayback, RequestError> {
        let entry = {
            let queue = self.0.shared.lock()?;
            queue
                .store
                .get(key)
                .filter(|entry| entry.state == State::Complete)
                .cloned()
                .ok_or_else(|| failure("离线任务尚未完成。"))?
        };
        let mut media = self
            .0
            .app
            .offline()
            .media(&entry)
            .map_err(|_| failure("离线媒体缺失或损坏，请删除后重新下载。"))?;
        let host = self.0.app.offline().default_path().map_err(queue_error)?;
        let adapt = |path: &mut PathBuf| -> Result<(), RequestError> {
            *path = host_path(path, &self.0.root, &host)?;
            Ok(())
        };
        match &mut media.tracks {
            LocalTracks::Video { parts, audio } => {
                for (part, _) in parts {
                    adapt(part)?;
                }
                if let Some(track) = audio {
                    adapt(track)?;
                }
            }
            LocalTracks::Audio(path) => adapt(path)?,
        }
        let metadata = self
            .0
            .app
            .offline()
            .metadata(&entry)
            .map_err(|_| failure("无法读取离线播放信息。"))?;
        Ok(OfflinePlayback {
            cover: Poster::for_entry(&entry, &self.0.root, &host),
            season_kind: entry
                .episode
                .group
                .as_ref()
                .and_then(|group| group.season_kind),
            detail: entry.episode.local_detail(),
            media,
            metadata,
            position_ms: if crate::history::recording(remember).is_some() {
                entry.position_ms
            } else {
                0
            },
        })
    }

    pub fn danmaku(&self, key: &Key) -> Option<app_core::danmaku::Segment> {
        let entry = {
            let queue = self.0.shared.lock().ok()?;
            queue
                .store
                .get(key)
                .filter(|entry| entry.state == State::Complete)?
                .clone()
        };
        let bytes = self.0.app.offline().danmaku(&entry).ok()?;
        if bytes.len() > 16 * 1024 * 1024 {
            return None;
        }
        self.0.app.danmaku().decode_danmaku_segment(&bytes).ok()
    }

    /// Device downloads have their own progress, independent of the
    /// account-scoped history. Reject any late writes from older players.
    pub fn clear_positions(&self) -> Result<(), RequestError> {
        let mut queue = self.0.shared.lock()?;
        crate::history::invalidate();
        Scheduler::clear_positions(queue.store.as_mut()).map_err(queue_error)
    }

    pub fn save_position(
        &self,
        key: &Key,
        position_ms: u64,
        recording: crate::history::Recording,
    ) -> Result<(), RequestError> {
        recording.check()?;
        let mut queue = self.0.shared.lock()?;
        recording.check()?;
        Scheduler::save_position(queue.store.as_mut(), key, position_ms).map_err(queue_error)?;
        Ok(())
    }
}

fn run(shared: Arc<Shared>, app: Application) {
    loop {
        let (entry, cancelled, start_note) = {
            let Ok(mut queue) = shared.state.lock() else {
                return;
            };
            loop {
                if queue.lifecycle.is_shutdown() {
                    return;
                }
                if queue.can_start() {
                    let Queue {
                        scheduler, store, ..
                    } = &mut *queue;
                    match scheduler.start(store.as_mut()) {
                        Ok(Some((entry, stop))) => {
                            let note = queue.take_notification(false);
                            break (entry, stop, note);
                        }
                        Ok(None) => {}
                        Err(message) => {
                            let safe = safe_error(message);
                            crate::maintenance::warn(
                                "mobile_client::downloads",
                                format!("start failed ({safe})"),
                            );
                            queue.notice = Some(safe);
                            queue.background_active = false;
                            queue.lifecycle.set_foreground(false);
                        }
                    }
                }
                let Ok(next) = shared.wake.wait(queue) else {
                    return;
                };
                queue = next;
            }
        };
        emit_background(start_note);
        let key = entry.key();
        let result = {
            let _scope = crate::maintenance::enter_diagnostic_scope("download_offline");
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                app.download_offline(&entry, None, &cancelled, |progress| {
                    let note = if let Ok(mut queue) = shared.state.lock() {
                        let Queue {
                            scheduler, store, ..
                        } = &mut *queue;
                        scheduler.report_progress(store.as_mut(), &key, progress);
                        queue.take_notification(true)
                    } else {
                        None
                    };
                    emit_background(note);
                })
            }))
            .unwrap_or_else(|payload| {
                crate::maintenance::record_caught_panic("download_offline", payload.as_ref());
                Err("离线工作线程意外终止，请重试。".into())
            })
            .map_err(safe_error)
        };
        if let Err(error) = &result {
            crate::maintenance::warn(
                "mobile_client::downloads",
                format!("transfer failed ({error})"),
            );
        }
        let (finish_note, shutdown) = {
            let Ok(mut queue) = shared.state.lock() else {
                return;
            };
            let Queue {
                scheduler, store, ..
            } = &mut *queue;
            if let Err(message) = scheduler.finish(store.as_mut(), &key, result) {
                let safe = safe_error(message);
                crate::maintenance::warn(
                    "mobile_client::downloads",
                    format!("finish failed ({safe})"),
                );
                queue.notice = Some(safe);
                queue.background_active = false;
                queue.lifecycle.set_foreground(false);
            }
            if !queue.lifecycle.is_foreground() && !queue.has_active_transfers() {
                queue.background_active = false;
            }
            (
                queue.take_notification(false),
                cancelled.load(Ordering::Relaxed) && queue.lifecycle.is_shutdown(),
            )
        };
        emit_background(finish_note);
        if shutdown {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::accounts::Identity;
    use app_core::{download::Episode, links::Bvid, offline::Kind};
    use std::num::{NonZeroU32, NonZeroU64};

    fn episode() -> Episode {
        Episode {
            bvid: Bvid::parse("BV1B7411m7LV").unwrap(),
            aid: None,
            cid: NonZeroU64::new(41).unwrap(),
            part: NonZeroU32::MIN,
            episode_id: None,
            video_title: "video".into(),
            title: "part".into(),
            cover: None,
            duration_ms: 10000,
            group: None,
        }
    }

    #[test]
    fn deferred_downloads_apply_pending_policies_and_recover_entries() -> Result<(), String> {
        use app_core::offline::OfflineFiles;
        use storage::offline::LocalFiles;

        let dir = crate::IsolatedProcessGuard::new().unwrap();
        crate::set_roots(dir.files(), dir.cache()).unwrap();
        let root = LocalFiles
            .prepare_directory(&LocalFiles.default_path()?)
            .unwrap();
        let mut queue = LocalFiles.open_queue()?;
        let complete = episode();
        let active = Episode {
            cid: NonZeroU64::MIN,
            ..episode()
        };
        queue.enqueue(
            vec![complete.clone(), active],
            Options::Video {
                video: 80,
                audio: Some(30280),
                play_info: true,
            },
            Identity::Guest,
            &root,
        )?;
        for mut entry in queue.entries().to_vec() {
            std::fs::create_dir_all(entry.directory()).unwrap();
            entry.state = if entry.episode.cid == complete.cid {
                State::Complete
            } else {
                State::Downloading
            };
            queue.replace(entry)?;
        }
        drop(queue);

        let client = futures_executor::block_on(crate::Client::open_with_replay(
            dir.files(),
            dir.cache(),
            true,
            true,
        ))
        .unwrap();
        client.set_background_downloads(true);
        let stream = client.background_download_stream();
        client.set_network(NetworkState::new(NetworkKind::Wifi, false));
        client.set_visible(true);
        client.start_downloads();
        let downloads = client.downloads().ok_or("downloads unavailable")?;
        let rows = downloads.snapshot("").unwrap().rows;
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|row| row.state == State::Complete));
        assert!(rows.iter().any(|row| row.state == State::Paused));
        assert_eq!(
            stream.0.try_recv().unwrap(),
            downloads.background_progress().unwrap()
        );
        downloads.set_paused(false).unwrap();
        client.suspend_background_downloads();
        assert!(!downloads.background_progress().unwrap().active);
        Ok(())
    }

    #[test]
    fn posters_require_completed_private_entries_and_do_not_reuse_the_remote_url() {
        let root = Path::new("/data/data/test/媒体");
        let host = Path::new("/data/user/0/test/媒体/giligili-cache");
        let canonical = root.join("giligili-cache");
        let mut ep = episode();
        ep.cover = Some("https://invalid.example/artwork".into());
        let mut entry = Entry::new(
            ep,
            Options::Video {
                video: 16,
                audio: None,
                play_info: true,
            },
            Identity::Guest,
            root.to_path_buf(),
        );
        assert!(Poster::for_entry(&entry, &canonical, host).is_none());
        entry.state = State::Complete;
        assert!(Poster::for_entry(&entry, Path::new("/other"), host).is_none());
        let poster = Poster::for_entry(&entry, &canonical, host).unwrap();
        let local = url::Url::parse(poster.uri())
            .unwrap()
            .to_file_path()
            .unwrap();
        assert_eq!(local, host.join("BV1B7411m7LV/41/cover.img"));
        entry.episode.cover = None;
        assert!(Poster::for_entry(&entry, &canonical, host).is_none());
    }

    #[test]
    fn metadata_update_reserves_only_completed_foreground_entries_and_releases_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = storage::offline::Queue::open(dir.path()).unwrap();
        store
            .enqueue(
                vec![episode()],
                Options::Video {
                    video: 16,
                    audio: None,
                    play_info: false,
                },
                Identity::Guest,
                dir.path(),
            )
            .unwrap();
        let mut entry = store.entries()[0].clone();
        let key = entry.key();
        let shared = Shared {
            state: Mutex::new(Queue {
                store: Box::new(store),
                scheduler: Scheduler::default(),
                lifecycle: QueueLifecycle::Foreground {
                    updating: BTreeSet::new(),
                },
                background_supported: false,
                background_active: false,
                wifi_only: false,
                network: NetworkState::default(),
                notice: None,
                observer: None,
                last_emit: None,
            }),
            wake: Condvar::new(),
        };
        assert!(shared.start_update(&key).is_err());
        entry.state = State::Complete;
        entry.position_ms = 1350;
        {
            let mut queue = shared.lock().unwrap();
            queue.store.replace(entry).unwrap();
            queue.lifecycle.set_foreground(false);
        }
        assert!(shared.start_update(&key).is_err());
        shared.lock().unwrap().lifecycle.set_foreground(true);
        let (_, guard) = shared.start_update(&key).unwrap();
        assert!(shared.start_update(&key).is_err());
        assert!(shared.lock().unwrap().lifecycle.is_updating(&key));
        drop(guard);
        let (saved, _guard) = shared.start_update(&key).unwrap();
        assert_eq!(saved.position_ms, 1350);
    }

    #[test]
    fn queue_lifecycle_enforces_foreground_updating_and_terminal_shutdown() {
        let key = Key {
            bvid: episode().bvid,
            cid: episode().cid,
            kind: Kind::Video,
        };
        let mut lifecycle = QueueLifecycle::Background;
        assert!(!lifecycle.is_foreground());
        assert!(lifecycle.begin_updates([key.clone()]).is_err());

        lifecycle.set_foreground(true);
        assert!(lifecycle.is_foreground());
        assert!(lifecycle.begin_updates([key.clone()]).is_ok());
        assert!(lifecycle.is_updating(&key));
        assert!(lifecycle.begin_updates([key.clone()]).is_err());

        lifecycle.set_foreground(false);
        assert!(!lifecycle.is_foreground());
        assert!(!lifecycle.is_updating(&key));

        lifecycle.shutdown();
        assert!(lifecycle.is_shutdown());
        lifecycle.set_foreground(true);
        assert!(lifecycle.is_shutdown());
        assert!(!lifecycle.is_foreground());
        assert!(lifecycle.begin_updates([key]).is_err());
    }

    #[test]
    fn bulk_resume_preserves_order_and_does_not_retry_failures_or_completed_items() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = storage::offline::Queue::open(dir.path()).unwrap();
        let episodes = (1..=4)
            .map(|n| {
                let mut item = episode();
                item.cid = NonZeroU64::new(n).unwrap();
                item
            })
            .collect();
        store
            .enqueue(
                episodes,
                Options::Video {
                    video: 16,
                    audio: None,
                    play_info: false,
                },
                Identity::Guest,
                dir.path(),
            )
            .unwrap();
        let mut scheduler = Scheduler::default();
        let mut failed = store.entries()[1].clone();
        failed.state = State::Failed("error".into());
        store.replace(failed).unwrap();
        let mut completed = store.entries()[2].clone();
        completed.state = State::Complete;
        completed.position_ms = 870;
        store.replace(completed).unwrap();
        let (active, stop) = scheduler.start(&mut store).unwrap().unwrap();
        scheduler.set_paused(&mut store, true).unwrap();
        assert!(stop.load(Ordering::Relaxed));
        scheduler.set_paused(&mut store, false).unwrap();
        assert!(scheduler.start(&mut store).unwrap().is_none());
        scheduler
            .finish(&mut store, &active.key(), Err("stopped".into()))
            .unwrap();
        assert_eq!(store.entries()[0].state, State::Queued);
        assert!(matches!(store.entries()[1].state, State::Failed(_)));
        assert_eq!(store.entries()[2].state, State::Complete);
        assert_eq!(store.entries()[3].state, State::Queued);
        assert_eq!(store.entries()[2].position_ms, 870);
        Scheduler::clear_positions(&mut store).unwrap();
        assert_eq!(store.entries()[2].state, State::Complete);
        assert_eq!(store.entries()[2].position_ms, 0);
        let (first, _) = scheduler.start(&mut store).unwrap().unwrap();
        assert_eq!(first.key(), active.key());
    }

    #[test]
    fn private_mount_alias_is_mapped_without_accepting_other_files() {
        let canonical = Path::new("/data/data/org.test/files/giligili");
        let host = Path::new("/data/user/0/org.test/files/giligili");
        assert_eq!(
            host_path(&canonical.join("video/part"), canonical, host).unwrap(),
            host.join("video/part")
        );
        assert!(host_path(&canonical.join("../other"), canonical, host).is_err());
        assert!(
            host_path(
                Path::new("/data/data/org.test/files/giligili2/video"),
                canonical,
                host
            )
            .is_err()
        );
        assert!(host_path(canonical, canonical, host).is_err());
    }

    #[test]
    fn leaving_foreground_cancels_active_and_persists_all_tasks_paused() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = storage::offline::Queue::open(dir.path()).unwrap();
        let mut second = episode();
        second.cid = NonZeroU64::new(42).unwrap();
        store
            .enqueue(
                vec![episode(), second],
                Options::Video {
                    video: 64,
                    audio: None,
                    play_info: true,
                },
                Identity::Guest,
                dir.path(),
            )
            .unwrap();
        let mut queue = Queue {
            store: Box::new(store),
            scheduler: Scheduler::default(),
            lifecycle: QueueLifecycle::Foreground {
                updating: BTreeSet::new(),
            },
            background_supported: false,
            background_active: false,
            wifi_only: false,
            network: NetworkState::default(),
            notice: None,
            observer: None,
            last_emit: None,
        };
        let (_, cancelled) = queue
            .scheduler
            .start(queue.store.as_mut())
            .unwrap()
            .unwrap();
        pause_all(&mut queue).unwrap();
        assert!(cancelled.load(Ordering::Relaxed));
        assert!(
            queue
                .store
                .entries()
                .iter()
                .all(|entry| entry.state == State::Paused)
        );
        drop(queue);
        let store = storage::offline::Queue::open(dir.path()).unwrap();
        assert_eq!(store.entries().len(), 2);
        assert!(
            store
                .entries()
                .iter()
                .all(|entry| entry.state == State::Paused)
        );
    }

    #[test]
    fn explicit_resume_uses_scheduler_and_removal_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = storage::offline::Queue::open(dir.path()).unwrap();
        store
            .enqueue(
                vec![episode()],
                Options::Video {
                    video: 64,
                    audio: None,
                    play_info: true,
                },
                Identity::Guest,
                dir.path(),
            )
            .unwrap();
        let key = Key {
            bvid: episode().bvid,
            cid: episode().cid,
            kind: Kind::Video,
        };
        let mut queue = Queue {
            store: Box::new(store),
            scheduler: Scheduler::default(),
            lifecycle: QueueLifecycle::Background,
            background_supported: false,
            background_active: false,
            wifi_only: false,
            network: NetworkState::default(),
            notice: None,
            observer: None,
            last_emit: None,
        };
        pause_all(&mut queue).unwrap();
        queue
            .scheduler
            .activate(queue.store.as_mut(), &key)
            .unwrap();
        let (_, cancelled) = queue
            .scheduler
            .start(queue.store.as_mut())
            .unwrap()
            .unwrap();
        assert!(
            queue
                .scheduler
                .start(queue.store.as_mut())
                .unwrap()
                .is_none()
        );
        queue.scheduler.remove(queue.store.as_mut(), &key).unwrap();
        assert!(cancelled.load(Ordering::Relaxed));
        queue
            .scheduler
            .finish(queue.store.as_mut(), &key, Err("stopped".into()))
            .unwrap();
        assert!(queue.store.entries().is_empty());
        drop(queue);
        let store = storage::offline::Queue::open(dir.path()).unwrap();
        assert!(store.entries().is_empty());
    }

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

    #[test]
    fn wifi_only_on_cellular_holds_and_pauses_active_without_failing_and_resumes_on_wifi() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = storage::offline::Queue::open(dir.path()).unwrap();
        let episodes: Vec<_> = (1..=3)
            .map(|cid| {
                let mut item = episode();
                item.cid = NonZeroU64::new(cid).unwrap();
                item
            })
            .collect();
        store
            .enqueue(
                episodes,
                Options::Video {
                    video: 64,
                    audio: None,
                    play_info: true,
                },
                Identity::Guest,
                dir.path(),
            )
            .unwrap();
        let mut manually_paused = store.entries()[2].clone();
        manually_paused.state = State::Paused;
        store.replace(manually_paused).unwrap();

        let mut queue = Queue {
            store: Box::new(store),
            scheduler: Scheduler::default(),
            lifecycle: QueueLifecycle::Foreground {
                updating: BTreeSet::new(),
            },
            background_supported: false,
            background_active: false,
            wifi_only: true,
            network: NetworkState::new(NetworkKind::Wifi, false),
            notice: None,
            observer: None,
            last_emit: None,
        };
        assert!(queue.can_start());
        assert!(!queue.waiting_for_wifi());

        let (active, cancelled) = queue
            .scheduler
            .start(queue.store.as_mut())
            .unwrap()
            .unwrap();
        assert_eq!(queue.store.entries()[0].state, State::Downloading);
        assert_eq!(queue.store.entries()[1].state, State::Queued);
        assert_eq!(queue.store.entries()[2].state, State::Paused);

        queue.network = NetworkState::new(NetworkKind::Cellular, true);
        assert!(queue.wifi_blocked());
        assert!(!queue.can_start());
        hold_active(&mut queue).unwrap();
        assert!(cancelled.load(Ordering::Relaxed));
        queue
            .scheduler
            .finish(queue.store.as_mut(), &active.key(), Err("cancelled".into()))
            .unwrap();

        assert_eq!(queue.store.entries()[0].state, State::Queued);
        assert_eq!(queue.store.entries()[1].state, State::Queued);
        assert_eq!(queue.store.entries()[2].state, State::Paused);
        assert!(queue.waiting_for_wifi());
        assert!(!queue.can_start());

        queue.network = NetworkState::new(NetworkKind::Wifi, false);
        assert!(!queue.wifi_blocked());
        assert!(!queue.waiting_for_wifi());
        assert!(queue.can_start());

        let (resumed, _) = queue
            .scheduler
            .start(queue.store.as_mut())
            .unwrap()
            .unwrap();
        assert_eq!(resumed.key(), active.key());
        assert_eq!(queue.store.entries()[0].state, State::Downloading);
        assert_eq!(queue.store.entries()[1].state, State::Queued);
        assert_eq!(queue.store.entries()[2].state, State::Paused);
    }

    #[test]
    fn disabling_wifi_only_on_cellular_resumes_waiting_downloads_immediately() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = storage::offline::Queue::open(dir.path()).unwrap();
        store
            .enqueue(
                vec![episode()],
                Options::Video {
                    video: 64,
                    audio: None,
                    play_info: false,
                },
                Identity::Guest,
                dir.path(),
            )
            .unwrap();
        let mut queue = Queue {
            store: Box::new(store),
            scheduler: Scheduler::default(),
            lifecycle: QueueLifecycle::Foreground {
                updating: BTreeSet::new(),
            },
            background_supported: false,
            background_active: false,
            wifi_only: true,
            network: NetworkState::new(NetworkKind::Cellular, true),
            notice: None,
            observer: None,
            last_emit: None,
        };
        assert!(queue.wifi_blocked());
        assert!(queue.waiting_for_wifi());
        assert!(!queue.can_start());

        queue.network = NetworkState::new(NetworkKind::Wifi, true);
        assert!(queue.wifi_blocked());
        assert!(queue.waiting_for_wifi());
        assert!(!queue.can_start());

        queue.network = NetworkState::new(NetworkKind::Cellular, true);
        queue.wifi_only = false;
        assert!(!queue.wifi_blocked());
        assert!(!queue.waiting_for_wifi());
        assert!(queue.can_start());

        let (started, _) = queue
            .scheduler
            .start(queue.store.as_mut())
            .unwrap()
            .unwrap();
        assert_eq!(started.key().cid, episode().cid);
        assert_eq!(queue.store.entries()[0].state, State::Downloading);
    }

    #[test]
    fn background_continuation_keeps_active_downloads_and_respects_wifi_only_and_expiration() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = storage::offline::Queue::open(dir.path()).unwrap();
        let mut second = episode();
        second.cid = NonZeroU64::new(42).unwrap();
        store
            .enqueue(
                vec![episode(), second],
                Options::Video {
                    video: 64,
                    audio: None,
                    play_info: true,
                },
                Identity::Guest,
                dir.path(),
            )
            .unwrap();
        let mut queue = Queue {
            store: Box::new(store),
            scheduler: Scheduler::default(),
            lifecycle: QueueLifecycle::Foreground {
                updating: BTreeSet::new(),
            },
            background_supported: true,
            background_active: false,
            wifi_only: true,
            network: NetworkState::new(NetworkKind::Wifi, false),
            notice: None,
            observer: None,
            last_emit: None,
        };
        let (active, stop) = queue
            .scheduler
            .start(queue.store.as_mut())
            .unwrap()
            .unwrap();

        queue.lifecycle.set_foreground(false);
        queue.background_active = queue.background_supported && queue.has_active_transfers();
        assert!(queue.background_download_active());
        assert!(queue.can_start());
        assert!(!stop.load(Ordering::Relaxed));
        let progress = queue.background_progress();
        assert!(progress.active);
        assert!(progress.background_running);
        assert_eq!(progress.active_count, 2);

        queue.network = NetworkState::new(NetworkKind::Cellular, true);
        assert!(queue.wifi_blocked());
        assert!(!queue.can_start());
        assert!(queue.waiting_for_wifi());
        hold_active(&mut queue).unwrap();
        assert!(stop.load(Ordering::Relaxed));
        queue
            .scheduler
            .finish(queue.store.as_mut(), &active.key(), Err("cancelled".into()))
            .unwrap();

        queue.network = NetworkState::new(NetworkKind::Wifi, false);
        assert!(queue.can_start());
        let (_, resumed_stop) = queue
            .scheduler
            .start(queue.store.as_mut())
            .unwrap()
            .unwrap();

        queue.background_active = false;
        pause_all(&mut queue).unwrap();
        assert!(resumed_stop.load(Ordering::Relaxed));
        assert!(!queue.can_start());
        assert!(
            queue
                .store
                .entries()
                .iter()
                .all(|entry| entry.state == State::Paused)
        );
    }

    #[test]
    fn batch_updates_reserve_all_selected_completed_entries_and_block_concurrent_removal() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = storage::offline::Queue::open(dir.path()).unwrap();
        let mut second = episode();
        second.cid = NonZeroU64::new(42).unwrap();
        store
            .enqueue(
                vec![episode(), second],
                Options::Video {
                    video: 16,
                    audio: None,
                    play_info: false,
                },
                Identity::Guest,
                dir.path(),
            )
            .unwrap();
        let mut first_entry = store.entries()[0].clone();
        first_entry.state = State::Complete;
        store.replace(first_entry.clone()).unwrap();
        let first_key = first_entry.key();
        let second_key = store.entries()[1].key();

        let shared = Shared {
            state: Mutex::new(Queue {
                store: Box::new(store),
                scheduler: Scheduler::default(),
                lifecycle: QueueLifecycle::Foreground {
                    updating: BTreeSet::new(),
                },
                background_supported: false,
                background_active: false,
                wifi_only: false,
                network: NetworkState::default(),
                notice: None,
                observer: None,
                last_emit: None,
            }),
            wake: Condvar::new(),
        };
        let (entries, guard) = shared
            .start_updates(&[first_key.clone(), second_key.clone()])
            .unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].key(), first_key);
        assert!(shared.lock().unwrap().lifecycle.is_updating(&first_key));
        assert!(!shared.lock().unwrap().lifecycle.is_updating(&second_key));
        assert!(shared.start_update(&first_key).is_err());
        drop(guard);
        assert!(!shared.lock().unwrap().lifecycle.is_any_updating());
    }
}
