#[cfg(any(not(target_arch = "wasm32"), test))]
use std::thread;
use std::{
    cell::Cell,
    collections::HashMap,
    future::Future,
    sync::{Arc, Condvar, Mutex, mpsc},
    time::Duration,
};

use crate::time::FrameInstant as Instant;

use app_core::{
    Application,
    accounts::Identity,
    backup::LocalData,
    history::{History as HistoryRepository, ResumePoint},
    links::Bvid,
};
use gpui_kit::{App, Global};
use media_core::{playback::Phase, playlist::EndBehavior};
use media_output::Backend;

use crate::{incognito::Incognito, preferences::Settings};

pub struct Services {
    application: Application,
    local_data: Arc<dyn LocalData<Settings>>,
    playback_backend: Arc<dyn Backend>,
}

impl Global for Services {}

impl Services {
    pub fn install(
        application: Application,
        local_data: Arc<dyn LocalData<Settings>>,
        playback_backend: Arc<dyn Backend>,
        cx: &mut App,
    ) {
        cx.set_global(Self { application, local_data, playback_backend });
        CachePolicy::install(cx);
        cx.observe_global::<ReclaimCaches>(|cx| {
            let api = cx.global::<Self>().application.clone();
            cx.background_executor()
                .spawn(async move { api.catalog().release_disk_backed_cache() })
                .detach();
        })
        .detach();
    }
}

pub struct ReclaimCaches;

impl Global for ReclaimCaches {}

pub struct CachePolicy {
    pressure: bool,
    deadline: Cell<Option<Instant>>,
    _monitor: gpui_kit::Task<()>,
}

impl Global for CachePolicy {}

impl CachePolicy {
    const IDLE_DELAY: Duration = Duration::from_secs(120);

    fn install(cx: &mut App) {
        #[cfg(not(target_arch = "wasm32"))]
        let monitor = cx.spawn(async move |cx| {
            use platform::memory_pressure::{Monitor, Pressure};

            let monitor = Monitor::start();
            while let Ok(pressure) = monitor.recv().await {
                cx.update(|cx| Self::set_pressure(pressure == Pressure::Elevated, cx));
            }
            cx.update(|cx| Self::set_pressure(false, cx));
        });
        #[cfg(target_arch = "wasm32")]
        let monitor = gpui_kit::Task::ready(());
        cx.set_global(Self {
            pressure: false,
            deadline: Cell::default(),
            _monitor: monitor,
        });
        Self::record_activity(cx);
    }

    #[cfg(any(not(target_arch = "wasm32"), test))]
    fn set_pressure(pressure: bool, cx: &mut App) {
        let state = cx.global_mut::<Self>();
        if !std::mem::replace(&mut state.pressure, pressure) && pressure {
            cx.set_global(ReclaimCaches);
        }
    }

    pub fn constrained(cx: &App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|state| state.pressure || state.deadline.get().is_none())
    }

    pub(crate) fn record_playback(phase: &Phase, cx: &App) {
        if matches!(phase, Phase::Playing) {
            Self::record_activity(cx);
        }
    }

    pub fn record_activity(cx: &App) {
        let Some(state) = cx.try_global::<Self>() else {
            return;
        };
        let deadline = cx.background_executor().now() + Self::IDLE_DELAY;
        if state.deadline.replace(Some(deadline)).is_some() {
            return;
        }
        cx.spawn(async move |cx| {
            let mut due = deadline;
            loop {
                let executor = cx.background_executor();
                executor.timer(due.saturating_duration_since(executor.now())).await;
                let Some(next) = cx.update(|cx| {
                    let deadline = cx.global::<Self>().deadline.get()?;
                    if deadline > cx.background_executor().now() {
                        return Some(deadline);
                    }
                    cx.global::<Self>().deadline.set(None);
                    cx.set_global(ReclaimCaches);
                    None
                }) else {
                    break;
                };
                due = next;
            }
        })
        .detach();
    }
}

pub fn application(cx: &App) -> Application {
    cx.global::<Services>().application.clone()
}

pub fn local_data(cx: &App) -> Arc<dyn LocalData<Settings>> {
    cx.global::<Services>().local_data.clone()
}

