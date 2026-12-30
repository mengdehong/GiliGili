use std::{
    collections::BTreeSet,
    num::{NonZeroU32, NonZeroU64},
    time::{Duration, Instant},
};

use app_core::{
    RequestError,
    accounts::Identity,
    history::{
        History, LocalWatch, PlaybackHistory, ResumePoint, WatchPoint, WatchProgress,
        WatchedHistory, WatchedKey, WatchedMedia, WatchedSave,
    },
    links::{Bvid, LinkTarget, VideoId},
    list::{HistoryKey, HistoryKeys},
    network::Priority,
    space::relations::GroupId,
    timeline::TimeRange,
    video::VideoTarget,
};
use futures_executor::block_on;
use media_core::playback::Phase;

use crate::{
    catalog::engagement::{
        add_watch_later, clean_folder, clear_watch_later, delete_folder, delete_watch_later_batch,
        folder_resources_for_sort, is_favorite_subscribed, remove_watch_later,
        set_favorite_subscription, share_folder, sort_folder_resources, sort_folders,
        toggle_watch_later, transfer_watch_later,
    },
    creator::{
        ReportContent, ReportReason as UserReportReason, Shelf, batch_assign_groups,
        batch_remove_fans, batch_unblock, batch_unfollow, create_follow_group, delete_follow_group,
        follow_groups, remove_fan, rename_follow_group, report_user, set_special_follow,
        sort_follow_groups,
    },
    history::{clear_cloud, cloud_paused, delete_cloud, delete_selected, set_cloud_paused},
    messages::{
        ConversationId, MAX_REPORT_DESCRIPTION_CHARS, ReportReason, ShareCard, ShareSource, report,
        send_share_card,
    },
    watched::Tracker,
};

fn uid(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).unwrap()
}

fn point(part: u32, position: u64) -> ResumePoint {
    ResumePoint {
        cid: uid(100 + u64::from(part)),
        part: NonZeroU32::new(part).unwrap(),
        position: Duration::from_secs(position),
    }
}

fn save_watch(
    store: &dyn History,
    identity: Identity,
    bvid: &Bvid,
    point: ResumePoint,
    completed: bool,
) -> app_core::history::HistoryResult<()> {
    match identity {
        Identity::Guest if completed => store.save_guest_completion(bvid, point.cid, point.part),
        Identity::Guest => store.save_resume(bvid, point),
        Identity::Saved(uid) => store.save_account_resume(
            uid,
            bvid,
            LocalWatch {
                point: WatchPoint {
                    cid: point.cid,
                    progress: if completed {
                        WatchProgress::Completed
                    } else {
                        WatchProgress::At(point.position)
                    },
                },
                part: point.part,
            },
        ),
    }
}

#[test]
fn saved_and_guest_history_keep_part_progress_and_delete_only_the_selected_identity() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.sqlite3");
    let store = storage::history::HistoryStore::open(&path).unwrap();
    let bvid = Bvid::parse("BV1B7411m7LV").unwrap();
    let alice = Identity::Saved(uid(1));
    let bob = Identity::Saved(uid(2));
    save_watch(&store, Identity::Guest, &bvid, point(1, 10), false).unwrap();
    save_watch(&store, alice, &bvid, point(2, 20), false).unwrap();
    save_watch(&store, bob, &bvid, point(3, 30), false).unwrap();
    assert_eq!(store.resume(alice, &bvid).unwrap().unwrap().1, point(2, 20));
    save_watch(&store, alice, &bvid, point(4, 40), true).unwrap();
    let page = store.local_history(alice, "", None).unwrap();
    assert_eq!(page.items.len(), 2);
    let filtered = store.local_history(alice, "Ｐ４", None).unwrap();
    assert_eq!(filtered.items.len(), 1);
    assert_eq!(filtered.items[0].target, page.items[0].target);
    assert!(
        store
            .local_history(bob, "P4", None)
            .unwrap()
            .items
            .is_empty()
    );
    let Some(LinkTarget::Video(link)) = &page.items[0].target else {
        panic!("video history target");
    };
    assert_eq!(link.part, Some(NonZeroU32::new(4).unwrap()));
    assert_eq!(link.start, Some(Duration::ZERO));
    let Some(LinkTarget::Video(link)) = &page.items[1].target else {
        panic!("video history target");
    };
    assert_eq!(link.part, Some(NonZeroU32::new(2).unwrap()));
    assert_eq!(link.start, Some(Duration::from_secs(20)));
    assert_eq!(
        store.resume(Identity::Guest, &bvid).unwrap().unwrap().1,
        point(1, 10)
    );
    assert_eq!(store.resume(bob, &bvid).unwrap().unwrap().1, point(3, 30));
    assert!(store.resume(alice, &bvid).unwrap().is_none());
    let keys = page
        .items
        .iter()
        .filter_map(|item| match item.key.clone() {
            Some(app_core::list::ListKey::History(key)) => Some(key),
            _ => None,
        })
        .collect::<Vec<_>>();
    store.delete_local_history(bob, Some(&keys)).unwrap();
    assert_eq!(store.local_history(bob, "", None).unwrap().items.len(), 1);
    store.delete_local_history(alice, Some(&keys)).unwrap();
    assert!(
        store
            .local_history(alice, "", None)
            .unwrap()
            .items
            .is_empty()
    );
    assert_eq!(store.local_history(bob, "", None).unwrap().items.len(), 1);
    assert_eq!(store.guest_history("", None).unwrap().items.len(), 1);
    drop(store);
    let store = storage::history::HistoryStore::open(&path).unwrap();
    assert!(
        store
            .local_history(alice, "", None)
            .unwrap()
            .items
            .is_empty()
    );
    assert_eq!(store.local_history(bob, "", None).unwrap().items.len(), 1);
    store.delete_local_history(bob, None).unwrap();
    assert!(store.local_history(bob, "", None).unwrap().items.is_empty());
    assert_eq!(store.guest_history("", None).unwrap().items.len(), 1);
}

