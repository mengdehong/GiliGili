use std::{collections::BTreeSet, num::NonZeroU64};

use rusqlite::{Result, params, types::Type};
use serde::{Deserialize, Serialize};

use super::HistoryStore;

pub(super) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS sent_comments (
        account TEXT NOT NULL,
        id TEXT NOT NULL,
        link TEXT NOT NULL,
        message TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        PRIMARY KEY (account, id)
    );
    CREATE TABLE IF NOT EXISTS blocked_comment_authors (
        uid TEXT PRIMARY KEY NOT NULL,
        name TEXT NOT NULL
    );
";

#[derive(Deserialize, Serialize)]
pub struct SentComment {
    pub id: NonZeroU64,
    pub link: String,
    pub message: String,
    pub created_at: u64,
}

#[derive(Deserialize, Serialize)]
pub struct BlockedAuthor {
    pub uid: NonZeroU64,
    pub(super) name: String,
}

impl BlockedAuthor {
    pub fn label(&self) -> String {
        if self.name.is_empty() {
            format!("UID {}", self.uid)
        } else {
            format!("{} · UID {}", self.name, self.uid)
        }
    }
}

impl HistoryStore {
    pub fn record_sent_comment(&self, account: NonZeroU64, entry: &SentComment) -> Result<()> {
        self.connection.execute(
            "INSERT INTO sent_comments (account, id, link, message, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (account, id) DO NOTHING",
            params![
                account.to_string(),
                entry.id.to_string(),
                entry.link,
                entry.message,
                entry.created_at
            ],
        )?;
        Ok(())
    }

    pub fn sent_comments(&self, account: NonZeroU64, offset: u32) -> Result<Vec<SentComment>> {
        self.connection
            .prepare(
                "SELECT id, link, message, created_at FROM sent_comments WHERE account = ?1
                 ORDER BY created_at DESC, length(id) DESC, id DESC LIMIT 30 OFFSET ?2",
            )?
            .query_map(params![account.to_string(), offset], |row| {
                Ok(SentComment {
                    id: read_id(row, 0)?,
                    link: row.get(1)?,
                    message: row.get(2)?,
                    created_at: row.get(3)?,
                })
            })?
            .collect()
    }

    pub fn blocked_authors(&self) -> Result<Vec<BlockedAuthor>> {
        self.connection
            .prepare("SELECT uid, name FROM blocked_comment_authors ORDER BY name, uid")?
            .query_map([], |row| {
                Ok(BlockedAuthor {
                    uid: read_id(row, 0)?,
                    name: row.get(1)?,
                })
            })?
            .collect()
    }

    pub fn block_author(&self, uid: NonZeroU64, name: &str) -> Result<()> {
        self.connection.execute(
            "INSERT INTO blocked_comment_authors (uid, name) VALUES (?1, ?2)
             ON CONFLICT (uid) DO UPDATE SET name = excluded.name",
            params![uid.to_string(), name],
        )?;
        Ok(())
    }

    pub fn import_blocked_authors(&self, uids: &BTreeSet<NonZeroU64>) -> Result<usize> {
        let transaction = self.connection.unchecked_transaction()?;
        let added = {
            let mut insert = transaction.prepare(
                "INSERT INTO blocked_comment_authors (uid, name) VALUES (?1, '')
                 ON CONFLICT (uid) DO NOTHING",
            )?;
            let mut added = 0;
            for uid in uids {
                added += insert.execute([uid.to_string()])?;
            }
            added
        };
        transaction.commit()?;
        Ok(added)
    }

    pub fn unblock_author(&self, uid: NonZeroU64) -> Result<()> {
        self.connection.execute(
            "DELETE FROM blocked_comment_authors WHERE uid = ?1",
            [uid.to_string()],
        )?;
        Ok(())
    }
}

pub(super) fn read_id(row: &rusqlite::Row<'_>, column: usize) -> Result<NonZeroU64> {
    row.get::<_, String>(column)?.parse().map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(error))
    })
}
