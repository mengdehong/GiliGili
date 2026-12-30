use std::{
    collections::{BTreeMap, HashMap, HashSet},
    num::{NonZeroU32, NonZeroU64},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use app_core::{
    download::*,
    pgc::Season as PgcSeason,
    segments::{Interval, PgcKind, PgcSegment, Segments},
};
use media_core::source::{Media, MediaCandidate, TrackVolume};

use reqwest::{
    StatusCode,
    blocking::Response,
    header::{self, HeaderValue},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::value::RawValue;
use url::Url;

use super::{
    API, Api, Detail, Envelope, Flag, Page, RequestError, SITE, Season, SeasonEpisode, api_error,
    canonical_bvid, cover_url, http_error, image_url,
    links::{Bvid, VideoId, VideoLink},
    pgc::{PlaybackEpisode, SeasonCatalog, SeasonLink},
    segments::pgc_kind,
    streams::{
        AudioQuality, AudioTranslation, PartialReason, PlaybackAccess, PlaybackRestriction,
        TranslationCode, VideoQuality, WireTranslations,
    },
};
use crate::bilibili::network::{HttpError, ResponseRead};

impl Downloads for Api {
    fn download_catalog(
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
        pgc_catalog(self.season(link, cookie)?)
            .ok_or_else(|| RequestError::Unavailable("哔哩哔哩未提供可缓存的所选剧集。".into()))
    }

    fn download_streams(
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
        let referer = episode_referer(episode);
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

        playback =
            self.request_playback(playback_id, quality, PlaybackFormat::Progressive, true, cookie)?;
        playback.check_download_access()?;
        let mut fallback = playback.streams(episode.duration_ms, &referer);
        if fallback.video.is_empty() {
            return Err(RequestError::Unavailable("哔哩哔哩未提供可缓存的视频流。".into()));
        }
        fallback.volume = fallback.volume.or(streams.volume);
        if fallback.clips.is_empty() {
            fallback.clips = streams.clips;
        }
        Ok(fallback)
    }
}

impl app_core::cast::Casting for Api {
    fn discover_cast_devices(
        &self,
        protocol: app_core::cast::Protocol,
    ) -> Result<Vec<app_core::cast::Device>, String> {
        crate::cast::discover(protocol)
    }

    fn cast_media(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        episode: Option<PlaybackEpisode>,
        quality: u32,
        cookie: Option<&HeaderValue>,
    ) -> Result<Media, RequestError> {
        let id = PlaybackId { bvid, cid, episode, translation: None };
        let mut playback =
            self.request_playback(id, quality, PlaybackFormat::Progressive, false, cookie)?;
        playback.check_access()?;
        playback.require_complete_segments()?;
        let format = playback.format.take().unwrap_or_default();
        let track = if format.starts_with("flv") {
            None
        } else {
            playback
                .progressive()
                .filter(|entry| entry.durl.len() == 1)
                .filter_map(|entry| entry.into_quality(&format, &BTreeMap::new()))
                .min_by_key(|entry| (entry.id > quality, entry.id.abs_diff(quality)))
                .and_then(|entry| entry.tracks.into_iter().next())
        };
        let track =
            track.ok_or_else(|| RequestError::Unavailable("此视频没有可投屏的 MP4 播放流。".into()))?;
        Ok(Media {
            audio_key: None,
            volume: None,
            candidates: track
                .urls
                .into_iter()
                .map(|url| MediaCandidate { url, audio: None })
                .collect(),
            referer: playback_referer(bvid, episode),
        })
    }
}

const DANMAKU_SEGMENT_CONCURRENCY: usize = 6;

impl OfflineDownloads for Api {
    fn download_danmaku(
        &self,
        episode: &Episode,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<u8>, RequestError> {
        self.download_danmaku_from(API, episode, cookie)
    }

    fn download_play_info(
        &self,
        episode: &Episode,
        cookie: Option<&HeaderValue>,
    ) -> Result<PlayInfo, RequestError> {
        let referer = episode_referer(episode);
        let data = self.cached_play_info(&episode.bvid, episode.cid, &referer, cookie, None)?;
        let mut subtitles = Vec::new();
        let tracks = self.tracks_from_info(&data, episode.aid, &referer);
        let mut subtitles_incomplete = tracks.is_err();
        let mut remaining = self.budget.extra_limit(8 * 1024 * 1024);
        for (index, track) in tracks.unwrap_or_default().into_iter().enumerate() {
            if index >= self.budget.extra_limit(app_core::subtitles::MAX_TRACKS)
                || remaining == 0
                || app_core::network::ReadContext::current().cancelled()
            {
                subtitles_incomplete = true;
                break;
            }
            let Ok(vtt) = self.cached_subtitle(&track, &referer) else {
                subtitles_incomplete = true;
                continue;
            };
            if vtt.len() > remaining.min(self.budget.extra_limit(app_core::subtitles::MAX_TRACK_BYTES)) {
                subtitles_incomplete = true;
                break;
            }
            remaining -= vtt.len();
            subtitles.push(Subtitle {
                label: track.label,
                vtt,
                automatic: track.automatic,
            });
        }
        let chapters = super::timeline::chapters(&data.view_points)
            .into_iter()
            .map(|chapter| Marker {
                start: chapter.start,
                end: chapter.end,
                title: chapter.title,
            })
            .collect();
        Ok(PlayInfo { subtitles, chapters, subtitles_incomplete })
    }

    fn download_sponsor(&self, server: &Url, episode: &Episode) -> Result<Vec<Marker>, RequestError> {
        if episode.episode_id.is_some() {
            return Ok(Vec::new());
        }

        let duration = episode.duration_ms as f64 / 1000.;
        Ok(sorted_markers(
            self.community_segments(server, &episode.bvid, episode.cid, false)?
                .into_iter()
                .map(|segment| {
                    let [start, end] = segment.spec.behavior().times(duration);
                    Marker {
                        start,
                        end,
                        title: segment
                            .description
                            .unwrap_or_else(|| segment.spec.category().label().into()),
                    }
                }),
        ))
    }

    fn download_group(
        &self,
        episode: &Episode,
        cookie: Option<&HeaderValue>,
    ) -> Result<Option<Group>, RequestError> {
        if let Some(id) = episode.episode_id {
            let catalog = self.download_catalog(&Source::Episode(id), cookie)?;
            return Ok(catalog
                .episode(catalog.selected)
                .and_then(|episode| episode.group.clone()));
        }
        let detail = self.download_detail(&VideoId::Bv(episode.bvid.clone()), cookie)?;
        Ok(detail
            .ugc_season
            .as_ref()
            .into_iter()
            .flat_map(collection_groups)
            .flat_map(|(_, episodes)| episodes)
            .find(|entry| entry.bvid == episode.bvid && entry.cid == episode.cid)
            .and_then(|entry| entry.group))
    }

    fn media_transport(&self) -> Box<dyn app_core::offline::MediaTransport> {
        Box::new(crate::offline::Transport::new())
    }
}

fn episode_referer(episode: &Episode) -> String {
    playback_referer(&episode.bvid, episode.episode_id.map(PlaybackEpisode::Bangumi))
}

impl Api {
    fn download_danmaku_from(
        &self,
        origin: &str,
        episode: &Episode,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<u8>, RequestError> {
        let count = episode.duration_ms.div_ceil(360_000).max(1);
        let total = usize::try_from(count)
            .map_err(|_| RequestError::Unavailable("视频时长超出可下载弹幕分段范围。".into()))?;
        let cid = episode.cid.to_string();
        let aid = episode.aid.map(|aid| aid.to_string());
        let referer = episode_referer(episode);

        let fetch_segment = |index: u64| -> Result<Option<Vec<u8>>, RequestError> {
            let index = index.to_string();
            let mut query =
                vec![("type", "1"), ("oid", cid.as_str()), ("segment_index", index.as_str())];
            if let Some(aid) = aid.as_deref() {
                query.push(("pid", aid));
            }
            let mut request = self
                .transport
                .get(format!("{origin}/x/v2/dm/web/seg.so"))
                .no_redirect()
                .query_pairs(query.iter().copied())
                .header(header::REFERER, &referer);
            if let Some(cookie) = cookie {
                request = request.header(header::COOKIE, cookie);
            }
            let response = request.call().map_err(http_error)?;
            let url = response.url().clone();
            read_danmaku_segment(response, |code| self.transport.observe_api_code(&url, code))
        };

        if total == 1 {
            return Ok(fetch_segment(1)?.unwrap_or_default());
        }

        let parent = app_core::network::ReadContext::current();
        let scope = parent.child_scope();
        let context = scope.context(parent.priority);
        let workers = total.min(DANMAKU_SEGMENT_CONCURRENCY);
        let next = AtomicUsize::new(0);
        let slots: Mutex<Vec<(usize, Vec<u8>)>> = Mutex::new(Vec::new());
        let first_error: Mutex<Option<RequestError>> = Mutex::new(None);

        let run_worker = || {
            context.run(|| {
                loop {
                    if context.cancelled() {
                        break;
                    }
                    let slot = next.fetch_add(1, Ordering::Relaxed);
                    if slot >= total {
                        break;
                    }
                    match fetch_segment((slot + 1) as u64) {
                        Ok(bytes) => {
                            if let Some(bytes) = bytes {
                                slots.lock().unwrap_or_else(PoisonError::into_inner).push((slot, bytes));
                            }
                        }
                        Err(error) => {
                            let mut guard = first_error.lock().unwrap_or_else(PoisonError::into_inner);
                            if guard.is_none() {
                                *guard = Some(error);
                                scope.cancel();
                            }
                            break;
                        }
                    }
                }
            });
        };

        thread::scope(|threads| {
            let mut handles = Vec::with_capacity(workers.saturating_sub(1));
            for _ in 1..workers {
                handles.push(threads.spawn(run_worker));
            }
            run_worker();
            for handle in handles {
                if handle.join().is_err() {
                    let mut guard = first_error.lock().unwrap_or_else(PoisonError::into_inner);
                    if guard.is_none() {
                        *guard = Some(RequestError::Retryable("弹幕分段下载失败，请重试。".into()));
                        scope.cancel();
                    }
                }
            }
        });

        if let Some(error) = first_error.into_inner().unwrap_or_else(PoisonError::into_inner) {
            return Err(error);
        }
        if parent.cancelled() {
            return Err(http_error(HttpError::Cancelled));
        }

        let mut segments = slots.into_inner().unwrap_or_else(PoisonError::into_inner);
        segments.sort_unstable_by_key(|(slot, _)| *slot);
        let capacity = segments.iter().map(|(_, bytes)| bytes.len()).sum();
        let mut data = Vec::with_capacity(capacity);
        for (_, bytes) in segments {
            data.extend_from_slice(&bytes);
        }
        Ok(data)
    }

    fn download_video_catalog(
        &self,
        link: &VideoLink,
        cookie: Option<&HeaderValue>,
    ) -> Result<Catalog, RequestError> {
        let detail = self.download_detail(&link.id, cookie)?;
        if detail.redirect_url.as_ref().is_some_and(|url| !url.is_empty()) {
            let episode = detail.redirected_episode().ok_or_else(|| {
                RequestError::Unavailable("此视频需要跳转到哔哩哔哩的其他页面。".into())
            })?;
            return self.download_catalog(&Source::Episode(episode), cookie);
        }
        if detail.rights.as_ref().is_some_and(|rights| rights.download == Some(0)) {
            return Err(RequestError::Unavailable("哔哩哔哩限制了此视频的缓存。".into()));
        }
        if detail.rights.as_ref().is_some_and(|rights| rights.is_stein_gate != 0) {
            return Err(RequestError::Unavailable("暂不支持缓存互动视频。".into()));
        }
        if cookie.is_none() {
            detail
                .check_playback()
                .map_err(|reason| RequestError::Unavailable(reason.into()))?;
        }

        video_catalog(&detail, link.part.unwrap_or(NonZeroU32::MIN))
    }

    fn download_detail(
        &self,
        id: &VideoId,
        cookie: Option<&HeaderValue>,
    ) -> Result<Detail, RequestError> {
        self.video_detail(id, cookie, cookie.is_some())
    }

    pub(super) fn request_playback(
        &self,
        id: PlaybackId<'_>,
        quality: u32,
        format: PlaybackFormat,
        voice_balance: bool,
        cookie: Option<&HeaderValue>,
    ) -> Result<Playback, RequestError> {
        self.playback_response(id, quality, format, voice_balance, cookie)?
            .into_data(api_error)
    }

    pub(super) fn request_online_playback(
        &self,
        id: PlaybackId<'_>,
        quality: u32,
        format: PlaybackFormat,
        cookie: Option<&HeaderValue>,
    ) -> Result<Playback, RequestError> {
        self.playback_response(id, quality, format, false, cookie)?
            .into_data(|code, message| online_error(id.episode, code, message))
    }

    fn playback_response(
        &self,
        id: PlaybackId<'_>,
        quality: u32,
        format: PlaybackFormat,
        voice_balance: bool,
        cookie: Option<&HeaderValue>,
    ) -> Result<AuthenticatedEnvelope<Playback>, RequestError> {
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
            self.authenticated_envelope(API, endpoint, &referer, &query, cookie)
        } else {
            if matches!(format, PlaybackFormat::Progressive) {
                query.extend([("platform", "html5"), ("high_quality", "1")]);
            }
            if id.translation.is_some() || matches!(format, PlaybackFormat::WebDash) {
                query.push(("web_location", "1315873"));
                let signed = self.sign_wbi_query(
                    query.into_iter().map(|(key, value)| (key, value.to_owned())),
                    cookie,
                )?;
                let signed: Vec<_> = signed.iter().map(|(key, value)| (*key, value.as_str())).collect();
                return self.authenticated_envelope(
                    API,
                    "/x/player/wbi/playurl",
                    &referer,
                    &signed,
                    cookie,
                );
            }
            self.authenticated_envelope(API, "/x/player/playurl", &referer, &query, cookie)
        }
    }

    pub(super) fn authenticated_get<T: DeserializeOwned>(
        &self,
        origin: &str,
        endpoint: &str,
        referer: &str,
        query: &[(&str, &str)],
        cookie: Option<&HeaderValue>,
    ) -> Result<T, RequestError> {
        self.authenticated_envelope(origin, endpoint, referer, query, cookie)?
            .into_data(api_error)
    }

    fn authenticated_envelope<T: DeserializeOwned>(
        &self,
        origin: &str,
        endpoint: &str,
        referer: &str,
        query: &[(&str, &str)],
        cookie: Option<&HeaderValue>,
    ) -> Result<AuthenticatedEnvelope<T>, RequestError> {
        let response = self.authenticated_response(origin, endpoint, referer, query, cookie)?;
        let url = response.url().clone();
        let envelope = AuthenticatedEnvelope::read(response)?;
        self.transport.observe_api_code(&url, envelope.code);
        Ok(envelope)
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

fn is_json_response(response: &Response) -> bool {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|content_type| content_type.split(';').next())
        .is_some_and(|media_type| media_type.trim().eq_ignore_ascii_case("application/json"))
}

fn read_danmaku_segment(
    mut response: Response,
    on_api_code: impl FnOnce(i32),
) -> Result<Option<Vec<u8>>, RequestError> {
    if response.status() == StatusCode::NOT_MODIFIED {
        return Ok(None);
    }
    if response.status().is_redirection() {
        return Err(RequestError::Retryable("哔哩哔哩重定向了数据请求。".into()));
    }
    if !response.status().is_success() {
        return Err(http_error(HttpError::StatusCode(response.status().as_u16())));
    }
    if is_json_response(&response) {
        let data: Envelope<serde::de::IgnoredAny> = response.read_json().map_err(http_error)?;
        on_api_code(data.code);
        return Err(if data.code == 0 {
            RequestError::InvalidResponse("哔哩哔哩返回的弹幕格式无效。".into())
        } else {
            api_error(data.code, data.message)
        });
    }
    let bytes = response.read_bytes(4 * 1024 * 1024).map_err(http_error)?;
    super::danmaku::validate_segment(&bytes)
        .map_err(|_| RequestError::InvalidResponse("哔哩哔哩返回的弹幕格式无效。".into()))?;
    Ok(Some(bytes))
}

#[derive(Deserialize)]
pub(super) struct AuthenticatedEnvelope<T> {
    pub(super) code: i32,
    message: Option<String>,
    data: Option<T>,
    result: Option<T>,
}

impl<T: DeserializeOwned> AuthenticatedEnvelope<T> {
    pub(super) fn read(mut response: Response) -> Result<Self, RequestError> {
        if !response.status().is_success() {
            return Err(http_error(HttpError::StatusCode(response.status().as_u16())));
        }
        Self::decode(response.read_json().map_err(http_error)?)
    }

    pub(super) fn decode(
        AuthenticatedEnvelope { code, message, data, result }: AuthenticatedEnvelope<Box<RawValue>>,
    ) -> Result<Self, RequestError> {
        let (data, result) = if code == 0 {
            let parse = |value: Option<Box<RawValue>>| {
                value
                    .map(|value| serde_json::from_str(value.get()))
                    .transpose()
                    .map_err(|error| http_error(error.into()))
            };
            match parse(result)? {
                Some(result) => (None, Some(result)),
                None => (parse(data)?, None),
            }
        } else {
            (None, None)
        };
        Ok(Self { code, message, data, result })
    }
}

impl<T> AuthenticatedEnvelope<T> {
    pub(super) fn into_data(
        self,
        error: impl FnOnce(i32, Option<String>) -> RequestError,
    ) -> Result<T, RequestError> {
        if self.code != 0 {
            return Err(error(self.code, self.message));
        }
        self.result
            .or(self.data)
            .ok_or_else(|| RequestError::InvalidResponse("哔哩哔哩未返回所需的数据。".into()))
    }
}

const PGC_ACCESS_DENIED: i32 = -10403;

fn online_error(episode: Option<PlaybackEpisode>, code: i32, message: Option<String>) -> RequestError {
    let restriction = match (episode, code) {
        (Some(PlaybackEpisode::Bangumi(_)), PGC_ACCESS_DENIED) => PlaybackRestriction::Unspecified,
        (Some(_), 87008) => PlaybackRestriction::Purchase,
        _ => return api_error(code, message),
    };
    RequestError::PlaybackRestricted(restriction)
}

fn pgc_catalog(season: PgcSeason) -> Option<Catalog> {
    let (group, index) = season.selected?;
    let selected = season.sections.get(group)?.episodes.get(index)?;
    let bvid = selected.bvid.clone()?;
    let cid = selected.cid?;
    let mut order = 0_u32;
    let groups = season
        .sections
        .into_iter()
        .map(|section| {
            let episodes = section
                .episodes
                .into_iter()
                .filter_map(|item| {
                    let episode = Episode {
                        bvid: item.bvid?,
                        aid: item.aid,
                        cid: item.cid?,
                        part: NonZeroU32::MIN,
                        episode_id: Some(item.id),
                        video_title: season.title.clone(),
                        title: item.title,
                        cover: item.cover.or_else(|| season.cover.clone()),
                        duration_ms: item.duration_ms,
                        group: Some(Group {
                            kind: GroupKind::Bangumi,
                            season_kind: Some(season.kind),
                            id: season.id,
                            title: season.title.clone(),
                            order,
                        }),
                    };
                    order = order.saturating_add(1);
                    Some(episode)
                })
                .collect();
            (format!("{} · {}", season.title, section.title), episodes)
        })
        .collect();
    Catalog::new(Vec::new(), groups, (&bvid, cid))
}

fn video_catalog(detail: &Detail, part: NonZeroU32) -> Result<Catalog, RequestError> {
    let bvid = canonical_bvid(&detail.bvid).ok_or_else(missing_data)?;
    let aid = detail.aid.and_then(NonZeroU64::new);
    let mut pages: Vec<_> = detail
        .pages
        .iter()
        .flatten()
        .filter_map(|page| video_part(page, &detail.title, detail.pic.as_deref(), &bvid, aid))
        .collect();
    pages.sort_by_key(|episode| episode.part);
    pages.dedup_by_key(|episode| episode.part);
    let cid = pages
        .iter()
        .find(|episode| episode.part == part)
        .map(|episode| episode.cid)
        .ok_or_else(|| RequestError::Unavailable(format!("此视频没有可缓存的第 {part} P。")))?;
    let groups = detail.ugc_season.as_ref().map(collection_groups).unwrap_or_default();
    Catalog::new(pages, groups, (&bvid, cid)).ok_or_else(missing_data)
}

fn collection_groups(season: &Season) -> Vec<(String, Vec<Episode>)> {
    let Some(id) = season.id.and_then(NonZeroU64::new) else {
        return Vec::new();
    };
    let group_title = season.title.as_deref().unwrap_or("合集");
    let mut groups = Vec::new();
    let mut orders = HashMap::new();
    for section in season.sections.iter().flatten() {
        let title = section
            .title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .unwrap_or(group_title);
        let mut archives: Vec<Vec<Episode>> = Vec::new();
        let mut archive_indices = HashMap::new();
        let mut seen = HashSet::new();
        for mut episode in section.episodes.iter().flatten().flat_map(collection_entry_parts) {
            let key = (episode.bvid.clone(), episode.cid);
            if !seen.insert(key.clone()) {
                continue;
            }
            let next_order = u32::try_from(orders.len()).unwrap_or(u32::MAX);
            episode.group = Some(Group {
                kind: GroupKind::Collection,
                season_kind: None,
                id,
                title: group_title.to_owned(),
                order: *orders.entry(key).or_insert(next_order),
            });
            let index = *archive_indices.entry(episode.bvid.clone()).or_insert_with(|| {
                archives.push(Vec::new());
                archives.len() - 1
            });
            if let Some(slot) = archives.get_mut(index) {
                slot.push(episode);
            }
        }
        for archive in &mut archives {
            archive.sort_by_key(|episode| episode.part);
        }
        if archives.len() == 1 {
            groups.extend(archives.into_iter().map(|episodes| (title.to_owned(), episodes)));
            continue;
        }
        let mut singles = Vec::new();
        let mut single_group_index = None;
        for archive in archives {
            if archive.len() == 1 {
                single_group_index.get_or_insert(groups.len());
                singles.extend(archive);
            } else if let Some(first) = archive.first() {
                groups.push((first.video_title.clone(), archive));
            }
        }
        if let Some(index) = single_group_index {
            groups.insert(index, (title.to_owned(), singles));
        }
    }
    groups
}

fn collection_entry_parts(entry: &SeasonEpisode) -> Vec<Episode> {
    let Some(bvid) = entry.bvid.as_deref().and_then(canonical_bvid) else {
        return Vec::new();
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
    parts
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
    WebDash,
    Progressive,
}

impl PlaybackFormat {
    fn fnval(self) -> &'static str {
        match self {
            Self::Dash { .. } | Self::WebDash => "4048",
            Self::Progressive => "0",
        }
    }
}

#[derive(Deserialize)]
pub(super) struct Playback {
    is_preview: Option<Flag>,
    accept_description: Option<Vec<String>>,
    is_drm: Option<Flag>,
    area_limit: Option<Flag>,
    need_pay: Option<Flag>,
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
    pub volume: Option<TrackVolume>,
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
        u64::try_from(millis)
            .ok()
            .and_then(NonZeroU64::new)
            .map(|millis| Duration::from_millis(millis.get()))
    }

    pub(super) fn preview(&self) -> bool {
        self.is_preview.as_ref().is_some_and(|flag| flag.enabled())
            || self
                .accept_description
                .iter()
                .flatten()
                .any(|label| label.contains("试看"))
    }

    fn check_download_access(&mut self) -> Result<(), RequestError> {
        self.check_access()?;
        if self.preview() {
            return Err(RequestError::Unavailable("哔哩哔哩只提供此视频的试看内容。".into()));
        }
        self.require_complete_segments()
    }

    fn require_complete_segments(&mut self) -> Result<(), RequestError> {
        if self.progressive_access().is_limited() {
            return Err(RequestError::Unavailable("当前片源只有部分内容，请稍后重试。".into()));
        }
        Ok(())
    }

    pub(super) fn check_access(&mut self) -> Result<(), RequestError> {
        self.check_drm()?;
        if let Some(code) = self.error_codes().next() {
            return Err(api_error(code, self.message.take()));
        }
        Ok(())
    }

    pub(super) fn online_access(
        &mut self,
        episode: Option<PlaybackEpisode>,
    ) -> Result<PlaybackAccess, RequestError> {
        self.check_drm()?;
        let preview = self.preview();
        let limit = preview.then(|| self.preview_duration()).flatten();
        let restriction = if episode.is_none() {
            PlaybackRestriction::Unspecified
        } else if self.area_limit.is_some_and(Flag::enabled) {
            PlaybackRestriction::Region
        } else if self.need_pay.is_some_and(Flag::enabled) {
            PlaybackRestriction::Purchase
        } else {
            PlaybackRestriction::Unspecified
        };
        if let Some(code) = self.error_codes().next() {
            if code == PGC_ACCESS_DENIED
                && matches!(episode, Some(PlaybackEpisode::Bangumi(_)))
                && self.error_codes().all(|code| code == PGC_ACCESS_DENIED)
                && restriction == PlaybackRestriction::Unspecified
                && self.is_preview.is_some_and(Flag::enabled)
                && matches!(self.is_drm, Some(Flag::Boolean(false) | Flag::Number(0)))
                && let Some(limit) = limit
                && self
                    .timelength
                    .is_some_and(|millis| limit < Duration::from_millis(millis))
            {
                self.dash = None;
                self.durls = None;
                return Ok(PlaybackAccess::Preview { restriction, limit: Some(limit) });
            }
            return if code == PGC_ACCESS_DENIED && restriction != PlaybackRestriction::Unspecified {
                Err(RequestError::PlaybackRestricted(restriction))
            } else {
                Err(online_error(episode, code, self.message.take()))
            };
        }
        if restriction == PlaybackRestriction::Region
            || restriction == PlaybackRestriction::Purchase && !preview
        {
            return Err(RequestError::PlaybackRestricted(restriction));
        }
        Ok(if preview {
            PlaybackAccess::Preview { restriction, limit }
        } else {
            self.progressive_access()
        })
    }

    /// Treat all candidates in a catalog as covering the same interval.
    /// Compare two fields of this response, never a card duration from
    /// another episode. Missing lengths and normal rounding prove nothing.
    fn progressive_access(&mut self) -> PlaybackAccess {
        let Some(total) = self.timelength.filter(|&ms| ms > 0) else {
            return PlaybackAccess::Full;
        };
        let partial = |segments: &[Progressive]| {
            let available = segments
                .iter()
                .try_fold(0_u64, |sum, segment| sum.checked_add(segment.length.filter(|&ms| ms > 0)?))?;
            (available != 0 && total.saturating_sub(available) > (total / 20).max(10_000))
                .then_some(available)
        };
        let has_dash = self
            .dash
            .as_ref()
            .and_then(|dash| dash.video.as_ref())
            .is_some_and(|tracks| !tracks.is_empty());
        let groups = self.durls.iter().flatten().map(|group| group.durl.as_slice());
        let mut spans = self
            .durl
            .as_deref()
            .into_iter()
            .chain(groups)
            .filter(|group| !group.is_empty())
            .map(partial);
        // Prefer complete sources. If only excerpts exist, don't mix
        // several cutoffs in one player session or across fallback URLs.
        let cutoff = if has_dash {
            None
        } else {
            spans
                .try_fold(0, |longest: u64, span| Some(longest.max(span?)))
                .filter(|&ms| ms > 0)
        };
        if self.durl.as_ref().is_some_and(|segments| partial(segments) != cutoff) {
            self.durl = None;
        }
        if let Some(groups) = &mut self.durls {
            groups.retain(|group| partial(&group.durl) == cutoff);
        }
        match cutoff {
            Some(ms) => PlaybackAccess::Partial {
                reason: PartialReason::Unknown,
                available: Duration::from_millis(ms),
                total: Duration::from_millis(total),
            },
            None => PlaybackAccess::Full,
        }
    }

    fn check_drm(&self) -> Result<(), RequestError> {
        if self.is_drm.is_some_and(Flag::enabled) {
            Err(RequestError::Unavailable("此视频使用 DRM 保护。".into()))
        } else {
            Ok(())
        }
    }

    fn error_codes(&self) -> impl Iterator<Item = i32> + use<> {
        self.error_code.into_iter().chain(self.code).filter(|&code| code != 0)
    }

    pub(super) fn covers_duration(&self, total: Duration) -> bool {
        let available = match &self.dash {
            Some(dash) => dash.duration.map(Duration::from_secs),
            None => self.preview_duration(),
        };
        available.is_some_and(|length| length.abs_diff(total) <= Duration::from_secs(2))
    }

    fn preview_duration(&self) -> Option<Duration> {
        self.quality.filter(|&quality| quality > 0)?;
        let millis = self.durl.as_deref()?.iter().try_fold(0_u64, |total, segment| {
            let length = segment.length.filter(|&length| length > 0)?;
            segment
                .url
                .iter()
                .chain(segment.backup_url.iter().flatten())
                .any(|url| image_url(url).is_some())
                .then_some(())?;
            total.checked_add(length)
        })?;
        NonZeroU64::new(millis).map(|millis| Duration::from_millis(millis.get()))
    }

    pub(super) fn labels(&self) -> BTreeMap<u32, String> {
        self.support_formats
            .iter()
            .flatten()
            .filter_map(|format| Some((format.quality, format.new_description.clone()?)))
            .collect()
    }

    pub(super) fn formats(&self) -> impl Iterator<Item = WireQuality> + '_ {
        self.support_formats.iter().flatten().cloned()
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
            .or_else(|| self.dash.as_ref()?.duration.map(|seconds| seconds.saturating_mul(1000)))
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

        let clips = sorted_markers(self.clip_info_list.into_iter().flatten().filter_map(|clip| {
            let title = match clip.kind() {
                Some(PgcKind::Opening) => "片头",
                Some(PgcKind::Ending) => "片尾",
                None => "片段",
            };
            marker(clip.start, clip.end, title.to_owned())
        }));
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
    // Both spellings can appear in a single response. Invalid optional
    // metadata must never make a playable track fail to deserialize.
    #[serde(default, deserialize_with = "frame_rate")]
    frame_rate: Option<f64>,
    #[serde(default, rename = "frameRate", deserialize_with = "frame_rate")]
    camel_frame_rate: Option<f64>,
    size: Option<u64>,
    base_url: Option<String>,
    backup_url: Option<Vec<String>>,
    #[serde(rename = "baseUrl")]
    camel_base_url: Option<String>,
    #[serde(rename = "backupUrl")]
    camel_backup_url: Option<Vec<String>>,
}

fn frame_rate<'de, D: serde::Deserializer<'de>>(source: D) -> Result<Option<f64>, D::Error> {
    let value = serde_json::Value::deserialize(source)?;
    let fps = value.as_f64().or_else(|| {
        let text = value.as_str()?.trim();
        if let Some((n, d)) = text.split_once('/') {
            let n = n.trim().parse::<u32>().ok()?;
            let d = d.trim().parse::<NonZeroU32>().ok()?;
            Some(f64::from(n) / f64::from(d.get()))
        } else {
            text.parse().ok()
        }
    });
    Ok(fps.filter(|v| v.is_finite() && *v > 0. && *v <= 1000.))
}

impl Representation {
    pub(super) fn frame_rate(&self) -> Option<f64> {
        self.frame_rate.or(self.camel_frame_rate)
    }

    pub(super) fn bitrate_bps(&self) -> Option<NonZeroU64> {
        self.bandwidth.and_then(NonZeroU64::new)
    }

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
            Some(Quality { id, label, tracks: vec![track?] })
        })
        .collect()
}

#[derive(Clone, Deserialize)]
pub(super) struct WireQuality {
    pub(super) quality: u32,
    pub(super) new_description: Option<String>,
    need_vip: Option<Flag>,
    need_login: Option<Flag>,
}

impl WireQuality {
    pub(super) fn merge(&mut self, other: Self) {
        self.new_description = self.new_description.take().or(other.new_description);
        self.need_vip = self.need_vip.or(other.need_vip);
        self.need_login = self.need_login.or(other.need_login);
    }

    pub(super) fn need_vip(&self) -> Option<bool> {
        self.need_vip.map(Flag::enabled)
    }

    pub(super) fn need_login(&self) -> bool {
        self.need_login.is_some_and(Flag::enabled)
    }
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
                let urls =
                    stream_urls(segment.url.into_iter().chain(segment.backup_url.into_iter().flatten()));
                let url = urls.first()?;
                let content_id = segment
                    .md5
                    .filter(|md5| md5.len() == 32 && md5.bytes().all(|byte| byte.is_ascii_hexdigit()))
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
        if let Some(url) = image_url(&url).map(String::from)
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
            VideoQuality::from_code(id)
                .map_or_else(|| format!("画质 {id}"), |quality| quality.label().to_owned())
        })
}

