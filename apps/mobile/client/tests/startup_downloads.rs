use std::{
    fs,
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use app_core::{
    accounts::Identity,
    download::Episode,
    links::Bvid,
    offline::{Entry, OfflineFiles, Options, State},
};
use futures_executor::block_on;
use mobile_client::{Client, NetworkKind, NetworkState};
use storage::offline::LocalFiles;

#[test]
fn deferred_downloads_applies_pending_policies_and_recovers_entries() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let files = dir.path().join("files");
    let cache = dir.path().join("cache");
    fs::create_dir_all(&files).map_err(|e| e.to_string())?;
    fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    mobile_client::set_roots(files.clone(), cache.clone()).map_err(|e| e.to_string())?;

    let local = LocalFiles;
    let offline_root = local.default_path()?;
    let offline_root = local
        .prepare_directory(&offline_root)
        .map_err(|e| e.to_string())?;
    let mut queue = local.open_queue()?;
    let bvid = Bvid::parse("BV1B7411m7LV").ok_or_else(|| "bvid".to_owned())?;
    let episodes = (1..=4u64)
        .map(|cid| Episode {
            bvid: bvid.clone(),
            aid: None,
            cid: NonZeroU64::new(cid).unwrap_or(NonZeroU64::MIN),
            part: NonZeroU32::MIN,
            episode_id: None,
            video_title: format!("Video {cid}"),
            title: format!("Part {cid}"),
            cover: None,
            duration_ms: 10_000,
            group: None,
        })
        .collect();
    queue.enqueue(
        episodes,
        Options::Video {
            video: 80,
            audio: Some(30280),
            play_info: true,
        },
        Identity::Guest,
        &offline_root,
    )?;
    let entries: Vec<Entry> = queue.entries().to_vec();
    for (idx, mut entry) in entries.into_iter().enumerate() {
        fs::create_dir_all(entry.directory()).map_err(|e| e.to_string())?;
        entry.state = if idx < 2 {
            State::Complete
        } else {
            State::Downloading
        };
        queue.replace(entry)?;
    }
    drop(queue);

    block_on(async {
        let client = Client::open(files, cache, true)
            .await
            .map_err(|e| e.to_string())?;
        client.set_background_downloads(true);
        let stream = client.background_download_stream();
        client.set_network(NetworkState::new(NetworkKind::Wifi, false));
        client.set_visible(true);

        client.start_downloads();
        let downloads = client
            .downloads()
            .ok_or_else(|| "downloads unavailable".to_owned())?;
        let snapshot = downloads.snapshot("").map_err(|e| e.to_string())?;
        assert_eq!(snapshot.rows.len(), 4);
        assert_eq!(
            snapshot
                .rows
                .iter()
                .filter(|r| r.state == State::Complete)
                .count(),
            2
        );
        assert_eq!(
            snapshot
                .rows
                .iter()
                .filter(|r| r.state == State::Paused)
                .count(),
            2
        );
        downloads.set_paused(false).map_err(|e| e.to_string())?;
        let progress = stream.next().await;
        assert!(progress.is_some());

        client.suspend_background_downloads();
        client.set_visible(false);
        std::thread::sleep(Duration::from_millis(20));
        Ok(())
    })
}
