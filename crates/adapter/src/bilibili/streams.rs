use std::{
    collections::{BTreeMap, HashSet},
    io::{self, Read},
    num::NonZeroU64,
    time::{Duration, Instant},
};

pub(super) use app_core::streams::*;
use media_core::source::{Media, MediaCandidate};
use reqwest::{
    StatusCode,
    header::{self, HeaderValue},
};
use serde::Deserialize;

use super::{
    Api, LIVE_API, LIVE_SITE, RequestError,
    download::{
        Playback, PlaybackFormat, PlaybackId, audio_label, playback_referer, public_https_url,
        video_label,
    },
    http_error, image_url,
    links::Bvid,
    network::{HttpError, Request},
    pgc::PlaybackEpisode,
};

impl StreamsPort for Api {
    fn stream_catalog(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        episode: Option<PlaybackEpisode>,
        options: StreamOptions<'_>,
    ) -> Result<StreamCatalog, RequestError> {
        let StreamOptions {
            guest_1080,
            authenticated,
            cookie,
            translation,
        } = options;
        let id = PlaybackId {
            bvid,
            cid,
            episode,
            translation,
        };
        let guest_ugc = !authenticated && episode.is_none();
        let try_look = !authenticated && guest_1080;
        let guest_target = if guest_1080 {
            VideoQuality::P1080
        } else {
            VideoQuality::P720
        }
        .code();
        let max_quality = if guest_ugc { guest_target } else { u32::MAX };
        let mut playback = self.request_playback(
            id,
            VideoQuality::HdrVivid.code(),
            PlaybackFormat::Dash { try_look },
            false,
            cookie,
        )?;
        playback.check_access()?;
        let current_translation = AudioTranslation::from_code(playback.cur_language.take());
        if translation.is_some_and(|expected| *expected != current_translation) {
            return Err(RequestError::Unavailable(
                "哔哩哔哩未返回所选的原声翻译。".into(),
            ));
        }
        let mut catalog = StreamCatalog {
            video: Vec::new(),
            audio: Vec::new(),
            translations: playback
                .language
                .take()
                .map_or_else(Vec::new, WireTranslations::languages),
            translation: current_translation,
            preview: playback.preview(),
            resume_position: authenticated
                .then(|| playback.resume_position(cid))
                .flatten(),
            pgc_segments: Vec::new(),
            referer: playback_referer(bvid, episode),
        };
        add_playback(&mut catalog, playback, max_quality);
        if catalog.video.is_empty()
            || guest_ugc
                && !catalog
                    .video
                    .iter()
                    .any(|track| track.quality >= guest_target)
        {
            let quality = if guest_ugc {
                guest_target
            } else {
                VideoQuality::HdrVivid.code()
            };
            let progressive = self
                .request_playback(id, quality, PlaybackFormat::Progressive, false, cookie)
                .and_then(|mut playback| {
                    playback.check_access()?;
                    if AudioTranslation::from_code(playback.cur_language.take())
                        != catalog.translation
                    {
                        return Err(RequestError::Unavailable(
                            "哔哩哔哩未返回当前语言的流。".into(),
                        ));
                    }
                    Ok(playback)
                });
            match progressive {
                Ok(mut playback) => {
                    catalog.preview |= playback.preview();
                    if authenticated && catalog.resume_position.is_none() {
                        catalog.resume_position = playback.resume_position(cid);
                    }
                    if catalog.translations.is_empty() {
                        catalog.translations = playback
                            .language
                            .take()
                            .map_or_else(Vec::new, WireTranslations::languages);
                    }
                    add_playback(&mut catalog, playback, max_quality);
                }
                Err(error) if catalog.video.is_empty() => return Err(error),
                Err(_) => {}
            }
        }
        if catalog.video.is_empty() {
            return Err(RequestError::Unavailable(
                "哔哩哔哩未提供可播放的视频流。".into(),
            ));
        }
        catalog
            .video
            .sort_by_key(|track| std::cmp::Reverse(track.quality));
        catalog
            .audio
            .sort_by_key(|track| std::cmp::Reverse(audio_rank(track.quality)));
        catalog
            .pgc_segments
            .sort_by(|left, right| left.interval.start().total_cmp(&right.interval.start()));
        Ok(catalog)
    }

