use std::num::NonZeroU64;

use http::HeaderValue;
use url::Url;

use crate::{RequestError, links::Bvid};

#[derive(Clone)]
pub struct OnlineTrack {
    pub label: String,
    pub automatic: bool,
    url: Url,
}

impl OnlineTrack {
    pub fn new(label: String, automatic: bool, url: Url) -> Self {
        Self {
            label,
            automatic,
            url,
        }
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

    fn subtitle_text(
        &self,
        bvid: &Bvid,
        track: &OnlineTrack,
        format: SubtitleFormat,
    ) -> Result<String, RequestError>;

    fn import_bcc(&self, source: &str) -> Result<String, String>;
}
