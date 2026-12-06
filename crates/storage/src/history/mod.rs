mod backup;
mod comments;
mod messages;
mod options;
mod playback;
mod search;
mod watched;

use std::path::Path;

pub use backup::{HistoryPreferences, LocalBlacklist, SearchHistory, SentCommentHistory};
use rusqlite::Result;
use rusqlite::{Connection, TransactionBehavior};

pub struct HistoryStore {
    connection: Connection,
}

impl HistoryStore {
    pub const FILENAME: &str = "history.sqlite3";

    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut connection = Connection::open(path)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute_batch(search::SCHEMA)?;
        playback::migrate(&transaction)?;
        transaction.execute_batch(options::SCHEMA)?;
        transaction.execute_batch(comments::SCHEMA)?;
        transaction.execute_batch(messages::SCHEMA)?;
        transaction.execute_batch(watched::SCHEMA)?;
        transaction.commit()?;
        Ok(Self { connection })
    }
}

impl app_core::history::History for HistoryStore {}
