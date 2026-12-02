mod response;

use std::{num::NonZeroU64, time::Duration};

use serde::de::DeserializeOwned;
use ureq::http::HeaderValue;

use self::response::{History, HistoryPosition, WatchLater};
use super::links::LinkTarget;
use super::{Api, Episode, RequestError, SITE};

const PAGE_SIZE: u64 = 20;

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
    kind: String,
    pub name: String,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct HistoryKey {
    business: String,
    kid: NonZeroU64,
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

#[derive(Clone)]
pub struct Cursor(Position);

#[derive(Clone)]
enum Position {
    Page(u32),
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
    queueable: bool,
}

impl ListItem {
    pub fn into_queued_episode(self) -> Option<Episode> {
        if self.queueable
            && let Some(LinkTarget::Video(link)) = self.target
        {
            return Some(Episode {
                link,
                title: self.title,
            });
        }
        None
    }
}

impl Api {
    pub fn content_list(
        &self,
        list: List<'_>,
        keyword: &str,
        cursor: Option<&Cursor>,
        cookie: &HeaderValue,
    ) -> Result<ListPage, RequestError> {
        let keyword = keyword.trim();
        let page = match cursor {
            Some(Cursor(Position::Page(page))) => *page,
            _ => 1,
        };
        match list {
            List::WatchLater(query) => self.watch_later_page(query, keyword, page, cookie),
            List::History(category) if keyword.is_empty() => {
                let position = match cursor {
                    Some(Cursor(Position::History(position))) => *position,
                    _ => HistoryPosition::default(),
                };
                self.history(category, position, cookie)
            }
            List::History(category) => self.search_history(category, keyword, page, cookie),
        }
    }

    fn watch_later_page(
        &self,
        query: WatchLaterQuery,
        keyword: &str,
        page: u32,
        cookie: &HeaderValue,
    ) -> Result<ListPage, RequestError> {
        let viewed = match query.filter {
            WatchLaterFilter::All => "0",
            WatchLaterFilter::Unfinished => "2",
        };
        let asc = query.order == AddedOrder::Oldest;
        let params = self.sign_wbi_query(
            [
                ("pn", page.to_string()),
                ("ps", PAGE_SIZE.to_string()),
                ("viewed", viewed.into()),
                ("key", keyword.into()),
                ("asc", asc.to_string()),
                ("need_split", "true".into()),
                ("web_location", "333.881".into()),
            ],
            Some(cookie),
        )?;
        let data: WatchLater = self.list_get("/x/v2/history/toview/web", params, cookie)?;
        let has_more = data.list.as_ref().is_some_and(|rows| {
            !rows.is_empty()
                && data.count.map_or(rows.len() as u64 == PAGE_SIZE, |count| {
                    u64::from(page) * PAGE_SIZE < count
                })
        });
        Ok(ListPage {
            items: data.into_items(),
            next: next_page(page, has_more),
            categories: None,
        })
    }

    fn history(
        &self,
        category: Option<&HistoryCategory>,
        position: HistoryPosition,
        cookie: &HeaderValue,
    ) -> Result<ListPage, RequestError> {
        let mut data: History = self.list_get(
            "/x/web-interface/history/cursor",
            [
                ("type", category_name(category).into()),
                ("ps", PAGE_SIZE.to_string()),
                ("max", position.max.to_string()),
                ("view_at", position.view_at.to_string()),
            ],
            cookie,
        )?;
        let next = data
            .next_position()
            .filter(|next| next.view_at != 0 && *next != position)
            .map(|next| Cursor(Position::History(next)));
        Ok(ListPage {
            categories: if category.is_none() && position == HistoryPosition::default() {
                data.take_categories()
            } else {
                None
            },
            items: data.into_items(),
            next,
        })
    }

    fn search_history(
        &self,
        category: Option<&HistoryCategory>,
        keyword: &str,
        page: u32,
        cookie: &HeaderValue,
    ) -> Result<ListPage, RequestError> {
        let data: History = self.list_get(
            "/x/web-interface/history/search",
            [
                ("pn", page.to_string()),
                ("keyword", keyword.into()),
                ("business", category_name(category).into()),
            ],
            cookie,
        )?;
        let next = next_page(page, data.has_more());
        Ok(ListPage {
            items: data.into_items(),
            next,
            categories: None,
        })
    }

    pub fn history_paused(&self, cookie: &HeaderValue) -> Result<bool, RequestError> {
        self.list_get("/x/v2/history/shadow", [("jsonp", "jsonp".into())], cookie)
    }

    pub fn set_history_paused(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        paused: bool,
    ) -> Result<(), RequestError> {
        self.web_post(
            "/x/v2/history/shadow/set",
            cookie,
            csrf,
            [("switch", paused.to_string()), ("jsonp", "jsonp".into())],
            [],
        )
    }

    pub fn delete_history(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        keys: &[HistoryKey],
    ) -> Result<(), RequestError> {
        let keys = keys
            .iter()
            .map(|key| format!("{}_{}", key.business, key.kid))
            .collect::<Vec<_>>()
            .join(",");
        self.web_post(
            "/x/v2/history/delete",
            cookie,
            csrf,
            [("kid", keys), ("jsonp", "jsonp".into())],
            [],
        )
    }

    pub fn clear_history(&self, cookie: &HeaderValue, csrf: &str) -> Result<(), RequestError> {
        self.web_post(
            "/x/v2/history/clear",
            cookie,
            csrf,
            [("jsonp", "jsonp".into())],
            [],
        )
    }

    pub fn delete_watch_later(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        aids: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        self.web_post(
            "/x/v2/history/toview/v2/dels",
            cookie,
            csrf,
            [("resources", watch_later_resources(aids))],
            [],
        )
    }

    pub fn clear_watch_later(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        cleanup: WatchLaterCleanup,
    ) -> Result<(), RequestError> {
        let field = match cleanup {
            WatchLaterCleanup::Invalid => Some(("clean_type", "1".into())),
            WatchLaterCleanup::Completed => Some(("clean_type", "2".into())),
            WatchLaterCleanup::All => None,
        };
        self.web_post("/x/v2/history/toview/clear", cookie, csrf, field, [])
    }

    pub fn transfer_watch_later(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        aids: &[NonZeroU64],
        destination: NonZeroU64,
        transfer: WatchLaterTransfer,
        uid: NonZeroU64,
    ) -> Result<(), RequestError> {
        let mut fields = vec![
            ("tar_media_id", destination.to_string()),
            ("resources", watch_later_resources(aids)),
            ("platform", "web".into()),
        ];
        let endpoint = match transfer {
            WatchLaterTransfer::Copy => {
                fields.push(("mid", uid.to_string()));
                "/x/v2/history/toview/copy"
            }
            WatchLaterTransfer::Move => "/x/v2/history/toview/move",
        };
        self.web_post(endpoint, cookie, csrf, fields, [])
    }

    fn list_get<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        params: impl IntoIterator<Item = (&'static str, String)>,
        cookie: &HeaderValue,
    ) -> Result<T, RequestError> {
        self.get_envelope(endpoint, SITE, params, Some(cookie))?
            .into_data()
    }
}

fn next_page(page: u32, has_more: bool) -> Option<Cursor> {
    page.checked_add(1)
        .filter(|_| has_more)
        .map(|next| Cursor(Position::Page(next)))
}

fn category_name(category: Option<&HistoryCategory>) -> &str {
    category.map_or("all", |category| &category.kind)
}

fn watch_later_resources(aids: &[NonZeroU64]) -> String {
    aids.iter()
        .map(NonZeroU64::to_string)
        .collect::<Vec<_>>()
        .join(",")
}
