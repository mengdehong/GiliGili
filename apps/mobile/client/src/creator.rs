//! Space navigation and paging share the desktop's account-bound SpaceSession.
//! A cursor is scoped to the reader, section, owner and search term.
use std::{fmt, num::NonZeroU64};

use crate::catalog::{self, Card, Page, Target};
use app_core::{
    Application, RequestError,
    accounts::{AccountReader, Identity, Purpose},
    article::ArticleSource,
    links::{PageLink, SpaceLink, SpaceSection},
    space::content::{ContentItem, ContentKind, Cursor, ItemTarget},
};
use serde::{Deserialize, Serialize};
use url::Url;

pub use app_core::space::content::{CollectionId, Profile};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shelf {
    Videos,
    Collections,
    Articles,
    Posts,
    Books,
    Favorites,
    Subscriptions,
    Series,
    List(CollectionId),
    RecentCoins,
    RecentLikes,
}

impl Shelf {
    pub const MAIN: [Self; 4] = [Self::Videos, Self::Collections, Self::Articles, Self::Posts];
    pub const EXTRA: [Self; 4] = [
        Self::Books,
        Self::Favorites,
        Self::Subscriptions,
        Self::Series,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Videos => "视频",
            Self::RecentCoins => "最近投币",
            Self::RecentLikes => "最近点赞",
            Self::Collections => "合集",
            Self::Articles => "图文",
            Self::Posts => "动态",
            Self::Books => "文集",
            Self::Favorites => "收藏夹",
            Self::Subscriptions => "订阅",
            Self::Series => "追番",
            Self::List(CollectionId::Series(_) | CollectionId::Season(_)) => "合集与列表",
            Self::List(CollectionId::Article(_)) => "专栏文集",
            Self::List(CollectionId::Favorite(_)) => "收藏夹",
            Self::List(CollectionId::SubscribedSeason(_)) => "订阅合集",
        }
    }

    pub fn parent(self) -> Self {
        match self {
            Self::List(CollectionId::Article(_)) => Self::Books,
            Self::List(CollectionId::Favorite(_)) => Self::Favorites,
            Self::List(CollectionId::SubscribedSeason(_)) => Self::Subscriptions,
            Self::List(_) => Self::Collections,
            item => item,
        }
    }

    pub fn index(self) -> usize {
        Self::MAIN
            .iter()
            .position(|&s| s == self.parent())
            .unwrap_or(Self::MAIN.len())
    }

    pub fn searchable(self) -> bool {
        matches!(self, Self::Videos | Self::Articles | Self::Posts)
    }

    pub fn playable(self) -> bool {
        matches!(
            self,
            Self::Videos
                | Self::List(
                    CollectionId::Season(_)
                        | CollectionId::Series(_)
                        | CollectionId::Favorite(_)
                        | CollectionId::SubscribedSeason(_)
                )
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub uid: NonZeroU64,
    pub shelf: Shelf,
}
impl From<NonZeroU64> for Location {
    fn from(uid: NonZeroU64) -> Self {
        Self {
            uid,
            shelf: Shelf::Videos,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Query {
    pub at: Location,
    pub caption: String,
    pub keyword: String,
}

impl From<Location> for Query {
    fn from(at: Location) -> Self {
        Self {
            at,
            caption: String::new(),
            keyword: String::new(),
        }
    }
}

impl Query {
    pub fn title(&self) -> String {
        if !self.keyword.is_empty() {
            return format!("{}内搜索  ·  {}", self.at.shelf.label(), self.keyword);
        }
        if matches!(
            self.at.shelf,
            Shelf::List(_) | Shelf::RecentCoins | Shelf::RecentLikes
        ) {
            if !self.caption.is_empty() {
                self.caption.clone()
            } else {
                self.at.shelf.label().to_owned()
            }
        } else {
            "UP 主空间".into()
        }
    }
    pub fn search(&self, value: &str) -> Self {
        let mut query = self.clone();
        if self.at.shelf.searchable() {
            query.keyword = value
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(80)
                .collect();
        }
        query
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Position {
    reader: Option<NonZeroU64>,
    at: Location,
    keyword: String,
    cursor: Cursor,
}

impl fmt::Debug for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CreatorPosition")
    }
}

impl Position {
    fn validate(&self, query: &Query, reader: Option<NonZeroU64>) -> Result<&Cursor, RequestError> {
        if self.reader != reader || self.at != query.at || self.keyword != query.keyword {
            return Err(RequestError::Unavailable(
                "空间分页位置已改变，请刷新后再试。".into(),
            ));
        }
        validate_cursor(Some(&self.cursor))?;
        Ok(&self.cursor)
    }
}

pub fn direct(input: &str) -> Option<Location> {
    let input = input.trim();
    if input
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("uid:"))
    {
        let number = input[4..].trim();
        return (!number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| number.parse::<NonZeroU64>().ok().map(Location::from))
            .flatten();
    }
    let url = if input.starts_with("space.bilibili.com/") {
        Url::parse(&format!("https://{input}")).ok()?
    } else {
        Url::parse(input).ok()?
    };
    if let Some(PageLink::SpaceCollection { uid, id }) = PageLink::from_url(&url) {
        return Some(Location {
            uid,
            shelf: Shelf::List(id),
        });
    }
    let link = SpaceLink::from_url(&url)?;
    let shelf = match link.section {
        SpaceSection::Videos | SpaceSection::Home => Shelf::Videos,
        SpaceSection::Collections => Shelf::Collections,
        SpaceSection::Articles => Shelf::Articles,
        SpaceSection::Dynamics => Shelf::Posts,
        SpaceSection::Favorites => Shelf::Favorites,
        SpaceSection::Bangumi => Shelf::Series,
        SpaceSection::Courses => return None,
    };
    Some(Location {
        uid: link.uid,
        shelf,
    })
}

fn verify_reader(
    accounts: &dyn AccountReader,
    expected: Option<NonZeroU64>,
) -> Result<(), RequestError> {
    let current = accounts
        .selected(Purpose::Main)
        .map_err(|_| RequestError::Retryable("无法读取空间访问身份。".into()))?;
    if current != expected.map_or(Identity::Guest, Identity::Saved) {
        return Err(RequestError::Unavailable(
            "空间访问账号已变更，请重新打开作品页。".into(),
        ));
    }
    Ok(())
}

fn block_error(_: impl std::fmt::Display) -> RequestError {
    RequestError::Retryable("无法访问本机屏蔽名单，请重试。".into())
}

pub fn blocked(app: &Application) -> Result<app_core::history::BlockedCreators, RequestError> {
    app.history()
        .map_err(block_error)?
        .blocked_creators()
        .map_err(block_error)
}

pub fn hide(app: &Application, uid: NonZeroU64, name: &str) -> Result<(), RequestError> {
    let name = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect::<String>();
    app.history()
        .map_err(block_error)?
        .block_author(uid, &name)
        .map_err(block_error)
}

pub fn unhide(app: &Application, uid: NonZeroU64) -> Result<(), RequestError> {
    app.history()
        .map_err(block_error)?
        .unblock_author(uid)
        .map_err(block_error)
}

pub fn profile(app: &Application, uid: NonZeroU64) -> Result<Profile, RequestError> {
    let space = app.space_client()?;
    let profile = space.profile(uid)?;
    let accounts = app
        .accounts()
        .map_err(|_| RequestError::Retryable("无法读取空间访问身份。".into()))?;
    verify_reader(accounts.as_ref(), space.uid())?;
    Ok(profile)
}

fn validate_cursor(cursor: Option<&Cursor>) -> Result<(), RequestError> {
    if cursor.is_some_and(|cursor| {
        cursor.page == 0
            || cursor.page == u64::MAX
            || cursor.offset.as_ref().is_some_and(|s| s.len() > 8192)
    }) {
        return Err(RequestError::Unavailable(
            "投稿分页位置无效，请重新打开作品页。".into(),
        ));
    }
    Ok(())
}

pub(crate) fn card(owner: Location, item: ContentItem) -> Option<Card> {
    let target = match item.target {
        ItemTarget::Link(link) => Target::from_link(link),
        ItemTarget::Collection(id) => Some(Target::Creator(Location {
            uid: owner.uid,
            shelf: Shelf::List(id),
        })),
        ItemTarget::None => None,
    }
    .or_else(|| {
        item.article_id
            .map(|id| Target::Reading(ArticleSource::Read(id).into()))
    })?;
    let target = match target {
        Target::Reading(source) if owner.shelf == Shelf::Posts => Target::Reading(source.as_post()),
        other => other,
    };
    let badge = match target {
        Target::Creator(location) => Some(location.shelf.label()),
        Target::Reading(_) if owner.shelf == Shelf::Posts => Some("动态"),
        Target::Reading(_) => Some("图文"),
        Target::Series(_) => Some("番剧"),
        Target::Live(_) => Some("直播"),
        _ => None,
    }
    .map(str::to_owned);
    let metadata = item.video_metadata;
    let date = metadata.as_ref().and_then(|v| v.published_at).map(|v| {
        v.with_timezone(&chrono::Local)
            .format("%Y-%m-%d")
            .to_string()
    });
    let author = date
        .or_else(|| metadata.as_ref()?.creator.clone())
        .unwrap_or_else(|| item.description.chars().take(128).collect());
    let title = if item.title.trim().is_empty() {
        owner.shelf.label().to_owned()
    } else {
        item.title
    };
    Some(Card {
        target,
        title,
        owner: author,
        cover: item.image,
        views: metadata.as_ref().and_then(|v| v.views),
        duration: metadata.as_ref().and_then(|v| v.duration),
        document: None,
        post: None,
        published: None,
        owner_id: None,
        danmaku: None,
        history_key: None,
        progress: None,
        badge,
    })
}

pub fn page(
    app: &Application,
    query: &Query,
    cursor: Option<&Position>,
) -> Result<Page, RequestError> {
    filtered_page(app, query, cursor, &Default::default())
}

pub(crate) fn filtered_page(
    app: &Application,
    query: &Query,
    cursor: Option<&Position>,
    filters: &app_core::dynamics::Filters,
) -> Result<Page, RequestError> {
    let space = app.space_client()?;
    let reader = space.uid();
    let cursor = cursor
        .map(|position| position.validate(query, reader))
        .transpose()?;
    let Location { uid, shelf } = query.at;
    let get = |kind| space.content(uid, kind, &query.keyword, cursor);
    let result = match shelf {
        Shelf::RecentCoins | Shelf::RecentLikes if reader != Some(uid) => {
            return Err(RequestError::Unavailable("主账号已变更".into()));
        }
        Shelf::RecentCoins => get(ContentKind::RecentCoins),
        Shelf::RecentLikes => get(ContentKind::RecentLikes),
        Shelf::Videos => get(ContentKind::Videos),
        Shelf::Collections => get(ContentKind::Collections),
        Shelf::Articles => get(ContentKind::Articles),
        Shelf::Posts => {
            use app_core::dynamics::{FeedItem, Source};
            let page = cursor.map_or(1, |c| c.page);
            let dynamic = space.dynamic_posts(
                uid,
                &query.keyword,
                page,
                cursor.and_then(|c| c.offset.as_deref()),
                Source::User(uid),
            )?;
            let identity = reader.map_or(Identity::Guest, Identity::Saved);
            app.verify_reader(Purpose::Main, identity)?;
            let blocked = blocked(app)?;
            let items = dynamic
                .items
                .into_iter()
                .filter_map(|item| match item {
                    FeedItem::Post(mut post) => {
                        if !filters.allows(&post, &|id| blocked.contains_key(&id)) {
                            return None;
                        }
                        crate::social::apply_cards(filters, &mut post);
                        Some(crate::article::post_card(*post, identity, false))
                    }
                    FeedItem::Folded(_) => None,
                })
                .collect();
            let next = dynamic.next.map(|offset| Cursor::next(page, Some(offset)));
            return Ok(Page {
                items,
                next: next_position(query, reader, cursor, next),
            });
        }
        Shelf::Books => get(ContentKind::ArticleCollections),
        Shelf::Favorites => get(ContentKind::Favorites),
        Shelf::Subscriptions => get(ContentKind::FavoriteSubscriptions),
        Shelf::Series => get(ContentKind::Bangumi),
        Shelf::List(id) => space.collection(uid, id, cursor),
    }?;
    let accounts = app
        .accounts()
        .map_err(|_| RequestError::Retryable("无法读取空间访问身份。".into()))?;
    verify_reader(accounts.as_ref(), reader)?;
    let items = result
        .items
        .into_iter()
        .filter_map(|item| card(query.at, item))
        .collect();
    let next = next_position(query, reader, cursor, result.next);
    Ok(Page { items, next })
}

fn next_position(
    query: &Query,
    reader: Option<NonZeroU64>,
    cursor: Option<&Cursor>,
    next: Option<Cursor>,
) -> Option<catalog::Cursor> {
    next.filter(|p| {
        validate_cursor(Some(p)).is_ok()
            && p.page > cursor.map_or(1, |prev| prev.page)
            && p.page <= 1000
            && p.offset
                .as_ref()
                .is_none_or(|s| !s.is_empty() && cursor.and_then(|q| q.offset.as_ref()) != Some(s))
    })
    .map(|cursor| {
        catalog::Cursor::Uploads(Position {
            reader,
            at: query.at,
            keyword: query.keyword.clone(),
            cursor,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::accounts::{Buvid, Session};

    #[test]
    fn space_links_keep_the_creator_id_without_capturing_plain_numeric_searches() {
        for link in [
            "https://space.bilibili.com/42",
            "https://space.bilibili.com/42/video?from=share",
            "space.bilibili.com/42/",
            "uid:42",
        ] {
            assert_eq!(direct(link).unwrap().uid.get(), 42);
        }
        for link in [
            "42",
            "uid:0",
            "uid:+42",
            "https://space.bilibili.com/0",
            "https://space.bilibili.com.invalid/42",
            "https://user@space.bilibili.com/42",
            "https://www.bilibili.com/video/av42",
            "https://space.bilibili.com/42/unknown",
        ] {
            assert!(direct(link).is_none());
        }
    }

    #[test]
    fn valid_native_video_cursors_are_passed_through_and_overflowing_pages_are_rejected() {
        assert!(validate_cursor(None).is_ok());
        let mut cursor = Cursor::next(1, Some("opaque-next-position".into()));
        let original = cursor.clone();
        assert!(validate_cursor(Some(&cursor)).is_ok());
        assert_eq!(cursor, original);
        cursor.page = 0;
        assert!(validate_cursor(Some(&cursor)).is_err());
        cursor.page = u64::MAX;
        assert!(validate_cursor(Some(&cursor)).is_err());
    }

    #[test]
    fn scoped_positions_cannot_cross_a_creator_tab_query_or_reader() {
        let owner = NonZeroU64::MIN;
        let query = Query::from(Location::from(owner)).search(" abc ");
        let cursor = Position {
            reader: None,
            at: query.at,
            keyword: query.keyword.clone(),
            cursor: Cursor::next(1, None),
        };
        assert!(cursor.validate(&query, None).is_ok());
        assert!(cursor.validate(&query, Some(owner)).is_err());
        assert!(cursor.validate(&query.search("def"), None).is_err());
        let mut other = query.clone();
        other.at.shelf = Shelf::Posts;
        assert!(cursor.validate(&other, None).is_err());
        other.at.uid = NonZeroU64::new(2).unwrap();
        other.at.shelf = Shelf::Videos;
        assert!(cursor.validate(&other, None).is_err());
        assert_eq!(query.keyword, "abc");
        assert!(!format!("{cursor:?}").contains("abc"));
    }

    #[test]
    fn link_keeps_a_specific_collection_and_scope() {
        assert!(matches!(
            direct("https://space.bilibili.com/42/lists/3?type=series"),
            Some(Location {
                shelf: Shelf::List(CollectionId::Series(_)),
                ..
            })
        ));
        assert_eq!(
            direct("space.bilibili.com/42/article").unwrap().shelf,
            Shelf::Articles
        );
        assert_eq!(
            direct("space.bilibili.com/42/dynamic").unwrap().shelf,
            Shelf::Posts
        );
        assert_eq!(
            direct("space.bilibili.com/42/favlist").unwrap().shelf,
            Shelf::Favorites
        );
        assert!(direct("https://space.bilibili.com/42/cheese").is_none());
    }

    struct Reader(Identity);
    impl AccountReader for Reader {
        fn selected(&self, purpose: Purpose) -> Result<Identity, String> {
            assert_eq!(purpose, Purpose::Main);
            Ok(self.0)
        }
        fn session(&self, _: NonZeroU64) -> Result<Option<Session>, String> {
            Err("unexpected credential access".into())
        }
        fn buvid(&self, _: Identity) -> Result<Option<Buvid>, String> {
            Err("unexpected guest state access".into())
        }
    }

    #[test]
    fn late_creator_results_are_rejected_after_main_account_switch_without_decrypting_again() {
        let alice = NonZeroU64::MIN;
        let bob = NonZeroU64::new(2).unwrap();
        assert!(verify_reader(&Reader(Identity::Guest), None).is_ok());
        assert!(verify_reader(&Reader(Identity::Saved(alice)), Some(alice)).is_ok());
        assert!(verify_reader(&Reader(Identity::Guest), Some(alice)).is_err());
        assert!(verify_reader(&Reader(Identity::Saved(bob)), Some(alice)).is_err());
        assert!(verify_reader(&Reader(Identity::Saved(alice)), None).is_err());
    }
}
