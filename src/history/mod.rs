mod backup;
mod comments;
mod options;
mod playback;
mod search;
mod subtitles;

use std::path::Path;

pub use backup::{HistoryPreferences, LocalBlacklist, SearchHistory, SentCommentHistory};
pub use comments::{BlockedAuthor, SentComment};
pub use options::{
    DEFAULT_RATES, HoldRate, PictureFit, PlayerOptions, ProgressStyle, VideoOptions,
};
pub use playback::{PlaybackSettings, ResumePoint};
use rusqlite::{Connection, Result, TransactionBehavior};
pub use search::SearchHint;
pub use subtitles::{SubtitleOptions, SubtitlePolicy};

pub struct HistoryStore {
    connection: Connection,
}

impl HistoryStore {
    pub const FILENAME: &str = "history.sqlite3";

    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut connection = Connection::open(path)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute_batch(search::SCHEMA)?;
        transaction.execute_batch(playback::SCHEMA)?;
        transaction.execute_batch(options::SCHEMA)?;
        transaction.execute_batch(comments::SCHEMA)?;
        transaction.commit()?;
        Ok(Self { connection })
    }
}
