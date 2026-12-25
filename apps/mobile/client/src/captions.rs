//! Session-scoped subtitle catalog. Track addresses never leave this module.
//! Network access, validation, search, and cue composition run off the UI thread.
mod transcript;
pub(crate) use transcript::MAX_WINDOW;
pub use transcript::{Line, Subtitle, Transcript};

use app_core::{
    Application, RequestError,
    links::Bvid,
    offline::Metadata,
    subtitles::{MAX_CUES, MAX_TRACKS, OnlineTrack},
};
use media_core::playback::SubtitlePolicy;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use crate::catalog::{Clip, Detail};

const MAX_CACHED: usize = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub label: String,
    pub automatic: bool,
}

impl Track {
    fn new(label: &str, automatic: bool) -> Self {
        let (label, automatic) = app_core::subtitles::track_label(label, automatic);
        let label: String = label.chars().filter(|c| !c.is_control()).take(96).collect();
        Self { label, automatic }
    }

    pub fn title(&self) -> String {
        if self.automatic
            && app_core::subtitles::translated_language(&self.label).is_none()
            && !self.label.to_ascii_uppercase().contains("AI")
        {
            format!("{}  ·  AI", self.label)
        } else {
            self.label.clone()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    Default,
    Off,
    Named(Track),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub primary: Choice,
    pub secondary: Option<Track>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selected {
    pub primary: usize,
    pub secondary: Option<usize>,
}

impl Selection {
    pub fn resolve(
        &self,
        tracks: &[Track],
        policy: SubtitlePolicy,
        muted: bool,
    ) -> Option<Selected> {
        let by_name = |name: &Track| tracks.iter().position(|t| t == name);
        let primary = match &self.primary {
            Choice::Off => return None,
            Choice::Default => policy.select(tracks.iter().map(|t| t.automatic), muted)?,
            Choice::Named(name) => by_name(name)?,
        };
        let secondary = self
            .secondary
            .as_ref()
            .and_then(by_name)
            .filter(|&i| i != primary);
        Some(Selected { primary, secondary })
    }
}

pub struct Catalog {
    tracks: Vec<Track>,
    source: Source,
    cache: Mutex<VecDeque<(usize, Arc<Transcript>)>>,
}

enum Source {
    Online {
        bvid: Bvid,
        tracks: Vec<OnlineTrack>,
    },
    Offline(Arc<Metadata>),
}

fn unavailable() -> RequestError {
    RequestError::Unavailable("字幕轨道已失效，请重新选择。".into())
}

fn invalid() -> RequestError {
    RequestError::InvalidResponse("字幕为空、格式损坏或超出资源限制。".into())
}

impl Catalog {
    pub fn open(
        app: &Application,
        detail: &Detail,
        clip: impl Into<Clip>,
    ) -> Result<Self, RequestError> {
        let (tracks, source) = if let Some(local) = detail.local() {
            let tracks = local
                .metadata
                .subtitles
                .iter()
                .take(MAX_TRACKS)
                .map(|t| Track::new(&t.label, t.automatic))
                .collect();
            (tracks, Source::Offline(local.metadata.clone()))
        } else {
            let video = &detail.video;
            let cid = clip.into().cid(detail)?;
            let account = app.playback_account()?;
            let mut online = app.subtitles().subtitle_tracks(
                &video.bvid,
                video.aid(),
                cid,
                account.cookie.as_ref(),
            )?;
            online.truncate(MAX_TRACKS);
            let tracks = online
                .iter()
                .map(|t| Track::new(&t.label, t.automatic))
                .collect();
            (
                tracks,
                Source::Online {
                    bvid: video.bvid.clone(),
                    tracks: online,
                },
            )
        };
        Ok(Self {
            tracks,
            source,
            cache: Mutex::new(VecDeque::new()),
        })
    }

    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    pub fn fetch(&self, app: &Application, index: usize) -> Result<Arc<Transcript>, RequestError> {
        if index >= self.tracks.len() {
            return Err(unavailable());
        }
        if let Some(doc) = self.cached(index) {
            return Ok(doc);
        }
        // Do not retain a lock over network I/O or BCC decoding.
        let doc = match &self.source {
            Source::Offline(metadata) => {
                let local = metadata.subtitles.get(index).ok_or_else(unavailable)?;
                Transcript::from_cache(&local.vtt)?
            }
            Source::Online { bvid, tracks } => {
                let track = tracks.get(index).ok_or_else(unavailable)?;
                let cues = app.subtitles().subtitle_cues(bvid, track, MAX_CUES)?;
                Transcript::new(cues.into_iter().map(|cue| cue.into_parts()))?
            }
        };
        let doc = Arc::new(doc);
        let mut cache = self.cache.lock().map_err(|_| unavailable())?;
        cache.retain(|(i, _)| *i != index);
        cache.push_front((index, doc.clone()));
        cache.truncate(MAX_CACHED);
        Ok(doc)
    }

    fn cached(&self, index: usize) -> Option<Arc<Transcript>> {
        let mut cache = self.cache.lock().ok()?;
        let slot = cache.iter().position(|(i, _)| *i == index)?;
        let item = cache.remove(slot)?;
        let doc = item.1.clone();
        cache.push_front(item);
        Some(doc)
    }
}

#[derive(Clone)]
pub struct Captions {
    pub primary: Arc<Transcript>,
    pub secondary: Option<Arc<Transcript>>,
}

impl Captions {
    pub fn window(&self, start: u64, end: u64, offset_ms: i32) -> Vec<Subtitle> {
        self.primary
            .window(self.secondary.as_deref(), start, end, offset_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dense_track_cannot_spend_the_entire_platform_budget_before_the_seek_target() {
        use crate::overlay::{Display, Window};
        let primary = Arc::new(
            Transcript::new((0..1600u64).map(|i| (i * 10, i * 10 + 10, "字".repeat(1000))))
                .unwrap(),
        );
        let doc = Captions {
            primary,
            secondary: None,
        };
        let at = 10_000;
        let frame = Window::at(at)
            .frame(
                7,
                at,
                Some(&doc),
                Display {
                    settings: crate::comments::Comments::default(),
                    cloud: None,
                    fullscreen: false,
                    offset_ms: 0,
                    caption_scale: 120,
                    caption_style: crate::preferences::subtitles::CaptionStyle {
                        weight: 500,
                        opacity: 0,
                        outline: 2,
                        side_margin: 12,
                        bottom_margin: 4,
                    },
                },
            )
            .unwrap();
        assert_eq!(frame.captions, MAX_WINDOW);
        assert!((at + 1..14_000).contains(&frame.refresh_ms));
        assert!(frame.json.len() <= 1 << 20);
        let payload: serde_json::Value = serde_json::from_str(&frame.json).unwrap();
        assert_eq!(payload["captionScale"], 120);
        assert_eq!(
            payload["captionStyle"],
            serde_json::json!({
                "weight": 500, "opacity": 0, "outline": 2, "sideMargin": 12, "bottomMargin": 4,
            })
        );
        assert_eq!(payload["subtitles"][0]["startMs"], at);
        assert!(
            payload["subtitles"][0]["text"]
                .as_str()
                .unwrap()
                .chars()
                .count()
                < 1000
        );
        assert_eq!(doc.primary.lines()[1000].text.chars().count(), 1000);
    }

    #[test]
    fn explicit_off_and_manual_choices_override_policy_even_after_a_track_reorder() {
        let ai = Track::new("英语", true);
        let manual = Track::new("中文", false);
        let tracks = [ai.clone(), manual.clone()];
        let current = Selection::default();
        let policy = SubtitlePolicy::WhenMuted;
        assert_eq!(current.resolve(&tracks, policy, false).unwrap().primary, 1);
        assert_eq!(current.resolve(&tracks[..1], policy, false), None);
        assert_eq!(
            current.resolve(&tracks[..1], policy, true).unwrap().primary,
            0
        );
        let chosen = Selection {
            primary: Choice::Named(ai.clone()),
            secondary: Some(manual.clone()),
        };
        let reordered = [manual, ai];
        assert_eq!(
            chosen.resolve(&reordered, SubtitlePolicy::Off, false),
            Some(Selected {
                primary: 1,
                secondary: Some(0)
            })
        );
        assert_eq!(chosen.resolve(&reordered[..1], policy, true), None);
        let off = Selection {
            primary: Choice::Off,
            secondary: None,
        };
        assert_eq!(off.resolve(&tracks, policy, true), None);
    }
}
