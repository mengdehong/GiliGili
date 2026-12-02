use std::{
    collections::{BTreeMap, HashSet},
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use reqwest::{blocking::Response, header::{self, HeaderValue}};
use url::Url;

use crate::bilibili::network::ResponseRead;
use super::{
    API, Api, Detail, Flag, Page, RequestError, SITE, Season, api_error, canonical_bvid, cover_url,
    http_error, https_url,
    links::{Bvid, VideoId, VideoLink},
    pgc::{PlaybackEpisode, SeasonLink},
    segments::{Interval, PgcKind, PgcSegment},
    streams::{AudioQuality, AudioTranslation, Media, MediaCandidate, TranslationCode, VideoQuality, WireTranslations},
    subtitles::{SubtitleFormat, export_bilibili},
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
    pub fn local_detail(&self) -> super::VideoDetail {
        super::VideoDetail {
            bvid: self.bvid.clone(),
            aid: self.aid,
            title: if self.title.is_empty() {
                self.video_title.clone()
            } else {
                self.title.clone()
            },
            owner: String::new(),
            owner_id: None,
            published_at: None,
            stats: None,
            staff: Vec::new(),
            warning: None,
            description: String::new(),
            cover: self.cover.clone(),
            collection: None,
            interactive: false,
            redirected_episode: None,
            parts: vec![super::VideoPart {
                number: self.part,
                cid: self.cid,
                title: self.title.clone(),
            }],
            playback: Ok(()),
        }
    }

    fn referer(&self) -> String {
        playback_referer(&self.bvid, self.episode_id.map(PlaybackEpisode::Bangumi))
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
    pub volume: Option<Volume>,
    pub clips: Vec<Marker>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Marker {
    pub start: f64,
    pub end: f64,
    pub title: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Volume {
    pub measured_i: f64,
    pub measured_tp: f64,
    pub target_i: f64,
    pub target_tp: f64,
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

impl Api {
    pub fn download_catalog(
        &self,
        source: &Source,
        cookie: Option<&HeaderValue>,
    ) -> Result<Catalog, RequestError> {
        let link = match source {
            Source::Video(link) => return self.download_video_catalog(link, cookie),
            Source::Episode(id) => SeasonLink::Episode(*id),
            Source::Season(id) => SeasonLink::Season(*id),
            Source::Media(id) => SeasonLink::Media(*id),
        };
        let season = self.season(link, cookie)?;
        let selected_id = season.selected.map(|(group, index)| season.sections[group].episodes[index].id);
        let mut episodes: Vec<_> = season.sections.into_iter().flat_map(|group| group.episodes)
            .filter_map(|item| Some(Episode {
                bvid: item.bvid?,
                aid: item.aid,
                cid: item.cid?,
                part: NonZeroU32::MIN,
                episode_id: Some(item.id),
                video_title: season.title.clone(),
                title: item.title,
                cover: item.cover.or_else(|| season.cover.clone()),
                duration_ms: item.duration_ms,
                group: None,
            })).collect();
        let selected = episodes.iter().position(|episode| episode.episode_id == selected_id)
            .ok_or_else(|| RequestError::Unavailable("哔哩哔哩未提供可缓存的所选剧集。".into()))?;
        for (order, episode) in episodes.iter_mut().enumerate() {
            episode.group = Some(Group {
                kind: GroupKind::Bangumi,
                id: season.id,
                title: season.title.clone(),
                order: u32::try_from(order).unwrap_or(u32::MAX),
            });
        }
        Ok(Catalog { title: season.title, episodes, selected })
    }

    fn download_video_catalog(
        &self,
        link: &VideoLink,
        cookie: Option<&HeaderValue>,
    ) -> Result<Catalog, RequestError> {
        let detail = self.download_detail(&link.id, cookie)?;
        if detail
            .redirect_url
            .as_ref()
            .is_some_and(|url| !url.is_empty())
        {
            let episode = detail.redirected_episode().ok_or_else(|| {
                RequestError::Unavailable("此视频需要跳转到哔哩哔哩的其他页面。".into())
            })?;
            return self.download_catalog(&Source::Episode(episode), cookie);
        }
        if detail
            .rights
            .as_ref()
            .is_some_and(|rights| rights.download == Some(0))
        {
            return Err(RequestError::Unavailable(
                "哔哩哔哩限制了此视频的缓存。".into(),
            ));
        }
        if detail
            .rights
            .as_ref()
            .is_some_and(|rights| rights.is_stein_gate != 0)
        {
            return Err(RequestError::Unavailable("暂不支持缓存互动视频。".into()));
        }
        if cookie.is_none() {
            detail
                .check_playback()
                .map_err(|reason| RequestError::Unavailable(reason.into()))?;
        }

        let bvid = canonical_bvid(&detail.bvid).ok_or_else(missing_data)?;
        let aid = detail.aid.and_then(NonZeroU64::new);
        let mut pages: Vec<_> = detail
            .pages
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(|page| video_part(page, &detail.title, detail.pic.as_deref(), &bvid, aid))
            .collect();
        pages.sort_unstable_by_key(|episode| episode.part);
        pages.dedup_by_key(|episode| episode.part);
        let part = link.part.unwrap_or(NonZeroU32::MIN);
        let selected = pages
            .iter()
            .position(|episode| episode.part == part)
            .ok_or_else(|| RequestError::Unavailable(format!("此视频没有可缓存的第 {part} P。")))?;
        let cid = pages[selected].cid;

        if let Some(season) = detail.ugc_season.as_ref() {
            let mut episodes = collection_episodes(season);
            if let Some(selected) = episodes
                .iter()
                .position(|episode| episode.bvid == bvid && episode.cid == cid)
            {
                for page in pages {
                    if let Some(entry) = episodes
                        .iter_mut()
                        .find(|entry| entry.bvid == page.bvid && entry.cid == page.cid)
                    {
                        *entry = Episode {
                            group: entry.group.clone(),
                            ..page
                        };
                    }
                }
                return Ok(Catalog {
                    title: season.title.clone().unwrap_or(detail.title),
                    episodes,
                    selected,
                });
            }
        }
        Ok(Catalog {
            title: detail.title,
            episodes: pages,
            selected,
        })
    }

    fn download_detail(
        &self,
        id: &VideoId,
        cookie: Option<&HeaderValue>,
    ) -> Result<Detail, RequestError> {
        let aid;
        let parameter = match id {
            VideoId::Bv(bvid) => ("bvid", bvid.as_str()),
            VideoId::Av(id) => {
                aid = id.to_string();
                ("aid", aid.as_str())
            }
        };
        let detail: Detail =
            self.download_get("/x/web-interface/view", SITE, &[parameter], cookie)?;
        let matches = match id {
            VideoId::Bv(bvid) => detail.bvid == bvid.as_str(),
            VideoId::Av(aid) => detail.aid == Some(aid.get()),
        };
        matches.then_some(detail).ok_or_else(missing_data)
    }

    pub fn download_streams(
        &self,
        episode: &Episode,
        quality: u32,
        cookie: Option<&HeaderValue>,
    ) -> Result<Streams, RequestError> {
        let playback_id = PlaybackId {
            bvid: &episode.bvid,
            cid: episode.cid,
            episode: episode.episode_id.map(PlaybackEpisode::Bangumi),
            translation: None,
        };
        let referer = episode.referer();
        let mut playback = self.request_playback(
            playback_id,
            quality,
            PlaybackFormat::Dash { try_look: false },
            true,
            cookie,
        )?;
        playback.check_download_access()?;
        let streams = playback.streams(episode.duration_ms, &referer);
        if !streams.video.is_empty() {
            return Ok(streams);
        }

        playback = self.request_playback(
            playback_id,
            quality,
            PlaybackFormat::Progressive,
            true,
            cookie,
        )?;
        playback.check_download_access()?;
        let mut fallback = playback.streams(episode.duration_ms, &referer);
        if fallback.video.is_empty() {
            return Err(RequestError::Unavailable(
                "哔哩哔哩未提供可缓存的视频流。".into(),
            ));
        }
        fallback.volume = fallback.volume.or(streams.volume);
        if fallback.clips.is_empty() {
            fallback.clips = streams.clips;
        }
        Ok(fallback)
    }

    pub(super) fn request_playback(
        &self,
        id: PlaybackId<'_>,
        quality: u32,
        format: PlaybackFormat,
        voice_balance: bool,
        cookie: Option<&HeaderValue>,
    ) -> Result<Playback, RequestError> {
        let cid = id.cid.to_string();
        let quality = quality.to_string();
        let referer = playback_referer(id.bvid, id.episode);
        let mut query = vec![
            ("bvid", id.bvid.as_str()),
            ("cid", cid.as_str()),
            ("qn", quality.as_str()),
            ("fnval", format.fnval()),
            ("fnver", "0"),
            ("fourk", "1"),
            ("voice_balance", if voice_balance { "1" } else { "0" }),
        ];
        if matches!(format, PlaybackFormat::Dash { try_look: true }) {
            query.push(("try_look", "1"));
        }
        if let Some(translation) = id.translation {
            query.push(("cur_language", translation.query_value()));
        }
        if let Some(episode) = id.episode {
            let ep_id;
            let avid;
            let endpoint = match episode {
                PlaybackEpisode::Bangumi(id) => {
                    ep_id = id.to_string();
                    "/pgc/player/web/playurl"
                }
                PlaybackEpisode::Course { id, aid } => {
                    ep_id = id.to_string();
                    avid = aid.to_string();
                    query.push(("avid", avid.as_str()));
                    "/pugv/player/web/playurl"
                }
            };
            query.push(("ep_id", ep_id.as_str()));
            self.download_get(endpoint, &referer, &query, cookie)
        } else {
            if matches!(format, PlaybackFormat::Progressive) {
                query.extend([("platform", "html5"), ("high_quality", "1")]);
            }
            if id.translation.is_some() {
                query.push(("web_location", "1315873"));
                let signed = self.sign_wbi_query(
                    query
                        .into_iter()
                        .map(|(key, value)| (key, value.to_owned())),
                    cookie,
                )?;
                let signed: Vec<_> = signed
                    .iter()
                    .map(|(key, value)| (*key, value.as_str()))
                    .collect();
                return self.download_get("/x/player/wbi/playurl", &referer, &signed, cookie);
            }
            self.download_get("/x/player/playurl", &referer, &query, cookie)
        }
    }

    pub fn cast_media(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        episode: Option<PlaybackEpisode>,
        quality: u32,
        cookie: Option<&HeaderValue>,
    ) -> Result<Media, RequestError> {
        let id = PlaybackId { bvid, cid, episode, translation: None };
        let mut playback = self.request_playback(id, quality, PlaybackFormat::Progressive, false, cookie)?;
        playback.check_access()?;
        let format = playback.format.take().unwrap_or_default();
        let track = if format.starts_with("flv") {
            None
        } else {
            playback.progressive()
                .filter(|entry| entry.durl.len() == 1)
                .filter_map(|entry| entry.into_quality(&format, &BTreeMap::new()))
                .min_by_key(|entry| (entry.id > quality, entry.id.abs_diff(quality)))
                .and_then(|entry| entry.tracks.into_iter().next())
        };
        let track = track.ok_or_else(|| RequestError::Unavailable("此视频没有可投屏的 MP4 播放流。".into()))?;
        Ok(Media {
            candidates: track.urls.into_iter().map(|url| MediaCandidate { url, audio: None }).collect(),
            referer: playback_referer(bvid, episode),
        })
    }

    pub fn download_danmaku(
        &self,
        episode: &Episode,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<u8>, RequestError> {
        let cid = episode.cid.to_string();
        let aid = episode.aid.map(|aid| aid.to_string());
        let referer = episode.referer();
        let mut data = Vec::new();
        for index in 1..=episode.duration_ms.div_ceil(360_000).max(1) {
            let index = index.to_string();
            let mut query = vec![
                ("type", "1"),
                ("oid", cid.as_str()),
                ("segment_index", index.as_str()),
            ];
            if let Some(aid) = aid.as_deref() {
                query.push(("pid", aid));
            }
            let mut response =
                self.authenticated_response(API, "/x/v2/dm/web/seg.so", &referer, &query, cookie)?;
            let bytes = response
                .read_bytes(4 * 1024 * 1024)
                .map_err(http_error)?;
            super::danmaku::decode_segment(&bytes)
                .map_err(|_| RequestError::Retryable("哔哩哔哩返回的弹幕格式无效。".into()))?;
            data.extend(bytes);
        }
        Ok(data)
    }

    pub fn download_play_info(
        &self,
        episode: &Episode,
        cookie: Option<&HeaderValue>,
    ) -> Result<PlayInfo, RequestError> {
        let referer = episode.referer();
        let mut data = self.play_info(&episode.bvid, episode.cid, &referer, cookie, None)?;
        let mut subtitles = Vec::new();
        for track in data.take_subtitles() {
            let json = self.subtitle_body(&track, &referer)?;
            let vtt = export_bilibili(&json, SubtitleFormat::WebVtt).map_err(|error| {
                RequestError::Retryable(format!("哔哩哔哩返回的字幕格式无效（{error}）。"))
            })?;
            subtitles.push(Subtitle {
                label: track.label,
                vtt,
                automatic: track.automatic,
            });
        }
        let chapters = sorted_markers(
            data.view_points
                .unwrap_or_default()
                .into_iter()
                .filter_map(|point| {
                    marker(point.from, point.to, point.content.unwrap_or_default())
                }),
        );
        Ok(PlayInfo {
            subtitles,
            chapters,
        })
    }

    pub fn download_sponsor(&self, episode: &Episode) -> Result<Vec<Marker>, RequestError> {
        if episode.episode_id.is_some() {
            return Ok(Vec::new());
        }

        let duration = episode.duration_ms as f64 / 1000.;
        Ok(sorted_markers(
            self.default_community_segments(&episode.bvid, episode.cid)?
                .into_iter()
                .map(|segment| {
                    let [start, end] = segment.spec.behavior().times(duration);
                    Marker {
                        start,
                        end,
                        title: segment.description.unwrap_or_else(|| segment.spec.category().label().into()),
                    }
                }),
        ))
    }

    pub fn download_group(
        &self,
        episode: &Episode,
        cookie: Option<&HeaderValue>,
    ) -> Result<Option<Group>, RequestError> {
        if let Some(id) = episode.episode_id {
            let catalog = self.download_catalog(&Source::Episode(id), cookie)?;
            return Ok(catalog
                .episodes
                .into_iter()
                .nth(catalog.selected)
                .and_then(|episode| episode.group));
        }
        let detail = self.download_detail(&VideoId::Bv(episode.bvid.clone()), cookie)?;
        Ok(detail
            .ugc_season
            .as_ref()
            .into_iter()
            .flat_map(collection_episodes)
            .find(|entry| entry.bvid == episode.bvid && entry.cid == episode.cid)
            .and_then(|entry| entry.group))
    }

    fn download_get<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        referer: &str,
        query: &[(&str, &str)],
        cookie: Option<&HeaderValue>,
    ) -> Result<T, RequestError> {
        self.authenticated_get(API, endpoint, referer, query, cookie)
    }

    pub(super) fn authenticated_get<T: DeserializeOwned>(
        &self,
        origin: &str,
        endpoint: &str,
        referer: &str,
        query: &[(&str, &str)],
        cookie: Option<&HeaderValue>,
    ) -> Result<T, RequestError> {
        let envelope: AuthenticatedEnvelope<T> = self
            .authenticated_response(origin, endpoint, referer, query, cookie)?
            .read_json()
            .map_err(http_error)?;
        if envelope.code != 0 {
            return Err(api_error(envelope.code, envelope.message));
        }
        envelope
            .result
            .or(envelope.data)
            .ok_or_else(|| RequestError::Retryable("哔哩哔哩未返回所需的数据。".into()))
    }

    pub(super) fn authenticated_response(
        &self,
        origin: &str,
        endpoint: &str,
        referer: &str,
        query: &[(&str, &str)],
        cookie: Option<&HeaderValue>,
    ) -> Result<Response, RequestError> {
        let mut request = self
            .transport
            .get(format!("{origin}{endpoint}"))
            .no_redirect()
            .query_pairs(query.iter().copied())
            .header(header::REFERER, referer)
            .header(header::ACCEPT, "application/json");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        let response = request.call().map_err(http_error)?;
        if response.status().is_redirection() {
            return Err(RequestError::Retryable("哔哩哔哩重定向了数据请求。".into()));
        }
        Ok(response)
    }
}

#[derive(Deserialize)]
struct AuthenticatedEnvelope<T> {
    code: i32,
    message: Option<String>,
    data: Option<T>,
    result: Option<T>,
}

fn collection_episodes(season: &Season) -> Vec<Episode> {
    let Some(id) = season.id.and_then(NonZeroU64::new) else {
        return Vec::new();
    };
    let group_title = season.title.as_deref().unwrap_or("合集");
    let mut episodes = Vec::new();
    let mut seen = HashSet::new();
    for entry in season
        .sections
        .iter()
        .flatten()
        .flat_map(|section| section.episodes.iter().flatten())
    {
        let Some(bvid) = entry.bvid.as_deref().and_then(canonical_bvid) else {
            continue;
        };
        let arc = entry.arc.as_ref();
        let title = arc
            .and_then(|arc| arc.title.as_deref())
            .or(entry.title.as_deref())
            .unwrap_or(bvid.as_str());
        let cover = arc.and_then(|arc| arc.pic.as_deref());
        let aid = entry
            .aid
            .or_else(|| arc.and_then(|arc| arc.aid))
            .and_then(NonZeroU64::new);
        let mut parts: Vec<_> = entry
            .pages
            .iter()
            .flatten()
            .chain(entry.page.iter())
            .filter_map(|page| video_part(page, title, cover, &bvid, aid))
            .collect();
        if parts.is_empty()
            && let Some(cid) = entry.cid.and_then(NonZeroU64::new)
        {
            parts.push(Episode {
                bvid: bvid.clone(),
                aid,
                cid,
                part: NonZeroU32::MIN,
                episode_id: None,
                video_title: title.to_owned(),
                title: entry.title.clone().unwrap_or_else(|| title.to_owned()),
                cover: cover.and_then(normalized_cover),
                duration_ms: arc
                    .and_then(|arc| arc.duration)
                    .unwrap_or_default()
                    .saturating_mul(1000),
                group: None,
            });
        }
        parts.sort_by_key(|episode| episode.part);
        for mut episode in parts {
            if !seen.insert((episode.bvid.clone(), episode.cid)) {
                continue;
            }
            episode.group = Some(Group {
                kind: GroupKind::Collection,
                id,
                title: group_title.to_owned(),
                order: u32::try_from(episodes.len()).unwrap_or(u32::MAX),
            });
            episodes.push(episode);
        }
    }
    episodes
}

fn video_part(
    page: &Page,
    video_title: &str,
    cover: Option<&str>,
    bvid: &Bvid,
    aid: Option<NonZeroU64>,
) -> Option<Episode> {
    let part = page.page.and_then(NonZeroU32::new)?;
    let cid = page.cid.and_then(NonZeroU64::new)?;
    Some(Episode {
        bvid: bvid.clone(),
        aid,
        cid,
        part,
        episode_id: None,
        video_title: video_title.to_owned(),
        title: page
            .part
            .clone()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| video_title.to_owned()),
        cover: cover.and_then(normalized_cover),
        duration_ms: page.duration.unwrap_or_default().saturating_mul(1000),
        group: None,
    })
}

#[derive(Clone, Copy)]
pub(super) struct PlaybackId<'a> {
    pub bvid: &'a Bvid,
    pub cid: NonZeroU64,
    pub episode: Option<PlaybackEpisode>,
    pub translation: Option<&'a AudioTranslation>,
}

pub(super) fn playback_referer(bvid: &Bvid, episode: Option<PlaybackEpisode>) -> String {
    match episode {
        Some(episode) => episode.referer(),
        None => format!("{SITE}video/{bvid}/"),
    }
}

#[derive(Clone, Copy)]
pub(super) enum PlaybackFormat {
    Dash { try_look: bool },
    Progressive,
}

impl PlaybackFormat {
    fn fnval(self) -> &'static str {
        match self {
            Self::Dash { .. } => "4048",
            Self::Progressive => "0",
        }
    }
}

#[derive(Deserialize)]
pub(super) struct Playback {
    is_preview: Option<Flag>,
    accept_description: Option<Vec<String>>,
    is_drm: Option<Flag>,
    error_code: Option<i32>,
    code: Option<i32>,
    message: Option<String>,
    quality: Option<u32>,
    format: Option<String>,
    timelength: Option<u64>,
    last_play_cid: Option<u64>,
    last_play_time: Option<i64>,
    watch_progress: Option<WireWatchProgress>,
    play_view_business_info: Option<WirePlaybackBusinessInfo>,
    pub dash: Option<Dash>,
    pub video_codecid: Option<u32>,
    pub language: Option<WireTranslations>,
    pub cur_language: Option<TranslationCode>,
    durl: Option<Vec<Progressive>>,
    durls: Option<Vec<ProgressiveQuality>>,
    support_formats: Option<Vec<WireQuality>>,
    volume: Option<Volume>,
    clip_info_list: Option<Vec<WireClip>>,
}

#[derive(Deserialize)]
struct WirePlaybackBusinessInfo {
    user_status: Option<WirePlaybackUserStatus>,
}

#[derive(Deserialize)]
struct WirePlaybackUserStatus {
    watch_progress: Option<WireWatchProgress>,
}

#[derive(Deserialize)]
struct WireWatchProgress {
    current_watch_progress: Option<i64>,
    current_progress: Option<i64>,
}

impl Playback {
    pub(super) fn resume_position(&self, cid: NonZeroU64) -> Option<Duration> {
        let millis = if self.last_play_cid == Some(cid.get()) {
            self.last_play_time
        } else {
            self.watch_progress
                .as_ref()
                .or_else(|| {
                    self.play_view_business_info
                        .as_ref()?
                        .user_status
                        .as_ref()?
                        .watch_progress
                        .as_ref()
                })
                .and_then(|progress| progress.current_watch_progress.or(progress.current_progress))
        }?;
        u64::try_from(millis).ok().and_then(NonZeroU64::new)
            .map(|millis| Duration::from_millis(millis.get()))
    }

    pub(super) fn preview(&self) -> bool {
        self.is_preview.as_ref().is_some_and(|flag| flag.enabled())
            || self.accept_description.iter().flatten().any(|label| label.contains("试看"))
    }

    fn check_download_access(&mut self) -> Result<(), RequestError> {
        self.check_access()?;
        if self.preview() {
            return Err(RequestError::Unavailable("哔哩哔哩只提供此视频的试看内容。".into()));
        }
        Ok(())
    }

    pub(super) fn check_access(&mut self) -> Result<(), RequestError> {
        if self.is_drm.take().is_some_and(Flag::enabled) {
            return Err(RequestError::Unavailable("此视频使用 DRM 保护。".into()));
        }
        let error = self
            .error_code
            .into_iter()
            .chain(self.code)
            .find(|&code| code != 0);
        if let Some(code) = error {
            return Err(api_error(code, self.message.take()));
        }
        Ok(())
    }

    pub(super) fn labels(&mut self) -> BTreeMap<u32, String> {
        self.support_formats
            .take()
            .into_iter()
            .flatten()
            .filter_map(|format| Some((format.quality, format.new_description?)))
            .collect()
    }

    pub(super) fn progressive(&mut self) -> impl Iterator<Item = ProgressiveQuality> {
        self.durls.take().into_iter().flatten().chain(
            self.quality
                .zip(self.durl.take())
                .map(|(quality, durl)| ProgressiveQuality { quality, durl }),
        )
    }

    pub(super) fn pgc_segments(&self) -> impl Iterator<Item = PgcSegment> {
        self.clip_info_list.iter().flatten().filter_map(|clip| {
            Some(PgcSegment {
                kind: clip.kind()?,
                interval: Interval::new(clip.start, clip.end)?,
            })
        })
    }

    fn streams(mut self, duration_ms: u64, referer: &str) -> Streams {
        let duration_ms = self
            .timelength
            .filter(|&duration| duration > 0)
            .or_else(|| {
                self.dash
                    .as_ref()?
                    .duration
                    .map(|seconds| seconds.saturating_mul(1000))
            })
            .unwrap_or(duration_ms);
        let labels = self.labels();
        let mut video = Vec::new();
        let mut audio = Vec::new();
        if let Some(mut dash) = self.dash.take() {
            let representations = dash.video.take().unwrap_or_default();
            video = dash_qualities(representations, &labels, duration_ms, true);
            if !video.is_empty() {
                audio = dash_qualities(dash.audio_tracks(), &labels, duration_ms, false);
                audio.sort_by_key(|quality| {
                    std::cmp::Reverse(match quality.id {
                        30251 => u32::MAX,
                        30250 => u32::MAX - 1,
                        id => id,
                    })
                });
            }
        }
        if video.is_empty() {
            let format = self.format.take().unwrap_or_else(|| "progressive".into());
            video = self
                .progressive()
                .filter_map(|quality| quality.into_quality(&format, &labels))
                .collect();
            video.sort_by_key(|quality| std::cmp::Reverse(quality.id));
            video.dedup_by_key(|quality| quality.id);
        }

        let clips = sorted_markers(
            self.clip_info_list
                .into_iter()
                .flatten()
                .filter_map(|clip| {
                    let title = match clip.kind() {
                        Some(PgcKind::Opening) => "片头",
                        Some(PgcKind::Ending) => "片尾",
                        None => "片段",
                    };
                    marker(clip.start, clip.end, title.to_owned())
                }),
        );
        Streams {
            video,
            audio,
            referer: referer.to_owned(),
            duration_ms,
            volume: self.volume,
            clips,
        }
    }
}

#[derive(Deserialize)]
pub(super) struct Dash {
    duration: Option<u64>,
    pub video: Option<Vec<Representation>>,
    audio: Option<Vec<Representation>>,
    dolby: Option<Dolby>,
    flac: Option<Flac>,
}

impl Dash {
    pub(super) fn audio_tracks(self) -> impl Iterator<Item = Representation> {
        self.audio
            .into_iter()
            .flatten()
            .chain(
                self.dolby
                    .into_iter()
                    .flat_map(|dolby| dolby.audio.into_iter().flatten()),
            )
            .chain(self.flac.and_then(|flac| flac.audio))
    }
}

#[derive(Deserialize)]
struct Dolby {
    audio: Option<Vec<Representation>>,
}

#[derive(Deserialize)]
struct Flac {
    audio: Option<Representation>,
}

#[derive(Deserialize)]
pub(super) struct Representation {
    pub id: u32,
    pub codecs: Option<String>,
    pub codecid: Option<u32>,
    bandwidth: Option<u64>,
    size: Option<u64>,
    base_url: Option<String>,
    backup_url: Option<Vec<String>>,
    #[serde(rename = "baseUrl")]
    camel_base_url: Option<String>,
    #[serde(rename = "backupUrl")]
    camel_backup_url: Option<Vec<String>>,
}

impl Representation {
    pub(super) fn urls(&mut self) -> Vec<String> {
        stream_urls(
            self.base_url
                .take()
                .into_iter()
                .chain(self.camel_base_url.take())
                .chain(self.backup_url.take().into_iter().flatten())
                .chain(self.camel_backup_url.take().into_iter().flatten()),
        )
    }
}

fn dash_qualities(
    representations: impl IntoIterator<Item = Representation>,
    labels: &BTreeMap<u32, String>,
    duration_ms: u64,
    is_video: bool,
) -> Vec<Quality> {
    let mut tracks = BTreeMap::new();
    for mut representation in representations {
        let urls = representation.urls();
        let codec = representation.codecs.as_deref().unwrap_or_default();
        let Some(url) = urls.first() else { continue };
        let id = representation.id;
        let filename = track_filename(url);
        let priority = (
            representation.codecid == Some(7) || codec.starts_with("avc"),
            representation.bandwidth.unwrap_or_default(),
        );
        let role = if is_video { "video" } else { "audio" };
        let candidate = Track {
            urls,
            size: representation.size.filter(|&size| size > 0),
            duration_ms,
            identity: format!("dash:{role}:{id}:{codec}:{filename}"),
        };
        let (current_priority, current) = tracks.entry(id).or_insert_with(|| (priority, None));
        if current.is_none() || priority > *current_priority {
            *current = Some(candidate);
            *current_priority = priority;
        }
    }
    tracks
        .into_iter()
        .rev()
        .filter_map(|(id, (_, track))| {
            let label = if is_video {
                video_label(labels, id)
            } else {
                audio_label(id)
            };
            Some(Quality {
                id,
                label,
                tracks: vec![track?],
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct WireQuality {
    quality: u32,
    new_description: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct ProgressiveQuality {
    quality: u32,
    durl: Vec<Progressive>,
}

#[derive(Deserialize)]
struct Progressive {
    order: Option<u32>,
    size: Option<u64>,
    length: Option<u64>,
    url: Option<String>,
    backup_url: Option<Vec<String>>,
    md5: Option<String>,
}

impl ProgressiveQuality {
    pub(super) fn into_quality(
        mut self,
        format: &str,
        labels: &BTreeMap<u32, String>,
    ) -> Option<Quality> {
        self.durl.sort_by_key(|segment| segment.order);
        let tracks: Option<Vec<_>> = self
            .durl
            .into_iter()
            .enumerate()
            .map(|(index, segment)| {
                let urls = stream_urls(
                    segment
                        .url
                        .into_iter()
                        .chain(segment.backup_url.into_iter().flatten()),
                );
                let url = urls.first()?;
                let content_id = segment
                    .md5
                    .filter(|md5| {
                        md5.len() == 32 && md5.bytes().all(|byte| byte.is_ascii_hexdigit())
                    })
                    .unwrap_or_else(|| track_filename(url));
                Some(Track {
                    urls,
                    size: segment.size.filter(|&size| size > 0),
                    duration_ms: segment.length.unwrap_or_default(),
                    identity: format!("progressive:{format}:{}:{index}:{content_id}", self.quality),
                })
            })
            .collect();
        let tracks = tracks.filter(|tracks| !tracks.is_empty())?;
        Some(Quality {
            id: self.quality,
            label: video_label(labels, self.quality),
            tracks,
        })
    }
}

fn stream_urls(urls: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut valid = Vec::new();
    for url in urls {
        if let Some(url) = public_https_url(&url).map(String::from)
            && !valid.contains(&url)
        {
            valid.push(url);
        }
    }
    valid
}

fn track_filename(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|url| url.path_segments()?.next_back().map(str::to_owned))
        .unwrap_or_default()
}

pub(super) fn video_label(labels: &BTreeMap<u32, String>, id: u32) -> String {
    labels
        .get(&id)
        .filter(|label| !label.is_empty())
        .cloned()
        .unwrap_or_else(|| {
            VideoQuality::from_code(id).map_or_else(
                || format!("画质 {id}"),
                |quality| quality.label().to_owned(),
            )
        })
}

pub(super) fn audio_label(id: u32) -> String {
    AudioQuality::from_code(id).map_or_else(
        || format!("音质 {id}"),
        |quality| quality.label().to_owned(),
    )
}

#[derive(Deserialize)]
struct WireClip {
    start: f64,
    end: f64,
    #[serde(rename = "clipType")]
    clip_type: Option<String>,
}

impl WireClip {
    fn kind(&self) -> Option<PgcKind> {
        PgcKind::from_wire(self.clip_type.as_deref()?)
    }
}

fn marker(start: f64, end: f64, title: String) -> Option<Marker> {
    (start.is_finite() && end.is_finite() && start >= 0.0 && end >= start).then_some(Marker {
        start,
        end,
        title,
    })
}

fn sorted_markers(markers: impl IntoIterator<Item = Marker>) -> Vec<Marker> {
    let mut markers: Vec<_> = markers.into_iter().collect();
    markers.sort_by(|left, right| left.start.total_cmp(&right.start));
    markers
}

fn normalized_cover(url: &str) -> Option<String> {
    cover_url(url).map(Into::into)
}

pub(super) fn public_https_url(url: &str) -> Option<Url> {
    if url.starts_with("//") {
        https_url(&format!("https:{url}"))
    } else if let Some(path) = url.strip_prefix("http://") {
        https_url(&format!("https://{path}"))
    } else {
        https_url(url)
    }
}

fn missing_data() -> RequestError {
    RequestError::Retryable("哔哩哔哩未返回所需的缓存数据。".into())
}
