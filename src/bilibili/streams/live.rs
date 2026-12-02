use std::{
    collections::{BTreeMap, HashSet},
    num::NonZeroU64,
};

use serde::Deserialize;
use ureq::http::header::HeaderValue;

use super::{
    Api, LiveQuality, Media, MediaCandidate, RequestError, append_urls, quality_distance, url_host,
};
use crate::bilibili::{LIVE_API, LIVE_SITE, download::public_https_url, image_url};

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

impl Api {
    pub fn live_room(
        &self,
        room: NonZeroU64,
        quality: u32,
        audio_only: bool,
        cookie: Option<&HeaderValue>,
    ) -> Result<LiveRoom, RequestError> {
        let referer = format!("{LIVE_SITE}/{room}");
        let mut params = vec![
            ("room_id", room.to_string()),
            ("protocol", "0,1".into()),
            ("format", "0,1,2".into()),
            ("codec", "0,1,2".into()),
            ("qn", quality.to_string()),
            ("platform", "web".into()),
            ("ptype", "8".into()),
            ("dolby", "5".into()),
            ("panorama", "1".into()),
            ("web_location", "444.8".into()),
        ];
        if audio_only {
            params.push(("only_audio", "1".into()));
        }
        let query = self.sign_wbi_query(params, cookie)?;
        let data: LivePlayback = self.authenticated_get(
            LIVE_API,
            "/xlive/web-room/v2/index/getRoomPlayInfo",
            &referer,
            &query
                .iter()
                .map(|(&name, value)| (name, value.as_str()))
                .collect::<Vec<_>>(),
            cookie,
        )?;
        if data.encrypted && !data.pwd_verified {
            return Err(RequestError::Unavailable("此直播间需要密码。".into()));
        }
        if data.is_hidden || data.is_locked {
            return Err(RequestError::Unavailable("此直播间暂时不可访问。".into()));
        }
        let room = data.room_id;
        let anchor = data.uid.and_then(NonZeroU64::new);
        let area = live_area(data.parent_area_id, data.area_id);
        let stream = if data.live_status == 1 {
            Some(data.stream(quality, referer.clone())?)
        } else {
            None
        };
        let info = self
            .authenticated_get::<WireRoomInfo>(
                LIVE_API,
                "/room/v1/Room/get_info",
                &referer,
                &[("room_id", &room.to_string())],
                cookie,
            )
            .unwrap_or_default();
        let title = info
            .title
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| format!("直播间 {room}"));
        Ok(LiveRoom {
            info: LiveRoomInfo {
                id: room,
                title,
                anchor: info.uid.and_then(NonZeroU64::new).or(anchor),
                area: live_area(info.parent_area_id, info.area_id).or(area),
                cover: info
                    .user_cover
                    .as_deref()
                    .and_then(image_url)
                    .map(Into::into),
            },
            stream,
        })
    }
}

fn live_area(parent: Option<u64>, id: Option<u64>) -> Option<LiveArea> {
    Some(LiveArea {
        parent_id: NonZeroU64::new(parent?)?,
        id: NonZeroU64::new(id?)?,
    })
}

#[derive(Deserialize)]
struct LivePlayback {
    room_id: NonZeroU64,
    uid: Option<u64>,
    parent_area_id: Option<u64>,
    area_id: Option<u64>,
    live_status: u32,
    #[serde(default)]
    encrypted: bool,
    #[serde(default)]
    pwd_verified: bool,
    #[serde(default)]
    is_hidden: bool,
    #[serde(default)]
    is_locked: bool,
    playurl_info: Option<LivePlaybackInfo>,
}

#[derive(Deserialize)]
struct LivePlaybackInfo {
    playurl: LivePlayUrl,
}

#[derive(Deserialize)]
struct LivePlayUrl {
    #[serde(default)]
    g_qn_desc: Vec<LiveDescription>,
    #[serde(default)]
    stream: Vec<LiveProtocol>,
}

#[derive(Deserialize)]
struct LiveDescription {
    qn: u32,
    desc: String,
}

#[derive(Deserialize)]
struct LiveProtocol {
    #[serde(default)]
    format: Vec<LiveFormat>,
}

#[derive(Deserialize)]
struct LiveFormat {
    #[serde(default)]
    codec: Vec<LiveRepresentation>,
}

#[derive(Deserialize)]
struct LiveRepresentation {
    current_qn: u32,
    accept_qn: Vec<u32>,
    base_url: String,
    url_info: Vec<LiveUrl>,
}

#[derive(Deserialize)]
struct LiveUrl {
    host: String,
    extra: String,
}

#[derive(Default, Deserialize)]
struct WireRoomInfo {
    uid: Option<u64>,
    parent_area_id: Option<u64>,
    area_id: Option<u64>,
    title: Option<String>,
    user_cover: Option<String>,
}

impl LivePlayback {
    fn stream(self, requested: u32, referer: String) -> Result<LiveStream, RequestError> {
        let unavailable = || RequestError::Unavailable("哔哩哔哩未提供此直播间的播放地址。".into());
        let playurl = self.playurl_info.ok_or_else(unavailable)?.playurl;
        let labels: BTreeMap<_, _> = playurl
            .g_qn_desc
            .into_iter()
            .map(|desc| (desc.qn, desc.desc))
            .collect();
        let mut qualities = HashSet::new();
        let mut streams = BTreeMap::<u32, Vec<String>>::new();
        for codec in playurl
            .stream
            .into_iter()
            .flat_map(|protocol| protocol.format)
            .flat_map(|format| format.codec)
        {
            let urls: Vec<_> = codec
                .url_info
                .into_iter()
                .filter_map(|info| {
                    public_https_url(&format!("{}{}{}", info.host, codec.base_url, info.extra))
                        .map(String::from)
                })
                .collect();
            if !urls.is_empty() {
                qualities.insert(codec.current_qn);
                qualities.extend(codec.accept_qn);
                append_urls(streams.entry(codec.current_qn).or_default(), urls);
            }
        }
        let (quality, urls) = streams
            .into_iter()
            .min_by_key(|(quality, _)| quality_distance(*quality, requested))
            .ok_or_else(unavailable)?;
        let mut qualities: Vec<_> = qualities
            .into_iter()
            .map(|quality| {
                let label = labels
                    .get(&quality)
                    .cloned()
                    .or_else(|| {
                        LiveQuality::from_code(quality).map(|quality| quality.label().to_owned())
                    })
                    .unwrap_or_else(|| format!("画质 {quality}"));
                (quality, label)
            })
            .collect();
        qualities.sort_by_key(|&(quality, _)| std::cmp::Reverse(quality));
        let candidates = urls
            .into_iter()
            .map(|url| MediaCandidate { url, audio: None })
            .collect();
        Ok(LiveStream {
            quality,
            qualities,
            media: Media {
                candidates,
                referer,
            },
        })
    }
}
