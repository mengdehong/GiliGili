mod routes;
mod selection;

use routes::{Routes, candidates};
use selection::Plan;
pub(crate) use selection::Stalls;
pub use selection::{Choice, Choices, Recovery};

use media_core::time::Instant;
use std::time::Duration;

use app_core::{
    Application, RequestError,
    segments::Clips,
    streams::{
        AudioQualityPreference, AudioTranslation, Codec, PlaybackAccess, StreamCatalog,
        TranslationLanguage, VideoQualityPreference,
    },
};

use media_core::source::{LocalMedia, LocalTracks, TrackVolume};
use serde::Serialize;
use ui_model::format::{playable_video_qualities, video_label};
#[cfg(not(target_arch = "wasm32"))]
use url::Url;

use crate::catalog;

pub struct StreamOptions {
    pub video: VideoQualityPreference,
    pub audio: AudioQualityPreference,
    pub codecs: Vec<Codec>,
}

pub struct Playback {
    clip: catalog::Clip,
    catalog: StreamCatalog,
    segments: Clips,
    app: Application,
    plan: Plan,
    interactive: bool,
    codecs: Vec<Codec>,
    routes: Routes,
    video_host: Option<String>,
    audio_host: Option<String>,
    bandwidth: app_core::offline::OnlinePlayback,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    uri: String,
    duration_ms: u64,
}

#[derive(Clone)]
pub struct Source {
    pub segments: Vec<Segment>,
    pub video: Vec<String>,
    pub audio: Vec<String>,
    pub referer: String,
    pub quality: String,
    volume: Option<TrackVolume>,
    pub access: PlaybackAccess,
    pub position: Duration,
    pub hdr: bool,
    pub source_height: Option<u32>,
    pub source_fps: Option<f64>,
}

impl Source {
    pub fn mode(&self) -> media_core::playback::Mode {
        media_core::playback::Mode::vod(
            self.video.is_empty() && self.segments.is_empty() && !self.audio.is_empty(),
        )
    }

    pub fn volume_gain(&self, balance: bool) -> f64 {
        self.volume
            .as_ref()
            .filter(|_| balance)
            .map_or(0., TrackVolume::gain)
    }

    pub fn local(media: LocalMedia, position: Duration) -> Result<Self, RequestError> {
        let LocalMedia { tracks, volume } = media;
        let invalid = || RequestError::Unavailable("本地媒体轨道不可用。".into());
        let (parts, audio, audio_only) = match tracks {
            LocalTracks::Video { parts, audio } => (parts, audio, false),
            LocalTracks::Audio(path) => (Vec::new(), Some(path), true),
        };
        #[cfg(not(target_arch = "wasm32"))]
        let uri = |path: std::path::PathBuf| {
            Url::from_file_path(path)
                .map(String::from)
                .map_err(|_| invalid())
        };
        #[cfg(target_arch = "wasm32")]
        let uri = |_path: std::path::PathBuf| -> Result<String, RequestError> { Err(invalid()) };
        let mut segments = Vec::new();
        let mut video = Vec::new();
        match parts.len() {
            0 if audio_only => {}
            1 => {
                if let Some((path, _)) = parts.into_iter().next() {
                    video.push(uri(path)?);
                }
            }
            2..=256 if audio.is_none() => {
                for (path, duration_ms) in parts {
                    if duration_ms == 0 {
                        return Err(invalid());
                    }
                    segments.push(Segment {
                        uri: uri(path)?,
                        duration_ms,
                    });
                }
            }
            _ => return Err(invalid()),
        }
        Ok(Self {
            video,
            segments,
            audio: audio.map(uri).transpose()?.into_iter().collect(),
            quality: if audio_only { "仅音频" } else { "离线" }.into(),
            referer: String::new(),
            volume,
            access: PlaybackAccess::Full,
            position,
            hdr: false,
            source_height: None,
            source_fps: None,
        })
    }
}

