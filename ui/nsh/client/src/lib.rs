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
pub mod island;
pub mod library;
pub mod live;
pub mod live_chat;
pub mod maintenance;
pub mod media_artwork;
pub mod messages;
pub mod mine;
pub mod overlay;
pub mod playback;
pub mod playlist;
pub mod preferences;
pub mod replies;
pub mod rich;
pub mod runtime;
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
pub use runtime::{
    Diagnostics, Executor, InlineExecutor, Job, LocalStore, MediaExporter, MemoryLocalStore,
    NoopDiagnostics, OfflineService, Queue, Runtime,
};
pub use updates::UpdateInstaller;

use std::sync::{Arc, Mutex};

use app_core::{
    Application, RequestError,
    network::{Priority, ReadScope},
};
use futures_channel::oneshot;
use preferences::Preferences;

#[derive(Clone)]
pub struct Client {
    app: Application,
    preferences: Arc<Mutex<Preferences>>,
    executor: Arc<dyn Executor>,
    store: Arc<dyn LocalStore>,
    watch: watch::Sync,
    sponsor: sponsor::Service,
    user_agent: &'static str,
    downloads: Option<Arc<dyn OfflineService>>,
    exporter: Option<Arc<dyn MediaExporter>>,
    diagnostics: Arc<dyn Diagnostics>,
    updater: Option<Arc<dyn UpdateInstaller>>,
    network: Arc<Mutex<NetworkState>>,
}

pub(crate) fn failure() -> RequestError {
    RequestError::Retryable("任务暂时无法执行，请重试。".to_owned())
}

#[cfg(any(test, feature = "test-fixtures"))]
pub fn reset_transient_state_for_test() {
    history::set_remember(true);
    live::set_auto_wear_enabled(false);
    snapshots::invalidate();
    catalog::feed::clear_feedback_for_test();
}

#[cfg(test)]
pub(crate) fn lock_transient_state_for_test() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    reset_transient_state_for_test();
    guard
}

impl Client {
    pub fn new(runtime: Runtime) -> Self {
        let preferences = runtime.preferences.normalized();
        preferences.apply_history(&runtime.app);
        let watch = watch::Sync::new(&preferences, runtime.executor.clone());
        let sponsor = sponsor::Service::new(&preferences.sponsor);
        let user_agent = runtime.app.catalog().user_agent();
        Self {
            app: runtime.app,
            preferences: Arc::new(Mutex::new(preferences)),
            executor: runtime.executor,
            store: runtime.store,
            watch,
            sponsor,
            user_agent,
            downloads: runtime.downloads,
            exporter: runtime.exporter,
            diagnostics: runtime.diagnostics,
            updater: runtime.updater,
            network: Arc::new(Mutex::new(NetworkState::default())),
        }
    }

    pub fn in_memory(app: Application, preferences: Preferences) -> Self {
        Self::new(Runtime::in_memory(app, preferences))
    }

    pub fn app(&self) -> &Application {
        &self.app
    }

    pub fn diagnostics(&self) -> &dyn Diagnostics {
        self.diagnostics.as_ref()
    }

    #[cfg(any(test, feature = "test-fixtures"))]
    pub fn with_executor(&self, executor: Arc<dyn Executor>) -> Self {
        let mut next = self.clone();
        next.watch = watch::Sync::new(&self.preferences(), executor.clone());
        next.executor = executor;
        next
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
        let store = self.store.clone();
        self.write(move |_| {
            apply_layout_patch(&state, update, |prefs| prefs.save_to(store.as_ref()))
        })
        .await
    }

    pub async fn set_audio_delay_ms(&self, ms: i32) -> Result<Preferences, RequestError> {
        let state = self.preferences.clone();
        let store = self.store.clone();
        self.write(move |_| {
            apply_audio_delay_patch(&state, ms, |prefs| prefs.save_to(store.as_ref()))
        })
        .await
    }

