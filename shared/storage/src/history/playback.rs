use std::collections::{HashMap, HashSet};
use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use app_core::{
    accounts::Identity,
    history::{
        AccountResume, HistoryResult, LocalWatch, PlaybackActivity, PlaybackHistory, PlaybackRecord,
        PlaybackSettings, ResumePoint, SeasonEntry, WatchPoint, WatchProgress,
    },
    links::Bvid,
};
use chrono::{DateTime, Utc};
use rusqlite::{
    Connection, Error, OptionalExtension, Result, Row, Transaction, TransactionBehavior, params,
    types::Type,
};

use super::{HistoryStore, ANONYMOUS_ACCOUNT, account_uid};

const COMPLETED_MS: i64 = -1;

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS media_metadata (
        bvid TEXT NOT NULL, part INTEGER NOT NULL, title TEXT NOT NULL, cover_url TEXT,
        author_mid INTEGER, author_name TEXT NOT NULL, duration_secs INTEGER, updated_at_ms INTEGER NOT NULL,
        PRIMARY KEY (bvid,part)
    ) STRICT;

    CREATE INDEX IF NOT EXISTS media_updated ON media_metadata(updated_at_ms);
    CREATE TRIGGER IF NOT EXISTS trim_metadata AFTER INSERT ON media_metadata
    WHEN NEW.rowid % 128 = 0 BEGIN
        DELETE FROM media_metadata WHERE rowid IN (SELECT rowid FROM media_metadata ORDER BY updated_at_ms DESC LIMIT -1 OFFSET 10000);
    END;
    CREATE TABLE IF NOT EXISTS season_metadata (
        bvid TEXT NOT NULL, cid INTEGER NOT NULL, season INTEGER NOT NULL, episode INTEGER NOT NULL,
        number INTEGER NOT NULL, total INTEGER NOT NULL, PRIMARY KEY(bvid,cid)
    ) STRICT;
    CREATE INDEX IF NOT EXISTS season_lookup ON season_metadata(season);
    CREATE TRIGGER IF NOT EXISTS remove_season_metadata AFTER DELETE ON media_metadata
    WHEN OLD.part = 1 BEGIN
        DELETE FROM season_metadata WHERE bvid = OLD.bvid;
    END;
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
    CREATE TABLE IF NOT EXISTS playback_activity (
        recency INTEGER PRIMARY KEY,
        account_uid TEXT NOT NULL,
        bvid TEXT NOT NULL,
        part INTEGER NOT NULL CHECK (part > 0),
        cid INTEGER CHECK (cid > 0),
        position_ms INTEGER NOT NULL CHECK (position_ms >= -1 AND position_ms <> 0),
        watched_at_ms INTEGER,
        review INTEGER NOT NULL DEFAULT 0 CHECK (review IN (0,1)),
        UNIQUE (account_uid, bvid, part)
    ) STRICT;
";

pub(super) fn migrate(transaction: &Transaction<'_>) -> Result<()> {
    let (legacy, activity_exists, activity_has_timestamp): (bool, bool, bool) = transaction.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'playback_resume')
            AND NOT EXISTS (SELECT 1 FROM pragma_table_info('playback_resume') WHERE name = 'account_uid'),
            EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'playback_activity'),
            EXISTS (SELECT 1 FROM pragma_table_info('playback_activity') WHERE name = 'watched_at_ms')",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    if legacy {
        transaction.execute_batch("ALTER TABLE playback_resume RENAME TO playback_resume_legacy")?;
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
    if !activity_exists {
        transaction.execute(
            "INSERT INTO playback_activity (recency, account_uid, bvid, part, cid, position_ms)
             SELECT rowid, account_uid, bvid, part, cid, position_ms FROM playback_resume
             WHERE cid IS NOT NULL AND part BETWEEN 1 AND ?1
               AND (position_ms > 0 OR (position_ms = ?2 AND account_uid <> ?3))",
            params![u32::MAX, COMPLETED_MS, ANONYMOUS_ACCOUNT],
        )?;
    } else if !activity_has_timestamp {
        transaction.execute_batch(
            "ALTER TABLE playback_activity ADD COLUMN cid INTEGER CHECK (cid > 0);
             ALTER TABLE playback_activity ADD COLUMN watched_at_ms INTEGER;",
        )?;
    }
    if !transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('playback_activity') WHERE name = 'review')",
        [],
        |row| row.get::<_, bool>(0),
    )? {
        transaction.execute_batch("ALTER TABLE playback_activity ADD COLUMN review INTEGER NOT NULL DEFAULT 0 CHECK (review IN (0,1))")?;
    }
    transaction.execute_batch(
        "CREATE INDEX IF NOT EXISTS activity_owner ON playback_activity(account_uid,recency);
         CREATE INDEX IF NOT EXISTS activity_media ON playback_activity(bvid,part);
         CREATE INDEX IF NOT EXISTS activity_account_bvid_cid ON playback_activity(account_uid,bvid,cid)",
    )?;
    Ok(())
}

