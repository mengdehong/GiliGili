//! Decisions for a single resolved catalog. Native retry stays on the same
//! tracks. Only confirmed video failures or sustained playback stalls can
//! replace them, and only while the user has automatic selection enabled.
use media_core::time::Instant;
use std::time::Duration;

use app_core::streams::{Codec, PlaybackAccess, Selection, StreamCatalog, VideoQualityPreference};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stalls(Option<Instant>);

impl Stalls {
    pub(crate) fn grace(&mut self, now: Instant) -> Duration {
        let repeated = self
            .0
            .replace(now)
            .is_some_and(|last| now.saturating_duration_since(last) < Duration::from_secs(30));
        Duration::from_secs(if repeated { 2 } else { 6 })
    }
}

/// Stable identifiers only. Catalog positions and media addresses never enter
/// the navigation history or transfer from one part to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choices {
    fixed: Option<(u32, Option<Codec>)>,
    audio: Option<u32>,
    audio_only: bool,
}

impl Choices {
    pub fn listening(quality: VideoQualityPreference) -> Self {
        Self {
            fixed: match quality {
                VideoQualityPreference::Automatic => None,
                VideoQualityPreference::Fixed(video) => Some((video.code(), None)),
            },
            audio: None,
            audio_only: true,
        }
    }

    pub fn return_to_video(self) -> Self {
        Self {
            audio_only: false,
            ..self
        }
    }

