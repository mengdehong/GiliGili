//! Account-bound, read-only library pages. Call on the client's read worker.
use std::{
    fmt,
    num::{NonZeroU32, NonZeroU64},
};

use app_core::{
    Application, RequestError,
    accounts::{AccountReader, AccountScope, AccountSelection, Identity, PlaybackAccount, Purpose},
    favorites::{FavoriteOrder, FavoriteScope, default_folder},
    list::{AddedOrder, List, WatchLaterFilter, WatchLaterQuery},
};
use serde::{Deserialize, Serialize};

use crate::catalog::{Card, Target};

const MAX_PAGES: u16 = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sort {
    #[default]
    Added,
    Views,
    Published,
}

impl Sort {
    pub const ALL: [Self; 3] = [Self::Added, Self::Views, Self::Published];
    pub fn label(self) -> &'static str {
        self.core().label()
    }
    fn core(self) -> FavoriteOrder {
        match self {
            Self::Added => FavoriteOrder::Added,
            Self::Views => FavoriteOrder::Views,
            Self::Published => FavoriteOrder::Published,
        }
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
    pub fn label(&self) -> &'static str {
        match self {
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
            Self::WatchLater { keyword, .. }
            | Self::History { keyword }
            | Self::Favorites { keyword, .. } => keyword,
        }
    }
    pub fn with_keyword(mut self, value: &str) -> Self {
        let text = value
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(128)
            .collect();
        match &mut self {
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
            Self::Favorites { .. } => None,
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

impl fmt::Debug for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LibraryCursor")
    }
}

pub struct Page {
    pub account: NonZeroU64,
    pub items: Vec<Card>,
    pub next: Option<Cursor>,
}

struct Account {
    uid: NonZeroU64,
    source: PlaybackAccount,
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

fn favorite_scope(folder: Option<FolderKey>, keyword: &str, media_id: NonZeroU64) -> FavoriteScope {
    if folder.is_none() && !keyword.is_empty() {
        FavoriteScope::All(media_id)
    } else {
        FavoriteScope::Folder(media_id)
    }
}

pub fn page(
    app: &Application,
    query: &Query,
    cursor: Option<&Cursor>,
) -> Result<Page, RequestError> {
    let account = capture(app, query.purpose())?;
    validate(query, cursor, account.uid)?;
    let cookie = account.source.cookie.as_ref().ok_or_else(sign_in)?;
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
    } else if let Query::Favorites { folder, order, .. } = query {
        let (number, media_id) = match (cursor.map(|c| &c.position), folder) {
            (Some(Position::Favorite { page, media_id }), _) => (*page, *media_id),
            (Some(_), _) => return Err(changed()),
            (None, Some(key)) => (NonZeroU32::MIN, key.id),
            (None, None) => {
                let folders = app.favorites().favorite_folders(account.uid, cookie)?;
                check(app, query.purpose(), &account)?;
                let Some(default) = default_folder(&folders) else {
                    return Ok(Page {
                        account: account.uid,
                        items: Vec::new(),
                        next: None,
                    });
                };
                (NonZeroU32::MIN, default.id)
            }
        };
        let raw = app
            .favorites()
            .favorite_page(
                favorite_scope(*folder, query.keyword(), media_id),
                query.keyword(),
                order.core(),
                u64::from(number.get()),
                Some(cookie),
            )?
            .page(u64::from(number.get()));
        let next = number
            .checked_add(1)
            .filter(|_| raw.has_more)
            .map(|page| Position::Favorite { page, media_id });
        let items = raw
            .items
            .into_iter()
            .filter_map(|item| {
                Some(Card {
                    target: Target::from_link(item.target?)?,
                    title: item.title,
                    owner: item.subtitle,
                    cover: item.cover,
                    duration: item.duration,
                    views: item.views,
                    document: None,
                    post: None,
                    published: None,
                    owner_id: None,
                    danmaku: None,
                    history_key: None,
                    progress: None,
                    badge: None,
                })
            })
            .collect();
        (items, next)
    } else {
        return Err(changed());
    };
    check(app, query.purpose(), &account)?;
    let pages = cursor.map_or(1, |cursor| cursor.pages + 1);
    Ok(Page {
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
        badge: None,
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
        assert_eq!(favorite_scope(None, "", id), FavoriteScope::Folder(id));
        assert_eq!(favorite_scope(None, "rust", id), FavoriteScope::All(id));
        let key = FolderKey { account, id };
        assert_eq!(
            favorite_scope(Some(key), "rust", id),
            FavoriteScope::Folder(id)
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
}
