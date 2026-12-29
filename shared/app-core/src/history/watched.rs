use std::{num::NonZeroU64, time::SystemTime};

use crate::{accounts::Identity, links::Bvid, timeline::WatchedIntervals};

use super::HistoryResult;

#[derive(Clone, Eq, PartialEq)]
pub struct LocalFileVersion {
    pub path: String,
    pub byte_len: u64,
    pub modified: SystemTime,
}

#[derive(Clone, Eq, PartialEq)]
pub enum WatchedMedia {
    Part { bvid: Bvid, cid: NonZeroU64 },
    File(LocalFileVersion),
}

#[derive(Clone, Eq, PartialEq)]
pub struct WatchedKey {
    pub identity: Identity,
    pub media: WatchedMedia,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WatchedRevision(pub u64);

pub struct WatchedCoverage {
    pub revision: WatchedRevision,
    pub intervals: WatchedIntervals,
}

#[derive(Debug, Eq, PartialEq)]
pub enum WatchedSave {
    Saved,
    Cleared,
}

pub trait WatchedHistory {
    fn watched_coverage(&self, key: &WatchedKey) -> HistoryResult<WatchedCoverage>;

    fn merge_watched_coverage(
        &self,
        key: &WatchedKey,
        revision: WatchedRevision,
        intervals: &WatchedIntervals,
    ) -> HistoryResult<WatchedSave>;

    fn clear_watched_coverage(&self) -> HistoryResult<()>;
}
