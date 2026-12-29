use std::{
    fs, io,
    num::{NonZeroU32, NonZeroU64},
    sync::atomic::Ordering,
};

use app_core::{
    accounts::Identity,
    download::Episode,
    links::Bvid,
    offline::{Entry, MediaAvailability, OfflineFiles, Options, QueueStore, Scheduler, State},
};
use serde_json::json;
use storage::offline::{LocalFiles, Queue};
use tempfile::tempdir;

fn episode(cid: u64) -> Result<Episode, String> {
    Ok(Episode {
        bvid: Bvid::parse("BV1xx411c7mD").ok_or("invalid test BVID")?,
        aid: None,
        cid: cid.try_into().map_err(|_| "invalid test CID")?,
        part: NonZeroU32::MIN,
        episode_id: None,
        video_title: "video".to_owned(),
        title: String::new(),
        cover: None,
        duration_ms: 1_000,
        group: None,
    })
}

#[test]
fn reloaded_download_keeps_its_account() -> Result<(), String> {
    let directory = tempdir().unwrap();
    let root = directory.path();
    let mut queue = Queue::open(root).unwrap();
    let account = Identity::Saved(NonZeroU64::new(42).unwrap());
    queue
        .enqueue(vec![episode(1)?], Options::Audio { audio_quality: 80 }, account, root)
        .unwrap();
    drop(queue);

    let mut queue = Queue::open(root).unwrap();
    let mut scheduler = Scheduler::default();
    let (scheduled, _) = scheduler.start(&mut queue).unwrap().unwrap();
    let mut stored = serde_json::to_value(&scheduled).unwrap();
    assert_eq!(stored["account"], json!({"saved": 42}));
    stored.as_object_mut().unwrap().remove("account");
    let legacy: Entry = serde_json::from_value(stored).unwrap();
    queue.replace(legacy).unwrap();
    drop(queue);
    let queue = Queue::open(root).unwrap();
    assert!(serde_json::to_value(&queue.entries()[0]).unwrap()["account"].is_null());
    Ok(())
}

#[test]
fn missing_cached_media_can_be_restored_without_losing_position() -> Result<(), String> {
    let directory = tempdir().unwrap();
    let root = directory.path();
    let mut queue = Queue::open(root).unwrap();
    let options = Options::Video { video: 16, audio: None, play_info: false };
    queue
        .enqueue(vec![episode(1)?], options, Identity::Guest, root)
        .unwrap();
    let mut entry = queue.entries()[0].clone();
    entry.state = State::Complete;
    entry.position_ms = 750;
    queue.replace(entry.clone()).unwrap();
    let folder = entry.directory();
    fs::create_dir_all(&folder).unwrap();
    let manifest = folder.join("media.json");
    let contents = r#"{"video":[{"identity":"video","size":3,"etag":null,"duration_ms":1000}],"audio":null,"duration_ms":1000}"#;
    fs::write(&manifest, contents).unwrap();
    let track = folder.join("video-0.mp4");
    let moved = folder.join("video-0.moved");
    fs::write(&track, b"mp4").unwrap();
    assert_eq!(
        LocalFiles.media_availability(&entry),
        MediaAvailability::Available { bytes: 3 }
    );

    fs::rename(&track, &moved).unwrap();
    assert_eq!(LocalFiles.media_availability(&entry), MediaAvailability::Incomplete);
    assert!(matches!(
        LocalFiles.media(&entry),
        Err(error) if error.kind() == io::ErrorKind::NotFound
    ));
    drop(queue);

    let mut queue = Queue::open(root).unwrap();
    let saved = queue.get(&entry.key()).unwrap();
    assert_eq!(saved.state, State::Complete);
    assert_eq!(saved.directory(), folder);
    assert_eq!(saved.position_ms, 750);
    fs::rename(&moved, &track).unwrap();
    assert_eq!(
        LocalFiles.media_availability(saved),
        MediaAvailability::Available { bytes: 3 }
    );
    assert!(LocalFiles.media(saved).is_ok());

    fs::write(&track, b"mp").unwrap();
    assert_eq!(LocalFiles.media_availability(saved), MediaAvailability::Incomplete);
    fs::write(&track, b"mp4").unwrap();
    fs::write(&manifest, b"{").unwrap();
    assert!(matches!(
        LocalFiles.media_availability(saved),
        MediaAvailability::ReadError(_)
    ));
    fs::remove_file(&manifest).unwrap();
    assert_eq!(LocalFiles.media_availability(saved), MediaAvailability::Incomplete);
    fs::write(&manifest, contents).unwrap();
    assert_eq!(
        LocalFiles.media_availability(saved),
        MediaAvailability::Available { bytes: 3 }
    );

    fs::rename(&track, &moved).unwrap();
    let key = entry.key();
    let mut scheduler = Scheduler::default();
    assert!(scheduler.retry_cached(&mut queue, &key).unwrap());
    let (scheduled, _) = scheduler.start(&mut queue).unwrap().unwrap();
    assert_eq!(scheduled.key(), key);
    assert_eq!(scheduled.directory(), folder);
    assert_eq!(scheduled.position_ms, 750);
    Ok(())
}

