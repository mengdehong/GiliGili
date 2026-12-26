use std::{
    collections::HashSet,
    num::{NonZeroU32, NonZeroU64},
    time::{Duration, Instant},
};

use app_core::{
    Application, RequestError,
    accounts::Purpose,
    streams::{Codec, LiveContainer, LiveQuality, LiveRoomInfo, LiveStream, quality_distance},
};
use url::Url;

pub use app_core::live_browse::{LiveArea, LiveRoomCard, LiveSubarea};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browse {
    All,
    Following,
    Hot,
    Area {
        parent: NonZeroU32,
        child: Option<NonZeroU32>,
    },
}

impl Browse {
    pub fn tab(self) -> ui_model::navigation::LiveTab {
        use ui_model::navigation::LiveTab;
        match self {
            Self::All | Self::Area { .. } => LiveTab::Area,
            Self::Hot => LiveTab::Hot,
            Self::Following => LiveTab::Following,
        }
    }
}

pub fn room_input(input: &str) -> Option<NonZeroU64> {
    let input = input.trim();
    if input.bytes().all(|c| c.is_ascii_digit()) {
        input.parse().ok()
    } else {
        direct(input)
    }
}

pub struct Page {
    pub rooms: Vec<LiveRoomCard>,
    pub next: Option<NonZeroU32>,
}

pub fn areas(app: &Application) -> Result<Vec<LiveArea>, RequestError> {
    app.live_directory()
        .live_areas(app.search_cookie(false)?.as_ref())
}

pub fn page(app: &Application, browse: Browse, number: NonZeroU32) -> Result<Page, RequestError> {
    let page = match browse {
        Browse::All => {
            let areas = areas(app)?;
            let Some(first) = areas.first() else {
                return Ok(Page {
                    rooms: Vec::new(),
                    next: None,
                });
            };
            app.live_directory().live_area_rooms(
                first.id,
                None,
                number,
                app.search_cookie(false)?.as_ref(),
            )?
        }
        Browse::Following => {
            let account = app.playback_account_for(Purpose::Main)?;
            let cookie = account
                .cookie
                .as_ref()
                .ok_or_else(|| RequestError::SignIn("登录主账号后可查看关注的直播。".into()))?;
            app.live_directory().live_following(number, cookie)?
        }
        Browse::Hot => {
            let (session, buvid) = app.selected_session(Purpose::Recommendations)?;
            app.live_directory()
                .live_hot(number, session.as_ref(), buvid.as_ref())?
        }
        Browse::Area { parent, child } => app.live_directory().live_area_rooms(
            parent,
            child,
            number,
            app.search_cookie(false)?.as_ref(),
        )?,
    };
    let next = if page.has_next && !page.rooms.is_empty() {
        Some(
            number
                .checked_add(1)
                .ok_or_else(|| RequestError::InvalidResponse("直播列表页码超出范围。".into()))?,
        )
    } else {
        None
    };
    Ok(Page {
        rooms: page.rooms,
        next,
    })
}

pub fn direct(input: &str) -> Option<NonZeroU64> {
    fn number(value: &str) -> Option<NonZeroU64> {
        let value = value.trim();
        (!value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| value.parse().ok())
            .flatten()
    }
    let input = input.trim();
    if input
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("live:"))
    {
        return number(&input[5..]);
    }
    let url = if input.starts_with("live.bilibili.com/") {
        Url::parse(&format!("https://{input}")).ok()?
    } else {
        Url::parse(input).ok()?
    };
    if !matches!(url.scheme(), "https" | "http")
        || url.host_str() != Some("live.bilibili.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    let path = url.path().trim_matches('/');
    number(path.strip_prefix("blanc/").unwrap_or(path))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Hls,
    Flv,
}

impl Transport {
    pub fn mime(self) -> &'static str {
        match self {
            Self::Hls => "application/vnd.apple.mpegurl",
            Self::Flv => "video/x-flv",
        }
    }
}

pub struct Room {
    pub info: LiveRoomInfo,
    pub playback: Option<Playback>,
    pub policy: Quality,
}

