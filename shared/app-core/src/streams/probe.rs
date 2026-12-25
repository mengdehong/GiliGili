use super::{AudioQualityPreference, CdnEndpoint, Codec, StreamOptions, VideoQualityPreference};
use crate::{
    Application, RequestError,
    links::{Bvid, VideoLink},
    pgc::PlaybackEpisode,
};
use std::num::NonZeroU64;

#[derive(Clone)]
pub struct CdnSample {
    pub bvid: Bvid,
    pub cid: NonZeroU64,
    pub episode: Option<PlaybackEpisode>,
    pub title: String,
    pub quality: u32,
    pub codec: Option<Codec>,
}

pub enum CdnTarget {
    Recent(CdnSample),
    Video(VideoLink),
}

impl CdnTarget {
    pub fn parse(input: &str, recent: Option<&CdnSample>) -> Option<Self> {
        if input.trim().is_empty() {
            return recent.cloned().map(Self::Recent);
        }
        VideoLink::parse(input.trim()).map(Self::Video)
    }

    pub fn endpoints(
        self,
        app: &Application,
        video: VideoQualityPreference,
        audio: AudioQualityPreference,
        codecs: &[Codec],
    ) -> Result<Vec<CdnEndpoint>, RequestError> {
        let account = app.playback_account()?;
        let (bvid, cid, episode, track) = match self {
            Self::Recent(sample) => {
                (sample.bvid, sample.cid, sample.episode, Some((sample.quality, sample.codec)))
            }
            Self::Video(link) => {
                let detail = app.catalog().detail_for_playback(
                    &link.id,
                    account.cookie.as_ref(),
                    account.authenticated,
                )?;
                let cid = detail.part(link.part).map_err(RequestError::Unavailable)?.cid;
                (detail.bvid, cid, None, None)
            }
        };
        let mut catalog = app.streams().stream_catalog(
            &bvid,
            cid,
            episode,
            StreamOptions {
                guest_1080: true,
                authenticated: account.authenticated,
                cookie: account.cookie.as_ref(),
                translation: None,
            },
        )?;
        if !codecs.is_empty() {
            catalog
                .video
                .retain(|track| track.codec.is_none_or(|c| codecs.contains(&c)));
        }
        let mut selection = catalog.default_selection(video, audio, codecs);
        if let Some((quality, codec)) = track
            && let Some(video) = catalog.video_for_quality(quality, codec, codecs)
        {
            selection.video = video;
        }
        Ok(catalog.cdn_probes(selection))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_input_never_silently_falls_back_to_the_last_video() {
        let sample = CdnSample {
            bvid: Bvid::parse("BV1vYsL6AEu2").unwrap(),
            cid: NonZeroU64::MIN,
            episode: None,
            title: "recent".into(),
            quality: 80,
            codec: Some(Codec::Avc),
        };
        assert!(CdnTarget::parse("", None).is_none());
        assert!(matches!(CdnTarget::parse("  ", Some(&sample)), Some(CdnTarget::Recent(_))));
        assert!(CdnTarget::parse("https://example.org/ignored", Some(&sample)).is_none());
        assert!(matches!(CdnTarget::parse(" BV1vYsL6AEu2 ", None), Some(CdnTarget::Video(_))));
        let Some(CdnTarget::Video(link)) =
            CdnTarget::parse("https://www.bilibili.com/video/BV1vYsL6AEu2?p=3", None)
        else {
            panic!("valid video")
        };
        assert_eq!(link.part.map(|p| p.get()), Some(3));
    }
}