#[test]
fn local_history_pages_stay_in_account_scope() {
    let dir = tempfile::tempdir().unwrap();
    let store = storage::history::HistoryStore::open(dir.path().join("history.sqlite3")).unwrap();
    let bvid = Bvid::parse("BV1B7411m7LV").unwrap();
    let alice = Identity::Saved(uid(1));
    for part in 1..=45 {
        save_watch(&store, alice, &bvid, point(part, u64::from(part)), false).unwrap();
        save_watch(&store, Identity::Guest, &bvid, point(part, 1), false).unwrap();
    }
    let first = store.local_history(alice, "", None).unwrap();
    assert_eq!(first.items.len(), 40);
    let Some(app_core::list::Cursor::Local(before)) = first.next else {
        panic!("local cursor");
    };
    let second = store.local_history(alice, "", Some(before)).unwrap();
    assert_eq!(second.items.len(), 5);
    assert!(second.next.is_none());
    assert!(
        store
            .local_history(alice, "missing title", None)
            .unwrap()
            .items
            .is_empty()
    );
}

#[test]
fn persists_only_uncovered_gaps_and_clear_preserves_resume_point() {
    let range = |start, end| TimeRange::new(start, end).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = storage::history::HistoryStore::open(dir.path().join("history.sqlite3")).unwrap();
    let bvid = Bvid::parse("BV1mK4y1C7Bz").unwrap();
    let cid = NonZeroU64::new(42).unwrap();
    let point = ResumePoint {
        cid,
        part: NonZeroU32::MIN,
        position: Duration::from_secs(25),
    };
    store.save_resume(&bvid, point).unwrap();

    let media = WatchedMedia::Part {
        bvid: bvid.clone(),
        cid,
    };
    let key = WatchedKey {
        identity: Identity::Guest,
        media: media.clone(),
    };
    let now = Instant::now();
    let mut tracker = Tracker::default();
    tracker.select(Some(media.clone()));
    let coverage = store.watched_coverage(&key).unwrap();
    assert!(tracker.bind(
        WatchedKey {
            identity: Identity::Guest,
            media: media.clone(),
        },
        coverage,
        now
    ));
    tracker.observe(Phase::Playing, 1., 100., 1., 0, true, false);
    tracker.observe(Phase::Playing, 1.3, 100., 1., 0, true, false);
    let write = tracker.take_pending(true, now).unwrap();
    assert_eq!(
        store
            .merge_watched_coverage(&write.key, write.revision, &write.intervals)
            .unwrap(),
        WatchedSave::Saved
    );
    assert_eq!(
        store.watched_coverage(&key).unwrap().intervals.as_slice(),
        &[range(1., 1.3)]
    );
    assert_eq!(
        store
            .resume(Identity::Guest, &bvid)
            .unwrap()
            .map(|(_, p)| p),
        Some(point)
    );

    store.clear_watched_coverage().unwrap();
    tracker.clear();
    assert!(tracker.ranges().is_empty());
    assert!(store.watched_coverage(&key).unwrap().intervals.is_empty());
    assert_eq!(
        store
            .resume(Identity::Guest, &bvid)
            .unwrap()
            .map(|(_, p)| p),
        Some(point)
    );

    tracker.observe(Phase::Playing, 25., 100., 1., 0, true, false);
    tracker.observe(Phase::Paused, 25.5, 100., 1., 0, true, false);
    assert!(tracker.bind(key.clone(), store.watched_coverage(&key).unwrap(), now));
    let resumed = tracker.take_pending(true, now).unwrap();
    assert_ne!(resumed.revision, write.revision);
    assert_eq!(
        store
            .merge_watched_coverage(&resumed.key, resumed.revision, &resumed.intervals)
            .unwrap(),
        WatchedSave::Saved
    );
    assert_eq!(
        store.watched_coverage(&key).unwrap().intervals.as_slice(),
        &[range(25., 25.5)]
    );
}

