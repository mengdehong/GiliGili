use std::num::NonZeroU64;

use http::HeaderValue;
use url::Url;

use crate::{RequestError, links::Bvid};

pub const MAX_TRACKS: usize = 64;
pub const MAX_CUES: usize = 20_000;
pub const MAX_TRACK_BYTES: usize = 4 * 1024 * 1024;

pub fn translated_language(label: &str) -> Option<&str> {
    ["（自动翻译）", "(自动翻译)", " (auto-translated)"]
        .into_iter()
        .find_map(|suffix| label.strip_suffix(suffix))
        .map(str::trim_end)
        .filter(|name| !name.is_empty())
}

pub fn track_label(label: &str, automatic: bool) -> (&str, bool) {
    let label = label.trim();
    for suffix in [
        "（自动生成）",
        "(自动生成)",
        "（AI 生成）",
        "（AI生成）",
        "(AI)",
        "（AI）",
        " (auto-generated)",
    ] {
        if let Some(name) = label.strip_suffix(suffix) {
            return (name.trim_end(), true);
        }
    }
    (
        label,
        automatic || label.starts_with("ai-") || translated_language(label).is_some(),
    )
}

pub fn language_order(label: &str) -> u8 {
    let lower = label.to_ascii_lowercase();
    let language = lower.strip_prefix("ai-").unwrap_or(&lower);
    if language.contains("繁") || matches!(language, "zh-hant" | "zh-tw" | "zh-hk" | "cht") {
        1
    } else if language.starts_with("中文")
        || language.contains("简体")
        || language.starts_with("zh")
        || matches!(language, "chs" | "chinese")
    {
        0
    } else if language.starts_with("英语")
        || language.starts_with("英文")
        || matches!(language, "en" | "english" | "en-us" | "en-gb")
    {
        2
    } else {
        3
    }
}

#[derive(Clone)]
pub struct OnlineTrack {
    pub label: String,
    pub automatic: bool,
    url: Url,
}

impl OnlineTrack {
    pub fn new(label: String, automatic: bool, url: Url) -> Self {
        Self { label, automatic, url }
    }

    pub fn url(&self) -> &Url {
        &self.url
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubtitleFormat {
    WebVtt,
    Srt,
    Json,
}

pub trait Subtitles {
    fn subtitle_tracks(
        &self,
        bvid: &Bvid,
        aid: Option<NonZeroU64>,
        cid: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<OnlineTrack>, RequestError>;

    fn last_watched_part(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Option<NonZeroU64>, RequestError>;

    fn subtitle_cues(
        &self,
        bvid: &Bvid,
        track: &OnlineTrack,
        max_cues: usize,
    ) -> Result<Vec<media_core::subtitles::Cue>, RequestError>;

    fn subtitle_text(
        &self,
        bvid: &Bvid,
        track: &OnlineTrack,
        format: SubtitleFormat,
    ) -> Result<String, RequestError>;

    fn import_bcc(&self, source: &str) -> Result<String, String>;
}
