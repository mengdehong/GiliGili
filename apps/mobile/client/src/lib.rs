pub mod account;
pub mod article;
pub mod backup;
pub mod blocks;
pub mod captions;
pub mod catalog;
pub mod comments;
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
pub mod watch;

use preferences::Preferences;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
};

use app_core::{
    Application, RequestError,
    network::{Priority, ReadScope},
};
use async_channel::{Sender, bounded};
use storage::{backup::MobileWebDav, cache::Cache, offline::LocalFiles, snapshots::PageSnapshots};

type Job = Box<dyn FnOnce(&Application) + Send>;

const FOREGROUND_QUEUE_CAPACITY: usize = 32;
const PLAYBACK_QUEUE_CAPACITY: usize = 16;

#[derive(Clone)]
pub struct Client {
    preferences: Arc<Mutex<Preferences>>,
    foreground: Sender<Job>,
    playback: Sender<Job>,
    background: Sender<Job>,
    writes: Sender<Job>,
    watch: watch::Sync,
    sponsor: sponsor::Service,
    user_agent: &'static str,
    downloads: Option<downloads::Downloads>,
    visibility: Option<Sender<bool>>,
}

fn failure() -> RequestError {
    RequestError::Retryable("任务暂时无法执行，请重试。".to_owned())
}

fn workers(
    app: &Application,
    name: &str,
    count: usize,
    capacity: usize,
) -> Result<Sender<Job>, RequestError> {
    let (tx, rx) = bounded::<Job>(capacity);
    for _ in 0..count {
        let rx = rx.clone();
        let app = app.clone();
        thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                while let Ok(job) = rx.recv_blocking() {
                    job(&app);
                }
            })
            .map_err(|_| failure())?;
    }
    Ok(tx)
}

pub fn set_roots(files: PathBuf, cache: PathBuf) -> std::io::Result<()> {
    storage::set_roots(files.join("giligili"), cache.join("giligili"))
}

impl Client {
    pub async fn open(files: PathBuf, cache: PathBuf, offline: bool) -> Result<Self, RequestError> {
        let (tx, rx) = bounded(1);
        thread::Builder::new()
            .name("giligili-open".to_owned())
            .spawn(move || {
                let _ = tx.try_send(Self::connect(files, cache, offline));
            })
            .map_err(|_| failure())?;
        rx.recv().await.map_err(|_| failure())?
    }

    fn connect(files: PathBuf, cache: PathBuf, offline: bool) -> Result<Self, RequestError> {
        set_roots(files, cache)
            .map_err(|_| RequestError::Unavailable("无法打开应用私有目录。".to_owned()))?;
        // Android can recreate the Activity while the process and queue lock survive.
        // Keep one set of worker pools and a single writer for the private store.
        static PROCESS: Mutex<Option<Client>> = Mutex::new(None);
        let mut process = PROCESS.lock().map_err(|_| failure())?;
        if let Some(client) = process.as_ref() {
            return Ok(client.clone());
        }
        #[expect(deprecated, reason = "Keep the mobile ring provider shared with NSH")]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let preferences = Preferences::load().unwrap_or_else(|_| {
            log::warn!("using safe defaults for unreadable preferences");
            Preferences {
                muted: true,
                autoplay: false,
                history_mode: preferences::HistoryMode::Disabled,
                ..Preferences::default()
            }
        });
        let prefs = &preferences.network;
        let cache = Cache::open_or_memory(prefs.cache_max_bytes);
        let app = Application::new(
            adapter::connect(prefs, cache, adapter::MediaBudget::Compact).map_err(|_| failure())?,
            storage::Repositories,
            MobileWebDav,
            LocalFiles,
        )
        .with_snapshots(PageSnapshots::open_or_memory());
        preferences.apply_history(&app);
        let downloads = offline
            .then(|| {
                downloads::Downloads::open(app.clone())
                    .map_err(|error| {
                        log::warn!("offline queue unavailable ({})", error.diagnostic());
                    })
                    .ok()
            })
            .flatten();
        let visibility = if let Some(queue) = downloads.clone() {
            let (tx, rx) = bounded(2);
            thread::Builder::new()
                .name("giligili-lifecycle".into())
                .spawn(move || {
                    while let Ok(visible) = rx.recv_blocking() {
                        if let Err(e) = queue.set_foreground(visible) {
                            log::warn!("offline lifecycle ({})", e.diagnostic());
                        }
                    }
                })
                .map_err(|_| failure())?;
            Some(tx)
        } else {
            None
        };
        let client = Self {
            watch: watch::Sync::new(&app, &preferences)?,
            sponsor: sponsor::Service::new(&preferences.sponsor),
            preferences: Arc::new(Mutex::new(preferences)),
            downloads,
            visibility,
            foreground: workers(&app, "giligili-browse", 2, FOREGROUND_QUEUE_CAPACITY)?,
            playback: workers(&app, "giligili-playback", 1, PLAYBACK_QUEUE_CAPACITY)?,
            background: workers(&app, "giligili-prefetch", 1, 6)?,
            writes: workers(&app, "giligili-save", 1, 32)?,
            user_agent: app.catalog().user_agent(),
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

    async fn save_preferences(
        &self,
        expected: Preferences,
        value: Preferences,
        import: Option<preferences::appearance::Import>,
    ) -> Result<(), RequestError> {
        let value = value.normalized();
        let watch = self.watch.clone();
        let sponsor = self.sponsor.clone();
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
        let (tx, rx) = bounded(1);
        self.writes
            .try_send(Box::new(move |app| {
                let _ = tx.try_send(write(app));
            }))
            .map_err(|_| failure())?;
        rx.recv().await.map_err(|_| failure())?
    }

    pub fn downloads(&self) -> Option<downloads::Downloads> {
        self.downloads.clone()
    }

    pub fn set_visible(&self, visible: bool) {
        if let Some(queue) = &self.visibility {
            // The most recent hide and show take precedence over stale transitions.
            let _ = queue.force_send(visible);
        }
    }

    pub fn user_agent(&self) -> &'static str {
        self.user_agent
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
        let (tx, rx) = bounded(1);
        queue
            .try_send(Box::new(move |app| {
                if !context.cancelled() {
                    let result = context.run(|| load(app));
                    let _ = tx.try_send(result);
                }
            }))
            .map_err(|_| failure())?;
        let result = rx.recv().await.map_err(|_| failure())?;
        drop(scope);
        result
    }

    pub fn save(
        &self,
        write: impl FnOnce(&Application) -> Result<(), RequestError> + Send + 'static,
    ) -> Result<(), RequestError> {
        self.writes
            .try_send(Box::new(move |app| {
                if let Err(e) = write(app) {
                    log::warn!("save failed ({})", e.diagnostic());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_capacities_handle_rapid_transitions() {
        assert_eq!(FOREGROUND_QUEUE_CAPACITY, 32);
        assert_eq!(PLAYBACK_QUEUE_CAPACITY, 16);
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
