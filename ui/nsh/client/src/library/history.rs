use super::*;
use crate::catalog::{self, Loaded};
use app_core::{
    links::LinkTarget,
    list::{
        Cursor as SourceCursor, HistoryCategory, HistoryKey, HistoryKeys, ListPage, MergedHistory,
    },
};
use std::sync::Arc;

#[derive(Clone)]
pub struct HistoryPage {
    pub categories: Vec<HistoryFilter>,
    pub warning: Option<&'static str>,
    merged: MergedHistory,
    consumed: Vec<SourceCursor>,
    next: Option<Cursor>,
}

impl HistoryPage {
    pub fn deletion_keys(&self, keys: &[HistoryKey]) -> Option<HistoryKeys> {
        self.merged.deletion_keys(keys)
    }

    fn start(
        local: Option<Result<ListPage, RequestError>>,
        cloud: Result<ListPage, RequestError>,
        selected: HistoryFilter,
    ) -> Result<(Self, ListPage), RequestError> {
        let (local, cloud, warning) = match (local, cloud) {
            (None, cloud) => (empty(), cloud?, None),
            (Some(Ok(local)), Ok(cloud)) => (local, cloud, None),
            (Some(Ok(local)), Err(error)) => (local, empty(), Some(cloud_warning(&error))),
            (Some(Err(_)), Ok(cloud)) => (empty(), cloud, Some("本机记录加载失败")),
            (Some(Err(_)), Err(error)) => return Err(error),
        };
        let categories = categories(cloud.categories.as_deref(), selected);
        let (merged, page) = MergedHistory::start(local, cloud);
        Ok((
            Self {
                categories,
                warning,
                merged,
                consumed: Vec::new(),
                next: None,
            },
            page,
        ))
    }

    fn append(
        &mut self,
        cursor: &SourceCursor,
        result: Result<ListPage, RequestError>,
    ) -> Result<ListPage, RequestError> {
        let mut page = match result {
            Ok(page) => page,
            Err(error) if self.warning.is_none() => {
                let page = self.merged.append(cursor, empty());
                if page.items.is_empty() && page.next.is_none() {
                    return Err(error);
                }
                self.warning = Some(if matches!(cursor, SourceCursor::Local(_)) {
                    "本机记录加载失败"
                } else {
                    cloud_warning(&error)
                });
                return Ok(page);
            }
            Err(error) => return Err(error),
        };
        self.consumed.push(cursor.clone());
        page.next = page.next.filter(|n| !self.consumed.contains(n));
        Ok(self.merged.append(cursor, page))
    }
}

fn cloud_warning(error: &RequestError) -> &'static str {
    if error.needs_sign_in() {
        "请重新登录以查看云端记录"
    } else {
        "云端记录加载失败"
    }
}

fn empty() -> ListPage {
    ListPage {
        items: Vec::new(),
        categories: None,
        next: None,
    }
}

fn categories(server: Option<&[HistoryCategory]>, selected: HistoryFilter) -> Vec<HistoryFilter> {
    let mut options = match server {
        Some(categories) => {
            let mut options = vec![HistoryFilter::All];
            for category in categories {
                if let Some(filter) = HistoryFilter::from_kind(&category.kind)
                    && !options.contains(&filter)
                {
                    options.push(filter);
                }
            }
            options
        }
        None => HistoryFilter::ALL.to_vec(),
    };
    if !options.contains(&selected) {
        options.push(selected);
    }
    options
}

fn filter_local(mut page: ListPage, category: HistoryFilter) -> ListPage {
    page.items.retain(|item| match category {
        HistoryFilter::All => true,
        HistoryFilter::Video => matches!(item.target, Some(LinkTarget::Video(_))),
        HistoryFilter::Pgc => matches!(item.target, Some(LinkTarget::Page(_))),
        _ => false,
    });
    page
}

fn local_page(
    app: &Application,
    identity: Identity,
    keyword: &str,
    before: Option<NonZeroU64>,
    category: HistoryFilter,
) -> Result<ListPage, RequestError> {
    let page = app
        .history()
        .map_err(RequestError::Unavailable)?
        .local_history(identity, keyword, before)
        .map_err(|_| RequestError::Retryable("无法读取本机观看记录".into()))?;
    Ok(filter_local(page, category))
}

pub(crate) fn history_page(
    app: &Application,
    query: &Query,
    cursor: Option<&catalog::Cursor>,
    previous: Option<Arc<HistoryPage>>,
) -> Result<Loaded, RequestError> {
    history_page_with_mode(
        app,
        query,
        cursor,
        previous,
        app_core::snapshots::SnapshotLoad::Open,
    )
}