    fn probe_cdn(&self, endpoint: &CdnEndpoint) -> Result<u64, RequestError> {
        const SAMPLE_BYTES: u64 = 256 * 1024;
        let start = Instant::now();
        let response = self
            .cdn_request(endpoint)
            .no_redirect()
            .header(header::RANGE, format!("bytes=0-{}", SAMPLE_BYTES - 1))
            .call()
            .map_err(http_error)?;
        if response.status() != StatusCode::PARTIAL_CONTENT {
            return Err(RequestError::Retryable(
                "此 CDN 未返回请求的媒体字节范围。".into(),
            ));
        }
        let bytes = io::copy(&mut response.take(SAMPLE_BYTES), &mut io::sink())
            .map_err(|error| http_error(error.into()))?;
        if bytes == 0 {
            return Err(RequestError::Retryable("此 CDN 未返回媒体数据。".into()));
        }
        Ok((bytes as f64 / start.elapsed().as_secs_f64()) as u64)
    }

    fn cdn_latency(&self, endpoint: &CdnEndpoint) -> Result<Duration, RequestError> {
        let start = Instant::now();
        let response = self
            .cdn_request(endpoint)
            .header(header::RANGE, "bytes=0-0")
            .call()
            .map_err(http_error)?;
        let elapsed = start.elapsed();
        match response.status() {
            StatusCode::OK | StatusCode::PARTIAL_CONTENT => Ok(elapsed),
            status => Err(http_error(HttpError::StatusCode(status.as_u16()))),
        }
    }

