use std::{
    collections::BTreeMap,
    num::NonZeroU64,
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock},
    thread,
    time::{Duration, Instant, SystemTime},
};

use app_core::cache::Key;
pub(super) use app_core::cache::Kind;
use reqwest::{blocking::Response, header};
use sha2::{Digest, Sha256};
use url::Url;

pub(super) fn key(kind: Kind, url: &Url, referer: &str) -> Key {
    let mut digest = Sha256::new();
    digest.update(url.as_str());
    digest.update([0]);
    digest.update(referer.as_bytes());
    Key::new(kind, digest.finalize().into())
}

pub(super) fn expiry(response: &Response, url: &Url, kind: Kind) -> Option<SystemTime> {
    let headers = response.headers();
    if response.url() != url
        || response.status() != reqwest::StatusCode::OK
        || headers.contains_key(header::SET_COOKIE)
        || headers.contains_key(header::WWW_AUTHENTICATE)
    {
        return None;
    }
    header_expiry(headers, kind, SystemTime::now())
}

fn header_expiry(headers: &header::HeaderMap, kind: Kind, now: SystemTime) -> Option<SystemTime> {
    if headers.get_all(header::PRAGMA).iter().any(|value| {
        value.to_str().map_or(true, |value| {
            value
                .split(',')
                .any(|name| name.trim().eq_ignore_ascii_case("no-cache"))
        })
    }) {
        return None;
    }
    for value in headers.get_all(header::VARY) {
        for name in value.to_str().ok()?.split(',') {
            match name.trim().to_ascii_lowercase().as_str() {
                "accept" | "accept-encoding" | "referer" | "user-agent" => {}
                "origin" | "x1-bilispy-color" if kind == Kind::Image => {}
                _ => return None,
            }
        }
    }
    let mut freshness = match kind {
        Kind::Image => Duration::from_secs(14 * 24 * 3600),
        Kind::Network => Duration::from_secs(15),
    };
    let mut max_age = None::<Duration>;
    for value in headers.get_all(header::CACHE_CONTROL) {
        for directive in value.to_str().ok()?.split(',') {
            let (name, value) = directive.trim().split_once('=').unwrap_or((directive.trim(), ""));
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
    let age = Duration::from_secs(
        headers
            .get(header::AGE)
            .map_or(Some(0), |age| age.to_str().ok()?.parse().ok())?,
    );
    if let Some(max_age) = max_age {
        freshness = freshness.min(max_age.saturating_sub(age));
    } else if let Some(expires) = headers.get(header::EXPIRES) {
        let expires = httpdate::parse_http_date(expires.to_str().ok()?).ok()?;
        freshness = freshness.min(expires.duration_since(now).ok()?);
    } else {
        freshness = freshness.saturating_sub(age);
    }
    (!freshness.is_zero()).then(|| now + freshness)
}

pub(super) type CredentialDigest = Option<[u8; 32]>;

pub(super) fn credential(cookie: Option<&header::HeaderValue>) -> CredentialDigest {
    cookie.map(|cookie| Sha256::digest(cookie.as_bytes()).into())
}

#[derive(PartialEq, Eq)]
pub(super) struct DetailKey {
    id: super::VideoId,
    cookie: CredentialDigest,
    generation: u64,
    revision: u64,
}

impl DetailKey {
    pub(super) fn new(
        id: &super::VideoId,
        cookie: Option<&header::HeaderValue>,
        generation: u64,
        revision: u64,
    ) -> Self {
        Self {
            id: id.clone(),
            cookie: credential(cookie),
            generation,
            revision,
        }
    }
}

struct RecentDetail {
    key: DetailKey,
    expires: SystemTime,
    bytes: Arc<[u8]>,
}

#[derive(Default)]
pub(super) struct RecentDetails(Mutex<Vec<RecentDetail>>);

impl RecentDetails {
    fn entries(&self) -> MutexGuard<'_, Vec<RecentDetail>> {
        self.0.lock().unwrap_or_else(|err| err.into_inner())
    }

    pub(super) fn get(&self, key: &DetailKey) -> Option<Arc<[u8]>> {
        let now = SystemTime::now();
        self.entries()
            .iter()
            .find(|entry| &entry.key == key && now < entry.expires)
            .map(|entry| entry.bytes.clone())
    }

    pub(super) fn store(&self, key: DetailKey, expires: SystemTime, bytes: Arc<[u8]>, budget: u64) {
        let budget = budget.min(1024 * 1024);
        if bytes.len() as u64 > budget {
            return;
        }
        let mut entries = self.entries();
        let now = SystemTime::now();
        entries.retain(|entry| entry.key != key && entry.expires > now);
        entries.insert(0, RecentDetail { key, expires, bytes });
        let mut remaining = budget;
        entries.truncate(8);
        entries.retain(|entry| {
            if let Some(next) = remaining.checked_sub(entry.bytes.len() as u64) {
                remaining = next;
                true
            } else {
                false
            }
        });
    }

    pub(super) fn clear(&self) {
        self.entries().clear();
    }
}

type Read<T, E> = Arc<OnceLock<Result<Cached<T>, E>>>;

pub(super) struct KeyedReads<K, T, E> {
    entries: Mutex<BTreeMap<K, Read<T, E>>>,
    ttl: Duration,
    max_entries: usize,
}

struct Cached<T> {
    value: T,
    expires: Instant,
}

impl<K: Ord + Clone, T: Clone, E: Clone> KeyedReads<K, T, E> {
    pub(super) fn new(ttl: Duration, max_entries: usize) -> Self {
        Self { entries: Mutex::default(), ttl, max_entries }
    }

    fn lock_entries(&self) -> MutexGuard<'_, BTreeMap<K, Read<T, E>>> {
        self.entries.lock().unwrap_or_else(|error| {
            let mut entries = error.into_inner();
            entries.clear();
            self.entries.clear_poison();
            entries
        })
    }

    pub(super) fn clear(&self) {
        self.lock_entries().clear();
    }

    pub(super) fn invalidate(&self, mut keep: impl FnMut(&K) -> bool) {
        self.lock_entries().retain(|key, _| keep(key));
    }

    pub(super) fn get(
        &self,
        key: K,
        clock: impl Fn() -> Instant,
        load: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let entry = {
            let mut entries = self.lock_entries();
            let now = clock();
            entries.retain(|_, entry| match entry.get() {
                Some(Ok(cached)) => now < cached.expires,
                Some(Err(_)) => false,
                None => true,
            });
            let entry = entries.entry(key).or_default();
            if let Some(Ok(cached)) = entry.get() {
                return Ok(cached.value.clone());
            }
            Arc::clone(entry)
        };
        let result = entry.get_or_init(|| {
            app_core::network::ReadContext::shared(load)
                .map(|value| Cached { value, expires: clock() + self.ttl })
        });
        let mut entries = self.lock_entries();
        entries.retain(|_, entry| !matches!(entry.get(), Some(Err(_))));
        if entries.len() > self.max_entries {
            let mut cached: Vec<_> = entries
                .iter()
                .filter_map(|(key, entry)| Some((entry.get()?.as_ref().ok()?.expires, key.clone())))
                .collect();
            cached.sort_unstable();
            let excess = cached.len().saturating_sub(self.max_entries);
            for (_, key) in cached.into_iter().take(excess) {
                entries.remove(&key);
            }
        }
        result.as_ref().map(|cached| cached.value.clone()).map_err(Clone::clone)
    }
}

