//! Account-bound, read-only library pages. Call on the client's read worker.
use std::{
    fmt,
    num::{NonZeroU32, NonZeroU64},
};

use app_core::{
    Application, RequestError,
    accounts::{AccountReader, AccountScope, AccountSelection, Identity, PlaybackAccount, Purpose},
    favorites::{
        FavoriteCategory, FavoritePage, FavoriteScope, SubscriptionId, SubscriptionPage,
        default_folder,
    },
    list::{AddedOrder, List, WatchLaterFilter, WatchLaterQuery},
    pgc_browse::BrowseKind,
};
use serde::{Deserialize, Serialize};

use crate::catalog::{Card, Target};

const MAX_PAGES: u16 = 256;

pub use app_core::favorites::FavoriteOrder as Sort;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub account: NonZeroU64,
    pub id: SubscriptionId,
    pub order: Sort,
    pub reverse: bool,
    pub keyword: String,
    pub search_all: Option<NonZeroU64>,
}

impl Collection {
    pub fn new(account: NonZeroU64, id: SubscriptionId) -> Self {
        Self {
            account,
            id,
            order: Sort::Added,
            reverse: matches!(id, SubscriptionId::Season(_)),
            keyword: String::new(),
            search_all: None,
        }
    }

    fn from_folder(
        account: NonZeroU64,
        folder: Option<FolderKey>,
        id: NonZeroU64,
        keyword: &str,
        order: Sort,
    ) -> Self {
        Self {
            order,
            keyword: keyword.into(),
            search_all: (folder.is_none() && !keyword.is_empty()).then_some(id),
            ..Self::new(account, SubscriptionId::Folder(id))
        }
    }

    pub fn season(&self) -> bool {
        matches!(self.id, SubscriptionId::Season(_))
    }

    fn source(&self) -> SubscriptionId {
        self.search_all.map_or(self.id, SubscriptionId::Folder)
    }

    pub fn reversed(&self) -> bool {
        self.reverse && !(self.season() && self.search_all.is_some())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderKey {
    pub account: NonZeroU64,
    pub id: NonZeroU64,
}

impl fmt::Debug for FolderKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LibraryFolder")
    }
}

#[derive(Clone)]
pub struct Folder {
    pub key: FolderKey,
    pub is_default: bool,
    pub title: String,
    pub cover: Option<String>,
    pub count: u64,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Query {
    Collection(Collection),
    Category(FavoriteCategory),
    WatchLater {
        unfinished: bool,
        oldest: bool,
        keyword: String,
    },
    History {
        keyword: String,
    },
    Favorites {
        folder: Option<FolderKey>,
        order: Sort,
        keyword: String,
    },
}

impl Default for Query {
    fn default() -> Self {
        Self::WatchLater {
            unfinished: false,
            oldest: false,
            keyword: String::new(),
        }
    }
}

impl Query {
    pub fn favorites(&self) -> bool {
        matches!(
            self,
            Self::Collection(_) | Self::Category(_) | Self::Favorites { .. }
        )
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Collection(c) if c.search_all.is_some() => "全部收藏",
            Self::Collection(c) if c.season() => "合集",
            Self::Collection(_) => "收藏夹",
            Self::Category(category) => match category {
                FavoriteCategory::Pgc(BrowseKind::Anime, _) => "追番",
                FavoriteCategory::Pgc(BrowseKind::Film, _) => "追剧",
                FavoriteCategory::Articles => "专栏",
                FavoriteCategory::Notes(_) => "笔记",
                FavoriteCategory::Topics => "话题",
                FavoriteCategory::Courses => "课堂",
            },
            Self::WatchLater { .. } => "稍后再看",
            Self::History { .. } => "云端历史",
            Self::Favorites {
                folder: None,
                keyword,
                ..
            } if keyword.is_empty() => "默认收藏夹",
            Self::Favorites { folder: None, .. } => "全部收藏",
            Self::Favorites { .. } => "收藏夹",
        }
    }
    pub fn keyword(&self) -> &str {
        match self {
            Self::Category(_) => "",
            Self::Collection(c) => &c.keyword,
            Self::WatchLater { keyword, .. }
            | Self::History { keyword }
            | Self::Favorites { keyword, .. } => keyword,
        }
    }
    pub fn with_keyword(mut self, value: &str) -> Self {
        let text: String = value
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(128)
            .collect();
        match &mut self {
            Self::Category(_) => {}
            Self::Collection(c) => {
                if text.is_empty() {
                    c.search_all = None;
                }
                c.keyword = text;
            }
            Self::WatchLater { keyword, .. }
            | Self::History { keyword }
            | Self::Favorites { keyword, .. } => *keyword = text,
        }
        self
    }
    pub fn purpose(&self) -> Purpose {
        match self {
            Self::History { .. } => Purpose::History,
            _ => Purpose::Main,
        }
    }
    fn list(&self) -> Option<List<'static>> {
        match self {
            Self::WatchLater {
                unfinished, oldest, ..
            } => Some(List::WatchLater(WatchLaterQuery {
                filter: if *unfinished {
                    WatchLaterFilter::Unfinished
                } else {
                    WatchLaterFilter::All
                },
                order: if *oldest {
                    AddedOrder::Oldest
                } else {
                    AddedOrder::Newest
                },
            })),
            Self::History { .. } => Some(List::History(None)),
            Self::Favorites { .. } | Self::Collection(_) | Self::Category(_) => None,
        }
    }
}

