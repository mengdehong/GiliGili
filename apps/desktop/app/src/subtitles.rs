use app_core::{
    NetworkPrefs,
    accounts::{AccountScope, AccountSelection, Purpose},
    links::Bvid,
    subtitles::{SubtitleFormat, Subtitles},
    watch_sync::WatchRemote,
};
use storage::{accounts::AccountStore, cache::Cache};

#[test]
#[ignore = "requires Bilibili and GILIGILI_TEST_ACCOUNTS pointing to a signed-in accounts.sqlite3"]
fn signed_in_subtitles_match_the_guest_transcript() -> Result<(), Box<dyn std::error::Error>> {
    let accounts = AccountStore::open_read_only(std::env::var("GILIGILI_TEST_ACCOUNTS")?)?;
    let playback = AccountSelection::read(&accounts, Purpose::Playback, AccountScope::SavedOnly)?;
    let session = playback.session.ok_or("missing playback account")?;
    let cookie = session.cookie_header(playback.buvid.as_ref());
    let prefs = NetworkPrefs::default();
    let api = adapter::connect(
        &prefs,
        Cache::open_or_memory(prefs.cache_max_bytes),
        adapter::MediaBudget::Standard,
        env!("CARGO_PKG_VERSION"),
    );
    let bvid = Bvid::parse("BV1tUFkzSEn7").ok_or("invalid video ID")?;
    let cid = "35868248506".parse()?;
    api.read_watch_point(session.account().mid, &bvid, cid, &cookie)?;
    let transcript = |cookie| -> Result<String, Box<dyn std::error::Error>> {
        let tracks = api.subtitle_tracks(&bvid, None, cid, cookie)?;
        let chinese = tracks
            .iter()
            .find(|track| track.label.starts_with("中文"))
            .ok_or("missing Chinese subtitles")?;
        Ok(api.subtitle_text(&bvid, chinese, SubtitleFormat::WebVtt)?)
    };
    let guest = transcript(None)?;
    assert!(guest.contains("5090"));
    for _ in 0..3 {
        assert!(transcript(Some(&cookie))? == guest);
    }
    Ok(())
}