pub(super) struct CookieReads<T, E>(KeyedReads<CredentialDigest, T, E>);

impl<T: Clone, E: Clone> CookieReads<T, E> {
    const MAX_SCOPES: usize = 16;

    pub(super) fn new(ttl: Duration) -> Self {
        Self(KeyedReads::new(ttl, Self::MAX_SCOPES))
    }

    pub(super) fn clear(&self) {
        self.0.clear();
    }

    pub(super) fn invalidate_cookie(&self, cookie: Option<&header::HeaderValue>) {
        let scope = credential(cookie);
        self.0.invalidate(|key| *key != scope);
    }

    pub(super) fn get(
        &self,
        cookie: Option<&header::HeaderValue>,
        clock: impl Fn() -> Instant,
        load: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        self.0.get(credential(cookie), clock, load)
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct PlayInfoKey {
    bvid: super::links::Bvid,
    cid: NonZeroU64,
    cookie: CredentialDigest,
    generation: u64,
}

impl PlayInfoKey {
    pub(super) fn new(
        bvid: &super::links::Bvid,
        cid: NonZeroU64,
        cookie: Option<&header::HeaderValue>,
        generation: u64,
    ) -> Self {
        Self {
            bvid: bvid.clone(),
            cid,
            cookie: credential(cookie),
            generation,
        }
    }

    pub(super) fn bvid(&self) -> &super::links::Bvid {
        &self.bvid
    }
}

enum TimedState<T, E> {
    Loading,
    Ready { value: T, expires: Instant },
    Failed(E),
    Aborted,
}

struct TimedSlot<T, E> {
    state: Mutex<TimedState<T, E>>,
    ready: Condvar,
}

impl<T, E> Default for TimedSlot<T, E> {
    fn default() -> Self {
        Self {
            state: Mutex::new(TimedState::Loading),
            ready: Condvar::new(),
        }
    }
}

impl<T, E> TimedSlot<T, E> {
    fn lock_state(&self) -> MutexGuard<'_, TimedState<T, E>> {
        self.state.lock().unwrap_or_else(|error| {
            let guard = error.into_inner();
            self.state.clear_poison();
            guard
        })
    }
}

pub(super) struct TimedReads<K, T, E> {
    entries: Mutex<BTreeMap<K, Arc<TimedSlot<T, E>>>>,
    ttl: Duration,
    max_entries: usize,
}

impl<K, T, E> TimedReads<K, T, E>
where
    K: Ord + Clone + Send + 'static,
    T: Clone + Send + Sync + 'static,
    E: Clone + Send + Sync + 'static,
{
    pub(super) fn new(ttl: Duration, max_entries: usize) -> Self {
        Self { entries: Mutex::default(), ttl, max_entries }
    }

    fn lock_entries(&self) -> MutexGuard<'_, BTreeMap<K, Arc<TimedSlot<T, E>>>> {
        self.entries.lock().unwrap_or_else(|error| {
            let mut entries = error.into_inner();
            entries.clear();
            self.entries.clear_poison();
            entries
        })
    }