impl fmt::Debug for Query {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Position {
    Category(NonZeroU32),
    List(app_core::list::Cursor),
    Favorite {
        page: NonZeroU32,
        media_id: NonZeroU64,
    },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    account: NonZeroU64,
    query: Query,
    position: Position,
    pages: u16,
}

impl Cursor {
    pub fn favorite_page(&self) -> Option<NonZeroU32> {
        match self.position {
            Position::Favorite { page, .. } => Some(page),
            _ => None,
        }
    }

    pub fn rewind_favorite_page(&mut self, remaining_items: usize) -> Option<NonZeroU32> {
        let Position::Favorite { page, .. } = &mut self.position else {
            return None;
        };
        let compensated =
            u32::try_from((remaining_items as u64) / app_core::favorites::PAGE_SIZE + 1)
                .ok()
                .and_then(NonZeroU32::new)
                .unwrap_or(NonZeroU32::MIN);
        if compensated < *page {
            let previous = *page;
            *page = compensated;
            Some(previous)
        } else {
            None
        }
    }
}

impl fmt::Debug for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LibraryCursor")
    }
}

pub type ResourceIds = std::collections::HashMap<String, app_core::favorites::ResourceId>;

pub struct Page {
    pub resources: ResourceIds,
    pub account: NonZeroU64,
    pub items: Vec<Card>,
    pub next: Option<Cursor>,
}

struct Account {
    uid: NonZeroU64,
    source: PlaybackAccount,
    csrf: Option<String>,
}

fn sign_in() -> RequestError {
    RequestError::SignIn("请先登录此内容库使用的账号。".into())
}

fn changed() -> RequestError {
    RequestError::Unavailable("账号或筛选条件已变更，请重新打开内容库。".into())
}

fn account(accounts: &dyn AccountReader, purpose: Purpose) -> Result<Account, RequestError> {
    let selected = AccountSelection::read(accounts, purpose, AccountScope::SavedOnly)
        .map_err(|_| RequestError::Retryable("无法读取内容库账号。".into()))?;
    let Identity::Saved(uid) = selected.identity else {
        return Err(sign_in());
    };
    let session = selected
        .session
        .filter(|s| s.account().mid == uid)
        .ok_or_else(sign_in)?;
    Ok(Account {
        uid,
        csrf: session.csrf().map(str::to_owned),
        source: PlaybackAccount::from_session(Some(session), selected.buvid),
    })
}

fn capture(app: &Application, purpose: Purpose) -> Result<Account, RequestError> {
    let accounts = app
        .accounts()
        .map_err(|_| RequestError::Retryable("无法读取内容库账号。".into()))?;
    account(accounts.as_ref(), purpose)
}