impl Playback {
    pub fn open(
        app: &Application,
        detail: &catalog::Detail,
        clip: impl Into<catalog::Clip>,
        options: StreamOptions,
        restored: Option<Choices>,
    ) -> Result<Self, RequestError> {
        let StreamOptions {
            video,
            audio,
            codecs,
        } = options;
        let bandwidth = app.online_playback();
        let clip = clip.into().resolve(app, detail)?;
        let mut catalog = detail.stream_catalog(app, &clip)?;
        catalog
            .video
            .retain(|track| track.codec.is_none_or(|c| codecs.contains(&c)));
        let selected = catalog::selection(&catalog, video, audio, &codecs)?;
        let mut plan = Plan::new(&catalog, selected, &codecs, video, restored);
        let interactive = detail.video.interactive || clip.scene().is_some();
        if interactive {
            plan.audio_only = false;
        }
        let mut segments = Clips::default();
        if !interactive && !catalog.access.is_limited() {
            segments.pgc = std::mem::take(&mut catalog.pgc_segments);
        }
        Ok(Self {
            clip,
            segments,
            app: app.clone(),
            plan,
            interactive,
            catalog,
            codecs,
            routes: Routes::default(),
            video_host: None,
            audio_host: None,
            bandwidth,
        })
    }

    pub fn fetch_translation(
        app: &Application,
        detail: &catalog::Detail,
        clip: &catalog::Clip,
        translation: AudioTranslation,
    ) -> Result<StreamCatalog, RequestError> {
        detail.stream_catalog_with_translation(app, clip, Some(translation))
    }

    pub fn is_limited(&self) -> bool {
        self.catalog.access.is_limited()
    }

    pub fn current_video_quality(&self) -> Option<u32> {
        self.catalog
            .video
            .get(self.plan.tracks.video)
            .map(|track| track.quality)
    }

    pub fn video_routes(&self) -> Vec<String> {
        self.catalog.cdn_hosts(self.plan.tracks)
    }

    pub fn audio_routes(&self) -> Vec<String> {
        self.catalog.audio_cdn_hosts(self.plan.tracks)
    }

    pub fn video_route(&self) -> Option<&str> {
        self.video_host.as_deref()
    }

    pub fn audio_route(&self) -> Option<&str> {
        self.audio_host.as_deref()
    }

    pub fn set_video_route(
        &mut self,
        host: Option<String>,
        position: Duration,
    ) -> Result<Option<Source>, RequestError> {
        if self.video_host == host {
            return Ok(None);
        }
        let previous = std::mem::replace(&mut self.video_host, host);
        match self.apply(self.plan, position) {
            Ok(source) => Ok(Some(source)),
            Err(error) => {
                self.video_host = previous;
                Err(error)
            }
        }
    }

    pub fn set_audio_route(
        &mut self,
        host: Option<String>,
        position: Duration,
    ) -> Result<Option<Source>, RequestError> {
        if self.audio_host == host {
            return Ok(None);
        }
        let previous = std::mem::replace(&mut self.audio_host, host);
        match self.apply(self.plan, position) {
            Ok(source) => Ok(Some(source)),
            Err(error) => {
                self.audio_host = previous;
                Err(error)
            }
        }
    }

    pub fn has_translations(&self) -> bool {
        !self.catalog.translations.is_empty()
    }

    pub fn translations(&self) -> &[TranslationLanguage] {
        &self.catalog.translations
    }

    pub fn translation(&self) -> &AudioTranslation {
        &self.catalog.translation
    }

    pub fn apply_translation(
        &mut self,
        mut catalog: StreamCatalog,
        position: Duration,
    ) -> Result<Source, RequestError> {
        let moved_translations = catalog.translations.is_empty();
        if moved_translations {
            catalog.translations = std::mem::take(&mut self.catalog.translations);
        }
        catalog
            .video
            .retain(|track| track.codec.is_none_or(|c| self.codecs.contains(&c)));
        let selected = match catalog::selection(
            &catalog,
            VideoQualityPreference::Automatic,
            AudioQualityPreference::Automatic,
            &self.codecs,
        ) {
            Ok(selected) => selected,
            Err(error) => {
                if moved_translations {
                    self.catalog.translations = catalog.translations;
                }
                return Err(error);
            }
        };
        let saved = self.plan.choices(&self.catalog);
        let mut plan = Plan::new(
            &catalog,
            selected,
            &self.codecs,
            VideoQualityPreference::Automatic,
            Some(saved),
        );
        if self.interactive {
            plan.audio_only = false;
        }
        let previous_catalog = std::mem::replace(&mut self.catalog, catalog);
        let previous_plan = self.plan;
        match self.apply(plan, position) {
            Ok(source) => Ok(source),
            Err(error) => {
                let mut failed = std::mem::replace(&mut self.catalog, previous_catalog);
                if moved_translations {
                    self.catalog.translations = std::mem::take(&mut failed.translations);
                }
                self.plan = previous_plan;
                Err(error)
            }
        }
    }

