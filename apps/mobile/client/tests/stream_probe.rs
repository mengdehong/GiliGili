//! Inspect public stream metadata without retaining video, URL or account data.
mod common;

use app_core::streams::{Codec, VideoQualityPreference};
use common::{guest, public};
use mobile_client::{catalog, playback::Playback};

#[test]
#[ignore = "guest metadata for a public BV id supplied in GILIGILI_PROBE_VIDEO"]
fn stream_shape() -> Result<(), &'static str> {
    let id = std::env::var("GILIGILI_PROBE_VIDEO").map_err(|_| "set GILIGILI_PROBE_VIDEO")?;
    app_core::links::Bvid::parse(&id).ok_or("public BV id")?;
    let (_private, app) = guest()?;
    let link = catalog::direct(&id).ok_or("link")?;
    let detail = public(catalog::detail(&app, link, false))?;
    let (part, start) = public(detail.start())?;
    let mut media = public(Playback::open(
        &app,
        &detail,
        part,
        &[Codec::Avc],
        VideoQualityPreference::Automatic,
        None,
    ))?;
    let source = public(media.source(start))?;
    if source.access.is_limited() {
        assert!(!media.can_listen());
        assert!(media.download_quality().is_none());
    }
    eprintln!(
        "parts={} selected={} expected_s={:?} total_s={} interactive={} access={:?} qualities={} audio_tracks={} routes={}/{} standalone={}",
        detail.video.parts.len(),
        part,
        media.clip().expected(&detail).map(|d| d.as_secs()),
        detail
            .video
            .parts
            .iter()
            .filter_map(|p| p.duration)
            .map(|d| d.as_secs())
            .sum::<u64>(),
        detail.video.interactive,
        source.access,
        media.quality_count(),
        media.audio_tracks().len(),
        source.video.len(),
        source.audio.len(),
        media.can_listen()
    );
    Ok(())
}
