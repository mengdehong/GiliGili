use std::num::{NonZeroU32, NonZeroU64};

use http::HeaderValue;
use media_core::source::TrackVolume;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    RequestError, VideoDetail, VideoPart,
    links::{Bvid, VideoLink},
    offline::MediaTransport,
};

#[derive(Clone)]
pub enum Source {
    Video(VideoLink),
    Episode(NonZeroU64),
    Season(NonZeroU64),
    Media(NonZeroU64),
}

pub struct Catalog {
    pub title: String,
    pub episodes: Vec<Episode>,
    pub selected: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Episode {
    pub bvid: Bvid,
    pub aid: Option<NonZeroU64>,
    pub cid: NonZeroU64,
    pub part: NonZeroU32,
    pub episode_id: Option<NonZeroU64>,
    pub video_title: String,
    pub title: String,
    pub cover: Option<String>,
    pub duration_ms: u64,
    pub group: Option<Group>,
}

impl Episode {
    pub fn local_detail(&self) -> VideoDetail {
        VideoDetail {
            bvid: self.bvid.clone(),
            aid: self.aid,
            title: if self.title.is_empty() {
                self.video_title.clone()
            } else {
                self.title.clone()
            },
            owner: String::new(),
            owner_id: None,
            owner_avatar: None,
            published_at: None,
            stats: None,
            staff: Vec::new(),
            warning: None,
            description: String::new(),
            cover: self.cover.clone(),
            collection: None,
            interactive: false,
            redirected_episode: None,
            parts: vec![VideoPart {
                number: self.part,
                cid: self.cid,
                title: self.title.clone(),
                duration: (self.duration_ms > 0)
                    .then(|| std::time::Duration::from_millis(self.duration_ms)),
            }],
            playback: Ok(()),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Group {
    pub kind: GroupKind,
    pub id: NonZeroU64,
    pub title: String,
    pub order: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GroupKind {
    Collection,
    Bangumi,
}

pub struct Track {
    pub urls: Vec<String>,
    pub size: Option<u64>,
    pub duration_ms: u64,
    pub identity: String,
}

pub struct Quality {
    pub id: u32,
    pub label: String,
    pub tracks: Vec<Track>,
}

pub struct Streams {
    pub video: Vec<Quality>,
    pub audio: Vec<Quality>,
    pub referer: String,
    pub duration_ms: u64,
    pub volume: Option<TrackVolume>,
    pub clips: Vec<Marker>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Marker {
    pub start: f64,
    pub end: f64,
    pub title: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Subtitle {
    pub label: String,
    pub vtt: String,
    #[serde(default)]
    pub automatic: bool,
}

pub struct PlayInfo {
    pub subtitles: Vec<Subtitle>,
    pub chapters: Vec<Marker>,
}

pub trait Downloads {
    fn download_catalog(
        &self,
        source: &Source,
        cookie: Option<&HeaderValue>,
    ) -> Result<Catalog, RequestError>;

    fn download_streams(
        &self,
        episode: &Episode,
        quality: u32,
        cookie: Option<&HeaderValue>,
    ) -> Result<Streams, RequestError>;
}

pub trait OfflineDownloads: Downloads + crate::Assets {
    fn download_danmaku(
        &self,
        episode: &Episode,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<u8>, RequestError>;

    fn download_play_info(
        &self,
        episode: &Episode,
        cookie: Option<&HeaderValue>,
    ) -> Result<PlayInfo, RequestError>;

    fn download_sponsor(
        &self,
        server: &Url,
        episode: &Episode,
    ) -> Result<Vec<Marker>, RequestError>;

    fn download_group(
        &self,
        episode: &Episode,
        cookie: Option<&HeaderValue>,
    ) -> Result<Option<Group>, RequestError>;

    fn media_transport(&self) -> Box<dyn MediaTransport>;
}
