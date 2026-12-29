mod files;

use std::{
    ffi::OsStr,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use app_core::{
    accounts::Identity,
    download::Episode,
    offline::{Entry, Key, Options, Progress, QueueStore, State},
};
use rusqlite::{Connection, params};

pub use files::cover_path;

/// App-private media only. Excludes the offline index, history and accounts.
pub fn media_root() -> Result<PathBuf, String> {
    Ok(default_path(&crate::paths::data_root()?).join("giligili-cache"))
}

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
        lock.try_lock().map_err(|error| format!("无法锁定离线缓存。{error}"))?;
        Ok(lock)
    }

    fn open_locked(directory: &Path, lock: File) -> Result<Self, String> {
        let connection = Connection::open(directory.join(QUEUE_DATABASE)).map_err(database_error)?;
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
        let mut queue = Self { connection, entries, _lock: lock };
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
        account: Identity,
        root: &Path,
    ) -> Result<usize, String> {
        let mut added = Vec::new();
        let tx = self.connection.transaction().map_err(database_error)?;
        for episode in episodes {
            let entry = Entry::new(episode, options, account, root.to_owned());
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
        persist(&mut self.connection.prepare(UPDATE_SQL).map_err(database_error)?, &entry)?;
        *current = entry;
        Ok(())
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
        let tx = self.connection.transaction().map_err(database_error)?;
        let mut update = tx.prepare(UPDATE_SQL).map_err(database_error)?;
        for (index, entry) in &changes {
            let Some(existing) = self.entries.get(*index) else {
                return Err("离线缓存索引状态异常。".into());
            };
            if !entry.has_key(&existing.key()) {
                return Err("不能在批量操作中改变离线任务标识。".into());
            }
            persist(&mut update, entry)?;
        }
        drop(update);
        tx.commit().map_err(database_error)?;
        for (index, entry) in changes {
            if let Some(slot) = self.entries.get_mut(index) {
                *slot = entry;
            }
        }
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

const UPDATE_SQL: &str = "UPDATE offline SET entry = ?3 WHERE bvid = ?1 AND cid = ?2";

fn persist(update: &mut rusqlite::Statement<'_>, entry: &Entry) -> Result<(), String> {
    let key = entry.key();
    let json = serde_json::to_string(entry).map_err(|error| error.to_string())?;
    let count = update
        .execute(params![key.bvid.as_str(), key.storage_id(), json])
        .map_err(database_error)?;
    if count != 1 {
        return Err("离线缓存索引缺少此任务。".into());
    }
    Ok(())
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
            .connection
            .execute_batch(
                "CREATE TEMP TRIGGER interrupted BEFORE UPDATE ON offline
             WHEN OLD.cid = '2' BEGIN SELECT RAISE(ABORT, 'test'); END;",
            )
            .unwrap();
        assert!(Scheduler::default().set_paused(&mut queue, true).is_err());
        assert!(queue.entries().iter().all(|e| e.state == State::Queued));
        drop(queue);
        let queue = Queue::open(dir.path()).unwrap();
        assert_eq!(queue.entries().len(), 3);
        assert!(queue.entries().iter().all(|e| e.state == State::Queued));
    }

    fn sample_episode(n: u64) -> Episode {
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
}
