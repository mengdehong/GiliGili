pub mod account;
pub mod article;
pub mod backup;
pub mod blocks;
pub mod captions;
pub mod cast;
pub mod catalog;
pub mod comments;
pub mod continue_watching;
pub mod creator;
pub mod downloads;
pub mod history;
pub mod incoming;
pub mod library;
pub mod live;
pub mod live_chat;
pub mod maintenance;
pub mod messages;
pub mod mine;
pub mod overlay;
pub mod playback;
pub mod playlist;
pub mod preferences;
pub mod replies;
pub mod rich;
pub mod search;
pub mod series;
pub mod snapshots;
pub mod social;
pub mod sponsor;
pub mod subjects;
pub mod timeline;
pub mod updates;
pub mod watch;
pub mod watched;
pub mod web;

pub use downloads::{BackgroundProgress, NetworkKind, NetworkState};
use preferences::Preferences;
use std::{
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    thread,
};

use app_core::{
    Application, RequestError,
    network::{Priority, ReadScope},
};
use async_channel::{Sender, bounded};
use futures_channel::oneshot;
use storage::{backup::MobileWebDav, cache::Cache, offline::LocalFiles, snapshots::PageSnapshots};

type Job = Box<dyn FnOnce(&Application) + Send>;

#[cfg(feature = "test-fixtures")]
const FOREGROUND_WORKERS: usize = 8;
#[cfg(not(feature = "test-fixtures"))]
const FOREGROUND_WORKERS: usize = 2;
#[cfg(feature = "test-fixtures")]
const FOREGROUND_QUEUE_CAPACITY: usize = 256;
#[cfg(not(feature = "test-fixtures"))]
const FOREGROUND_QUEUE_CAPACITY: usize = 32;
const PLAYBACK_QUEUE_CAPACITY: usize = 16;

#[derive(Default)]
struct QueueControlState {
    visible: Option<bool>,
    network: Option<NetworkState>,
    closed: bool,
}

struct QueueControl {
    pending: Mutex<QueueControlState>,
    wake: Condvar,
}

struct QueueControlHandle(Arc<QueueControl>);

impl Drop for QueueControlHandle {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl QueueControl {
    fn new() -> Self {
        Self {
            pending: Mutex::new(QueueControlState::default()),
            wake: Condvar::new(),
        }
    }

    fn set_visible(&self, visible: bool) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .visible = Some(visible);
        self.wake.notify_one();
    }

    fn set_network(&self, network: NetworkState) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .network = Some(network);
        self.wake.notify_one();
    }

    fn close(&self) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .closed = true;
        self.wake.notify_all();
    }

    fn take(&self) -> Option<(Option<NetworkState>, Option<bool>)> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if pending.network.is_some() || pending.visible.is_some() {
                return Some((pending.network.take(), pending.visible.take()));
            }
            if pending.closed {
                return None;
            }
            pending = self.wake.wait(pending).unwrap_or_else(|e| e.into_inner());
        }
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
#[derive(Default)]
pub(crate) struct WorkerJoiner(Mutex<Vec<thread::JoinHandle<()>>>);

#[cfg(any(test, feature = "test-fixtures"))]
impl WorkerJoiner {
    fn push(&self, handle: thread::JoinHandle<()>) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(handle);
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
impl Drop for WorkerJoiner {
    fn drop(&mut self) {
        let current = thread::current().id();
        let handles = std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()));
        for handle in handles {
            if handle.thread().id() != current {
                let _ = handle.join();
            }
        }
    }
}

#[derive(Clone)]
pub struct Client {
    app: Application,
    preferences: Arc<Mutex<Preferences>>,
    foreground: Sender<Job>,
    playback: Sender<Job>,
    background: Sender<Job>,
    writes: Sender<Job>,
    watch: watch::Sync,
    sponsor: sponsor::Service,
    user_agent: &'static str,
    downloads: Option<downloads::Downloads>,
    network: Arc<Mutex<NetworkState>>,
    queue_control: Option<Arc<QueueControlHandle>>,
    #[cfg(any(test, feature = "test-fixtures"))]
    _workers: Arc<WorkerJoiner>,
}

