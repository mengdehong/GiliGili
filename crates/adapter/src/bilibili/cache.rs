use std::time::{Duration, Instant, SystemTime};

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
