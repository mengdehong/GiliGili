pub mod downloads;
pub mod export;
#[cfg(any(test, feature = "test-fixtures"))]
mod in_memory_fixture;
pub mod maintenance;
pub mod updates;

#[cfg(any(test, feature = "test-fixtures"))]
pub use in_memory_fixture::in_memory_replay_application;
#[cfg(feature = "test-fixtures")]
pub use storage::credentials;

pub use nsh_client::{
    BackgroundProgress, Client, Diagnostics, Executor, InlineExecutor, Job, LocalStore,
    MediaExporter, MemoryLocalStore, NetworkKind, NetworkState, NoopDiagnostics, OfflineService,
    Queue, Runtime, UpdateInstaller, account, article, backup, blocks, captions, cast, catalog,
    comments, continue_watching, creator, history, incoming, island, library, live, live_chat,
    media_artwork, messages, mine, overlay, playback, playlist, preferences, replies, rich,
    runtime, search, series, snapshots, social, sponsor, subjects, timeline, watch, watched, web,
};

use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    thread,
    time::Duration,
};

use app_core::{Application, RequestError};
use futures_channel::oneshot;
use preferences::{
    Preferences,
    appearance::{Asset, Slot},
};
use serde::Deserialize;
use serde_json::Value;
use storage::{backup::MobileWebDav, cache::Cache, offline::LocalFiles, snapshots::PageSnapshots};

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
const WORKER_IDLE_TIMEOUT: Duration = Duration::from_secs(15);

fn failure() -> RequestError {
    RequestError::Retryable("任务暂时无法执行，请重试。".to_owned())
}

fn file_error() -> RequestError {
    RequestError::Unavailable("无法读写本机设置文件，请重试。".to_owned())
}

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
    has_existing_queue: bool,
    #[cfg(any(test, feature = "test-fixtures"))]
    lifecycle: WorkerJoiner,
}

impl DownloadsHandle {
    fn new(app: Application, wifi_only: bool, has_existing_queue: bool) -> Self {
        Self {
            slot: Arc::new(DownloadsSlot::new(wifi_only)),
            app,
            control: QueueControlHandle(Arc::new(QueueControl::new())),
            has_existing_queue,
            #[cfg(any(test, feature = "test-fixtures"))]
            lifecycle: WorkerJoiner::default(),
        }
    }

    fn ensure_started(&self) {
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
}

impl OfflineService for DownloadsHandle {
    fn start(&self) {
        if self.has_existing_queue {
            self.ensure_started();
        }
    }

