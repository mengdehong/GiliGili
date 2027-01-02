mod files;
mod mp4;

use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use app_core::{
    accounts::Identity,
    download::Episode,
    offline::{Entry, Key, Options, Progress, QueueStore, State},
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

pub use files::cover_path;

/// App-private media only. Excludes the offline index, history and accounts.
pub fn media_root() -> Result<PathBuf, String> {
    Ok(default_path(&crate::paths::data_root()?).join("giligili-cache"))
}

pub struct LocalFiles;

pub(super) fn default_path(directory: &Path) -> PathBuf {
    directory.join("offline")
}

type WriteCallback = Box<dyn FnOnce(Result<(), String>) + Send>;

enum DbCommand {
    ReplaceAsync {
        key: Key,
        entry: Box<Entry>,
        on_done: WriteCallback,
    },
    Run(Box<dyn FnOnce(&mut Connection) + Send>),
    Flush(mpsc::Sender<()>),
}

struct Db(DbState);

enum DbState {
    Inline(Connection),
    Worker {
        tx: mpsc::Sender<DbCommand>,
        join: Option<JoinHandle<()>>,
    },
    Closed,
}

impl Db {
    fn new(connection: Connection) -> Self {
        Self(DbState::Inline(connection))
    }

    fn with_connection<T: Send + 'static>(
        &mut self,
        op: impl FnOnce(&mut Connection) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        match &mut self.0 {
            DbState::Inline(connection) => op(connection),
            DbState::Worker { tx, .. } => {
                let (reply_tx, reply_rx) = mpsc::channel();
                tx.send(DbCommand::Run(Box::new(move |connection| {
                    let _ = reply_tx.send(op(connection));
                })))
                .map_err(|_| "离线缓存索引写入线程已停止。".to_owned())?;
                reply_rx.recv().map_err(|_| "离线缓存索引写入线程已停止。".to_owned())?
            }
            DbState::Closed => Err("离线缓存索引已关闭。".into()),
        }
    }

    fn persist_async(&mut self, key: Key, entry: Entry, on_done: WriteCallback) {
        if let DbState::Inline(_) = self.0 {
            let (init_tx, init_rx) = mpsc::channel::<Connection>();
            let (tx, rx) = mpsc::channel::<DbCommand>();
            if let Ok(join) =
                thread::Builder::new()
                    .name("giligili-offline-db".into())
                    .spawn(move || {
                        if let Ok(connection) = init_rx.recv() {
                            run_worker(connection, rx);
                        }
                    })
                && let DbState::Inline(connection) = std::mem::replace(&mut self.0, DbState::Closed)
            {
                if init_tx.send(connection).is_ok() {
                    self.0 = DbState::Worker { tx, join: Some(join) };
                } else {
                    let _ = join.join();
                    on_done(Err("离线缓存索引写入线程启动失败。".into()));
                    return;
                }
            }
        }
        match &mut self.0 {
            DbState::Worker { tx, .. } => {
                if let Err(mpsc::SendError(DbCommand::ReplaceAsync { on_done, .. })) =
                    tx.send(DbCommand::ReplaceAsync { key, entry: Box::new(entry), on_done })
                {
                    on_done(Err("离线缓存索引写入线程已停止。".into()));
                }
            }
            DbState::Inline(connection) => {
                on_done(persist_entry(connection, &entry));
            }
            DbState::Closed => {
                on_done(Err("离线缓存索引已关闭。".into()));
            }
        }
    }

    fn flush_handle(&self) -> Option<Box<dyn FnOnce() + Send>> {
        let DbState::Worker { tx, .. } = &self.0 else {
            return None;
        };
        let (done_tx, done_rx) = mpsc::channel();
        tx.send(DbCommand::Flush(done_tx)).ok()?;
        Some(Box::new(move || {
            let _ = done_rx.recv();
        }))
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        if let DbState::Worker { tx, join } = std::mem::replace(&mut self.0, DbState::Closed) {
            drop(tx);
            if let Some(join) = join {
                let _ = join.join();
            }
        }
    }
}