    pub fn clip(&self) -> &catalog::Clip {
        &self.clip
    }

    pub fn update(&mut self, phase: &media_core::playback::Phase) {
        self.bandwidth.update(phase);
    }

    pub fn cdn_sample(&self, detail: &catalog::Detail) -> Option<app_core::streams::CdnSample> {
        if self.plan.audio_only || !detail.records_progress() || self.catalog.access.is_limited() {
            return None;
        }
        let episode = match detail.series() {
            Some(series) => Some(
                crate::series::episode(&series.info, series.selected)
                    .ok()?
                    .playback(series.info.kind)?,
            ),
            None if detail.is_upload() => None,
            None => return None,
        };
        let track = self.catalog.video.get(self.plan.tracks.video)?;
        Some(app_core::streams::CdnSample {
            bvid: detail.video.bvid.clone(),
            cid: self.clip.cid(detail).ok()?,
            episode,
            title: detail.video.title.clone(),
            quality: track.quality,
            codec: track.codec,
        })
    }

    pub fn qualities(&self) -> Vec<(u32, &str)> {
        playable_video_qualities(&self.catalog).collect()
    }

    pub fn multiple_audio_tracks(&self) -> bool {
        self.catalog.audio.len() > 1
    }

    pub fn audio_tracks(&self) -> Vec<String> {
        self.catalog
            .audio
            .iter()
            .map(|track| track.label.clone())
            .collect()
    }

    pub fn community_target(&self, detail: &catalog::Detail) -> Option<crate::sponsor::Target> {
        if self.interactive
            || self.catalog.access.is_limited()
            || detail.series().is_some()
            || detail.local().is_some()
        {
            return None;
        }
        Some(crate::sponsor::Target {
            bvid: detail.video.bvid.clone(),
            cid: self.clip.cid(detail).ok()?,
        })
    }

    pub fn set_community(
        &mut self,
        detail: &catalog::Detail,
        target: &crate::sponsor::Target,
        clips: Vec<app_core::segments::CommunitySegment>,
    ) -> bool {
        if self.community_target(detail).as_ref() != Some(target) {
            return false;
        }
        self.segments.community = clips;
        true
    }

    pub fn segments(&self) -> &Clips {
        &self.segments
    }

    pub fn choices(&self) -> Choices {
        self.plan.choices(&self.catalog)
    }

    pub fn video_choice(&self) -> Option<u32> {
        (!self.plan.automatic).then(|| self.catalog.video[self.plan.tracks.video].quality)
    }

    pub fn can_listen(&self) -> bool {
        !self.interactive && self.plan.independent_audio(&self.catalog)
    }

    pub fn audio_only(&self) -> bool {
        self.plan.audio_only
    }

    pub fn audio_choice(&self) -> Option<usize> {
        self.plan.tracks.audio
    }

    pub fn current_label(&self) -> String {
        let track = &self.catalog.video[self.plan.tracks.video];
        format!("{} {}", track.label, track.codec.map_or("", |c| c.label()))
    }

    pub fn manifest(&self, candidate: usize) -> app_core::streams::VideoManifest {
        self.routes.manifest(candidate)
    }

    pub fn confirm(&self, candidate: usize) {
        if let Some(info) = self.routes.confirmed(candidate) {
            self.app.remember_vod_routes(&info);
        }
    }

    pub fn stall_grace(&mut self, now: Instant) -> Option<Duration> {
        self.plan.grace(&self.catalog, now)
    }

