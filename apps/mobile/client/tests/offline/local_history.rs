//! Exercise the real serial writer, private stores, and process-scoped
//! recreation. No network reads, content, identifiers or credentials.
use app_core::{
    Application, RequestError,
    snapshots::{SnapshotPolicy, SnapshotScope, SnapshotWrite},
};
use futures_executor::block_on;
use mobile_client::{
    Client, catalog, history,
    preferences::{HistoryMode, Preferences},
};
use std::time::Duration;

const KEY: &str = "test-history-mode";
const TTL: Duration = Duration::from_secs(60);

fn snapshots(app: &Application) -> Result<(u64, u64, Option<Vec<u8>>), RequestError> {
    let store = app.snapshots();
    let policy = SnapshotPolicy {
        fresh_for: TTL,
        max_stale: TTL,
    };
    Ok((
        app.catalog().cache_generation(),
        store.revision(),
        store
            .read(SnapshotScope::Public, KEY, 1, policy)
            .into_value(),
    ))
}

#[test]
fn pause_spans_recreation_rejects_stale_writers_and_preserves_earlier_data()
-> Result<(), &'static str> {
    block_on(async {
        let dir = crate::common::isolated_guard().map_err(|_| "private roots")?;
        let open = || Client::open(dir.path().join("files"), dir.path().join("cache"), false);
        let client = open().await.map_err(|_| "open")?;
        let normal = client.preferences();
        let recording = history::recording(true).ok_or("initial recording")?;
        let (generation, revision, saved) = client
            .write(|app| {
                catalog::record_search(app, "before")?;
                assert_eq!(
                    app.snapshots()
                        .write(SnapshotScope::Public, KEY, 1, b"before", TTL),
                    SnapshotWrite::Updated
                );
                snapshots(app)
            })
            .await
            .map_err(|_| "initial")?;
        assert_eq!(saved.as_deref(), Some(b"before".as_slice()));

        let pause = Preferences {
            history_mode: HistoryMode::Paused,
            ..normal.clone()
        };
        client
            .update_preferences(normal.clone(), pause.clone())
            .await
            .map_err(|_| "pause")?;
        let other = open().await.map_err(|_| "recreate")?;
        assert_eq!(other.preferences().history_mode, HistoryMode::Paused);
        assert!(Preferences::load().map_err(|_| "restart")?.remember());
        assert!(recording.check().is_err() && history::recording(true).is_none());
        assert!(
            other
                .update_preferences(normal.clone(), normal.clone())
                .await
                .is_err()
        );
        let (paused, while_paused, hidden) = other
            .write(|app| {
                catalog::record_search(app, "during")?;
                assert_eq!(
                    app.snapshots()
                        .write(SnapshotScope::Public, KEY, 1, b"during", TTL),
                    SnapshotWrite::Skipped
                );
                snapshots(app)
            })
            .await
            .map_err(|_| "paused")?;
        assert_ne!(paused, generation);
        assert_ne!(while_paused, revision);
        assert!(hidden.is_none());

        let disabled = Preferences {
            history_mode: HistoryMode::Disabled,
            ..pause.clone()
        };
        client
            .update_preferences(pause, disabled.clone())
            .await
            .map_err(|_| "disable")?;
        assert!(!Preferences::load().map_err(|_| "permanent")?.remember());
        other
            .update_preferences(disabled, normal)
            .await
            .map_err(|_| "resume")?;
        assert!(recording.check().is_err() && history::recording(true).is_some());
        let (last, resumed, restored) = client
            .write(move |app| {
                assert_eq!(catalog::search_history(app)?, ["before"]);
                assert_eq!(
                    app.snapshots().write_at(
                        while_paused,
                        SnapshotScope::Public,
                        KEY,
                        1,
                        b"later",
                        TTL
                    ),
                    SnapshotWrite::Skipped
                );
                snapshots(app)
            })
            .await
            .map_err(|_| "restored")?;
        assert_ne!(last, paused);
        assert_ne!(resumed, while_paused);
        assert_eq!(restored, saved);
        Ok(())
    })
}