impl PlaybackHistory for HistoryStore {
    fn save_review(&self, identity: Identity, bvid: &Bvid, watch: LocalWatch) -> HistoryResult<()> {
        save_activity(
            &self.connection,
            account_uid(identity).as_ref(),
            bvid,
            watch.part,
            watch.point.cid,
            watch_ms(watch.point.progress)?,
            true,
        )?;
        Ok(())
    }

    fn save_season_entry(&self, bvid: &Bvid, cid: NonZeroU64, entry: SeasonEntry) -> HistoryResult<()> {
        write_season_entry(&self.connection, bvid, cid, entry)?;
        Ok(())
    }

    fn save_progress(
        &self,
        bvid: &Bvid,
        metadata: Option<(&app_core::VideoDetail, NonZeroU32)>,
        season: Option<(NonZeroU64, SeasonEntry)>,
        record: PlaybackRecord,
    ) -> HistoryResult<()> {
        let transaction = Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        if let Some((detail, part)) = metadata {
            write_metadata(&transaction, detail, part)?;
        }
        if let Some((cid, entry)) = season {
            write_season_entry(&transaction, bvid, cid, entry)?;
        }
        write_record(&transaction, bvid, record)?;
        transaction.commit()?;
        Ok(())
    }

    fn season_activity(
        &self,
        identity: Identity,
        seasons: &[NonZeroU64],
    ) -> HistoryResult<Vec<(app_core::pgc_browse::PgcWatch, NonZeroU32)>> {
        if seasons.is_empty() {
            return Ok(Vec::new());
        }
        let mut query = self.connection.prepare(
            "SELECT season, episode, number, total, watched_at_ms, position_ms
             FROM season_metadata CROSS JOIN playback_activity USING(bvid,cid)
             WHERE account_uid = ?1 AND season IN (SELECT value FROM json_each(?2))
             AND review = 0 AND watched_at_ms IS NOT NULL ORDER BY watched_at_ms DESC, recency DESC",
        )?;
        let rows = query.query_map(
            params![account_uid(identity).as_ref(), serde_json::to_string(seasons)?],
            |row| {
                let millis = row.get(4)?;
                Ok((
                    app_core::pgc_browse::PgcWatch {
                        season: row.get(0)?,
                        episode: row.get(1)?,
                        number: row.get(2)?,
                        viewed_at: DateTime::from_timestamp_millis(millis)
                            .ok_or(Error::IntegralValueOutOfRange(4, millis))?,
                        progress: Some(read_progress(row, 5)?.into()),
                        duration: None,
                    },
                    row.get(3)?,
                ))
            },
        )?;
        Ok(rows.collect::<Result<_>>()?)
    }

    fn season_ids_for_bvids(&self, bvids: &[Bvid]) -> HistoryResult<HashMap<Bvid, NonZeroU64>> {
        if bvids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut query = self.connection.prepare(
            "SELECT bvid, season FROM season_metadata WHERE bvid IN (SELECT value FROM json_each(?1))",
        )?;
        let mut rows = query.query([serde_json::to_string(bvids)?])?;
        let mut map = HashMap::new();
        while let Some(row) = rows.next()? {
            let bvid = Bvid::try_from(row.get::<_, String>(0)?)
                .map_err(|error| Error::FromSqlConversionFailure(0, Type::Text, error.into()))?;
            let season: NonZeroU64 = row.get(1)?;
            map.entry(bvid).or_insert(season);
        }
        Ok(map)
    }

    fn save_metadata(&self, detail: &app_core::VideoDetail, part: NonZeroU32) -> HistoryResult<()> {
        write_metadata(&self.connection, detail, part)?;
        Ok(())
    }

    fn guest_history(
        &self,
        keyword: &str,
        before: Option<NonZeroU64>,
    ) -> HistoryResult<app_core::list::ListPage> {
        self.local_history(Identity::Guest, keyword, before)
    }

