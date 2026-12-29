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
#[cfg(feature = "test-fixtures")]
const LOCAL_WORKERS: usize = 4;
#[cfg(not(feature = "test-fixtures"))]
const LOCAL_WORKERS: usize = 2;
const LOCAL_QUEUE_CAPACITY: usize = 32;
const PLAYBACK_QUEUE_CAPACITY: usize = 16;

#[derive(Default)]
struct QueueControlState {
    visible: Option<bool>,
    network: Option<NetworkState>,
    suspend_background: bool,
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
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.visible = Some(visible);
        if visible {
            pending.suspend_background = false;
        }
        self.wake.notify_one();
    }

    fn set_network(&self, network: NetworkState) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .network = Some(network);
        self.wake.notify_one();
    }

    fn set_suspend_background(&self) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .suspend_background = true;
        self.wake.notify_one();
    }

    fn is_closed(&self) -> bool {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .closed
    }

    fn has_pending(&self) -> bool {
        let pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.network.is_some() || pending.visible.is_some() || pending.suspend_background
    }

    fn close(&self) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .closed = true;
        self.wake.notify_all();
    }

    fn try_take(&self) -> Option<(Option<NetworkState>, Option<bool>, bool)> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if pending.network.is_some() || pending.visible.is_some() || pending.suspend_background {
            let suspend = std::mem::take(&mut pending.suspend_background);
            return Some((pending.network.take(), pending.visible.take(), suspend));
        }
        None
    }

    fn take(&self) -> Option<(Option<NetworkState>, Option<bool>, bool)> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if pending.network.is_some() || pending.visible.is_some() || pending.suspend_background
            {
                let suspend = std::mem::take(&mut pending.suspend_background);
                return Some((pending.network.take(), pending.visible.take(), suspend));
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

type BackgroundObserver = Arc<dyn Fn(BackgroundProgress) + Send + Sync>;

struct PendingDownloads {
    wifi_only: bool,
    background_supported: bool,
    observer: Option<BackgroundObserver>,
    observer_generation: u64,
    started: bool,
}

enum DownloadsState {
    Opening(PendingDownloads),
    Ready(downloads::Downloads),
    Unavailable,
}

struct DownloadsSlot {
    state: Mutex<DownloadsState>,
    ready: Condvar,
}

struct DownloadsFinishGuard<'a>(&'a DownloadsSlot);

impl Drop for DownloadsFinishGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(&*state, DownloadsState::Opening(_)) {
            *state = DownloadsState::Unavailable;
            self.0.ready.notify_all();
        }
    }
}

impl DownloadsSlot {
    fn new(wifi_only: bool) -> Self {
        Self {
            state: Mutex::new(DownloadsState::Opening(PendingDownloads {
                wifi_only,
                background_supported: false,
                observer: None,
                observer_generation: 0,
                started: false,
            })),
            ready: Condvar::new(),
        }
    }

