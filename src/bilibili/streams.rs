mod live;

pub use live::{LiveArea, LiveRoom, LiveRoomInfo, LiveStream};

use std::{
    collections::HashSet,
    io::{self, Read},
    num::NonZeroU64,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use reqwest::{StatusCode, header::{self, HeaderValue}};
use url::Url;

use super::{
    Api, RequestError,
    download::{Playback, PlaybackFormat, PlaybackId, audio_label, playback_referer, video_label},
    http_error,
    links::Bvid,
    pgc::PlaybackEpisode,
    segments::PgcSegment,
};

macro_rules! qualities {
    ($name:ident, $default:ident, {$($variant:ident = $code:literal => $label:literal),+ $(,)?}) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
        #[repr(u32)]
        pub enum $name {
            $($variant = $code),+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub const fn code(self) -> u32 {
                self as u32
            }

            pub const fn label(self) -> &'static str {
                match self {
                    $(Self::$variant => $label),+
                }
            }

            pub const fn from_code(code: u32) -> Option<Self> {
                match code {
                    $($code => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::$default
            }
        }
    };
}

qualities!(VideoQuality, P720, {
    HdrVivid = 129 => "HDR Vivid",
    P8k = 127 => "8K 超高清",
    DolbyVision = 126 => "杜比视界",
    Hdr = 125 => "HDR 真彩",
    P4k = 120 => "4K 超清",
    P1080p60 = 116 => "1080P 60 帧",
    P1080High = 112 => "1080P 高码率",
    SuperResolution = 100 => "智能修复",
    P1080 = 80 => "1080P 高清",
    P720p60 = 74 => "720P 60 帧",
    P720 = 64 => "720P 准高清",
    P480 = 32 => "480P 标清",
    P360 = 16 => "360P 流畅",
    P240 = 6 => "240P 极速",
});

qualities!(AudioQuality, Kbps192, {
    HiRes = 30251 => "Hi-Res",
    Dolby30255 = 30255 => "杜比全景声",
    Dolby = 30250 => "杜比全景声",
    Kbps192 = 30280 => "192 kbps",
    Kbps132 = 30232 => "132 kbps",
    Kbps64 = 30216 => "64 kbps",
});

qualities!(Codec, Avc, {
    Avc = 7 => "AVC",
    Hevc = 12 => "HEVC",
    Av1 = 13 => "AV1",
});

qualities!(LiveQuality, Original, {
    Dolby = 30000 => "杜比",
    Original4k = 25000 => "4K 原画",
    Ultra4k = 20000 => "4K",
    Ultra2k = 15000 => "2K",
    Original = 10000 => "原画",
    BluRay = 400 => "蓝光",
    UltraHd = 250 => "超清",
    Hd = 150 => "高清",
    Fluent = 80 => "流畅",
});

impl Codec {
    fn from_representation(code: Option<u32>, codecs: Option<&str>) -> Option<Self> {
        code.and_then(Self::from_code)
            .or_else(|| match codecs?.split('.').next()? {
                "avc" | "avc1" | "avc3" => Some(Self::Avc),
                "hevc" | "hvc1" | "hev1" | "dvhe" | "dvh1" => Some(Self::Hevc),
                "av1" | "av01" => Some(Self::Av1),
                _ => None,
            })
    }
}

pub struct StreamCatalog {
    pub video: Vec<VideoTrack>,
    pub audio: Vec<AudioTrack>,
    pub translations: Vec<TranslationLanguage>,
    pub translation: AudioTranslation,
    pub preview: bool,
    pub pgc_segments: Vec<PgcSegment>,
    pub resume_position: Option<std::time::Duration>,
    referer: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(transparent)]
pub struct TranslationCode(String);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AudioTranslation {
    Off,
    Language(TranslationCode),
}

impl AudioTranslation {
    pub(super) fn query_value(&self) -> &str {
        match self {
            Self::Off => "",
            Self::Language(code) => &code.0,
        }
    }

    fn from_response(code: Option<TranslationCode>) -> Self {
        code.filter(|code| !code.0.is_empty())
            .map_or(Self::Off, Self::Language)
    }
}

pub struct TranslationLanguage {
    pub code: TranslationCode,
    pub label: String,
    pub automatic: bool,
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
                let code = item
                    .lang
                    .filter(|code| !code.0.is_empty() && seen.insert(code.0.clone()))?;
                let label = item
                    .title
                    .filter(|title| !title.trim().is_empty())
                    .unwrap_or_else(|| code.0.clone());
                Some(TranslationLanguage {
                    code,
                    label,
                    automatic: item.production_type == Some(2),
                })
            })
            .collect()
    }
}

pub struct StreamOptions<'a> {
    pub guest_1080: bool,
    pub authenticated: bool,
    pub cookie: Option<&'a HeaderValue>,
    pub translation: Option<&'a AudioTranslation>,
}