    fn local_history(
        &self,
        identity: Identity,
        keyword: &str,
        before: Option<NonZeroU64>,
    ) -> HistoryResult<app_core::list::ListPage> {
        let account = account_uid(identity);
        use app_core::{
            links::{LinkTarget, VideoLink, VideoId},
            list::{ListItem, ListPage, ListKey, HistoryKey, Progress, Cursor},
        };
        const PAGE_SIZE: usize = 40;
        let mut query = self.connection.prepare(
            "SELECT a.recency, a.bvid, a.part, a.position_ms, a.watched_at_ms,
                    coalesce(m.title,a.bvid), m.cover_url, m.author_mid,
                    coalesce(m.author_name,''), m.duration_secs, s.episode
             FROM playback_activity a LEFT JOIN media_metadata m USING(bvid,part)
             LEFT JOIN season_metadata s ON s.bvid=a.bvid AND s.cid=a.cid
             WHERE account_uid=?1 AND a.recency < ?2
               AND (?3='' OR (s.episode IS NULL AND a.part=?5) OR instr(lower(a.bvid),lower(?3))
                    OR instr(lower(m.title),lower(?3))
                    OR instr(lower(m.author_name),lower(?3)))
             ORDER BY a.recency DESC LIMIT ?4",
        )?;
        let mut rows = query.query(params![
            account.as_ref(),
            before.map(|v| i64::try_from(v.get())).transpose()?.unwrap_or(i64::MAX),
            keyword.trim(),
            PAGE_SIZE + 1,
            app_core::list::part_query(keyword)
        ])?;
        let mut items = Vec::new();
        let mut last = None;
        let mut next = None;
        while let Some(row) = rows.next()? {
            if items.len() == PAGE_SIZE {
                next = last.map(Cursor::Local);
                break;
            }
            let kid: NonZeroU64 = row.get(0)?;
            last = Some(kid);
            let bvid = Bvid::try_from(row.get::<_, String>(1)?)?;
            let part = row.get(2)?;
            let progress = match read_progress(row, 3)? {
                WatchProgress::At(d) => Progress::Elapsed(d),
                WatchProgress::Completed => Progress::Completed,
            };
            let key = HistoryKey { business: bvid.as_str().into(), kid };
            let episode = row.get::<_, Option<NonZeroU64>>(10)?;
            let target = match episode {
                Some(id) => {
                    let link = app_core::pgc::SeasonLink::Episode(id);
                    let mut url = url::Url::parse(&link.address())?;
                    url.query_pairs_mut()
                        .append_pair("start_progress", &progress.start().as_millis().to_string());
                    LinkTarget::Page(url)
                }
                None => LinkTarget::Video(VideoLink {
                    id: VideoId::Bv(bvid),
                    part: Some(part),
                    start: Some(progress.start()),
                }),
            };
            items.push(ListItem {
                title: row.get(5)?,
                subtitle: row.get(8)?,
                cover: row.get(6)?,
                owner_id: row.get(7)?,
                duration: row.get::<_, Option<u64>>(9)?.map(Duration::from_secs),
                viewed_at: row.get::<_, Option<i64>>(4)?.and_then(DateTime::from_timestamp_millis),
                progress: Some(progress),
                key: Some(ListKey::History(key)),
                target: Some(target),
                is_live: None,
                queueable: episode.is_none(),
            });
        }
        Ok(ListPage { items, next, categories: None })
    }

    fn delete_guest_history(&self, keys: Option<&[app_core::list::HistoryKey]>) -> HistoryResult<()> {
        self.delete_local_history(Identity::Guest, keys)
    }