    fn get(&self) -> Option<downloads::Downloads> {
        self.ensure_started();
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
    let queue = match downloads::open(app) {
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

struct PoolState {
    queue: VecDeque<Job>,
    spawned: usize,
    idle: usize,
    closed: bool,
}

struct WorkerPool {
    state: Arc<(Mutex<PoolState>, Condvar)>,
    app: Application,
    name: &'static str,
    max_workers: usize,
    capacity: usize,
    idle_timeout: Duration,
    #[cfg(any(test, feature = "test-fixtures"))]
    joiner: Arc<WorkerJoiner>,
}

impl WorkerPool {
    fn new(
        app: &Application,
        name: &'static str,
        max_workers: usize,
        capacity: usize,
        #[cfg(any(test, feature = "test-fixtures"))] joiner: Arc<WorkerJoiner>,
    ) -> Self {
        Self::with_timeout(
            app,
            name,
            max_workers,
            capacity,
            WORKER_IDLE_TIMEOUT,
            #[cfg(any(test, feature = "test-fixtures"))]
            joiner,
        )
    }

    fn with_timeout(
        app: &Application,
        name: &'static str,
        max_workers: usize,
        capacity: usize,
        idle_timeout: Duration,
        #[cfg(any(test, feature = "test-fixtures"))] joiner: Arc<WorkerJoiner>,
    ) -> Self {
        Self {
            state: Arc::new((
                Mutex::new(PoolState {
                    queue: VecDeque::new(),
                    spawned: 0,
                    idle: 0,
                    closed: false,
                }),
                Condvar::new(),
            )),
            app: app.clone(),
            name,
            max_workers,
            capacity,
            idle_timeout,
            #[cfg(any(test, feature = "test-fixtures"))]
            joiner,
        }
    }

    fn spawn_worker_locked(&self, state: &mut PoolState) -> Result<(), RequestError> {
        let shared = self.state.clone();
        let app = self.app.clone();
        let idle_timeout = self.idle_timeout;
        match thread::Builder::new()
            .name(self.name.to_owned())
            .spawn(move || {
                let (lock, wake) = &*shared;
                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(job) = guard.queue.pop_front() {
                        drop(guard);
                        job(&app);
                        guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                        continue;
                    }
                    if guard.closed {
                        guard.spawned = guard.spawned.saturating_sub(1);
                        return;
                    }
                    guard.idle += 1;
                    let (mut next, result) = wake
                        .wait_timeout(guard, idle_timeout)
                        .unwrap_or_else(|e| e.into_inner());
                    next.idle = next.idle.saturating_sub(1);
                    guard = next;
                    if result.timed_out() && guard.queue.is_empty() {
                        guard.spawned = guard.spawned.saturating_sub(1);
                        return;
                    }
                }
            }) {
            Ok(handle) => {
                state.spawned += 1;
                #[cfg(any(test, feature = "test-fixtures"))]
                self.joiner.push(handle);
                #[cfg(not(any(test, feature = "test-fixtures")))]
                let _ = handle;
                Ok(())
            }
            Err(_) if state.spawned > 0 => Ok(()),
            Err(_) => Err(failure()),
        }
    }

    fn enqueue(&self, job: Job, force: bool) -> Result<bool, RequestError> {
        let (lock, wake) = &*self.state;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        if state.closed {
            return Err(failure());
        }
        if !force && state.queue.len() >= self.capacity {
            return Err(failure());
        }
        let evicted = if force && state.queue.len() >= self.capacity {
            state.queue.pop_front().is_some()
        } else {
            false
        };
        state.queue.push_back(job);
        if state.idle < state.queue.len()
            && state.spawned < self.max_workers
            && let Err(error) = self.spawn_worker_locked(&mut state)
            && state.spawned == 0
        {
            let _ = state.queue.pop_back();
            return Err(error);
        }
        wake.notify_one();
        Ok(evicted)
    }

    fn submit(&self, job: Job) -> Result<(), RequestError> {
        self.enqueue(job, false).map(|_| ())
    }

    fn force_submit(&self, job: Job) -> Result<bool, RequestError> {
        self.enqueue(job, true)
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        let (lock, wake) = &*self.state;
        lock.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
        wake.notify_all();
    }
}

pub struct NativeExecutor {
    foreground: WorkerPool,
    local: WorkerPool,
    playback: WorkerPool,
    background: WorkerPool,
    writes: WorkerPool,
    watch: WorkerPool,
    #[cfg(any(test, feature = "test-fixtures"))]
    _workers: Arc<WorkerJoiner>,
}

impl NativeExecutor {
    pub fn new(app: &Application) -> Result<Self, RequestError> {
        #[cfg(any(test, feature = "test-fixtures"))]
        let joiner = Arc::new(WorkerJoiner::default());
        Ok(Self {
            foreground: WorkerPool::new(
                app,
                "giligili-browse",
                FOREGROUND_WORKERS,
                FOREGROUND_QUEUE_CAPACITY,
                #[cfg(any(test, feature = "test-fixtures"))]
                joiner.clone(),
            ),
            playback: WorkerPool::new(
                app,
                "giligili-playback",
                1,
                PLAYBACK_QUEUE_CAPACITY,
                #[cfg(any(test, feature = "test-fixtures"))]
                joiner.clone(),
            ),
            background: WorkerPool::new(
                app,
                "giligili-prefetch",
                2,
                16,
                #[cfg(any(test, feature = "test-fixtures"))]
                joiner.clone(),
            ),
            writes: WorkerPool::new(
                app,
                "giligili-save",
                1,
                32,
                #[cfg(any(test, feature = "test-fixtures"))]
                joiner.clone(),
            ),
            local: WorkerPool::new(
                app,
                "giligili-local",
                LOCAL_WORKERS,
                LOCAL_QUEUE_CAPACITY,
                #[cfg(any(test, feature = "test-fixtures"))]
                joiner.clone(),
            ),
            watch: WorkerPool::new(
                app,
                "giligili-watch",
                1,
                12,
                #[cfg(any(test, feature = "test-fixtures"))]
                joiner.clone(),
            ),
            #[cfg(any(test, feature = "test-fixtures"))]
            _workers: joiner,
        })
    }

    fn queue(&self, queue: Queue) -> &WorkerPool {
        match queue {
            Queue::Interactive => &self.foreground,
            Queue::Playback => &self.playback,
            Queue::Background => &self.background,
            Queue::Local => &self.local,
            Queue::Write => &self.writes,
            Queue::Watch => &self.watch,
        }
    }
}

impl Executor for NativeExecutor {
    fn submit(&self, queue: Queue, job: Job) -> Result<(), RequestError> {
        self.queue(queue).submit(job)
    }

    fn force_submit(&self, queue: Queue, job: Job) -> Result<bool, RequestError> {
        self.queue(queue).force_submit(job)
    }
}

pub struct NativeLocalStore;

fn map_asset(asset: Asset) -> storage::settings::assets::Asset {
    match asset {
        Asset::Font => storage::settings::assets::Asset::Font,
        Asset::Wallpaper => storage::settings::assets::Asset::Wallpaper,
    }
}

fn map_slot(slot: Slot) -> storage::settings::assets::Slot {
    match slot {
        Slot::First => storage::settings::assets::Slot::First,
        Slot::Second => storage::settings::assets::Slot::Second,
    }
}

#[cfg(any(
    target_os = "android",
    target_os = "ios",
    target_os = "tvos",
    feature = "test-fixtures"
))]
impl backup::ServerStore for NativeLocalStore {
    fn load(&self) -> Result<app_core::backup::WebDavPrefs, RequestError> {
        storage::settings::webdav::load().map_err(|_| {
            RequestError::Retryable("无法读取本机 WebDAV 配置，请重新进入页面或重新填写。".into())
        })
    }