    fn wait(&self) -> Option<downloads::Downloads> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match &*state {
                DownloadsState::Opening(_) => {
                    state = self.ready.wait(state).unwrap_or_else(|e| e.into_inner());
                }
                DownloadsState::Ready(queue) => return Some(queue.clone()),
                DownloadsState::Unavailable => return None,
            }
        }
    }

    fn mark_unavailable(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        *state = DownloadsState::Unavailable;
        self.ready.notify_all();
    }

    fn set_wifi_only(&self, wifi_only: bool) {
        let queue = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            match &mut *state {
                DownloadsState::Opening(pending) => {
                    pending.wifi_only = wifi_only;
                    return;
                }
                DownloadsState::Ready(queue) => queue.clone(),
                DownloadsState::Unavailable => return,
            }
        };
        if let Err(error) = queue.set_wifi_only(wifi_only) {
            maintenance::warn(
                "mobile_client::downloads",
                format!("offline wifi policy ({})", error.diagnostic()),
            );
        }
    }

    fn set_background_supported(&self, supported: bool) {
        let queue = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            match &mut *state {
                DownloadsState::Opening(pending) => {
                    pending.background_supported = supported;
                    return;
                }
                DownloadsState::Ready(queue) => queue.clone(),
                DownloadsState::Unavailable => return,
            }
        };
        if let Err(error) = queue.set_background_supported(supported) {
            maintenance::warn(
                "mobile_client::downloads",
                format!("offline background policy ({})", error.diagnostic()),
            );
        }
    }

    fn set_background_observer(&self, observer: BackgroundObserver) {
        let queue = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            match &mut *state {
                DownloadsState::Opening(pending) => {
                    pending.observer = Some(observer);
                    pending.observer_generation = pending.observer_generation.wrapping_add(1);
                    return;
                }
                DownloadsState::Ready(queue) => queue.clone(),
                DownloadsState::Unavailable => return,
            }
        };
        if let Err(error) = queue.set_background_observer(observer) {
            maintenance::warn(
                "mobile_client::downloads",
                format!("offline background observer ({})", error.diagnostic()),
            );
        }
    }

    fn finish(
        &self,
        queue: downloads::Downloads,
        control: &QueueControl,
    ) -> Option<downloads::Downloads> {
        let mut applied_wifi = None;
        let mut applied_bg = None;
        let mut applied_obs_gen = 0u64;
        loop {
            if control.is_closed() {
                self.mark_unavailable();
                return None;
            }
            let (obs_gen, wifi_only, bg_supported, observer) = {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                match &mut *state {
                    DownloadsState::Opening(pending) => {
                        if applied_wifi == Some(pending.wifi_only)
                            && applied_bg == Some(pending.background_supported)
                            && applied_obs_gen == pending.observer_generation
                            && !control.has_pending()
                        {
                            *state = DownloadsState::Ready(queue.clone());
                            self.ready.notify_all();
                            return Some(queue);
                        }
                        let observer = (pending.observer_generation != applied_obs_gen)
                            .then(|| pending.observer.clone())
                            .flatten();
                        (
                            pending.observer_generation,
                            pending.wifi_only,
                            pending.background_supported,
                            observer,
                        )
                    }
                    DownloadsState::Ready(_) | DownloadsState::Unavailable => return None,
                }
            };
            if applied_wifi != Some(wifi_only) {
                if let Err(error) = queue.set_wifi_only(wifi_only) {
                    maintenance::warn(
                        "mobile_client::downloads",
                        format!("offline wifi policy ({})", error.diagnostic()),
                    );
                }
                applied_wifi = Some(wifi_only);
            }
            if applied_bg != Some(bg_supported) {
                if let Err(error) = queue.set_background_supported(bg_supported) {
                    maintenance::warn(
                        "mobile_client::downloads",
                        format!("offline background policy ({})", error.diagnostic()),
                    );
                }
                applied_bg = Some(bg_supported);
            }
            if let Some((network, visible, suspend)) = control.try_take() {
                apply_queue_control(&queue, network, visible, suspend);
            }
            if let Some(observer) = observer
                && let Err(error) = queue.set_background_observer(observer)
            {
                maintenance::warn(
                    "mobile_client::downloads",
                    format!("offline background observer ({})", error.diagnostic()),
                );
            }
            applied_obs_gen = obs_gen;
        }
    }
}

struct DownloadsHandle {
    slot: Arc<DownloadsSlot>,
    app: Application,
    control: QueueControlHandle,
    #[cfg(any(test, feature = "test-fixtures"))]
    lifecycle: WorkerJoiner,
}

impl DownloadsHandle {
    fn new(app: Application, wifi_only: bool) -> Self {
        Self {
            slot: Arc::new(DownloadsSlot::new(wifi_only)),
            app,
            control: QueueControlHandle(Arc::new(QueueControl::new())),
            #[cfg(any(test, feature = "test-fixtures"))]
            lifecycle: WorkerJoiner::default(),
        }
    }

