mod disk;

#[cfg(any(not(feature = "test-roots"), test))]
use std::thread;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, VecDeque},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::SystemTime,
};

use app_core::{
    cache::{CacheStats, Key, Kind, ResponseCache},
    network::NetworkPrefs,
};

use self::disk::{Disk, Record};
pub(crate) use self::disk::{remove_directory, size as directory_size};

const MAX_HOT_BYTES: u64 = 64 * 1024 * 1024;
const ACCESS_BATCH: usize = 32;
const MAX_HOT_ENTRIES: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Slot {
    Public(Key),
    Private(Key),
}

impl Slot {
    fn key(self) -> Key {
        match self {
            Self::Public(key) | Self::Private(key) => key,
        }
    }
}

struct Entry {
    size: u64,
    expires: SystemTime,
    accessed: u64,
    on_disk: bool,
}

enum DiskState {
    Opening {
        discard_on_open: bool,
    },
    Attached {
        disk: Disk,
        path: PathBuf,
        pending_accesses: HashMap<Key, u64>,
    },
    Failed {
        path: PathBuf,
    },
}

struct State {
    entries: HashMap<Slot, Entry>,
    recency: BTreeMap<u64, Slot>,
    expirations: BTreeSet<(SystemTime, Slot)>,
    hot: BTreeMap<u64, Arc<[u8]>>,
    disk: DiskState,
    stats: CacheStats,
    generation: u64,
    latest_access: u64,
    persist_enabled: bool,
}

impl State {
    fn new(max_bytes: u64) -> Self {
        Self {
            entries: HashMap::new(),
            recency: BTreeMap::new(),
            expirations: BTreeSet::new(),
            hot: BTreeMap::new(),
            disk: DiskState::Opening { discard_on_open: false },
            stats: CacheStats {
                image_bytes: 0,
                network_bytes: 0,
                memory_bytes: 0,
                disk_bytes: 0,
                max_bytes: max_bytes.min(NetworkPrefs::MAX_CACHE_BYTES),
            },
            generation: 0,
            latest_access: 0,
            persist_enabled: true,
        }
    }

    fn attach(&mut self, path: PathBuf, disk: Disk, records: VecDeque<Record>) {
        let discard = match &self.disk {
            DiskState::Opening { discard_on_open } => *discard_on_open,
            DiskState::Attached { .. } | DiskState::Failed { .. } => false,
        };
        let pending = self
            .hot
            .iter()
            .filter_map(|(&accessed, bytes)| {
                let slot = self.recency[&accessed];
                let Slot::Public(key) = slot else { return None };
                if key.kind != Kind::Image {
                    return None;
                }
                Some((key, Arc::clone(bytes), self.entries.get(&slot)?.expires))
            })
            .collect::<Vec<_>>();
        self.disk = DiskState::Attached { disk, path, pending_accesses: HashMap::new() };
        if discard {
            self.clear_disk();
        } else {
            for record in records {
                let slot = Slot::Public(record.key);
                self.take(slot);
                let accessed = (self.latest_access + 1).max(record.last_accessed);
                self.latest_access = accessed;
                self.insert(slot, record.size, record.expires, accessed, true);
            }
        }
        if !self.persist_enabled {
            while self.total_bytes() > self.stats.max_bytes && self.evict_hot() {}
        }
        for (key, bytes, expires) in pending {
            self.store(self.generation, key, bytes, expires);
        }
        self.trim();
    }

    fn attach_failed(&mut self, path: PathBuf) {
        let discard = match &self.disk {
            DiskState::Opening { discard_on_open } => *discard_on_open,
            DiskState::Attached { .. } | DiskState::Failed { .. } => false,
        };
        self.disk = DiskState::Failed { path };
        if discard {
            self.clear_disk();
        }
    }

    fn total_bytes(&self) -> u64 {
        self.stats.image_bytes + self.stats.network_bytes
    }

    fn kind_bytes(&mut self, kind: Kind) -> &mut u64 {
        match kind {
            Kind::Image => &mut self.stats.image_bytes,
            Kind::Network => &mut self.stats.network_bytes,
        }
    }

    fn slot(&self, key: Key) -> Slot {
        if self.persist_enabled {
            Slot::Public(key)
        } else {
            Slot::Private(key)
        }
    }

    fn next_access(&mut self) -> u64 {
        self.latest_access = (self.latest_access + 1).max(disk::timestamp(SystemTime::now()));
        self.latest_access
    }

    fn insert(&mut self, slot: Slot, size: u64, expires: SystemTime, accessed: u64, on_disk: bool) {
        self.entries.insert(slot, Entry { size, expires, accessed, on_disk });
        self.recency.insert(accessed, slot);
        self.expirations.insert((expires, slot));
        *self.kind_bytes(slot.key().kind) += size;
        if on_disk {
            self.stats.disk_bytes += size;
        }
    }

    fn take(&mut self, slot: Slot) -> Option<Entry> {
        let entry = self.entries.remove(&slot)?;
        self.recency.remove(&entry.accessed);
        self.expirations.remove(&(entry.expires, slot));
        self.drop_hot(entry.accessed);
        *self.kind_bytes(slot.key().kind) -= entry.size;
        if entry.on_disk {
            self.stats.disk_bytes -= entry.size;
            match &mut self.disk {
                DiskState::Attached { pending_accesses, .. } => {
                    pending_accesses.remove(&slot.key());
                }
                DiskState::Opening { .. } | DiskState::Failed { .. } => {}
            }
        }
        Some(entry)
    }

    fn remove(&mut self, slot: Slot) {
        if self.take(slot).is_some_and(|entry| entry.on_disk) {
            let failure = match &self.disk {
                DiskState::Attached { disk, .. } => disk.remove(slot.key()).err(),
                DiskState::Opening { .. } | DiskState::Failed { .. } => None,
            };
            if let Some(error) = failure {
                self.disk_failed("淘汰", error);
            }
        }
    }

    fn drop_hot(&mut self, accessed: u64) {
        if let Some(bytes) = self.hot.remove(&accessed) {
            self.stats.memory_bytes -= bytes.len() as u64;
        }
    }

    fn evict_hot(&mut self) -> bool {
        let Some((&accessed, _)) = self.hot.first_key_value() else {
            return false;
        };
        let slot = self.recency[&accessed];
        if self.entries[&slot].on_disk {
            self.drop_hot(accessed);
        } else {
            self.take(slot);
        }
        true
    }

    fn add_hot(&mut self, slot: Slot, bytes: Arc<[u8]>) {
        let limit = self.stats.max_bytes.min(MAX_HOT_BYTES);
        let size = bytes.len() as u64;
        if size > limit {
            return;
        }
        while (self.stats.memory_bytes + size > limit || self.hot.len() >= MAX_HOT_ENTRIES)
            && self.evict_hot()
        {}
        self.stats.memory_bytes += size;
        self.hot.insert(self.entries[&slot].accessed, bytes);
    }

