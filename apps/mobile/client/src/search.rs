//! Route pasted Bilibili links locally before submitting a keyword. A shared
//! link may contain private query parameters and must never become history.
pub mod hints;

use std::num::NonZeroU32;

use app_core::{
    Application, RequestError,
    links::{LinkTarget, PageLink},
    pgc_browse::BrowseKind,
    search::{Category, Filters, PublishedRange, SearchItem, SearchKind},
};
use chrono::Local;

use crate::{
    catalog::{Card, Cursor, Page, Target},
    creator, live, series,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub term: String,
    pub category: Category,
    pub filters: Filters,
    pub recent_days: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Open(Target),
    Results(Query),
}

impl Query {
    pub fn category(mut self, category: Category) -> Self {
        if category != self.category {
            self.category = category;
            self.reset_filters();
        }
        self
    }

    pub fn reset_filters(&mut self) {
        self.filters = Filters::default();
        self.recent_days = None;
    }

    pub fn portrait(&self) -> bool {
        matches!(self.category, Category::Bangumi | Category::Film)
    }

    pub fn filtered(&self) -> bool {
        self.filters != Filters::default() || self.recent_days.is_some()
    }

    pub fn published(&mut self, days: Option<u64>) {
        self.filters.published =
            days.and_then(|days| PublishedRange::recent_local_days(Local::now(), days));
        self.recent_days = days.filter(|_| self.filters.published.is_some());
    }
}

fn unsupported() -> RequestError {
    RequestError::Unavailable(
        "暂不支持这个链接。请使用视频、番剧、影视、专栏、直播或空间地址。".into(),
    )
}

fn page_target(address: &str) -> Option<Target> {
    live::direct(address)
        .map(Target::Live)
        .or_else(|| creator::direct(address).map(Target::Creator))
        .or_else(|| {
            series::direct(address).and_then(|link| match url::Url::parse(address) {
                Ok(url) => Target::series_at(link, &url),
                Err(_) => Some(Target::Series(link)),
            })
        })
}

pub(crate) fn looks_like_url(value: &str) -> bool {
    value.contains("://")
        || value.split_whitespace().any(|part| {
            let part = part.to_ascii_lowercase();
            part.starts_with("//")
                || part.starts_with("www.")
                || part.starts_with("b23.tv/")
                || part.contains("bilibili.com/")
                || part.split_once('/').is_some_and(|(host, _)| {
                    host.contains('.')
                        && host
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
                })
        })
}

fn keyword(mut query: Query) -> Result<Destination, RequestError> {
    query.term = query.term.trim().to_owned();
    if query.term.is_empty() || query.term.chars().count() > 200 || looks_like_url(&query.term) {
        return Err(unsupported());
    }
    Ok(Destination::Results(query))
}

pub fn submit(app: &Application, query: Query) -> Result<Destination, RequestError> {
    let input = query.term.trim();
    if let Some(target) = page_target(input) {
        return Ok(Destination::Open(target));
    }
    let Some(mut destination) = LinkTarget::parse(input) else {
        return keyword(query);
    };
    if let LinkTarget::Short(link) = destination {
        destination = app.links().resolve_short_link(&link)?;
    }
    match destination {
        LinkTarget::Video(link) => Ok(Destination::Open(Target::Online(link))),
        LinkTarget::VideoComment(link, anchor) => {
            Ok(Destination::Open(Target::Comment(link, anchor)))
        }
        LinkTarget::Page(url) => {
            if let Some(PageLink::Search(term)) = PageLink::from_url(&url) {
                return keyword(Query { term, ..query });
            }
            Target::page(&url)
                .map(Destination::Open)
                .ok_or_else(unsupported)
        }
        LinkTarget::Short(_) => Err(unsupported()),
    }
}

