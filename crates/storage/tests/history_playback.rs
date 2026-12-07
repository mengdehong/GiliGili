use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use app_core::{
    history::{
        AccountResume, HistoryResult, LocalWatch, PlaybackHistory, PlaybackSettings, ResumePoint,
        WatchPoint, WatchProgress,
    },
    links::Bvid,
};
use rusqlite::{Connection, Error};
use serde_json::json;
use storage::history::{HistoryPreferences, HistoryStore};
use tempfile::tempdir;

fn resume_point(cid: u64, part: u32, position_ms: u64) -> ResumePoint {
    ResumePoint {
        cid: NonZeroU64::new(cid).unwrap(),
        part: NonZeroU32::new(part).unwrap(),
        position: Duration::from_millis(position_ms),
    }
}

#[test]
fn seek_settings_reopen_with_the_saved_preset() -> HistoryResult<()> {
    let directory = tempdir()?;
    let path = directory.path().join("history.sqlite");
    let store = HistoryStore::open(&path)?;
    assert_eq!(
        store.playback_settings()?,
        PlaybackSettings { seek_seconds: 10 }
    );

    let connection = Connection::open(&path)?;
    connection.execute("INSERT INTO playback_settings VALUES (1, 0, 5)", [])?;
    assert_eq!(
        store.playback_settings()?,
        PlaybackSettings { seek_seconds: 5 }
    );
    let settings = PlaybackSettings { seek_seconds: 15 };
    store.set_playback_settings(settings)?;
    drop(store);
    let reopened = HistoryStore::open(&path)?;
    assert_eq!(reopened.playback_settings()?, settings);
    Ok(())
}

#[test]
fn legacy_playback_preferences_restore_seek_seconds() -> HistoryResult<()> {
    let directory = tempdir()?;
    let store = HistoryStore::open(directory.path().join("history.sqlite"))?;
    let mut backup = serde_json::to_value(HistoryPreferences::default()).unwrap();
    backup["playback"] = json!({"double_click_seek": false, "seek_seconds": 15});
    let mut preferences: HistoryPreferences = serde_json::from_value(backup).unwrap();
    preferences.normalize().unwrap();
    store.restore_preferences(&preferences)?;
    assert_eq!(
        store.playback_settings()?,
        PlaybackSettings { seek_seconds: 15 }
    );
    let exported = serde_json::to_value(store.backup_preferences()?).unwrap();
    assert_eq!(
        exported["playback"],
        json!({"double_click_seek": true, "seek_seconds": 15})
    );
    Ok(())
}

#[test]
fn playback_keeps_the_latest_part_per_video_and_clears_only_matching_cids() -> HistoryResult<()> {
    let directory = tempdir()?;
    let path = directory.path().join("history.sqlite");
    let video = Bvid::parse("BV1xx411c7mD").unwrap();
    let another_video = Bvid::parse("BV1Q541167Qg").unwrap();
    let first = resume_point(20, 1, 1_234);
    let second = resume_point(30, 2, 2_345);
    let other = resume_point(40, 1, 3_456);
    let store = HistoryStore::open(&path)?;
    assert_eq!(store.resume(&video)?, None);
    store.save_resume(&video, first)?;
    store.save_resume(&another_video, other)?;
    store.save_resume(
        &video,
        ResumePoint {
            position: Duration::from_micros(2_345_999),
            ..second
        },
    )?;
    drop(store);

    let reopened = HistoryStore::open(&path)?;
    assert_eq!(reopened.resume(&video)?, Some(second));
    assert!(
        reopened.resume_with_recency(&video)?.unwrap().0
            > reopened.resume_with_recency(&another_video)?.unwrap().0
    );
    reopened.clear_resume(&video, first.cid)?;
    reopened.save_resume(&video, resume_point(20, 1, 0))?;
    assert_eq!(reopened.resume(&video)?, Some(second));
    reopened.save_resume(
        &video,
        ResumePoint {
            position: Duration::from_micros(999),
            ..second
        },
    )?;
    assert_eq!(reopened.resume(&video)?, None);
    assert_eq!(reopened.resume(&another_video)?, Some(other));
    reopened.clear_resume(&another_video, other.cid)?;
    assert_eq!(reopened.resume(&another_video)?, None);
    Ok(())
}

#[test]
fn playback_rejects_values_outside_sqlite_integer_range() -> HistoryResult<()> {
    let directory = tempdir()?;
    let path = directory.path().join("history.sqlite");
    let video = Bvid::parse("BV1xx411c7mD").unwrap();
    let max = i64::MAX.cast_unsigned();
    let last_valid = resume_point(max, u32::MAX, max);
    let store = HistoryStore::open(&path)?;
    store.save_resume(&video, last_valid)?;
    assert!(matches!(
        store.save_resume(&video, resume_point(max + 1, 1, 1)),
        Err(error) if matches!(error.downcast_ref::<Error>(), Some(Error::ToSqlConversionFailure(_)))
    ));
    assert!(matches!(
        store.save_resume(&video, resume_point(1, 1, max + 1)),
        Err(error) if matches!(error.downcast_ref::<Error>(), Some(Error::ToSqlConversionFailure(_)))
    ));
    assert!(matches!(
        store.clear_resume(&video, NonZeroU64::new(max + 1).unwrap()),
        Err(error) if matches!(error.downcast_ref::<Error>(), Some(Error::ToSqlConversionFailure(_)))
    ));
    drop(store);

    let reopened = HistoryStore::open(&path)?;
    assert_eq!(reopened.resume(&video)?, Some(last_valid));
    Ok(())
}