    pub fn audio_only(self) -> bool {
        self.audio_only
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Automatic,
    Video(u32),
    Audio(usize),
    AudioOnly(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovery {
    Decoder,
    Routes,
    Stall,
}

#[derive(Clone, Copy)]
pub(super) struct Plan {
    pub tracks: Selection,
    pub automatic: bool,
    pub audio_only: bool,
    changes: u8,
    switched_codec: bool,
    stalls: Stalls,
}

impl Plan {
    pub fn new(
        catalog: &StreamCatalog,
        mut initial: Selection,
        codecs: &[Codec],
        quality: VideoQualityPreference,
        restored: Option<Choices>,
    ) -> Self {
        let automatic = if let Some(saved) = restored {
            if let Some(track) = saved
                .audio
                .and_then(|q| catalog.audio.iter().position(|t| t.quality == q))
            {
                initial.audio = Some(track);
            }
            if let Some((quality, codec)) = saved.fixed {
                if let Some(nearest) = catalog
                    .video
                    .iter()
                    .min_by_key(|track| app_core::streams::quality_distance(track.quality, quality))
                    && let Some(video) = catalog.video_for_quality(nearest.quality, codec, codecs)
                {
                    initial.video = video;
                }
                false
            } else {
                if let Some(best) = catalog.highest_video(codecs) {
                    initial.video = best;
                }
                true
            }
        } else {
            quality == VideoQualityPreference::Automatic
        };
        let mut plan = Self::start(initial, automatic);
        plan.audio_only =
            restored.is_some_and(Choices::audio_only) && plan.independent_audio(catalog);
        plan
    }

    fn start(tracks: Selection, automatic: bool) -> Self {
        Self {
            tracks,
            automatic,
            audio_only: false,
            changes: 0,
            switched_codec: false,
            stalls: Stalls::default(),
        }
    }

    pub fn choices(self, catalog: &StreamCatalog) -> Choices {
        let video = &catalog.video[self.tracks.video];
        Choices {
            fixed: (!self.automatic).then_some((video.quality, video.codec)),
            audio: catalog.selected_audio(self.tracks).map(|t| t.quality),
            audio_only: self.audio_only,
        }
    }

    pub fn independent_audio(self, catalog: &StreamCatalog) -> bool {
        matches!(catalog.access, PlaybackAccess::Full)
            && catalog
                .selected_audio(self.tracks)
                .is_some_and(|track| track.urls.iter().any(|v| super::routes::acceptable(v)))
    }

    pub fn choose(self, catalog: &StreamCatalog, codecs: &[Codec], choice: Choice) -> Option<Self> {
        let video = match choice {
            Choice::Automatic => catalog.highest_video(codecs)?,
            Choice::Video(quality) => {
                let current = catalog.video.get(self.tracks.video)?;
                if current.quality == quality {
                    self.tracks.video
                } else {
                    catalog.video_for_quality(quality, current.codec, codecs)?
                }
            }
            Choice::AudioOnly(enabled) => {
                if enabled && !self.independent_audio(catalog) {
                    return None;
                }
                return Some(Self {
                    audio_only: enabled,
                    ..self
                });
            }
            Choice::Audio(audio) => {
                catalog.audio.get(audio)?;
                return Some(Self {
                    tracks: Selection {
                        audio: Some(audio),
                        ..self.tracks
                    },
                    ..self
                });
            }
        };
        Some(Self::start(
            Selection {
                video,
                ..self.tracks
            },
            choice == Choice::Automatic,
        ))
    }

    fn eligible(self, catalog: &StreamCatalog) -> bool {
        !self.audio_only
            && self.automatic
            && self.changes < 2
            && matches!(catalog.access, PlaybackAccess::Full)
    }

    pub fn grace(&mut self, catalog: &StreamCatalog, now: Instant) -> Option<Duration> {
        self.eligible(catalog).then(|| self.stalls.grace(now))
    }

    pub fn recover(
        self,
        catalog: &StreamCatalog,
        codecs: &[Codec],
        reason: Recovery,
    ) -> Option<Self> {
        if !self.eligible(catalog) {
            return None;
        }
        let current = catalog.video.get(self.tracks.video)?;
        let alternate = (reason == Recovery::Decoder && !self.switched_codec)
            .then(|| {
                codecs
                    .iter()
                    .copied()
                    .filter(|c| Some(*c) != current.codec)
                    .find_map(|codec| {
                        catalog
                            .video
                            .iter()
                            .position(|t| t.quality == current.quality && t.codec == Some(codec))
                    })
            })
            .flatten();
        let video = alternate.or_else(|| catalog.lower_video(self.tracks, codecs))?;
        Some(Self {
            tracks: Selection {
                video,
                ..self.tracks
            },
            changes: self.changes + 1,
            switched_codec: self.switched_codec || alternate.is_some(),
            stalls: Stalls::default(),
            ..self
        })
    }
}

#[cfg(test)]
mod tests {
    use app_core::streams::{AudioTrack, AudioTranslation, PlaybackRestriction, VideoSource};

    use super::*;

    const CODECS: &[Codec] = &[Codec::Avc, Codec::Hevc];
    const INITIAL: Selection = Selection {
        video: 0,
        audio: Some(1),
    };

    fn catalog() -> StreamCatalog {
        let mut catalog = StreamCatalog {
            volume: None,
            video: vec![],
            audio: [30216, 30280]
                .into_iter()
                .map(|quality| AudioTrack {
                    key: None,
                    quality,
                    label: String::new(),
                    bitrate_bps: None,
                    urls: vec![],
                })
                .collect(),
            translations: vec![],
            translation: AudioTranslation::Off,
            access: PlaybackAccess::Full,
            advertised_formats: vec![],
            account_uid: None,
            pgc_segments: vec![],
            resume_position: None,
            referer: String::new(),
        };
        for quality in [80, 64, 32, 16] {
            for &codec in CODECS {
                catalog.add_video(
                    quality,
                    String::new(),
                    Some(codec),
                    VideoSource {
                        manifest: Default::default(),
                        segments: vec![],
                        separate_audio: true,
                    },
                );
            }
        }
        catalog
    }

    #[test]
    fn decoder_tries_other_codec_once_then_only_lower_and_keeps_audio() {
        let cat = catalog();
        let a = Plan::start(INITIAL, true);
        let b = a.recover(&cat, CODECS, Recovery::Decoder).unwrap();
        assert_eq!(
            b.tracks,
            Selection {
                video: 1,
                ..INITIAL
            }
        );
        let c = b.recover(&cat, CODECS, Recovery::Decoder).unwrap();
        assert_eq!(
            c.tracks,
            Selection {
                video: 3,
                ..INITIAL
            }
        );
        assert!(c.recover(&cat, CODECS, Recovery::Routes).is_none());
    }

    #[test]
    fn quality_switch_keeps_the_current_codec_when_available() {
        let mut cat = catalog();
        let hevc = Plan::start(INITIAL, true)
            .recover(&cat, CODECS, Recovery::Decoder)
            .unwrap();
        let pinned = hevc.choose(&cat, CODECS, Choice::Video(80)).unwrap();
        assert_eq!(pinned.tracks, hevc.tracks);
        assert!(!pinned.automatic);
        let lower = pinned.choose(&cat, CODECS, Choice::Video(64)).unwrap();
        assert_eq!(
            lower.tracks,
            Selection {
                video: 3,
                ..INITIAL
            }
        );
        cat.video
            .retain(|t| t.quality != 32 || t.codec == Some(Codec::Avc));
        let fallback = lower.choose(&cat, CODECS, Choice::Video(32)).unwrap();
        let track = &cat.video[fallback.tracks.video];
        assert_eq!((track.quality, track.codec), (32, Some(Codec::Avc)));
    }

    #[test]
    fn explicit_pin_even_on_current_track_and_preview_exclude_recovery() {
        let mut cat = catalog();
        let initial = Plan::start(INITIAL, true);
        let mut pinned = initial.choose(&cat, CODECS, Choice::Video(80)).unwrap();
        assert!(pinned.grace(&cat, Instant::now()).is_none());
        assert!(pinned.recover(&cat, CODECS, Recovery::Routes).is_none());
        assert!(pinned.choose(&cat, CODECS, Choice::Video(20)).is_none());
        let automatic = pinned.choose(&cat, CODECS, Choice::Automatic).unwrap();
        assert_eq!(
            automatic
                .recover(&cat, CODECS, Recovery::Routes)
                .unwrap()
                .tracks
                .video,
            2
        );
        cat.access = PlaybackAccess::Preview {
            restriction: PlaybackRestriction::Purchase,
            limit: None,
        };
        assert!(automatic.recover(&cat, CODECS, Recovery::Decoder).is_none());
    }

    #[test]
    fn consecutive_stalls_change_grace_and_real_recovery_resets_it() {
        let cat = catalog();
        let mut auto = Plan::start(INITIAL, true);
        let now = Instant::now();
        assert_eq!(auto.grace(&cat, now), Some(Duration::from_secs(6)));
        assert_eq!(
            auto.grace(&cat, now + Duration::from_secs(20)),
            Some(Duration::from_secs(2))
        );
        assert_eq!(
            auto.grace(&cat, now + Duration::from_secs(55)),
            Some(Duration::from_secs(6))
        );
        let mut lower = auto.recover(&cat, CODECS, Recovery::Stall).unwrap();
        assert_eq!(lower.tracks.video, 2);
        assert_eq!(
            lower.grace(&cat, now + Duration::from_secs(56)),
            Some(Duration::from_secs(6))
        );
    }

    #[test]
    fn listening_uses_only_full_independent_tracks_and_leaves_the_video_choice_intact() {
        let mut cat = catalog();
        let initial = Plan::start(INITIAL, true);
        let listen = Choice::AudioOnly(true);
        assert!(initial.choose(&cat, CODECS, listen).is_none());
        cat.audio[1].urls = vec!["http://audio.example/disabled".into()];
        assert!(initial.choose(&cat, CODECS, listen).is_none());
        cat.audio[1].urls = vec!["https://audio.example/available".into()];
        let sound = initial.choose(&cat, CODECS, listen).unwrap();
        assert!(sound.audio_only);
        assert!(sound.recover(&cat, CODECS, Recovery::Decoder).is_none());
        let options = sound.choices(&cat);
        let restore = |catalog: &StreamCatalog| {
            Plan::new(
                catalog,
                INITIAL,
                CODECS,
                VideoQualityPreference::Automatic,
                Some(options),
            )
        };
        assert!(restore(&cat).audio_only);
        let video = sound
            .choose(&cat, CODECS, Choice::AudioOnly(false))
            .unwrap();
        assert!(!video.audio_only);
        assert_eq!(video.tracks, INITIAL);
        cat.access = PlaybackAccess::Preview {
            restriction: PlaybackRestriction::Purchase,
            limit: None,
        };
        assert!(!restore(&cat).audio_only);
        let explicit = options.return_to_video();
        assert!(!explicit.audio_only());
        assert_eq!(explicit.audio, options.audio);
        assert_eq!(explicit.fixed, options.fixed);
        assert!(initial.choose(&cat, CODECS, listen).is_none());
        cat.access = PlaybackAccess::Full;
        cat.audio.clear();
        assert!(!restore(&cat).audio_only);
    }

    #[test]
    fn changed_order_and_missing_quality_use_stable_track_identity() {
        let mut cat = catalog();
        let hevc = Selection {
            video: 1,
            ..INITIAL
        };
        let fixed = Plan::start(hevc, true)
            .choose(&cat, CODECS, Choice::Video(64))
            .unwrap()
            .choose(&cat, CODECS, Choice::Audio(0))
            .unwrap()
            .choices(&cat);
        cat.video.reverse();
        cat.audio.reverse();
        let restore = |catalog: &StreamCatalog| {
            Plan::new(
                catalog,
                INITIAL,
                CODECS,
                VideoQualityPreference::Automatic,
                Some(fixed),
            )
        };
        let same = restore(&cat);
        assert!(!same.automatic);
        assert_eq!(
            same.tracks,
            Selection {
                video: 4,
                audio: Some(1)
            }
        );
        cat.video.retain(|v| v.quality != 64);
        let other = restore(&cat);
        assert_eq!(cat.video[other.tracks.video].quality, 32);
        assert_eq!(cat.video[other.tracks.video].codec, Some(Codec::Hevc));
    }
}
