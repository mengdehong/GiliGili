use std::{
    collections::hash_map::DefaultHasher,
    fmt,
    hash::{Hash, Hasher},
    num::NonZeroU64,
};

use app_core::{
    Application, RequestError,
    accounts::{Buvid, Identity, Purpose},
};
use serde_json::{Value, json};
use url::Url;

use crate::{
    catalog::Target,
    incoming::{self, Incoming, ShortLink},
};

pub const HOSTS: &[&str] = &["bilibili.com", "*.bilibili.com", "b23.tv"];
pub const COOKIE_ORIGIN: &str = "https://www.bilibili.com";
const COOKIE_DOMAIN: &str = ".bilibili.com";
const COOKIE_KEYS: [&str; 8] = [
    "SESSDATA",
    "bili_jct",
    "DedeUserID",
    "DedeUserID__ckMd5",
    "sid",
    "buvid3",
    "buvid4",
    "b_nut",
];

#[derive(Clone, PartialEq, Eq)]
pub enum Route {
    Native(Target),
    Short(ShortLink),
    InApp(String),
    External(String),
    Rejected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthMode {
    MainAccount,
    Anonymous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionKey {
    pub mid: Option<NonZeroU64>,
    pub fingerprint: u64,
}

impl SessionKey {
    pub const GUEST: Self = Self {
        mid: None,
        fingerprint: 0,
    };
}

#[derive(Clone, PartialEq, Eq)]
pub struct SessionCookie {
    pub name: &'static str,
    value: String,
    pub domain: &'static str,
    pub path: &'static str,
    pub secure: bool,
    pub http_only: bool,
}

impl fmt::Debug for SessionCookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionCookie")
            .field("name", &self.name)
            .field("domain", &self.domain)
            .field("path", &self.path)
            .field("secure", &self.secure)
            .field("http_only", &self.http_only)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub struct SessionSync {
    pub key: SessionKey,
    cookies: Vec<SessionCookie>,
}

impl fmt::Debug for SessionSync {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionSync")
            .field("key", &self.key)
            .field("count", &self.cookies.len())
            .finish()
    }
}

impl SessionSync {
    pub fn guest() -> Self {
        Self {
            key: SessionKey::GUEST,
            cookies: Vec::new(),
        }
    }

    pub fn is_guest(&self) -> bool {
        self.key.mid.is_none() || self.cookies.is_empty()
    }

    pub fn cookies(&self) -> &[SessionCookie] {
        &self.cookies
    }

    pub fn into_host_payload(self) -> Value {
        if self.is_guest() {
            return clear_host_payload();
        }
        let cookies: Vec<Value> = self
            .cookies
            .into_iter()
            .map(|cookie| {
                json!({
                    "name": cookie.name,
                    "value": cookie.value,
                    "domain": cookie.domain,
                    "path": cookie.path,
                    "secure": cookie.secure,
                    "httpOnly": cookie.http_only,
                })
            })
            .collect();
        json!({
            "action": "sync",
            "origin": COOKIE_ORIGIN,
            "cookies": cookies,
        })
    }
}

pub fn clear_host_payload() -> Value {
    json!({ "action": "clear" })
}

pub fn is_http_scheme(raw: &str) -> bool {
    Url::parse(raw.trim())
        .map(|url| matches!(url.scheme(), "http" | "https"))
        .unwrap_or(false)
}

pub fn is_allowed_host(host: &str) -> bool {
    let normalized = host.trim().trim_end_matches('.').to_ascii_lowercase();
    HOSTS.iter().any(|pattern| {
        if let Some(suffix) = pattern.strip_prefix("*.") {
            normalized.len() > suffix.len()
                && normalized.ends_with(suffix)
                && normalized
                    .as_bytes()
                    .get(normalized.len() - suffix.len() - 1)
                    == Some(&b'.')
        } else {
            normalized == *pattern
        }
    })
}

pub fn is_allowed_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw.trim()) else {
        return false;
    };
    url.scheme() == "https" && url.host_str().is_some_and(is_allowed_host)
}

pub fn host_label(raw: &str) -> Option<String> {
    let url = Url::parse(raw.trim()).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.host_str().map(str::to_owned))?
}

pub fn classify(raw: &str) -> Route {
    let trimmed = raw.trim();
    if let Some(parsed) = incoming::parse(trimmed) {
        return match parsed {
            Incoming::Content(target) => Route::Native(target),
            Incoming::Short(short) => Route::Short(short),
        };
    }
    if is_allowed_url(trimmed) {
        return Route::InApp(trimmed.to_owned());
    }
    if is_http_scheme(trimmed) {
        return Route::External(trimmed.to_owned());
    }
    Route::Rejected
}

fn buvid_parts(buvid: &Buvid) -> (String, Option<String>, Option<String>) {
    let stored = buvid.stored();
    let mut parts = stored.split(':');
    let first = parts.next().unwrap_or_else(|| buvid.as_str()).to_owned();
    let fourth = parts
        .next()
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let nut = parts
        .next()
        .filter(|value| !value.is_empty() && *value != "0")
        .map(str::to_owned);
    (first, fourth, nut)
}