pub(crate) fn history_page_with_mode(
    app: &Application,
    query: &Query,
    cursor: Option<&catalog::Cursor>,
    previous: Option<Arc<HistoryPage>>,
    mode: app_core::snapshots::SnapshotLoad,
) -> Result<Loaded, RequestError> {
    let Query::History {
        merged,
        category,
        keyword,
    } = query
    else {
        return Err(changed());
    };
    let identity = crate::history::identity(app)?;
    let Identity::Saved(uid) = identity else {
        if !merged {
            return Err(sign_in());
        }
        if previous.is_some() {
            return Err(changed());
        }
        let (owner, page) = catalog::history(app, keyword, cursor)?;
        if owner != identity {
            return Err(changed());
        }
        return Ok(Loaded {
            identity: Some(owner),
            ..page.into()
        });
    };
    let cursor = match cursor {
        None => None,
        Some(catalog::Cursor::Library(cursor)) => Some(cursor),
        _ => return Err(changed()),
    };
    validate(query, cursor, uid)?;
    if previous
        .as_ref()
        .is_some_and(|p| p.next.is_none() || p.next.as_ref() != cursor)
        || cursor.is_some() && *merged && previous.is_none()
    {
        return Err(changed());
    }
    let local = |before| local_page(app, identity, keyword, before, *category);
    let cloud_stale = std::cell::Cell::new(false);
    let cloud = |before: Option<&SourceCursor>| {
        let account = capture(app, Purpose::History)?;
        if account.uid != uid {
            return Err(changed());
        }
        let cookie = account.source.cookie.as_ref().ok_or_else(sign_in)?;
        let category = category.category();
        let result = if before.is_none() {
            app.library_first_page(List::History(category.as_ref()), keyword, cookie, uid, mode)
                .map(|(page, is_stale)| {
                    cloud_stale.set(is_stale);
                    page
                })
        } else {
            app.library()
                .content_list(List::History(category.as_ref()), keyword, before, cookie)
        };
        check(app, Purpose::History, &account)?;
        result
    };
    let (state, page) = match (cursor, previous) {
        (
            Some(Cursor {
                position: Position::List(before),
                ..
            }),
            Some(previous),
        ) => {
            let next = match before {
                SourceCursor::Local(key) => local(Some(*key)),
                _ => cloud(Some(before)),
            };
            let mut state = Arc::unwrap_or_clone(previous);
            let page = state.append(before, next)?;
            (state, page)
        }
        (None, None) => {
            let include_local = *merged
                && matches!(
                    category,
                    HistoryFilter::All | HistoryFilter::Video | HistoryFilter::Pgc
                );
            HistoryPage::start(include_local.then(|| local(None)), cloud(None), *category)?
        }
        (
            Some(Cursor {
                position: Position::List(before),
                ..
            }),
            None,
        ) if !merged => HistoryPage::start(None, cloud(Some(before)), *category)?,
        _ => return Err(changed()),
    };
    finish(app, query, uid, cursor, state, page, cloud_stale.get())
}

pub(crate) fn cached_history(
    app: &Application,
    query: &Query,
) -> Result<Option<Loaded>, RequestError> {
    let Query::History {
        merged,
        category: HistoryFilter::All,
        keyword,
    } = query
    else {
        return Ok(None);
    };
    if !keyword.is_empty() {
        return Ok(None);
    }
    let identity = crate::history::identity(app)?;
    let Identity::Saved(uid) = identity else {
        if !merged {
            return Err(sign_in());
        }
        let (owner, page) = catalog::history(app, keyword, None)?;
        if identity != owner {
            return Err(changed());
        }
        return Ok(Some(Loaded {
            identity: Some(owner),
            ..page.into()
        }));
    };
    let (cached, stale) = app_core::snapshots::SnapshotLoad::Open
        .plan(|| app_core::snapshots::history(uid).read(app.snapshots()));
    let Some(cloud) = cached else { return Ok(None) };
    let account = capture(app, Purpose::History)?;
    if account.uid != uid {
        return Err(changed());
    }
    let local = merged.then(|| local_page(app, identity, "", None, HistoryFilter::All));
    let (state, page) = HistoryPage::start(local, Ok(cloud), HistoryFilter::All)?;
    check(app, Purpose::History, &account)?;
    finish(app, query, uid, None, state, page, stale).map(Some)
}