fn check(app: &Application, purpose: Purpose, expected: &Account) -> Result<(), RequestError> {
    let now = capture(app, purpose)?;
    if now.uid == expected.uid && now.source == expected.source {
        Ok(())
    } else {
        Err(changed())
    }
}

fn cursor_valid(cursor: &Cursor, query: &Query, account: NonZeroU64) -> bool {
    if cursor.account != account
        || cursor.query != *query
        || cursor.pages == 0
        || cursor.pages >= MAX_PAGES
    {
        return false;
    }
    match (&cursor.position, query) {
        (Position::Category(page), Query::Category(_)) => page.get() == u32::from(cursor.pages) + 1,
        (Position::Favorite { page, media_id }, Query::Collection(c)) => {
            let (SubscriptionId::Folder(id) | SubscriptionId::Season(id)) = c.source();
            *media_id == id && (c.reversed() || page.get() == u32::from(cursor.pages) + 1)
        }
        (Position::Favorite { page, media_id }, Query::Favorites { folder, .. }) => {
            folder.is_none_or(|key| key.id == *media_id)
                && page.get() >= 2
                && page.get() <= u32::from(MAX_PAGES)
        }
        (Position::List(app_core::list::Cursor::Page(page)), Query::WatchLater { .. }) => {
            page.get() >= 2 && page.get() <= u32::from(MAX_PAGES)
        }
        (Position::List(app_core::list::Cursor::Page(page)), Query::History { keyword })
            if !keyword.is_empty() =>
        {
            page.get() >= 2 && page.get() <= u32::from(MAX_PAGES)
        }
        (Position::List(app_core::list::Cursor::History(_)), Query::History { keyword }) => {
            keyword.is_empty()
        }
        _ => false,
    }
}

pub fn directory(
    app: &Application,
) -> Result<(NonZeroU64, Vec<app_core::favorites::Folder>), RequestError> {
    let account = capture(app, Purpose::Main)?;
    let cookie = account.source.cookie.as_ref().ok_or_else(sign_in)?;
    let folders = app
        .favorites()
        .owned_favorite_folders(account.uid, cookie)?;
    check(app, Purpose::Main, &account)?;
    Ok((account.uid, folders))
}

pub fn folders(app: &Application) -> Result<Vec<Folder>, RequestError> {
    let account = capture(app, Purpose::Main)?;
    let cookie = account.source.cookie.as_ref().ok_or_else(sign_in)?;
    let result = app.favorites().favorite_folders(account.uid, cookie)?;
    check(app, Purpose::Main, &account)?;
    let default = default_folder(&result).map(|folder| folder.id);
    Ok(result
        .into_iter()
        .map(|folder| Folder {
            is_default: Some(folder.id) == default,
            key: FolderKey {
                account: account.uid,
                id: folder.id,
            },
            title: folder.title,
            cover: folder.cover,
            count: folder.media_count,
        })
        .collect())
}

fn validate(
    query: &Query,
    cursor: Option<&Cursor>,
    account: NonZeroU64,
) -> Result<(), RequestError> {
    if cursor.is_some_and(|cursor| !cursor_valid(cursor, query, account)) {
        return Err(changed());
    }
    if let Query::Collection(c) = query
        && (c.account != account || c.search_all.is_some() && c.keyword.is_empty())
    {
        return Err(changed());
    }
    if let Query::Favorites {
        folder: Some(folder),
        ..
    } = query
        && folder.account != account
    {
        return Err(changed());
    }
    // Keep one normalized keyword in the request and cursor. Publicly constructed
    // queries with oversized or non-normalized input must go through with_keyword.
    if query.clone().with_keyword(query.keyword()) != *query {
        return Err(RequestError::Unavailable(
            "搜索词过长或含有无效字符。".into(),
        ));
    }
    Ok(())
}