pub fn playback_backend(cx: &App) -> Arc<dyn Backend> {
    cx.global::<Services>().playback_backend.clone()
}

type HistoryOpener = dyn Fn() -> Result<Box<dyn HistoryRepository>, String> + Send;
type HistoryWrite = Box<dyn FnOnce(&HistoryOpener, &mut Option<Box<dyn HistoryRepository>>) + Send>;

struct PendingGuard(Arc<(Mutex<usize>, Condvar)>);

impl Drop for PendingGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.0;
        let mut count = lock.lock().unwrap_or_else(|error| error.into_inner());
        *count = count.saturating_sub(1);
        if *count == 0 {
            cvar.notify_all();
        }
    }
}

struct HistoryQueue {
    sender: mpsc::Sender<HistoryWrite>,
    pending: Arc<(Mutex<usize>, Condvar)>,
}

impl HistoryQueue {
    fn start(application: Application) -> Option<Self> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = application;
            None
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self::start_with(move || application.history())
        }
    }

    #[cfg(any(not(target_arch = "wasm32"), test))]
    fn start_with(
        open: impl Fn() -> Result<Box<dyn HistoryRepository>, String> + Send + 'static,
    ) -> Option<Self> {
        let (sender, receiver) = mpsc::channel::<HistoryWrite>();
        let pending = Arc::new((Mutex::new(0usize), Condvar::new()));
        thread::Builder::new()
            .name("giligili-history-writer".to_owned())
            .spawn(move || {
                let mut store: Option<Box<dyn HistoryRepository>> = None;
                while let Ok(job) = receiver.recv() {
                    job(&open, &mut store);
                }
            })
            .ok()?;
        Some(Self { sender, pending })
    }

    fn enqueue<T: Send + 'static>(
        &self,
        op: impl FnOnce(&dyn HistoryRepository) -> Result<T, String> + Send + 'static,
    ) -> Result<async_channel::Receiver<Result<T, String>>, ()> {
        let (reply_tx, reply_rx) = async_channel::bounded(1);
        {
            let mut count = self.pending.0.lock().unwrap_or_else(|error| error.into_inner());
            *count += 1;
        }
        let guard = PendingGuard(Arc::clone(&self.pending));
        let job: HistoryWrite = Box::new(move |open, store| {
            let outcome = (|| {
                if store.is_none() {
                    *store = Some(open()?);
                }
                let Some(repo) = store.as_deref() else {
                    return Err("无法打开本地历史".to_owned());
                };
                match op(repo) {
                    Ok(value) => Ok(value),
                    Err(error) => {
                        *store = None;
                        Err(error)
                    }
                }
            })();
            drop(guard);
            let _ = reply_tx.try_send(outcome);
        });
        self.sender.send(job).map_err(|_| ())?;
        Ok(reply_rx)
    }

    fn barrier(&self) -> Option<async_channel::Receiver<()>> {
        if *self.pending.0.lock().unwrap_or_else(|error| error.into_inner()) == 0 {
            return None;
        }
        let (tx, rx) = async_channel::bounded(1);
        self.sender
            .send(Box::new(move |_, _| {
                let _ = tx.try_send(());
            }))
            .ok()?;
        Some(rx)
    }

    fn wait_idle(&self) {
        let (lock, cvar) = &*self.pending;
        let mut count = lock.lock().unwrap_or_else(|error| error.into_inner());
        while *count > 0 {
            count = cvar.wait(count).unwrap_or_else(|error| error.into_inner());
        }
    }
}

pub struct LocalHistory {
    store: Result<Box<dyn HistoryRepository>, String>,
    writer: Option<HistoryQueue>,
    end_behavior: Cell<Option<EndBehavior>>,
}

impl Global for LocalHistory {}

pub struct WatchedCleared(u64);

impl Global for WatchedCleared {}

impl WatchedCleared {
    pub fn revision(cx: &App) -> u64 {
        cx.try_global::<Self>().map_or(0, |state| state.0)
    }

    pub fn publish(cx: &mut App) {
        cx.set_global(Self(Self::revision(cx).wrapping_add(1)));
    }
}