    fn touch(&mut self, slot: Slot) {
        let accessed = self.next_access();
        if let Some(entry) = self.entries.get_mut(&slot) {
            if let Some(bytes) = self.hot.remove(&entry.accessed) {
                self.hot.insert(accessed, bytes);
            }
            self.recency.remove(&entry.accessed);
            entry.accessed = accessed;
            self.recency.insert(accessed, slot);
            if entry.on_disk {
                let flush = match &mut self.disk {
                    DiskState::Attached { pending_accesses, .. } => {
                        pending_accesses.insert(slot.key(), accessed);
                        pending_accesses.len() >= ACCESS_BATCH
                    }
                    DiskState::Opening { .. } | DiskState::Failed { .. } => false,
                };
                if flush {
                    self.flush_accesses();
                }
            }
        }
    }

    fn expire(&mut self, now: SystemTime) {
        while let Some(&(expires, slot)) = self.expirations.first() {
            if expires > now {
                break;
            }
            self.remove(slot);
        }
    }

    fn make_room(&mut self, size: u64) {
        while self.total_bytes() + size > self.stats.max_bytes {
            if self.persist_enabled {
                let Some((_, &slot)) = self.recency.first_key_value() else {
                    break;
                };
                self.remove(slot);
            } else if !self.evict_hot() {
                break;
            }
        }
    }

    fn trim(&mut self) {
        while self.total_bytes() > self.stats.max_bytes {
            let Some((_, &slot)) = self.recency.first_key_value() else {
                break;
            };
            self.remove(slot);
        }
        let hot_limit = self.stats.max_bytes.min(MAX_HOT_BYTES);
        while self.stats.memory_bytes > hot_limit && self.evict_hot() {}
    }

    fn flush_accesses(&mut self) {
        let failure = match &mut self.disk {
            DiskState::Attached { disk, pending_accesses, .. } => {
                let result = disk.touch(pending_accesses).err();
                pending_accesses.clear();
                result
            }
            DiskState::Opening { .. } | DiskState::Failed { .. } => None,
        };
        if let Some(error) = failure {
            self.disk_failed("更新访问时间", error);
        }
    }

    fn disk_failed(&mut self, operation: &str, error: io::Error) {
        report(operation, &error);
        self.disk =
            match std::mem::replace(&mut self.disk, DiskState::Opening { discard_on_open: false }) {
                DiskState::Attached { path, .. } | DiskState::Failed { path } => {
                    DiskState::Failed { path }
                }
                DiskState::Opening { discard_on_open } => DiskState::Opening { discard_on_open },
            };
        let mut cold = Vec::new();
        for (&slot, entry) in &mut self.entries {
            if !entry.on_disk {
                continue;
            }
            if self.hot.contains_key(&entry.accessed) {
                entry.on_disk = false;
            } else {
                cold.push(slot);
            }
        }
        for slot in cold {
            self.take(slot);
        }
        self.stats.disk_bytes = 0;
    }

    fn clear_disk(&mut self) {
        let failure = match &self.disk {
            DiskState::Attached { disk, .. } => match disk.clear() {
                Ok(()) => return,
                Err(error) => Some(error),
            },
            DiskState::Opening { .. } | DiskState::Failed { .. } => None,
        };
        if let Some(error) = failure {
            self.disk_failed("清空", error);
        }
        match &self.disk {
            DiskState::Failed { path } => {
                if let Err(error) = remove_directory(path) {
                    report("清理磁盘文件", &error);
                }
            }
            DiskState::Opening { .. } | DiskState::Attached { .. } => {}
        }
    }

    fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        match &mut self.disk {
            DiskState::Opening { discard_on_open } => *discard_on_open = true,
            DiskState::Attached { pending_accesses, .. } => pending_accesses.clear(),
            DiskState::Failed { .. } => {}
        }
        self.entries.clear();
        self.recency.clear();
        self.expirations.clear();
        self.hot.clear();
        self.stats.image_bytes = 0;
        self.stats.network_bytes = 0;
        self.stats.memory_bytes = 0;
        self.stats.disk_bytes = 0;
        self.clear_disk();
    }

    fn set_persist_enabled(&mut self, enabled: bool) {
        if self.persist_enabled != enabled {
            self.generation = self.generation.wrapping_add(1);
            self.persist_enabled = enabled;
            while self.evict_hot() {}
        }
    }

    fn lookup(&mut self, key: Key, now: SystemTime) -> Option<Arc<[u8]>> {
        let slot = self.slot(key);
        let entry = self.entries.get(&slot)?;
        if entry.expires <= now {
            self.remove(slot);
            return None;
        }
        if let Some(bytes) = self.hot.get(&entry.accessed) {
            let bytes = Arc::clone(bytes);
            self.touch(slot);
            return Some(bytes);
        }

        let result = match &self.disk {
            DiskState::Attached { disk, .. } => disk.get(key, entry.size),
            DiskState::Opening { .. } | DiskState::Failed { .. } => return None,
        };
        let bytes = match result {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                self.remove(slot);
                return None;
            }
            Err(error) => {
                self.disk_failed("读取", error);
                return None;
            }
        };
        self.add_hot(slot, Arc::clone(&bytes));
        self.touch(slot);
        Some(bytes)
    }

    fn store(&mut self, generation: u64, key: Key, bytes: Arc<[u8]>, expires: SystemTime) {
        let size = bytes.len() as u64;
        let now = SystemTime::now();
        if generation != self.generation || size == 0 || size > self.stats.max_bytes || expires <= now {
            return;
        }
        let has_disk = match &self.disk {
            DiskState::Attached { .. } => true,
            DiskState::Opening { .. } | DiskState::Failed { .. } => false,
        };
        let can_persist = self.persist_enabled && key.kind == Kind::Image && has_disk;
        let hot_limit = self.stats.max_bytes.min(MAX_HOT_BYTES);
        if !can_persist
            && (size > hot_limit
                || (!self.persist_enabled && size + self.stats.disk_bytes > self.stats.max_bytes))
        {
            return;
        }
        if self.persist_enabled {
            self.expire(now);
        }
        let slot = self.slot(key);
        self.remove(slot);
        self.make_room(size);
        let accessed = self.next_access();
        let mut on_disk = false;
        if can_persist {
            let record = Record { key, size, expires, last_accessed: accessed };
            let result = match &self.disk {
                DiskState::Attached { disk, .. } => Some(disk.put(&record, &bytes)),
                DiskState::Opening { .. } | DiskState::Failed { .. } => None,
            };
            match result {
                Some(Ok(())) => on_disk = true,
                Some(Err(error)) => self.disk_failed("写入", error),
                None => {}
            }
        }
        if size <= hot_limit || on_disk {
            self.insert(slot, size, expires, accessed, on_disk);
            if size <= hot_limit {
                self.add_hot(slot, bytes);
            }
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.flush_accesses();
    }
}

pub struct Cache(Mutex<State>);