#[test]
fn paused_work_and_active_removal_survive_reopen() -> Result<(), String> {
    let directory = tempdir().map_err(|error| error.to_string())?;
    let root = directory.path();
    let episodes = [episode(1)?, episode(2)?];
    let options = Options::Audio { audio_quality: 80 };
    let mut queue: Box<dyn QueueStore> = Box::new(Queue::open(root)?);
    assert_eq!(queue.enqueue(episodes.to_vec(), options, Identity::Guest, root)?, 2);
    assert_eq!(queue.enqueue(episodes.to_vec(), options, Identity::Guest, root)?, 0);
    let first = queue.entries()[0].key();
    let second = queue.entries()[1].key();
    let mut scheduler = Scheduler::default();
    let (entry, stop) = scheduler.start(queue.as_mut())?.unwrap();
    assert_eq!(entry.key(), first);
    assert!(scheduler.activate(queue.as_mut(), &first)?);
    assert!(stop.load(Ordering::Relaxed));
    scheduler.finish(queue.as_mut(), &first, Err("cancelled".into()))?;
    assert_eq!(queue.get(&first).unwrap().state, State::Paused);

    let (entry, stop) = scheduler.start(queue.as_mut())?.unwrap();
    assert_eq!(entry.key(), second);
    let folder = entry.directory();
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    scheduler.remove(queue.as_mut(), &second)?;
    assert!(stop.load(Ordering::Relaxed));
    assert_eq!(queue.get(&second).unwrap().state, State::Removing);
    assert!(folder.is_dir());
    drop(scheduler);
    drop(queue);

    let mut queue: Box<dyn QueueStore> = Box::new(Queue::open(root)?);
    assert_eq!(queue.get(&first).unwrap().state, State::Paused);
    assert!(queue.get(&second).is_none());
    assert!(!folder.exists());
    let mut scheduler = Scheduler::default();
    assert!(scheduler.start(queue.as_mut())?.is_none());
    assert!(scheduler.activate(queue.as_mut(), &first)?);
    let (entry, _) = scheduler.start(queue.as_mut())?.unwrap();
    assert_eq!(entry.key(), first);
    drop(scheduler);
    drop(queue);

    let queue: Box<dyn QueueStore> = Box::new(Queue::open(root)?);
    assert_eq!(queue.get(&first).unwrap().state, State::Queued);
    Ok(())
}

#[cfg(test)]
mod property_tests {
    use std::collections::HashSet;
    use std::fs;
    use std::num::NonZeroU64;

    use app_core::{
        accounts::Identity,
        offline::{Key, Kind, Options, QueueStore, Scheduler, State},
    };
    use proptest::prelude::*;
    use storage::offline::Queue;
    use tempfile::tempdir;

    use super::episode;