    pub fn download_quality(&self) -> Option<(u32, Option<u32>)> {
        if self.clip.scene().is_some() || self.catalog.access.is_limited() {
            return None;
        }
        let video = self.catalog.video.get(self.plan.tracks.video)?;
        let audio = self
            .catalog
            .selected_audio(self.plan.tracks)
            .map(|track| track.quality);
        Some((video.quality, audio))
    }

    pub fn source(&mut self, position: Duration) -> Result<Source, RequestError> {
        self.apply(self.plan, position)
    }

    fn apply(&mut self, plan: Plan, position: Duration) -> Result<Source, RequestError> {
        catalog::validate_selection(&self.catalog, plan.tracks)?;
        // Desktop can discard the picture from a muxed track. Android's
        // listening mode promises not to fetch it, so require a separate
        // track before asking the shared route planner for audio.
        if plan.audio_only && (self.interactive || !plan.independent_audio(&self.catalog)) {
            return Err(RequestError::Unavailable("本集不支持独立音轨。".into()));
        }
        let media = self.app.vod_media_with_hosts(
            &self.catalog,
            plan.tracks,
            self.video_host.as_deref(),
            self.audio_host.as_deref(),
            plan.audio_only,
        );
        let unavailable = || RequestError::Unavailable("没有可用的播放地址。".into());
        let first = media
            .candidates
            .iter()
            .find(|c| routes::acceptable(&c.url))
            .ok_or_else(unavailable)?;
        let primary = candidates(
            media
                .candidates
                .iter()
                .filter(|candidate| candidate.audio.is_some() == first.audio.is_some())
                .map(|candidate| candidate.url.as_str()),
        );
        let (video, audio, quality) = if plan.audio_only {
            let track = self
                .catalog
                .selected_audio(plan.tracks)
                .ok_or_else(unavailable)?;
            (vec![], primary, track.label.clone())
        } else {
            let audio = if let Some(track) = &first.audio {
                let audio = candidates(
                    std::iter::once(&track.primary)
                        .chain(&track.backups)
                        .map(String::as_str),
                );
                if audio.is_empty() {
                    return Err(unavailable());
                }
                audio
            } else {
                vec![]
            };
            let track = &self.catalog.video[plan.tracks.video];
            (
                primary,
                audio,
                video_label(track.quality, &track.label).to_owned(),
            )
        };
        let track = &self.catalog.video[plan.tracks.video];
        let video_quality = app_core::streams::VideoQuality::from_code(track.quality);
        let hdr = !plan.audio_only
            && matches!(
                video_quality,
                Some(
                    app_core::streams::VideoQuality::Hdr
                        | app_core::streams::VideoQuality::DolbyVision
                        | app_core::streams::VideoQuality::HdrVivid
                )
            );
        let source_height = (!plan.audio_only)
            .then_some(video_quality)
            .flatten()
            .and_then(|quality| match quality {
                app_core::streams::VideoQuality::P8k => Some(4320),
                app_core::streams::VideoQuality::P4k => Some(2160),
                app_core::streams::VideoQuality::P1080p60
                | app_core::streams::VideoQuality::P1080High
                | app_core::streams::VideoQuality::P1080
                | app_core::streams::VideoQuality::SuperResolution => Some(1080),
                app_core::streams::VideoQuality::P720p60
                | app_core::streams::VideoQuality::P720 => Some(720),
                app_core::streams::VideoQuality::P480 => Some(480),
                app_core::streams::VideoQuality::P360 => Some(360),
                app_core::streams::VideoQuality::P240 => Some(240),
                app_core::streams::VideoQuality::Hdr
                | app_core::streams::VideoQuality::DolbyVision
                | app_core::streams::VideoQuality::HdrVivid => None,
            });
        let source_fps = (!plan.audio_only)
            .then(|| {
                track.manifest_for(&first.url).frame_rate.or_else(|| {
                    matches!(
                        video_quality,
                        Some(
                            app_core::streams::VideoQuality::P1080p60
                                | app_core::streams::VideoQuality::P720p60
                        )
                    )
                    .then_some(60.)
                })
            })
            .flatten();
        let source = Source {
            segments: vec![],
            video,
            audio,
            quality,
            referer: media.referer,
            volume: media.volume,
            access: self.catalog.access,
            position: self
                .catalog
                .access
                .start_position(Some(position))
                .unwrap_or_default(),
            hdr,
            source_height,
            source_fps,
        };
        self.routes = Routes::from_source(&source, &self.catalog.video[plan.tracks.video]);
        self.plan = plan;
        Ok(source)
    }