fn failure() -> RequestError {
    RequestError::Retryable("任务暂时无法执行，请重试。".to_owned())
}

fn workers(
    app: &Application,
    name: &str,
    count: usize,
    capacity: usize,
    #[cfg(any(test, feature = "test-fixtures"))] joiner: &WorkerJoiner,
) -> Result<Sender<Job>, RequestError> {
    let (tx, rx) = bounded::<Job>(capacity);
    for _ in 0..count {
        let rx = rx.clone();
        let app = app.clone();
        let handle = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                while let Ok(job) = rx.recv_blocking() {
                    job(&app);
                }
            })
            .map_err(|_| failure())?;
        #[cfg(any(test, feature = "test-fixtures"))]
        joiner.push(handle);
        #[cfg(not(any(test, feature = "test-fixtures")))]
        let _ = handle;
    }
    Ok(tx)
}

pub fn set_roots(files: PathBuf, cache: PathBuf) -> std::io::Result<()> {
    storage::set_roots(files.join("giligili"), cache.join("giligili"))
}

static PROCESS: Mutex<Option<Client>> = Mutex::new(None);

#[cfg(any(test, feature = "test-fixtures"))]
static PROCESS_TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(any(test, feature = "test-fixtures"))]
fn reset_process_state() {
    let dropped = PROCESS.lock().unwrap_or_else(|e| e.into_inner()).take();
    drop(dropped);
    storage::reset_roots_for_test();
    history::set_remember(true);
    live::set_auto_wear_enabled(false);
    snapshots::invalidate();
    catalog::feed::clear_feedback_for_test();
}

#[cfg(any(test, feature = "test-fixtures"))]
pub struct IsolatedProcessGuard {
    dir: tempfile::TempDir,
    _lock: std::sync::MutexGuard<'static, ()>,
}

#[cfg(any(test, feature = "test-fixtures"))]
impl IsolatedProcessGuard {
    pub fn new() -> std::io::Result<Self> {
        let lock = PROCESS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_process_state();
        let dir = tempfile::tempdir()?;
        Ok(Self { dir, _lock: lock })
    }

    pub fn path(&self) -> &std::path::Path {
        self.dir.path()
    }

    pub fn files(&self) -> PathBuf {
        self.dir.path().join("files")
    }

    pub fn cache(&self) -> PathBuf {
        self.dir.path().join("cache")
    }

    pub fn runtime(&self) -> PathBuf {
        self.dir.path().join("runtime")
    }

    pub fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
impl Drop for IsolatedProcessGuard {
    fn drop(&mut self) {
        reset_process_state();
    }
}

pub fn suspend_background_downloads() {
    let downloads = PROCESS
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().and_then(Client::downloads));
    if let Some(queue) = downloads {
        let _ = queue.suspend_background();
    }
}

pub struct BackgroundDownloadStream(async_channel::Receiver<BackgroundProgress>);

impl BackgroundDownloadStream {
    pub async fn next(&self) -> Option<BackgroundProgress> {
        self.0.recv().await.ok()
    }
}

impl Client {
    pub async fn open(files: PathBuf, cache: PathBuf, offline: bool) -> Result<Self, RequestError> {
        Self::open_with_replay(files, cache, offline, false).await
    }

    pub async fn open_with_replay(
        files: PathBuf,
        cache: PathBuf,
        offline: bool,
        offline_replay: bool,
    ) -> Result<Self, RequestError> {
        let (tx, rx) = oneshot::channel();
        thread::Builder::new()
            .name("giligili-open".to_owned())
            .spawn(move || {
                let _ = tx.send(Self::connect(files, cache, offline, offline_replay));
            })
            .map_err(|_| failure())?;
        rx.await.map_err(|_| failure())?
    }