    fn live_room(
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
                area_name: info.area_name.filter(|name| !name.trim().is_empty()),
                popularity: info.online,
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

impl Api {
    fn cdn_request(&self, endpoint: &CdnEndpoint) -> Request<'_> {
        self.transport
            .get(&endpoint.url)
            .timeout(Duration::from_secs(4))
            .no_retry()
            .header(header::REFERER, &endpoint.referer)
    }
}

fn codec_from_representation(code: Option<u32>, codecs: Option<&str>) -> Option<Codec> {
    code.and_then(Codec::from_code)
        .or_else(|| match codecs?.split('.').next()? {
            "avc" | "avc1" | "avc3" => Some(Codec::Avc),
            "hevc" | "hvc1" | "hev1" | "dvhe" | "dvh1" => Some(Codec::Hevc),
            "av1" | "av01" => Some(Codec::Av1),
            _ => None,
        })
}

#[derive(Deserialize)]
pub(super) struct WireTranslations {
    support: Option<bool>,
    items: Option<Vec<WireTranslation>>,
}

#[derive(Deserialize)]
struct WireTranslation {
    lang: Option<TranslationCode>,
    title: Option<String>,
    production_type: Option<u8>,
}

impl WireTranslations {
    fn languages(self) -> Vec<TranslationLanguage> {
        if self.support == Some(false) {
            return Vec::new();
        }
        let mut seen = HashSet::new();
        self.items
            .into_iter()
            .flatten()
            .filter_map(|item| {
                let code = item.lang.filter(|code| {
                    !code.as_str().is_empty() && seen.insert(code.as_str().to_owned())
                })?;
                let label = item
                    .title
                    .filter(|title| !title.trim().is_empty())
                    .unwrap_or_else(|| code.as_str().to_owned());
                Some(TranslationLanguage {
                    code,
                    label,
                    automatic: item.production_type == Some(2),
                })
            })
            .collect()
    }
}

fn add_playback(catalog: &mut StreamCatalog, mut playback: Playback, max_video_quality: u32) {
    for segment in playback.pgc_segments() {
        if !catalog.pgc_segments.contains(&segment) {
            catalog.pgc_segments.push(segment);
        }
    }
    let labels = playback.labels();
    let progressive_codec = playback.video_codecid.and_then(Codec::from_code);
    if let Some(mut dash) = playback.dash.take() {
        for mut representation in dash.video.take().into_iter().flatten() {
            if representation.id > max_video_quality {
                continue;
            }
            let urls = representation.urls();
            if !urls.is_empty() {
                let codec = codec_from_representation(
                    representation.codecid,
                    representation.codecs.as_deref(),
                );
                catalog.add_video(
                    representation.id,
                    video_label(&labels, representation.id),
                    codec,
                    VideoSource {
                        segments: vec![urls],
                        separate_audio: true,
                    },
                );
            }
        }
        for mut representation in dash.audio_tracks() {
            let urls = representation.urls();
            if !urls.is_empty() {
                let quality = representation.id;
                match catalog
                    .audio
                    .iter_mut()
                    .find(|track| track.quality == quality)
                {
                    Some(track) => append_urls(&mut track.urls, urls),
                    None => catalog.audio.push(AudioTrack {
                        quality,
                        label: audio_label(quality),
                        urls,
                    }),
                }
            }
        }
    }
    for quality in playback
        .progressive()
        .filter_map(|item| item.into_quality("progressive", &labels))
    {
        if quality.id <= max_video_quality {
            let segments = quality.tracks.into_iter().map(|track| track.urls).collect();
            catalog.add_video(
                quality.id,
                quality.label,
                progressive_codec,
                VideoSource {
                    segments,
                    separate_audio: false,
                },
            );
        }
    }
}

fn append_urls(current: &mut Vec<String>, incoming: Vec<String>) {
    for url in incoming {
        if !current.contains(&url) {
            current.push(url);
        }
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
    area_name: Option<String>,
    online: Option<u64>,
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
        Ok(LiveStream::new(
            quality,
            qualities,
            Media {
                candidates,
                referer,
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_probes_keep_the_first_signed_url_for_each_host() {
        let referer = "https://live.bilibili.com/42";
        let playback: LivePlayback = serde_json::from_value(serde_json::json!({
            "room_id": 42,
            "live_status": 1,
            "playurl_info": {"playurl": {"stream": [{"format": [{"codec": [{
                "current_qn": 10000,
                "accept_qn": [10000],
                "base_url": "/live.flv",
                "url_info": [
                    {"host": "https://primary.example", "extra": "?sign=a%2Fb&expires=123"},
                    {"host": "https://mirror.example", "extra": "?sign=mirror"},
                    {"host": "https://primary.example", "extra": "?sign=duplicate"}
                ]
            }]}]}]}}
        }))
        .unwrap();
        let stream = playback
            .stream(LiveQuality::Original.code(), referer.into())
            .unwrap();
        let probes = stream.cdn_probes();

        assert_eq!(stream.cdn_hosts(), ["primary.example", "mirror.example"]);
        assert_eq!(probes.len(), 2);
        assert_eq!(
            probes[0].url,
            "https://primary.example/live.flv?sign=a%2Fb&expires=123"
        );
        assert_eq!(probes[1].url, "https://mirror.example/live.flv?sign=mirror");
        assert!(probes.iter().all(|probe| probe.referer == referer));
    }

    #[test]
    fn prefers_the_selected_video_cdn_without_rewriting_audio_urls() {
        let video = "https://primary.example/video?sign=video";
        let mirror = "https://mirror.example/video?sign=mirror-video";
        let audio = "https://audio.example/audio?sign=audio";
        let mirror_audio = "https://mirror.example/audio?sign=mirror-audio";
        let mut catalog = StreamCatalog {
            resume_position: None,
            video: Vec::new(),
            audio: Vec::new(),
            translations: Vec::new(),
            translation: AudioTranslation::Off,
            preview: false,
            pgc_segments: Vec::new(),
            referer: "https://www.bilibili.com/".to_owned(),
        };
        let playback = serde_json::from_value(serde_json::json!({
            "dash": {
                "video": [{"id": 80, "codecid": 7, "baseUrl": video, "backupUrl": [mirror]}],
                "audio": [{"id": 30232, "baseUrl": audio, "backupUrl": [mirror_audio]}]
            }
        }))
        .unwrap();
        add_playback(&mut catalog, playback, VideoQuality::P1080.code());
        let selected = catalog.default_selection(
            VideoQualityPreference::Fixed(VideoQuality::P1080),
            AudioQuality::Kbps132,
            &[],
        );

        let follows = catalog.media(selected, Some("mirror.example"), false);
        assert_eq!(follows.candidates[0].url, mirror);
        assert_eq!(follows.candidates[0].audio.as_deref(), Some(mirror_audio));
        assert_eq!(follows.candidates[1].url, mirror);
        assert_eq!(follows.candidates[1].audio.as_deref(), Some(audio));

        let audio_only = catalog.media(selected, Some("mirror.example"), true);
        assert_eq!(audio_only.candidates.len(), 2);
        assert_eq!(audio_only.candidates[0].url, mirror_audio);
        assert_eq!(audio_only.candidates[1].url, audio);
        assert!(
            audio_only
                .candidates
                .iter()
                .all(|candidate| candidate.audio.is_none())
        );
    }
}