    #[derive(Clone, Debug)]
    enum OfflineOp {
        Enqueue {
            cid: u64,
            kind: Kind,
            account: u8,
            create_dir: bool,
        },
        Start,
        Activate {
            cid: u64,
            kind: Kind,
        },
        Finish {
            cid: u64,
            kind: Kind,
            duration_ms: Option<u64>,
        },
        RetryCached {
            cid: u64,
            kind: Kind,
        },
        SavePosition {
            cid: u64,
            kind: Kind,
            pos_ms: u64,
        },
        ClearPositions,
        SetPaused(bool),
        HoldActive,
        Remove {
            cid: u64,
            kind: Kind,
        },
        Reopen,
    }

    fn kind_strategy() -> impl Strategy<Value = Kind> {
        prop_oneof![Just(Kind::Video), Just(Kind::Audio)]
    }

    fn offline_op_strategy() -> impl Strategy<Value = OfflineOp> {
        prop_oneof![
            5 => (1u64..=6, kind_strategy(), 0u8..=2, any::<bool>()).prop_map(
                |(cid, kind, account, create_dir)| OfflineOp::Enqueue {
                    cid,
                    kind,
                    account,
                    create_dir,
                },
            ),
            4 => Just(OfflineOp::Start),
            3 => (1u64..=6, kind_strategy()).prop_map(|(cid, kind)| OfflineOp::Activate { cid, kind }),
            4 => (1u64..=6, kind_strategy(), prop::option::of(100u64..=50_000)).prop_map(
                |(cid, kind, duration_ms)| OfflineOp::Finish {
                    cid,
                    kind,
                    duration_ms,
                },
            ),
            2 => (1u64..=6, kind_strategy())
                .prop_map(|(cid, kind)| OfflineOp::RetryCached { cid, kind }),
            3 => (1u64..=6, kind_strategy(), 0u64..=10_000).prop_map(|(cid, kind, pos_ms)| {
                OfflineOp::SavePosition { cid, kind, pos_ms }
            }),
            1 => Just(OfflineOp::ClearPositions),
            2 => any::<bool>().prop_map(OfflineOp::SetPaused),
            2 => Just(OfflineOp::HoldActive),
            3 => (1u64..=6, kind_strategy()).prop_map(|(cid, kind)| OfflineOp::Remove { cid, kind }),
            2 => Just(OfflineOp::Reopen),
        ]
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct ModelEntry {
        key: Key,
        state: State,
        position_ms: u64,
        duration_ms: u64,
    }

    struct OfflineModel {
        limit: usize,
        entries: Vec<ModelEntry>,
        active: Vec<Key>,
        next: Option<Key>,
    }

    impl OfflineModel {
        fn new(limit: usize) -> Self {
            Self {
                limit,
                entries: Vec::new(),
                active: Vec::new(),
                next: None,
            }
        }

        fn find(&self, key: &Key) -> Option<&ModelEntry> {
            self.entries.iter().find(|e| e.key == *key)
        }

        fn find_mut(&mut self, key: &Key) -> Option<&mut ModelEntry> {
            self.entries.iter_mut().find(|e| e.key == *key)
        }
    }

    fn key_for(cid: u64, kind: Kind) -> Key {
        let ep = episode(cid).unwrap();
        kind.key(&ep)
    }

    fn options_for(kind: Kind) -> Options {
        match kind {
            Kind::Video => Options::Video { video: 16, audio: None, play_info: false },
            Kind::Audio => Options::Audio { audio_quality: 80 },
        }
    }

    fn identity_for(account: u8) -> Identity {
        match NonZeroU64::new(u64::from(account)) {
            None => Identity::Guest,
            Some(uid) => Identity::Saved(uid),
        }
    }

    fn assert_model_parity(
        queue: &Queue,
        scheduler: &Scheduler,
        model: &OfflineModel,
    ) -> Result<(), TestCaseError> {
        let entries = queue.entries();
        let mut seen = HashSet::new();
        for entry in entries {
            prop_assert!(seen.insert(entry.key()));
        }
        let downloading_count = entries.iter().filter(|e| e.state == State::Downloading).count();
        prop_assert!(downloading_count <= model.limit);
        prop_assert_eq!(scheduler.priority(), model.next.as_ref());

        let actual: Vec<ModelEntry> = entries
            .iter()
            .map(|e| ModelEntry {
                key: e.key(),
                state: e.state.clone(),
                position_ms: e.position_ms,
                duration_ms: e.episode.duration_ms,
            })
            .collect();
        prop_assert_eq!(actual, model.entries.clone());
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 32,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn offline_queue_and_scheduler_stateful_model_matches_reference(
            ops in prop::collection::vec(offline_op_strategy(), 1..=30),
        ) {
            let dir = tempdir().unwrap();
            let root = dir.path();
            let mut queue = Queue::open(root).unwrap();
            let mut scheduler = Scheduler::with_limit(2);
            let mut model = OfflineModel::new(2);

            assert_model_parity(&queue, &scheduler, &model)?;

            for op in ops {
                match op {
                    OfflineOp::Enqueue { cid, kind, account, create_dir } => {
                        let ep = episode(cid).unwrap();
                        let key = kind.key(&ep);
                        let added = queue
                            .enqueue(vec![ep], options_for(kind), identity_for(account), root)
                            .unwrap();
                        if model.find(&key).is_some() {
                            prop_assert_eq!(added, 0);
                        } else {
                            prop_assert_eq!(added, 1);
                            if create_dir {
                                let folder = queue.get(&key).unwrap().directory();
                                fs::create_dir_all(&folder).unwrap();
                            }
                            model.entries.push(ModelEntry {
                                key,
                                state: State::Queued,
                                position_ms: 0,
                                duration_ms: 1_000,
                            });
                        }
                    }
                    OfflineOp::Start => {
                        let started = scheduler.start(&mut queue).unwrap();
                        let expected_key = if model.active.len() >= model.limit {
                            None
                        } else {
                            let is_ready = |e: &ModelEntry, active: &[Key]| {
                                e.state == State::Queued && !active.contains(&e.key)
                            };
                            model
                                .next
                                .as_ref()
                                .and_then(|k| model.find(k))
                                .filter(|e| is_ready(e, &model.active))
                                .or_else(|| {
                                    model.entries.iter().find(|e| is_ready(e, &model.active))
                                })
                                .map(|e| e.key.clone())
                        };
                        prop_assert_eq!(started.as_ref().map(|(e, _)| e.key()), expected_key.clone());
                        if let Some(key) = expected_key {
                            model.find_mut(&key).unwrap().state = State::Downloading;
                            if model.next.as_ref() == Some(&key) {
                                model.next = None;
                            }
                            model.active.push(key);
                        }
                    }
                    OfflineOp::Activate { cid, kind } => {
                        let key = key_for(cid, kind);
                        let actual = scheduler.activate(&mut queue, &key).unwrap();
                        let expected = match model.find(&key).map(|e| e.state.clone()) {
                            None => false,
                            Some(State::Downloading) => {
                                model.find_mut(&key).unwrap().state = State::Paused;
                                true
                            }
                            Some(State::Queued | State::Paused | State::Failed(_)) => {
                                model.find_mut(&key).unwrap().state = State::Queued;
                                model.next = Some(key);
                                true
                            }
                            Some(State::Complete | State::Removing | State::DeleteFailed(_)) => {
                                false
                            }
                        };
                        prop_assert_eq!(actual, expected);
                    }
                    OfflineOp::Finish { cid, kind, duration_ms } => {
                        let key = key_for(cid, kind);
                        let result = duration_ms.ok_or_else(|| "err".to_owned());
                        scheduler.finish(&mut queue, &key, result.clone()).unwrap();
                        if let Some(idx) = model.active.iter().position(|k| *k == key) {
                            model.active.swap_remove(idx);
                            if matches!(model.find(&key).map(|e| &e.state), Some(State::Removing)) {
                                model.entries.retain(|e| e.key != key);
                            } else if let Some(entry) = model.find_mut(&key) {
                                match result {
                                    Ok(dur) => {
                                        entry.duration_ms = dur;
                                        entry.state = State::Complete;
                                    }
                                    Err(msg) if entry.state == State::Downloading => {
                                        entry.state = State::Failed(msg);
                                    }
                                    Err(_) => {}
                                }
                            }
                        }
                    }
                    OfflineOp::RetryCached { cid, kind } => {
                        let key = key_for(cid, kind);
                        let actual = scheduler.retry_cached(&mut queue, &key).unwrap();
                        let expected = if model
                            .find(&key)
                            .is_some_and(|e| e.state == State::Complete)
                        {
                            model.find_mut(&key).unwrap().state = State::Queued;
                            model.next = Some(key);
                            true
                        } else {
                            false
                        };
                        prop_assert_eq!(actual, expected);
                    }
                    OfflineOp::SavePosition { cid, kind, pos_ms } => {
                        let key = key_for(cid, kind);
                        let actual = Scheduler::save_position(&mut queue, &key, pos_ms).unwrap();
                        let expected = if model
                            .find(&key)
                            .is_some_and(|e| e.state == State::Complete && e.position_ms != pos_ms)
                        {
                            model.find_mut(&key).unwrap().position_ms = pos_ms;
                            true
                        } else {
                            false
                        };
                        prop_assert_eq!(actual, expected);
                    }
                    OfflineOp::ClearPositions => {
                        Scheduler::clear_positions(&mut queue).unwrap();
                        for entry in &mut model.entries {
                            entry.position_ms = 0;
                        }
                    }
                    OfflineOp::SetPaused(paused) => {
                        scheduler.set_paused(&mut queue, paused).unwrap();
                        if paused {
                            model.next = None;
                            for entry in &mut model.entries {
                                if matches!(entry.state, State::Queued | State::Downloading) {
                                    entry.state = State::Paused;
                                }
                            }
                        } else {
                            for entry in &mut model.entries {
                                if entry.state == State::Paused {
                                    entry.state = State::Queued;
                                }
                            }
                        }
                    }
                    OfflineOp::HoldActive => {
                        scheduler.hold_active(&mut queue).unwrap();
                        if let Some(first_dl) = model
                            .entries
                            .iter()
                            .find(|e| e.state == State::Downloading)
                            .map(|e| e.key.clone())
                        {
                            model.next = Some(first_dl);
                        }
                        for entry in &mut model.entries {
                            if entry.state == State::Downloading {
                                entry.state = State::Queued;
                            }
                        }
                    }
                    OfflineOp::Remove { cid, kind } => {
                        let key = key_for(cid, kind);
                        scheduler.remove(&mut queue, &key).unwrap();
                        if model.next.as_ref() == Some(&key) {
                            model.next = None;
                        }
                        if model.active.contains(&key) {
                            if let Some(entry) = model.find_mut(&key) {
                                entry.state = State::Removing;
                            }
                        } else {
                            model.entries.retain(|e| e.key != key);
                        }
                    }
                    OfflineOp::Reopen => {
                        drop(scheduler);
                        drop(queue);
                        queue = Queue::open(root).unwrap();
                        scheduler = Scheduler::with_limit(2);
                        model.active.clear();
                        model.next = None;
                        model.entries.retain(|e| e.state != State::Removing);
                        for entry in &mut model.entries {
                            if entry.state == State::Downloading {
                                entry.state = State::Queued;
                            }
                        }
                    }
                }

                assert_model_parity(&queue, &scheduler, &model)?;
            }
        }
    }
}

#[test]
fn offline_database_enables_wal_normal_and_busy_timeout() -> Result<(), String> {
    let directory = tempdir().map_err(|error| error.to_string())?;
    let root = directory.path();
    let mut queue = Queue::open(root)?;
    queue.enqueue(vec![episode(1)?], Options::Audio { audio_quality: 80 }, Identity::Guest, root)?;
    let connection =
        rusqlite::Connection::open(root.join("offline.sqlite3")).map_err(|error| error.to_string())?;
    let mode: String = connection
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .map_err(|error| error.to_string())?;
    assert_eq!(mode.to_lowercase(), "wal");
    drop(connection);
    drop(queue);

    let reset = Queue::reset_downloads(root)?;
    assert!(reset.error.is_none());
    assert!(reset.keeps(std::ffi::OsStr::new("offline.lock")));
    assert!(!reset.keeps(std::ffi::OsStr::new("offline.sqlite3-wal")));
    assert!(!reset.keeps(std::ffi::OsStr::new("offline.sqlite3-shm")));
    Ok(())
}

#[test]
fn recovery_batches_mixed_entries_and_preserves_index_and_progress() -> Result<(), String> {
    let directory = tempdir().map_err(|error| error.to_string())?;
    let root = directory.path();
    let options = Options::Video { video: 16, audio: None, play_info: false };
    let mut queue = Queue::open(root)?;
    queue.enqueue(
        vec![episode(1)?, episode(2)?, episode(3)?, episode(4)?],
        options,
        Identity::Guest,
        root,
    )?;
    let keys: Vec<_> = queue.entries().iter().map(Entry::key).collect();

    let mut completed = queue.entries()[0].clone();
    completed.state = State::Complete;
    completed.progress = app_core::offline::Progress { bytes: 9_999, total: Some(9_999) };
    queue.replace(completed)?;

    let removing_folder = queue.entries()[1].directory();
    fs::create_dir_all(&removing_folder).map_err(|error| error.to_string())?;
    let mut removing = queue.entries()[1].clone();
    removing.state = State::Removing;
    queue.replace(removing)?;

    let mut to_complete = queue.entries()[2].clone();
    to_complete.state = State::Downloading;
    let to_complete_folder = to_complete.directory();
    fs::create_dir_all(&to_complete_folder).map_err(|error| error.to_string())?;
    fs::write(to_complete_folder.join("video-0.mp4"), b"123456").map_err(|e| e.to_string())?;
    fs::write(
        to_complete_folder.join("media.json"),
        r#"{"video":[{"identity":"v","size":6,"etag":null,"duration_ms":2345}],"audio":null,"duration_ms":2345}"#,
    )
    .map_err(|e| e.to_string())?;
    queue.replace(to_complete)?;

    let mut to_queued = queue.entries()[3].clone();
    to_queued.state = State::Downloading;
    queue.replace(to_queued)?;
    drop(queue);

    let queue = Queue::open(root)?;
    assert_eq!(queue.entries().len(), 3);
    assert_eq!(queue.entries()[0].key(), keys[0]);
    assert_eq!(queue.entries()[1].key(), keys[2]);
    assert_eq!(queue.entries()[2].key(), keys[3]);
    assert!(queue.get(&keys[1]).is_none());
    assert!(!removing_folder.exists());

    assert_eq!(queue.get(&keys[0]).unwrap().state, State::Complete);
    assert_eq!(queue.get(&keys[0]).unwrap().progress.bytes, 9_999);

    let recovered = queue.get(&keys[2]).unwrap();
    assert_eq!(recovered.state, State::Complete);
    assert_eq!(recovered.episode.duration_ms, 2345);
    assert_eq!(recovered.progress.bytes, 6);
    assert_eq!(recovered.progress.total, Some(6));

    assert_eq!(queue.get(&keys[3]).unwrap().state, State::Queued);
    drop(queue);

    let reopened = Queue::open(root)?;
    assert_eq!(reopened.get(&keys[2]).unwrap().progress.bytes, 6);
    assert_eq!(reopened.get(&keys[3]).unwrap().state, State::Queued);
    Ok(())
}

#[test]
fn async_position_saves_preserve_order_and_durability_across_mutations_and_drop() -> Result<(), String> {
    use std::sync::mpsc;

    let directory = tempdir().map_err(|error| error.to_string())?;
    let root = directory.path();
    let options = Options::Audio { audio_quality: 80 };
    let mut queue = Queue::open(root)?;
    queue.enqueue(vec![episode(1)?, episode(2)?], options, Identity::Guest, root)?;
    let first = queue.entries()[0].key();
    let second = queue.entries()[1].key();
    for entry in queue.entries().to_vec() {
        let mut done = entry;
        done.state = State::Complete;
        queue.replace(done)?;
    }

    let (tx, rx) = mpsc::channel();
    for step in 1..=20u64 {
        let tx = tx.clone();
        assert!(Scheduler::save_position_async(
            &mut queue,
            &first,
            step * 1_000,
            Box::new(move |result| {
                let _ = tx.send(result);
            }),
        ));
    }
    assert_eq!(queue.get(&first).unwrap().position_ms, 20_000);
    assert!(Scheduler::save_position_async(&mut queue, &second, 5_000, Box::new(|_| {}),));
    queue.finish_removal(&second)?;
    assert!(queue.get(&second).is_none());

    if let Some(flush) = queue.flush_handle() {
        flush();
    }
    for _ in 0..20 {
        assert!(rx.recv().unwrap().is_ok());
    }

    assert!(Scheduler::save_position_async(&mut queue, &first, 42_000, Box::new(|_| {}),));
    drop(queue);

    let reopened = Queue::open(root)?;
    assert_eq!(reopened.entries().len(), 1);
    assert_eq!(reopened.get(&first).unwrap().position_ms, 42_000);
    assert!(reopened.get(&second).is_none());
    Ok(())
}

#[test]
fn media_availability_skips_info_json_while_preserving_media_and_manifest_checks() -> Result<(), String>
{
    let directory = tempdir().map_err(|error| error.to_string())?;
    let root = directory.path();
    let options = Options::Video { video: 16, audio: None, play_info: true };
    let mut queue = Queue::open(root)?;
    queue.enqueue(vec![episode(1)?], options, Identity::Guest, root)?;
    let entry = queue.entries()[0].clone();
    let folder = entry.directory();
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    fs::write(folder.join("video-0.mp4"), b"abcd").map_err(|error| error.to_string())?;
    fs::write(
        folder.join("media.json"),
        r#"{"video":[{"identity":"video","size":4,"etag":null,"duration_ms":1000}],"audio":null,"duration_ms":1000}"#,
    )
    .map_err(|error| error.to_string())?;
    fs::write(folder.join("info.json"), b"{corrupt-json").map_err(|error| error.to_string())?;

    assert_eq!(
        LocalFiles.media_availability(&entry),
        MediaAvailability::Available { bytes: 4 }
    );
    assert!(LocalFiles.media(&entry).is_err());

    fs::write(folder.join("media.json"), b"{corrupt").map_err(|error| error.to_string())?;
    assert!(matches!(
        LocalFiles.media_availability(&entry),
        MediaAvailability::ReadError(_)
    ));
    Ok(())
}

#[test]
fn failed_position_can_be_retried_at_the_same_timestamp() -> Result<(), String> {
    let directory = tempdir().unwrap();
    let root = directory.path();
    let mut queue = Queue::open(root)?;
    queue.enqueue(vec![episode(1)?], Options::Audio { audio_quality: 80 }, Identity::Guest, root)?;
    let mut entry = queue.entries()[0].clone();
    entry.state = State::Complete;
    let key = entry.key();
    queue.replace(entry)?;

    let db = rusqlite::Connection::open(root.join("offline.sqlite3")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER fail BEFORE UPDATE ON offline BEGIN SELECT RAISE(FAIL, 'temporary'); END;",
    )
    .unwrap();
    let save = |queue: &mut Queue| {
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(Scheduler::save_position_async(
            queue,
            &key,
            750,
            Box::new(move |result| tx.send(result).unwrap())
        ));
        rx.recv().unwrap()
    };
    assert!(save(&mut queue).is_err());
    db.execute_batch("DROP TRIGGER fail").unwrap();
    save(&mut queue)?;
    assert!(!Scheduler::save_position_async(
        &mut queue,
        &key,
        750,
        Box::new(|_| unreachable!())
    ));
    drop(queue);
    assert_eq!(Queue::open(root)?.get(&key).unwrap().position_ms, 750);
    Ok(())
}