fn run_worker(mut connection: Connection, rx: mpsc::Receiver<DbCommand>) {
    let mut pending: Option<DbCommand> = None;
    loop {
        let first = match pending.take() {
            Some(command) => command,
            None => match rx.recv() {
                Ok(command) => command,
                Err(_) => return,
            },
        };
        match first {
            DbCommand::Run(op) => op(&mut connection),
            DbCommand::Flush(reply) => {
                let _ = reply.send(());
            }
            DbCommand::ReplaceAsync { key, entry, on_done } => {
                let mut batch: Vec<(Key, Box<Entry>, Vec<WriteCallback>)> =
                    vec![(key, entry, vec![on_done])];
                loop {
                    match rx.try_recv() {
                        Ok(DbCommand::ReplaceAsync { key, entry, on_done }) => {
                            if let Some((_, slot, callbacks)) =
                                batch.iter_mut().find(|(existing, _, _)| *existing == key)
                            {
                                *slot = entry;
                                callbacks.push(on_done);
                            } else {
                                batch.push((key, entry, vec![on_done]));
                            }
                        }
                        Ok(other) => {
                            pending = Some(other);
                            break;
                        }
                        Err(mpsc::TryRecvError::Empty | mpsc::TryRecvError::Disconnected) => break,
                    }
                }
                if batch.len() == 1 {
                    if let Some((_, entry, callbacks)) = batch.into_iter().next() {
                        let result = persist_entry(&connection, &entry);
                        notify_callbacks(callbacks, result);
                    }
                } else {
                    let result = (|| {
                        let tx = connection.transaction().map_err(database_error)?;
                        {
                            let mut update = tx.prepare(UPDATE_SQL).map_err(database_error)?;
                            for (_, entry, _) in &batch {
                                persist(&mut update, entry)?;
                            }
                        }
                        tx.commit().map_err(database_error)
                    })();
                    for (_, _, callbacks) in batch {
                        notify_callbacks(callbacks, result.clone());
                    }
                }
            }
        }
    }
}

fn notify_callbacks(callbacks: Vec<WriteCallback>, result: Result<(), String>) {
    let mut iter = callbacks.into_iter().peekable();
    while let Some(callback) = iter.next() {
        if iter.peek().is_some() {
            callback(result.clone());
        } else {
            callback(result);
            break;
        }
    }
}

pub struct Queue {
    default_root: PathBuf,
    db: Db,
    entries: Vec<Entry>,
    index: HashMap<Key, usize>,
    write_failures: HashMap<Key, Arc<AtomicBool>>,
    _lock: File,
}

const QUEUE_LOCK: &str = "offline.lock";
const QUEUE_DATABASE: &str = "offline.sqlite3";
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

pub struct ResetDownloads {
    _lock: File,
    pub error: Option<String>,
}

impl ResetDownloads {
    pub fn keeps(&self, name: &OsStr) -> bool {
        name == QUEUE_LOCK
            || self.error.is_some()
                && name.to_str().is_some_and(|name| {
                    name == QUEUE_DATABASE
                        || matches!(
                            name.strip_prefix(QUEUE_DATABASE),
                            Some("-wal" | "-shm" | "-journal")
                        )
                })
    }
}

impl Queue {
    pub fn has_entries() -> bool {
        let Ok(dir) = crate::paths::data_dir() else {
            return false;
        };
        Self::has_entries_in(&dir)
    }