#[test]
fn merged_history_rejects_empty_selection_and_guest_cloud_deletion() {
    let (_guard, client) = super::client();
    let empty = block_on(
        client.write(move |app| delete_selected(app, Identity::Guest, &HistoryKeys::default())),
    );
    assert!(matches!(empty, Err(RequestError::Unavailable(_))));
    let mixed = HistoryKeys {
        local: vec![HistoryKey {
            business: "local".into(),
            kid: uid(1),
        }],
        cloud: vec![HistoryKey {
            business: "archive".into(),
            kid: uid(2),
        }],
    };
    let guest = block_on(client.write(move |app| delete_selected(app, Identity::Guest, &mixed)));
    assert!(matches!(guest, Err(RequestError::SignIn(_))));

    let uid = uid(1);
    let key = HistoryKey {
        business: "archive".into(),
        kid: uid,
    };
    assert!(matches!(
        block_on(client.write(move |app| delete_cloud(app, uid, &[]))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| delete_cloud(app, uid, &[key]))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| clear_cloud(app, uid))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| set_cloud_paused(app, uid, true))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.read(Priority::Interactive, cloud_paused)),
        Err(RequestError::SignIn(_))
    ));
}

#[test]
fn follow_group_and_batch_mutations_validate_inputs_and_require_sign_in() {
    let (_guard, client) = super::client();
    let owner = NonZeroU64::MIN;
    let other = NonZeroU64::new(2).unwrap();

    assert!(matches!(
        block_on(client.read(Priority::Interactive, move |app| follow_groups(app, owner))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| create_follow_group(app, owner, "技术"))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| rename_follow_group(
            app,
            owner,
            GroupId::DEFAULT,
            "默认"
        ))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| delete_follow_group(app, owner, GroupId::SPECIAL))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| sort_follow_groups(
            app,
            owner,
            &[GroupId(10), GroupId(10)]
        ))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| batch_unfollow(app, owner, BTreeSet::new()))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| batch_unfollow(app, owner, BTreeSet::from([owner])))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| batch_assign_groups(
            app,
            owner,
            BTreeSet::from([GroupId::SPECIAL]),
            BTreeSet::from([other])
        ))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| batch_remove_fans(app, owner, BTreeSet::from([other])))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| batch_unblock(app, owner, BTreeSet::from([other])))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| set_special_follow(app, owner, owner, true))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| set_special_follow(app, owner, other, true))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| remove_fan(app, owner, owner))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| remove_fan(app, owner, other))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| report_user(app, owner, other, BTreeSet::new(), None))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| report_user(
            app,
            owner,
            owner,
            BTreeSet::from([ReportContent::Name]),
            Some(UserReportReason::Harassment)
        ))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| report_user(
            app,
            owner,
            other,
            BTreeSet::from([ReportContent::Avatar]),
            Some(UserReportReason::Explicit)
        ))),
        Err(RequestError::SignIn(_))
    ));
    assert!(Shelf::Mutual.directory());
    assert!(!Shelf::Mutual.supports_relation_batch());
}