pub fn room(
    app: &Application,
    id: NonZeroU64,
    mut policy: Quality,
    codecs: &[Codec],
    flv: bool,
) -> Result<Room, RequestError> {
    let account = app.playback_account()?;
    loop {
        let room =
            app.streams()
                .live_room(id, policy.requested(), false, account.cookie.as_ref())?;
        let playback = room
            .stream
            .map(|stream| Playback::from_stream(stream, codecs));
        if let Some(media) = &playback
            && media.preferred(flv).is_none()
            && let Some(lower) = policy.lower(media)
        {
            policy = lower;
            continue;
        }
        return Ok(Room {
            info: room.info,
            playback,
            policy,
        });
    }
}

pub struct Playback {
    quality: u32,
    qualities: Vec<(u32, String)>,
    hls: Vec<String>,
    flv: Vec<String>,
    referer: String,
}

/// State for one room. Re-resolve only qualities advertised by the service.
/// A manual quality or transport selection takes precedence over adaptation.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quality {
    requested: Option<u32>,
    fixed: bool,
    reductions: u8,
    stalls: crate::playback::Stalls,
}

impl Quality {
    pub fn fixed(requested: u32) -> Self {
        Self {
            requested: Some(requested),
            fixed: true,
            ..Self::default()
        }
    }

    pub fn requested(self) -> Option<u32> {
        self.requested
    }

    pub fn automatic(self) -> bool {
        !self.fixed
    }

    /// Ignore short transitions on start. Once actual playback has stalled twice
    /// in a short interval, shorten the grace period for the second stall.
    pub fn grace(&mut self, now: Instant) -> Option<Duration> {
        if self.fixed || self.reductions >= 2 {
            return None;
        }
        Some(self.stalls.grace(now))
    }

    pub fn lower(self, stream: &Playback) -> Option<Self> {
        if self.fixed || self.reductions >= 2 {
            return None;
        }
        let preferred = if self.reductions == 0 {
            LiveQuality::UltraHd
        } else {
            LiveQuality::Fluent
        };
        let current = self
            .requested
            .map_or(stream.quality, |q| q.min(stream.quality));
        let next = stream
            .qualities
            .iter()
            .map(|pair| pair.0)
            .filter(|q| *q > 0 && *q < current)
            .min_by_key(|q| quality_distance(*q, preferred.code()))?;
        Some(Self {
            requested: Some(next),
            reductions: self.reductions + 1,
            ..Self::default()
        })
    }
}

#[derive(Clone)]
pub struct Source {
    pub urls: Vec<String>,
    pub referer: String,
    pub mime: &'static str,
    pub transport: Transport,
    pub quality: u32,
}

impl Source {
    pub fn lines(&self) -> Vec<usize> {
        let mut hosts = HashSet::new();
        self.urls
            .iter()
            .enumerate()
            .filter_map(|(index, url)| {
                let parsed = app_core::https_url(url)?;
                hosts.insert(parsed.host_str()?.to_owned()).then_some(index)
            })
            .collect()
    }

    pub fn prefer_line(mut self, index: usize) -> Option<Self> {
        self.urls.get_mut(..=index)?.rotate_right(1);
        Some(self)
    }
}

fn transport(url: &Url) -> Option<Transport> {
    let path = url.path().to_ascii_lowercase();
    if path.ends_with(".m3u8") {
        Some(Transport::Hls)
    } else if path.ends_with(".flv") {
        Some(Transport::Flv)
    } else {
        None
    }
}

fn explicit_avc(url: &Url) -> bool {
    let avc = |value: &str| {
        let value = value.to_ascii_lowercase();
        matches!(value.as_str(), "avc" | "h264" | "avc1") || value.starts_with("avc1.")
    };
    url.query_pairs().any(|(key, value)| {
        matches!(key.as_ref(), "codec" | "codec_name" | "vcodec") && avc(&value)
    }) || url.path().split(['/', '_', '-', '.']).any(avc)
}

struct Candidate {
    url: String,
    host: String,
    rank: u8,
}

fn select(mut sources: Vec<Candidate>, diverse: bool) -> Vec<String> {
    sources.sort_by_key(|source| source.rank);
    if !diverse {
        return sources
            .into_iter()
            .take(4)
            .map(|source| source.url)
            .collect();
    }
    let mut hosts = HashSet::new();
    let mut selected = Vec::new();
    let mut same_host = Vec::new();
    for source in sources {
        if selected.len() < 4 && hosts.insert(source.host) {
            selected.push((source.rank, source.url));
        } else {
            same_host.push((source.rank, source.url));
        }
    }
    let remaining = 4 - selected.len();
    selected.extend(same_host.into_iter().take(remaining));
    selected.sort_by_key(|(rank, _)| *rank);
    selected.into_iter().map(|(_, url)| url).collect()
}