    pub(super) fn clear(&self) {
        self.lock_entries().clear();
    }

    pub(super) fn invalidate(&self, mut keep: impl FnMut(&K) -> bool) {
        self.lock_entries().retain(|key, _| keep(key));
    }

    fn finish_slot(&self, key: &K, slot: &Arc<TimedSlot<T, E>>, outcome: Option<Result<T, E>>) {
        {
            let mut state = slot.lock_state();
            *state = match &outcome {
                Some(Ok(value)) => TimedState::Ready {
                    value: value.clone(),
                    expires: Instant::now() + self.ttl,
                },
                Some(Err(error)) => TimedState::Failed(error.clone()),
                None => TimedState::Aborted,
            };
            slot.ready.notify_all();
        }
        let mut entries = self.lock_entries();
        if !matches!(outcome, Some(Ok(_))) {
            if entries.get(key).is_some_and(|current| Arc::ptr_eq(current, slot)) {
                entries.remove(key);
            }
            return;
        }
        let now = Instant::now();
        entries.retain(|_, entry| match &*entry.lock_state() {
            TimedState::Ready { expires, .. } => now < *expires,
            TimedState::Loading => true,
            TimedState::Failed(_) | TimedState::Aborted => false,
        });
        if entries.len() > self.max_entries {
            let mut ready: Vec<_> = entries
                .iter()
                .filter_map(|(k, entry)| match &*entry.lock_state() {
                    TimedState::Ready { expires, .. } => Some((*expires, k.clone())),
                    TimedState::Loading | TimedState::Failed(_) | TimedState::Aborted => None,
                })
                .collect();
            ready.sort_unstable();
            let excess = ready.len().saturating_sub(self.max_entries);
            for (_, k) in ready.into_iter().take(excess) {
                entries.remove(&k);
            }
        }
    }