    pub fn choose(
        &mut self,
        choice: Choice,
        position: Duration,
    ) -> Result<Option<Source>, RequestError> {
        let plan = self
            .plan
            .choose(&self.catalog, &self.codecs, choice)
            .ok_or_else(|| RequestError::Unavailable("播放轨道已经失效。".into()))?;
        if plan.tracks == self.plan.tracks && plan.audio_only == self.plan.audio_only {
            // Pinning the current track or re-enabling adaptation need not
            // recreate a decoder or lose the existing forward buffer.
            self.plan = plan;
            return Ok(None);
        }
        self.apply(plan, position).map(Some)
    }

    pub fn recover(&mut self, reason: Recovery, position: Duration) -> Option<Source> {
        let plan = self.plan.recover(&self.catalog, &self.codecs, reason)?;
        self.apply(plan, position).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(tracks: LocalTracks, position: Duration) -> Result<Source, RequestError> {
        Source::local(
            LocalMedia {
                tracks,
                volume: None,
            },
            position,
        )
    }

    #[test]
    fn volume_balance_uses_track_peak_limits_and_can_be_disabled() {
        let tracks = LocalTracks::Audio("/private/a".into());
        let volume = TrackVolume {
            measured_i: -20.,
            measured_tp: -3.,
            target_i: -14.,
            target_tp: -1.,
        };
        let media = LocalMedia {
            tracks,
            volume: Some(volume),
        };
        let source = Source::local(media, Duration::ZERO).unwrap();
        assert_eq!(source.volume_gain(true), 2.);
        assert_eq!(source.volume_gain(false), 0.);
        let unmeasured = local(LocalTracks::Audio("/private/a".into()), Duration::ZERO).unwrap();
        assert_eq!(unmeasured.volume_gain(true), 0.);
    }

    #[test]
    fn local_audio_preserves_the_track_kind_position_and_private_uri() {
        let tracks = LocalTracks::Audio("/private/独立 #音轨".into());
        let source = local(tracks, Duration::from_millis(7300)).unwrap();
        assert!(source.video.is_empty() && source.segments.is_empty());
        assert!(source.mode().audio_only());
        assert_eq!(
            source.audio,
            ["file:///private/%E7%8B%AC%E7%AB%8B%20%23%E9%9F%B3%E8%BD%A8"]
        );
        assert_eq!(source.position.as_millis(), 7300);
        assert!(local(LocalTracks::Audio("file".into()), Duration::ZERO).is_err());
        let empty = LocalTracks::Video {
            parts: vec![],
            audio: Some("/private/a".into()),
        };
        assert!(local(empty, Duration::ZERO).is_err());
    }

    #[test]
    fn split_local_streams_keep_audio_and_encode_private_paths() {
        let tracks = LocalTracks::Video {
            parts: vec![("/private/视频 #2".into(), 0)],
            audio: Some("/private/a&b".into()),
        };
        let source = local(tracks, Duration::from_secs(16)).unwrap();
        assert_eq!(source.audio, ["file:///private/a&b"]);
        assert_eq!(source.video, ["file:///private/%E8%A7%86%E9%A2%91%20%232"]);
        assert!(source.segments.is_empty());
        assert_eq!(source.position.as_secs(), 16);
    }

    #[test]
    fn consecutive_segments_are_never_fallback_sources() {
        let parts = vec![("/private/a".into(), 4000), ("/private/b".into(), 5000)];
        let tracks = LocalTracks::Video {
            parts: parts.clone(),
            audio: None,
        };
        let source = local(tracks, Duration::ZERO).unwrap();
        assert!(source.video.is_empty());
        assert_eq!(source.segments.len(), 2);
        assert_eq!(source.segments[1].duration_ms, 5000);
        let mixed = LocalTracks::Video {
            parts,
            audio: Some("/private/audio".into()),
        };
        assert!(local(mixed, Duration::ZERO).is_err());
    }
}