pub(super) fn audio_label(id: u32) -> String {
    AudioQuality::from_code(id)
        .map_or_else(|| format!("音质 {id}"), |quality| quality.label().to_owned())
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
        pgc_kind(self.clip_type.as_deref()?)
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

fn missing_data() -> RequestError {
    RequestError::InvalidResponse("哔哩哔哩未返回所需的缓存数据。".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progressive(lengths: &[u64]) -> Playback {
        let segments = lengths
            .iter()
            .map(|length| {
                serde_json::json!({
                    "length": length, "url": "https://cdn.example/video.mp4"
                })
            })
            .collect::<Vec<_>>();
        serde_json::from_value(serde_json::json!({
            "quality": 80, "timelength": 2577109, "durl": segments
        }))
        .expect("progressive response")
    }

    #[test]
    fn partial_progressive_is_not_a_complete_episode_or_an_inferred_trial() {
        let partial = PlaybackAccess::Partial {
            reason: PartialReason::Unknown,
            available: Duration::from_millis(814998),
            total: Duration::from_millis(2577109),
        };
        for lengths in [&[814998][..], &[800000, 14998]] {
            let mut playback = progressive(lengths);
            assert_eq!(playback.online_access(None).ok(), Some(partial));
            assert_eq!(playback.progressive().count(), 1);
            assert!(progressive(lengths).check_download_access().is_err());
        }
        let mut trial = progressive(&[814998]);
        trial.is_preview = Some(Flag::Boolean(true));
        assert!(matches!(trial.online_access(None), Ok(PlaybackAccess::Preview { .. })));
        let mut protected = progressive(&[814998]);
        protected.is_drm = Some(Flag::Boolean(true));
        assert!(protected.online_access(None).is_err());
        assert!(protected.check_download_access().is_err());
    }

    #[test]
    fn progressive_fallback_does_not_mix_full_and_partial_sources() {
        for lengths in [&[2577000][..], &[850000, 850000, 877109], &[0], &[u64::MAX, 1]] {
            let mut playback = progressive(lengths);
            assert_eq!(playback.online_access(None).ok(), Some(PlaybackAccess::Full));
            assert_eq!(playback.progressive().count(), 1);
        }
        let mut mixed = progressive(&[814998]);
        mixed.durls = Some(vec![ProgressiveQuality {
            quality: 64,
            durl: progressive(&[2577109]).durl.unwrap(),
        }]);
        assert_eq!(mixed.online_access(None).ok(), Some(PlaybackAccess::Full));
        assert_eq!(mixed.progressive().map(|group| group.quality).collect::<Vec<_>>(), [64]);
        let mut shorter = progressive(&[814998]);
        shorter.durls = Some(vec![ProgressiveQuality {
            quality: 64,
            durl: progressive(&[800000]).durl.unwrap(),
        }]);
        assert!(matches!(shorter.online_access(None), Ok(PlaybackAccess::Partial { .. })));
        assert_eq!(shorter.progressive().map(|group| group.quality).collect::<Vec<_>>(), [80]);
    }

    #[test]
    fn download_catalog_keeps_current_parts_alongside_collection_groups() {
        let detail: Detail = serde_json::from_value(serde_json::json!({
            "bvid": "BV1B7411m7LV",
            "title": "动画一",
            "owner": {"name": "上传者"},
            "pages": [
                {"page": 3, "cid": 103, "part": "第三集"},
                {"page": 4, "cid": 0},
                {"page": 1, "cid": 101, "part": "第一集"},
                {"page": 2, "cid": 102, "part": "第二集"}
            ],
            "ugc_season": {
                "id": 42,
                "title": "动画合集",
                "sections": [
                    {"title": "动画", "episodes": [
                        {"bvid": "BV1B7411m7LV", "page": {"page": 1, "cid": 101},
                         "arc": {"title": "动画一"}},
                        {"bvid": "BV1Q541167Qg", "cid": 201},
                        {"bvid": "BV1B7411m7LV", "page": {"page": 2, "cid": 102},
                         "arc": {"title": "动画一"}},
                        {"bvid": "BV1xy411m7LV", "arc": {"title": "动画二"},
                         "pages": [{"page": 2, "cid": 302}, {"page": 1, "cid": 301}]},
                        {"bvid": "BV1xy411m7LV", "page": {"page": 2, "cid": 302}},
                        {"bvid": "BV1xy111m7LV", "cid": 401}
                    ]},
                    {"title": "特典", "episodes": [{"bvid": "BV1Q541167Qg", "cid": 201}]},
                    {"title": "缺失", "episodes": [{"bvid": "BV1Q541167Qg"}]}
                ]
            }
        }))
        .unwrap();

        let catalog = video_catalog(&detail, NonZeroU32::new(3).unwrap()).unwrap();
        let cids = |indices: &[EpisodeIndex]| {
            indices
                .iter()
                .map(|&index| catalog.episode(index).unwrap().cid.get())
                .collect::<Vec<_>>()
        };
        assert_eq!(cids(&catalog.parts), [101, 102, 103]);
        assert_eq!(catalog.selected, catalog.parts[2]);
        assert!(catalog.episode(catalog.selected).unwrap().group.is_none());
        assert_eq!(catalog.entries().count(), 7);
        assert_eq!(
            catalog
                .groups
                .iter()
                .map(|group| (group.title.as_str(), cids(&group.episodes)))
                .collect::<Vec<_>>(),
            [
                ("动画一", vec![101, 102]),
                ("动画", vec![201, 401]),
                ("动画二", vec![301, 302]),
                ("特典", vec![201])
            ]
        );
        assert_eq!(catalog.groups[0].episodes, catalog.parts[..2]);
        assert_eq!(catalog.groups[1].episodes[0], catalog.groups[3].episodes[0]);
        let second = catalog.episode(catalog.parts[1]).unwrap();
        assert_eq!(second.title, "第二集");
        let offline_group = second.group.as_ref().unwrap();
        assert_eq!(offline_group.kind, GroupKind::Collection);
        assert_eq!(offline_group.id.get(), 42);
        assert_eq!(offline_group.title, "动画合集");
        assert_eq!(offline_group.order, 2);
    }

    #[test]
    fn authenticated_envelope_checks_error_code_before_deserializing_payload() {
        #[derive(Debug, Deserialize, PartialEq, Eq)]
        struct RequiredPayload {
            id: u64,
        }

        let read = |body: &'static str| {
            let response: Response = http::Response::new(body).into();
            AuthenticatedEnvelope::<RequiredPayload>::read(response)
                .and_then(|envelope| envelope.into_data(api_error))
        };

        let sign_in = read(r#"{"code":-101,"message":"账号未登录","data":[]}"#).unwrap_err();
        assert!(sign_in.needs_sign_in(), "{sign_in:?}");
        assert!(!sign_in.can_auto_retry());

        let risk =
            read(r#"{"code":-401,"message":"非法访问","data":{"v_voucher":"private"}}"#).unwrap_err();
        assert!(matches!(risk, RequestError::RiskControl), "{risk:?}");
        assert!(!risk.can_auto_retry());

        let cooldown = read(r#"{"code":-352,"message":"风控校验失败","result":[]}"#).unwrap_err();
        assert!(matches!(cooldown, RequestError::Cooldown { .. }), "{cooldown:?}");
        assert!(!cooldown.can_auto_retry());

        assert_eq!(read(r#"{"code":0,"data":{"id":7}}"#).unwrap(), RequiredPayload { id: 7 });
        assert_eq!(
            read(r#"{"code":0,"result":{"id":9},"data":[]}"#).unwrap(),
            RequiredPayload { id: 9 }
        );
        assert_eq!(
            read(r#"{"code":0,"result":null,"data":{"id":11}}"#).unwrap(),
            RequiredPayload { id: 11 }
        );
        assert!(matches!(
            read(r#"{"code":0,"data":[]}"#),
            Err(RequestError::InvalidResponse(_))
        ));
        assert!(matches!(
            read(r#"{"code":0,"data":null}"#),
            Err(RequestError::InvalidResponse(_))
        ));
    }

    #[test]
    fn danmaku_download_segment_skips_304_and_surfaces_json_api_errors() -> Result<(), http::Error> {
        let read = |response| read_danmaku_segment(response, |_| {});

        let not_modified: Response = http::Response::builder()
            .status(http::StatusCode::NOT_MODIFIED)
            .body("")?
            .into();
        assert_eq!(read(not_modified).unwrap(), None);

        let redirect: Response = http::Response::builder()
            .status(http::StatusCode::FOUND)
            .body("")?
            .into();
        assert!(matches!(read(redirect), Err(RequestError::Retryable(_))));

        let sign_in: Response = http::Response::builder()
            .header(http::header::CONTENT_TYPE, "application/json; charset=utf-8")
            .body(r#"{"code":-101,"message":"账号未登录"}"#)?
            .into();
        assert!(matches!(read(sign_in), Err(RequestError::SignIn(_))));

        let risk: Response = http::Response::builder()
            .header(http::header::CONTENT_TYPE, "application/json")
            .body(r#"{"code":-401,"message":"非法访问"}"#)?
            .into();
        assert!(matches!(read(risk), Err(RequestError::RiskControl)));

        let cooldown: Response = http::Response::builder()
            .header(http::header::CONTENT_TYPE, "application/json")
            .body(r#"{"code":-352,"message":"风控校验失败"}"#)?
            .into();
        let mut observed = None;
        assert!(matches!(
            read_danmaku_segment(cooldown, |code| observed = Some(code)),
            Err(RequestError::Cooldown { .. })
        ));
        assert_eq!(observed, Some(-352));

        let json_ok: Response = http::Response::builder()
            .header(http::header::CONTENT_TYPE, "application/json")
            .body(r#"{"code":0,"data":{}}"#)?
            .into();
        assert!(matches!(read(json_ok), Err(RequestError::InvalidResponse(_))));

        let mut oversized = br#"{"code":-101}"#.to_vec();
        oversized.resize(4 * 1024 * 1024 + 1, b' ');
        let oversized_json: Response = http::Response::builder()
            .header(http::header::CONTENT_TYPE, "application/json")
            .body(oversized)?
            .into();
        assert!(matches!(read(oversized_json), Err(RequestError::SignIn(_))));

        let segment_bytes = b"\x0a\x07\x08\x01\x18\x01\x3a\x01a".to_vec();
        let valid: Response = http::Response::builder()
            .header(http::header::CONTENT_TYPE, "application/octet-stream")
            .body(segment_bytes.clone())?
            .into();
        assert_eq!(read(valid).unwrap(), Some(segment_bytes));

        let invalid_proto: Response = http::Response::builder()
            .header(http::header::CONTENT_TYPE, "application/octet-stream")
            .body(b"\x0a\x03\x08\x01".as_slice())?
            .into();
        assert!(matches!(read(invalid_proto), Err(RequestError::InvalidResponse(_))));
        Ok(())
    }

    #[test]
    fn download_danmaku_fetches_segments_in_parallel_preserving_order_and_cancelling_on_error() {
        use std::sync::Arc;
        use tokio::{
            io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
            net::TcpListener,
        };

        struct NoCache;
        impl app_core::cache::ResponseCache for NoCache {
            fn stats(&self) -> app_core::cache::CacheStats {
                app_core::cache::CacheStats {
                    image_bytes: 0,
                    network_bytes: 0,
                    memory_bytes: 0,
                    disk_bytes: 0,
                    max_bytes: 0,
                }
            }
            fn generation(&self) -> u64 {
                0
            }
            fn clear(&self) {}
            fn set_max_bytes(&self, _: u64) {}
            fn set_persist_enabled(&self, _: bool) {}
            fn lookup(&self, _: app_core::cache::Key) -> (u64, Option<Arc<[u8]>>) {
                (0, None)
            }
            fn store(&self, _: u64, _: app_core::cache::Key, _: Arc<[u8]>, _: std::time::SystemTime) {}
        }

        fn segment_bytes(index: u64) -> Vec<u8> {
            let text = format!("s{index:02}");
            let mut elem = vec![0x08, (index as u8) | 1, 0x3a, text.len() as u8];
            elem.extend_from_slice(text.as_bytes());
            let mut reply = vec![0x0a, elem.len() as u8];
            reply.extend_from_slice(&elem);
            reply
        }

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let fail_index = Arc::new(AtomicUsize::new(0));

        let addr = rt.block_on({
            let active = active.clone();
            let peak = peak.clone();
            let fail_index = fail_index.clone();
            async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                tokio::spawn(async move {
                    loop {
                        let Ok((socket, _)) = listener.accept().await else {
                            break;
                        };
                        let _ = socket.set_nodelay(true);
                        let active = active.clone();
                        let peak = peak.clone();
                        let fail_index = fail_index.clone();
                        tokio::spawn(async move {
                            let (reader, mut writer) = socket.into_split();
                            let mut reader = BufReader::new(reader);
                            loop {
                                let mut req = String::new();
                                if matches!(reader.read_line(&mut req).await, Ok(0) | Err(_)) {
                                    break;
                                }
                                let path = req.split_whitespace().nth(1).unwrap_or("/").to_owned();
                                loop {
                                    let mut line = String::new();
                                    match reader.read_line(&mut line).await {
                                        Ok(0) | Err(_) => return,
                                        Ok(_) if line == "\r\n" || line == "\n" => break,
                                        Ok(_) => {}
                                    }
                                }
                                let seg = path
                                    .split("segment_index=")
                                    .nth(1)
                                    .and_then(|s| s.split('&').next())
                                    .and_then(|s| s.parse::<u64>().ok())
                                    .unwrap_or(1);
                                let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                                peak.fetch_max(now, Ordering::SeqCst);
                                let fail = fail_index.load(Ordering::SeqCst) as u64;
                                if fail != 0 && seg == fail {
                                    let body = br#"{"code":-101,"message":"need login"}"#;
                                    let resp = format!(
                                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
                                        body.len()
                                    );
                                    let mut bytes = resp.into_bytes();
                                    bytes.extend_from_slice(body);
                                    active.fetch_sub(1, Ordering::SeqCst);
                                    if writer.write_all(&bytes).await.is_err() {
                                        break;
                                    }
                                    continue;
                                }
                                let delay_ms = if fail != 0 {
                                    400
                                } else {
                                    25 + ((12 - seg.min(12)) * 2)
                                };
                                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                                active.fetch_sub(1, Ordering::SeqCst);
                                let bytes = if seg == 4 {
                                    b"HTTP/1.1 304 Not Modified\r\nContent-Length: 0\r\nConnection: keep-alive\r\n\r\n"
                                        .to_vec()
                                } else {
                                    let body = segment_bytes(seg);
                                    let mut resp = format!(
                                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
                                        body.len()
                                    )
                                    .into_bytes();
                                    resp.extend_from_slice(&body);
                                    resp
                                };
                                if writer.write_all(&bytes).await.is_err() {
                                    break;
                                }
                            }
                        });
                    }
                });
                addr
            }
        });

        let prefs = app_core::NetworkPrefs { retry_count: 0, ..Default::default() };
        let mut api =
            Api::with_network(&prefs, Arc::new(NoCache), crate::MediaBudget::Standard, "0.0.0");
        api.transport = crate::bilibili::network::Transport::for_local_http_test(&prefs);
        let base = format!("http://{addr}");
        let episode = Episode {
            bvid: Bvid::parse("BV1xx411c7mD").unwrap(),
            aid: NonZeroU64::new(170001),
            cid: NonZeroU64::new(100).unwrap(),
            part: NonZeroU32::MIN,
            episode_id: None,
            video_title: "t".into(),
            title: "t".into(),
            cover: None,
            duration_ms: 12 * 360_000,
            group: None,
        };

        let merged = api.download_danmaku_from(&base, &episode, None).unwrap();
        let mut expected = Vec::new();
        for seg in 1..=12u64 {
            if seg != 4 {
                expected.extend_from_slice(&segment_bytes(seg));
            }
        }
        assert_eq!(merged, expected);
        assert!(peak.load(Ordering::SeqCst) >= 2);
        assert!(peak.load(Ordering::SeqCst) <= DANMAKU_SEGMENT_CONCURRENCY);

        fail_index.store(2, Ordering::SeqCst);
        let err = api.download_danmaku_from(&base, &episode, None).unwrap_err();
        assert!(matches!(err, RequestError::SignIn(_)), "{err:?}");

        let scope = app_core::network::ReadScope::default();
        let ctx = scope.context(app_core::network::Priority::Interactive);
        scope.cancel();
        let cancelled = ctx.run(|| api.download_danmaku_from(&base, &episode, None));
        assert!(matches!(cancelled, Err(RequestError::Unavailable(_))));
    }
}
