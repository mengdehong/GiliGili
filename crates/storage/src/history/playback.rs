use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use app_core::{
    history::{
        AccountResume, HistoryResult, LocalWatch, PlaybackHistory, PlaybackSettings, ResumePoint,
        WatchPoint, WatchProgress,
    },
    links::Bvid,
};
use rusqlite::{Error, OptionalExtension, Result, Row, Transaction, params};

use super::HistoryStore;

const ANONYMOUS_ACCOUNT: &str = "0";
const COMPLETED_MS: i64 = -1;

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS playback_resume (
        account_uid TEXT NOT NULL,
        bvid TEXT NOT NULL,
        cid INTEGER CHECK (cid > 0),
        part INTEGER CHECK (part > 0),
        position_ms INTEGER CHECK (position_ms >= -1),
        last_synced_cid INTEGER CHECK (last_synced_cid > 0),
        last_synced_ms INTEGER CHECK (last_synced_ms >= -1),
        PRIMARY KEY (account_uid, bvid),
        CHECK ((cid IS NULL) = (part IS NULL) AND (cid IS NULL) = (position_ms IS NULL)),
        CHECK ((last_synced_cid IS NULL) = (last_synced_ms IS NULL)),
        CHECK (cid IS NOT NULL OR last_synced_cid IS NOT NULL)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS playback_settings (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        double_click_seek INTEGER NOT NULL CHECK (double_click_seek IN (0, 1)),
        seek_seconds INTEGER NOT NULL CHECK (seek_seconds IN (5, 10, 15))
    ) STRICT;
";

pub(super) fn migrate(transaction: &Transaction<'_>) -> Result<()> {
    let legacy: bool = transaction.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'playback_resume')
            AND NOT EXISTS (SELECT 1 FROM pragma_table_info('playback_resume') WHERE name = 'account_uid')",
        [],
        |row| row.get(0),
    )?;
    if legacy {
        transaction
            .execute_batch("ALTER TABLE playback_resume RENAME TO playback_resume_legacy")?;
    }
    transaction.execute_batch(SCHEMA)?;
    if legacy {
        transaction.execute(
            "INSERT INTO playback_resume (rowid, account_uid, bvid, cid, part, position_ms)
             SELECT rowid, ?1, bvid, cid, part, position_ms FROM playback_resume_legacy",
            [ANONYMOUS_ACCOUNT],
        )?;
        transaction.execute_batch("DROP TABLE playback_resume_legacy")?;
    }
    Ok(())
}

impl PlaybackHistory for HistoryStore {
    fn playback_settings(&self) -> HistoryResult<PlaybackSettings> {
        Ok(self
            .connection
            .query_row(
                "SELECT double_click_seek, seek_seconds FROM playback_settings WHERE id = 1",
                [],
                |row| {
                    Ok(PlaybackSettings {
                        double_click_seek: row.get(0)?,
                        seek_seconds: row.get(1)?,
                    })
                },
            )
            .optional()
            .map(Option::unwrap_or_default)?)
    }

    fn set_playback_settings(&self, settings: PlaybackSettings) -> HistoryResult<()> {
        self.connection.execute(
            "INSERT INTO playback_settings (id, double_click_seek, seek_seconds)
             VALUES (1, ?1, ?2)
             ON CONFLICT (id) DO UPDATE SET
                 double_click_seek = excluded.double_click_seek,
                 seek_seconds = excluded.seek_seconds",
            params![settings.double_click_seek, settings.seek_seconds],
        )?;
        Ok(())
    }

    fn resume(&self, bvid: &Bvid) -> HistoryResult<Option<ResumePoint>> {
        self.resume_with_recency(bvid)
            .map(|resume| resume.map(|(_, point)| point))
    }

    fn resume_with_recency(&self, bvid: &Bvid) -> HistoryResult<Option<(i64, ResumePoint)>> {
        Ok(self
            .connection
            .query_row(
                "SELECT rowid, cid, part, position_ms FROM playback_resume
                 WHERE account_uid = ?1 AND bvid = ?2",
                params![ANONYMOUS_ACCOUNT, bvid.as_str()],
                |row| {
                    Ok((
                        row.get(0)?,
                        ResumePoint {
                            cid: row.get(1)?,
                            part: row.get(2)?,
                            position: Duration::from_millis(row.get::<_, NonZeroU64>(3)?.get()),
                        },
                    ))
                },
            )
            .optional()?)
    }

