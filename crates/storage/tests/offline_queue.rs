use std::{fs, io, num::NonZeroU64, sync::atomic::Ordering};

use app_core::{
    accounts::Identity,
    download::Episode,
    links::Bvid,
    offline::{Entry, MediaAvailability, OfflineFiles, Options, QueueStore, Scheduler, State},
};
use serde_json::json;
use storage::offline::{LocalFiles, Queue};
use tempfile::tempdir;

fn episode(cid: u64) -> Episode {
    Episode {
        bvid: Bvid::parse("BV1xx411c7mD").unwrap(),
        aid: None,
        cid: NonZeroU64::new(cid).unwrap(),
        part: 1.try_into().unwrap(),
        episode_id: None,
        video_title: "video".to_owned(),
        title: String::new(),
        cover: None,
        duration_ms: 1_000,
        group: None,
    }
}

#[test]
fn reloaded_download_keeps_its_account() {
    let directory = tempdir().unwrap();
    let root = directory.path();
    let mut queue = Queue::open(root).unwrap();
    let account = Identity::Saved(NonZeroU64::new(42).unwrap());
    queue
        .enqueue(
            vec![episode(1)],
            Options::Audio { audio_quality: 80 },
            account,
            root,
        )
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
}

#[test]
fn missing_cached_media_can_be_restored_without_losing_position() {
    let directory = tempdir().unwrap();
    let root = directory.path();
    let mut queue = Queue::open(root).unwrap();
    let options = Options::Video {
        video: 16,
        audio: None,
        play_info: false,
    };
    queue
        .enqueue(vec![episode(1)], options, Identity::Guest, root)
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
    assert_eq!(
        LocalFiles.media_availability(&entry),
        MediaAvailability::Incomplete
    );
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
    assert_eq!(
        LocalFiles.media_availability(saved),
        MediaAvailability::Incomplete
    );
    fs::write(&track, b"mp4").unwrap();
    fs::write(&manifest, b"{").unwrap();
    assert!(matches!(
        LocalFiles.media_availability(saved),
        MediaAvailability::ReadError(_)
    ));
    fs::remove_file(&manifest).unwrap();
    assert_eq!(
        LocalFiles.media_availability(saved),
        MediaAvailability::Incomplete
    );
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
}

#[test]
fn paused_work_and_active_removal_survive_reopen() -> Result<(), String> {
    let directory = tempdir().map_err(|error| error.to_string())?;
    let root = directory.path();
    let episodes = [episode(1), episode(2)];
    let options = Options::Audio { audio_quality: 80 };
    let mut queue: Box<dyn QueueStore> = Box::new(Queue::open(root)?);
    assert_eq!(
        queue.enqueue(episodes.to_vec(), options, Identity::Guest, root)?,
        2
    );
    assert_eq!(
        queue.enqueue(episodes.to_vec(), options, Identity::Guest, root)?,
        0
    );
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