    fn start(&self) {
        {
            let mut state = self.slot.state.lock().unwrap_or_else(|e| e.into_inner());
            match &mut *state {
                DownloadsState::Opening(pending) if !pending.started => {
                    pending.started = true;
                }
                _ => return,
            }
        }
        let slot = self.slot.clone();
        let app = self.app.clone();
        let control = self.control.0.clone();
        match thread::Builder::new()
            .name("giligili-lifecycle".into())
            .spawn(move || run_downloads_lifecycle(slot, app, control))
        {
            #[cfg(any(test, feature = "test-fixtures"))]
            Ok(worker) => self.lifecycle.push(worker),
            #[cfg(not(any(test, feature = "test-fixtures")))]
            Ok(_) => {}
            Err(_) => {
                maintenance::warn(
                    "mobile_client::downloads",
                    "offline queue unavailable (lifecycle thread failed)",
                );
                self.slot.mark_unavailable();
            }
        }
    }

    fn get(&self) -> Option<downloads::Downloads> {
        self.start();
        self.slot.wait()
    }

    fn set_wifi_only(&self, wifi_only: bool) {
        self.slot.set_wifi_only(wifi_only);
    }

    fn set_background_supported(&self, supported: bool) {
        self.slot.set_background_supported(supported);
    }

    fn set_background_observer(&self, observer: BackgroundObserver) {
        self.slot.set_background_observer(observer);
    }

    fn suspend_background(&self) {
        let queue = {
            let state = self.slot.state.lock().unwrap_or_else(|e| e.into_inner());
            match &*state {
                DownloadsState::Opening(_) => {
                    self.control.0.set_suspend_background();
                    return;
                }
                DownloadsState::Ready(queue) => queue.clone(),
                DownloadsState::Unavailable => return,
            }
        };
        if let Err(error) = queue.suspend_background() {
            maintenance::warn(
                "mobile_client::downloads",
                format!("offline background suspend ({})", error.diagnostic()),
            );
        }
    }

    fn set_visible(&self, visible: bool) {
        self.control.0.set_visible(visible);
    }

    fn set_network(&self, network: NetworkState) {
        self.control.0.set_network(network);
    }
}

fn apply_queue_control(
    queue: &downloads::Downloads,
    network: Option<NetworkState>,
    visible: Option<bool>,
    suspend_background: bool,
) {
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
    if suspend_background && let Err(e) = queue.suspend_background() {
        maintenance::warn(
            "mobile_client::downloads",
            format!("offline background suspend ({})", e.diagnostic()),
        );
    }
}

fn run_downloads_lifecycle(slot: Arc<DownloadsSlot>, app: Application, control: Arc<QueueControl>) {
    let _guard = DownloadsFinishGuard(&slot);
    if control.is_closed() {
        return;
    }
    let queue = match downloads::Downloads::open(app) {
        Ok(queue) => queue,
        Err(error) => {
            maintenance::warn(
                "mobile_client::downloads",
                format!("offline queue unavailable ({})", error.diagnostic()),
            );
            slot.mark_unavailable();
            return;
        }
    };
    let Some(queue) = slot.finish(queue, &control) else {
        return;
    };
    while let Some((network, visible, suspend)) = control.take() {
        apply_queue_control(&queue, network, visible, suspend);
    }
}

