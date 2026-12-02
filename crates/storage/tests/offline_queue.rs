use std::{num::NonZeroU64, sync::atomic::Ordering};

use app_core::{
    download::Episode,
    links::Bvid,
    offline::{Options, QueueStore, Scheduler, State},
};
use storage::offline::Queue;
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
fn paused_work_and_active_removal_survive_reopen() -> Result<(), String> {
    let directory = tempdir().map_err(|error| error.to_string())?;
    let root = directory.path();
    let episodes = [episode(1), episode(2)];
    let options = Options::Audio { audio_quality: 80 };
    let mut queue: Box<dyn QueueStore> = Box::new(Queue::open(root)?);
    assert_eq!(queue.enqueue(episodes.to_vec(), options, root)?, 2);
    assert_eq!(queue.enqueue(episodes.to_vec(), options, root)?, 0);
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

#[test]
fn rechecks_completed_cache_after_media_changes() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempdir()?;
    let root = directory.path();
    let mut queue = Queue::open(root)?;
    let options = Options::Video {
        video: 80,
        audio: None,
        play_info: false,
    };
    queue.enqueue(vec![episode(1)], options, root)?;
    let entry = &queue.entries()[0];
    let key = entry.key();
    let folder = entry.directory();
    std::fs::create_dir_all(&folder)?;
    let video = folder.join("video-0.mp4");
    let moved = root.join("moved.mp4");
    std::fs::write(&video, [0; 4])?;
    std::fs::write(
        folder.join("media.json"),
        br#"{"video":[{"identity":"fixture","size":4,"etag":null,"duration_ms":1000}],"audio":null,"duration_ms":1000}"#,
    )?;
    drop(queue);
    let mut queue = Queue::open(root)?;
    assert_eq!(queue.get(&key).unwrap().state, State::Complete);

    std::fs::rename(&video, &moved)?;
    queue.recheck_cached(None);
    let state = &queue.get(&key).unwrap().state;
    assert!(
        matches!(state, State::Failed(_)),
        "unexpected state: {state:?}"
    );

    std::fs::rename(&moved, &video)?;
    queue.recheck_cached(Some(std::slice::from_ref(&key)));
    assert_eq!(queue.get(&key).unwrap().state, State::Complete);
    Ok(())
}