impl Cache {
    fn new(max_bytes: u64) -> Self {
        Self(Mutex::new(State::new(max_bytes)))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|error| {
            let mut state = error.into_inner();
            state.clear();
            self.0.clear_poison();
            state
        })
    }

    fn attach_disk(&self, path: &Path, max_bytes: u64) -> io::Result<()> {
        let disk = Disk::open(path, max_bytes.min(NetworkPrefs::MAX_CACHE_BYTES));
        let mut state = self.lock();
        match disk {
            Ok((disk, records)) => {
                state.attach(path.to_path_buf(), disk, records);
                Ok(())
            }
            Err(error) => {
                state.attach_failed(path.to_path_buf());
                Err(error)
            }
        }
    }

    #[cfg(test)]
    fn open(path: &Path, max_bytes: u64) -> io::Result<Self> {
        let cache = Self::new(max_bytes);
        cache.attach_disk(path, max_bytes)?;
        Ok(cache)
    }

    pub fn open_or_memory(max_bytes: u64) -> Arc<dyn ResponseCache> {
        let cache = Arc::new(Self::new(max_bytes));
        let path = match crate::paths::http_cache_dir() {
            Ok(path) => path,
            Err(error) => {
                report("初始化", &io::Error::other(error));
                return cache;
            }
        };
        #[cfg(feature = "test-roots")]
        {
            if let Err(error) = cache.attach_disk(&path, max_bytes) {
                report("初始化", &error);
            }
        }
        #[cfg(not(feature = "test-roots"))]
        {
            let pending = cache.clone();
            if let Err(error) = thread::Builder::new().name("http-cache-open".into()).spawn(move || {
                if let Err(error) = pending.attach_disk(&path, max_bytes) {
                    report("初始化", &error);
                }
            }) {
                report("初始化", &error);
            }
        }
        cache
    }
}

impl ResponseCache for Cache {
    fn release_disk_backed(&self) {
        let mut state = self.lock();
        let State { entries, recency, hot, stats, .. } = &mut *state;
        hot.retain(|accessed, bytes| {
            if entries[&recency[accessed]].on_disk {
                stats.memory_bytes -= bytes.len() as u64;
                return false;
            }
            true
        });
    }

    fn stats(&self) -> CacheStats {
        self.lock().stats
    }

    fn generation(&self) -> u64 {
        self.lock().generation
    }

    fn clear(&self) {
        self.lock().clear();
    }

    fn set_max_bytes(&self, max_bytes: u64) {
        let mut state = self.lock();
        state.stats.max_bytes = max_bytes.min(NetworkPrefs::MAX_CACHE_BYTES);
        if state.stats.max_bytes == 0 {
            state.clear();
        } else {
            state.trim();
        }
    }

    fn set_persist_enabled(&self, enabled: bool) {
        self.lock().set_persist_enabled(enabled);
    }

    fn lookup(&self, key: Key) -> (u64, Option<Arc<[u8]>>) {
        let mut state = self.lock();
        (state.generation, state.lookup(key, SystemTime::now()))
    }

    fn store(&self, generation: u64, key: Key, bytes: Arc<[u8]>, expires: SystemTime) {
        self.lock().store(generation, key, bytes, expires);
    }
}