#[derive(Clone)]
pub struct Client {
    app: Application,
    preferences: Arc<Mutex<Preferences>>,
    foreground: Sender<Job>,
    local: Sender<Job>,
    playback: Sender<Job>,
    background: Sender<Job>,
    writes: Sender<Job>,
    watch: watch::Sync,
    sponsor: sponsor::Service,
    user_agent: &'static str,
    downloads: Option<Arc<DownloadsHandle>>,
    network: Arc<Mutex<NetworkState>>,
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
    let client = PROCESS
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().cloned());
    if let Some(client) = client {
        client.suspend_background_downloads();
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
        #[cfg(any(test, feature = "test-fixtures"))]
        let worker_joiner = Arc::new(WorkerJoiner::default());
        let downloads = offline.then(|| {
            Arc::new(DownloadsHandle::new(
                app.clone(),
                preferences.wifi_only_download,
            ))
        });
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
            local: workers(
                &app,
                "giligili-local",
                LOCAL_WORKERS,
                LOCAL_QUEUE_CAPACITY,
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
                && let Some(downloads) = &downloads
            {
                downloads.set_wifi_only(value.wifi_only_download);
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

    pub fn start_downloads(&self) {
        if let Some(downloads) = &self.downloads {
            downloads.start();
        }
    }

    pub fn downloads(&self) -> Option<downloads::Downloads> {
        self.downloads.as_deref().and_then(DownloadsHandle::get)
    }

    pub fn set_background_downloads(&self, supported: bool) {
        if let Some(downloads) = &self.downloads {
            downloads.set_background_supported(supported);
        }
    }

    pub fn suspend_background_downloads(&self) {
        if let Some(downloads) = &self.downloads {
            downloads.suspend_background();
        }
    }

    pub fn sponsor_endpoint(&self) -> Option<url::Url> {
        self.preferences().sponsor.settings().configured_server()
    }

    pub fn set_background_download_observer(
        &self,
        observer: Arc<dyn Fn(BackgroundProgress) + Send + Sync>,
    ) {
        if let Some(downloads) = &self.downloads {
            downloads.set_background_observer(observer);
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
        if let Some(downloads) = &self.downloads {
            downloads.set_visible(visible);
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
        if let Some(downloads) = &self.downloads {
            downloads.set_network(network);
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
        self.read(Priority::Background, move |app| {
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
        self.dispatch(queue, priority, load).await
    }

    pub async fn read_local<T: Send + 'static>(
        &self,
        load: impl FnOnce(&Application) -> Result<T, RequestError> + Send + 'static,
    ) -> Result<T, RequestError> {
        self.dispatch(&self.local, Priority::Interactive, load)
            .await
    }

    async fn dispatch<T: Send + 'static>(
        &self,
        queue: &Sender<Job>,
        priority: Priority,
        load: impl FnOnce(&Application) -> Result<T, RequestError> + Send + 'static,
    ) -> Result<T, RequestError> {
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
            if let Some(queue) = downloads.as_deref().and_then(DownloadsHandle::get) {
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
    fn update_checks_leave_foreground_workers_free_and_local_reads_survive_saturation() {
        use app_core::{
            feed::preferences::FeedPrefs,
            snapshots::SnapshotLoad,
            updates::{PackageKind, UpdateChannel, UpdatePlatform},
        };
        use std::{
            pin::pin,
            sync::mpsc,
            task::{Context, Waker},
            time::Duration,
        };

        const TIMEOUT: Duration = Duration::from_secs(5);

        fn hold_workers(queue: &Sender<Job>, count: usize) -> Sender<()> {
            let (release, wait) = bounded(1);
            let (started, ready) = mpsc::channel();
            for _ in 0..count {
                let started = started.clone();
                let wait = wait.clone();
                queue
                    .try_send(Box::new(move |_| {
                        let _ = started.send(());
                        let _ = wait.recv_blocking();
                    }))
                    .unwrap();
            }
            for _ in 0..count {
                ready.recv_timeout(TIMEOUT).unwrap();
            }
            release
        }

        let dir = IsolatedProcessGuard::new().unwrap();
        let mut client = futures_executor::block_on(Client::open_with_replay(
            dir.files(),
            dir.cache(),
            false,
            true,
        ))
        .unwrap();
        let (background, pending) = bounded(1);
        client.background = background;
        let mut cx = Context::from_waker(Waker::noop());
        let mut update = pin!(client.check_update(
            "0.1.0".into(),
            UpdatePlatform::Android,
            UpdateChannel::Stable,
            Some(PackageKind::AndroidArm64Apk),
        ));
        assert!(update.as_mut().poll(&mut cx).is_pending());
        let _update_job = pending.try_recv().unwrap();

        let _foreground = hold_workers(&client.foreground, FOREGROUND_WORKERS);
        let (finished, result) = mpsc::channel();
        let mut local = pin!(client.read_local(move |app| {
            let page = snapshots::open(
                app,
                catalog::Home::Popular,
                SnapshotLoad::Open,
                &FeedPrefs::default(),
            );
            finished.send(page.map(|_| ())).unwrap();
            Ok(())
        }));
        let _ = local.as_mut().poll(&mut cx);
        result.recv_timeout(TIMEOUT).unwrap().unwrap();
        futures_executor::block_on(local).unwrap();

        let release = hold_workers(&client.local, LOCAL_WORKERS);
        let (ran, observed) = mpsc::channel();
        {
            let mut cancelled = pin!(client.read_local(move |_| {
                let _ = ran.send(());
                Ok(())
            }));
            assert!(cancelled.as_mut().poll(&mut cx).is_pending());
        }
        drop(release);
        assert_eq!(
            observed.recv_timeout(TIMEOUT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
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
                Some(true),
                false,
            ))
        );
    }

    #[test]
    fn queue_control_tracks_suspend_background_and_clears_it_on_foreground() {
        let control = QueueControl::new();
        control.set_visible(false);
        control.set_suspend_background();
        assert_eq!(control.take(), Some((None, Some(false), true)));

        control.set_visible(false);
        control.set_suspend_background();
        control.set_visible(true);
        assert_eq!(control.take(), Some((None, Some(true), false)));
    }

    #[test]
    fn queue_control_drains_pending_updates_and_wakes_closed_worker() {
        let control = Arc::new(QueueControl::new());
        let handle = QueueControlHandle(control.clone());
        handle.0.set_visible(false);
        drop(handle);
        assert_eq!(control.take(), Some((None, Some(false), false)));
        assert_eq!(control.take(), None);

        let parked = Arc::new(QueueControl::new());
        let handle = QueueControlHandle(parked.clone());
        let worker = thread::spawn(move || parked.take());
        drop(handle);
        assert_eq!(worker.join().unwrap(), None);
    }

    #[test]
    fn downloads_slot_wakes_waiters_when_unavailable_and_records_pending_updates() {
        let slot = Arc::new(DownloadsSlot::new(false));
        slot.set_wifi_only(true);
        slot.set_background_supported(true);
        slot.set_background_observer(Arc::new(|_| {}));

        let waiter_slot = slot.clone();
        let waiter = thread::spawn(move || waiter_slot.wait());
        slot.mark_unavailable();
        assert!(waiter.join().unwrap().is_none());
        assert!(slot.wait().is_none());
    }

    #[test]
    fn downloads_finish_drains_late_control_and_ready_suspend_skips_control_queue()
    -> Result<(), RequestError> {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        let dir = IsolatedProcessGuard::new().map_err(|_| failure())?;
        set_roots(dir.files(), dir.cache()).map_err(|_| failure())?;
        let prefs = app_core::network::NetworkPrefs::default();
        let app = Application::new(
            adapter::connect(
                &prefs,
                Cache::open_or_memory(0),
                adapter::MediaBudget::Compact,
            ),
            storage::Repositories,
            MobileWebDav,
            LocalFiles,
        );
        let handle = DownloadsHandle::new(app.clone(), false);
        handle.set_visible(false);
        handle.suspend_background();
        assert!(handle.control.0.has_pending());

        let injected = Arc::new(AtomicBool::new(false));
        let emit_count = Arc::new(AtomicUsize::new(0));
        let control_for_obs = handle.control.0.clone();
        let injected_flag = injected.clone();
        let emits = emit_count.clone();
        handle.set_background_observer(Arc::new(move |_| {
            emits.fetch_add(1, Ordering::Relaxed);
            if !injected_flag.swap(true, Ordering::Relaxed) {
                control_for_obs.set_network(NetworkState::new(NetworkKind::Wifi, false));
                control_for_obs.set_visible(true);
            }
        }));

        let opened = downloads::Downloads::open_in(app, dir.path().to_path_buf())?;
        let ready = handle
            .slot
            .finish(opened, &handle.control.0)
            .ok_or_else(failure)?;
        assert!(injected.load(Ordering::Relaxed));
        assert!(!handle.control.0.has_pending());
        assert_eq!(handle.control.0.try_take(), None);
        ready.set_paused(false)?;

        let emits_before_suspend = emit_count.load(Ordering::Relaxed);
        handle.suspend_background();
        assert_eq!(handle.control.0.try_take(), None);
        assert_eq!(emit_count.load(Ordering::Relaxed), emits_before_suspend + 1);
        Ok(())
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
