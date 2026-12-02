use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

use indexmap::IndexMap;
use reqwest::{blocking::Response, header};
use sha2::{Digest, Sha256};
use url::Url;

use super::NetworkPrefs;

const MAX_ENTRIES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheStats {
    pub image_bytes: u64,
    pub network_bytes: u64,
    pub max_bytes: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    Image,
    Network,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Key {
    kind: Kind,
    digest: [u8; 32],
}

impl Key {
    pub(super) fn new(kind: Kind, url: &Url, referer: &str) -> Self {
        let mut digest = Sha256::new();
        digest.update(url.as_str());
        digest.update([0]);
        digest.update(referer.as_bytes());
        Self {
            kind,
            digest: digest.finalize().into(),
        }
    }
}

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

#[derive(Clone)]
pub(super) struct Cache(Arc<Mutex<State>>);

impl Cache {
    pub(super) fn new(max_bytes: u64) -> Self {
        Self(Arc::new(Mutex::new(State {
            entries: IndexMap::new(),
            stats: CacheStats {
                image_bytes: 0,
                network_bytes: 0,
                max_bytes: max_bytes.min(NetworkPrefs::MAX_CACHE_BYTES),
            },
            generation: 0,
        })))
    }

    pub(super) fn stats(&self) -> CacheStats {
        self.0.lock().unwrap().stats
    }

    pub(super) fn generation(&self) -> u64 {
        self.0.lock().unwrap().generation
    }

    pub(super) fn clear(&self) {
        let mut state = self.0.lock().unwrap();
        state.generation += 1;
        state.entries.clear();
        state.stats.image_bytes = 0;
        state.stats.network_bytes = 0;
    }

    pub(super) fn set_max_bytes(&self, max_bytes: u64) {
        let mut state = self.0.lock().unwrap();
        state.stats.max_bytes = max_bytes.min(NetworkPrefs::MAX_CACHE_BYTES);
        state.prune(0, 0);
    }

    pub(super) fn lookup(&self, key: Key) -> (u64, Option<Arc<[u8]>>) {
        let mut state = self.0.lock().unwrap();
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

    pub(super) fn store(&self, generation: u64, key: Key, bytes: &[u8], expires: Instant) {
        let mut state = self.0.lock().unwrap();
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

pub(super) fn expiry(response: &Response, url: &Url, kind: Kind) -> Option<Instant> {
    let headers = response.headers();
    if response.url() != url
        || response.status() != reqwest::StatusCode::OK
        || headers.contains_key(header::SET_COOKIE)
        || headers.contains_key(header::WWW_AUTHENTICATE)
        || headers.get_all(header::PRAGMA).iter().any(|value| {
            value
                .to_str()
                .map_or(true, |value| value.eq_ignore_ascii_case("no-cache"))
        })
    {
        return None;
    }
    for value in headers.get_all(header::VARY) {
        if value.to_str().ok()?.split(',').any(|name| {
            !["accept", "accept-encoding", "referer", "user-agent"]
                .iter()
                .any(|allowed| name.trim().eq_ignore_ascii_case(allowed))
        }) {
            return None;
        }
    }
    let mut freshness = match kind {
        Kind::Image => Duration::from_secs(600),
        Kind::Network => Duration::from_secs(15),
    };
    let mut max_age = None::<Duration>;
    for value in headers.get_all(header::CACHE_CONTROL) {
        for directive in value.to_str().ok()?.split(',') {
            let (name, value) = directive
                .trim()
                .split_once('=')
                .unwrap_or((directive.trim(), ""));
            match name.trim().to_ascii_lowercase().as_str() {
                "no-store" | "no-cache" | "private" => return None,
                "max-age" | "s-maxage" => {
                    let value = Duration::from_secs(value.trim().trim_matches('"').parse().ok()?);
                    max_age = Some(max_age.map_or(value, |previous| previous.min(value)));
                }
                _ => {}
            }
        }
    }
    if let Some(max_age) = max_age {
        let age = headers
            .get(header::AGE)
            .map_or(Some(0), |age| age.to_str().ok()?.parse().ok())?;
        freshness = freshness.min(max_age.saturating_sub(Duration::from_secs(age)));
    } else if let Some(expires) = headers.get(header::EXPIRES) {
        let expires = httpdate::parse_http_date(expires.to_str().ok()?).ok()?;
        freshness = freshness.min(expires.duration_since(SystemTime::now()).ok()?);
    }
    (!freshness.is_zero()).then(|| Instant::now() + freshness)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_across_kinds_and_rejects_pre_clear_writes() {
        let url = Url::parse("https://example.com/").unwrap();
        let image = Key::new(Kind::Image, &url, "");
        let network = Key::new(Kind::Network, &url, "");
        let expires = Instant::now() + Duration::from_secs(60);
        let cache = Cache::new(8);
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