pub struct VideoTrack {
    pub quality: u32,
    pub label: String,
    pub codec: Option<Codec>,
    pub separate_audio: bool,
    sources: Vec<VideoSource>,
}

pub struct AudioTrack {
    pub quality: u32,
    pub label: String,
    urls: Vec<String>,
}

struct VideoSource {
    segments: Vec<Vec<String>>,
    separate_audio: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Selection {
    pub video: usize,
    pub audio: Option<usize>,
}

#[derive(Clone)]
pub struct Media {
    pub candidates: Vec<MediaCandidate>,
    pub referer: String,
}

#[derive(Clone)]
pub struct MediaCandidate {
    pub url: String,
    pub audio: Option<String>,
}

pub struct CdnEndpoint {
    pub host: String,
    url: String,
    referer: String,
}

impl StreamCatalog {
    pub fn default_selection(
        &self,
        video: VideoQuality,
        audio: AudioQuality,
        codecs: &[Codec],
    ) -> Selection {
        let video = self
            .video
            .iter()
            .enumerate()
            .min_by_key(|(_, track)| {
                let codec = track
                    .codec
                    .and_then(|codec| codecs.iter().position(|&item| item == codec));
                (
                    quality_distance(track.quality, video.code()),
                    codec.unwrap_or(usize::MAX),
                )
            })
            .map_or(0, |(index, _)| index);
        let audio = self
            .audio
            .iter()
            .enumerate()
            .min_by_key(|(_, track)| {
                let rank = audio_rank(track.quality);
                (rank == 0, quality_distance(rank, audio_rank(audio.code())))
            })
            .map(|(index, _)| index);
        Selection { video, audio }
    }

    pub fn media(
        &self,
        selection: Selection,
        host: Option<&str>,
        audio_follows: bool,
        audio_only: bool,
    ) -> Media {
        let audio = selection.audio.and_then(|index| self.audio.get(index));
        let audio_host = host.filter(|_| audio_follows);
        let mut candidates = Vec::new();
        if let Some(audio) = audio.filter(|_| audio_only) {
            candidates.extend(
                preferred_urls(&audio.urls, audio_host).map(|url| MediaCandidate {
                    url: url.clone(),
                    audio: None,
                }),
            );
        } else if let Some(video) = self.video.get(selection.video) {
            let mut video_urls: Vec<_> = video
                .sources
                .iter()
                .flat_map(|source| {
                    source
                        .urls(host)
                        .map(|(first, url)| (first, url, source.separate_audio))
                })
                .collect();
            if host.is_some() {
                video_urls.sort_by_key(|(first, _, _)| url_host(first).as_deref() != host);
            }
            for (first, url, separate_audio) in video_urls {
                let audio_host = audio_follows.then(|| url_host(first)).flatten();
                if let Some(track) = audio.filter(|_| separate_audio) {
                    candidates.extend(preferred_urls(&track.urls, audio_host.as_deref()).map(
                        |audio| MediaCandidate {
                            url: url.clone(),
                            audio: Some(audio.clone()),
                        },
                    ));
                } else {
                    candidates.push(MediaCandidate { url, audio: None });
                }
            }
        }
        Media {
            candidates,
            referer: self.referer.clone(),
        }
    }

    pub fn cdn_hosts(&self, selection: Selection) -> Vec<String> {
        self.cdn_probes(selection)
            .into_iter()
            .map(|endpoint| endpoint.host)
            .collect()
    }

    pub fn cdn_probes(&self, selection: Selection) -> Vec<CdnEndpoint> {
        let mut seen = HashSet::new();
        self.video
            .get(selection.video)
            .into_iter()
            .flat_map(|track| &track.sources)
            .flat_map(|source| source.segments.first().into_iter().flatten())
            .filter_map(|url| {
                let host = url_host(url)?;
                seen.insert(host.clone()).then(|| CdnEndpoint {
                    host,
                    url: url.clone(),
                    referer: self.referer.clone(),
                })
            })
            .collect()
    }

