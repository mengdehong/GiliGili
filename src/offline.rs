mod transfer;

use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, BufReader},
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tempfile::NamedTempFile;

use crate::bilibili::{
    download::{Episode, Marker, Subtitle, Volume},
    links::Bvid,
};

pub use transfer::{UpdateKind, download, update};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub bvid: Bvid,
    pub cid: NonZeroU64,
    pub kind: Kind,
}

impl Key {
    fn storage_id(&self) -> String {
        match self.kind {
            Kind::Video => self.cid.to_string(),
            Kind::Audio => format!("{}.audio", self.cid),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Video,
    Audio,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Options {
    Video {
        video: u32,
        audio: Option<u32>,
        play_info: bool,
    },
    Audio {
        audio_quality: u32,
    },
}

impl Options {
    pub fn kind(self) -> Kind {
        match self {
            Self::Video { .. } => Kind::Video,
            Self::Audio { .. } => Kind::Audio,
        }
    }

    fn request_quality(self) -> u32 {
        match self {
            Self::Video { video, .. } => video,
            Self::Audio { .. } => 127,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Queued,
    Downloading,
    Paused,
    Failed(String),
    Complete,
    Removing,
    DeleteFailed(String),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Progress {
    pub bytes: u64,
    pub total: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub episode: Episode,
    pub options: Options,
    pub state: State,
    pub position_ms: u64,
    root: PathBuf,
    #[serde(skip)]
    pub progress: Progress,
}

impl Entry {
    fn matches(&self, key: &Key) -> bool {
        self.episode.cid == key.cid && self.episode.bvid == key.bvid && self.options.kind() == key.kind
    }

    pub fn key(&self) -> Key {
        Key {
            bvid: self.episode.bvid.clone(),
            cid: self.episode.cid,
            kind: self.options.kind(),
        }
    }

    pub fn directory(&self) -> PathBuf {
        self.root
            .join("giligili-cache")
            .join(self.episode.bvid.as_str())
            .join(self.key().storage_id())
    }

    pub fn cover(&self) -> Option<PathBuf> {
        let path = self.directory().join("cover.img");
        path.is_file().then_some(path)
    }

    pub fn metadata(&self) -> io::Result<Metadata> {
        Ok(read_json(&self.directory().join("info.json"))?.unwrap_or_default())
    }

    pub fn danmaku_path(&self) -> PathBuf {
        self.directory().join("danmaku.pb")
    }

    pub fn media(&self) -> io::Result<LocalMedia> {
        let directory = self.directory();
        let kind = self.options.kind();
        let files = transfer::completed(&directory, kind)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "缓存媒体文件不完整。"))?;
        let audio = transfer::audio_path(&directory);
        let tracks = match kind {
            Kind::Audio => LocalTracks::Audio(audio),
            Kind::Video => LocalTracks::Video {
                parts: files.video.iter().enumerate().map(|(index, part)| {
                    (transfer::video_path(&directory, index), part.duration_ms)
                }).collect(),
                audio: files.audio.map(|_| audio),
            },
        };
        Ok(LocalMedia { tracks, volume: self.metadata()?.volume })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Metadata {
    pub subtitles: Vec<Subtitle>,
    pub chapters: Vec<Marker>,
    pub clips: Vec<Marker>,
    pub volume: Option<Volume>,
    pub warnings: Vec<String>,
}

pub struct LocalMedia {
    pub tracks: LocalTracks,
    pub volume: Option<Volume>,
}

pub enum LocalTracks {
    Video {
        parts: Vec<(PathBuf, u64)>,
        audio: Option<PathBuf>,
    },
    Audio(PathBuf),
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
            || self.error.is_some() && name.to_str().is_some_and(|name| {
                name == QUEUE_DATABASE || matches!(name.strip_prefix(QUEUE_DATABASE), Some("-wal" | "-shm" | "-journal"))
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
            queue.refresh_progress(&key);
            let state = match entry.state {
                State::Downloading
                | State::Queued
                | State::Paused
                | State::Failed(_)
                | State::Complete => match transfer::completed(&entry.directory(), entry.options.kind()) {
                    Ok(Some(files)) => {
                        entry.episode.duration_ms = files.duration_ms;
                        State::Complete
                    }
                    Ok(None) if entry.state == State::Downloading => State::Queued,
                    Ok(None) if entry.state == State::Complete => {
                        State::Failed("缓存媒体文件不完整。".into())
                    }
                    Ok(None) => entry.state.clone(),
                    Err(error) => State::Failed(format!("无法读取缓存文件。{error}")),
                },
                _ => entry.state.clone(),
            };
            if state != entry.state {
                queue.edit(&key, |current| {
                    current.state = state;
                    current.episode.duration_ms = entry.episode.duration_ms;
                })?;
            }
        }
        Ok(queue)
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn reset_downloads(directory: &Path) -> Result<ResetDownloads, String> {
        let lock = Self::lock(directory)?;
        let error = lock.try_clone().map_err(|error| error.to_string())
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

    pub fn get(&self, key: &Key) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.matches(key))
    }

    pub fn enqueue(
        &mut self,
        episodes: Vec<Episode>,
        options: Options,
        root: &Path,
    ) -> Result<usize, String> {
        let mut added = Vec::new();
        let tx = self.connection.transaction().map_err(database_error)?;
        for episode in episodes {
            let entry = Entry {
                episode,
                options,
                state: State::Queued,
                position_ms: 0,
                root: root.to_owned(),
                progress: Progress::default(),
            };
            let json = serde_json::to_string(&entry).map_err(|error| error.to_string())?;
            let inserted = tx
                .execute(
                    "INSERT INTO offline (bvid, cid, entry) VALUES (?1, ?2, ?3)
                 ON CONFLICT(bvid, cid) DO NOTHING",
                    params![
                        entry.episode.bvid.as_str(),
                        entry.key().storage_id(),
                        json
                    ],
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

    pub fn edit(&mut self, key: &Key, change: impl FnOnce(&mut Entry)) -> Result<(), String> {
        let Some(current) = self.entries.iter_mut().find(|entry| entry.matches(key)) else {
            return Ok(());
        };
        let mut entry = current.clone();
        change(&mut entry);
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

    pub fn progress(&mut self, key: &Key, progress: Progress) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.matches(key)) {
            entry.progress = progress;
        }
    }

    pub fn refresh_progress(&mut self, key: &Key) {
        if let Some(entry) = self.get(key) {
            let directory = entry.directory();
            self.progress(key, transfer::progress(&directory).unwrap_or_default());
        }
    }

    pub fn finish_removal(&mut self, key: &Key) -> Result<(), String> {
        let Some(entry) = self.get(key) else {
            return Ok(());
        };
        let folder = entry.directory();
        if let Err(error) = fs::remove_dir_all(&folder)
            && error.kind() != io::ErrorKind::NotFound
        {
            self.edit(key, |entry| {
                entry.state = State::DeleteFailed(error.to_string())
            })?;
            return Ok(());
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
        self.entries.retain(|entry| !entry.matches(key));
        Ok(())
    }
}

fn database_error(error: rusqlite::Error) -> String {
    format!("无法访问离线缓存索引。{error}")
}

fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    match File::open(path) {
        Ok(file) => Ok(Some(serde_json::from_reader(BufReader::new(file))?)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let mut file = NamedTempFile::new_in(path.parent().unwrap())?;
    serde_json::to_writer(&mut file, value)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write as _;

    let mut file = NamedTempFile::new_in(path.parent().unwrap())?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}