    pub fn has_entries_in(directory: &Path) -> bool {
        let path = directory.join(QUEUE_DATABASE);
        if !path.is_file() {
            return false;
        }
        let Ok(connection) = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
            return true;
        };
        let _ = connection.busy_timeout(BUSY_TIMEOUT);
        !matches!(
            connection
                .query_row("SELECT 1 FROM offline LIMIT 1", [], |_| Ok(()))
                .optional(),
            Ok(None)
        )
    }

    pub fn open(directory: &Path) -> Result<Self, String> {
        Self::open_locked(directory, Self::lock(directory)?)
    }

    fn lock(directory: &Path) -> Result<File, String> {
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join(QUEUE_LOCK))
            .map_err(|error| format!("无法打开缓存锁。{error}"))?;
        lock.try_lock().map_err(|error| format!("无法锁定离线缓存。{error}"))?;
        Ok(lock)
    }

    fn open_locked(directory: &Path, lock: File) -> Result<Self, String> {
        let mut connection = Connection::open(directory.join(QUEUE_DATABASE)).map_err(database_error)?;
        connection.busy_timeout(BUSY_TIMEOUT).map_err(database_error)?;
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;
                 CREATE TABLE IF NOT EXISTS offline (
                    seq INTEGER PRIMARY KEY,
                    bvid TEXT NOT NULL,
                    cid TEXT NOT NULL,
                    entry TEXT NOT NULL,
                    UNIQUE(bvid, cid)
                );",
            )
            .map_err(database_error)?;
        let mut entries = {
            let mut query = connection
                .prepare("SELECT entry FROM offline ORDER BY seq")
                .map_err(database_error)?;
            query
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(database_error)?
                .map(|row| {
                    let json = row.map_err(database_error)?;
                    serde_json::from_str(&json).map_err(|error| error.to_string())
                })
                .collect::<Result<Vec<Entry>, _>>()?
        };
        let mut updated = Vec::new();
        let mut removed = Vec::new();
        let default_root = default_path(directory);
        for (idx, entry) in entries.iter_mut().enumerate() {
            entry.resolve_default_root(&default_root);
            match entry.state {
                State::Complete => {}
                State::Removing => {
                    let folder = entry.directory();
                    if let Err(error) = fs::remove_dir_all(&folder)
                        && error.kind() != io::ErrorKind::NotFound
                    {
                        entry.state = State::DeleteFailed(error.to_string());
                        updated.push(idx);
                    } else {
                        if let Some(parent) = folder.parent() {
                            let _ = fs::remove_dir(parent);
                        }
                        removed.push(idx);
                    }
                }
                State::DeleteFailed(_) => {
                    entry.progress = files::progress(&entry.directory()).unwrap_or_default();
                }
                State::Queued | State::Downloading | State::Paused | State::Failed(_) => {
                    let directory = entry.directory();
                    let kind = entry.options.kind();
                    let mut completed_bytes = None;
                    let changed = entry.recover(|| {
                        files::recover(&directory, kind)
                            .map(|files| {
                                files.map(|files| {
                                    completed_bytes = Some(files.total_bytes());
                                    files.duration_ms
                                })
                            })
                            .map_err(|error| format!("无法读取缓存文件。{error}"))
                    });
                    if let Some(bytes) = completed_bytes {
                        entry.progress = Progress { bytes, total: Some(bytes) };
                    } else {
                        entry.progress = files::progress(&directory).unwrap_or_default();
                    }
                    if changed {
                        updated.push(idx);
                    }
                }
            }
        }
        if !updated.is_empty() || !removed.is_empty() {
            let tx = connection.transaction().map_err(database_error)?;
            if !updated.is_empty() {
                let mut update = tx.prepare(UPDATE_SQL).map_err(database_error)?;
                for &idx in &updated {
                    if let Some(entry) = entries.get(idx) {
                        persist(&mut update, entry)?;
                    }
                }
            }
            if !removed.is_empty() {
                let mut delete = tx.prepare(DELETE_SQL).map_err(database_error)?;
                for &idx in &removed {
                    if let Some(entry) = entries.get(idx) {
                        let key = entry.key();
                        delete
                            .execute(params![key.bvid.as_str(), key.storage_id()])
                            .map_err(database_error)?;
                    }
                }
            }
            tx.commit().map_err(database_error)?;
            if !removed.is_empty() {
                let mut remove_iter = removed.into_iter().peekable();
                let mut i = 0usize;
                entries.retain(|_| {
                    let keep = if remove_iter.peek() == Some(&i) {
                        remove_iter.next();
                        false
                    } else {
                        true
                    };
                    i += 1;
                    keep
                });
            }
        }
        let mut index = HashMap::with_capacity(entries.len());
        for (idx, entry) in entries.iter().enumerate() {
            index.insert(entry.key(), idx);
        }
        Ok(Self {
            default_root,
            db: Db::new(connection),
            entries,
            index,
            write_failures: HashMap::new(),
            _lock: lock,
        })
    }

    pub fn reset_downloads(directory: &Path) -> Result<ResetDownloads, String> {
        let lock = Self::lock(directory)?;
        let error = lock
            .try_clone()
            .map_err(|error| error.to_string())
            .and_then(|copy| Self::open_locked(directory, copy))
            .and_then(|mut queue| queue.clear_downloads())
            .err();
        Ok(ResetDownloads { _lock: lock, error })
    }

    fn clear_downloads(&mut self) -> Result<(), String> {
        let keys: Vec<_> = self.entries.iter().map(Entry::key).collect();
        let mut failure = None;
        for key in keys {
            if let Err(error) = self.finish_removal(&key) {
                failure.get_or_insert(error);
            }
            if let Some(entry) = self.get(&key)
                && let State::DeleteFailed(error) = &entry.state
            {
                failure.get_or_insert_with(|| format!("无法清除离线下载。{error}"));
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

impl QueueStore for Queue {
    fn enqueue(
        &mut self,
        episodes: Vec<Episode>,
        options: Options,
        account: Identity,
        root: &Path,
    ) -> Result<usize, String> {
        let root = root.to_owned();
        let default_root = self.default_root.clone();
        let added = self.db.with_connection(move |connection| {
            let mut added = Vec::new();
            let tx = connection.transaction().map_err(database_error)?;
            {
                let mut insert = tx.prepare(INSERT_SQL).map_err(database_error)?;
                for episode in episodes {
                    let mut entry = Entry::new(episode, options, account, root.clone());
                    entry.resolve_default_root(&default_root);
                    let json = serde_json::to_string(&entry).map_err(|error| error.to_string())?;
                    let inserted = insert
                        .execute(params![entry.episode.bvid.as_str(), entry.key().storage_id(), json])
                        .map_err(database_error)?;
                    if inserted != 0 {
                        added.push(entry);
                    }
                }
            }
            tx.commit().map_err(database_error)?;
            Ok(added)
        })?;
        let count = added.len();
        self.entries.reserve(count);
        for entry in added {
            let idx = self.entries.len();
            self.index.insert(entry.key(), idx);
            self.entries.push(entry);
        }
        Ok(count)
    }

    fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn get(&self, key: &Key) -> Option<&Entry> {
        self.index.get(key).and_then(|&idx| self.entries.get(idx))
    }

    fn replace(&mut self, entry: Entry) -> Result<(), String> {
        let key = entry.key();
        let Some(&idx) = self.index.get(&key) else {
            return Ok(());
        };
        let json = serde_json::to_string(&entry).map_err(|error| error.to_string())?;
        let bvid = key.bvid.as_str().to_owned();
        let storage_id = key.storage_id();
        self.db.with_connection(move |connection| {
            let mut update = connection.prepare(UPDATE_SQL).map_err(database_error)?;
            persist_raw(&mut update, &bvid, &storage_id, &json)
        })?;
        self.write_failures.remove(&key);
        if let Some(current) = self.entries.get_mut(idx) {
            *current = entry;
        }
        Ok(())
    }

    fn replace_async(&mut self, entry: Entry, on_done: Box<dyn FnOnce(Result<(), String>) + Send>) {
        let key = entry.key();
        let Some(&idx) = self.index.get(&key) else {
            on_done(Ok(()));
            return;
        };
        let Some(current) = self.entries.get_mut(idx) else {
            on_done(Ok(()));
            return;
        };
        *current = entry.clone();
        let failed = Arc::new(AtomicBool::new(false));
        self.write_failures.insert(key.clone(), failed.clone());
        self.db.persist_async(
            key,
            entry,
            Box::new(move |result| {
                failed.store(result.is_err(), Ordering::Release);
                on_done(result);
            }),
        );
    }

    fn last_write_failed(&self, key: &Key) -> bool {
        self.write_failures
            .get(key)
            .is_some_and(|failed| failed.load(Ordering::Acquire))
    }

    fn flush_handle(&self) -> Option<Box<dyn FnOnce() + Send>> {
        self.db.flush_handle()
    }

    fn update_entries(&mut self, change: fn(&Entry) -> Option<Entry>) -> Result<(), String> {
        let changes: Vec<_> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| change(e).map(|entry| (i, entry)))
            .collect();
        if changes.is_empty() {
            return Ok(());
        }
        let mut updates = Vec::with_capacity(changes.len());
        for (index, entry) in &changes {
            let Some(existing) = self.entries.get(*index) else {
                return Err("离线缓存索引状态异常。".into());
            };
            let key = entry.key();
            if !entry.has_key(&existing.key()) {
                return Err("不能在批量操作中改变离线任务标识。".into());
            }
            let json = serde_json::to_string(entry).map_err(|error| error.to_string())?;
            updates.push((key.bvid.as_str().to_owned(), key.storage_id(), json));
        }
        self.db.with_connection(move |connection| {
            let tx = connection.transaction().map_err(database_error)?;
            {
                let mut update = tx.prepare(UPDATE_SQL).map_err(database_error)?;
                for (bvid, storage_id, json) in &updates {
                    persist_raw(&mut update, bvid, storage_id, json)?;
                }
            }
            tx.commit().map_err(database_error)
        })?;
        for (index, entry) in changes {
            self.write_failures.remove(&entry.key());
            if let Some(slot) = self.entries.get_mut(index) {
                *slot = entry;
            }
        }
        Ok(())
    }

    fn progress(&mut self, key: &Key, progress: Progress) {
        if let Some(&idx) = self.index.get(key)
            && let Some(entry) = self.entries.get_mut(idx)
        {
            entry.progress = progress;
        }
    }

    fn refresh_progress(&mut self, key: &Key) {
        if let Some(&idx) = self.index.get(key)
            && let Some(entry) = self.entries.get_mut(idx)
        {
            entry.progress = files::progress(&entry.directory()).unwrap_or_default();
        }
    }

    fn finish_removal(&mut self, key: &Key) -> Result<(), String> {
        let Some(&idx) = self.index.get(key) else {
            return Ok(());
        };
        let Some(entry) = self.entries.get(idx) else {
            return Ok(());
        };
        let folder = entry.directory();
        if let Err(error) = fs::remove_dir_all(&folder)
            && error.kind() != io::ErrorKind::NotFound
        {
            let mut entry = entry.clone();
            entry.state = State::DeleteFailed(error.to_string());
            return self.replace(entry);
        }
        if let Some(parent) = folder.parent() {
            let _ = fs::remove_dir(parent);
        }
        let bvid = key.bvid.as_str().to_owned();
        let storage_id = key.storage_id();
        self.db.with_connection(move |connection| {
            connection
                .execute(DELETE_SQL, params![bvid, storage_id])
                .map_err(database_error)?;
            Ok(())
        })?;
        self.index.remove(key);
        self.write_failures.remove(key);
        self.entries.remove(idx);
        for (i, entry) in self.entries.iter().enumerate().skip(idx) {
            self.index.insert(entry.key(), i);
        }
        Ok(())
    }
}

const INSERT_SQL: &str = "INSERT INTO offline (bvid, cid, entry) VALUES (?1, ?2, ?3)
    ON CONFLICT(bvid, cid) DO NOTHING";
const UPDATE_SQL: &str = "UPDATE offline SET entry = ?3 WHERE bvid = ?1 AND cid = ?2";
const DELETE_SQL: &str = "DELETE FROM offline WHERE bvid = ?1 AND cid = ?2";

fn persist_entry(connection: &Connection, entry: &Entry) -> Result<(), String> {
    let mut update = connection.prepare(UPDATE_SQL).map_err(database_error)?;
    persist(&mut update, entry)
}

fn persist(update: &mut rusqlite::Statement<'_>, entry: &Entry) -> Result<(), String> {
    let key = entry.key();
    let json = serde_json::to_string(entry).map_err(|error| error.to_string())?;
    persist_raw(update, key.bvid.as_str(), &key.storage_id(), &json)
}

fn persist_raw(
    update: &mut rusqlite::Statement<'_>,
    bvid: &str,
    storage_id: &str,
    json: &str,
) -> Result<(), String> {
    let count = update
        .execute(params![bvid, storage_id, json])
        .map_err(database_error)?;
    if count != 1 {
        return Err("离线缓存索引缺少此任务。".into());
    }
    Ok(())
}

fn database_error(error: rusqlite::Error) -> String {
    format!("无法访问离线缓存索引。{error}")
}

#[cfg(test)]
mod batch_tests {
    use super::*;
    use std::num::{NonZeroU32, NonZeroU64};
    use app_core::{links::Bvid, offline::Scheduler};

    #[test]
    fn second_update_fails_without_persisting_or_publishing_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut queue = Queue::open(dir.path()).unwrap();
        let episodes = (1..=3)
            .map(|n| Episode {
                bvid: Bvid::parse("BV1B7411m7LV").unwrap(),
                aid: None,
                cid: NonZeroU64::new(n).unwrap(),
                part: NonZeroU32::new(n as u32).unwrap(),
                episode_id: None,
                video_title: String::new(),
                title: n.to_string(),
                cover: None,
                duration_ms: 0,
                group: None,
            })
            .collect();
        let options = Options::Video { video: 16, audio: None, play_info: false };
        queue.enqueue(episodes, options, Identity::Guest, dir.path()).unwrap();
        queue
            .db
            .with_connection(|connection| {
                connection
                    .execute_batch(
                        "CREATE TEMP TRIGGER interrupted BEFORE UPDATE ON offline
                     WHEN OLD.cid = '2' BEGIN SELECT RAISE(ABORT, 'test'); END;",
                    )
                    .map_err(database_error)
            })
            .unwrap();
        assert!(Scheduler::default().set_paused(&mut queue, true).is_err());
        assert!(queue.entries().iter().all(|e| e.state == State::Queued));
        drop(queue);
        let queue = Queue::open(dir.path()).unwrap();
        assert_eq!(queue.entries().len(), 3);
        assert!(queue.entries().iter().all(|e| e.state == State::Queued));
    }

    pub(super) fn sample_episode(n: u64) -> Episode {
        Episode {
            bvid: Bvid::parse("BV1B7411m7LV").unwrap(),
            aid: None,
            cid: NonZeroU64::new(n).unwrap(),
            part: NonZeroU32::new(n as u32).unwrap(),
            episode_id: None,
            video_title: String::new(),
            title: n.to_string(),
            cover: None,
            duration_ms: 1_000,
            group: None,
        }
    }

    #[test]
    fn reset_downloads_keeps_lock_always_and_database_files_only_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let ok_reset = ResetDownloads {
            _lock: Queue::lock(dir.path()).unwrap(),
            error: None,
        };
        let lock_file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.path().join("other.lock"))
            .unwrap();
        let err_reset = ResetDownloads { _lock: lock_file, error: Some("failed".into()) };

        let cases = [
            ("offline.lock", true, true),
            ("offline.sqlite3", false, true),
            ("offline.sqlite3-wal", false, true),
            ("offline.sqlite3-shm", false, true),
            ("offline.sqlite3-journal", false, true),
            ("offline.sqlite3-other", false, false),
            ("offline.sqlite3.bak", false, false),
            ("other.db", false, false),
            ("giligili-cache", false, false),
            ("", false, false),
        ];
        for (name, expected_ok, expected_err) in cases {
            let os = OsStr::new(name);
            assert_eq!(ok_reset.keeps(os), expected_ok, "ok_reset.keeps({name:?})");
            assert_eq!(err_reset.keeps(os), expected_err, "err_reset.keeps({name:?})");
        }
    }

    #[test]
    fn reset_downloads_clears_entries_and_media_directories() {
        let dir = tempfile::tempdir().unwrap();
        let mut queue = Queue::open(dir.path()).unwrap();
        let options = Options::Video { video: 16, audio: None, play_info: false };
        queue
            .enqueue(
                vec![sample_episode(1), sample_episode(2)],
                options,
                Identity::Guest,
                dir.path(),
            )
            .unwrap();
        let folders: Vec<PathBuf> = queue.entries().iter().map(Entry::directory).collect();
        for folder in &folders {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join("video-0.mp4"), b"data").unwrap();
        }
        drop(queue);

        let reset = Queue::reset_downloads(dir.path()).unwrap();
        assert_eq!(reset.error, None);
        for folder in &folders {
            assert!(!folder.exists());
        }
        drop(reset);

        let reopened = Queue::open(dir.path()).unwrap();
        assert!(reopened.entries().is_empty());
    }

    #[test]
    fn update_entries_persists_valid_changes_and_rejects_key_mutations() {
        let dir = tempfile::tempdir().unwrap();
        let mut queue = Queue::open(dir.path()).unwrap();
        let options = Options::Video { video: 16, audio: None, play_info: false };
        queue
            .enqueue(
                vec![sample_episode(1), sample_episode(2)],
                options,
                Identity::Guest,
                dir.path(),
            )
            .unwrap();

        queue
            .update_entries(|e| {
                let mut next = e.clone();
                next.state = State::Paused;
                Some(next)
            })
            .unwrap();
        assert!(queue.entries().iter().all(|e| e.state == State::Paused));

        let err = queue.update_entries(|e| {
            let mut mutated = e.clone();
            mutated.episode.cid = NonZeroU64::new(999).unwrap();
            mutated.state = State::Complete;
            Some(mutated)
        });
        assert!(err.is_err());
        assert!(queue.entries().iter().all(|e| e.state == State::Paused));

        drop(queue);
        let reopened = Queue::open(dir.path()).unwrap();
        assert_eq!(reopened.entries().len(), 2);
        assert!(reopened.entries().iter().all(|e| e.state == State::Paused));
    }

    #[test]
    fn progress_and_refresh_progress_track_and_reload_disk_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let mut queue = Queue::open(dir.path()).unwrap();
        let options = Options::Video { video: 16, audio: None, play_info: false };
        queue
            .enqueue(vec![sample_episode(1)], options, Identity::Guest, dir.path())
            .unwrap();
        let key = queue.entries()[0].key();
        let folder = queue.entries()[0].directory();

        let reported = Progress { bytes: 123, total: Some(456) };
        queue.progress(&key, reported);
        assert_eq!(queue.get(&key).unwrap().progress, reported);

        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("transfer.json"),
            r#"{"video":[{"identity":"v","size":10,"etag":null,"duration_ms":1000}],"audio":null,"duration_ms":1000}"#,
        )
        .unwrap();
        fs::write(folder.join("video-0.mp4"), b"12345").unwrap();
        queue.refresh_progress(&key);
        assert_eq!(queue.get(&key).unwrap().progress, Progress { bytes: 5, total: Some(10) });
        drop(queue);

        let reopened = Queue::open(dir.path()).unwrap();
        assert_eq!(reopened.get(&key).unwrap().progress, Progress { bytes: 5, total: Some(10) });
    }

    #[test]
    fn finish_removal_ignores_missing_media_directory() {
        let dir = tempfile::tempdir().unwrap();
        let mut queue = Queue::open(dir.path()).unwrap();
        let options = Options::Audio { audio_quality: 80 };
        queue
            .enqueue(vec![sample_episode(1)], options, Identity::Guest, dir.path())
            .unwrap();
        let key = queue.entries()[0].key();
        assert!(!queue.entries()[0].directory().exists());

        queue.finish_removal(&key).unwrap();
        assert!(queue.entries().is_empty());
        drop(queue);

        let reopened = Queue::open(dir.path()).unwrap();
        assert!(reopened.entries().is_empty());
    }

    #[test]
    fn has_entries_in_tracks_missing_empty_populated_and_corrupt_databases() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join(QUEUE_DATABASE);
        assert!(!Queue::has_entries_in(dir.path()));
        assert!(!db.exists());

        let mut queue = Queue::open(dir.path()).unwrap();
        drop(queue);
        assert!(!Queue::has_entries_in(dir.path()));

        queue = Queue::open(dir.path()).unwrap();
        let options = Options::Audio { audio_quality: 80 };
        queue
            .enqueue(vec![sample_episode(1)], options, Identity::Guest, dir.path())
            .unwrap();
        drop(queue);
        assert!(Queue::has_entries_in(dir.path()));

        let reset = Queue::reset_downloads(dir.path()).unwrap();
        assert_eq!(reset.error, None);
        drop(reset);
        assert!(!Queue::has_entries_in(dir.path()));

        fs::write(&db, b"not a sqlite database").unwrap();
        assert!(Queue::has_entries_in(dir.path()));
    }
}
