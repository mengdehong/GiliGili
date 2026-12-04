use crate::{links::Bvid, messages::ConversationId};
use media_core::playback::{PlayerOptions, SEEK_SECONDS};
use std::collections::{BTreeSet, HashSet};
use std::{
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PlaybackSettings {
    pub double_click_seek: bool,
    pub seek_seconds: i32,
}

impl Default for PlaybackSettings {
    fn default() -> Self {
        Self {
            double_click_seek: false,
            seek_seconds: SEEK_SECONDS,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResumePoint {
    pub cid: NonZeroU64,
    pub part: NonZeroU32,
    pub position: Duration,
}

#[derive(Clone, Copy, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchHint {
    Suggestions,
    Hot,
    Discovery,
    Default,
}

impl SearchHint {
    pub const ALL: [Self; 4] = [Self::Suggestions, Self::Hot, Self::Discovery, Self::Default];
}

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
    name: String,
}

impl BlockedAuthor {
    pub fn new(uid: NonZeroU64, name: String) -> Self {
        Self { uid, name }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn label(&self) -> String {
        if self.name.is_empty() {
            format!("UID {}", self.uid)
        } else {
            format!("{} · UID {}", self.name, self.uid)
        }
    }
}

pub type HistoryResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub trait CommentHistory {
    fn record_sent_comment(&self, account: NonZeroU64, entry: &SentComment) -> HistoryResult<()>;
    fn sent_comments(&self, account: NonZeroU64, offset: u32) -> HistoryResult<Vec<SentComment>>;
    fn blocked_authors(&self) -> HistoryResult<Vec<BlockedAuthor>>;
    fn block_author(&self, uid: NonZeroU64, name: &str) -> HistoryResult<()>;
    fn import_blocked_authors(&self, uids: &BTreeSet<NonZeroU64>) -> HistoryResult<usize>;
    fn unblock_author(&self, uid: NonZeroU64) -> HistoryResult<()>;
}

pub trait PlayerPreferences {
    fn player_options(&self) -> HistoryResult<PlayerOptions>;
    fn set_player_options(&self, options: &PlayerOptions) -> HistoryResult<()>;
}

pub trait PlaybackHistory {
    fn playback_settings(&self) -> HistoryResult<PlaybackSettings>;
    fn set_playback_settings(&self, settings: PlaybackSettings) -> HistoryResult<()>;
    fn resume(&self, bvid: &Bvid) -> HistoryResult<Option<ResumePoint>>;
    fn resume_with_recency(&self, bvid: &Bvid) -> HistoryResult<Option<(i64, ResumePoint)>>;
    fn save_resume(&self, bvid: &Bvid, point: ResumePoint) -> HistoryResult<()>;
    fn clear_resume(&self, bvid: &Bvid, cid: NonZeroU64) -> HistoryResult<()>;
}

pub trait SearchRecords {
    fn search_history(&self, limit: u32) -> HistoryResult<Vec<String>>;
    fn record_search(&self, term: &str) -> HistoryResult<()>;
    fn remove_search(&self, term: &str) -> HistoryResult<()>;
    fn clear_search_history(&self) -> HistoryResult<()>;
    fn search_recording_enabled(&self) -> HistoryResult<bool>;
    fn set_search_recording_enabled(&self, enabled: bool) -> HistoryResult<()>;
    fn search_hint_visible(&self, hint: SearchHint) -> HistoryResult<bool>;
    fn set_search_hint_visible(&self, hint: SearchHint, visible: bool) -> HistoryResult<()>;
    fn search_blocked_users(&self) -> HistoryResult<Vec<NonZeroU64>>;
    fn set_search_user_blocked(&self, uid: NonZeroU64, blocked: bool) -> HistoryResult<()>;
}

pub trait MessageHistory {
    fn deleted_messages(
        &self,
        account: NonZeroU64,
        conversation: ConversationId,
    ) -> HistoryResult<HashSet<NonZeroU64>>;

    fn delete_message(
        &self,
        account: NonZeroU64,
        conversation: ConversationId,
        key: NonZeroU64,
    ) -> HistoryResult<()>;
}

pub trait History:
    CommentHistory + PlayerPreferences + PlaybackHistory + SearchRecords + MessageHistory
{
}
