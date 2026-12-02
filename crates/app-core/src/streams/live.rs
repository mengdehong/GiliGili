use std::{collections::HashSet, num::NonZeroU64};

use media_core::source::Media;

use super::url_host;

pub struct LiveRoom {
    pub info: LiveRoomInfo,
    pub stream: Option<LiveStream>,
}

pub struct LiveRoomInfo {
    pub id: NonZeroU64,
    pub title: String,
    pub anchor: Option<NonZeroU64>,
    pub area: Option<LiveArea>,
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
        let mut seen = HashSet::new();
        self.media
            .candidates
            .iter()
            .filter_map(|candidate| url_host(&candidate.url))
            .filter(|host| seen.insert(host.clone()))
            .collect()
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
