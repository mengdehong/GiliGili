use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use app_core::cache::{Key, Kind};
use rusqlite::{Connection, ErrorCode, params};
use tempfile::NamedTempFile;

const INDEX: &str = "index.sqlite3";
const BLOBS: &str = "blobs";
const LOCK: &str = "http-cache.lock";
const INDEX_SUFFIXES: [&str; 4] = ["", "-wal", "-shm", "-journal"];

pub(super) struct Record {
    pub key: Key,
    pub size: u64,
    pub expires: SystemTime,
    pub last_accessed: u64,
}

pub(super) struct Disk {
    connection: Connection,
    blobs: PathBuf,
    _lock: File,
}

impl Disk {
    pub(super) fn open(root: &Path, max_bytes: u64) -> io::Result<(Self, VecDeque<Record>)> {
        directory(root)?;
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(LOCK))?;
        lock.try_lock()?;
        let blobs = root.join(BLOBS);
        directory(&blobs)?;
        let connection = match open_index(root) {
            Err(error)
                if matches!(
                    error.sqlite_error_code(),
                    Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
                ) =>
            {
                sweep(&blobs, &HashSet::new())?;
                for suffix in INDEX_SUFFIXES {
                    remove_file(&root.join(format!("{INDEX}{suffix}")))?;
                }
                open_index(root).map_err(io::Error::other)?
            }
            result => result.map_err(io::Error::other)?,
        };
        let mut disk = Self {
            connection,
            blobs,
            _lock: lock,
        };
        let records = disk.reconcile(max_bytes)?;
        Ok((disk, records))
    }

    fn reconcile(&mut self, max_bytes: u64) -> io::Result<VecDeque<Record>> {
        let now = SystemTime::now();
        let mut retained = VecDeque::new();
        let mut obsolete = Vec::new();
        let mut total = 0u64;
        {
            let mut query = self
                .connection
                .prepare("SELECT key, size, expires_at, last_accessed FROM entries ORDER BY last_accessed, key")
                .map_err(io::Error::other)?;
            let records = query
                .query_map([], |row| {
                    let timestamp: i64 = row.get(2)?;
                    let expires = u64::try_from(timestamp)
                        .ok()
                        .and_then(|value| UNIX_EPOCH.checked_add(Duration::from_millis(value)))
                        .ok_or(rusqlite::Error::IntegralValueOutOfRange(2, timestamp))?;
                    Ok(Record {
                        key: Key::new(Kind::Image, row.get(0)?),
                        size: row.get(1)?,
                        expires,
                        last_accessed: row.get(3)?,
                    })
                })
                .map_err(io::Error::other)?;
            for record in records {
                let record = record.map_err(io::Error::other)?;
                if record.expires <= now
                    || record.size > max_bytes
                    || !blob_has_size(&self.path(record.key), record.size)?
                {
                    obsolete.push(record.key);
                } else {
                    total += record.size;
                    retained.push_back(record);
                }
            }
        }
        while total > max_bytes {
            let Some(record) = retained.pop_front() else {
                break;
            };
            total -= record.size;
            obsolete.push(record.key);
        }
        let files = retained
            .iter()
            .map(|record| self.path(record.key))
            .collect();
        sweep(&self.blobs, &files)?;
        if !obsolete.is_empty() {
            let transaction = self.connection.transaction().map_err(io::Error::other)?;
            {
                let mut delete = transaction
                    .prepare("DELETE FROM entries WHERE key = ?1")
                    .map_err(io::Error::other)?;
                for key in obsolete {
                    delete.execute([key.digest()]).map_err(io::Error::other)?;
                }
            }
            transaction.commit().map_err(io::Error::other)?;
        }
        Ok(retained)
    }

    pub(super) fn put(&self, record: &Record, bytes: &[u8]) -> io::Result<()> {
        let path = self.path(record.key);
        let bucket = path
            .parent()
            .ok_or_else(|| io::Error::other("missing blob bucket"))?;
        directory(&self.blobs)?;
        directory(bucket)?;
        let mut file = NamedTempFile::new_in(bucket)?;
        file.write_all(bytes)?;
        file.persist(&path).map_err(|error| error.error)?;
        let result = self.connection.execute(
            "INSERT INTO entries (key, kind, size, expires_at, last_accessed) VALUES (?1, 1, ?2, ?3, ?4)",
            params![
                record.key.digest(),
                record.size,
                timestamp(record.expires),
                record.last_accessed,
            ],
        );
        if let Err(error) = result {
            let _ = remove_file(&path);
            return Err(io::Error::other(error));
        }
        Ok(())
    }

    pub(super) fn get(&self, key: Key, size: u64) -> io::Result<Option<Arc<[u8]>>> {
        let path = self.path(key);
        if !is_directory(&self.blobs)? || !blob_has_size(&path, size)? {
            return Ok(None);
        }
        let mut bytes = Vec::with_capacity(size as usize);
        match File::open(path) {
            Ok(file) => file.take(size + 1).read_to_end(&mut bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        Ok((bytes.len() as u64 == size).then(|| Arc::from(bytes)))
    }

    pub(super) fn touch(&mut self, accesses: &HashMap<Key, u64>) -> io::Result<()> {
        if accesses.is_empty() {
            return Ok(());
        }
        let transaction = self.connection.transaction().map_err(io::Error::other)?;
        {
            let mut update = transaction
                .prepare("UPDATE entries SET last_accessed = ?1 WHERE key = ?2")
                .map_err(io::Error::other)?;
            for (&key, &accessed) in accesses {
                update
                    .execute(params![accessed, key.digest()])
                    .map_err(io::Error::other)?;
            }
        }
        transaction.commit().map_err(io::Error::other)
    }

    pub(super) fn remove(&self, key: Key) -> io::Result<()> {
        let path = self.path(key);
        if let Some(bucket) = path.parent()
            && is_directory(&self.blobs)?
            && is_directory(bucket)?
        {
            remove_file(&path)?;
        }
        self.connection
            .execute("DELETE FROM entries WHERE key = ?1", [key.digest()])
            .map_err(io::Error::other)?;
        Ok(())
    }

    pub(super) fn clear(&self) -> io::Result<()> {
        sweep(&self.blobs, &HashSet::new())?;
        self.connection
            .execute_batch("DELETE FROM entries; PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(io::Error::other)
    }

    pub(super) fn path(&self, key: Key) -> PathBuf {
        blob_path(&self.blobs, key)
    }
}

fn open_index(root: &Path) -> rusqlite::Result<Connection> {
    let connection = Connection::open(root.join(INDEX))?;
    connection.busy_timeout(Duration::ZERO)?;
    connection.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA secure_delete = ON;
         CREATE TABLE IF NOT EXISTS entries (
             key BLOB PRIMARY KEY CHECK(length(key) = 32),
             kind INTEGER NOT NULL CHECK(kind = 1),
             size INTEGER NOT NULL CHECK(size > 0),
             expires_at INTEGER NOT NULL CHECK(expires_at > 0),
             last_accessed INTEGER NOT NULL CHECK(last_accessed > 0)
         ) STRICT, WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS entries_access ON entries(last_accessed, key);",
    )?;
    Ok(connection)
}

pub(super) fn timestamp(time: SystemTime) -> u64 {
    let millis = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    millis.min(i64::MAX as u128) as u64
}

fn blob_path(blobs: &Path, key: Key) -> PathBuf {
    let mut name = String::with_capacity(64);
    for byte in key.digest() {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        name.push(char::from(HEX[usize::from(byte >> 4)]));
        name.push(char::from(HEX[usize::from(byte & 15)]));
    }
    blobs.join(&name[..2]).join(name.as_str())
}

fn directory(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    if !fs::symlink_metadata(path)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "redirected cache directory",
        ));
    }
    Ok(())
}