impl Playback {
    pub fn from_stream(stream: LiveStream, codecs: &[Codec]) -> Self {
        let quality = stream.quality;
        let qualities = stream.qualities.clone();
        let (media, metadata) = stream.into_parts();
        let described = metadata
            .iter()
            .any(|source| source.container.is_some() || source.codec.is_some());
        let mut hls = Vec::new();
        let mut flv = Vec::new();
        for (index, candidate) in media.candidates.into_iter().take(128).enumerate() {
            if candidate.audio.is_some() {
                continue;
            }
            if hls
                .iter()
                .chain(&flv)
                .any(|source: &Candidate| source.url == candidate.url)
            {
                continue;
            }
            let Some(url) = app_core::https_url(&candidate.url) else {
                continue;
            };
            let info = metadata.get(index).copied().unwrap_or_default();
            if info.codec.is_some_and(|codec| !codecs.contains(&codec)) {
                continue;
            }
            let format = match info.container {
                Some(LiveContainer::Ts | LiveContainer::Fmp4) => Some(Transport::Hls),
                Some(LiveContainer::Flv) => Some(Transport::Flv),
                None => transport(&url),
            };
            let avc = match info.codec {
                Some(Codec::Avc) => true,
                Some(_) => false,
                None => explicit_avc(&url),
            };
            let rank = match format {
                Some(Transport::Hls) if described => match (info.container, avc) {
                    (Some(LiveContainer::Fmp4), true) => 0,
                    (Some(LiveContainer::Fmp4), false) => 1,
                    (_, true) => 2,
                    (_, false) => 3,
                },
                Some(Transport::Hls) => u8::from(!avc),
                Some(Transport::Flv) if described => u8::from(!avc),
                _ => 0,
            };
            let source = Candidate {
                url: candidate.url,
                host: url.host_str().unwrap_or_default().to_owned(),
                rank,
            };
            match format {
                Some(Transport::Hls) => hls.push(source),
                Some(Transport::Flv) => flv.push(source),
                None => {}
            }
        }
        Self {
            quality,
            qualities,
            hls: select(hls, described),
            flv: select(flv, described),
            referer: media.referer,
        }
    }

    pub fn quality(&self) -> u32 {
        self.quality
    }

    pub fn label(&self) -> String {
        self.qualities
            .iter()
            .find(|pair| pair.0 == self.quality)
            .map(|pair| pair.1.clone())
            .filter(|label| !label.trim().is_empty())
            .unwrap_or_else(|| "当前画质".into())
    }
    pub fn qualities(&self) -> &[(u32, String)] {
        &self.qualities
    }
    pub fn transports(&self) -> Vec<Transport> {
        let mut formats = Vec::new();
        if !self.hls.is_empty() {
            formats.push(Transport::Hls);
        }
        if !self.flv.is_empty() {
            formats.push(Transport::Flv);
        }
        formats
    }

    pub fn preferred(&self, flv: bool) -> Option<Transport> {
        self.transports()
            .into_iter()
            .find(|format| *format == Transport::Hls || flv)
    }

