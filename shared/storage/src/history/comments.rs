use app_core::history::{BlockedAuthor, BlockedCreators, CommentHistory, HistoryResult, SentComment};
use std::{
    collections::{BTreeSet, HashSet},
    num::NonZeroU64,
};

use rusqlite::{Result, params, types::Type};

use super::HistoryStore;

const UNBLOCK_AUTHOR: &str = "DELETE FROM blocked_comment_authors WHERE uid = ?1";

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

impl CommentHistory for HistoryStore {
    fn record_sent_comment(&self, account: NonZeroU64, entry: &SentComment) -> HistoryResult<()> {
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

    fn sent_comment_links(&self, account: NonZeroU64) -> HistoryResult<Vec<String>> {
        Ok(self
            .connection
            .prepare(
                "SELECT link FROM sent_comments WHERE account = ?1
                 ORDER BY created_at DESC, length(id) DESC, id DESC",
            )?
            .query_map([account.to_string()], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn blocked_authors(&self) -> HistoryResult<Vec<BlockedAuthor>> {
        Ok(self
            .connection
            .prepare("SELECT uid, name FROM blocked_comment_authors ORDER BY name, uid")?
            .query_map([], |row| Ok(BlockedAuthor::new(read_id(row, 0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn blocked_author_uids(&self) -> HistoryResult<HashSet<NonZeroU64>> {
        Ok(self
            .connection
            .prepare("SELECT uid FROM blocked_comment_authors")?
            .query_map([], |row| read_id(row, 0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn blocked_creators(&self) -> HistoryResult<BlockedCreators> {
        Ok(self
            .connection
            .prepare("SELECT uid, name FROM blocked_comment_authors")?
            .query_map([], |row| {
                let uid = read_id(row, 0)?;
                let name = row.get_ref(1)?.as_str().map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(1, Type::Text, Box::new(error))
                })?;
                Ok((uid, BlockedAuthor::format_label(uid, name)))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn block_author(&self, uid: NonZeroU64, name: &str) -> HistoryResult<()> {
        self.connection.execute(
            "INSERT INTO blocked_comment_authors (uid, name) VALUES (?1, ?2)
             ON CONFLICT (uid) DO UPDATE SET name = excluded.name",
            params![uid.to_string(), name],
        )?;
        Ok(())
    }

    fn import_blocked_authors(&self, uids: &BTreeSet<NonZeroU64>) -> HistoryResult<usize> {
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

    fn unblock_author(&self, uid: NonZeroU64) -> HistoryResult<()> {
        self.connection.execute(UNBLOCK_AUTHOR, [uid.to_string()])?;
        Ok(())
    }

    fn unblock_authors(&self, uids: &BTreeSet<NonZeroU64>) -> HistoryResult<usize> {
        let transaction = self.connection.unchecked_transaction()?;
        let removed = {
            let mut delete = transaction.prepare(UNBLOCK_AUTHOR)?;
            let mut removed = 0;
            for uid in uids {
                removed += delete.execute([uid.to_string()])?;
            }
            removed
        };
        transaction.commit()?;
        Ok(removed)
    }
}

pub(super) fn read_id(row: &rusqlite::Row<'_>, column: usize) -> Result<NonZeroU64> {
    row.get_ref(column)?
        .as_str()
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(error)))?
        .parse()
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(error)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_unblock_rolls_back_if_a_delete_fails() -> HistoryResult<()> {
        let store = HistoryStore::open(":memory:")?;
        let first = NonZeroU64::MIN;
        let second = first.saturating_add(1);
        let other = second.saturating_add(1);
        let selected = BTreeSet::from([first, second]);
        let blocked = BTreeSet::from([first, second, other]);
        store.import_blocked_authors(&blocked)?;
        store.connection.execute_batch(
            "CREATE TRIGGER refuse_unblock BEFORE DELETE ON blocked_comment_authors
             WHEN old.uid = '2' BEGIN SELECT RAISE(ABORT, 'test failure'); END;",
        )?;

        assert!(store.unblock_authors(&selected).is_err());
        let blocked_authors = || -> HistoryResult<BTreeSet<_>> {
            Ok(store.blocked_authors()?.into_iter().map(|author| author.uid).collect())
        };
        assert_eq!(blocked_authors()?, blocked);

        store.connection.execute_batch("DROP TRIGGER refuse_unblock;")?;
        assert_eq!(store.unblock_authors(&selected)?, 2);
        assert_eq!(blocked_authors()?, BTreeSet::from([other]));
        Ok(())
    }

    #[test]
    fn unordered_blocked_queries_match_blocked_authors() -> HistoryResult<()> {
        let store = HistoryStore::open(":memory:")?;
        assert!(store.blocked_author_uids()?.is_empty());
        assert!(store.blocked_creators()?.is_empty());
        let first = NonZeroU64::MIN;
        let second = first.saturating_add(1);
        let third = second.saturating_add(1);
        store.block_author(first, "甲")?;
        store.block_author(second, "")?;
        store.import_blocked_authors(&BTreeSet::from([first, third]))?;

        let uids = store.blocked_author_uids()?;
        assert_eq!(uids, HashSet::from([first, second, third]));
        let creators = store.blocked_creators()?;
        let expected: BlockedCreators = store
            .blocked_authors()?
            .into_iter()
            .map(|author| (author.uid, author.label()))
            .collect();
        assert_eq!(creators, expected);
        assert_eq!(creators.get(&first).map(String::as_str), Some("甲 · UID 1"));
        assert_eq!(creators.get(&second).map(String::as_str), Some("UID 2"));
        assert_eq!(creators.get(&third).map(String::as_str), Some("UID 3"));
        Ok(())
    }
}
