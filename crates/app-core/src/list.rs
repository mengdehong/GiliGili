use crate::{Episode, RequestError, links::LinkTarget};
use crate::{history::History as HistoryRepository, links::VideoId};
use chrono::{DateTime, Utc};
use http::HeaderValue;
use media_core::playlist::Order;
use std::{
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum List<'a> {
    WatchLater(WatchLaterQuery),
    History(Option<&'a HistoryCategory>),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WatchLaterQuery {
    pub filter: WatchLaterFilter,
    pub order: AddedOrder,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WatchLaterFilter {
    #[default]
    All,
    Unfinished,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AddedOrder {
    #[default]
    Newest,
    Oldest,
}

#[derive(Clone, Copy)]
pub enum WatchLaterCleanup {
    Invalid,
    Completed,
    All,
}

#[derive(Clone, Copy)]
pub enum WatchLaterTransfer {
    Copy,
    Move,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HistoryCategory {
    pub kind: String,
    pub name: String,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct HistoryKey {
    pub business: String,
    pub kid: NonZeroU64,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ListKey {
    WatchLater(NonZeroU64),
    History(HistoryKey),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Progress {
    Completed,
    Elapsed(Duration),
}

impl Progress {
    pub fn start(self) -> Duration {
        match self {
            Self::Completed => Duration::ZERO,
            Self::Elapsed(time) => time,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Cursor {
    Page(NonZeroU32),
    History(HistoryPosition),
}

pub struct ListPage {
    pub items: Vec<ListItem>,
    pub next: Option<Cursor>,
    pub categories: Option<Vec<HistoryCategory>>,
}

pub struct ListItem {
    pub title: String,
    pub subtitle: String,
    pub owner_id: Option<NonZeroU64>,
    pub cover: Option<String>,
    pub target: Option<LinkTarget>,
    pub key: Option<ListKey>,
    pub progress: Option<Progress>,
    pub duration: Option<Duration>,
    pub viewed_at: Option<DateTime<Utc>>,
    pub queueable: bool,
}

impl ListItem {
    pub fn into_queued_episode(self) -> Option<Episode> {
        if self.queueable
            && let Some(LinkTarget::Video(link)) = self.target
        {
            return Some(Episode {
                link,
                title: self.title,
                duration: self.duration,
            });
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct HistoryPosition {
    pub item_id: u64,
    pub viewed_at: NonZeroU64,
}

pub trait Library {
    fn content_list(
        &self,
        list: List<'_>,
        keyword: &str,
        cursor: Option<&Cursor>,
        cookie: &HeaderValue,
    ) -> Result<ListPage, RequestError>;

    fn history_paused(&self, cookie: &HeaderValue) -> Result<bool, RequestError>;

    fn set_history_paused(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        paused: bool,
    ) -> Result<(), RequestError>;

    fn delete_history(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        keys: &[HistoryKey],
    ) -> Result<(), RequestError>;

    fn clear_history(&self, cookie: &HeaderValue, csrf: &str) -> Result<(), RequestError>;

    fn delete_watch_later(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        aids: &[NonZeroU64],
    ) -> Result<(), RequestError>;

    fn clear_watch_later(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        cleanup: WatchLaterCleanup,
    ) -> Result<(), RequestError>;

    fn transfer_watch_later(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        aids: &[NonZeroU64],
        destination: NonZeroU64,
        transfer: WatchLaterTransfer,
        uid: NonZeroU64,
    ) -> Result<(), RequestError>;
}

#[derive(Clone, Copy)]
pub struct PlaylistStart {
    pub index: usize,
    pub order: Order,
    pub from_beginning: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ListAction {
    All,
    Continue,
    Reverse,
}

impl ListAction {
    pub fn start(
        self,
        entries: &[Episode],
        selected: Option<usize>,
        reverse_from_first: bool,
        history: Option<&dyn HistoryRepository>,
    ) -> Option<PlaylistStart> {
        let last = entries.len().checked_sub(1)?;
        let recent = || {
            let history = history?;
            entries
                .iter()
                .enumerate()
                .filter_map(|(index, episode)| {
                    let VideoId::Bv(bvid) = &episode.link.id else {
                        return None;
                    };
                    let (recency, point) = history.resume_with_recency(bvid).ok()??;
                    episode
                        .link
                        .part
                        .is_none_or(|part| part == point.part)
                        .then_some((recency, episode.link.part.is_some(), index))
                })
                .max_by_key(|&(recency, exact_part, _)| (recency, exact_part))
                .map(|(_, _, index)| index)
        };
        let (index, order, from_beginning) = match self {
            Self::All => (0, Order::Forward, true),
            Self::Continue => recent()
                .map(|index| (index, Order::Forward, false))
                .unwrap_or((0, Order::Forward, true)),
            Self::Reverse if reverse_from_first => (last, Order::Reverse, true),
            Self::Reverse => selected
                .or_else(recent)
                .map(|index| (index, Order::Reverse, false))
                .unwrap_or((last, Order::Reverse, true)),
        };
        Some(PlaylistStart {
            index,
            order,
            from_beginning,
        })
    }
}