    pub fn source(&self, transport: Transport) -> Result<Source, RequestError> {
        let urls = match transport {
            Transport::Hls => &self.hls,
            Transport::Flv => &self.flv,
        };
        if urls.is_empty() {
            return Err(RequestError::Unavailable(
                match transport {
                    Transport::Hls => "当前画质没有可识别的 HTTPS HLS 来源，可尝试其他画质。",
                    Transport::Flv => "当前画质没有可识别的 HTTPS FLV 来源，可尝试其他画质。",
                }
                .into(),
            ));
        }
        Ok(Source {
            urls: urls.clone(),
            referer: self.referer.clone(),
            mime: transport.mime(),
            transport,
            quality: self.quality,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use media_core::source::{Media, MediaCandidate};

    fn playback(urls: &[&str]) -> Playback {
        Playback::from_stream(
            LiveStream::new(
                10000,
                vec![(10000, "原画".into()), (80, "流畅".into())],
                Media {
                    audio_key: None,
                    volume: None,
                    candidates: urls
                        .iter()
                        .map(|url| MediaCandidate {
                            url: (*url).into(),
                            audio: None,
                        })
                        .collect(),
                    referer: "https://live.bilibili.com/42".into(),
                },
            ),
            &[Codec::Avc, Codec::Hevc, Codec::Av1],
        )
    }

    fn described(sources: &[(&str, Option<LiveContainer>, Option<Codec>)]) -> Playback {
        device_stream(sources, &[Codec::Avc, Codec::Hevc, Codec::Av1])
    }

    fn device_stream(
        sources: &[(&str, Option<LiveContainer>, Option<Codec>)],
        codecs: &[Codec],
    ) -> Playback {
        use app_core::streams::LiveSourceMetadata;
        let media = Media {
            audio_key: None,
            volume: None,
            candidates: sources
                .iter()
                .map(|(url, _, _)| MediaCandidate {
                    url: (*url).into(),
                    audio: None,
                })
                .collect(),
            referer: "https://live.bilibili.com/42".into(),
        };
        let metadata = sources
            .iter()
            .map(|(_, container, codec)| LiveSourceMetadata {
                container: *container,
                codec: *codec,
            })
            .collect();
        Playback::from_stream(
            LiveStream::new(400, vec![(400, "蓝光".into())], media).with_metadata(metadata),
            codecs,
        )
    }

    #[test]
    fn unsupported_codecs_do_not_consume_attempts_and_unknown_ones_remain_playable() {
        let catalog = device_stream(
            &[
                (
                    "https://a.invalid/enhanced",
                    Some(LiveContainer::Fmp4),
                    Some(Codec::Av1),
                ),
                (
                    "https://a.invalid/base",
                    Some(LiveContainer::Ts),
                    Some(Codec::Avc),
                ),
                ("https://a.invalid/backup.m3u8", None, None),
            ],
            &[Codec::Avc],
        );
        assert_eq!(
            catalog.source(Transport::Hls).unwrap().urls,
            ["https://a.invalid/base", "https://a.invalid/backup.m3u8"]
        );
        let catalog = device_stream(
            &[
                (
                    "https://a.invalid/enhanced",
                    Some(LiveContainer::Fmp4),
                    Some(Codec::Av1),
                ),
                (
                    "https://a.invalid/base",
                    Some(LiveContainer::Flv),
                    Some(Codec::Avc),
                ),
            ],
            &[Codec::Avc, Codec::Hevc],
        );
        assert_eq!(catalog.preferred(false), None);
        assert_eq!(catalog.preferred(true), Some(Transport::Flv));
    }

    #[test]
    fn automatic_never_repeats_rejected_levels_or_overrides_manual_quality() {
        let mut catalog = playback(&["https://a.invalid/main.m3u8"]);
        catalog
            .qualities
            .extend([(250, "超清".into()), (400, "蓝光".into())]);
        let mut quality = Quality::default();
        let t = Instant::now();
        assert_eq!(quality.grace(t), Some(Duration::from_secs(6)));
        assert_eq!(
            quality.grace(t + Duration::from_secs(7)),
            Some(Duration::from_secs(2))
        );
        assert_eq!(
            quality.grace(t + Duration::from_secs(38)),
            Some(Duration::from_secs(6))
        );
        let next = quality.lower(&catalog).unwrap();
        assert_eq!(next.requested(), Some(250));
        let mut final_level = next.lower(&catalog).unwrap();
        assert_eq!(final_level.requested(), Some(80));
        assert!(final_level.lower(&catalog).is_none());
        assert!(final_level.grace(t).is_none());
        assert!(Quality::fixed(400).lower(&catalog).is_none());
        catalog.quality = 80;
        assert!(Quality::default().lower(&catalog).is_none());
    }

    #[test]
    fn fragmented_mp4_avc_precedes_ts_without_rewriting_signed_sources() {
        let playback = described(&[
            (
                "https://first.invalid/ts.m3u8?sign=one",
                Some(LiveContainer::Ts),
                Some(Codec::Avc),
            ),
            (
                "https://second.invalid/ts.m3u8?sign=two",
                Some(LiveContainer::Ts),
                Some(Codec::Avc),
            ),
            (
                "https://third.invalid/fmp4.m3u8?sign=three%2Ffour",
                Some(LiveContainer::Fmp4),
                Some(Codec::Avc),
            ),
        ]);
        assert_eq!(
            playback.source(Transport::Hls).unwrap().urls,
            [
                "https://third.invalid/fmp4.m3u8?sign=three%2Ffour",
                "https://first.invalid/ts.m3u8?sign=one",
                "https://second.invalid/ts.m3u8?sign=two",
            ]
        );
        assert_eq!(playback.quality(), 400);
    }

    #[test]
    fn declared_codecs_and_containers_rank_without_mime_guessing() {
        let playback = described(&[
            (
                "https://a.invalid/ts_avc.m3u8",
                Some(LiveContainer::Ts),
                Some(Codec::Hevc),
            ),
            ("https://b.invalid/unknown.m3u8?codec=avc", None, None),
            (
                "https://c.invalid/fragmented",
                Some(LiveContainer::Fmp4),
                Some(Codec::Hevc),
            ),
            (
                "https://d.invalid/fragmented",
                Some(LiveContainer::Fmp4),
                Some(Codec::Avc),
            ),
        ]);
        assert_eq!(
            playback.source(Transport::Hls).unwrap().urls,
            [
                "https://d.invalid/fragmented",
                "https://c.invalid/fragmented",
                "https://b.invalid/unknown.m3u8?codec=avc",
                "https://a.invalid/ts_avc.m3u8",
            ]
        );
        assert!(playback.source(Transport::Flv).is_err());
    }

    #[test]
    fn bounded_candidates_cover_other_hosts_before_repeated_lines() {
        let playback = described(&[
            (
                "https://a.invalid/one",
                Some(LiveContainer::Fmp4),
                Some(Codec::Avc),
            ),
            (
                "https://a.invalid/two",
                Some(LiveContainer::Fmp4),
                Some(Codec::Avc),
            ),
            (
                "https://a.invalid/three",
                Some(LiveContainer::Fmp4),
                Some(Codec::Avc),
            ),
            (
                "https://b.invalid/ts",
                Some(LiveContainer::Ts),
                Some(Codec::Avc),
            ),
            (
                "https://c.invalid/ts",
                Some(LiveContainer::Ts),
                Some(Codec::Hevc),
            ),
        ]);
        assert_eq!(
            playback.source(Transport::Hls).unwrap().urls,
            [
                "https://a.invalid/one",
                "https://a.invalid/two",
                "https://b.invalid/ts",
                "https://c.invalid/ts",
            ]
        );
    }

    #[test]
    fn flv_prefers_declared_avc_and_still_refuses_cleartext() {
        let playback = described(&[
            (
                "https://a.invalid/live_avc.flv",
                Some(LiveContainer::Flv),
                Some(Codec::Hevc),
            ),
            (
                "https://b.invalid/live",
                Some(LiveContainer::Flv),
                Some(Codec::Avc),
            ),
            (
                "http://c.invalid/live",
                Some(LiveContainer::Fmp4),
                Some(Codec::Avc),
            ),
        ]);
        assert_eq!(
            playback.source(Transport::Flv).unwrap().urls,
            ["https://b.invalid/live", "https://a.invalid/live_avc.flv",]
        );
        assert!(playback.source(Transport::Hls).is_err());
    }

    #[test]
    fn line_selection_deduplicates_hosts_and_retains_fallbacks() {
        let urls = [
            "https://a.invalid/a.m3u8",
            "https://a.invalid/b.m3u8",
            "https://b.invalid/c.m3u8",
        ];
        let source = playback(&urls).source(Transport::Hls).unwrap();
        assert_eq!(source.lines(), [0, 2]);
        assert!(source.clone().prefer_line(3).is_none());
        assert_eq!(
            source.prefer_line(2).unwrap().urls,
            [urls[2], urls[0], urls[1]]
        );
    }

    #[test]
    fn absent_metadata_preserves_legacy_candidate_order_and_limit() {
        let sources = [
            "https://a.invalid/one.m3u8",
            "https://a.invalid/two.m3u8",
            "https://a.invalid/three.m3u8",
            "https://a.invalid/four.m3u8",
            "https://b.invalid/five.m3u8",
        ];
        let unknown: Vec<_> = sources.iter().map(|url| (*url, None, None)).collect();
        assert_eq!(
            described(&unknown).source(Transport::Hls).unwrap().urls,
            playback(&sources).source(Transport::Hls).unwrap().urls
        );
        assert_eq!(
            described(&unknown)
                .source(Transport::Hls)
                .unwrap()
                .urls
                .len(),
            4
        );
    }

    #[test]
    fn room_field_accepts_positive_numbers_and_live_links_only() {
        assert_eq!(room_input(" 234 "), NonZeroU64::new(234));
        assert_eq!(
            room_input("https://live.bilibili.com/blanc/234?from=app"),
            NonZeroU64::new(234)
        );
        for invalid in [
            "",
            "0",
            "-1",
            "18446744073709551616",
            "https://www.bilibili.com/video/234",
        ] {
            assert_eq!(room_input(invalid), None);
        }
    }

    #[test]
    fn explicit_live_links_do_not_capture_numeric_searches_or_video_links() {
        assert_eq!(direct("live:42").unwrap().get(), 42);
        assert_eq!(
            direct(" https://live.bilibili.com/blanc/42?from=share ")
                .unwrap()
                .get(),
            42
        );
        assert_eq!(direct("live.bilibili.com/42/").unwrap().get(), 42);
        assert_eq!(direct("http://live.bilibili.com/42").unwrap().get(), 42);
        for input in [
            "42",
            "0",
            "live:0",
            "live:+42",
            "live:BV1B7411m7LV",
            "https://www.bilibili.com/video/av42",
            "https://live.bilibili.com.invalid/42",
            "https://user@live.bilibili.com/42",
            "https://live.bilibili.com/42/43",
        ] {
            assert!(direct(input).is_none(), "{input}");
        }
    }

    #[test]
    fn hls_and_flv_are_not_interchangeable_and_signed_addresses_are_preserved() {
        let playback = playback(&[
            "https://cdn.invalid/live.flv?sign=a%2Fb",
            "https://cdn.invalid/live.m3u8?sign=x%2By",
            "https://cdn.invalid/live.m3u8?sign=x%2By",
        ]);
        assert_eq!(playback.transports(), [Transport::Hls, Transport::Flv]);
        assert_eq!(playback.quality(), 10000);
        assert_eq!(playback.qualities().len(), 2);
        let hls = playback.source(Transport::Hls).unwrap();
        assert_eq!(hls.urls, ["https://cdn.invalid/live.m3u8?sign=x%2By"]);
        assert_eq!(hls.mime, "application/vnd.apple.mpegurl");
        assert_eq!(hls.referer, "https://live.bilibili.com/42");
        assert_eq!(
            playback.source(Transport::Flv).unwrap().urls,
            ["https://cdn.invalid/live.flv?sign=a%2Fb"]
        );
    }

    #[test]
    fn known_avc_hls_precedes_unknown_sources_without_guessing_other_codecs() {
        let playback = playback(&[
            "https://cdn.invalid/first.m3u8?codec=hevc",
            "https://cdn.invalid/second.m3u8",
            "https://cdn.invalid/third_avc.m3u8?sign=keep",
            "https://cdn.invalid/fourth.m3u8?codec=avc1.640028",
        ]);
        let urls = playback.source(Transport::Hls).unwrap().urls;
        assert_eq!(urls[0], "https://cdn.invalid/third_avc.m3u8?sign=keep");
        assert_eq!(urls[1], "https://cdn.invalid/fourth.m3u8?codec=avc1.640028");
        assert_eq!(urls[2], "https://cdn.invalid/first.m3u8?codec=hevc");
        assert_eq!(urls[3], "https://cdn.invalid/second.m3u8");
    }

    #[test]
    fn unsupported_or_cleartext_sources_do_not_silently_change_transport_policy() {
        let flv = playback(&["https://cdn.invalid/live.flv"]);
        assert!(flv.source(Transport::Hls).is_err());
        assert_eq!(flv.preferred(false), None);
        assert_eq!(flv.preferred(true), Some(Transport::Flv));
        let unsupported = playback(&[
            "http://cdn.invalid/live.m3u8",
            "https://cdn.invalid/play?format=hls",
            "https://user:password@cdn.invalid/live.m3u8",
        ]);
        assert!(unsupported.transports().is_empty());
        assert!(unsupported.source(Transport::Hls).is_err());
        assert!(unsupported.source(Transport::Flv).is_err());
    }
}