pub struct CurrentSettings(pub Settings);

impl Global for CurrentSettings {}

impl CurrentSettings {
    pub fn publish(next: Settings, cx: &mut App) {
        let watch_sync_changed = next.watch_sync_enabled() != cx.global::<Self>().0.watch_sync_enabled();
        cx.global_mut::<Self>().0 = next;
        if watch_sync_changed {
            crate::watch_sync::reconcile(cx);
        }
    }
}

pub struct DataWork;

impl Global for DataWork {}

impl DataWork {
    pub fn busy(cx: &App) -> bool {
        cx.has_global::<Self>()
    }
}

impl LocalHistory {
    pub fn open(application: &Application, local: &dyn LocalData<Settings>) -> Self {
        let result = application.history();
        if let Err(error) = &result {
            local.record_error("无法打开本地历史", error);
        }
        let writer = result
            .is_ok()
            .then(|| HistoryQueue::start(application.clone()))
            .flatten();
        let history = Self {
            store: result,
            writer,
            end_behavior: Cell::new(None),
        };
        history.refresh_end_behavior();
        history
    }

    pub fn enqueue_write<T: Send + 'static>(
        &self,
        op: impl FnOnce(&dyn HistoryRepository) -> Result<T, String> + Send + 'static,
    ) -> async_channel::Receiver<Result<T, String>> {
        let Some(writer) = &self.writer else {
            let (tx, rx) = async_channel::bounded(1);
            let _ = tx.try_send(self.store().and_then(op));
            return rx;
        };
        match writer.enqueue(op) {
            Ok(rx) => rx,
            Err(()) => {
                let (tx, rx) = async_channel::bounded(1);
                let _ = tx.try_send(Err("无法排入本地历史写入队列".to_owned()));
                rx
            }
        }
    }

    fn pending_barrier(cx: &App) -> Option<async_channel::Receiver<()>> {
        cx.try_global::<Self>()
            .and_then(|history| history.writer.as_ref())
            .and_then(HistoryQueue::barrier)
    }

    pub fn pending_flush(cx: &App) -> impl Future<Output = ()> + Send + 'static {
        let done = Self::pending_barrier(cx);
        async move {
            if let Some(rx) = done {
                let _ = rx.recv().await;
            }
        }
    }

    pub fn pending_wait(cx: &App) -> impl FnOnce() + Send + 'static {
        let done = Self::pending_barrier(cx);
        move || {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(rx) = done {
                let _ = rx.recv_blocking();
            }
            #[cfg(target_arch = "wasm32")]
            let _ = done;
        }
    }

    pub fn refresh_end_behavior(&self) {
        if let Ok(store) = self.store()
            && let Ok(options) = store.player_options()
        {
            self.end_behavior.set(options.end_behavior);
        }
    }

    pub fn advances_playlist(&self) -> bool {
        matches!(
            EndBehavior::resolve(self.end_behavior.get(), true),
            EndBehavior::Advance | EndBehavior::RepeatList | EndBehavior::Related
        )
    }

    pub fn store(&self) -> Result<&dyn HistoryRepository, String> {
        if let Some(writer) = &self.writer {
            writer.wait_idle();
        }
        self.store.as_deref().map_err(String::clone)
    }

    pub fn playback_identity(api: &Application) -> Identity {
        api.watch_sync_uid()
            .ok()
            .flatten()
            .map_or(Identity::Guest, Identity::Saved)
    }

    pub fn recent_playback(cx: &App) -> impl FnOnce(&[Bvid]) -> HashMap<Bvid, (i64, ResumePoint)> + '_ {
        move |bvids| {
            if cx.global::<Incognito>().is_enabled() {
                return HashMap::new();
            }
            let Ok(store) = cx.global::<LocalHistory>().store() else {
                return HashMap::new();
            };
            let identity = Self::playback_identity(&application(cx));
            store.resumes(identity, bvids).unwrap_or_default()
        }
    }

    pub fn update_player_options(
        &self,
        edit: impl FnOnce(&mut media_core::playback::PlayerOptions),
    ) -> Result<media_core::playback::PlayerOptions, String> {
        let store = self.store()?;
        let mut options = store.player_options().map_err(|error| error.to_string())?;
        edit(&mut options);
        options.normalize();
        store.set_player_options(&options).map_err(|error| error.to_string())?;
        self.end_behavior.set(options.end_behavior);
        Ok(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Task, TestAppContext, TestDispatcher};

    #[test]
    fn activity_delays_one_idle_trim_and_does_not_override_system_pressure() {
        let app = TestAppContext::build(TestDispatcher::new(0), None);
        let reclaims = std::rc::Rc::new(Cell::new(0));
        app.update(|cx| {
            let observed = reclaims.clone();
            cx.observe_global::<ReclaimCaches>(move |_| observed.set(observed.get() + 1))
                .detach();
            cx.set_global(CachePolicy {
                pressure: false,
                deadline: Cell::default(),
                _monitor: Task::ready(()),
            });
            CachePolicy::record_activity(cx);
        });
        let advance = |by| {
            app.dispatcher.advance_clock(by);
            app.run_until_parked();
            app.update(|cx| CachePolicy::constrained(cx))
        };
        app.run_until_parked();
        let half = CachePolicy::IDLE_DELAY / 2;
        assert!(!advance(half));
        app.update(|cx| CachePolicy::record_playback(&Phase::Playing, cx));
        assert!(!advance(half));
        assert_eq!(reclaims.get(), 0);
        app.update(|cx| CachePolicy::record_playback(&Phase::Paused, cx));
        assert!(advance(half));
        assert_eq!(reclaims.get(), 1);
        assert!(!app.dispatcher.advance_clock_to_next_timer());
        app.update(|cx| {
            CachePolicy::set_pressure(true, cx);
            CachePolicy::record_playback(&Phase::Playing, cx);
            assert!(CachePolicy::constrained(cx));
        });
        assert_eq!(reclaims.get(), 2);
        app.update(|cx| CachePolicy::set_pressure(true, cx));
        app.update(|cx| CachePolicy::set_pressure(false, cx));
        assert_eq!(reclaims.get(), 2);
        assert!(!advance(half));
        assert!(advance(half));
        assert_eq!(reclaims.get(), 3);
    }

    struct StubHistory {
        log: Arc<Mutex<Vec<u64>>>,
    }

    impl app_core::history::CommentHistory for StubHistory {
        fn record_sent_comment(
            &self,
            _: std::num::NonZeroU64,
            _: &app_core::history::SentComment,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn sent_comment_links(
            &self,
            _: std::num::NonZeroU64,
        ) -> app_core::history::HistoryResult<Vec<String>> {
            Ok(Vec::new())
        }
        fn blocked_authors(
            &self,
        ) -> app_core::history::HistoryResult<Vec<app_core::history::BlockedAuthor>> {
            Ok(Vec::new())
        }
        fn block_author(
            &self,
            _: std::num::NonZeroU64,
            _: &str,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn import_blocked_authors(
            &self,
            _: &std::collections::BTreeSet<std::num::NonZeroU64>,
        ) -> app_core::history::HistoryResult<usize> {
            Ok(0)
        }
        fn unblock_author(&self, _: std::num::NonZeroU64) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn unblock_authors(
            &self,
            _: &std::collections::BTreeSet<std::num::NonZeroU64>,
        ) -> app_core::history::HistoryResult<usize> {
            Ok(0)
        }
    }

    impl app_core::history::PlayerPreferences for StubHistory {
        fn player_options(
            &self,
        ) -> app_core::history::HistoryResult<media_core::playback::PlayerOptions> {
            Ok(Default::default())
        }
        fn set_player_options(
            &self,
            _: &media_core::playback::PlayerOptions,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
    }

    impl app_core::history::PlaybackHistory for StubHistory {
        fn save_review(
            &self,
            _: Identity,
            _: &Bvid,
            _: app_core::history::LocalWatch,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn save_season_entry(
            &self,
            _: &Bvid,
            _: std::num::NonZeroU64,
            _: app_core::history::SeasonEntry,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn season_activity(
            &self,
            _: Identity,
            _: &[std::num::NonZeroU64],
        ) -> app_core::history::HistoryResult<Vec<(app_core::pgc_browse::PgcWatch, std::num::NonZeroU32)>>
        {
            Ok(Vec::new())
        }
        fn save_metadata(
            &self,
            _: &app_core::VideoDetail,
            _: std::num::NonZeroU32,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn guest_history(
            &self,
            _: &str,
            _: Option<std::num::NonZeroU64>,
        ) -> app_core::history::HistoryResult<app_core::list::ListPage> {
            Ok(app_core::list::ListPage { items: Vec::new(), next: None, categories: None })
        }
        fn delete_guest_history(
            &self,
            _: Option<&[app_core::list::HistoryKey]>,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn local_history(
            &self,
            _: Identity,
            _: &str,
            _: Option<std::num::NonZeroU64>,
        ) -> app_core::history::HistoryResult<app_core::list::ListPage> {
            Ok(app_core::list::ListPage { items: Vec::new(), next: None, categories: None })
        }
        fn delete_local_history(
            &self,
            _: Identity,
            _: Option<&[app_core::list::HistoryKey]>,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn playback_settings(
            &self,
        ) -> app_core::history::HistoryResult<app_core::history::PlaybackSettings> {
            Ok(Default::default())
        }
        fn set_playback_settings(
            &self,
            _: app_core::history::PlaybackSettings,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn resume(
            &self,
            _: Identity,
            _: &Bvid,
        ) -> app_core::history::HistoryResult<Option<(i64, ResumePoint)>> {
            Ok(None)
        }
        fn playback_activity(
            &self,
            _: Identity,
            _: &[Bvid],
        ) -> app_core::history::HistoryResult<
            std::collections::HashMap<Bvid, Vec<app_core::history::PlaybackActivity>>,
        > {
            Ok(Default::default())
        }
        fn save_resume(&self, _: &Bvid, point: ResumePoint) -> app_core::history::HistoryResult<()> {
            self.log
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(point.position.as_secs());
            Ok(())
        }
        fn save_guest_completion(
            &self,
            _: &Bvid,
            _: std::num::NonZeroU64,
            _: std::num::NonZeroU32,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn clear_resume(
            &self,
            _: &Bvid,
            _: std::num::NonZeroU64,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn account_resume(
            &self,
            _: std::num::NonZeroU64,
            _: &Bvid,
        ) -> app_core::history::HistoryResult<app_core::history::AccountResume> {
            Ok(Default::default())
        }
        fn save_account_resume(
            &self,
            _: std::num::NonZeroU64,
            _: &Bvid,
            _: app_core::history::LocalWatch,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn save_synced_resume(
            &self,
            _: std::num::NonZeroU64,
            _: &Bvid,
            _: app_core::history::WatchPoint,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
    }

    impl app_core::history::WatchedHistory for StubHistory {
        fn watched_coverage(
            &self,
            _: &app_core::history::WatchedKey,
        ) -> app_core::history::HistoryResult<app_core::history::WatchedCoverage> {
            Ok(app_core::history::WatchedCoverage {
                revision: app_core::history::WatchedRevision(0),
                intervals: Default::default(),
            })
        }
        fn merge_watched_coverage(
            &self,
            _: &app_core::history::WatchedKey,
            _: app_core::history::WatchedRevision,
            _: &app_core::timeline::WatchedIntervals,
        ) -> app_core::history::HistoryResult<app_core::history::WatchedSave> {
            Ok(app_core::history::WatchedSave::Saved)
        }
        fn clear_watched_coverage(&self) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
    }

    impl app_core::history::SearchRecords for StubHistory {
        fn search_history(&self, _: u32) -> app_core::history::HistoryResult<Vec<String>> {
            Ok(Vec::new())
        }
        fn record_search(&self, _: &str) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn remove_search(&self, _: &str) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn clear_search_history(&self) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn search_recording_enabled(&self) -> app_core::history::HistoryResult<bool> {
            Ok(true)
        }
        fn set_search_recording_enabled(&self, _: bool) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn search_hint_visible(
            &self,
            _: app_core::history::SearchHint,
        ) -> app_core::history::HistoryResult<bool> {
            Ok(true)
        }
        fn set_search_hint_visible(
            &self,
            _: app_core::history::SearchHint,
            _: bool,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
        fn search_blocked_users(&self) -> app_core::history::HistoryResult<Vec<std::num::NonZeroU64>> {
            Ok(Vec::new())
        }
        fn set_search_user_blocked(
            &self,
            _: std::num::NonZeroU64,
            _: bool,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
    }

    impl app_core::history::MessageHistory for StubHistory {
        fn deleted_messages(
            &self,
            _: std::num::NonZeroU64,
            _: app_core::messages::ConversationId,
        ) -> app_core::history::HistoryResult<std::collections::HashSet<std::num::NonZeroU64>> {
            Ok(Default::default())
        }
        fn delete_message(
            &self,
            _: std::num::NonZeroU64,
            _: app_core::messages::ConversationId,
            _: std::num::NonZeroU64,
        ) -> app_core::history::HistoryResult<()> {
            Ok(())
        }
    }

    impl HistoryRepository for StubHistory {}

    #[test]
    fn history_queue_preserves_fifo_order_drains_on_store_read_and_flushes()
    -> Result<(), Box<dyn std::error::Error>> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let bg_log = Arc::clone(&log);
        let queue =
            HistoryQueue::start_with(move || Ok(Box::new(StubHistory { log: Arc::clone(&bg_log) })))
                .ok_or("queue start")?;
        let history = LocalHistory {
            store: Ok(Box::new(StubHistory { log: Arc::clone(&log) })),
            writer: Some(queue),
            end_behavior: Cell::new(None),
        };
        let bvid = Bvid::parse("BV1xx411c7mD").ok_or("bvid")?;
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let first = history.enqueue_write(move |repo| {
            let _ = gate_rx.recv();
            repo.save_resume(
                &bvid,
                ResumePoint {
                    cid: std::num::NonZeroU64::MIN,
                    part: std::num::NonZeroU32::MIN,
                    position: Duration::from_secs(1),
                },
            )
            .map_err(|error| error.to_string())
        });
        for sec in 2..=6u64 {
            let bvid = Bvid::parse("BV1xx411c7mD").ok_or("bvid")?;
            let _ = history.enqueue_write(move |repo| {
                repo.save_resume(
                    &bvid,
                    ResumePoint {
                        cid: std::num::NonZeroU64::MIN,
                        part: std::num::NonZeroU32::MIN,
                        position: Duration::from_secs(sec),
                    },
                )
                .map_err(|error| error.to_string())
            });
        }
        assert!(log.lock().unwrap_or_else(|e| e.into_inner()).is_empty());
        gate_tx.send(())?;
        let _ = history.store()?;
        assert_eq!(*log.lock().unwrap_or_else(|e| e.into_inner()), vec![1, 2, 3, 4, 5, 6]);
        assert!(first.recv_blocking().is_ok_and(|res| res.is_ok()));
        assert!(history.writer.as_ref().and_then(HistoryQueue::barrier).is_none());

        let (gate2_tx, gate2_rx) = mpsc::channel::<()>();
        let bvid = Bvid::parse("BV1xx411c7mD").ok_or("bvid")?;
        let _ = history.enqueue_write(move |repo| {
            let _ = gate2_rx.recv();
            repo.save_resume(
                &bvid,
                ResumePoint {
                    cid: std::num::NonZeroU64::MIN,
                    part: std::num::NonZeroU32::MIN,
                    position: Duration::from_secs(7),
                },
            )
            .map_err(|error| error.to_string())
        });
        let barrier = history
            .writer
            .as_ref()
            .and_then(HistoryQueue::barrier)
            .ok_or("barrier")?;
        assert!(barrier.try_recv().is_err());
        gate2_tx.send(())?;
        barrier.recv_blocking()?;
        assert_eq!(*log.lock().unwrap_or_else(|e| e.into_inner()), vec![1, 2, 3, 4, 5, 6, 7]);
        Ok(())
    }
}