    pub(super) fn get(
        self: &Arc<Self>,
        key: K,
        timeout: Option<Duration>,
        on_timeout: impl FnOnce() -> E,
        load: impl FnOnce() -> Result<T, E> + Send + 'static,
    ) -> Result<T, E> {
        let (slot, is_leader) = {
            let mut entries = self.lock_entries();
            let now = Instant::now();
            entries.retain(|_, entry| match &*entry.lock_state() {
                TimedState::Ready { expires, .. } => now < *expires,
                TimedState::Loading => true,
                TimedState::Failed(_) | TimedState::Aborted => false,
            });
            if let Some(existing) = entries.get(&key) {
                if let TimedState::Ready { value, expires } = &*existing.lock_state()
                    && now < *expires
                {
                    return Ok(value.clone());
                }
                (Arc::clone(existing), false)
            } else {
                let slot = Arc::new(TimedSlot::default());
                entries.insert(key.clone(), Arc::clone(&slot));
                (slot, true)
            }
        };

        if is_leader {
            struct AbortGuard<K, T, E>
            where
                K: Ord + Clone + Send + 'static,
                T: Clone + Send + Sync + 'static,
                E: Clone + Send + Sync + 'static,
            {
                cache: Arc<TimedReads<K, T, E>>,
                key: K,
                slot: Arc<TimedSlot<T, E>>,
                done: bool,
            }
            impl<K, T, E> Drop for AbortGuard<K, T, E>
            where
                K: Ord + Clone + Send + 'static,
                T: Clone + Send + Sync + 'static,
                E: Clone + Send + Sync + 'static,
            {
                fn drop(&mut self) {
                    if !self.done {
                        self.cache.finish_slot(&self.key, &self.slot, None);
                    }
                }
            }

            if timeout.is_none() {
                let mut guard = AbortGuard {
                    cache: Arc::clone(self),
                    key: key.clone(),
                    slot: Arc::clone(&slot),
                    done: false,
                };
                let result = app_core::network::ReadContext::shared(load);
                guard.done = true;
                self.finish_slot(&key, &slot, Some(result.clone()));
                return result;
            }

            let cache = Arc::clone(self);
            let bg_key = key.clone();
            let bg_slot = Arc::clone(&slot);
            let context =
                app_core::network::ReadContext::shared(app_core::network::ReadContext::current);
            let task = Arc::new(Mutex::new(Some(load)));
            let bg_task = Arc::clone(&task);
            if thread::Builder::new()
                .name("play-info".into())
                .spawn(move || {
                    let mut guard = AbortGuard {
                        cache: Arc::clone(&cache),
                        key: bg_key.clone(),
                        slot: Arc::clone(&bg_slot),
                        done: false,
                    };
                    let load = bg_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                    if let Some(load) = load {
                        let result = context.run(load);
                        guard.done = true;
                        cache.finish_slot(&bg_key, &bg_slot, Some(result));
                    }
                })
                .is_err()
            {
                let mut guard = AbortGuard {
                    cache: Arc::clone(self),
                    key: key.clone(),
                    slot: Arc::clone(&slot),
                    done: false,
                };
                let load = task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                if let Some(load) = load {
                    let result = app_core::network::ReadContext::shared(load);
                    guard.done = true;
                    self.finish_slot(&key, &slot, Some(result.clone()));
                    return result;
                }
                return Err(on_timeout());
            }
        }

        let mut state = slot.lock_state();
        match timeout {
            Some(limit) => {
                let deadline = Instant::now() + limit;
                loop {
                    match &*state {
                        TimedState::Ready { value, .. } => return Ok(value.clone()),
                        TimedState::Failed(error) => return Err(error.clone()),
                        TimedState::Aborted => return Err(on_timeout()),
                        TimedState::Loading => {
                            let remaining = deadline.saturating_duration_since(Instant::now());
                            if remaining.is_zero() {
                                return Err(on_timeout());
                            }
                            let (next, waited) = slot
                                .ready
                                .wait_timeout(state, remaining)
                                .unwrap_or_else(|error| error.into_inner());
                            state = next;
                            if waited.timed_out() && matches!(&*state, TimedState::Loading) {
                                return Err(on_timeout());
                            }
                        }
                    }
                }
            }
            None => loop {
                match &*state {
                    TimedState::Ready { value, .. } => return Ok(value.clone()),
                    TimedState::Failed(error) => return Err(error.clone()),
                    TimedState::Aborted => return Err(on_timeout()),
                    TimedState::Loading => {
                        state = slot.ready.wait(state).unwrap_or_else(|error| error.into_inner());
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_are_short_lived_and_isolated_across_accounts_writes_and_cache_clears() {
        let cache = RecentDetails::default();
        let id = super::super::VideoId::Av(std::num::NonZeroU64::MIN);
        let first = header::HeaderValue::from_static("user=one");
        let second = header::HeaderValue::from_static("user=two");
        let key = || DetailKey::new(&id, Some(&first), 1, 0);
        let expires = SystemTime::now() + Duration::from_secs(15);
        cache.store(key(), expires, Arc::from([1, 2]), 4);
        assert_eq!(cache.get(&key()).as_deref(), Some([1, 2].as_slice()));
        assert!(cache.get(&DetailKey::new(&id, Some(&second), 1, 0)).is_none());
        assert!(cache.get(&DetailKey::new(&id, Some(&first), 2, 0)).is_none());
        assert!(cache.get(&DetailKey::new(&id, Some(&first), 1, 1)).is_none());
        cache.store(key(), SystemTime::UNIX_EPOCH, Arc::from([3]), 4);
        assert!(cache.get(&key()).is_none());
        cache.store(key(), expires, Arc::from([1, 2]), 0);
        assert!(cache.get(&key()).is_none());
    }

    #[test]
    fn image_freshness_is_capped_and_respects_shorter_http_lifetimes() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
        let mut headers = header::HeaderMap::new();
        let expected = Some(now + Duration::from_secs(14 * 24 * 3600));
        assert_eq!(header_expiry(&headers, Kind::Image, now), expected);
        assert_eq!(
            header_expiry(&headers, Kind::Network, now),
            Some(now + Duration::from_secs(15))
        );
        headers.insert(header::CACHE_CONTROL, "max-age=2592000".parse().unwrap());
        assert_eq!(header_expiry(&headers, Kind::Image, now), expected);
        headers.insert(header::CACHE_CONTROL, "max-age=120".parse().unwrap());
        headers.insert(header::AGE, "20".parse().unwrap());
        assert_eq!(
            header_expiry(&headers, Kind::Image, now),
            Some(now + Duration::from_secs(100))
        );
        headers.insert(header::AGE, "120".parse().unwrap());
        assert_eq!(header_expiry(&headers, Kind::Image, now), None);
    }

    #[test]
    fn only_public_image_requests_have_fixed_absent_cdn_variant_headers() {
        let now = SystemTime::now();
        let mut headers = header::HeaderMap::new();
        headers.insert(header::VARY, "Accept-Encoding,Origin,X1-Bilispy-Color".parse().unwrap());
        headers.insert(header::CACHE_CONTROL, "max-age=31536000".parse().unwrap());
        assert_eq!(
            header_expiry(&headers, Kind::Image, now),
            Some(now + Duration::from_secs(14 * 24 * 3600))
        );
        assert_eq!(header_expiry(&headers, Kind::Network, now), None);
        for name in ["Cookie", "Authorization", "X-Unknown", "*"] {
            let mut varied = headers.clone();
            varied.append(header::VARY, name.parse().unwrap());
            assert_eq!(header_expiry(&varied, Kind::Image, now), None);
        }
    }

    #[test]
    fn image_freshness_does_not_override_private_or_variant_responses() {
        let now = SystemTime::now();
        for (name, value) in [
            (header::CACHE_CONTROL, "public, max-age=3600, no-store"),
            (header::CACHE_CONTROL, "max-age=3600, private"),
            (header::CACHE_CONTROL, "no-cache"),
            (header::PRAGMA, "other, no-cache"),
            (header::VARY, "Accept-Encoding, Cookie"),
            (header::VARY, "*"),
        ] {
            let mut headers = header::HeaderMap::new();
            headers.insert(name, value.parse().unwrap());
            assert_eq!(header_expiry(&headers, Kind::Image, now), None);
        }
    }

    #[test]
    fn poisoned_read_cache_discards_cached_results_and_can_be_refilled() {
        let cache = CookieReads::<_, ()>::new(Duration::from_secs(60));
        assert_eq!(cache.get(None, Instant::now, || Ok(1)), Ok(1));

        let panicked = std::panic::catch_unwind(|| {
            let _ = cache.get(None, || std::panic::resume_unwind(Box::new(())), || Ok(2));
        });

        assert!(panicked.is_err());
        assert!(cache.0.entries.is_poisoned());
        assert_eq!(cache.get(None, Instant::now, || Ok(2)), Ok(2));
        assert!(!cache.0.entries.is_poisoned());
        assert_eq!(cache.get(None, Instant::now, || Ok(3)), Ok(2));
    }

    #[test]
    fn a_read_started_before_invalidation_does_not_replace_new_data() {
        let cache = CookieReads::<_, ()>::new(Duration::from_secs(60));
        let original = cache
            .get(None, Instant::now, || {
                cache.clear();
                assert_eq!(cache.get(None, Instant::now, || Ok(2)), Ok(2));
                Ok(1)
            })
            .unwrap();
        assert_eq!(original, 1);
        assert_eq!(cache.get(None, Instant::now, || unreachable!()), Ok(2));
    }

    #[test]
    fn timed_reads_preserves_short_timeout_without_aborting_shared_inflight_load() {
        let cache = Arc::new(TimedReads::<u64, u64, &'static str>::new(Duration::from_secs(15), 8));
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let release_rx = Arc::new(Mutex::new(release_rx));

        let cache_short = Arc::clone(&cache);
        let calls_short = Arc::clone(&calls);
        let release_short = Arc::clone(&release_rx);
        let short_handle = thread::spawn(move || {
            cache_short.get(
                1,
                Some(Duration::from_millis(60)),
                || "timeout",
                move || {
                    calls_short.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let _ = started_tx.send(());
                    let _ = release_short.lock().unwrap().recv();
                    Ok(42)
                },
            )
        });

        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        let cache_long = Arc::clone(&cache);
        let calls_long = Arc::clone(&calls);
        let long_handle = thread::spawn(move || {
            cache_long.get(
                1,
                None,
                || "timeout",
                move || {
                    calls_long.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    Ok(99)
                },
            )
        });

        assert_eq!(short_handle.join().unwrap(), Err("timeout"));
        release_tx.send(()).unwrap();
        assert_eq!(long_handle.join().unwrap(), Ok(42));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(cache.get(1, None, || "timeout", || Ok(100)), Ok(42));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);

        cache.invalidate(|key| *key != 1);
        assert_eq!(cache.get(1, None, || "timeout", || Err("failed")), Err("failed"));
        assert_eq!(cache.get(1, None, || "timeout", || Ok(77)), Ok(77));
    }
}
