pub mod account;
pub mod article;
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
pub mod mine;
pub mod overlay;
pub mod playback;
pub mod playlist;
pub mod preferences;
pub mod replies;
pub mod rich;
pub mod saved;
pub mod search;
pub mod series;
pub mod snapshots;
pub mod social;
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
    Application, NetworkPrefs, RequestError,
    network::{Priority, ReadScope},
};
use async_channel::{Sender, bounded};
use storage::{backup::WebDav, cache::Cache, offline::LocalFiles, snapshots::PageSnapshots};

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
    storage::set_roots(files.join("nsh-lab"), cache.join("nsh-lab"))
}

impl Client {
    pub async fn open(files: PathBuf, cache: PathBuf, offline: bool) -> Result<Self, RequestError> {
        let (tx, rx) = bounded(1);
        thread::Builder::new()
            .name("lab-open".to_owned())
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
        let prefs = NetworkPrefs {
            cache_max_bytes: 64 << 20,
            ..NetworkPrefs::default()
        };
        let cache = Cache::open_or_memory(prefs.cache_max_bytes);
        let app = Application::new(
            adapter::connect(&prefs, cache, adapter::MediaBudget::Compact)
                .map_err(|_| failure())?,
            storage::Repositories,
            WebDav,
            LocalFiles,
        )
        .with_snapshots(PageSnapshots::open_or_memory());
        let preferences = Preferences::load().unwrap_or_else(|_| {
            log::warn!("using safe defaults for unreadable preferences");
            Preferences {
                muted: true,
                autoplay: false,
                history_mode: preferences::HistoryMode::Disabled,
                ..Preferences::default()
            }
        });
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
                .name("lab-lifecycle".into())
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
            preferences: Arc::new(Mutex::new(preferences)),
            downloads,
            visibility,
            foreground: workers(&app, "lab-browse", 2, FOREGROUND_QUEUE_CAPACITY)?,
            playback: workers(&app, "lab-playback", 1, PLAYBACK_QUEUE_CAPACITY)?,
            background: workers(&app, "lab-prefetch", 1, 6)?,
            writes: workers(&app, "lab-save", 1, 32)?,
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
        let value = value.normalized();
        let watch = self.watch.clone();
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
            value.save()?;
            if expected.feed.source != value.feed.source
                || expected.feed.filters != value.feed.filters
            {
                snapshots::invalidate();
            }
            watch.configure(&value);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_capacities_handle_rapid_transitions() {
        assert_eq!(FOREGROUND_QUEUE_CAPACITY, 32);
        assert_eq!(PLAYBACK_QUEUE_CAPACITY, 16);
    }
}