pub fn subscriptions(
    app: &Application,
    uid: NonZeroU64,
    page: NonZeroU32,
) -> Result<SubscriptionPage, RequestError> {
    let account = capture(app, Purpose::Main)?;
    if account.uid != uid {
        return Err(changed());
    }
    let data = app.favorites().favorite_subscriptions(
        uid,
        u64::from(page.get()),
        account.source.cookie.as_ref().ok_or_else(sign_in)?,
    )?;
    check(app, Purpose::Main, &account)?;
    Ok(data)
}

fn resources(
    collection: &Collection,
    before: Option<NonZeroU32>,
    ids: &mut ResourceIds,
    fetch: impl Fn(u64) -> Result<FavoritePage, RequestError>,
) -> Result<(Vec<Card>, Option<Position>), RequestError> {
    let reverse = collection.reversed();
    let (number, mut raw) = if before.is_none() && reverse {
        FavoritePage::fetch_end(
            !collection.season() && !collection.keyword.is_empty(),
            fetch,
        )?
    } else {
        let page = u64::from(before.unwrap_or(NonZeroU32::MIN).get());
        (page, fetch(page)?)
    };
    let (SubscriptionId::Folder(media_id) | SubscriptionId::Season(media_id)) = collection.source();
    let next = if raw.complete() || raw.items.is_empty() {
        None
    } else if reverse {
        number.checked_sub(1).filter(|n| *n > 0)
    } else {
        number.checked_add(1).filter(|_| raw.has_more)
    }
    .map(|n| {
        let page = u32::try_from(n)
            .ok()
            .and_then(NonZeroU32::new)
            .ok_or_else(|| RequestError::Retryable("无效的收藏页码".into()))?;
        Ok::<_, RequestError>(Position::Favorite { page, media_id })
    })
    .transpose()?;
    if reverse {
        raw.items.reverse();
    }
    if matches!(collection.source(), SubscriptionId::Season(_)) && !collection.keyword.is_empty() {
        let term = collection.keyword.to_lowercase();
        raw.items
            .retain(|item| item.title.to_lowercase().contains(&term));
    }
    let items = raw
        .items
        .into_iter()
        .filter_map(|item| {
            let target = Target::from_link(item.target?)?;
            if let Some(id) = item.id
                && !collection.season()
                && collection.search_all.is_none()
            {
                ids.entry(target.key()).or_insert(id);
            }
            Some(Card {
                target,
                title: item.title,
                owner: item.subtitle,
                cover: item.cover,
                duration: item.duration,
                views: item.views,
                document: None,
                post: None,
                published: None,
                owner_id: item.owner_id,
                danmaku: None,
                history_key: None,
                progress: None,
                badge: None,
            })
        })
        .collect();
    Ok((items, next))
}

fn entry_card(item: app_core::favorites::FavoriteEntry) -> Option<Card> {
    let target = item
        .link
        .and_then(Target::from_link)
        .or_else(|| match item.action? {
            app_core::favorites::FavoriteEntryTarget::Course(id) => Some(Target::Course(id)),
            app_core::favorites::FavoriteEntryTarget::Note { id, .. } => Some(Target::Note(id)),
            _ => None,
        })?;
    Some(Card {
        target,
        title: item.title,
        owner: item.subtitle,
        cover: item.cover,
        duration: None,
        views: None,
        document: None,
        post: None,
        published: None,
        owner_id: None,
        danmaku: None,
        history_key: None,
        progress: None,
        badge: None,
    })
}

