mod files;

use std::{
    ffi::OsStr,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use app_core::{
    download::Episode,
    offline::{Entry, Key, Options, Progress, QueueStore, State},
};
use rusqlite::{Connection, params};

pub struct LocalFiles;

pub(super) fn default_path(directory: &Path) -> PathBuf {
    directory.join("offline")
}

pub struct Queue {
    connection: Connection,
    entries: Vec<Entry>,
    _lock: File,
}

const QUEUE_LOCK: &str = "offline.lock";
const QUEUE_DATABASE: &str = "offline.sqlite3";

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
        lock.try_lock()
            .map_err(|error| format!("无法锁定离线缓存。{error}"))?;
        Ok(lock)
    }

    fn open_locked(directory: &Path, lock: File) -> Result<Self, String> {
        let connection =
            Connection::open(directory.join(QUEUE_DATABASE)).map_err(database_error)?;
        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS offline (
                    seq INTEGER PRIMARY KEY,
                    bvid TEXT NOT NULL,
                    cid TEXT NOT NULL,
                    entry TEXT NOT NULL,
                    UNIQUE(bvid, cid)
                );",
            )
            .map_err(database_error)?;
        let entries = {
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
        let mut queue = Self {
            connection,
            entries,
            _lock: lock,
        };
        for mut entry in queue.entries.clone() {
            let key = entry.key();
            if entry.state == State::Removing {
                queue.finish_removal(&key)?;
                continue;
            }
            if recover_entry(&mut entry) {
                queue.replace(entry)?;
            }
            queue.refresh_progress(&key);
        }
        Ok(queue)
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
        root: &Path,
    ) -> Result<usize, String> {
        let mut added = Vec::new();
        let tx = self.connection.transaction().map_err(database_error)?;
        for episode in episodes {
            let entry = Entry::new(episode, options, root.to_owned());
            let json = serde_json::to_string(&entry).map_err(|error| error.to_string())?;
            let inserted = tx
                .execute(
                    "INSERT INTO offline (bvid, cid, entry) VALUES (?1, ?2, ?3)
                 ON CONFLICT(bvid, cid) DO NOTHING",
                    params![entry.episode.bvid.as_str(), entry.key().storage_id(), json],
                )
                .map_err(database_error)?;
            if inserted != 0 {
                added.push(entry);
            }
        }
        tx.commit().map_err(database_error)?;
        let count = added.len();
        self.entries.extend(added);
        Ok(count)
    }

    fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn replace(&mut self, entry: Entry) -> Result<(), String> {
        let key = entry.key();
        let Some(current) = self.entries.iter_mut().find(|entry| entry.has_key(&key)) else {
            return Ok(());
        };
        let json = serde_json::to_string(&entry).map_err(|error| error.to_string())?;
        self.connection
            .execute(
                "UPDATE offline SET entry = ?3 WHERE bvid = ?1 AND cid = ?2",
                params![key.bvid.as_str(), key.storage_id(), json],
            )
            .map_err(database_error)?;
        *current = entry;
        Ok(())
    }

    fn progress(&mut self, key: &Key, progress: Progress) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.has_key(key)) {
            entry.progress = progress;
        }
    }

    fn refresh_progress(&mut self, key: &Key) {
        if let Some(entry) = self.get(key) {
            let directory = entry.directory();
            self.progress(key, files::progress(&directory).unwrap_or_default());
        }
    }

    fn recheck_cached(&mut self, keys: Option<&[Key]>) -> bool {
        let mut changed = false;
        for entry in &mut self.entries {
            if matches!(entry.state, State::Complete | State::Failed(_))
                && keys.is_none_or(|keys| keys.iter().any(|key| entry.has_key(key)))
                && recover_entry(entry)
            {
                entry.progress = files::progress(&entry.directory()).unwrap_or_default();
                changed = true;
            }
        }
        changed
    }

    fn finish_removal(&mut self, key: &Key) -> Result<(), String> {
        let Some(entry) = self.get(key) else {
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
        self.connection
            .execute(
                "DELETE FROM offline WHERE bvid = ?1 AND cid = ?2",
                params![key.bvid.as_str(), key.storage_id()],
            )
            .map_err(database_error)?;
        self.entries.retain(|entry| !entry.has_key(key));
        Ok(())
    }
}

fn recover_entry(entry: &mut Entry) -> bool {
    let directory = entry.directory();
    let kind = entry.options.kind();
    entry.recover(|| {
        files::completed(&directory, kind)
            .map(|files| files.map(|files| files.duration_ms))
            .map_err(|error| format!("无法读取缓存文件。{error}"))
    })
}

fn database_error(error: rusqlite::Error) -> String {
    format!("无法访问离线缓存索引。{error}")
}
