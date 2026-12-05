mod live;
mod quality;

use std::{collections::HashSet, num::NonZeroU64, time::Duration};

use http::HeaderValue;
use media_core::source::{Media, MediaCandidate};
use serde::{Deserialize, Serialize};
use url::Url;

pub use live::{LiveArea, LiveRoom, LiveRoomInfo, LiveStream};
pub use quality::{Rebuffering, RebufferingPhase, VideoQualityPreference};

use crate::{
    RequestError, accounts::PlaybackAccount, links::Bvid, pgc::PlaybackEpisode,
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

pub struct StreamCatalog {
    pub video: Vec<VideoTrack>,
    pub audio: Vec<AudioTrack>,
    pub translations: Vec<TranslationLanguage>,
    pub translation: AudioTranslation,
    pub preview: bool,
    pub pgc_segments: Vec<PgcSegment>,
    pub resume_position: Option<std::time::Duration>,
    pub referer: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(transparent)]
pub struct TranslationCode(String);

impl TranslationCode {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AudioTranslation {
    Off,
    Language(TranslationCode),
}

impl AudioTranslation {
    pub fn query_value(&self) -> &str {
        match self {
            Self::Off => "",
            Self::Language(code) => &code.0,
        }
    }

    pub fn from_code(code: Option<TranslationCode>) -> Self {
        code.filter(|code| !code.0.is_empty())
            .map_or(Self::Off, Self::Language)
    }
}

pub struct TranslationLanguage {
    pub code: TranslationCode,
    pub label: String,
    pub automatic: bool,
}

pub struct StreamOptions<'a> {
    pub guest_1080: bool,
    pub authenticated: bool,
    pub cookie: Option<&'a HeaderValue>,
    pub translation: Option<&'a AudioTranslation>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct CatalogRequest {
    pub bvid: Bvid,
    pub cid: NonZeroU64,
    pub episode: Option<PlaybackEpisode>,
    pub account: PlaybackAccount,
    pub guest_1080: bool,
    pub translation: Option<AudioTranslation>,
}

impl CatalogRequest {
    pub fn fetch(&self, streams: &dyn StreamsPort) -> Result<StreamCatalog, RequestError> {
        streams.stream_catalog(
            &self.bvid,
            self.cid,
            self.episode,
            StreamOptions {
                guest_1080: self.guest_1080,
                authenticated: self.account.authenticated,
                cookie: self.account.cookie.as_ref(),
                translation: self.translation.as_ref(),
            },
        )
    }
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
    pub urls: Vec<String>,
}

pub struct VideoSource {
    pub segments: Vec<Vec<String>>,
    pub separate_audio: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Selection {
    pub video: usize,
    pub audio: Option<usize>,
}

#[derive(Clone)]
pub struct CdnEndpoint {
    pub host: String,
    pub url: String,
    pub referer: String,
}

impl StreamCatalog {
    pub fn default_selection(
        &self,
        video: VideoQualityPreference,
        audio: AudioQuality,
        codecs: &[Codec],
    ) -> Selection {
        let video = match video {
            VideoQualityPreference::Automatic => self.highest_video(codecs),
            VideoQualityPreference::Fixed(video) => self
                .video
                .iter()
                .enumerate()
                .min_by_key(|(_, track)| {
                    (
                        quality_distance(track.quality, video.code()),
                        codec_rank(track.codec, codecs),
                    )
                })
                .map(|(index, _)| index),
        }
        .unwrap_or(0);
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

    pub fn highest_video(&self, codecs: &[Codec]) -> Option<usize> {
        let quality = self.video.iter().map(|track| track.quality).max()?;
        self.video_for_quality(quality, None, codecs)
    }

    pub fn lower_video(&self, selection: Selection, codecs: &[Codec]) -> Option<usize> {
        let current = self.video.get(selection.video)?;
        let quality = self
            .video
            .iter()
            .map(|track| track.quality)
            .filter(|&quality| quality < current.quality)
            .max()?;
        self.video_for_quality(quality, current.codec, codecs)
    }

    pub fn video_for_quality(
        &self,
        quality: u32,
        preferred_codec: Option<Codec>,
        codecs: &[Codec],
    ) -> Option<usize> {
        self.video
            .iter()
            .enumerate()
            .filter(|(_, track)| track.quality == quality)
            .min_by_key(|(_, track)| {
                (
                    preferred_codec.is_some() && track.codec != preferred_codec,
                    codec_rank(track.codec, codecs),
                )
            })
            .map(|(index, _)| index)
    }

    pub fn media(&self, selection: Selection, host: Option<&str>, audio_only: bool) -> Media {
        let audio = selection.audio.and_then(|index| self.audio.get(index));
        let mut candidates = Vec::new();
        if let Some(audio) = audio.filter(|_| audio_only) {
            candidates.extend(preferred_urls(&audio.urls, host).map(|url| MediaCandidate {
                url: url.clone(),
                audio: None,
            }));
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
                if let Some(track) = audio.filter(|_| separate_audio) {
                    let audio_host = url_host(first);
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
        cdn_endpoints(
            self.video
                .get(selection.video)
                .into_iter()
                .flat_map(|track| &track.sources)
                .flat_map(|source| source.segments.first().into_iter().flatten()),
            &self.referer,
        )
    }

    pub fn add_video(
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

fn url_host(url: &str) -> Option<String> {
    Url::parse(url).ok()?.host_str().map(str::to_owned)
}

fn cdn_endpoints<'a>(
    urls: impl IntoIterator<Item = &'a String>,
    referer: &str,
) -> Vec<CdnEndpoint> {
    let mut seen = HashSet::new();
    urls.into_iter()
        .filter_map(|url| {
            let host = url_host(url)?;
            seen.insert(host.clone()).then(|| CdnEndpoint {
                host,
                url: url.clone(),
                referer: referer.to_owned(),
            })
        })
        .collect()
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

fn codec_rank(codec: Option<Codec>, codecs: &[Codec]) -> usize {
    codec
        .and_then(|codec| codecs.iter().position(|&item| item == codec))
        .unwrap_or(usize::MAX)
}

pub fn quality_distance(current: u32, preferred: u32) -> (bool, u32) {
    (current > preferred, current.abs_diff(preferred))
}

pub fn audio_rank(code: u32) -> u32 {
    AudioQuality::ALL
        .iter()
        .rev()
        .position(|quality| quality.code() == code)
        .map_or(0, |index| index as u32 + 1)
}

pub trait StreamsPort {
    fn stream_catalog(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        episode: Option<PlaybackEpisode>,
        options: StreamOptions<'_>,
    ) -> Result<StreamCatalog, RequestError>;

    fn probe_cdn(&self, endpoint: &CdnEndpoint) -> Result<u64, RequestError>;

    fn cdn_latency(&self, endpoint: &CdnEndpoint) -> Result<Duration, RequestError>;

    fn live_room(
        &self,
        room: NonZeroU64,
        quality: u32,
        audio_only: bool,
        cookie: Option<&HeaderValue>,
    ) -> Result<LiveRoom, RequestError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_starts_highest_and_steps_down_distinct_qualities() {
        let catalog = StreamCatalog {
            video: [
                (80, Some(Codec::Hevc)),
                (116, Some(Codec::Avc)),
                (112, Some(Codec::Avc)),
                (116, Some(Codec::Av1)),
                (112, Some(Codec::Hevc)),
                (64, None),
                (112, Some(Codec::Av1)),
                (80, Some(Codec::Avc)),
            ]
            .into_iter()
            .map(|(quality, codec)| VideoTrack {
                quality,
                codec,
                label: String::new(),
                separate_audio: false,
                sources: vec![],
            })
            .collect(),
            audio: vec![],
            translations: vec![],
            translation: AudioTranslation::Off,
            preview: false,
            pgc_segments: vec![],
            resume_position: None,
            referer: String::new(),
        };
        let codecs = &[Codec::Hevc, Codec::Av1, Codec::Avc];
        let initial = catalog.default_selection(
            VideoQualityPreference::Automatic,
            AudioQuality::default(),
            codecs,
        );
        assert_eq!(initial.video, 3);
        assert_eq!(catalog.lower_video(initial, codecs), Some(6));
        assert_eq!(
            catalog.lower_video(
                Selection {
                    video: 6,
                    ..initial
                },
                codecs
            ),
            Some(0),
        );
        assert_eq!(
            catalog.lower_video(
                Selection {
                    video: 5,
                    ..initial
                },
                codecs
            ),
            None,
        );
        assert_eq!(catalog.video_for_quality(120, None, codecs), None);
        assert_eq!(
            catalog
                .default_selection(
                    VideoQualityPreference::Fixed(VideoQuality::P1080p60),
                    AudioQuality::default(),
                    codecs,
                )
                .video,
            initial.video,
        );
        assert_eq!(
            catalog
                .default_selection(
                    VideoQualityPreference::Fixed(VideoQuality::P720p60),
                    AudioQuality::default(),
                    codecs,
                )
                .video,
            5,
        );
    }
}