    pub async fn set_volume_level(&self, level: u16) -> Result<Preferences, RequestError> {
        let state = self.preferences.clone();
        let store = self.store.clone();
        self.write(move |_| {
            apply_volume_level_patch(&state, level, |prefs| prefs.save_to(store.as_ref()))
        })
        .await
    }

    pub fn save_volume_level(&self, level: u16) -> Result<(), RequestError> {
        let state = self.preferences.clone();
        let store = self.store.clone();
        self.save(move |_| {
            apply_volume_level_patch(&state, level, |prefs| prefs.save_to(store.as_ref()))
                .map(|_| ())
        })
    }

    pub(crate) async fn save_preferences(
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
        let store = self.store.clone();
        self.write(move |app| {
            if value.search != expected.search
                || *preferences.lock().unwrap_or_else(|e| e.into_inner()) != expected
            {
                return Err(RequestError::Unavailable(
                    "本机设置已变化，请重新选择。".into(),
                ));
            }
            value
                .visuals
                .save(expected.visuals, import, store.as_ref(), || {
                    value.save_to(store.as_ref())
                })?;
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
        let store = self.store.clone();
        self.write(move |_| {
            let mut current = state.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if current.danmaku.rules() != expected.rules() {
                return Ok(Err("本机规则已变化，请重新选择"));
            }
            if let Err(error) = current.danmaku.edit_rule(index, next) {
                return Ok(Err(error));
            }
            current.save_to(store.as_ref())?;
            *state.lock().unwrap_or_else(|e| e.into_inner()) = current.clone();
            Ok(Ok(current))
        })
        .await
        .map_err(|_| "未能保存本机规则，请重试")?
    }

    pub async fn write<T: Send + 'static>(
        &self,
        write: impl FnOnce(&Application) -> Result<T, RequestError> + Send + 'static,
    ) -> Result<T, RequestError> {
        let (tx, rx) = oneshot::channel();
        self.executor.submit(
            Queue::Write,
            Box::new(move |app| {
                let _ = tx.send(write(app));
            }),
        )?;
        rx.await.map_err(|_| failure())?
    }

    pub fn start_downloads(&self) {
        if let Some(downloads) = &self.downloads {
            downloads.start();
        }
    }

    pub fn downloads(&self) -> Option<downloads::Downloads> {
        self.downloads.as_deref().and_then(OfflineService::get)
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

    pub fn set_background_download_observer(&self, observer: downloads::BackgroundObserver) {
        if let Some(downloads) = &self.downloads {
            downloads.set_background_observer(observer);
        }
    }

    pub fn background_download_stream(&self) -> island::Downloads {
        let (observer, stream) = island::Downloads::channel();
        self.set_background_download_observer(Arc::new(observer));
        stream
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

    pub fn has_media_exporter(&self) -> bool {
        self.exporter.is_some()
    }

    pub async fn save_original_image(
        &self,
        url: impl Into<String>,
    ) -> Result<rich::SavedMedia, RequestError> {
        let Some(exporter) = self.exporter.clone() else {
            return Err(RequestError::Unavailable(
                "当前平台不支持保存媒体文件。".to_owned(),
            ));
        };
        let url = url.into();
        self.read(Priority::Background, move |app| {
            exporter.save_original_image(app, &url)
        })
        .await
    }

    pub async fn save_live_photo(
        &self,
        motion_url: impl Into<String>,
    ) -> Result<rich::SavedMedia, RequestError> {
        let Some(exporter) = self.exporter.clone() else {
            return Err(RequestError::Unavailable(
                "当前平台不支持保存媒体文件。".to_owned(),
            ));
        };
        let motion_url = motion_url.into();
        self.read(Priority::Background, move |app| {
            exporter.save_live_photo(app, &motion_url)
        })
        .await
    }

    pub async fn export_dynamic_long_image(
        &self,
        post: impl Into<Arc<app_core::dynamics::Post>>,
    ) -> Result<article::SavedImage, RequestError> {
        let Some(exporter) = self.exporter.clone() else {
            return Err(RequestError::Unavailable(
                "当前平台不支持保存动态长图。".to_owned(),
            ));
        };
        let post = post.into();
        self.read(Priority::Background, move |app| {
            exporter.export_dynamic_long_image(app, &post)
        })
        .await
    }

    pub async fn check_update(
        &self,
        current_version: String,
        platform: app_core::updates::UpdatePlatform,
        channel: app_core::updates::UpdateChannel,
        package: Option<app_core::updates::PackageKind>,
    ) -> Result<app_core::updates::Check, String> {
        self.read(Priority::Background, move |app| {
            let store = app.snapshots();
            let revision = store.revision();
            let result = app_core::updates::check_update(
                app.updates(),
                &current_version,
                platform,
                channel,
                package,
            );
            app_core::snapshots::update_check().write_at(
                store,
                revision,
                &(current_version, platform, channel),
            );
            result.map_err(RequestError::Retryable)
        })
        .await
        .map_err(|error| error.to_string())
    }

    pub fn download_update(
        &self,
        package: app_core::updates::Package,
    ) -> Result<updates::DownloadTransfer, String> {
        let Some(updater) = &self.updater else {
            return Err("当前平台不支持应用内更新下载。".to_owned());
        };
        updater.start_download(self.app.clone(), package)
    }

    pub async fn read<T: Send + 'static>(
        &self,
        priority: Priority,
        load: impl FnOnce(&Application) -> Result<T, RequestError> + Send + 'static,
    ) -> Result<T, RequestError> {
        let queue = match priority {
            Priority::Playback => Queue::Playback,
            Priority::Interactive => Queue::Interactive,
            Priority::Cover | Priority::Background => Queue::Background,
        };
        self.dispatch(queue, priority, load).await
    }

    pub async fn read_local<T: Send + 'static>(
        &self,
        load: impl FnOnce(&Application) -> Result<T, RequestError> + Send + 'static,
    ) -> Result<T, RequestError> {
        self.dispatch(Queue::Local, Priority::Interactive, load)
            .await
    }

    async fn dispatch<T: Send + 'static>(
        &self,
        queue: Queue,
        priority: Priority,
        load: impl FnOnce(&Application) -> Result<T, RequestError> + Send + 'static,
    ) -> Result<T, RequestError> {
        let scope = ReadScope::default();
        let context = scope.context(priority);
        let (tx, rx) = oneshot::channel();
        self.executor.submit(
            queue,
            Box::new(move |app| {
                if !context.cancelled() {
                    let result = context.run(|| load(app));
                    let _ = tx.send(result);
                }
            }),
        )?;
        let result = rx.await.map_err(|_| failure())?;
        drop(scope);
        result
    }

    pub async fn clear_all_data(&self) -> Result<(), RequestError> {
        let preferences = self.preferences.clone();
        let watch = self.watch.clone();
        let sponsor = self.sponsor.clone();
        let downloads = self.downloads.clone();
        let diagnostics = self.diagnostics.clone();
        self.write(move |app| {
            if let Some(queue) = downloads.as_deref().and_then(OfflineService::get) {
                let _ = queue.set_paused(true);
                if let Ok(snapshot) = queue.snapshot("") {
                    for row in snapshot.rows.into_iter().chain(snapshot.hidden_complete) {
                        let _ = queue.remove(&row.key);
                    }
                }
            }
            maintenance::clear_account_and_cache_data(app);
            let _ = diagnostics.clear_error_log();
            diagnostics.schedule_reset()?;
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
        let diagnostics = self.diagnostics.clone();
        self.executor.submit(
            Queue::Write,
            Box::new(move |app| {
                if let Err(e) = write(app) {
                    diagnostics.warn(
                        "mobile_client::save",
                        &format!("save failed ({})", e.diagnostic()),
                    );
                }
            }),
        )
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