fn finish(
    app: &Application,
    query: &Query,
    uid: NonZeroU64,
    cursor: Option<&Cursor>,
    mut state: HistoryPage,
    page: ListPage,
    stale: bool,
) -> Result<Loaded, RequestError> {
    let identity = Identity::Saved(uid);
    if crate::history::identity(app)? != identity {
        return Err(changed());
    }
    let pages = cursor.map_or(1, |cursor| cursor.pages + 1);
    state.next = page
        .next
        .filter(|_| pages < MAX_PAGES)
        .map(|position| Cursor {
            account: uid,
            query: query.clone(),
            position: Position::List(position),
            pages,
        });
    let mut later = WatchLaterIds::new();
    let page = catalog::Page {
        items: page
            .items
            .into_iter()
            .filter_map(|item| list_card(item, &mut later))
            .collect(),
        next: state.next.clone().map(catalog::Cursor::Library),
    };
    Ok(Loaded {
        identity: Some(identity),
        history: Some(Arc::new(state)),
        stale,
        ..page.into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::list::{ListItem, ListKey};

    fn item(kid: u64, target: &str, at: i64) -> ListItem {
        ListItem {
            key: Some(ListKey::History(key(kid))),
            title: kid.to_string(),
            subtitle: String::new(),
            owner_id: None,
            cover: None,
            target: LinkTarget::parse(target),
            progress: None,
            duration: None,
            viewed_at: chrono::DateTime::from_timestamp(at, 0),
            is_live: None,
            queueable: false,
        }
    }

    fn key(kid: u64) -> HistoryKey {
        HistoryKey {
            business: "archive".into(),
            kid: NonZeroU64::new(kid).unwrap(),
        }
    }

    #[test]
    fn history_tabs_follow_supported_server_order_and_local_filters_match_cloud_business() {
        let tabs = ["pgc", "unknown", "cheese", "article-list", "pgc", "archive"].map(|kind| {
            HistoryCategory {
                kind: kind.into(),
                name: String::new(),
            }
        });
        assert_eq!(
            categories(Some(&tabs), HistoryFilter::All),
            [
                HistoryFilter::All,
                HistoryFilter::Pgc,
                HistoryFilter::Cheese,
                HistoryFilter::ArticleList,
                HistoryFilter::Video,
            ]
        );
        let page = || ListPage {
            items: vec![
                item(1, "av1", 1),
                item(2, "https://www.bilibili.com/bangumi/play/ep42", 2),
            ],
            ..empty()
        };
        assert_eq!(
            filter_local(page(), HistoryFilter::Video).items[0].title,
            "1"
        );
        assert_eq!(filter_local(page(), HistoryFilter::Pgc).items[0].title, "2");
        assert!(filter_local(page(), HistoryFilter::Live).items.is_empty());
    }

    #[test]
    fn history_preserves_partial_warning_and_does_not_mutate_previous_pages() {
        let cursor = SourceCursor::Local(NonZeroU64::MIN);
        let local = || ListPage {
            items: vec![item(1, "av1", 30)],
            next: Some(cursor.clone()),
            categories: None,
        };
        let cloud = || ListPage {
            items: vec![item(2, "av2", 10)],
            ..empty()
        };
        let (snapshot, page) =
            HistoryPage::start(Some(Ok(local())), Ok(cloud()), HistoryFilter::All).unwrap();
        assert_eq!(page.items.len(), 1);
        assert!(page.next == Some(cursor.clone()));
        let mut retry = snapshot.clone();
        let page = retry.append(&cursor, Err(changed())).unwrap();
        assert_eq!(page.items[0].title, "2");
        assert_eq!(retry.warning, Some("本机记录加载失败"));
        assert_eq!(snapshot.warning, None);
        let mut success = snapshot.clone();
        let page = success
            .append(
                &cursor,
                Ok(ListPage {
                    items: vec![item(3, "av2", 20)],
                    next: Some(cursor.clone()),
                    categories: None,
                }),
            )
            .unwrap();
        assert!(page.next.is_none());
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].title, "3");
        let keys = success.deletion_keys(&[key(3)]).unwrap();
        assert_eq!(keys.local, [key(3)]);
        assert_eq!(keys.cloud, [key(2)]);
        assert!(snapshot.deletion_keys(&[key(3)]).is_none());
        let (mut partial, _) =
            HistoryPage::start(Some(Ok(local())), Err(sign_in()), HistoryFilter::All).unwrap();
        partial.append(&cursor, Ok(empty())).unwrap();
        assert_eq!(partial.warning, Some("请重新登录以查看云端记录"));
        assert!(
            HistoryPage::start(Some(Err(changed())), Err(sign_in()), HistoryFilter::All).is_err()
        );
    }

    #[test]
    fn local_cursor_requires_same_merged_account_and_query() {
        let uid = NonZeroU64::MIN;
        let mut cursor = Cursor {
            account: uid,
            query: Query::History {
                merged: true,
                category: HistoryFilter::Pgc,
                keyword: "剧".into(),
            },
            position: Position::List(SourceCursor::Local(uid)),
            pages: 1,
        };
        assert!(cursor_valid(&cursor, &cursor.query, uid));
        assert!(!cursor_valid(&cursor, &cursor.query, NonZeroU64::MAX));
        assert!(!cursor_valid(
            &cursor,
            &cursor.query.clone().with_keyword("另一个"),
            uid
        ));
        cursor.query =
            serde_json::from_str(r#"{"History":{"keyword":"剧","category":"Pgc"}}"#).unwrap();
        assert!(!cursor_valid(&cursor, &cursor.query, uid));
    }
}