    fn connect(
        files: PathBuf,
        cache: PathBuf,
        offline: bool,
        offline_replay: bool,
    ) -> Result<Self, RequestError> {
        set_roots(files, cache)
            .map_err(|_| RequestError::Unavailable("无法打开应用私有目录。".to_owned()))?;
        let mut process = PROCESS.lock().map_err(|_| failure())?;
        if let Some(client) = process.as_ref() {
            return Ok(client.clone());
        }
        maintenance::install_diagnostics();
        if let Err(error) = maintenance::run_pending_reset() {
            log::warn!("pending reset incomplete ({error})");
        }
        #[expect(deprecated, reason = "Keep the mobile ring provider shared with NSH")]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let preferences = Preferences::load().unwrap_or_else(|_| {
            maintenance::warn(
                "mobile_client::preferences",
                "using safe defaults for unreadable preferences",
            );
            Preferences {
                muted: true,
                autoplay: false,
                history_mode: preferences::HistoryMode::Disabled,
                ..Preferences::default()
            }
        });
        let prefs = preferences.network.requests();
        let cache = Cache::open_or_memory(prefs.cache_max_bytes);
        #[cfg(any(test, feature = "test-fixtures"))]
        let app = if offline_replay {
            Application::new(
                adapter::offline_replay(&prefs, cache, adapter::MediaBudget::Compact),
                storage::Repositories,
                MobileWebDav,
                LocalFiles,
            )
            .with_snapshots(PageSnapshots::open_or_memory())
        } else {
            Application::new(
                adapter::connect(&prefs, cache, adapter::MediaBudget::Compact),
                storage::Repositories,
                MobileWebDav,
                LocalFiles,
            )
            .with_snapshots(PageSnapshots::open_or_memory())
        };
        #[cfg(not(any(test, feature = "test-fixtures")))]
        let app = {
            let _ = offline_replay;
            Application::new(
                adapter::connect(&prefs, cache, adapter::MediaBudget::Compact),
                storage::Repositories,
                MobileWebDav,
                LocalFiles,
            )
            .with_snapshots(PageSnapshots::open_or_memory())
        };
        preferences.apply_history(&app);
        let downloads = offline
            .then(|| {
                downloads::Downloads::open(app.clone())
                    .inspect(|queue| {
                        if let Err(error) = queue.set_wifi_only(preferences.wifi_only_download) {
                            maintenance::warn(
                                "mobile_client::downloads",
                                format!("offline wifi policy ({})", error.diagnostic()),
                            );
                        }
                    })
                    .map_err(|error| {
                        maintenance::warn(
                            "mobile_client::downloads",
                            format!("offline queue unavailable ({})", error.diagnostic()),
                        );
                    })
                    .ok()
            })
            .flatten();
        #[cfg(any(test, feature = "test-fixtures"))]
        let worker_joiner = Arc::new(WorkerJoiner::default());
        let queue_control = if let Some(queue) = downloads.clone() {
            let control = Arc::new(QueueControl::new());
            let worker = control.clone();
            let handle = thread::Builder::new()
                .name("giligili-lifecycle".into())
                .spawn(move || {
                    while let Some((network, visible)) = worker.take() {
                        if let Some(network) = network
                            && let Err(e) = queue.set_network(network)
                        {
                            maintenance::warn(
                                "mobile_client::downloads",
                                format!("offline network ({})", e.diagnostic()),
                            );
                        }
                        if let Some(visible) = visible
                            && let Err(e) = queue.set_foreground(visible)
                        {
                            maintenance::warn(
                                "mobile_client::downloads",
                                format!("offline lifecycle ({})", e.diagnostic()),
                            );
                        }
                    }
                })
                .map_err(|_| failure())?;
            #[cfg(any(test, feature = "test-fixtures"))]
            worker_joiner.push(handle);
            #[cfg(not(any(test, feature = "test-fixtures")))]
            let _ = handle;
            Some(Arc::new(QueueControlHandle(control)))
        } else {
            None
        };
        let client = Self {
            app: app.clone(),
            watch: watch::Sync::new(
                &app,
                &preferences,
                #[cfg(any(test, feature = "test-fixtures"))]
                &worker_joiner,
            )?,
            sponsor: sponsor::Service::new(&preferences.sponsor),
            preferences: Arc::new(Mutex::new(preferences)),
            downloads,
            network: Arc::new(Mutex::new(NetworkState::default())),
            queue_control,
            foreground: workers(
                &app,
                "giligili-browse",
                FOREGROUND_WORKERS,
                FOREGROUND_QUEUE_CAPACITY,
                #[cfg(any(test, feature = "test-fixtures"))]
                &worker_joiner,
            )?,
            playback: workers(
                &app,
                "giligili-playback",
                1,
                PLAYBACK_QUEUE_CAPACITY,
                #[cfg(any(test, feature = "test-fixtures"))]
                &worker_joiner,
            )?,
            background: workers(
                &app,
                "giligili-prefetch",
                2,
                16,
                #[cfg(any(test, feature = "test-fixtures"))]
                &worker_joiner,
            )?,
            writes: workers(
                &app,
                "giligili-save",
                1,
                32,
                #[cfg(any(test, feature = "test-fixtures"))]
                &worker_joiner,
            )?,
            user_agent: app.catalog().user_agent(),
            #[cfg(any(test, feature = "test-fixtures"))]
            _workers: worker_joiner,
        };
        *process = Some(client.clone());
        Ok(client)
    }

    pub fn preferences(&self) -> Preferences {
        self.preferences
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub async fn update_preferences(
        &self,
        expected: Preferences,
        value: Preferences,
    ) -> Result<(), RequestError> {
        self.save_preferences(expected, value, None).await
    }

    pub async fn update_layout(
        &self,
        update: impl FnOnce(&mut preferences::LayoutPrefs) + Send + 'static,
    ) -> Result<Preferences, RequestError> {
        let state = self.preferences.clone();
        self.write(move |_| apply_layout_patch(&state, update, Preferences::save))
            .await
    }

    pub async fn set_audio_delay_ms(&self, ms: i32) -> Result<Preferences, RequestError> {
        let state = self.preferences.clone();
        self.write(move |_| apply_audio_delay_patch(&state, ms, Preferences::save))
            .await
    }

    pub async fn set_volume_level(&self, level: u16) -> Result<Preferences, RequestError> {
        let state = self.preferences.clone();
        self.write(move |_| apply_volume_level_patch(&state, level, Preferences::save))
            .await
    }

    pub fn save_volume_level(&self, level: u16) -> Result<(), RequestError> {
        let state = self.preferences.clone();
        self.save(move |_| apply_volume_level_patch(&state, level, Preferences::save).map(|_| ()))
    }

    async fn save_preferences(
        &self,
        expected: Preferences,
        value: Preferences,
        import: Option<preferences::appearance::Import>,
    ) -> Result<(), RequestError> {
        let value = value.normalized();
        let watch = self.watch.clone();
        let sponsor = self.sponsor.clone();
        let downloads = self.downloads.clone();
        let preferences = self.preferences.clone();
        self.write(move |app| {
            // A stale window must not re-enable recording through an
            // unrelated edit. All settings and history writes are serialized.
            if value.search != expected.search
                || *preferences.lock().unwrap_or_else(|e| e.into_inner()) != expected
            {
                return Err(RequestError::Unavailable(
                    "本机设置已变化，请重新选择。".into(),
                ));
            }
            value
                .visuals
                .save(expected.visuals, import, || value.save())?;
            if expected.feed.source != value.feed.source
                || expected.feed.filters != value.feed.filters
            {
                snapshots::invalidate();
            }
            maintenance::apply(app, &expected.network, &value.network);
            watch.configure(&value);
            sponsor.configure(&value.sponsor);
            if expected.wifi_only_download != value.wifi_only_download
                && let Some(queue) = &downloads
                && let Err(error) = queue.set_wifi_only(value.wifi_only_download)
            {
                maintenance::warn(
                    "mobile_client::downloads",
                    format!("offline wifi policy ({})", error.diagnostic()),
                );
            }
            if expected.remember() != value.remember() {
                value.apply_history(app);
            }
            *preferences.lock().unwrap_or_else(|e| e.into_inner()) = value;
            Ok(())
        })
        .await
    }

    pub async fn edit_comment_rule(
        &self,
        expected: comments::Comments,
        index: Option<usize>,
        next: Option<comments::Rule>,
    ) -> Result<Preferences, &'static str> {
        let state = self.preferences.clone();
        self.write(move |_| {
            let mut current = state.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if current.danmaku.rules() != expected.rules() {
                return Ok(Err("本机规则已变化，请重新选择"));
            }
            if let Err(error) = current.danmaku.edit_rule(index, next) {
                return Ok(Err(error));
            }
            current.save()?;
            *state.lock().unwrap_or_else(|e| e.into_inner()) = current.clone();
            Ok(Ok(current))
        })
        .await
        .map_err(|_| "未能保存本机规则，请重试")?
    }

    /// Ordered with progress and search writes, including after a view closes.
    pub async fn write<T: Send + 'static>(
        &self,
        write: impl FnOnce(&Application) -> Result<T, RequestError> + Send + 'static,
    ) -> Result<T, RequestError> {
        let (tx, rx) = oneshot::channel();
        self.writes
            .try_send(Box::new(move |app| {
                let _ = tx.send(write(app));
            }))
            .map_err(|_| failure())?;
        rx.await.map_err(|_| failure())?
    }

    pub fn downloads(&self) -> Option<downloads::Downloads> {
        self.downloads.clone()
    }

    pub fn set_background_downloads(&self, supported: bool) {
        if let Some(queue) = &self.downloads
            && let Err(error) = queue.set_background_supported(supported)
        {
            maintenance::warn(
                "mobile_client::downloads",
                format!("offline background policy ({})", error.diagnostic()),
            );
        }
    }

    pub fn suspend_background_downloads(&self) {
        if let Some(queue) = &self.downloads
            && let Err(error) = queue.suspend_background()
        {
            maintenance::warn(
                "mobile_client::downloads",
                format!("offline background suspend ({})", error.diagnostic()),
            );
        }
    }

    pub fn sponsor_endpoint(&self) -> Option<url::Url> {
        self.preferences().sponsor.settings().configured_server()
    }

    pub fn set_background_download_observer(
        &self,
        observer: Arc<dyn Fn(BackgroundProgress) + Send + Sync>,
    ) {
        if let Some(queue) = &self.downloads
            && let Err(error) = queue.set_background_observer(observer)
        {
            maintenance::warn(
                "mobile_client::downloads",
                format!("offline background observer ({})", error.diagnostic()),
            );
        }
    }

    pub fn background_download_stream(&self) -> BackgroundDownloadStream {
        let (tx, rx) = bounded(8);
        self.set_background_download_observer(Arc::new(move |progress| {
            let _ = tx.try_send(progress);
        }));
        BackgroundDownloadStream(rx)
    }

    pub fn set_visible(&self, visible: bool) {
        if let Some(control) = &self.queue_control {
            control.0.set_visible(visible);
        }
    }

    pub fn network(&self) -> NetworkState {
        *self.network.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_network(&self, network: NetworkState) {
        {
            let mut current = self.network.lock().unwrap_or_else(|e| e.into_inner());
            if *current == network {
                return;
            }
            *current = network;
        }
        if let Some(control) = &self.queue_control {
            control.0.set_network(network);
        }
    }

    pub fn user_agent(&self) -> &'static str {
        self.user_agent
    }

    pub async fn check_update(
        &self,
        current_version: String,
        platform: app_core::updates::UpdatePlatform,
        channel: app_core::updates::UpdateChannel,
        package: Option<app_core::updates::PackageKind>,
    ) -> Result<app_core::updates::Check, String> {
        self.read(Priority::Interactive, move |app| {
            app_core::updates::check_update(
                app.updates(),
                &current_version,
                platform,
                channel,
                package,
            )
            .map_err(RequestError::Retryable)
        })
        .await
        .map_err(|error| error.to_string())
    }

    pub fn download_update(
        &self,
        package: app_core::updates::Package,
    ) -> Result<updates::DownloadTransfer, String> {
        updates::start_download(self.app.clone(), package)
    }

    pub async fn read<T: Send + 'static>(
        &self,
        priority: Priority,
        load: impl FnOnce(&Application) -> Result<T, RequestError> + Send + 'static,
    ) -> Result<T, RequestError> {
        let queue = match priority {
            Priority::Playback => &self.playback,
            Priority::Interactive => &self.foreground,
            Priority::Cover | Priority::Background => &self.background,
        };
        let scope = ReadScope::default();
        let context = scope.context(priority);
        let (tx, rx) = oneshot::channel();
        queue
            .try_send(Box::new(move |app| {
                if !context.cancelled() {
                    let result = context.run(|| load(app));
                    let _ = tx.send(result);
                }
            }))
            .map_err(|_| failure())?;
        let result = rx.await.map_err(|_| failure())?;
        drop(scope);
        result
    }

    pub async fn clear_all_data(&self) -> Result<(), RequestError> {
        let preferences = self.preferences.clone();
        let watch = self.watch.clone();
        let sponsor = self.sponsor.clone();
        let downloads = self.downloads.clone();
        self.write(move |app| {
            if let Some(queue) = &downloads {
                let _ = queue.set_paused(true);
                if let Ok(snapshot) = queue.snapshot("") {
                    for row in snapshot.rows.into_iter().chain(snapshot.hidden_complete) {
                        let _ = queue.remove(&row.key);
                    }
                }
            }
            maintenance::clear_all_data(app)?;
            let defaults = Preferences::default();
            let current = preferences
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            maintenance::apply(app, &current.network, &defaults.network);
            watch.configure(&defaults);
            sponsor.configure(&defaults.sponsor);
            defaults.apply_history(app);
            *preferences.lock().unwrap_or_else(|e| e.into_inner()) = defaults;
            Ok(())
        })
        .await
    }

    pub fn save(
        &self,
        write: impl FnOnce(&Application) -> Result<(), RequestError> + Send + 'static,
    ) -> Result<(), RequestError> {
        self.writes
            .try_send(Box::new(move |app| {
                if let Err(e) = write(app) {
                    maintenance::warn(
                        "mobile_client::save",
                        format!("save failed ({})", e.diagnostic()),
                    );
                }
            }))
            .map_err(|_| failure())
    }
}