#[test]
fn share_card_and_report_mutations_validate_inputs_before_network() {
    let (_guard, client) = super::client();
    let owner = NonZeroU64::MIN;
    let peer = ConversationId::Direct(NonZeroU64::new(2).unwrap());
    let invalid_card = ShareCard {
        title: "   ".into(),
        description: String::new(),
        cover: None,
        url: "https://www.bilibili.com/video/BV1xx411c7mD".into(),
        source: ShareSource::Dynamic,
    };
    assert!(matches!(
        block_on(client.write(move |app| send_share_card(app, owner, peer, invalid_card))),
        Err(RequestError::Unavailable(_))
    ));
    let valid_card = ShareCard {
        title: "视频标题".into(),
        description: String::new(),
        cover: None,
        url: "https://www.bilibili.com/video/BV1xx411c7mD".into(),
        source: ShareSource::Live,
    };
    assert!(matches!(
        block_on(client.write(move |app| send_share_card(app, owner, peer, valid_card))),
        Err(RequestError::SignIn(_))
    ));
    let too_long = "字".repeat(MAX_REPORT_DESCRIPTION_CHARS + 1);
    assert!(matches!(
        block_on(client.write(move |app| report(
            app,
            owner,
            peer,
            None,
            ReportReason::Spam,
            &too_long
        ))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| report(
            app,
            owner,
            peer,
            None,
            ReportReason::Spam,
            "广告"
        ))),
        Err(RequestError::SignIn(_))
    ));
}

#[test]
fn favorite_management_and_watch_later_batch_validate_inputs_and_auth() {
    let (_guard, client) = super::client();
    let id = VideoId::Av(NonZeroU64::MIN);
    let target = VideoTarget {
        bvid: Bvid::parse("BV17x411w7KC").unwrap(),
        aid: NonZeroU64::MIN,
    };
    let uid = NonZeroU64::MIN;
    let folder = NonZeroU64::new(11).unwrap();
    let f2 = NonZeroU64::new(22).unwrap();
    let r1 = app_core::favorites::ResourceId::video(NonZeroU64::new(101).unwrap());
    let r2 = app_core::favorites::ResourceId::video(NonZeroU64::new(102).unwrap());
    let aid = NonZeroU64::new(42).unwrap();
    let long_text = "a".repeat(501);

    let remove = block_on(client.write({
        let id = id.clone();
        move |app| remove_watch_later(app, &id, uid)
    }));
    assert!(matches!(remove, Err(RequestError::SignIn(_))));
    let add = block_on(client.write(move |app| add_watch_later(app, &id, uid)));
    assert!(matches!(add, Err(RequestError::SignIn(_))));
    let toggle = block_on(client.write(move |app| toggle_watch_later(app, &target, uid)));
    assert!(matches!(toggle, Err(RequestError::SignIn(_))));

    assert!(matches!(
        block_on(client.write(move |app| sort_folders(app, uid, &[folder]))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| sort_folders(app, uid, &[folder, folder]))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| sort_folders(app, uid, &[folder, f2]))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| sort_folder_resources(app, uid, folder, &[r1]))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| sort_folder_resources(app, uid, folder, &[r1, r1]))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| sort_folder_resources(app, uid, folder, &[r1, r2]))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(
            client.read(Priority::Interactive, move |app| folder_resources_for_sort(
                app, uid, folder
            ))
        ),
        Err(RequestError::SignIn(_))
    ));

    assert!(matches!(
        block_on(client.write(move |app| delete_watch_later_batch(app, uid, &[]))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| delete_watch_later_batch(app, uid, &[aid]))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| clear_watch_later(
            app,
            uid,
            app_core::list::WatchLaterCleanup::Completed
        ))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| transfer_watch_later(
            app,
            uid,
            &[],
            folder,
            app_core::list::WatchLaterTransfer::Copy,
        ))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| transfer_watch_later(
            app,
            uid,
            &[aid],
            folder,
            app_core::list::WatchLaterTransfer::Move,
        ))),
        Err(RequestError::SignIn(_))
    ));

    assert!(matches!(
        block_on(client.write(move |app| delete_folder(app, uid, folder))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| clean_folder(app, uid, folder))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| share_folder(app, uid, folder, &long_text))),
        Err(RequestError::Unavailable(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| share_folder(app, uid, folder, "推荐收藏"))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(client.write(move |app| set_favorite_subscription(
            app,
            uid,
            app_core::favorites::SubscriptionId::Folder(folder),
            false,
        ))),
        Err(RequestError::SignIn(_))
    ));
    assert!(matches!(
        block_on(
            client.read(Priority::Interactive, move |app| is_favorite_subscribed(
                app,
                uid,
                app_core::favorites::SubscriptionId::Season(folder),
            ))
        ),
        Err(RequestError::SignIn(_))
    ));
}