fn report(operation: &str, error: &io::Error) {
    let sqlite = error
        .get_ref()
        .and_then(|error| error.downcast_ref::<rusqlite::Error>())
        .and_then(rusqlite::Error::sqlite_error_code);
    let detail = match sqlite {
        Some(code) => format!("SQLite {code:?}"),
        None => format!("{:?}", error.kind()),
    };
    crate::error_log::record(&format!("HTTP 缓存{operation}失败，使用内存缓存"), &detail);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::Barrier, time::Duration};

    fn image(id: u8) -> Key {
        Key::new(Kind::Image, [id; 32])
    }

    fn network() -> Key {
        Key::new(Kind::Network, [1; 32])
    }

    fn expiry() -> SystemTime {
        SystemTime::now() + Duration::from_secs(60)
    }

    fn store(cache: &dyn ResponseCache, key: Key, bytes: &[u8]) {
        cache.store(cache.generation(), key, Arc::from(bytes), expiry());
    }

    fn blob(cache: &Cache, key: Key) -> std::path::PathBuf {
        match &cache.lock().disk {
            DiskState::Attached { disk, .. } => disk.path(key),
            DiskState::Opening { .. } | DiskState::Failed { .. } => panic!("disk not attached"),
        }
    }

    fn pending_access_count(cache: &Cache) -> usize {
        match &cache.lock().disk {
            DiskState::Attached { pending_accesses, .. } => pending_accesses.len(),
            DiskState::Opening { .. } | DiskState::Failed { .. } => 0,
        }
    }

    #[test]
    fn hot_hits_share_the_response_and_update_eviction_order() {
        let cache = Cache::new(8);
        let bytes = Arc::<[u8]>::from(b"abcd".as_slice());
        cache.store(cache.generation(), image(1), bytes.clone(), expiry());
        store(&cache, image(2), b"efgh");
        assert!(Arc::ptr_eq(&cache.lookup(image(1)).1.unwrap(), &bytes));
        store(&cache, image(3), b"ijkl");
        assert!(cache.lookup(image(2)).1.is_none());
        assert!(Arc::ptr_eq(&cache.lookup(image(1)).1.unwrap(), &bytes));
    }

    #[test]
    fn disk_reads_batch_distinct_accesses_and_flush_the_tail_on_close() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 128).unwrap();
        for id in 0..ACCESS_BATCH as u8 {
            store(&cache, image(id), b"x");
        }
        drop(cache);
        let cache = Cache::open(dir.path(), 128).unwrap();
        for id in 0..ACCESS_BATCH as u8 {
            assert!(cache.lookup(image(id)).1.is_some());
            assert_eq!(pending_access_count(&cache), (id as usize + 1) % ACCESS_BATCH);
        }
        cache.lookup(image(0));
        cache.lookup(image(0));
        assert_eq!(pending_access_count(&cache), 1);
        drop(cache);
        let cache = Cache::open(dir.path(), 1).unwrap();
        assert!(cache.lookup(image(0)).1.is_some());
    }

    #[test]
    fn releasing_disk_backed_images_keeps_the_index_and_memory_only_responses() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 32).unwrap();
        store(&cache, image(1), b"picture");
        store(&cache, network(), b"network");
        let generation = cache.generation();
        cache.release_disk_backed();
        assert_eq!(cache.generation(), generation);
        assert_eq!(cache.stats().disk_bytes, 7);
        assert_eq!(cache.stats().memory_bytes, 7);
        assert_eq!(cache.lookup(network()).1.as_deref(), Some(b"network".as_slice()));
        assert_eq!(cache.lookup(image(1)).1.as_deref(), Some(b"picture".as_slice()));
        assert_eq!(cache.stats().memory_bytes, 14);
    }

    #[test]
    fn images_survive_reopen_and_fill_the_hot_cache_but_network_responses_do_not() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 32).unwrap();
        store(&cache, image(1), b"picture");
        store(&cache, network(), b"network");
        assert_eq!(cache.stats().disk_bytes, 7);
        assert_eq!(cache.stats().memory_bytes, 14);
        assert_eq!(cache.stats().image_bytes + cache.stats().network_bytes, 14);
        drop(cache);

        let cache = Cache::open(dir.path(), 32).unwrap();
        assert_eq!(cache.stats().disk_bytes, 7);
        assert_eq!(cache.stats().memory_bytes, 0);
        assert!(cache.lookup(network()).1.is_none());
        assert_eq!(cache.lookup(image(1)).1.as_deref(), Some(b"picture".as_slice()));
        assert_eq!(cache.stats().memory_bytes, 7);
        assert_eq!(cache.stats().image_bytes, 7);
    }

    #[test]
    fn startup_removes_expired_entries_and_orphan_blobs() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 32).unwrap();
        store(&cache, image(1), b"expired");
        store(&cache, image(2), b"valid");
        let expired = blob(&cache, image(1));
        let orphan = expired.with_file_name("orphan");
        fs::write(&orphan, b"orphan").unwrap();
        drop(cache);
        let index = rusqlite::Connection::open(dir.path().join("index.sqlite3")).unwrap();
        index
            .execute("UPDATE entries SET expires_at = 1 WHERE key = ?1", [image(1).digest()])
            .unwrap();
        drop(index);

        let cache = Cache::open(dir.path(), 32).unwrap();
        assert!(cache.lookup(image(1)).1.is_none());
        assert!(cache.lookup(image(2)).1.is_some());
        assert_eq!(cache.stats().disk_bytes, 5);
        assert!(!expired.exists());
        assert!(!orphan.exists());
    }

    #[test]
    fn lookup_removes_an_expired_disk_entry_and_rejects_expired_stores() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 32).unwrap();
        let expired = blob(&cache, image(1));
        let expires = expiry();
        cache.store(cache.generation(), image(1), Arc::from(b"picture".as_slice()), expires);
        assert!(cache.lock().lookup(image(1), expires).is_none());
        assert!(!expired.exists());
        cache.store(
            cache.generation(),
            image(2),
            Arc::from(b"expired".as_slice()),
            SystemTime::UNIX_EPOCH,
        );
        assert_eq!(cache.stats().disk_bytes, 0);
        assert_eq!(cache.stats().memory_bytes, 0);
    }

    #[test]
    fn disk_lru_respects_hot_accesses_and_shrinking_removes_blobs_and_hot_copies() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 8).unwrap();
        store(&cache, image(1), b"aaaa");
        store(&cache, image(2), b"bbbb");
        cache.lookup(image(1));
        store(&cache, image(3), b"cccc");
        assert!(!blob(&cache, image(2)).exists());
        assert!(cache.lookup(image(2)).1.is_none());
        assert_eq!(cache.stats().disk_bytes, 8);
        assert_eq!(cache.stats().image_bytes, 8);

        cache.lookup(image(1));
        cache.set_max_bytes(4);
        assert!(!blob(&cache, image(3)).exists());
        assert!(cache.lookup(image(3)).1.is_none());
        assert!(cache.lookup(image(1)).1.is_some());
        assert_eq!(
            cache.stats(),
            CacheStats {
                image_bytes: 4,
                network_bytes: 0,
                memory_bytes: 4,
                disk_bytes: 4,
                max_bytes: 4
            }
        );
    }

    #[test]
    fn startup_lru_uses_access_order_from_the_previous_process() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 8).unwrap();
        store(&cache, image(1), b"aaaa");
        store(&cache, image(2), b"bbbb");
        cache.lookup(image(1));
        let evicted = blob(&cache, image(2));
        drop(cache);

        let cache = Cache::open(dir.path(), 4).unwrap();
        assert!(!evicted.exists());
        assert!(cache.lookup(image(1)).1.is_some());
        assert_eq!(cache.stats().disk_bytes, 4);
    }

    #[test]
    fn concurrent_clear_invalidates_requests_that_already_missed() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 32).unwrap();
        store(&cache, image(2), b"old");
        let ready = Barrier::new(2);
        let cleared = Barrier::new(2);
        thread::scope(|scope| {
            scope.spawn(|| {
                let (generation, hit) = cache.lookup(image(1));
                assert!(hit.is_none());
                ready.wait();
                cleared.wait();
                cache.store(generation, image(1), Arc::from(b"stale".as_slice()), expiry());
            });
            ready.wait();
            cache.clear();
            cleared.wait();
        });
        assert_eq!(cache.stats().disk_bytes, 0);
        assert!(cache.lookup(image(1)).1.is_none());
        assert!(!blob(&cache, image(2)).exists());
        drop(cache);
        let cache = Cache::open(dir.path(), 32).unwrap();
        assert!(cache.lookup(image(1)).1.is_none());
        assert!(cache.lookup(image(2)).1.is_none());
    }

    #[test]
    fn clear_during_initialization_cannot_resurrect_old_blobs() {
        let dir = tempfile::tempdir().unwrap();
        let previous = Cache::open(dir.path(), 32).unwrap();
        store(&previous, image(1), b"old");
        let path = blob(&previous, image(1));
        drop(previous);
        let pending = Cache::new(32);
        let (disk, records) = Disk::open(dir.path(), 32).unwrap();
        pending.clear();
        pending.lock().attach(dir.path().to_path_buf(), disk, records);
        assert!(!path.exists());
        assert!(pending.lookup(image(1)).1.is_none());
        assert_eq!(pending.stats().disk_bytes, 0);
        store(&pending, image(2), b"after-clear");
        assert!(blob(&pending, image(2)).is_file());
        assert_eq!(pending.stats().disk_bytes, 11);
    }

    #[test]
    fn public_images_fetched_during_initialization_are_persisted_once_disk_is_ready() {
        let dir = tempfile::tempdir().unwrap();
        let pending = Cache::new(32);
        store(&pending, image(1), b"image");
        store(&pending, network(), b"network");
        pending.attach_disk(dir.path(), 32).unwrap();
        assert_eq!(pending.stats().disk_bytes, 5);
        drop(pending);
        let cache = Cache::open(dir.path(), 32).unwrap();
        assert!(cache.lookup(image(1)).1.is_some());
        assert!(cache.lookup(network()).1.is_none());
    }

    #[test]
    fn zero_disables_both_tiers_and_invalidates_writes_even_after_reenabling() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 32).unwrap();
        store(&cache, image(1), b"image");
        store(&cache, network(), b"network");
        let stale = cache.generation();
        let path = blob(&cache, image(1));
        cache.set_max_bytes(0);
        assert!(!path.exists());
        store(&cache, image(2), b"disabled");
        store(&cache, network(), b"disabled");
        assert_eq!(
            cache.stats(),
            CacheStats {
                image_bytes: 0,
                network_bytes: 0,
                memory_bytes: 0,
                disk_bytes: 0,
                max_bytes: 0
            }
        );
        cache.set_max_bytes(32);
        cache.store(stale, image(1), Arc::from(b"stale".as_slice()), expiry());
        assert!(cache.lookup(image(1)).1.is_none());
        store(&cache, image(1), b"fresh");
        assert!(path.is_file());
    }

    #[test]
    fn incognito_writes_are_memory_only_and_isolated_across_mode_switches() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 32).unwrap();
        store(&cache, image(1), b"public");
        let public_request = cache.generation();
        cache.set_persist_enabled(false);
        assert!(cache.lookup(image(1)).1.is_none());
        cache.store(public_request, image(3), Arc::from(b"stale".as_slice()), expiry());
        assert!(cache.lookup(image(3)).1.is_none());
        let private_request = cache.generation();
        store(&cache, image(1), b"private");
        store(&cache, image(2), b"private");
        assert_eq!(cache.lookup(image(1)).1.as_deref(), Some(b"private".as_slice()));
        assert_eq!(cache.stats().memory_bytes, 14);
        assert_eq!(cache.stats().disk_bytes, 6);
        assert!(!blob(&cache, image(2)).exists());

        cache.set_persist_enabled(true);
        cache.store(private_request, image(2), Arc::from(b"late private".as_slice()), expiry());
        assert!(cache.lookup(image(2)).1.is_none());
        assert_eq!(cache.lookup(image(1)).1.as_deref(), Some(b"public".as_slice()));
        drop(cache);
        let cache = Cache::open(dir.path(), 32).unwrap();
        assert_eq!(cache.lookup(image(1)).1.as_deref(), Some(b"public".as_slice()));
        assert!(cache.lookup(image(2)).1.is_none());
    }

    #[test]
    fn missing_blobs_are_removed_and_can_be_refetched() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 32).unwrap();
        store(&cache, image(1), b"picture");
        store(&cache, image(2), b"picture");
        let missing_on_open = blob(&cache, image(1));
        let missing_on_read = blob(&cache, image(2));
        drop(cache);
        fs::remove_file(missing_on_open).unwrap();

        let cache = Cache::open(dir.path(), 32).unwrap();
        assert!(cache.lookup(image(1)).1.is_none());
        assert_eq!(cache.stats().disk_bytes, 7);
        fs::remove_file(missing_on_read).unwrap();
        assert!(cache.lookup(image(2)).1.is_none());
        assert_eq!(cache.stats().disk_bytes, 0);
        store(&cache, image(2), b"refetched");
        assert_eq!(cache.lookup(image(2)).1.as_deref(), Some(b"refetched".as_slice()));
    }

    #[test]
    fn corrupt_index_is_rebuilt_without_retaining_orphan_blobs() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 32).unwrap();
        store(&cache, image(1), b"picture");
        let orphan = blob(&cache, image(1));
        drop(cache);
        fs::write(dir.path().join("index.sqlite3"), b"not a database").unwrap();

        let cache = Cache::open(dir.path(), 32).unwrap();
        assert_eq!(cache.stats().disk_bytes, 0);
        assert!(cache.lookup(image(1)).1.is_none());
        assert!(!orphan.exists());
        store(&cache, image(2), b"fresh");
        drop(cache);
        let cache = Cache::open(dir.path(), 32).unwrap();
        assert!(cache.lookup(image(2)).1.is_some());
    }

    #[test]
    fn poisoned_memory_cache_resets_and_rejects_in_flight_writes() {
        let cache = Cache::new(16);
        store(&cache, image(1), b"image");
        store(&cache, network(), b"network");
        let generation = cache.generation();

        assert!(
            std::panic::catch_unwind(|| {
                let _guard = cache.0.lock().unwrap();
                panic!("poison cache state");
            })
            .is_err()
        );

        cache.store(generation, network(), Arc::from(b"stale".as_slice()), expiry());
        assert_eq!(cache.stats().memory_bytes, 0);
        assert!(cache.lookup(image(1)).1.is_none());
        assert!(cache.lookup(network()).1.is_none());
        store(&cache, network(), b"fresh");
        assert_eq!(cache.lookup(network()).1.as_deref(), Some(b"fresh".as_slice()));
    }

    #[test]
    fn memory_cache_evicts_across_kinds() {
        let cache = Cache::new(8);
        store(&cache, image(1), b"image");
        store(&cache, network(), b"network");
        assert_eq!(cache.stats().image_bytes, 0);
        assert_eq!(cache.stats().network_bytes, 7);
        assert!(cache.lookup(image(1)).1.is_none());
    }

    #[test]
    fn unavailable_disk_does_not_disable_the_memory_cache() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let cache = Cache::new(16);
        assert!(cache.attach_disk(file.path(), 16).is_err());
        store(&cache, image(1), b"picture");
        assert_eq!(cache.lookup(image(1)).1.as_deref(), Some(b"picture".as_slice()));
        assert_eq!(cache.stats().memory_bytes, 7);
        assert_eq!(cache.stats().disk_bytes, 0);
    }

    fn sqlite_entry_count(root: &Path) -> usize {
        let conn = rusqlite::Connection::open(root.join("index.sqlite3")).unwrap();
        conn.query_row("SELECT count(*) FROM entries", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn non_corruption_open_error_preserves_existing_blobs() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("index.sqlite3")).unwrap();
        let sentinel = dir.path().join("blobs/ab/sentinel");
        fs::create_dir_all(sentinel.parent().unwrap()).unwrap();
        fs::write(&sentinel, b"keep").unwrap();

        assert!(Disk::open(dir.path(), 64).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"keep");
    }

    #[test]
    fn reconcile_evicts_isolated_causes_cumulative_lru_and_deletes_obsolete_rows() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 12).unwrap();
        store(&cache, image(1), b"aaaa");
        store(&cache, image(2), b"bbbb");
        store(&cache, image(3), b"cccc");
        let blob1 = blob(&cache, image(1));
        drop(cache);

        let exact = Cache::open(dir.path(), 12).unwrap();
        assert_eq!(exact.stats().disk_bytes, 12);
        assert_eq!(sqlite_entry_count(dir.path()), 3);
        drop(exact);

        let (disk, records) = Disk::open(dir.path(), 9).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records.iter().map(|record| record.size).sum::<u64>(), 8);
        assert_eq!(sqlite_entry_count(dir.path()), 2);
        assert!(!blob1.exists());
        drop(disk);

        let shrunk = Cache::open(dir.path(), 9).unwrap();
        assert_eq!(shrunk.stats().disk_bytes, 8);
        assert_eq!(sqlite_entry_count(dir.path()), 2);
        assert!(!blob1.exists());
        assert!(shrunk.lookup(image(1)).1.is_none());
        assert_eq!(shrunk.lookup(image(2)).1.as_deref(), Some(b"bbbb".as_slice()));
        assert_eq!(shrunk.lookup(image(3)).1.as_deref(), Some(b"cccc".as_slice()));
        drop(shrunk);

        let oversized_dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(oversized_dir.path(), 32).unwrap();
        store(&cache, image(1), b"0123456789");
        let blob_big = blob(&cache, image(1));
        drop(cache);
        let cache = Cache::open(oversized_dir.path(), 8).unwrap();
        assert_eq!(cache.stats().disk_bytes, 0);
        assert_eq!(sqlite_entry_count(oversized_dir.path()), 0);
        assert!(!blob_big.exists());
        drop(cache);

        let expired_dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(expired_dir.path(), 32).unwrap();
        store(&cache, image(1), b"abcd");
        let blob_exp = blob(&cache, image(1));
        drop(cache);
        let conn = rusqlite::Connection::open(expired_dir.path().join("index.sqlite3")).unwrap();
        conn.execute("UPDATE entries SET expires_at = 1 WHERE key = ?1", [image(1).digest()])
            .unwrap();
        drop(conn);
        let cache = Cache::open(expired_dir.path(), 32).unwrap();
        assert_eq!(cache.stats().disk_bytes, 0);
        assert_eq!(sqlite_entry_count(expired_dir.path()), 0);
        assert!(!blob_exp.exists());
        drop(cache);

        let corrupt_dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(corrupt_dir.path(), 32).unwrap();
        store(&cache, image(1), b"abcd");
        store(&cache, image(2), b"efgh");
        store(&cache, image(3), b"ijkl");
        let truncated = blob(&cache, image(1));
        let extended = blob(&cache, image(2));
        let missing = blob(&cache, image(3));
        drop(cache);
        fs::write(&truncated, b"ab").unwrap();
        fs::write(&extended, b"efghX").unwrap();
        fs::remove_file(&missing).unwrap();
        let cache = Cache::open(corrupt_dir.path(), 32).unwrap();
        assert_eq!(cache.stats().disk_bytes, 0);
        assert_eq!(sqlite_entry_count(corrupt_dir.path()), 0);
        assert!(!truncated.exists());
        assert!(!extended.exists());
    }

    #[test]
    fn tampered_and_symlinked_blobs_are_rejected_on_read_and_reconcile() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 64).unwrap();
        store(&cache, image(1), b"abcd");
        store(&cache, image(2), b"efgh");
        store(&cache, image(3), b"ijkl");
        store(&cache, image(4), b"mnop");
        let path1 = blob(&cache, image(1));
        let path2 = blob(&cache, image(2));
        let path3 = blob(&cache, image(3));
        let path4 = blob(&cache, image(4));
        cache.release_disk_backed();

        fs::write(&path1, b"ab").unwrap();
        assert!(cache.lookup(image(1)).1.is_none());

        fs::write(&path2, b"efghX").unwrap();
        assert!(cache.lookup(image(2)).1.is_none());

        #[cfg(unix)]
        {
            let target = path4.parent().unwrap().join("xxxx");
            fs::write(&target, b"evil").unwrap();
            fs::remove_file(&path4).unwrap();
            std::os::unix::fs::symlink("xxxx", &path4).unwrap();
            assert!(cache.lookup(image(4)).1.is_none());
        }

        fs::remove_file(&path3).unwrap();
        fs::create_dir(&path3).unwrap();
        assert!(cache.lookup(image(3)).1.is_none());
        drop(cache);

        #[cfg(unix)]
        {
            let symlink_dir = tempfile::tempdir().unwrap();
            let cache = Cache::open(symlink_dir.path(), 64).unwrap();
            store(&cache, image(5), b"qrst");
            let path5 = blob(&cache, image(5));
            drop(cache);
            let target5 = path5.parent().unwrap().join("yyyy");
            fs::write(&target5, b"evil").unwrap();
            fs::remove_file(&path5).unwrap();
            std::os::unix::fs::symlink("yyyy", &path5).unwrap();
            let reopened = Cache::open(symlink_dir.path(), 64).unwrap();
            assert!(reopened.lookup(image(5)).1.is_none());
            assert_eq!(sqlite_entry_count(symlink_dir.path()), 0);
        }
    }

    #[test]
    fn visit_blobs_ignores_non_bucket_directories_and_files() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path(), 64).unwrap();
        store(&cache, image(1), b"abcd");
        let baseline = directory_size(dir.path()).unwrap();

        let decoys = [
            dir.path().join("blobs/zz/keep"),
            dir.path().join("blobs/AB/keep"),
            dir.path().join("blobs/cafe/keep"),
            dir.path().join("blobs/a/keep"),
        ];
        for decoy in &decoys {
            fs::create_dir_all(decoy.parent().unwrap()).unwrap();
            fs::write(decoy, vec![b'z'; 100]).unwrap();
        }
        assert_eq!(directory_size(dir.path()).unwrap(), baseline);

        cache.clear();
        for decoy in &decoys {
            assert!(decoy.is_file());
        }
        drop(cache);

        let reopened = Cache::open(dir.path(), 64).unwrap();
        for decoy in &decoys {
            assert!(decoy.is_file());
        }
        drop(reopened);

        remove_directory(dir.path()).unwrap();
        for decoy in &decoys {
            assert!(decoy.is_file());
        }
    }

    #[test]
    fn missing_and_symlinked_roots_are_handled_without_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does-not-exist");
        assert_eq!(directory_size(&missing).unwrap(), 0);
        remove_directory(&missing).unwrap();

        #[cfg(unix)]
        {
            let target = dir.path().join("real-target");
            let sentinel = target.join("blobs/ab/sentinel");
            fs::create_dir_all(sentinel.parent().unwrap()).unwrap();
            fs::write(&sentinel, b"precious").unwrap();
            let link_root = dir.path().join("link-root");
            std::os::unix::fs::symlink(&target, &link_root).unwrap();

            assert_eq!(directory_size(&link_root).unwrap(), 0);
            remove_directory(&link_root).unwrap();
            assert_eq!(fs::read(&sentinel).unwrap(), b"precious");

            let cache_root = dir.path().join("cache-root");
            fs::create_dir_all(&cache_root).unwrap();
            let outside = dir.path().join("outside-blobs");
            let outside_sentinel = outside.join("ab/sentinel");
            fs::create_dir_all(outside_sentinel.parent().unwrap()).unwrap();
            fs::write(&outside_sentinel, b"precious").unwrap();
            std::os::unix::fs::symlink(&outside, cache_root.join("blobs")).unwrap();

            remove_directory(&cache_root).unwrap();
            assert_eq!(fs::read(&outside_sentinel).unwrap(), b"precious");
        }
    }

    mod property_tests {
        use std::collections::BTreeMap;

        use proptest::prelude::*;

        use super::*;

        #[derive(Clone, Copy, Debug)]
        enum KindChoice {
            Image,
            Network,
        }

        impl KindChoice {
            fn into_kind(self) -> Kind {
                match self {
                    Self::Image => Kind::Image,
                    Self::Network => Kind::Network,
                }
            }
        }

        #[derive(Clone, Debug)]
        enum CacheOp {
            Store {
                id: u8,
                kind: KindChoice,
                len: usize,
                stale_gen: bool,
                expired: bool,
                tag: u8,
            },
            Lookup {
                id: u8,
                kind: KindChoice,
            },
            SetMaxBytes(u64),
            SetPersistEnabled(bool),
            ReleaseDiskBacked,
            Clear,
            Reopen {
                max_bytes: Option<u64>,
            },
        }

        fn kind_strategy() -> impl Strategy<Value = KindChoice> {
            prop_oneof![Just(KindChoice::Image), Just(KindChoice::Network)]
        }

        fn cache_op_strategy(include_reopen: bool) -> impl Strategy<Value = CacheOp> {
            let store =
                (
                    0u8..8,
                    kind_strategy(),
                    0usize..=48,
                    any::<bool>(),
                    prop_oneof![4 => Just(false), 1 => Just(true)],
                    any::<u8>(),
                )
                    .prop_map(|(id, kind, len, stale_gen, expired, tag)| {
                        CacheOp::Store { id, kind, len, stale_gen, expired, tag }
                    });
            let lookup = (0u8..8, kind_strategy()).prop_map(|(id, kind)| CacheOp::Lookup { id, kind });
            if include_reopen {
                prop_oneof![
                    6 => store,
                    5 => lookup,
                    2 => (0u64..=96).prop_map(CacheOp::SetMaxBytes),
                    2 => any::<bool>().prop_map(CacheOp::SetPersistEnabled),
                    1 => Just(CacheOp::ReleaseDiskBacked),
                    1 => Just(CacheOp::Clear),
                    2 => prop::option::of(0u64..=96).prop_map(|max_bytes| CacheOp::Reopen { max_bytes }),
                ]
                .boxed()
            } else {
                prop_oneof![
                    6 => store,
                    5 => lookup,
                    2 => (0u64..=96).prop_map(CacheOp::SetMaxBytes),
                    2 => any::<bool>().prop_map(CacheOp::SetPersistEnabled),
                    1 => Just(CacheOp::ReleaseDiskBacked),
                    1 => Just(CacheOp::Clear),
                ]
                .boxed()
            }
        }

        #[derive(Clone)]
        struct ModelEntry {
            bytes: Vec<u8>,
            accessed: u64,
            on_disk: bool,
            hot: bool,
        }

        struct CacheModel {
            entries: BTreeMap<Slot, ModelEntry>,
            max_bytes: u64,
            generation: u64,
            persist_enabled: bool,
            has_disk: bool,
            seq: u64,
        }

        impl CacheModel {
            fn new(max_bytes: u64, has_disk: bool) -> Self {
                Self {
                    entries: BTreeMap::new(),
                    max_bytes,
                    generation: 0,
                    persist_enabled: true,
                    has_disk,
                    seq: 0,
                }
            }

            fn next_seq(&mut self) -> u64 {
                self.seq += 1;
                self.seq
            }

            fn slot(&self, key: Key) -> Slot {
                if self.persist_enabled {
                    Slot::Public(key)
                } else {
                    Slot::Private(key)
                }
            }

            fn total_bytes(&self) -> u64 {
                self.entries.values().map(|e| e.bytes.len() as u64).sum()
            }

            fn disk_bytes(&self) -> u64 {
                self.entries
                    .values()
                    .filter(|e| e.on_disk)
                    .map(|e| e.bytes.len() as u64)
                    .sum()
            }

            fn memory_bytes(&self) -> u64 {
                self.entries
                    .values()
                    .filter(|e| e.hot)
                    .map(|e| e.bytes.len() as u64)
                    .sum()
            }

            fn oldest_slot(&self) -> Option<Slot> {
                self.entries.iter().min_by_key(|(_, e)| e.accessed).map(|(&s, _)| s)
            }

            fn oldest_hot_slot(&self) -> Option<Slot> {
                self.entries
                    .iter()
                    .filter(|(_, e)| e.hot)
                    .min_by_key(|(_, e)| e.accessed)
                    .map(|(&s, _)| s)
            }

            fn evict_hot(&mut self) -> bool {
                let Some(slot) = self.oldest_hot_slot() else {
                    return false;
                };
                if self.entries[&slot].on_disk {
                    self.entries.get_mut(&slot).unwrap().hot = false;
                } else {
                    self.entries.remove(&slot);
                }
                true
            }

            fn clear(&mut self) {
                self.generation = self.generation.wrapping_add(1);
                self.entries.clear();
            }

            fn set_max_bytes(&mut self, max_bytes: u64) {
                self.max_bytes = max_bytes;
                if max_bytes == 0 {
                    self.clear();
                } else {
                    while self.total_bytes() > self.max_bytes {
                        let Some(slot) = self.oldest_slot() else {
                            break;
                        };
                        self.entries.remove(&slot);
                    }
                    let hot_limit = self.max_bytes.min(MAX_HOT_BYTES);
                    while self.memory_bytes() > hot_limit && self.evict_hot() {}
                }
            }

            fn set_persist_enabled(&mut self, enabled: bool) {
                if self.persist_enabled != enabled {
                    self.generation = self.generation.wrapping_add(1);
                    self.persist_enabled = enabled;
                    while self.evict_hot() {}
                }
            }

            fn release_disk_backed(&mut self) {
                for entry in self.entries.values_mut() {
                    if entry.on_disk {
                        entry.hot = false;
                    }
                }
            }

            fn store(&mut self, generation: u64, key: Key, bytes: Vec<u8>, expired: bool) {
                let size = bytes.len() as u64;
                if generation != self.generation || size == 0 || size > self.max_bytes || expired {
                    return;
                }
                let can_persist = self.persist_enabled && key.kind == Kind::Image && self.has_disk;
                let hot_limit = self.max_bytes.min(MAX_HOT_BYTES);
                if !can_persist
                    && (size > hot_limit
                        || (!self.persist_enabled && size + self.disk_bytes() > self.max_bytes))
                {
                    return;
                }
                let slot = self.slot(key);
                self.entries.remove(&slot);
                while self.total_bytes() + size > self.max_bytes {
                    if self.persist_enabled {
                        let Some(oldest) = self.oldest_slot() else {
                            break;
                        };
                        self.entries.remove(&oldest);
                    } else if !self.evict_hot() {
                        break;
                    }
                }
                let accessed = self.next_seq();
                while self.memory_bytes() + size > hot_limit && self.evict_hot() {}
                self.entries.insert(
                    slot,
                    ModelEntry {
                        bytes,
                        accessed,
                        on_disk: can_persist,
                        hot: size <= hot_limit,
                    },
                );
            }

            fn lookup(&mut self, key: Key) -> Option<Vec<u8>> {
                let slot = self.slot(key);
                let existing = self.entries.get(&slot)?.clone();
                if !existing.hot {
                    if !self.has_disk || !existing.on_disk {
                        return None;
                    }
                    let size = existing.bytes.len() as u64;
                    let hot_limit = self.max_bytes.min(MAX_HOT_BYTES);
                    if size <= hot_limit {
                        while self.memory_bytes() + size > hot_limit && self.evict_hot() {}
                        self.entries.get_mut(&slot).unwrap().hot = true;
                    }
                }
                let accessed = self.next_seq();
                self.entries.get_mut(&slot).unwrap().accessed = accessed;
                Some(existing.bytes)
            }

            fn reopen(&mut self, new_max_bytes: u64) {
                let mut surviving: Vec<(u64, Slot, ModelEntry)> = self
                    .entries
                    .iter()
                    .filter(|(_, e)| e.on_disk && (e.bytes.len() as u64) <= new_max_bytes)
                    .map(|(&slot, e)| {
                        (
                            e.accessed,
                            slot,
                            ModelEntry {
                                bytes: e.bytes.clone(),
                                accessed: e.accessed,
                                on_disk: true,
                                hot: false,
                            },
                        )
                    })
                    .collect();
                surviving.sort_by_key(|(acc, slot, _)| (*acc, slot.key().digest()));
                let mut total: u64 = surviving.iter().map(|(_, _, e)| e.bytes.len() as u64).sum();
                let mut start = 0;
                while total > new_max_bytes && start < surviving.len() {
                    total -= surviving[start].2.bytes.len() as u64;
                    start += 1;
                }
                self.entries.clear();
                self.seq = 0;
                for (_, slot, mut entry) in surviving.into_iter().skip(start) {
                    entry.accessed = self.next_seq();
                    self.entries.insert(slot, entry);
                }
                self.max_bytes = new_max_bytes;
                self.generation = 0;
                self.persist_enabled = true;
            }
        }

        fn key_for(id: u8, kind: Kind) -> Key {
            Key::new(kind, [id; 32])
        }

        fn assert_white_box_and_model(
            cache: &Cache,
            model: &CacheModel,
            root: Option<&Path>,
        ) -> Result<(), TestCaseError> {
            let state = cache.lock();
            let stats = state.stats;

            prop_assert!(stats.image_bytes + stats.network_bytes <= stats.max_bytes);
            prop_assert!(stats.memory_bytes <= stats.max_bytes.min(MAX_HOT_BYTES));
            prop_assert!(stats.disk_bytes <= stats.image_bytes);
            prop_assert!(stats.image_bytes <= stats.max_bytes);
            if stats.max_bytes == 0 {
                prop_assert_eq!(stats.image_bytes, 0);
                prop_assert_eq!(stats.network_bytes, 0);
                prop_assert_eq!(stats.memory_bytes, 0);
                prop_assert_eq!(stats.disk_bytes, 0);
                prop_assert!(state.entries.is_empty());
            }

            prop_assert_eq!(state.entries.len(), state.recency.len());
            prop_assert_eq!(state.entries.len(), state.expirations.len());

            let mut image_sum = 0u64;
            let mut network_sum = 0u64;
            let mut disk_sum = 0u64;
            for (&slot, entry) in &state.entries {
                prop_assert!(state.recency.get(&entry.accessed) == Some(&slot));
                prop_assert!(state.expirations.contains(&(entry.expires, slot)));
                match slot.key().kind {
                    Kind::Image => image_sum += entry.size,
                    Kind::Network => network_sum += entry.size,
                }
                if entry.on_disk {
                    prop_assert!(matches!(slot, Slot::Public(k) if k.kind == Kind::Image));
                    disk_sum += entry.size;
                    if let DiskState::Attached { disk, .. } = &state.disk {
                        let path = disk.path(slot.key());
                        prop_assert!(path.is_file());
                        prop_assert_eq!(fs::metadata(&path).unwrap().len(), entry.size);
                    }
                }
            }
            let mut hot_sum = 0u64;
            for (&accessed, bytes) in &state.hot {
                let slot = state.recency.get(&accessed).copied();
                prop_assert!(slot.is_some());
                let entry = &state.entries[&slot.unwrap()];
                prop_assert_eq!(entry.size, bytes.len() as u64);
                hot_sum += bytes.len() as u64;
            }
            prop_assert_eq!(image_sum, stats.image_bytes);
            prop_assert_eq!(network_sum, stats.network_bytes);
            prop_assert_eq!(disk_sum, stats.disk_bytes);
            prop_assert_eq!(hot_sum, stats.memory_bytes);

            prop_assert_eq!(state.generation, model.generation);
            prop_assert_eq!(state.persist_enabled, model.persist_enabled);
            prop_assert_eq!(stats.max_bytes, model.max_bytes);
            prop_assert_eq!(stats.disk_bytes, model.disk_bytes());
            prop_assert_eq!(stats.memory_bytes, model.memory_bytes());
            prop_assert_eq!(stats.image_bytes + stats.network_bytes, model.total_bytes());
            prop_assert_eq!(state.entries.len(), model.entries.len());

            if let Some(root) = root {
                let on_disk_count = model.entries.values().filter(|e| e.on_disk).count();
                drop(state);
                prop_assert_eq!(sqlite_entry_count(root), on_disk_count);
            }
            Ok(())
        }

        fn run_ops(
            mut cache: Cache,
            mut model: CacheModel,
            ops: Vec<CacheOp>,
            root: Option<&Path>,
        ) -> Result<(), TestCaseError> {
            assert_white_box_and_model(&cache, &model, root)?;
            for op in ops {
                match op {
                    CacheOp::Store { id, kind, len, stale_gen, expired, tag } => {
                        let key = key_for(id, kind.into_kind());
                        let generation = if stale_gen {
                            cache.generation().wrapping_sub(1)
                        } else {
                            cache.generation()
                        };
                        let bytes = vec![tag; len];
                        let expires = if expired {
                            SystemTime::UNIX_EPOCH
                        } else {
                            SystemTime::now() + Duration::from_secs(3600)
                        };
                        cache.store(generation, key, Arc::from(bytes.as_slice()), expires);
                        model.store(generation, key, bytes, expired);
                    }
                    CacheOp::Lookup { id, kind } => {
                        let key = key_for(id, kind.into_kind());
                        let (generation, actual) = cache.lookup(key);
                        let expected = model.lookup(key);
                        prop_assert_eq!(generation, model.generation);
                        prop_assert_eq!(actual.as_deref(), expected.as_deref());
                    }
                    CacheOp::SetMaxBytes(max_bytes) => {
                        cache.set_max_bytes(max_bytes);
                        model.set_max_bytes(max_bytes);
                    }
                    CacheOp::SetPersistEnabled(enabled) => {
                        cache.set_persist_enabled(enabled);
                        model.set_persist_enabled(enabled);
                    }
                    CacheOp::ReleaseDiskBacked => {
                        cache.release_disk_backed();
                        model.release_disk_backed();
                    }
                    CacheOp::Clear => {
                        cache.clear();
                        model.clear();
                    }
                    CacheOp::Reopen { max_bytes } => {
                        if let Some(root) = root {
                            let next_max = max_bytes.unwrap_or(model.max_bytes);
                            drop(cache);
                            cache = Cache::open(root, next_max).unwrap();
                            model.reopen(next_max);
                            prop_assert_eq!(cache.stats().memory_bytes, 0);
                        }
                    }
                }
                assert_white_box_and_model(&cache, &model, root)?;
            }

            for kind in [Kind::Image, Kind::Network] {
                for id in 0u8..8 {
                    let key = key_for(id, kind);
                    let (_, actual) = cache.lookup(key);
                    let expected = model.lookup(key);
                    prop_assert_eq!(actual.as_deref(), expected.as_deref());
                }
            }
            assert_white_box_and_model(&cache, &model, root)?;
            Ok(())
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 64,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn memory_cache_stateful_model_matches_reference(
                initial_max in 0u64..=96,
                ops in prop::collection::vec(cache_op_strategy(false), 1..=30),
            ) {
                let cache = Cache::new(initial_max);
                let model = CacheModel::new(initial_max, false);
                run_ops(cache, model, ops, None)?;
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 28,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn disk_cache_stateful_model_matches_reference_across_reopens(
                initial_max in 0u64..=96,
                ops in prop::collection::vec(cache_op_strategy(true), 1..=25),
            ) {
                let dir = tempfile::tempdir().unwrap();
                let cache = Cache::open(dir.path(), initial_max).unwrap();
                let model = CacheModel::new(initial_max, true);
                run_ops(cache, model, ops, Some(dir.path()))?;
            }
        }
    }
}