    fn delete_local_history(
        &self,
        identity: Identity,
        keys: Option<&[app_core::list::HistoryKey]>,
    ) -> HistoryResult<()> {
        let account = account_uid(identity);
        let tx = Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        if let Some(keys) = keys {
            if !keys.is_empty() {
                let mut delete_resume = tx.prepare(
                    "DELETE FROM playback_resume WHERE account_uid=?1 AND bvid=?2
                     AND part=(SELECT part FROM playback_activity
                               WHERE account_uid=?1 AND bvid=?2 AND recency=?3)",
                )?;
                let mut delete_activity = tx.prepare(
                    "DELETE FROM playback_activity WHERE account_uid=?1 AND bvid=?2 AND recency=?3",
                )?;
                let mut bvids = HashSet::with_capacity(keys.len());
                for key in keys {
                    delete_resume.execute(params![account.as_ref(), key.business, key.kid])?;
                    delete_activity.execute(params![account.as_ref(), key.business, key.kid])?;
                    bvids.insert(key.business.as_str());
                }
                let mut gc_metadata = tx.prepare(
                    "DELETE FROM media_metadata
                     WHERE bvid=?1
                       AND NOT EXISTS(SELECT 1 FROM playback_activity a WHERE a.bvid=media_metadata.bvid AND a.part=media_metadata.part)",
                )?;
                for bvid in bvids {
                    gc_metadata.execute([bvid])?;
                }
            }
        } else {
            tx.execute("DELETE FROM playback_resume WHERE account_uid=?", [account.as_ref()])?;
            tx.execute("DELETE FROM playback_activity WHERE account_uid=?", [account.as_ref()])?;
            tx.execute(
                "DELETE FROM media_metadata WHERE NOT EXISTS(SELECT 1 FROM playback_activity a WHERE a.bvid=media_metadata.bvid AND a.part=media_metadata.part)",
                [],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    fn playback_settings(&self) -> HistoryResult<PlaybackSettings> {
        Ok(self
            .connection
            .query_row("SELECT seek_seconds FROM playback_settings WHERE id = 1", [], |row| {
                Ok(PlaybackSettings { seek_seconds: row.get(0)? })
            })
            .optional()
            .map(Option::unwrap_or_default)?)
    }

    fn set_playback_settings(&self, settings: PlaybackSettings) -> HistoryResult<()> {
        self.connection.execute(
            "INSERT INTO playback_settings (id, double_click_seek, seek_seconds)
             VALUES (1, 1, ?1)
             ON CONFLICT (id) DO UPDATE SET seek_seconds = excluded.seek_seconds",
            [settings.seek_seconds],
        )?;
        Ok(())
    }

    fn resume(&self, identity: Identity, bvid: &Bvid) -> HistoryResult<Option<(i64, ResumePoint)>> {
        let account = account_uid(identity);
        let resume = self
            .connection
            .query_row(
                "SELECT cid, part, position_ms, rowid FROM playback_resume
                 WHERE account_uid = ?1 AND bvid = ?2 AND cid IS NOT NULL",
                params![account.as_ref(), bvid.as_str()],
                |row| Ok((row.get(3)?, read_local_watch(row)?)),
            )
            .optional()?;
        Ok(resume.and_then(|(recency, local)| local?.resume_point().map(|point| (recency, point))))
    }

    fn resumes(
        &self,
        identity: Identity,
        bvids: &[Bvid],
    ) -> HistoryResult<HashMap<Bvid, (i64, ResumePoint)>> {
        if bvids.is_empty() {
            return Ok(HashMap::new());
        }
        let account = account_uid(identity);
        let mut query = self.connection.prepare(
            "SELECT cid, part, position_ms, rowid, bvid FROM playback_resume
             WHERE account_uid = ?1 AND bvid IN (SELECT value FROM json_each(?2)) AND cid IS NOT NULL",
        )?;
        let mut rows = query.query(params![account.as_ref(), serde_json::to_string(bvids)?])?;
        let mut resumes = HashMap::new();
        while let Some(row) = rows.next()? {
            let recency: i64 = row.get(3)?;
            let Some(point) = read_local_watch(row)?.and_then(LocalWatch::resume_point) else {
                continue;
            };
            let bvid = Bvid::try_from(row.get::<_, String>(4)?)
                .map_err(|error| Error::FromSqlConversionFailure(4, Type::Text, error.into()))?;
            resumes.insert(bvid, (recency, point));
        }
        Ok(resumes)
    }

    fn save_resume(&self, bvid: &Bvid, point: ResumePoint) -> HistoryResult<()> {
        let transaction = Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        write_guest_resume(&transaction, bvid, point)?;
        transaction.commit()?;
        Ok(())
    }

    fn clear_resume(&self, bvid: &Bvid, cid: NonZeroU64) -> HistoryResult<()> {
        clear_guest_resume(&self.connection, bvid, cid)?;
        Ok(())
    }

    fn save_guest_completion(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        part: NonZeroU32,
    ) -> HistoryResult<()> {
        let transaction = Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        write_guest_completion(&transaction, bvid, cid, part)?;
        transaction.commit()?;
        Ok(())
    }

    fn playback_activity(
        &self,
        identity: Identity,
        bvids: &[Bvid],
    ) -> HistoryResult<HashMap<Bvid, Vec<PlaybackActivity>>> {
        if bvids.is_empty() {
            return Ok(HashMap::new());
        }
        let account = account_uid(identity);
        let mut query = self.connection.prepare(
            "SELECT bvid, part, cid, recency, position_ms, watched_at_ms, review FROM playback_activity
             WHERE account_uid = ?1 AND bvid IN (SELECT value FROM json_each(?2))",
        )?;
        let mut rows = query.query(params![account.as_ref(), serde_json::to_string(bvids)?])?;
        let mut activity = HashMap::<_, Vec<_>>::new();
        while let Some(row) = rows.next()? {
            let bvid = Bvid::try_from(row.get::<_, String>(0)?)
                .map_err(|error| Error::FromSqlConversionFailure(0, Type::Text, error.into()))?;
            let watched_at = row
                .get::<_, Option<i64>>(5)?
                .map(|millis| {
                    DateTime::from_timestamp_millis(millis)
                        .ok_or(Error::IntegralValueOutOfRange(5, millis))
                })
                .transpose()?;
            activity.entry(bvid).or_default().push(PlaybackActivity {
                review: row.get(6)?,
                part: row.get(1)?,
                cid: row.get(2)?,
                recency: row.get(3)?,
                progress: read_progress(row, 4)?,
                watched_at,
            });
        }
        for entries in activity.values_mut() {
            entries.sort_unstable_by_key(|entry| std::cmp::Reverse(entry.recency));
        }
        Ok(activity)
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

    fn save_account_resume(&self, uid: NonZeroU64, bvid: &Bvid, watch: LocalWatch) -> HistoryResult<()> {
        let transaction = Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        write_account_resume(&transaction, uid, bvid, watch)?;
        transaction.commit()?;
        Ok(())
    }

    fn save_synced_resume(&self, uid: NonZeroU64, bvid: &Bvid, point: WatchPoint) -> HistoryResult<()> {
        self.connection.execute(
            "INSERT INTO playback_resume (account_uid, bvid, last_synced_cid, last_synced_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (account_uid, bvid) DO UPDATE SET
                 last_synced_cid = excluded.last_synced_cid,
                 last_synced_ms = excluded.last_synced_ms",
            params![uid.to_string(), bvid.as_str(), point.cid, watch_ms(point.progress)?],
        )?;
        Ok(())
    }
}

fn write_metadata(
    connection: &Connection,
    detail: &app_core::VideoDetail,
    part: NonZeroU32,
) -> Result<()> {
    let duration = detail.parts.iter().find(|p| p.number == part).and_then(|p| p.duration);
    connection.execute(
        "INSERT OR REPLACE INTO media_metadata VALUES(?,?,?,?,?,?,?,?)",
        params![
            detail.bvid.as_str(),
            part,
            detail.title,
            detail.cover,
            detail.owner_id,
            detail.owner,
            duration.map(|d| d.as_secs()),
            Utc::now().timestamp_millis()
        ],
    )?;
    Ok(())
}

fn write_season_entry(
    connection: &Connection,
    bvid: &Bvid,
    cid: NonZeroU64,
    entry: SeasonEntry,
) -> Result<()> {
    connection.execute(
        "INSERT OR REPLACE INTO season_metadata VALUES(?,?,?,?,?,?)",
        params![
            bvid.as_str(),
            cid,
            entry.season,
            entry.episode,
            entry.number,
            entry.total
        ],
    )?;
    Ok(())
}

fn write_guest_resume(connection: &Connection, bvid: &Bvid, point: ResumePoint) -> Result<()> {
    let position_ms = position_ms(point.position)?;
    if position_ms == 0 {
        return clear_guest_resume(connection, bvid, point.cid);
    }
    connection.execute(
        "INSERT OR REPLACE INTO playback_resume (account_uid, bvid, cid, part, position_ms)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![ANONYMOUS_ACCOUNT, bvid.as_str(), point.cid, point.part, position_ms],
    )?;
    save_activity(connection, ANONYMOUS_ACCOUNT, bvid, point.part, point.cid, position_ms, false)?;
    Ok(())
}

fn write_guest_completion(
    connection: &Connection,
    bvid: &Bvid,
    cid: NonZeroU64,
    part: NonZeroU32,
) -> Result<()> {
    clear_guest_resume(connection, bvid, cid)?;
    save_activity(connection, ANONYMOUS_ACCOUNT, bvid, part, cid, COMPLETED_MS, false)?;
    Ok(())
}

fn write_account_resume(
    connection: &Connection,
    uid: NonZeroU64,
    bvid: &Bvid,
    watch: LocalWatch,
) -> Result<()> {
    let account = uid.to_string();
    let position_ms = watch_ms(watch.point.progress)?;
    connection.execute(
        "INSERT INTO playback_resume (account_uid, bvid, cid, part, position_ms)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (account_uid, bvid) DO UPDATE SET
             rowid = excluded.rowid,
             cid = excluded.cid,
             part = excluded.part,
             position_ms = excluded.position_ms",
        params![account, bvid.as_str(), watch.point.cid, watch.part, position_ms],
    )?;
    save_activity(connection, &account, bvid, watch.part, watch.point.cid, position_ms, false)?;
    Ok(())
}

fn write_record(connection: &Connection, bvid: &Bvid, record: PlaybackRecord) -> Result<()> {
    match record {
        PlaybackRecord::Review { identity, watch } => save_activity(
            connection,
            account_uid(identity).as_ref(),
            bvid,
            watch.part,
            watch.point.cid,
            watch_ms(watch.point.progress)?,
            true,
        ),
        PlaybackRecord::GuestResume(point) => write_guest_resume(connection, bvid, point),
        PlaybackRecord::GuestCompletion { cid, part } => {
            write_guest_completion(connection, bvid, cid, part)
        }
        PlaybackRecord::AccountResume { uid, watch } => {
            write_account_resume(connection, uid, bvid, watch)
        }
    }
}

fn save_activity(
    transaction: &Connection,
    account: &str,
    bvid: &Bvid,
    part: NonZeroU32,
    cid: NonZeroU64,
    position_ms: i64,
    review: bool,
) -> Result<()> {
    if position_ms != 0 {
        transaction.execute(
            "INSERT OR REPLACE INTO playback_activity (account_uid, bvid, part, cid, position_ms, watched_at_ms, review)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![account, bvid.as_str(), part, cid, position_ms, Utc::now().timestamp_millis(), review],
        )?;
    }
    Ok(())
}

fn clear_guest_resume(connection: &Connection, bvid: &Bvid, cid: NonZeroU64) -> Result<()> {
    connection.execute(
        "DELETE FROM playback_resume WHERE account_uid = ?1 AND bvid = ?2 AND cid = ?3",
        params![ANONYMOUS_ACCOUNT, bvid.as_str(), cid],
    )?;
    Ok(())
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
    Ok(AccountResume {
        local: read_local_watch(row)?,
        last_synced: read_point(row, 3, 4)?,
    })
}

fn read_local_watch(row: &Row<'_>) -> Result<Option<LocalWatch>> {
    let Some(point) = read_point(row, 0, 2)? else {
        return Ok(None);
    };
    Ok(Some(LocalWatch { point, part: row.get(1)? }))
}

fn read_point(row: &Row<'_>, cid: usize, ms: usize) -> Result<Option<WatchPoint>> {
    let Some(cid) = row.get(cid)? else {
        return Ok(None);
    };
    Ok(Some(WatchPoint { cid, progress: read_progress(row, ms)? }))
}

fn read_progress(row: &Row<'_>, ms: usize) -> Result<WatchProgress> {
    match row.get::<_, i64>(ms)? {
        COMPLETED_MS => Ok(WatchProgress::Completed),
        position => u64::try_from(position)
            .map(|millis| WatchProgress::At(Duration::from_millis(millis)))
            .map_err(|_| Error::IntegralValueOutOfRange(ms, position)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn season_ids_for_bvids_returns_saved_season_mappings() -> HistoryResult<()> {
        let dir = tempfile::tempdir()?;
        let store = HistoryStore::open(dir.path().join("history.sqlite3"))?;
        let bvid_a = Bvid::parse("BV1B7411m7LV").ok_or("bvid a")?;
        let bvid_b = Bvid::parse("BV1et411b73Z").ok_or("bvid b")?;
        let season = NonZeroU64::new(42).ok_or("season")?;
        store.save_season_entry(
            &bvid_a,
            NonZeroU64::new(100).ok_or("cid")?,
            SeasonEntry {
                season,
                episode: NonZeroU64::new(200).ok_or("episode")?,
                number: NonZeroU32::new(3).ok_or("number")?,
                total: NonZeroU32::new(12).ok_or("total")?,
            },
        )?;
        let empty = store.season_ids_for_bvids(&[])?;
        assert!(empty.is_empty());
        let found = store.season_ids_for_bvids(&[bvid_a.clone(), bvid_b.clone()])?;
        assert_eq!(found.get(&bvid_a), Some(&season));
        assert!(!found.contains_key(&bvid_b));
        Ok(())
    }
}
