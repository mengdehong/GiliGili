use std::num::NonZeroU64;

use media_core::source::Media;

use super::{CdnEndpoint, cdn_endpoints, url_host};

pub struct LiveRoom {
    pub info: LiveRoomInfo,
    pub stream: Option<LiveStream>,
}

pub struct LiveRoomInfo {
    pub id: NonZeroU64,
    pub title: String,
    pub anchor: Option<NonZeroU64>,
    pub area: Option<LiveArea>,
    pub area_name: Option<String>,
    pub popularity: Option<u64>,
    pub cover: Option<String>,
}

#[derive(Clone, Copy)]
pub struct LiveArea {
    pub parent_id: NonZeroU64,
    pub id: NonZeroU64,
}

pub struct LiveStream {
    pub quality: u32,
    pub qualities: Vec<(u32, String)>,
    media: Media,
}

impl LiveStream {
    pub fn new(quality: u32, qualities: Vec<(u32, String)>, media: Media) -> Self {
        Self {
            quality,
            qualities,
            media,
        }
    }

    pub fn cdn_hosts(&self) -> Vec<String> {
        self.cdn_probes()
            .into_iter()
            .map(|endpoint| endpoint.host)
            .collect()
    }

    pub fn cdn_probes(&self) -> Vec<CdnEndpoint> {
        cdn_endpoints(
            self.media.candidates.iter().map(|candidate| &candidate.url),
            &self.media.referer,
        )
    }

    pub fn into_media(mut self, host: Option<&str>) -> Media {
        if let Some(host) = host {
            self.media
                .candidates
                .sort_by_key(|candidate| url_host(&candidate.url).as_deref() != Some(host));
        }
        self.media
    }
}
