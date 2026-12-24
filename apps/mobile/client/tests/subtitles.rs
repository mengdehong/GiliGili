//! Read only the track metadata and a bounded sample of public content.
//! No caption text, addresses or credentials in diagnostics.
mod common;

use app_core::{
    NetworkPrefs,
    download::{Episode, OfflineDownloads},
};
use common::{guest, public};
use mobile_client::{
    captions::{Captions, Catalog},
    catalog::{self, Target},
    incoming::{self, Incoming},
};

#[test]
#[ignore = "uses public media and guest subtitle endpoints"]
fn guest_tracks_and_cues() -> Result<(), &'static str> {
    let (_dir, app) = guest()?;
    let mut loaded = 0;
    for (index, input) in ["BV1B7411m7LV", "https://b23.tv/u5cjmU9", "av170001"]
        .iter()
        .enumerate()
    {
        let target = match incoming::parse(input).ok_or("source")? {
            Incoming::Content(t) => t,
            Incoming::Short(s) => public(s.resolve(&app))?,
        };
        let Target::Online(link) = target else {
            continue;
        };
        let detail = public(catalog::detail(&app, link, false))?;
        let (part, _) = public(detail.start())?;
        let Ok(catalog) = Catalog::open(&app, &detail, part) else {
            eprintln!("sample={index} unavailable");
            continue;
        };
        let tracks = catalog.tracks();
        eprintln!(
            "sample={index} tracks={} automatic={}",
            tracks.len(),
            tracks.iter().filter(|t| t.automatic).count()
        );
        if !tracks.is_empty() && index == 1 {
            let api = adapter::connect(
                &NetworkPrefs::default(),
                storage::cache::Cache::open_or_memory(8 << 20),
                adapter::MediaBudget::Compact,
            )
            .map_err(|_| "offline metadata service")?;
            let video = &detail.video;
            let cid = video.part(Some(part)).map_err(|_| "unknown part")?.cid;
            let episode = Episode {
                bvid: video.bvid.clone(),
                cid,
                part,
                aid: video.aid(),
                episode_id: None,
                video_title: String::new(),
                title: String::new(),
                cover: None,
                duration_ms: 0,
                group: None,
            };
            let play = public(api.download_play_info(&episode, None))?;
            eprintln!("sample={index} stored_tracks={}", play.subtitles.len());
            assert!(!play.subtitles_incomplete);
            if !play.subtitles.iter().any(|v| {
                v.label == tracks[0].label
                    && v.automatic == tracks[0].automatic
                    && v.vtt.starts_with("WEBVTT")
            }) {
                return Err("download missed the online track");
            }
        }
        for number in 0..tracks.len().min(2) {
            let primary = public(catalog.fetch(&app, number))?;
            let cached = public(catalog.fetch(&app, number))?;
            assert!(std::sync::Arc::ptr_eq(&primary, &cached));
            let lines = primary.lines();
            assert!(!lines.is_empty());
            let mid = lines.len() / 2;
            let start = primary.start(mid, 0).ok_or("middle cue")?;
            let cue = primary.active(start, 0).ok_or("active")?;
            assert!(primary.search(&lines[cue].text).contains(&cue));
            let count = lines.len();
            let data = Captions {
                primary,
                secondary: None,
            };
            let early = data.window(0, 60_000, 0);
            assert!(!data.window(start, start + 60_000, 0).is_empty());
            eprintln!(
                "sample={index} slot={number} lines={count} first_minute={}",
                early.len()
            );
            loaded += 1;
        }
        if loaded > 1 {
            break;
        }
    }
    if loaded == 0 {
        return Err("no guest tracks fetched");
    }
    Ok(())
}
