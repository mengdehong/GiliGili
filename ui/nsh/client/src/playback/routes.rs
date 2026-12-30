use app_core::streams::{VideoManifest, VideoTrack};
use media_core::playback::{CdnEndpoint, PlaybackInfo};
use url::Url;

use super::Source;

#[derive(Default)]
pub(super) struct Routes {
    video: Vec<(CdnEndpoint, VideoManifest)>,
    audio: Vec<CdnEndpoint>,
}

impl Routes {
    // Both platform players use the same video-major candidate order. Keep
    // only origins in the short-lived history. Never retain query parameters,
    // signed paths or user info there.
    pub fn from_source(source: &Source, track: &VideoTrack) -> Self {
        Self {
            video: source
                .video
                .iter()
                .filter_map(|s| Some((endpoint(s)?, track.manifest_for(s))))
                .collect(),
            audio: source.audio.iter().filter_map(|s| endpoint(s)).collect(),
        }
    }

    pub fn manifest(&self, candidate: usize) -> VideoManifest {
        self.video
            .get(candidate / self.audio.len().max(1))
            .map(|(_, m)| *m)
            .unwrap_or_default()
    }

    pub fn confirmed(&self, candidate: usize) -> Option<PlaybackInfo> {
        if self.video.is_empty() {
            return Some(PlaybackInfo {
                audio_cdn: Some(self.audio.get(candidate)?.clone()),
                ..PlaybackInfo::default()
            });
        }
        let stride = self.audio.len().max(1);
        let (video, _) = self.video.get(candidate / stride)?;
        Some(PlaybackInfo {
            video_cdn: Some(video.clone()),
            audio_cdn: self.audio.get(candidate % stride).cloned(),
            ..PlaybackInfo::default()
        })
    }
}

fn endpoint(value: &str) -> Option<CdnEndpoint> {
    if crate::catalog::safe_relative_media_url(value).is_some() {
        return Some(CdnEndpoint {
            host: "same-origin".to_owned(),
            url: "/".to_owned(),
        });
    }
    let url = Url::parse(value).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    Some(CdnEndpoint {
        host: url.host_str()?.to_string(),
        url: url.origin().ascii_serialization(),
    })
}

pub(super) fn acceptable(value: &str) -> bool {
    value.len() <= 16384 && endpoint(value).is_some()
}

pub(super) fn candidates<'a>(values: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut result = Vec::with_capacity(4);
    for value in values {
        if !result.iter().any(|old| old == value) && acceptable(value) {
            result.push(value.to_owned());
            if result.len() == 4 {
                break;
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_matrix_and_short_lived_origin_exclude_path_or_token() {
        let example =
            |id| endpoint(&format!("https://cdn{id}.example:8443/path?ephemeral=1")).unwrap();
        let second = VideoManifest {
            frame_rate: Some(30.),
            ..Default::default()
        };
        let routes = Routes {
            video: vec![(example(0), VideoManifest::default()), (example(1), second)],
            audio: vec![example(2), example(3), example(4)],
        };
        assert_eq!(routes.manifest(2), VideoManifest::default());
        assert_eq!(routes.manifest(3), second);
        assert_eq!(routes.manifest(5), second);
        assert_eq!(routes.manifest(6), VideoManifest::default());
        let chosen = routes.confirmed(5).unwrap();
        assert_eq!(chosen.video_cdn.unwrap().url, "https://cdn1.example:8443");
        assert_eq!(chosen.audio_cdn.unwrap().url, "https://cdn4.example:8443");
        assert!(routes.confirmed(6).is_none());
        let sound = Routes {
            video: vec![],
            audio: routes.audio.clone(),
        };
        let heard = sound.confirmed(2).unwrap();
        assert!(heard.video_cdn.is_none());
        assert_eq!(heard.audio_cdn.unwrap().url, "https://cdn4.example:8443");
        assert!(sound.confirmed(3).is_none());
        let merged = Routes {
            video: routes.video,
            audio: vec![],
        };
        assert!(merged.confirmed(1).unwrap().audio_cdn.is_none());
        assert!(merged.confirmed(2).is_none());
    }

    #[test]
    fn sources_are_unique_bounded_and_follow_host_acceptance() {
        let list = [
            "http://cdn.invalid/a",
            "file:///test",
            "https://me@cdn.invalid/",
            "edl://list",
            "https://cdn.invalid/a",
            "https://cdn.invalid/a",
            "https://cdn.invalid/b",
            "https://cdn.invalid/c",
            "https://cdn.invalid/d",
            "https://cdn.invalid/e",
        ];
        let valid = candidates(list.into_iter());
        assert_eq!(valid.len(), 4);
        assert_eq!(valid[0], list[4]);
        assert_eq!(valid[3], list[8]);
    }
}