    fn resume_for_account(
        &self,
        uid: NonZeroU64,
        bvid: &Bvid,
    ) -> HistoryResult<Option<(i64, ResumePoint)>> {
        let local: Option<(i64, NonZeroU64, NonZeroU32, i64)> = self
            .connection
            .query_row(
                "SELECT rowid, cid, part, position_ms FROM playback_resume
             WHERE account_uid = ?1 AND bvid = ?2 AND cid IS NOT NULL",
                params![uid.to_string(), bvid.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((recency, cid, part, millis)) = local else {
            return self.resume_with_recency(bvid);
        };
        Ok((millis > 0).then(|| {
            (
                recency,
                ResumePoint {
                    cid,
                    part,
                    position: Duration::from_millis(millis as u64),
                },
            )
        }))
    }

    fn save_resume(&self, bvid: &Bvid, point: ResumePoint) -> HistoryResult<()> {
        let position_ms = position_ms(point.position)?;
        if position_ms == 0 {
            return self.clear_resume(bvid, point.cid);
        }

        self.connection.execute(
            "INSERT OR REPLACE INTO playback_resume (account_uid, bvid, cid, part, position_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                ANONYMOUS_ACCOUNT,
                bvid.as_str(),
                point.cid,
                point.part,
                position_ms
            ],
        )?;
        Ok(())
    }

    fn clear_resume(&self, bvid: &Bvid, cid: NonZeroU64) -> HistoryResult<()> {
        self.connection.execute(
            "DELETE FROM playback_resume WHERE account_uid = ?1 AND bvid = ?2 AND cid = ?3",
            params![ANONYMOUS_ACCOUNT, bvid.as_str(), cid],
        )?;
        Ok(())
    }

    fn account_resume(&self, uid: NonZeroU64, bvid: &Bvid) -> HistoryResult<AccountResume> {
        Ok(self
            .connection
            .query_row(
                "SELECT cid, part, position_ms, last_synced_cid, last_synced_ms FROM playback_resume
                 WHERE account_uid = ?1 AND bvid = ?2",
                params![uid.to_string(), bvid.as_str()],
                read_account_resume,
            )
            .optional()?
            .unwrap_or_default())
    }

    fn save_account_resume(
        &self,
        uid: NonZeroU64,
        bvid: &Bvid,
        watch: LocalWatch,
    ) -> HistoryResult<()> {
        self.connection.execute(
            "INSERT INTO playback_resume (account_uid, bvid, cid, part, position_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (account_uid, bvid) DO UPDATE SET
                 rowid = excluded.rowid,
                 cid = excluded.cid,
                 part = excluded.part,
                 position_ms = excluded.position_ms",
            params![
                uid.to_string(),
                bvid.as_str(),
                watch.point.cid,
                watch.part,
                watch_ms(watch.point.progress)?
            ],
        )?;
        Ok(())
    }

    fn save_synced_resume(
        &self,
        uid: NonZeroU64,
        bvid: &Bvid,
        point: WatchPoint,
    ) -> HistoryResult<()> {
        self.connection.execute(
            "INSERT INTO playback_resume (account_uid, bvid, last_synced_cid, last_synced_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (account_uid, bvid) DO UPDATE SET
                 last_synced_cid = excluded.last_synced_cid,
                 last_synced_ms = excluded.last_synced_ms",
            params![
                uid.to_string(),
                bvid.as_str(),
                point.cid,
                watch_ms(point.progress)?
            ],
        )?;
        Ok(())
    }
}

fn position_ms(position: Duration) -> Result<i64> {
    i64::try_from(position.as_millis()).map_err(|error| Error::ToSqlConversionFailure(error.into()))
}

fn watch_ms(progress: WatchProgress) -> Result<i64> {
    match progress {
        WatchProgress::At(position) => position_ms(position),
        WatchProgress::Completed => Ok(COMPLETED_MS),
    }
}

fn read_account_resume(row: &Row<'_>) -> Result<AccountResume> {
    let local = if let Some(point) = read_point(row, 0, 2)? {
        Some(LocalWatch {
            point,
            part: row.get(1)?,
        })
    } else {
        None
    };
    Ok(AccountResume {
        local,
        last_synced: read_point(row, 3, 4)?,
    })
}

fn read_point(row: &Row<'_>, cid: usize, ms: usize) -> Result<Option<WatchPoint>> {
    let Some(cid) = row.get(cid)? else {
        return Ok(None);
    };
    let progress = match row.get::<_, i64>(ms)? {
        COMPLETED_MS => WatchProgress::Completed,
        position => u64::try_from(position)
            .map(|millis| WatchProgress::At(Duration::from_millis(millis)))
            .map_err(|_| Error::IntegralValueOutOfRange(ms, position))?,
    };
    Ok(Some(WatchPoint { cid, progress }))
}