fn cookie_entry(name: &'static str, value: String) -> SessionCookie {
    SessionCookie {
        name,
        value,
        domain: COOKIE_DOMAIN,
        path: "/",
        secure: true,
        http_only: name == "SESSDATA",
    }
}

pub fn main_session(app: &Application) -> Result<SessionSync, RequestError> {
    let store = app
        .accounts()
        .map_err(|e| RequestError::Unavailable(e.to_string()))?;
    let Identity::Saved(mid) = store
        .selected(Purpose::Main)
        .map_err(|e| Purpose::Main.read_error(e))?
    else {
        return Ok(SessionSync::guest());
    };
    let Some(session) = store
        .session(mid)
        .map_err(|e| Purpose::Main.read_error(e))?
    else {
        return Ok(SessionSync::guest());
    };
    let buvid = store
        .buvid(Identity::Saved(mid))
        .map_err(|e| Purpose::Main.read_error(e))?;
    let buvid_override = buvid.as_ref().map(buvid_parts);

    let mut cookies = Vec::with_capacity(COOKIE_KEYS.len());
    for name in COOKIE_KEYS {
        let value = match name {
            "buvid3" => buvid_override
                .as_ref()
                .map(|(v, _, _)| v.clone())
                .or_else(|| session.cookies().get(name).map(str::to_owned)),
            "buvid4" => session
                .cookies()
                .get(name)
                .map(str::to_owned)
                .or_else(|| buvid_override.as_ref().and_then(|(_, v, _)| v.clone())),
            "b_nut" => session
                .cookies()
                .get(name)
                .map(str::to_owned)
                .or_else(|| buvid_override.as_ref().and_then(|(_, _, v)| v.clone())),
            _ => session.cookies().get(name).map(str::to_owned),
        };
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            cookies.push(cookie_entry(name, value));
        }
    }

    if !cookies.iter().any(|cookie| cookie.name == "SESSDATA") {
        return Ok(SessionSync::guest());
    }

    let mut hasher = DefaultHasher::new();
    mid.get().hash(&mut hasher);
    for cookie in &cookies {
        cookie.name.hash(&mut hasher);
        cookie.value.hash(&mut hasher);
    }

    Ok(SessionSync {
        key: SessionKey {
            mid: Some(mid),
            fingerprint: hasher.finish(),
        },
        cookies,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_host_matches_only_bilibili_domains() {
        assert!(is_allowed_url(
            "https://www.bilibili.com/h5/note-app?oid=42"
        ));
        assert!(is_allowed_url("https://bilibili.com/appeal/?avid=42"));
        assert!(is_allowed_url("https://member.bilibili.com/platform/home"));
        assert!(is_allowed_url("https://b23.tv/abc123"));

        assert!(!is_allowed_url("http://www.bilibili.com/h5/note-app"));
        assert!(!is_allowed_url("https://evilbilibili.com/h5/note-app"));
        assert!(!is_allowed_url("https://bilibili.com.evil.example/"));
        assert!(!is_allowed_url("https://github.com/owner/repo"));
        assert!(!is_allowed_url("bilibili://video/42"));
        assert_eq!(
            host_label("https://www.bilibili.com/h5/note-app?oid=42&secret=1"),
            Some("www.bilibili.com".into())
        );
        assert_eq!(host_label("bilibili://video/42"), None);
    }

    #[test]
    fn classify_separates_native_in_app_external_and_non_http() {
        assert!(matches!(
            classify("https://www.bilibili.com/video/BV17x411w7KC"),
            Route::Native(_)
        ));
        assert!(matches!(classify("https://b23.tv/abc123"), Route::Short(_)));
        assert!(matches!(
            classify("https://www.bilibili.com/appeal/?avid=42"),
            Route::InApp(ref url) if url == "https://www.bilibili.com/appeal/?avid=42"
        ));
        assert!(matches!(
            classify("https://example.com/docs?token=1"),
            Route::External(ref url) if url == "https://example.com/docs?token=1"
        ));
        assert!(matches!(classify("bilibili://video/42"), Route::Native(_)));
        assert!(matches!(classify("javascript:alert(1)"), Route::Rejected));
        assert!(matches!(classify("intent://foo"), Route::Rejected));
    }

    #[test]
    fn session_cookie_keeps_csrf_readable_and_sessdata_http_only() {
        let sess = cookie_entry("SESSDATA", "secret-token".into());
        let csrf = cookie_entry("bili_jct", "csrf-token".into());
        assert!(sess.http_only);
        assert!(sess.secure);
        assert!(!csrf.http_only);
        assert!(csrf.secure);
        let debug = format!("{sess:?}");
        assert!(!debug.contains("secret-token"));
        let sync = SessionSync {
            key: SessionKey {
                mid: NonZeroU64::new(7),
                fingerprint: 99,
            },
            cookies: vec![
                cookie_entry("SESSDATA", "s".into()),
                cookie_entry("bili_jct", "c".into()),
            ],
        };
        let payload = sync.into_host_payload();
        assert_eq!(payload["action"], "sync");
        assert_eq!(payload["origin"], COOKIE_ORIGIN);
        assert_eq!(payload["cookies"].as_array().map(Vec::len), Some(2));
        assert_eq!(SessionSync::guest().into_host_payload()["action"], "clear");
    }
}
