mod auth;
mod store;

use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};
use ureq::http::HeaderValue;

pub use auth::{AuthError, QrChallenge, QrPoll};
pub use store::{AccountBackup, AccountStore, StoreError};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginMethod {
    Qr,
    Cookie,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Account {
    pub mid: NonZeroU64,
    pub name: String,
    pub method: LoginMethod,
}

#[derive(Clone)]
pub struct Session {
    account: Account,
    cookies: Cookies,
    access_key: Option<String>,
}

impl Session {
    pub fn account(&self) -> &Account {
        &self.account
    }

    pub fn csrf(&self) -> Option<&str> {
        self.cookies.get("bili_jct")
    }

    pub fn cookie_header(&self, buvid: Option<&Buvid>) -> HeaderValue {
        self.cookies.header(buvid)
    }

    pub fn access_key(&self) -> Option<&str> {
        self.access_key.as_deref()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Identity {
    #[default]
    Guest,
    Saved(NonZeroU64),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Main,
    History,
    Recommendations,
    Playback,
}

impl Purpose {
    pub const ALL: [Self; 4] = [
        Self::Main,
        Self::History,
        Self::Recommendations,
        Self::Playback,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Main => "主账号",
            Self::History => "观看记录",
            Self::Recommendations => "推荐与搜索",
            Self::Playback => "视频取流",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Main => "用于个人资料、动态、私信、关注、收藏和视频互动。",
            Self::History => "用于查看、搜索和管理平台观看记录。",
            Self::Recommendations => "用于首页推荐、站内搜索和搜索提示。可选择匿名。",
            Self::Playback => "用于获取视频和直播的播放地址及可用画质。",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Buvid(String);

impl Buvid {
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        (!value.is_empty()
            && value.len() <= 128
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')))
        .then(|| Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone)]
struct Cookies(Vec<(&'static str, String)>);

const MAX_COOKIE_BYTES: usize = 16 * 1024;

impl Cookies {
    fn parse(text: &str) -> Option<Self> {
        if text.len() > MAX_COOKIE_BYTES || text.bytes().any(|byte| byte.is_ascii_control()) {
            return None;
        }
        let text = text.trim();
        let text = match text.split_once(':') {
            Some((name, value)) if name.eq_ignore_ascii_case("Cookie") => value,
            _ => text,
        };
        Self::from_pairs(text.split(';'))
    }

    fn from_pairs<'a>(pairs: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        let mut cookies = Self(Vec::new());
        for pair in pairs
            .into_iter()
            .map(str::trim)
            .filter(|pair| !pair.is_empty())
        {
            let (name, value) = pair.split_once('=')?;
            let name = match name {
                "SESSDATA" => "SESSDATA",
                "bili_jct" => "bili_jct",
                "DedeUserID" => "DedeUserID",
                "DedeUserID__ckMd5" => "DedeUserID__ckMd5",
                "sid" => "sid",
                "buvid3" => "buvid3",
                "buvid4" => "buvid4",
                "b_nut" => "b_nut",
                _ => continue,
            };
            let value = value
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
                .unwrap_or(value);
            if !value
                .bytes()
                .all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'"' | b';' | b'\\'))
            {
                return None;
            }
            if let Some(existing) = cookies.get(name) {
                if existing != value {
                    return None;
                }
            } else if !value.is_empty() {
                cookies.0.push((name, value.to_owned()));
            }
        }
        cookies.get("SESSDATA")?;
        (cookies.encoded(None).len() <= MAX_COOKIE_BYTES).then_some(cookies)
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find_map(|(key, value)| (*key == name).then_some(value.as_str()))
    }

    fn encoded(&self, buvid: Option<&Buvid>) -> String {
        let mut pairs: Vec<_> = self
            .0
            .iter()
            .filter(|(name, _)| buvid.is_none() || *name != "buvid3")
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        if let Some(buvid) = buvid {
            pairs.push(format!("buvid3={}", buvid.as_str()));
        }
        pairs.join("; ")
    }

    fn header(&self, buvid: Option<&Buvid>) -> HeaderValue {
        let mut header = HeaderValue::from_str(&self.encoded(buvid)).expect("validated Cookie");
        header.set_sensitive(true);
        header
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_import_accepts_only_bilibili_credentials_without_header_injection() {
        for invalid in [
            "SESSDATA=",
            "bili_jct=csrf",
            "SESSDATA=a; SESSDATA=b",
            "SESSDATA=one\r\nHost: other.example",
            "SESSDATA=\"unclosed",
        ] {
            assert!(Cookies::parse(invalid).is_none());
        }

        let cookies =
            Cookies::parse("Cookie: SESSDATA=one%2Ctwo; bili_jct=csrf; ignored=secret; buvid3=old")
                .unwrap();
        let buvid = Buvid::parse("device-3").unwrap();
        let value = cookies.header(Some(&buvid));
        assert!(value.is_sensitive());
        assert_eq!(value, "SESSDATA=one%2Ctwo; bili_jct=csrf; buvid3=device-3");
    }

    #[test]
    fn accepted_cookies_fit_after_persistence() {
        let tail = ";bili_jct=csrf";
        let prefix = "SESSDATA=";
        let value = "a".repeat(MAX_COOKIE_BYTES - prefix.len() - tail.len());
        let oversized = format!("{prefix}{value}{tail}");
        assert!(Cookies::parse(&oversized).is_none());
        assert!(Cookies::from_pairs(oversized.split(';')).is_none());

        let accepted = format!("{prefix}{}{tail}", &value[1..]);
        let stored = Cookies::parse(&accepted).unwrap().encoded(None);
        assert_eq!(stored.len(), MAX_COOKIE_BYTES);
        assert!(Cookies::parse(&stored).is_some());
    }
}