    fn save(&self, prefs: &app_core::backup::WebDavPrefs) -> Result<(), RequestError> {
        storage::settings::webdav::save(prefs)
            .map_err(|_| RequestError::Retryable("无法更新本机 WebDAV 配置，请重试。".into()))
    }
}

impl LocalStore for NativeLocalStore {
    #[cfg(any(
        target_os = "android",
        target_os = "ios",
        target_os = "tvos",
        feature = "test-fixtures"
    ))]
    fn webdav(&self) -> Option<&dyn backup::ServerStore> {
        Some(self)
    }

    fn load_settings(&self) -> Result<Value, RequestError> {
        storage::settings::load::<Value>().map_err(|_| file_error())
    }

    fn save_settings(&self, value: &Value) -> Result<(), RequestError> {
        storage::settings::save(value).map_err(|_| file_error())
    }

    fn read_asset(&self, asset: Asset, slot: Slot) -> Result<Vec<u8>, RequestError> {
        map_asset(asset)
            .read(map_slot(slot))
            .map_err(|_| RequestError::Unavailable("无法读写本机外观文件，请重试。".into()))
    }

    fn save_asset(&self, asset: Asset, slot: Slot, bytes: &[u8]) -> Result<(), RequestError> {
        map_asset(asset)
            .save(map_slot(slot), bytes)
            .map_err(|_| RequestError::Unavailable("无法读写本机外观文件，请重试。".into()))
    }

    fn remove_asset(&self, asset: Asset, slot: Slot) -> Result<(), RequestError> {
        map_asset(asset)
            .remove(map_slot(slot))
            .map_err(|_| RequestError::Unavailable("无法读写本机外观文件，请重试。".into()))
    }
}

pub fn load_preferences() -> Result<Preferences, RequestError> {
    Preferences::load_with(&NativeLocalStore, &storage::Repositories)
}