fn card(item: SearchItem) -> Option<Card> {
    let published = match &item.kind {
        SearchKind::Video(video) => video.published.map(|date| date.timestamp()),
        _ => None,
    };
    let (target, owner, badge, duration, views) = match item.kind {
        SearchKind::Video(v) => {
            let LinkTarget::Video(link) = item.target else {
                return None;
            };
            (
                Target::Online(link),
                v.author.unwrap_or_default(),
                None,
                v.duration,
                v.views,
            )
        }
        SearchKind::Live(room) => {
            let badge = match room.is_live {
                Some(true) => "直播中",
                Some(false) => "未开播",
                None => "直播",
            };
            let owner = [room.author, room.category]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            (
                Target::Live(room.room),
                owner,
                Some(badge.into()),
                None,
                room.viewers,
            )
        }
        SearchKind::Season(season) => {
            let LinkTarget::Page(url) = item.target else {
                return None;
            };
            let target = series::direct(url.as_str())?;
            let text = season.kind.unwrap_or_else(|| match season.category {
                BrowseKind::Anime => "番剧".into(),
                BrowseKind::Film => "影视".into(),
            });
            let detail = [
                season.year.map(|v| v.to_string()),
                Some(text),
                season.score.map(|v| format!("{v:.1} 分")),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            (
                Target::series_at(target, &url)?,
                detail,
                season.episodes,
                None,
                None,
            )
        }
        SearchKind::User(user) => {
            let info = [
                user.followers
                    .map(|v| format!("{} 粉丝", ui_model::format::abbreviated_count(v))),
                user.videos
                    .map(|v| format!("{} 视频", ui_model::format::abbreviated_count(v))),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            (
                Target::Creator(item.uid?.into()),
                info,
                Some("UP 主".into()),
                None,
                None,
            )
        }
        SearchKind::Article { subtitle } => (
            Target::from_link(item.target)?,
            subtitle,
            Some("专栏".into()),
            None,
            None,
        ),
    };
    Some(Card {
        target,
        title: item.title,
        owner,
        badge,
        cover: item.cover,
        duration,
        views,
        document: None,
        post: None,
        published,
        owner_id: item.uid,
        danmaku: None,
        history_key: None,
        progress: None,
    })
}

pub fn results(app: &Application, query: &Query, number: NonZeroU32) -> Result<Page, RequestError> {
    results_with_bios(app, query, number, &mut Default::default())
}

pub type Bios = std::collections::HashMap<std::num::NonZeroU64, String>;

pub(crate) fn results_with_bios(
    app: &Application,
    query: &Query,
    number: NonZeroU32,
    bios: &mut Bios,
) -> Result<Page, RequestError> {
    let term = query.term.trim();
    if term.is_empty() || looks_like_url(term) || term.chars().count() > 200 {
        return Err(unsupported());
    }
    let cookie = app.search_cookie(false)?;
    let page = app
        .search()
        .search(term, query.category, query.filters, number, cookie.as_ref())?;
    let page = crate::blocks::filter_search(app, page)?;
    Ok(Page {
        items: page
            .items
            .into_iter()
            .filter_map(|mut item| {
                if let SearchKind::User(user) = &mut item.kind
                    && let Some(uid) = item.uid
                    && let Some(bio) = user.bio.take().filter(|s| !s.trim().is_empty())
                {
                    bios.insert(uid, bio);
                }
                card(item)
            })
            .collect(),
        next: if page.has_next {
            number.checked_add(1).map(Cursor::Page)
        } else {
            None
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::search::{ContentSort, SearchLive, VideoDuration};

    #[test]
    fn switching_verticals_clears_incompatible_source_filters() {
        let mut query = Query {
            term: "rust".into(),
            ..Default::default()
        };
        query.filters.order = Some(ContentSort::Favorites);
        query.filters.duration = Some(VideoDuration::OverSixtyMinutes);
        query.published(Some(30));
        assert!(query.filtered());
        let movies = query.category(Category::Film);
        assert!(movies.portrait());
        assert!(!movies.filtered());
        assert_eq!(movies.term, "rust");
    }

    #[test]
    fn a_url_is_not_keyword_or_search_history() {
        for value in [
            "https://example.invalid/signed?a=private",
            "copy https://example.invalid",
            "WWW.example.invalid",
            "//example.invalid",
            "example.invalid/a?b=c",
            " ",
        ] {
            assert!(
                keyword(Query {
                    term: value.into(),
                    ..Default::default()
                })
                .is_err()
            );
        }
        assert!(matches!(page_target("live:42"), Some(Target::Live(_))));
        assert!(matches!(
            page_target("https://space.bilibili.com/42"),
            Some(Target::Creator(_))
        ));
        assert!(matches!(page_target("ep42"), Some(Target::Series(_))));
        assert!(page_target("42").is_none());
    }

    #[test]
    fn mixed_results_keep_room_identity_and_do_not_advertise_offline_streams() {
        let room = SearchLive {
            room: 42.try_into().unwrap(),
            is_live: Some(false),
            viewers: Some(0),
            author: None,
            category: None,
        };
        let card = card(SearchItem {
            uid: None,
            title: "title".into(),
            cover: None,
            target: LinkTarget::parse("https://live.bilibili.com/42").unwrap(),
            kind: SearchKind::Live(room),
        })
        .unwrap();
        assert_eq!(card.target.key(), "live/42");
        assert_eq!(card.badge.as_deref(), Some("未开播"));
    }
}
