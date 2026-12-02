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
