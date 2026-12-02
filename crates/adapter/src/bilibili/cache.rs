use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock},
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

type CredentialDigest = Option<[u8; 32]>;
type Read<T, E> = Arc<OnceLock<Result<Cached<T>, E>>>;

pub(super) struct CookieReads<T, E> {
    entries: Mutex<BTreeMap<CredentialDigest, Read<T, E>>>,
    ttl: Duration,
}

struct Cached<T> {
    value: T,
    expires: Instant,
}

impl<T: Clone, E: Clone> CookieReads<T, E> {
    const MAX_SCOPES: usize = 16;

    pub(super) fn new(ttl: Duration) -> Self {
        Self {
            entries: Mutex::default(),
            ttl,
        }
    }

    pub(super) fn clear(&self) {
        self.entries.lock().unwrap().clear();
    }

    pub(super) fn get(
        &self,
        cookie: Option<&header::HeaderValue>,
        clock: impl Fn() -> Instant,
        load: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let scope = cookie.map(|cookie| Sha256::digest(cookie.as_bytes()).into());
        let entry = {
            let mut entries = self.entries.lock().unwrap();
            let now = clock();
            entries.retain(|_, entry| match entry.get() {
                Some(Ok(cached)) => now < cached.expires,
                Some(Err(_)) => false,
                None => true,
            });
            let entry = entries.entry(scope).or_default();
            if let Some(Ok(cached)) = entry.get() {
                return Ok(cached.value.clone());
            }
            Arc::clone(entry)
        };
        let result = entry.get_or_init(|| {
            load().map(|value| Cached {
                value,
                expires: clock() + self.ttl,
            })
        });
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|_, entry| !matches!(entry.get(), Some(Err(_))));
        if entries.len() > Self::MAX_SCOPES {
            let mut cached: Vec<_> = entries
                .iter()
                .filter_map(|(&scope, entry)| Some((entry.get()?.as_ref().ok()?.expires, scope)))
                .collect();
            cached.sort_unstable();
            let excess = cached.len().saturating_sub(Self::MAX_SCOPES);
            for (_, scope) in cached.into_iter().take(excess) {
                entries.remove(&scope);
            }
        }
        result
            .as_ref()
            .map(|cached| cached.value.clone())
            .map_err(Clone::clone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