fn blob_has_size(path: &Path, size: u64) -> io::Result<bool> {
    let Some(bucket) = path.parent() else {
        return Ok(false);
    };
    if !is_directory(bucket)? {
        return Ok(false);
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(metadata.is_file() && metadata.len() == size),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn sweep(blobs: &Path, retained: &HashSet<PathBuf>) -> io::Result<()> {
    visit_blobs(
        blobs,
        |path| {
            if !retained.contains(path) {
                remove_file(path)?;
            }
            Ok(())
        },
        |_| Ok(()),
    )
}

fn visit_blobs(
    blobs: &Path,
    mut visit: impl FnMut(&Path) -> io::Result<()>,
    mut after_bucket: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<()> {
    if !is_directory(blobs)? {
        return Ok(());
    }
    for bucket in fs::read_dir(blobs)? {
        let bucket = bucket?;
        let name = bucket.file_name();
        if !name.to_str().is_some_and(|name| {
            name.len() == 2
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        }) {
            continue;
        }
        if !bucket.file_type()?.is_dir() {
            visit(&bucket.path())?;
            continue;
        }
        for entry in fs::read_dir(bucket.path())? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                visit(&entry.path())?;
            }
        }
        after_bucket(&bucket.path())?;
    }
    Ok(())
}

pub(crate) fn size(root: &Path) -> io::Result<u64> {
    let mut size = 0u64;
    visit_cache(
        root,
        |path| match fs::symlink_metadata(path) {
            Ok(metadata) => {
                if metadata.is_file() {
                    size = size.saturating_add(metadata.len());
                }
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        },
        |_| Ok(()),
    )?;
    Ok(size)
}

pub(crate) fn remove_directory(root: &Path) -> io::Result<()> {
    if !is_directory(root)? {
        return Ok(());
    }
    let lock = match File::options().write(true).open(root.join(LOCK)) {
        Ok(lock) => {
            lock.try_lock()?;
            Some(lock)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    visit_cache(root, remove_file, remove_empty_dir)?;
    drop(lock);
    remove_empty_dir(&root.join(BLOBS))?;
    remove_empty_dir(root)
}

fn visit_cache(
    root: &Path,
    mut visit: impl FnMut(&Path) -> io::Result<()>,
    after_bucket: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<()> {
    if !is_directory(root)? {
        return Ok(());
    }
    visit_blobs(&root.join(BLOBS), &mut visit, after_bucket)?;
    for suffix in INDEX_SUFFIXES {
        visit(&root.join(format!("{INDEX}{suffix}")))?;
    }
    visit(&root.join(LOCK))
}

fn is_directory(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(metadata.is_dir()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn remove_empty_dir(path: &Path) -> io::Result<()> {
    if !is_directory(path)? {
        return Ok(());
    }
    match fs::remove_dir(path) {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotFound
            ) =>
        {
            Ok(())
        }
        result => result,
    }
}

fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