pub fn page(
    app: &Application,
    query: &Query,
    cursor: Option<&Cursor>,
) -> Result<Page, RequestError> {
    let account = capture(app, query.purpose())?;
    validate(query, cursor, account.uid)?;
    let cookie = account.source.cookie.as_ref().ok_or_else(sign_in)?;
    let mut ids = ResourceIds::new();
    let (items, position) = if let Some(list) = query.list() {
        let before = cursor.and_then(|cursor| match &cursor.position {
            Position::List(position) => Some(position),
            _ => None,
        });
        let raw = app
            .library()
            .content_list(list, query.keyword(), before, cookie)?;
        let next = raw
            .next
            .filter(|next| Some(next) != before)
            .map(Position::List);
        let items = raw.items.into_iter().filter_map(list_card).collect();
        (items, next)
    } else if let Query::Category(category) = query {
        let number = match cursor.map(|c| &c.position) {
            None => NonZeroU32::MIN,
            Some(Position::Category(page)) => *page,
            _ => return Err(changed()),
        };
        let raw = app.favorite_categories().favorite_entries(
            *category,
            u64::from(number.get()),
            account.uid,
            cookie,
            account.csrf.as_deref(),
        )?;
        let next = number
            .checked_add(1)
            .filter(|_| raw.has_more && !raw.items.is_empty())
            .map(Position::Category);
        (raw.items.into_iter().filter_map(entry_card).collect(), next)
    } else {
        let before = cursor.and_then(|c| match c.position {
            Position::Favorite { page, media_id } => Some((page, media_id)),
            _ => None,
        });
        let collection = match query {
            Query::Collection(c) => c.clone(),
            Query::Favorites {
                folder,
                order,
                keyword,
            } => {
                let id = match (before, folder) {
                    (Some((_, id)), _) => id,
                    (None, Some(key)) => key.id,
                    (None, None) => {
                        let folders = app.favorites().favorite_folders(account.uid, cookie)?;
                        check(app, query.purpose(), &account)?;
                        let Some(default) = default_folder(&folders) else {
                            return Ok(Page {
                                resources: ids,
                                account: account.uid,
                                items: Vec::new(),
                                next: None,
                            });
                        };
                        default.id
                    }
                };
                Collection::from_folder(account.uid, *folder, id, keyword, *order)
            }
            _ => return Err(changed()),
        };
        resources(
            &collection,
            before.map(|(page, _)| page),
            &mut ids,
            |page| match collection.source() {
                SubscriptionId::Season(id) => {
                    app.favorites()
                        .subscribed_season_page(id, page, Some(cookie))
                }
                SubscriptionId::Folder(id) => app.favorites().favorite_page(
                    if collection.search_all.is_some() {
                        FavoriteScope::All(id)
                    } else {
                        FavoriteScope::Folder(id)
                    },
                    &collection.keyword,
                    collection.order,
                    page,
                    Some(cookie),
                ),
            },
        )?
    };
    check(app, query.purpose(), &account)?;
    let pages = cursor.map_or(1, |cursor| cursor.pages + 1);
    Ok(Page {
        resources: ids,
        account: account.uid,
        items,
        next: position
            .filter(|_| pages < MAX_PAGES)
            .map(|position| Cursor {
                account: account.uid,
                query: query.clone(),
                position,
                pages,
            }),
    })
}

