use app_core::history::PlaybackHistory;
use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use app_core::{
    history::{PlaybackSettings, ResumePoint},
    links::Bvid,
};
use rusqlite::Error;
use storage::history::HistoryStore;
use tempfile::tempdir;

fn resume_point(cid: u64, part: u32, position_ms: u64) -> ResumePoint {
    ResumePoint {
        cid: NonZeroU64::new(cid).unwrap(),
        part: NonZeroU32::new(part).unwrap(),
        position: Duration::from_millis(position_ms),
    }
}

#[test]
fn double_click_settings_reopen_with_the_saved_preset() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let directory = tempdir()?;
    let path = directory.path().join("history.sqlite");
    let store = HistoryStore::open(&path)?;
    assert_eq!(
        store.playback_settings()?,
        PlaybackSettings {
            double_click_seek: false,
            seek_seconds: 10
        }
    );

    let settings = PlaybackSettings {
        double_click_seek: true,
        seek_seconds: 15,
    };
    store.set_playback_settings(settings)?;
    drop(store);
    let reopened = HistoryStore::open(&path)?;
    assert_eq!(reopened.playback_settings()?, settings);
    Ok(())
}

#[test]
fn playback_keeps_the_latest_part_per_video_and_clears_only_matching_cids()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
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
fn playback_rejects_values_outside_sqlite_integer_range() -> Result<(), Box<dyn std::error::Error + Send + Sync>>
{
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
