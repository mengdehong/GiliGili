mod backup;
mod comments;
mod messages;
mod options;
mod playback;
mod search;
mod watched;

use std::{borrow::Cow, path::Path, time::Duration};

use app_core::accounts::Identity;

pub use backup::{MediaMetadata, HistoryPreferences, LocalBlacklist, SearchHistory, SentCommentHistory};
use rusqlite::Result;
use rusqlite::{Connection, TransactionBehavior};

const ANONYMOUS_ACCOUNT: &str = "0";
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const SCHEMA_VERSION: u32 = 1;

fn account_uid(identity: Identity) -> Cow<'static, str> {
    match identity {
        Identity::Guest => Cow::Borrowed(ANONYMOUS_ACCOUNT),
        Identity::Saved(uid) => Cow::Owned(uid.to_string()),
    }
}

pub struct HistoryStore {
    connection: Connection,
}

impl HistoryStore {
    pub const FILENAME: &str = "history.sqlite3";

    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        let connection = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        Ok(Self { connection })
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        connection.execute_batch("PRAGMA synchronous = NORMAL;")?;
        let journal_mode: String =
            connection.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
        if !journal_mode.eq_ignore_ascii_case("wal") {
            connection.execute_batch("PRAGMA journal_mode = WAL;")?;
        }
        let version: u32 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version < SCHEMA_VERSION {
            let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let current: u32 = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
            if current < SCHEMA_VERSION {
                transaction.execute_batch(search::SCHEMA)?;
                playback::migrate(&transaction)?;
                transaction.execute_batch(options::SCHEMA)?;
                transaction.execute_batch(comments::SCHEMA)?;
                transaction.execute_batch(messages::SCHEMA)?;
                transaction.execute_batch(watched::SCHEMA)?;
                transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            transaction.commit()?;
        }
        Ok(Self { connection })
    }
}

impl app_core::history::History for HistoryStore {}
