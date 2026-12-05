use std::{
    sync::{Arc, Mutex, MutexGuard},
    time::Instant,
};

use app_core::{
    cache::{CacheStats, Key, Kind, ResponseCache},
    network::NetworkPrefs,
};
use indexmap::IndexMap;

const MAX_ENTRIES: usize = 4096;

struct Entry {
    bytes: Arc<[u8]>,
    expires: Instant,
}

struct State {
    entries: IndexMap<Key, Entry>,
    stats: CacheStats,
    generation: u64,
}

impl State {
    fn clear(&mut self) {
        self.generation += 1;
        self.entries.clear();
        self.stats.image_bytes = 0;
        self.stats.network_bytes = 0;
    }

    fn bytes(&mut self, kind: Kind) -> &mut u64 {
        match kind {
            Kind::Image => &mut self.stats.image_bytes,
            Kind::Network => &mut self.stats.network_bytes,
        }
    }

    fn remove(&mut self, index: usize) {
        let (key, entry) = self
            .entries
            .shift_remove_index(index)
            .expect("cache entry index");
        *self.bytes(key.kind) -= entry.bytes.len() as u64;
    }

    fn prune(&mut self, incoming_bytes: u64, incoming_entries: usize) {
        while self.stats.image_bytes + self.stats.network_bytes + incoming_bytes
            > self.stats.max_bytes
            || self.entries.len() + incoming_entries > MAX_ENTRIES
        {
            self.remove(0);
        }
    }
}

pub struct MemoryCache(Mutex<State>);

impl MemoryCache {
    pub fn new(max_bytes: u64) -> Self {
        Self(Mutex::new(State {
            entries: IndexMap::new(),
            stats: CacheStats {
                image_bytes: 0,
                network_bytes: 0,
                max_bytes: max_bytes.min(NetworkPrefs::MAX_CACHE_BYTES),
            },
            generation: 0,
        }))
    }

    fn lock_state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|error| {
            let mut state = error.into_inner();
            state.clear();
            self.0.clear_poison();
            state
        })
    }
}

impl ResponseCache for MemoryCache {
    fn stats(&self) -> CacheStats {
        self.lock_state().stats
    }

    fn generation(&self) -> u64 {
        self.lock_state().generation
    }

    fn clear(&self) {
        self.lock_state().clear();
    }

    fn set_max_bytes(&self, max_bytes: u64) {
        let mut state = self.lock_state();
        state.stats.max_bytes = max_bytes.min(NetworkPrefs::MAX_CACHE_BYTES);
        state.prune(0, 0);
    }

    fn lookup(&self, key: Key) -> (u64, Option<Arc<[u8]>>) {
        let mut state = self.lock_state();
        let generation = state.generation;
        let Some((index, _, entry)) = state.entries.get_full(&key) else {
            return (generation, None);
        };
        if entry.expires <= Instant::now() {
            state.remove(index);
            return (generation, None);
        }
        let bytes = entry.bytes.clone();
        let last = state.entries.len() - 1;
        state.entries.move_index(index, last);
        (generation, Some(bytes))
    }

    fn store(&self, generation: u64, key: Key, bytes: &[u8], expires: Instant) {
        let mut state = self.lock_state();
        let size = bytes.len() as u64;
        if state.generation != generation
            || size == 0
            || size > state.stats.max_bytes
            || expires <= Instant::now()
        {
            return;
        }
        if let Some(index) = state.entries.get_index_of(&key) {
            state.remove(index);
        }
        state.prune(size, 1);
        state.entries.insert(
            key,
            Entry {
                bytes: Arc::from(bytes),
                expires,
            },
        );
        *state.bytes(key.kind) += size;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn poisoned_cache_resets_and_rejects_in_flight_writes() {
        let image = Key::new(Kind::Image, [0; 32]);
        let network = Key::new(Kind::Network, [0; 32]);
        let expires = Instant::now() + Duration::from_secs(60);
        let cache = MemoryCache::new(16);
        let generation = cache.generation();
        cache.store(generation, image, b"image", expires);
        cache.store(generation, network, b"network", expires);

        let result = std::panic::catch_unwind(|| {
            let _guard = cache.0.lock().unwrap();
            panic!("poison cache state");
        });
        assert!(result.is_err());

        cache.store(generation, network, b"stale", expires);
        assert_eq!(
            cache.stats(),
            CacheStats {
                image_bytes: 0,
                network_bytes: 0,
                max_bytes: 16,
            }
        );
        assert!(cache.lookup(image).1.is_none());
        let (recovered, bytes) = cache.lookup(network);
        assert_ne!(recovered, generation);
        assert!(bytes.is_none());

        cache.store(recovered, network, b"fresh", expires);
        assert_eq!(
            cache.lookup(network).1.as_deref(),
            Some(b"fresh".as_slice())
        );
    }

    #[test]
    fn evicts_across_kinds_and_rejects_pre_clear_writes() {
        let image = Key::new(Kind::Image, [0; 32]);
        let network = Key::new(Kind::Network, [0; 32]);
        let expires = Instant::now() + Duration::from_secs(60);
        let cache = MemoryCache::new(8);
        let (generation, _) = cache.lookup(image);
        cache.store(generation, image, b"image", expires);
        cache.store(generation, network, b"network", expires);
        assert_eq!(cache.stats().image_bytes, 0);
        assert_eq!(cache.stats().network_bytes, 7);
        assert!(cache.lookup(image).1.is_none());

        cache.clear();
        cache.store(generation, network, b"stale", expires);
        assert_eq!(cache.stats().network_bytes, 0);
        assert!(cache.lookup(network).1.is_none());
    }
}
