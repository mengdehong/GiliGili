use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use rusqlite::{Error, OptionalExtension, Result, params};
use serde::{Deserialize, Serialize};

use super::HistoryStore;
use crate::bilibili::links::Bvid;

pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS playback_resume (
        bvid TEXT PRIMARY KEY,
        cid INTEGER NOT NULL CHECK (cid > 0),
        part INTEGER NOT NULL CHECK (part > 0),
        position_ms INTEGER NOT NULL CHECK (position_ms > 0)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS playback_settings (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        double_click_seek INTEGER NOT NULL CHECK (double_click_seek IN (0, 1)),
        seek_seconds INTEGER NOT NULL CHECK (seek_seconds IN (5, 10, 15))
    ) STRICT;
";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PlaybackSettings {
    pub double_click_seek: bool,
    pub seek_seconds: i32,
}

impl Default for PlaybackSettings {
    fn default() -> Self {
        Self {
            double_click_seek: false,
            seek_seconds: 10,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResumePoint {
    pub cid: NonZeroU64,
    pub part: NonZeroU32,
    pub position: Duration,
}

impl HistoryStore {
    pub fn playback_settings(&self) -> Result<PlaybackSettings> {
        self.connection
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
            .map(Option::unwrap_or_default)
    }

    pub fn set_playback_settings(&self, settings: PlaybackSettings) -> Result<()> {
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

    pub fn resume(&self, bvid: &Bvid) -> Result<Option<ResumePoint>> {
        self.resume_with_recency(bvid)
            .map(|resume| resume.map(|(_, point)| point))
    }

    pub fn resume_with_recency(&self, bvid: &Bvid) -> Result<Option<(i64, ResumePoint)>> {
        self.connection
            .query_row(
                "SELECT rowid, cid, part, position_ms FROM playback_resume WHERE bvid = ?1",
                [bvid.as_str()],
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
            .optional()
    }

    pub fn save_resume(&self, bvid: &Bvid, point: ResumePoint) -> Result<()> {
        let position_ms = i64::try_from(point.position.as_millis())
            .map_err(|error| Error::ToSqlConversionFailure(error.into()))?;
        if position_ms == 0 {
            return self.clear_resume(bvid, point.cid);
        }

        self.connection.execute(
            "INSERT OR REPLACE INTO playback_resume (bvid, cid, part, position_ms)
             VALUES (?1, ?2, ?3, ?4)",
            params![bvid.as_str(), point.cid, point.part, position_ms],
        )?;
        Ok(())
    }

    pub fn clear_resume(&self, bvid: &Bvid, cid: NonZeroU64) -> Result<()> {
        self.connection.execute(
            "DELETE FROM playback_resume WHERE bvid = ?1 AND cid = ?2",
            params![bvid.as_str(), cid],
        )?;
        Ok(())
    }
}