fn apply_layout_patch(
    state: &Mutex<Preferences>,
    update: impl FnOnce(&mut preferences::LayoutPrefs),
    persist: impl FnOnce(&Preferences) -> Result<(), RequestError>,
) -> Result<Preferences, RequestError> {
    let current = state.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut next = current.clone();
    let mut layout = next.layout();
    update(&mut layout);
    next.apply_layout(layout);
    if next != current {
        persist(&next)?;
        *state.lock().unwrap_or_else(|e| e.into_inner()) = next.clone();
    }
    Ok(next)
}

fn apply_audio_delay_patch(
    state: &Mutex<Preferences>,
    ms: i32,
    persist: impl FnOnce(&Preferences) -> Result<(), RequestError>,
) -> Result<Preferences, RequestError> {
    let current = state.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut next = current.clone();
    next.audio_delay_ms = media_core::playback::normalize_audio_delay_ms(ms);
    if next != current {
        persist(&next)?;
        *state.lock().unwrap_or_else(|e| e.into_inner()) = next.clone();
    }
    Ok(next)
}

fn apply_volume_level_patch(
    state: &Mutex<Preferences>,
    level: u16,
    persist: impl FnOnce(&Preferences) -> Result<(), RequestError>,
) -> Result<Preferences, RequestError> {
    let current = state.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut next = current.clone();
    next.volume_level = level.min(media_core::playback::Volume::default().limit);
    if next != current {
        persist(&next)?;
        *state.lock().unwrap_or_else(|e| e.into_inner()) = next.clone();
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_delay_patch_normalizes_and_skips_redundant_writes() {
        let state = Mutex::new(Preferences::default());
        let mut writes = 0;
        let saved = apply_audio_delay_patch(&state, -163, |prefs| {
            writes += 1;
            assert_eq!(prefs.audio_delay_ms, -175);
            Ok(())
        })
        .unwrap();
        assert_eq!(saved.audio_delay_ms, -175);
        assert_eq!(writes, 1);

        let unchanged = apply_audio_delay_patch(&state, -175, |_| {
            writes += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(unchanged.audio_delay_ms, -175);
        assert_eq!(writes, 1);

        let clamped = apply_audio_delay_patch(&state, 9999, |prefs| {
            writes += 1;
            assert_eq!(
                prefs.audio_delay_ms,
                media_core::playback::AUDIO_DELAY_MAX_MS
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(
            clamped.audio_delay_ms,
            media_core::playback::AUDIO_DELAY_MAX_MS
        );
        assert_eq!(writes, 2);
    }

    #[test]
    fn volume_level_patch_clamps_and_skips_redundant_writes() {
        let state = Mutex::new(Preferences::default());
        let mut writes = 0;
        let saved = apply_volume_level_patch(&state, 42, |prefs| {
            writes += 1;
            assert_eq!(prefs.volume_level, 42);
            Ok(())
        })
        .unwrap();
        assert_eq!(saved.volume_level, 42);
        assert_eq!(writes, 1);

        let unchanged = apply_volume_level_patch(&state, 42, |_| {
            writes += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(unchanged.volume_level, 42);
        assert_eq!(writes, 1);

        let clamped = apply_volume_level_patch(&state, 250, |prefs| {
            writes += 1;
            assert_eq!(prefs.volume_level, 100);
            Ok(())
        })
        .unwrap();
        assert_eq!(clamped.volume_level, 100);
        assert_eq!(writes, 2);
    }

    #[test]
    fn queue_control_keeps_latest_visible_and_network_independently() {
        let control = QueueControl::new();
        control.set_visible(true);
        control.set_network(NetworkState::new(NetworkKind::Wifi, false));
        control.set_network(NetworkState::new(NetworkKind::Cellular, true));
        assert_eq!(
            control.take(),
            Some((
                Some(NetworkState::new(NetworkKind::Cellular, true)),
                Some(true)
            ))
        );
    }

    #[test]
    fn queue_control_drains_pending_updates_and_wakes_closed_worker() {
        let control = Arc::new(QueueControl::new());
        let handle = QueueControlHandle(control.clone());
        handle.0.set_visible(false);
        drop(handle);
        assert_eq!(control.take(), Some((None, Some(false))));
        assert_eq!(control.take(), None);

        let parked = Arc::new(QueueControl::new());
        let handle = QueueControlHandle(parked.clone());
        let worker = thread::spawn(move || parked.take());
        drop(handle);
        assert_eq!(worker.join().unwrap(), None);
    }

    #[test]
    fn layout_patch_updates_only_layout_skips_noops_and_rolls_back_on_error()
    -> Result<(), RequestError> {
        use preferences::{HistoryMode, PlaybackSurface, SidebarWidths};

        let initial = Preferences {
            muted: true,
            watch_sync: true,
            history_mode: HistoryMode::Paused,
            ..Preferences::default()
        };
        let state = Mutex::new(initial.clone());

        let mut writes = 0usize;
        let unchanged = apply_layout_patch(
            &state,
            |_| {},
            |_| {
                writes += 1;
                Ok(())
            },
        )?;
        assert_eq!(writes, 0);
        assert_eq!(unchanged, initial);

        let updated = apply_layout_patch(
            &state,
            |layout| {
                layout.sidebars.toggle_navigation();
                layout.sidebars.detail = Some(9999);
                layout
                    .playback_layouts
                    .set_theater(PlaybackSurface::Video, true);
                layout.theater_sidebar_open = true;
            },
            |_| {
                writes += 1;
                Ok(())
            },
        )?;
        assert_eq!(writes, 1);
        assert_eq!(
            updated.sidebars.navigation,
            Some(SidebarWidths::RAIL_DEFAULT)
        );
        assert_eq!(updated.sidebars.detail, None);
        assert!(updated.playback_layouts.is_theater(PlaybackSurface::Video));
        assert!(updated.theater_sidebar_open);
        assert!(updated.muted);
        assert!(updated.watch_sync);
        assert_eq!(updated.history_mode, HistoryMode::Paused);

        let failed = apply_layout_patch(
            &state,
            |layout| {
                layout.theater_sidebar_open = false;
            },
            |_| Err(RequestError::Retryable("disk full".into())),
        );
        assert!(failed.is_err());
        assert!(
            state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .theater_sidebar_open
        );
        Ok(())
    }
}