#[test]
fn playback_migrates_legacy_rows_without_changing_recency() -> HistoryResult<()> {
    let directory = tempdir()?;
    let path = directory.path().join("history.sqlite");
    Connection::open(&path)?.execute_batch(
        "CREATE TABLE playback_resume (
            bvid TEXT PRIMARY KEY,
            cid INTEGER NOT NULL CHECK (cid > 0),
            part INTEGER NOT NULL CHECK (part > 0),
            position_ms INTEGER NOT NULL CHECK (position_ms > 0)
        ) STRICT;
        INSERT INTO playback_resume (rowid, bvid, cid, part, position_ms) VALUES
            (4, 'BV1xx411c7mD', 20, 1, 1234),
            (12, 'BV1Q541167Qg', 30, 2, 2345);",
    )?;

    let first = Bvid::parse("BV1xx411c7mD").unwrap();
    let second = Bvid::parse("BV1Q541167Qg").unwrap();
    let store = HistoryStore::open(&path)?;
    assert_eq!(
        store.resume_with_recency(&first)?,
        Some((4, resume_point(20, 1, 1_234)))
    );
    assert_eq!(
        store.resume_with_recency(&second)?,
        Some((12, resume_point(30, 2, 2_345)))
    );
    assert_eq!(
        store.account_resume(NonZeroU64::MIN, &first)?,
        AccountResume::default()
    );
    let anonymous_rows: usize = Connection::open(&path)?.query_row(
        "SELECT count(*) FROM playback_resume WHERE account_uid = '0'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(anonymous_rows, 2);
    store.save_resume(&first, resume_point(40, 3, 3_456))?;
    drop(store);

    let reopened = HistoryStore::open(&path)?;
    let (recency, saved) = reopened.resume_with_recency(&first)?.unwrap();
    assert!(recency > 12);
    assert_eq!(saved, resume_point(40, 3, 3_456));
    assert_eq!(reopened.resume_with_recency(&second)?.unwrap().0, 12);
    Ok(())
}

#[test]
fn playback_keeps_account_progress_and_its_sync_baseline_independent() -> HistoryResult<()> {
    let directory = tempdir()?;
    let path = directory.path().join("history.sqlite");
    let video = Bvid::parse("BV1xx411c7mD").unwrap();
    let account = NonZeroU64::MIN;
    let other_account = NonZeroU64::MAX;
    let anonymous = resume_point(20, 1, 5_000);
    let completed = WatchPoint {
        cid: anonymous.cid,
        progress: WatchProgress::Completed,
    };
    let at_start = WatchPoint {
        cid: NonZeroU64::new(30).unwrap(),
        progress: WatchProgress::At(Duration::ZERO),
    };
    let synced_start = WatchPoint {
        cid: completed.cid,
        progress: WatchProgress::At(Duration::ZERO),
    };
    let local = LocalWatch {
        point: at_start,
        part: NonZeroU32::new(2).unwrap(),
    };
    let other_local = LocalWatch {
        point: completed,
        part: anonymous.part,
    };

    let store = HistoryStore::open(&path)?;
    store.save_resume(&video, anonymous)?;
    assert_eq!(
        store
            .resume_for_account(account, &video)?
            .map(|(_, point)| point),
        Some(anonymous)
    );
    store.save_synced_resume(account, &video, completed)?;
    assert_eq!(
        store.account_resume(account, &video)?,
        AccountResume {
            local: None,
            last_synced: Some(completed),
        }
    );
    store.save_account_resume(account, &video, local)?;
    assert_eq!(store.resume_for_account(account, &video)?, None);
    assert_eq!(
        store.account_resume(account, &video)?,
        AccountResume {
            local: Some(local),
            last_synced: Some(completed),
        }
    );
    store.save_account_resume(other_account, &video, other_local)?;
    assert_eq!(store.resume(&video)?, Some(anonymous));
    store.clear_resume(&video, anonymous.cid)?;
    store.save_synced_resume(account, &video, synced_start)?;
    drop(store);

    let reopened = HistoryStore::open(&path)?;
    assert_eq!(reopened.resume(&video)?, None);
    assert_eq!(
        reopened.account_resume(account, &video)?,
        AccountResume {
            local: Some(local),
            last_synced: Some(synced_start),
        }
    );
    assert_eq!(
        reopened.account_resume(other_account, &video)?,
        AccountResume {
            local: Some(other_local),
            last_synced: None,
        }
    );
    Ok(())
}

#[test]
fn latest_scoped_resume_is_based_on_local_writes_not_sync_acknowledgments() -> HistoryResult<()> {
    let directory = tempdir()?;
    let store = HistoryStore::open(directory.path().join("history.sqlite"))?;
    let uid = NonZeroU64::MIN;
    let first = Bvid::parse("BV1xx411c7mD").unwrap();
    let second = Bvid::parse("BV1Q541167Qg").unwrap();
    let point = resume_point(20, 1, 5_000);
    let local = LocalWatch {
        point: WatchPoint {
            cid: point.cid,
            progress: WatchProgress::At(point.position),
        },
        part: point.part,
    };
    store.save_account_resume(uid, &first, local)?;
    store.save_account_resume(uid, &second, local)?;
    store.save_synced_resume(uid, &first, local.point)?;
    let rank = |bvid| {
        store
            .resume_for_account(uid, bvid)
            .map(|result| result.unwrap().0)
    };
    assert!(rank(&first)? < rank(&second)?);
    store.save_account_resume(uid, &first, local)?;
    assert!(rank(&first)? > rank(&second)?);
    Ok(())
}