    fn add_playback(&mut self, mut playback: Playback, max_video_quality: u32) {
        for segment in playback.pgc_segments() {
            if !self.pgc_segments.contains(&segment) {
                self.pgc_segments.push(segment);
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
                    let codec = Codec::from_representation(
                        representation.codecid,
                        representation.codecs.as_deref(),
                    );
                    self.add_video(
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
                    match self.audio.iter_mut().find(|track| track.quality == quality) {
                        Some(track) => append_urls(&mut track.urls, urls),
                        None => self.audio.push(AudioTrack {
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
                self.add_video(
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

    fn add_video(
        &mut self,
        quality: u32,
        label: String,
        codec: Option<Codec>,
        source: VideoSource,
    ) {
        if let Some(track) = self
            .video
            .iter_mut()
            .find(|track| track.quality == quality && track.codec == codec)
        {
            track.separate_audio |= source.separate_audio;
            if !track
                .sources
                .iter()
                .any(|existing| existing.segments == source.segments)
            {
                track.sources.push(source);
            }
        } else {
            self.video.push(VideoTrack {
                quality,
                label,
                codec,
                separate_audio: source.separate_audio,
                sources: vec![source],
            });
        }
    }
}

impl VideoSource {
    fn urls<'a>(
        &'a self,
        host: Option<&'a str>,
    ) -> impl Iterator<Item = (&'a String, String)> + 'a {
        self.segments
            .first()
            .into_iter()
            .flat_map(move |first| preferred_urls(first, host))
            .map(|first| {
                if self.segments.len() == 1 {
                    return (first, first.clone());
                }
                let mut edl = String::from("edl://");
                let first_host = url_host(first);
                for (index, url) in std::iter::once(first)
                    .chain(self.segments.iter().skip(1).filter_map(|segment| {
                        preferred_urls(segment, first_host.as_deref()).next()
                    }))
                    .enumerate()
                {
                    if index != 0 {
                        edl.push(';');
                    }
                    edl.push_str(&format!("%{}%{url}", url.len()));
                }
                (first, edl)
            })
    }
}

impl Api {
    pub fn stream_catalog(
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
        let current_translation = AudioTranslation::from_response(playback.cur_language.take());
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
            resume_position: authenticated.then(|| playback.resume_position(cid)).flatten(),
            pgc_segments: Vec::new(),
            referer: playback_referer(bvid, episode),
        };
        catalog.add_playback(playback, max_quality);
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
                    if AudioTranslation::from_response(playback.cur_language.take())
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
                    catalog.add_playback(playback, max_quality);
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

    pub fn probe_cdn(&self, endpoint: &CdnEndpoint) -> Result<u64, RequestError> {
        const SAMPLE_BYTES: u64 = 256 * 1024;
        let start = Instant::now();
        let response = self
            .transport
            .get(&endpoint.url)
            .timeout(Duration::from_secs(4))
            .no_redirect()
            .no_retry()
            .header(header::REFERER, &endpoint.referer)
            .header(header::RANGE, format!("bytes=0-{}", SAMPLE_BYTES - 1))
            .call()
            .map_err(http_error)?;
        if response.status() != StatusCode::PARTIAL_CONTENT {
            return Err(RequestError::Retryable(
                "此 CDN 未返回请求的媒体字节范围。".into(),
            ));
        }
        let bytes = io::copy(
            &mut response.take(SAMPLE_BYTES),
            &mut io::sink(),
        )
        .map_err(|error| http_error(error.into()))?;
        if bytes == 0 {
            return Err(RequestError::Retryable("此 CDN 未返回媒体数据。".into()));
        }
        Ok((bytes as f64 / start.elapsed().as_secs_f64()) as u64)
    }
}

fn append_urls(current: &mut Vec<String>, incoming: Vec<String>) {
    for url in incoming {
        if !current.contains(&url) {
            current.push(url);
        }
    }
}

fn url_host(url: &str) -> Option<String> {
    Url::parse(url).ok()?.host_str().map(str::to_owned)
}

fn preferred_urls<'a>(
    urls: &'a [String],
    host: Option<&'a str>,
) -> impl Iterator<Item = &'a String> + 'a {
    urls.iter()
        .filter(move |url| host.is_some() && url_host(url).as_deref() == host)
        .chain(
            urls.iter()
                .filter(move |url| host.is_none() || url_host(url).as_deref() != host),
        )
}

fn quality_distance(current: u32, preferred: u32) -> (bool, u32) {
    (current > preferred, current.abs_diff(preferred))
}

fn audio_rank(code: u32) -> u32 {
    AudioQuality::ALL
        .iter()
        .rev()
        .position(|quality| quality.code() == code)
        .map_or(0, |index| index as u32 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        catalog.add_playback(playback, VideoQuality::P1080.code());
        let selected = catalog.default_selection(VideoQuality::P1080, AudioQuality::Kbps132, &[]);

        let follows = catalog.media(selected, Some("mirror.example"), true, false);
        assert_eq!(follows.candidates[0].url, mirror);
        assert_eq!(follows.candidates[0].audio.as_deref(), Some(mirror_audio));
        assert_eq!(follows.candidates[1].url, mirror);
        assert_eq!(follows.candidates[1].audio.as_deref(), Some(audio));

        let independent = catalog.media(selected, Some("mirror.example"), false, false);
        assert_eq!(independent.candidates[0].url, mirror);
        assert_eq!(independent.candidates[0].audio.as_deref(), Some(audio));
    }
}
