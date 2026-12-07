use app_core::history::{
    CommentHistory, HistoryResult, PlaybackHistory, PlayerPreferences, SearchRecords,
};
use std::{
    collections::{BTreeSet, HashSet},
    num::NonZeroU64,
};

use app_core::history::{BlockedAuthor, PlaybackSettings, SearchHint, SentComment};
use media_core::playback::PlayerOptions;
use rusqlite::Result;
use serde::{Deserialize, Serialize};

use super::{HistoryStore, comments::read_id};

#[derive(Deserialize, Serialize)]
pub struct HistoryPreferences {
    playback: ArchivedPlaybackSettings,
    player: PlayerOptions,
    search_recording_enabled: bool,
    hidden_search_hints: BTreeSet<SearchHint>,
}

#[derive(Deserialize, Serialize)]
struct ArchivedPlaybackSettings {
    #[serde(skip_deserializing)]
    double_click_seek: bool,
    #[serde(flatten)]
    settings: PlaybackSettings,
}

impl From<PlaybackSettings> for ArchivedPlaybackSettings {
    fn from(settings: PlaybackSettings) -> Self {
        Self {
            double_click_seek: true,
            settings,
        }
    }
}

impl Default for HistoryPreferences {
    fn default() -> Self {
        Self {
            playback: PlaybackSettings::default().into(),
            player: PlayerOptions::default(),
            search_recording_enabled: true,
            hidden_search_hints: BTreeSet::new(),
        }
    }
}

impl HistoryPreferences {
    pub fn normalize(&mut self) -> Result<(), &'static str> {
        if !matches!(self.playback.settings.seek_seconds, 5 | 10 | 15) {
            return Err("无效的快进 / 快退时长。");
        }
        self.player.normalize();
        Ok(())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(try_from = "Vec<String>")]
pub struct SearchHistory(Vec<String>);

impl TryFrom<Vec<String>> for SearchHistory {
    type Error = &'static str;

    fn try_from(terms: Vec<String>) -> Result<Self, Self::Error> {
        let mut seen = HashSet::new();
        if terms
            .iter()
            .any(|term| term.is_empty() || term != term.trim() || !seen.insert(term))
        {
            return Err("搜索记录格式有误。");
        }
        Ok(Self(terms))
    }
}

#[derive(Deserialize, Serialize)]
#[serde(try_from = "Vec<ArchivedComment>")]
pub struct SentCommentHistory(Vec<ArchivedComment>);

#[derive(Deserialize, Serialize)]
struct ArchivedComment {
    account: NonZeroU64,
    comment: SentComment,
}

impl TryFrom<Vec<ArchivedComment>> for SentCommentHistory {
    type Error = &'static str;

    fn try_from(comments: Vec<ArchivedComment>) -> Result<Self, Self::Error> {
        let mut seen = HashSet::new();
        if comments.iter().any(|entry| {
            i64::try_from(entry.comment.created_at).is_err()
                || !seen.insert((entry.account, entry.comment.id))
        }) {
            return Err("历史评论格式有误。");
        }
        Ok(Self(comments))
    }
}

#[derive(Deserialize, Serialize)]
pub struct LocalBlacklist {
    blocked_authors: Vec<BlockedAuthor>,
    blocked_search_users: BTreeSet<NonZeroU64>,
}

impl HistoryStore {
    pub fn backup_preferences(&self) -> HistoryResult<HistoryPreferences> {
        let transaction = self.connection.unchecked_transaction()?;
        let mut hidden_search_hints = BTreeSet::new();
        for hint in SearchHint::ALL {
            if !self.search_hint_visible(hint)? {
                hidden_search_hints.insert(hint);
            }
        }
        let preferences = HistoryPreferences {
            playback: self.playback_settings()?.into(),
            player: self.player_options()?,
            search_recording_enabled: self.search_recording_enabled()?,
            hidden_search_hints,
        };
        transaction.commit()?;
        Ok(preferences)
    }

    pub fn backup_search_history(&self) -> Result<SearchHistory> {
        self.connection
            .prepare("SELECT term FROM search_history ORDER BY id DESC")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_>>()
            .map(SearchHistory)
    }

    pub fn backup_sent_comments(&self) -> Result<SentCommentHistory> {
        self.connection
            .prepare(
                "SELECT account, id, link, message, created_at FROM sent_comments
                 ORDER BY length(account), account, created_at DESC, length(id) DESC, id DESC",
            )?
            .query_map([], |row| {
                Ok(ArchivedComment {
                    account: read_id(row, 0)?,
                    comment: SentComment {
                        id: read_id(row, 1)?,
                        link: row.get(2)?,
                        message: row.get(3)?,
                        created_at: row.get(4)?,
                    },
                })
            })?
            .collect::<Result<_>>()
            .map(SentCommentHistory)
    }

    pub fn backup_blacklist(&self) -> HistoryResult<LocalBlacklist> {
        let transaction = self.connection.unchecked_transaction()?;
        let list = LocalBlacklist {
            blocked_authors: self.blocked_authors()?,
            blocked_search_users: self.search_blocked_users()?.into_iter().collect(),
        };
        transaction.commit()?;
        Ok(list)
    }

    pub fn restore_preferences(&self, preferences: &HistoryPreferences) -> HistoryResult<()> {
        let transaction = self.connection.unchecked_transaction()?;
        self.set_playback_settings(preferences.playback.settings)?;
        self.set_player_options(&preferences.player)?;
        self.set_search_recording_enabled(preferences.search_recording_enabled)?;
        for hint in SearchHint::ALL {
            self.set_search_hint_visible(hint, !preferences.hidden_search_hints.contains(&hint))?;
        }
        Ok(transaction.commit()?)
    }

    pub fn restore_search_history(&self, history: &SearchHistory) -> Result<()> {
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute("DELETE FROM search_history", [])?;
        {
            let mut insert =
                transaction.prepare("INSERT INTO search_history (term) VALUES (?1)")?;
            for term in history.0.iter().rev() {
                insert.execute([term])?;
            }
        }
        transaction.commit()
    }

    pub fn restore_sent_comments(&self, history: &SentCommentHistory) -> HistoryResult<()> {
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute("DELETE FROM sent_comments", [])?;
        for entry in &history.0 {
            self.record_sent_comment(entry.account, &entry.comment)?;
        }
        Ok(transaction.commit()?)
    }

    pub fn restore_blacklist(&self, list: &LocalBlacklist) -> HistoryResult<()> {
        let transaction = self.connection.unchecked_transaction()?;
        transaction.execute_batch(
            "DELETE FROM blocked_comment_authors; DELETE FROM search_blocked_users;",
        )?;
        for author in &list.blocked_authors {
            self.block_author(author.uid, author.name())?;
        }
        for &uid in &list.blocked_search_users {
            self.set_search_user_blocked(uid, true)?;
        }
        Ok(transaction.commit()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restoring_search_history_preserves_recency_with_recording_disabled() {
        let source = HistoryStore::open(":memory:").unwrap();
        for search in ["first", "second", "first"] {
            source.record_search(search).unwrap();
        }

        let target = HistoryStore::open(":memory:").unwrap();
        target.record_search("old").unwrap();
        target.set_search_recording_enabled(false).unwrap();
        let encoded = serde_json::to_vec(&source.backup_search_history().unwrap()).unwrap();
        let backup = serde_json::from_slice(&encoded).unwrap();
        target.restore_search_history(&backup).unwrap();
        assert_eq!(target.search_history(20).unwrap(), ["first", "second"]);
        assert!(!target.search_recording_enabled().unwrap());
    }
}