fn list_card(item: app_core::list::ListItem) -> Option<Card> {
    Some(Card {
        target: Target::from_link(item.target?)?,
        title: item.title,
        owner: item.subtitle,
        cover: item.cover,
        duration: item.duration,
        views: None,
        document: None,
        post: None,
        published: None,
        owner_id: None,
        danmaku: None,
        history_key: None,
        progress: item.progress,
        badge: item.viewed_at.map(|at| {
            ui_model::format::history_viewed(
                at.with_timezone(&chrono::Local),
                chrono::Local::now().date_naive(),
                true,
            )
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::accounts::{Account as Profile, Buvid, Cookies, LoginMethod, Session};
    use std::cell::Cell;

    struct Accounts {
        selected: Identity,
        session: Option<Session>,
        reads: Cell<usize>,
    }
    impl AccountReader for Accounts {
        fn selected(&self, _: Purpose) -> Result<Identity, String> {
            Ok(self.selected)
        }
        fn session(&self, _: NonZeroU64) -> Result<Option<Session>, String> {
            self.reads.set(self.reads.get() + 1);
            Ok(self.session.clone())
        }
        fn buvid(&self, _: Identity) -> Result<Option<Buvid>, String> {
            Ok(None)
        }
    }

    #[test]
    fn guest_and_removed_sessions_never_authorize_a_remote_read() {
        let mut accounts = Accounts {
            selected: Identity::Guest,
            session: None,
            reads: Cell::new(0),
        };
        assert!(matches!(
            account(&accounts, Purpose::Main),
            Err(RequestError::SignIn(_))
        ));
        assert_eq!(accounts.reads.get(), 0);
        accounts.selected = Identity::Saved(NonZeroU64::MIN);
        assert!(matches!(
            account(&accounts, Purpose::History),
            Err(RequestError::SignIn(_))
        ));
        accounts.session = Some(Session::new(
            Profile {
                mid: NonZeroU64::new(2).unwrap(),
                name: "合成".into(),
                method: LoginMethod::Cookie,
            },
            Cookies::parse("SESSDATA=synthetic; bili_jct=test").unwrap(),
            None,
        ));
        assert!(matches!(
            account(&accounts, Purpose::Main),
            Err(RequestError::SignIn(_))
        ));
    }

    #[test]
    fn cursors_cannot_cross_accounts_queries_or_remote_list_types() {
        let query = Query::default().with_keyword("合成");
        let mut cursor = Cursor {
            account: NonZeroU64::MIN,
            query: query.clone(),
            position: Position::List(app_core::list::Cursor::Page(NonZeroU32::new(2).unwrap())),
            pages: 1,
        };
        assert!(cursor_valid(&cursor, &query, NonZeroU64::MIN));
        assert!(!cursor_valid(
            &cursor,
            &query.clone().with_keyword("另一种"),
            NonZeroU64::MIN
        ));
        assert!(!cursor_valid(&cursor, &query, NonZeroU64::new(2).unwrap()));
        cursor.position = Position::List(app_core::list::Cursor::Local(NonZeroU64::MIN));
        assert!(!cursor_valid(&cursor, &query, NonZeroU64::MIN));
        assert_eq!(format!("{cursor:?}"), "LibraryCursor");
    }

    #[test]
    fn only_a_nonempty_search_can_span_folders() {
        let account = NonZeroU64::MIN;
        let id = NonZeroU64::new(88).unwrap();
        let scope = |folder, term| {
            Collection::from_folder(account, folder, id, term, Sort::Added).search_all
        };
        assert_eq!(scope(None, ""), None);
        assert_eq!(scope(None, "rust"), Some(id));
        assert_eq!(scope(Some(FolderKey { account, id }), "rust"), None);
    }

    #[test]
    fn collection_search_all_uses_the_default_then_restores_the_season() {
        let uid = NonZeroU64::MIN;
        let season = SubscriptionId::Season(4.try_into().unwrap());
        let mut c = Collection::new(uid, season);
        let default = NonZeroU64::new(5).unwrap();
        c.keyword = "rust".into();
        c.search_all = Some(default);
        assert_eq!(c.source(), SubscriptionId::Folder(default));
        assert!(!c.reversed());
        let query = Query::Collection(c);
        assert!(validate(&query, None, default).is_err());
        let Query::Collection(c) = query.with_keyword(" ") else {
            unreachable!()
        };
        assert_eq!(c.source(), season);
        assert!(c.reversed());
    }

    #[test]
    fn descending_favorites_start_at_the_tail_and_include_page_one() {
        let uid = NonZeroU64::MIN;
        let mut c = Collection::new(uid, SubscriptionId::Folder(uid));
        c.reverse = true;
        let fetch = |page: u64| {
            let range = (page - 1) * 20 + 1..=(page * 20).min(43);
            Ok(FavoritePage {
                complete: false,
                total: Some(43),
                has_more: page < 3,
                info: None,
                items: range
                    .map(|id| app_core::favorites::FavoriteResource {
                        owner_id: Some(uid),
                        id: Some(app_core::favorites::ResourceId::video(
                            NonZeroU64::new(id).unwrap(),
                        )),
                        title: id.to_string(),
                        subtitle: "作者".into(),
                        cover: None,
                        target: Some(app_core::links::LinkTarget::Video(
                            app_core::links::VideoLink {
                                id: app_core::links::VideoId::Av(NonZeroU64::new(id).unwrap()),
                                part: None,
                                start: None,
                            },
                        )),
                        duration: None,
                        added_at: None,
                        views: None,
                    })
                    .collect(),
            })
        };
        let mut before = None;
        let mut titles = vec![];
        let mut ids = ResourceIds::new();
        for i in 1..=3 {
            let (items, next) = resources(&c, before, &mut ids, fetch).unwrap();
            assert!(
                items
                    .iter()
                    .all(|card| ids[&card.target.key()].id.to_string() == card.title)
            );
            assert!(items.iter().all(|item| item.owner_id == Some(uid)));
            titles.extend(items.into_iter().map(|item| item.title));
            before = next.map(|position| {
                let Position::Favorite { page, .. } = position else {
                    unreachable!()
                };
                let query = Query::Collection(c.clone());
                let cursor = Cursor {
                    account: uid,
                    query: query.clone(),
                    position,
                    pages: i,
                };
                assert!(validate(&query, Some(&cursor), uid).is_ok());
                page
            });
        }
        assert!(before.is_none());
        assert_eq!(
            titles,
            (1..=43).rev().map(|n| n.to_string()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn first_folder_read_requires_the_account_that_supplied_its_key() {
        let alice = NonZeroU64::MIN;
        let bob = NonZeroU64::new(2).unwrap();
        let query = Query::Favorites {
            folder: Some(FolderKey {
                account: alice,
                id: NonZeroU64::new(88).unwrap(),
            }),
            order: Sort::Added,
            keyword: String::new(),
        };
        assert!(validate(&query, None, alice).is_ok());
        assert!(validate(&query, None, bob).is_err());
        assert_eq!(query.purpose(), Purpose::Main);
        assert_eq!(
            Query::History {
                keyword: String::new()
            }
            .purpose(),
            Purpose::History
        );
        assert_eq!(Query::default().purpose(), Purpose::Main);
    }

    #[test]
    fn history_search_and_recent_history_use_distinct_cursor_protocols() {
        let search = Query::History {
            keyword: "合成".into(),
        };
        let mut cursor = Cursor {
            account: NonZeroU64::MIN,
            query: search.clone(),
            position: Position::List(app_core::list::Cursor::Page(NonZeroU32::new(2).unwrap())),
            pages: 1,
        };
        assert!(validate(&search, Some(&cursor), NonZeroU64::MIN).is_ok());
        cursor.pages = MAX_PAGES;
        assert!(validate(&search, Some(&cursor), NonZeroU64::MIN).is_err());
        cursor.pages = 1;
        cursor.query = Query::History {
            keyword: String::new(),
        };
        assert!(validate(&cursor.query, Some(&cursor), NonZeroU64::MIN).is_err());
        cursor.position = Position::List(app_core::list::Cursor::History(
            app_core::list::HistoryPosition {
                item_id: 1,
                viewed_at: NonZeroU64::MIN,
                business: Some(app_core::list::HistoryBusiness::Video),
            },
        ));
        assert!(validate(&cursor.query, Some(&cursor), NonZeroU64::MIN).is_ok());
    }

    #[test]
    fn favorite_cursor_rewinds_page_after_in_place_removal() {
        let uid = NonZeroU64::MIN;
        let folder = NonZeroU64::new(9).unwrap();
        let query = Query::Collection(Collection::new(uid, SubscriptionId::Folder(folder)));
        let mut cursor = Cursor {
            account: uid,
            query,
            position: Position::Favorite {
                page: NonZeroU32::new(4).unwrap(),
                media_id: folder,
            },
            pages: 3,
        };
        assert_eq!(cursor.rewind_favorite_page(60), None);
        assert_eq!(cursor.favorite_page(), NonZeroU32::new(4));

        assert_eq!(cursor.rewind_favorite_page(59), NonZeroU32::new(4));
        assert_eq!(cursor.favorite_page(), NonZeroU32::new(3));

        assert_eq!(cursor.rewind_favorite_page(19), NonZeroU32::new(3));
        assert_eq!(cursor.favorite_page(), NonZeroU32::new(1));
    }
}