pub fn set_roots(files: PathBuf, cache: PathBuf) -> std::io::Result<()> {
    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos")))]
    if cfg!(feature = "terminal-defaults") {
        return storage::set_terminal_roots(files, cache);
    }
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
    nsh_client::reset_transient_state_for_test();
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

#[derive(Deserialize)]
struct NativeLaunch {
    files: PathBuf,
    cache: PathBuf,
}

fn describe_open_error(error: &RequestError) -> String {
    match error {
        RequestError::Network(reason) => reason.explanation().to_string(),
        RequestError::SignIn(_) => "此内容需要登录后查看".into(),
        RequestError::PermissionDenied => "没有权限查看此内容".into(),
        RequestError::PlaybackRestricted(reason) => reason.explanation().to_owned(),
        RequestError::Unavailable(_) => "暂时无法查看此内容".into(),
        RequestError::InvalidResponse(_) => "暂时无法读取内容，请稍后重试".into(),
        RequestError::Cooldown { .. } | RequestError::RiskControl => error.to_string(),
        RequestError::Retryable(_) => "请求暂时失败，请稍后重试".into(),
    }
}

pub async fn open_from_launch(
    params: Value,
    offline: bool,
    offline_replay: bool,
) -> Result<Client, String> {
    let launch: NativeLaunch =
        serde_json::from_value(params).map_err(|_| "无法获取应用目录".to_owned())?;
    open_with_replay(launch.files, launch.cache, offline, offline_replay)
        .await
        .map_err(|error| describe_open_error(&error))
}

pub async fn open(files: PathBuf, cache: PathBuf, offline: bool) -> Result<Client, RequestError> {
    open_with_replay(files, cache, offline, false).await
}

pub async fn open_with_replay(
    files: PathBuf,
    cache: PathBuf,
    offline: bool,
    offline_replay: bool,
) -> Result<Client, RequestError> {
    let (tx, rx) = oneshot::channel();
    thread::Builder::new()
        .name("giligili-open".to_owned())
        .spawn(move || {
            let _ = tx.send(connect(files, cache, offline, offline_replay));
        })
        .map_err(|_| failure())?;
    rx.await.map_err(|_| failure())?
}

fn connect(
    files: PathBuf,
    cache: PathBuf,
    offline: bool,
    offline_replay: bool,
) -> Result<Client, RequestError> {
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
    let preferences = load_preferences().unwrap_or_else(|_| {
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
            adapter::connect(
                &prefs,
                cache,
                adapter::MediaBudget::Compact,
                env!("CARGO_PKG_VERSION"),
            ),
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
            adapter::connect(
                &prefs,
                cache,
                adapter::MediaBudget::Compact,
                env!("CARGO_PKG_VERSION"),
            ),
            storage::Repositories,
            MobileWebDav,
            LocalFiles,
        )
        .with_snapshots(PageSnapshots::open_or_memory())
    };
    let executor: Arc<dyn Executor> = Arc::new(NativeExecutor::new(&app)?);
    let has_existing_queue = offline && storage::offline::Queue::has_entries();
    let downloads = offline.then(|| {
        Arc::new(DownloadsHandle::new(
            app.clone(),
            preferences.wifi_only_download,
            has_existing_queue,
        )) as Arc<dyn OfflineService>
    });
    let client = Client::new(Runtime {
        app,
        preferences,
        executor,
        store: Arc::new(NativeLocalStore),
        downloads,
        exporter: Some(Arc::new(export::NativeMediaExporter)),
        diagnostics: Arc::new(maintenance::NativeDiagnostics),
        updater: Some(Arc::new(updates::NativeUpdateInstaller)),
    });
    *process = Some(client.clone());
    Ok(client)
}

#[cfg(test)]
mod tests {
    mod appearance;
    mod diagnostics_reset;
    mod episode_history;
    mod local_cards;
    mod local_history;
    mod preview;
    mod validation;

    use super::*;

    pub(super) fn client() -> (IsolatedProcessGuard, Client) {
        let guard = IsolatedProcessGuard::new().unwrap();
        let client =
            futures_executor::block_on(open_with_replay(guard.files(), guard.cache(), false, true))
                .unwrap();
        (guard, client)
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

        fn hold_workers(pool: &WorkerPool, count: usize) -> async_channel::Sender<()> {
            let (release, wait) = async_channel::bounded(1);
            let (started, ready) = mpsc::channel();
            for _ in 0..count {
                let started = started.clone();
                let wait = wait.clone();
                pool.submit(Box::new(move |_| {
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

        let (_dir, base_client) = client();
        let exec = Arc::new(NativeExecutor::new(base_client.app()).unwrap());
        let client = base_client.with_executor(exec.clone());

        let mut cx = Context::from_waker(Waker::noop());
        let _background = hold_workers(&exec.background, 2);
        {
            let mut update = pin!(client.check_update(
                "0.1.0".into(),
                UpdatePlatform::Android,
                UpdateChannel::Stable,
                Some(PackageKind::AndroidArm64Apk),
            ));
            assert!(update.as_mut().poll(&mut cx).is_pending());
            let state = exec.background.state.0.lock().unwrap();
            assert_eq!(state.queue.len(), 1);
            assert_eq!(exec.foreground.state.0.lock().unwrap().spawned, 0);
        }
        drop(_background);

        let _foreground = hold_workers(&exec.foreground, FOREGROUND_WORKERS);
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

        let release = hold_workers(&exec.local, LOCAL_WORKERS);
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

        let (dir, client) = client();
        let app = client.app().clone();
        let handle = DownloadsHandle::new(app.clone(), false, true);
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

        let opened = downloads::open_in(app, dir.path().to_path_buf())?;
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
    fn lazy_downloads_skip_startup_when_empty_and_open_on_demand() {
        let dir = IsolatedProcessGuard::new().unwrap();
        let client =
            futures_executor::block_on(open_with_replay(dir.files(), dir.cache(), true, true))
                .unwrap();
        let db = dir.files().join("giligili/data/offline.sqlite3");
        assert!(!db.exists());
        assert!(!storage::offline::Queue::has_entries());
        client.set_background_downloads(true);
        client.set_visible(true);
        client.start_downloads();
        assert!(!db.exists());
        let queue = client.downloads().unwrap();
        assert!(db.is_file());
        assert!(queue.snapshot("").unwrap().rows.is_empty());
        drop(queue);

        let app = client.app().clone();
        drop(client);
        drop(PROCESS.lock().unwrap().take());
        {
            let lazy = DownloadsHandle::new(app.clone(), false, false);
            lazy.start();
            assert!(matches!(
                &*lazy.slot.state.lock().unwrap(),
                DownloadsState::Opening(pending) if !pending.started
            ));
            assert!(lazy.get().is_some());
        }
        {
            let eager = DownloadsHandle::new(app, false, true);
            eager.start();
            assert!(!matches!(
                &*eager.slot.state.lock().unwrap(),
                DownloadsState::Opening(pending) if !pending.started
            ));
            assert!(eager.get().is_some());
        }
    }

    #[test]
    fn worker_pool_scales_for_concurrent_bursts_and_retires_idle_workers() {
        use std::sync::mpsc;

        const TIMEOUT: Duration = Duration::from_secs(2);
        let (_dir, client) = client();
        let joiner = Arc::new(WorkerJoiner::default());
        let pool = WorkerPool::with_timeout(
            client.app(),
            "giligili-test-burst",
            2,
            8,
            Duration::from_millis(120),
            joiner,
        );
        assert_eq!(pool.state.0.lock().unwrap().spawned, 0);

        let (done_tx, done_rx) = mpsc::channel();
        pool.submit(Box::new(move |_| {
            let _ = done_tx.send(1);
        }))
        .unwrap();
        assert_eq!(done_rx.recv_timeout(TIMEOUT).unwrap(), 1);
        let deadline = std::time::Instant::now() + TIMEOUT;
        while pool.state.0.lock().unwrap().idle != 1 && std::time::Instant::now() < deadline {
            thread::yield_now();
        }
        assert_eq!(pool.state.0.lock().unwrap().idle, 1);

        let (started_tx, started_rx) = mpsc::channel();
        let (release, wait) = async_channel::bounded::<()>(1);
        for _ in 0..2 {
            let started = started_tx.clone();
            let wait = wait.clone();
            pool.submit(Box::new(move |_| {
                let _ = started.send(());
                let _ = wait.recv_blocking();
            }))
            .unwrap();
        }
        started_rx.recv_timeout(TIMEOUT).unwrap();
        started_rx.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(pool.state.0.lock().unwrap().spawned, 2);
        drop(release);

        let deadline = std::time::Instant::now() + TIMEOUT;
        while pool.state.0.lock().unwrap().spawned != 0 && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(pool.state.0.lock().unwrap().spawned, 0);

        let (done_tx, done_rx) = mpsc::channel();
        pool.submit(Box::new(move |_| {
            let _ = done_tx.send(2);
        }))
        .unwrap();
        assert_eq!(done_rx.recv_timeout(TIMEOUT).unwrap(), 2);
    }

    #[test]
    fn worker_pool_enforces_capacity_and_evicts_oldest_on_force_submit() {
        use std::sync::mpsc;

        const TIMEOUT: Duration = Duration::from_secs(2);
        let (_dir, client) = client();
        let joiner = Arc::new(WorkerJoiner::default());
        let pool = WorkerPool::new(client.app(), "giligili-test-cap", 1, 2, joiner);
        let (started_tx, started_rx) = mpsc::channel();
        let (release, wait) = async_channel::bounded::<()>(1);
        pool.submit(Box::new(move |_| {
            let _ = started_tx.send(());
            let _ = wait.recv_blocking();
        }))
        .unwrap();
        started_rx.recv_timeout(TIMEOUT).unwrap();

        let order = Arc::new(Mutex::new(Vec::new()));
        for id in [1, 2] {
            let order = order.clone();
            pool.submit(Box::new(move |_| {
                order.lock().unwrap().push(id);
            }))
            .unwrap();
        }
        assert!(pool.submit(Box::new(|_| {})).is_err());

        let order_3 = order.clone();
        let (done_tx, done_rx) = mpsc::channel();
        assert!(
            pool.force_submit(Box::new(move |_| {
                order_3.lock().unwrap().push(3);
                let _ = done_tx.send(());
            }))
            .unwrap()
        );
        drop(release);
        done_rx.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(*order.lock().unwrap(), vec![2, 3]);
    }
}
