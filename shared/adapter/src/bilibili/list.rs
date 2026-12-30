mod response;
pub(super) use response::progress;

use std::{
    collections::HashSet,
    num::{NonZeroU32, NonZeroU64},
    sync::Arc,
    time::Instant,
};

use app_core::list::{
    AddedOrder, Cursor, HistoryBusiness, HistoryCategory, HistoryKey, HistoryPosition, Library, List,
    ListPage, WatchLaterCleanup, WatchLaterFilter, WatchLaterQuery, WatchLaterTransfer,
};
use app_core::pgc_browse::PgcWatchPage;
use app_core::watch_sync::RecentWatchPage;
use http::HeaderValue;
use serde::de::DeserializeOwned;

use self::response::{History, WatchLater};
use super::{Api, PagedBatch, RequestError, SITE, collect_pages_parallel, http_error, network::HttpError};

const PAGE_SIZE: u64 = 20;

impl Api {
    fn watch_later_page(
        &self,
        query: WatchLaterQuery,
        keyword: &str,
        page: NonZeroU32,
        cookie: &HeaderValue,
    ) -> Result<ListPage, RequestError> {
        let data = self.watch_later_response(query, keyword, page, cookie)?;
        let next = next_page(page, data.has_more(page));
        Ok(ListPage { items: data.into_items(), next, categories: None })
    }

    fn watch_later_response(
        &self,
        query: WatchLaterQuery,
        keyword: &str,
        page: NonZeroU32,
        cookie: &HeaderValue,
    ) -> Result<WatchLater, RequestError> {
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
        self.list_get("/x/v2/history/toview/web", params, cookie)
    }

    fn history(
        &self,
        category: Option<&HistoryCategory>,
        position: Option<HistoryPosition>,
        cookie: &HeaderValue,
    ) -> Result<ListPage, RequestError> {
        let mut data = self.history_response(category_name(category), position, cookie, PAGE_SIZE)?;
        let next = data.next_after(position).map(Cursor::History);
        Ok(ListPage {
            categories: if category.is_none() && position.is_none() {
                data.take_categories()
            } else {
                None
            },
            items: data.into_items(),
            next,
        })
    }

    pub(super) fn recent_video_history(
        &self,
        after: Option<HistoryPosition>,
        cookie: &HeaderValue,
    ) -> Result<RecentWatchPage, RequestError> {
        let data = self.history_response("archive", after, cookie, PAGE_SIZE)?;
        Ok(RecentWatchPage {
            next: data.next_after(after),
            entries: data.into_watch_activity(),
        })
    }

    pub(super) fn season_watch_history(
        &self,
        after: Option<HistoryPosition>,
        cookie: &HeaderValue,
    ) -> Result<PgcWatchPage, RequestError> {
        let fetch = || {
            let data = self.history_response("archive", after, cookie, 30)?;
            Ok(PgcWatchPage {
                scanned: data.len(),
                next: data.next_after(after),
                items: data.into_pgc_watches(),
            })
        };
        let Some(position) = after else { return fetch() };
        let key = (super::cache::credential(Some(cookie)), self.transport.revision(), position);
        self.season_history.get(key, Instant::now, fetch)
    }

    fn history_response(
        &self,
        category: &str,
        position: Option<HistoryPosition>,
        cookie: &HeaderValue,
        page_size: u64,
    ) -> Result<History, RequestError> {
        self.list_get(
            "/x/web-interface/history/cursor",
            [
                ("type", category.into()),
                ("ps", page_size.to_string()),
                ("max", position.map_or(0, |position| position.item_id).to_string()),
                ("view_at", position.map_or(0, |position| position.viewed_at.get()).to_string()),
                (
                    "business",
                    match position.and_then(|position| position.business) {
                        Some(HistoryBusiness::Video) => "archive",
                        Some(HistoryBusiness::Season) => "pgc",
                        Some(HistoryBusiness::Live) => "live",
                        Some(HistoryBusiness::Article) => "article",
                        Some(HistoryBusiness::ArticleSeries) => "article-list",
                        None => "",
                    }
                    .into(),
                ),
            ],
            cookie,
        )
    }

    fn search_history(
        &self,
        category: Option<&HistoryCategory>,
        keyword: &str,
        page: NonZeroU32,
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
        Ok(ListPage { items: data.into_items(), next, categories: None })
    }

    fn fetch_watch_later_aids(
        &self,
        cookie: &HeaderValue,
    ) -> Result<Arc<HashSet<NonZeroU64>>, RequestError> {
        const CONCURRENCY: usize = 6;
        let aids = collect_pages_parallel(CONCURRENCY, PAGE_SIZE, |page| {
            let page = u32::try_from(page).ok().and_then(NonZeroU32::new).ok_or_else(|| {
                RequestError::InvalidResponse("哔哩哔哩返回的稍后再看页数超出范围。".into())
            })?;
            let data = self.watch_later_response(WatchLaterQuery::default(), "", page, cookie)?;
            let has_more = data.has_more(page);
            let total = data.count();
            let items = data.aids().collect();
            Ok(PagedBatch { items, has_more, total })
        })?;
        Ok(Arc::new(aids.into_iter().collect()))
    }

    fn list_get<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        params: impl IntoIterator<Item = (&'static str, String)>,
        cookie: &HeaderValue,
    ) -> Result<T, RequestError> {
        self.get_envelope(endpoint, SITE, params, Some(cookie))?.into_data()
    }
}

impl Library for Api {
    fn content_list(
        &self,
        list: List<'_>,
        keyword: &str,
        cursor: Option<&Cursor>,
        cookie: &HeaderValue,
    ) -> Result<ListPage, RequestError> {
        let keyword = keyword.trim();
        let page = match cursor {
            Some(Cursor::Page(page)) => *page,
            _ => NonZeroU32::MIN,
        };
        match list {
            List::WatchLater(query) => self.watch_later_page(query, keyword, page, cookie),
            List::History(category) if keyword.is_empty() => {
                let position = match cursor {
                    Some(Cursor::History(position)) => Some(*position),
                    _ => None,
                };
                self.history(category, position, cookie)
            }
            List::History(category) => self.search_history(category, keyword, page, cookie),
        }
    }

    fn history_paused(&self, cookie: &HeaderValue) -> Result<bool, RequestError> {
        self.list_get("/x/v2/history/shadow", [("jsonp", "jsonp".into())], cookie)
    }

    fn set_history_paused(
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

    fn delete_history(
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
        let result = self.web_post(
            "/x/v2/history/delete",
            cookie,
            csrf,
            [("kid", keys), ("jsonp", "jsonp".into())],
            [],
        );
        self.play_infos.clear();
        result
    }

    fn clear_history(&self, cookie: &HeaderValue, csrf: &str) -> Result<(), RequestError> {
        let result = self.web_post("/x/v2/history/clear", cookie, csrf, [("jsonp", "jsonp".into())], []);
        self.play_infos.clear();
        result
    }

    fn watch_later_contains(&self, cookie: &HeaderValue, aid: NonZeroU64) -> Result<bool, RequestError> {
        if app_core::network::ReadContext::current().cancelled() {
            return Err(http_error(HttpError::Cancelled));
        }
        let aids = self
            .watch_later_aids
            .get(Some(cookie), Instant::now, || self.fetch_watch_later_aids(cookie))?;
        Ok(aids.contains(&aid))
    }

    fn delete_watch_later(
        &self,
        cookie: &HeaderValue,
        csrf: &str,
        aids: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        let result = self.web_post(
            "/x/v2/history/toview/v2/dels",
            cookie,
            csrf,
            [("resources", watch_later_resources(aids))],
            [],
        );
        self.watch_later_aids.invalidate_cookie(Some(cookie));
        result
    }

    fn clear_watch_later(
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
        let result = self.web_post("/x/v2/history/toview/clear", cookie, csrf, field, []);
        self.watch_later_aids.invalidate_cookie(Some(cookie));
        result
    }

    fn transfer_watch_later(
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
        let result = self.web_post(endpoint, cookie, csrf, fields, []);
        if matches!(transfer, WatchLaterTransfer::Move) {
            self.watch_later_aids.invalidate_cookie(Some(cookie));
        }
        result
    }
}

fn next_page(page: NonZeroU32, has_more: bool) -> Option<Cursor> {
    page.checked_add(1).filter(|_| has_more).map(Cursor::Page)
}

fn category_name(category: Option<&HistoryCategory>) -> &str {
    category.map_or("all", |category| &category.kind)
}

fn watch_later_resources(aids: &[NonZeroU64]) -> String {
    aids.iter().map(NonZeroU64::to_string).collect::<Vec<_>>().join(",")
}
