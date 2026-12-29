use std::{num::NonZeroU64, time::Duration};

use crate::{
    Client,
    catalog::{self, Browse, Card, Target},
    creator, downloads, library,
};
use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    list::{ListPage, MergedHistory, Progress},
    snapshots::{
        self, SnapshotLoad, SnapshotLookup, SnapshotStore, account_profile, favorite_folders,
        mine_following, mine_profile,
    },
    space::{
        UserLevel,
        content::{ContentKind, ContentPage, Profile},
        relations::{FollowOrder, RelationList},
    },
};

const LIMIT: usize = 10;

pub struct HistoryPreview {
    pub items: Vec<Card>,
    pub warning: Option<&'static str>,
}

pub struct CachedSection<T> {
    pub data: Option<T>,
    pub refresh: bool,
}

impl<T> Default for CachedSection<T> {
    fn default() -> Self {
        Self {
            data: None,
            refresh: true,
        }
    }
}

pub struct CachedOpening {
    pub history: CachedSection<HistoryPreview>,
    pub later: CachedSection<Vec<Card>>,
    pub profile: CachedSection<Summary>,
    pub folders: CachedSection<Vec<(NonZeroU64, String, u64)>>,
    pub following: CachedSection<Vec<(NonZeroU64, String, Option<String>)>>,
    pub downloads: Option<Result<Vec<Card>, RequestError>>,
}

fn unfinished(progress: Option<Progress>, duration: Option<Duration>) -> bool {
    matches!(progress, Some(Progress::Elapsed(elapsed))
        if !elapsed.is_zero() && duration.is_none_or(|total| total.is_zero() || elapsed < total))
}

pub async fn history_preview(
    client: &Client,
    route: Browse,
    unfinished_only: bool,
) -> Result<HistoryPreview, RequestError> {
    history_preview_with_mode(client, route, unfinished_only, SnapshotLoad::Open).await
}

pub async fn history_preview_with_mode(
    client: &Client,
    route: Browse,
    unfinished_only: bool,
    mode: SnapshotLoad,
) -> Result<HistoryPreview, RequestError> {
    const MAX_EMPTY_PAGES: usize = 3;
    let mut cursor = None;
    let mut previous = None;
    let mut preview = HistoryPreview {
        items: Vec::new(),
        warning: None,
    };
    for page in 0..MAX_EMPTY_PAGES {
        let page_mode = if page == 0 { mode } else { SnapshotLoad::Open };
        let loaded =
            catalog::load_history_with_mode(client, route.clone(), cursor, previous, page_mode)
                .await?;
        previous = loaded.history;
        preview.warning = preview
            .warning
            .or_else(|| previous.as_ref().and_then(|page| page.warning));
        preview.items = loaded.page.items;
        if unfinished_only {
            preview
                .items
                .retain(|card| unfinished(card.progress, card.duration));
        }
        cursor = loaded.page.next;
        if !unfinished_only || !preview.items.is_empty() || cursor.is_none() {
            return Ok(preview);
        }
    }
    preview
        .warning
        .get_or_insert("最近的记录中没有未看完的视频");
    Ok(preview)
}

#[derive(Clone)]
pub struct Summary {
    pub name: String,
    pub avatar: Option<String>,
    pub level: Option<UserLevel>,
    pub following: Option<u64>,
    pub followers: Option<u64>,
    pub coins: Vec<Card>,
    pub likes: Vec<Card>,
}

pub struct MainAccount {
    pub mid: NonZeroU64,
    pub name: String,
    pub badges: Badges,
    pub refresh: bool,
}

#[derive(Default)]
pub struct Badges {
    pub level: Option<UserLevel>,
    pub avatar: Option<String>,
    pub vip: bool,
    pub coins: Option<String>,
    pub bcoins: Option<String>,
}

impl From<app_core::space::account::ProfileSummary> for Badges {
    fn from(data: app_core::space::account::ProfileSummary) -> Self {
        use app_core::space::account::Membership;
        Self {
            level: data.level,
            avatar: data
                .avatar
                .as_deref()
                .and_then(|url| crate::rich::thumbnail(url, 160)),
            vip: matches!(
                data.membership.at(chrono::Utc::now()),
                Membership::Active { .. }
            ),
            coins: data.coin_balance.map(|v| v.to_string()),
            bcoins: data
                .bcoin_balance
                .filter(|v| !v.is_zero())
                .map(|v| v.to_string()),
        }
    }
}

pub fn main_account(
    app: &Application,
    with_badges: bool,
) -> Result<Option<MainAccount>, RequestError> {
    let unavailable = |_| RequestError::Retryable("读取主账号失败".into());
    let accounts = app.accounts().map_err(unavailable)?;
    let Identity::Saved(mid) = accounts.selected(Purpose::Main).map_err(unavailable)? else {
        return Ok(None);
    };
    let name = accounts
        .accounts()
        .map_err(unavailable)?
        .into_iter()
        .find(|a| a.mid == mid)
        .map(|a| a.name)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("UID {mid}"));
    let (cached, refresh) = if with_badges {
        SnapshotLoad::Open.plan(|| account_profile(mid).read(app.snapshots()))
    } else {
        (None, false)
    };
    let mut badges = cached.map(Badges::from).unwrap_or_default();
    if with_badges && badges.level.is_none() {
        badges.level = read_mine_profile(app.snapshots(), mid)
            .into_value()
            .and_then(|profile| profile.level);
    }
    Ok(Some(MainAccount {
        mid,
        name,
        badges,
        refresh,
    }))
}

pub fn badges(app: &Application, mid: NonZeroU64) -> Result<Badges, RequestError> {
    app.verify_reader(Purpose::Main, Identity::Saved(mid))?;
    let revision = app.snapshots().revision();
    let data = app.account_summary(mid)?;
    app.verify_reader(Purpose::Main, Identity::Saved(mid))?;
    account_profile(mid).write_at(app.snapshots(), revision, &data);
    Ok(data.into())
}

fn read_mine_profile(store: &dyn SnapshotStore, mid: NonZeroU64) -> SnapshotLookup<Profile> {
    mine_profile(mid)
        .read(store)
        .and_then(|profile| (profile.uid == mid).then_some(profile))
}

fn summary_from_profile(mid: NonZeroU64, mut profile: Profile) -> Summary {
    let coins = take_recent(mid, &mut profile.previews, ContentKind::RecentCoins);
    let likes = take_recent(mid, &mut profile.previews, ContentKind::RecentLikes);
    Summary {
        name: profile.name,
        avatar: profile
            .avatar
            .as_deref()
            .and_then(|url| crate::rich::thumbnail(url, 160)),
        level: profile.level,
        following: profile.following,
        followers: profile.followers,
        coins,
        likes,
    }
}

fn cards_from_list(page: ListPage, unfinished_only: bool) -> Vec<Card> {
    let mut later = library::WatchLaterIds::new();
    page.items
        .into_iter()
        .filter_map(|item| library::list_card(item, &mut later))
        .filter(|card| !unfinished_only || unfinished(card.progress, card.duration))
        .take(LIMIT)
        .collect()
}

pub fn offline_card(row: downloads::Row) -> Option<Card> {
    if row.state != downloads::State::Complete {
        return None;
    }
    Some(Card {
        target: Target::Offline(row.key),
        title: row.title,
        owner: row
            .quality
            .map(|q| q.label().to_owned())
            .unwrap_or_default(),
        owner_id: None,
        danmaku: None,
        cover: row.cover.map(|c| c.uri().to_owned()),
        duration: (row.duration_ms > 0).then(|| Duration::from_millis(row.duration_ms)),
        progress: (row.position_ms > 0)
            .then(|| Progress::Elapsed(Duration::from_millis(row.position_ms))),
        viewed_at: None,
        history_key: None,
        views: None,
        document: None,
        post: None,
        published: None,
        badge: None,
    })
}

pub fn open_cached(
    app: &Application,
    mid: Option<NonZeroU64>,
    history_route: &Browse,
    unfinished_only: bool,
    downloads: Option<&downloads::Downloads>,
    mode: SnapshotLoad,
) -> CachedOpening {
    let store = app.snapshots();
    let history = cached_history(app, history_route, unfinished_only, mode);
    let (later, profile, folders, following) = if let Some(mid) = mid {
        let (later_page, later_refresh) = mode.plan(|| snapshots::watch_later(mid).read(store));
        let (profile_data, profile_refresh) = mode.plan(|| read_mine_profile(store, mid));
        let (folder_items, folders_refresh) = mode.plan(|| favorite_folders(mid).read(store));
        let (following_page, following_refresh) = mode.plan(|| mine_following(mid).read(store));
        (
            CachedSection {
                data: later_page.map(|page| cards_from_list(page, false)),
                refresh: later_refresh,
            },
            CachedSection {
                data: profile_data.map(|profile| summary_from_profile(mid, profile)),
                refresh: profile_refresh,
            },
            CachedSection {
                data: folder_items.map(|items| {
                    items
                        .into_iter()
                        .take(LIMIT)
                        .map(|f| (f.id, f.title, f.media_count))
                        .collect()
                }),
                refresh: folders_refresh,
            },
            CachedSection {
                data: following_page.map(|page| {
                    page.users
                        .into_iter()
                        .take(LIMIT)
                        .map(|u| (u.uid, u.name, u.avatar))
                        .collect()
                }),
                refresh: following_refresh,
            },
        )
    } else {
        (
            CachedSection {
                data: None,
                refresh: false,
            },
            CachedSection {
                data: None,
                refresh: false,
            },
            CachedSection {
                data: None,
                refresh: false,
            },
            CachedSection {
                data: None,
                refresh: false,
            },
        )
    };
    let downloads = downloads.map(|queue| {
        queue.snapshot("").map(|snapshot| {
            snapshot
                .rows
                .into_iter()
                .filter_map(offline_card)
                .take(LIMIT)
                .collect()
        })
    });
    CachedOpening {
        history,
        later,
        profile,
        folders,
        following,
        downloads,
    }
}

fn cached_history(
    app: &Application,
    route: &Browse,
    unfinished_only: bool,
    mode: SnapshotLoad,
) -> CachedSection<HistoryPreview> {
    if mode == SnapshotLoad::Refresh {
        return CachedSection::default();
    }
    if let Browse::History(keyword) = route {
        let Ok((_, page)) = catalog::history(app, keyword, None) else {
            return CachedSection::default();
        };
        let mut items = page.items;
        if unfinished_only {
            items.retain(|card| unfinished(card.progress, card.duration));
        }
        if unfinished_only && items.is_empty() && page.next.is_some() {
            return CachedSection::default();
        }
        return CachedSection {
            data: Some(HistoryPreview {
                items: items.into_iter().take(LIMIT).collect(),
                warning: None,
            }),
            refresh: false,
        };
    }
    let Browse::Library(
        library::Query::History {
            merged,
            category: library::HistoryFilter::All,
            keyword,
        },
        _,
    ) = route
    else {
        return CachedSection::default();
    };
    if !keyword.is_empty() {
        return CachedSection::default();
    }
    let Ok(identity) = crate::history::identity(app) else {
        return CachedSection::default();
    };
    let Identity::Saved(uid) = identity else {
        if !merged {
            return CachedSection::default();
        }
        let Ok((_, page)) = catalog::history(app, "", None) else {
            return CachedSection::default();
        };
        let mut items = page.items;
        if unfinished_only {
            items.retain(|card| unfinished(card.progress, card.duration));
        }
        if unfinished_only && items.is_empty() && page.next.is_some() {
            return CachedSection::default();
        }
        return CachedSection {
            data: Some(HistoryPreview {
                items: items.into_iter().take(LIMIT).collect(),
                warning: None,
            }),
            refresh: false,
        };
    };
    let (cached_cloud, cloud_refresh) =
        SnapshotLoad::Open.plan(|| snapshots::history(uid).read(app.snapshots()));
    let Some(cloud_page) = cached_cloud else {
        return CachedSection::default();
    };
    let page = if *merged {
        let local = app
            .history()
            .ok()
            .and_then(|store| store.local_history(identity, "", None).ok())
            .unwrap_or(ListPage {
                items: Vec::new(),
                categories: None,
                next: None,
            });
        MergedHistory::start(local, cloud_page).1
    } else {
        cloud_page
    };
    let has_next = page.next.is_some();
    let items = cards_from_list(page, unfinished_only);
    if unfinished_only && items.is_empty() && has_next {
        return CachedSection::default();
    }
    CachedSection {
        data: Some(HistoryPreview {
            items,
            warning: None,
        }),
        refresh: cloud_refresh,
    }
}

pub fn watch_later(
    app: &Application,
    mid: NonZeroU64,
    mode: SnapshotLoad,
) -> Result<Vec<Card>, RequestError> {
    let loaded = library::page_with_refresh(
        app,
        &library::Query::default(),
        None,
        mode == SnapshotLoad::Refresh,
    )?;
    if loaded.account != mid {
        return Err(RequestError::Unavailable("主账号已变更".into()));
    }
    Ok(loaded.items.into_iter().take(LIMIT).collect())
}

pub fn folders(
    app: &Application,
    mid: NonZeroU64,
) -> Result<Vec<(NonZeroU64, String, u64)>, RequestError> {
    let revision = app.snapshots().revision();
    let (uid, items) = library::directory(app)?;
    if uid != mid {
        return Err(RequestError::Unavailable("主账号已变更".into()));
    }
    favorite_folders(mid).write_at(app.snapshots(), revision, &items);
    Ok(items
        .into_iter()
        .take(LIMIT)
        .map(|f| (f.id, f.title, f.media_count))
        .collect())
}

pub fn following(
    app: &Application,
    mid: NonZeroU64,
) -> Result<Vec<(NonZeroU64, String, Option<String>)>, RequestError> {
    let revision = app.snapshots().revision();
    let client = app.space_client()?;
    if client.uid() != Some(mid) {
        return Err(RequestError::PermissionDenied);
    }
    let page = client.relation_list(
        &RelationList::Following {
            uid: mid,
            order: FollowOrder::Recent,
        },
        NonZeroU64::MIN,
    )?;
    app.verify_reader(Purpose::Main, Identity::Saved(mid))?;
    mine_following(mid).write_at(app.snapshots(), revision, &page);
    Ok(page
        .users
        .into_iter()
        .take(LIMIT)
        .map(|u| (u.uid, u.name, u.avatar))
        .collect())
}

pub fn profile(app: &Application, mid: NonZeroU64) -> Result<Summary, RequestError> {
    let revision = app.snapshots().revision();
    let space = app.space_client()?;
    if space.uid() != Some(mid) {
        return Err(RequestError::Unavailable(
            "请使用当前主账号打开自己的空间。".into(),
        ));
    }
    let mut profile = space.mine_profile()?;
    if profile.uid != mid {
        return Err(RequestError::InvalidResponse("空间账号不匹配。".into()));
    }
    let check = || app.verify_reader(Purpose::Main, Identity::Saved(mid));
    let mut complete = true;
    for kind in [ContentKind::RecentCoins, ContentKind::RecentLikes] {
        check()?;
        if !profile.previews.iter().any(|(section, _)| *section == kind) {
            match space.content(mid, kind, "", None) {
                Ok(page) => profile.previews.push((kind, page)),
                Err(error) if error.needs_sign_in() => return Err(error),
                Err(error) => {
                    log::warn!("account preview {kind:?}: {}", error.diagnostic());
                    complete = false;
                }
            }
        }
    }
    check()?;
    if complete {
        mine_profile(mid).write_at(app.snapshots(), revision, &profile);
    }
    Ok(summary_from_profile(mid, profile))
}

fn take_recent(
    mid: NonZeroU64,
    previews: &mut Vec<(ContentKind, ContentPage)>,
    kind: ContentKind,
) -> Vec<Card> {
    let Some(index) = previews.iter().position(|(section, _)| *section == kind) else {
        return Vec::new();
    };
    let page = previews.swap_remove(index).1;
    page.items
        .into_iter()
        .filter_map(|item| {
            let card = creator::card(mid.into(), item)?;
            matches!(card.target, Target::Online(_)).then_some(card)
        })
        .take(LIMIT)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::{
        links::{LinkTarget, VideoId, VideoLink},
        snapshots::{SnapshotPolicy, SnapshotScope, SnapshotStats, SnapshotWrite},
        space::content::{ContentItem, ItemTarget},
    };
    use std::{collections::HashMap, sync::Mutex};

    #[derive(Default)]
    struct MemorySnapshots {
        entries: Mutex<HashMap<(SnapshotScope, String), Vec<u8>>>,
        stale: bool,
    }

    impl SnapshotStore for MemorySnapshots {
        fn read(
            &self,
            scope: SnapshotScope,
            key: &str,
            _: u32,
            _: SnapshotPolicy,
        ) -> SnapshotLookup<Vec<u8>> {
            let Some(bytes) = self
                .entries
                .lock()
                .unwrap()
                .get(&(scope, key.into()))
                .cloned()
            else {
                return SnapshotLookup::Miss;
            };
            if self.stale {
                SnapshotLookup::Stale(bytes)
            } else {
                SnapshotLookup::Fresh(bytes)
            }
        }
        fn write(
            &self,
            scope: SnapshotScope,
            key: &str,
            _: u32,
            bytes: &[u8],
            _: Duration,
        ) -> SnapshotWrite {
            self.entries
                .lock()
                .unwrap()
                .insert((scope, key.into()), bytes.to_vec());
            SnapshotWrite::Updated
        }
        fn remove_entry(&self, scope: SnapshotScope, key: &str) {
            self.entries.lock().unwrap().remove(&(scope, key.into()));
        }
        fn remove_account(&self, uid: NonZeroU64) {
            self.entries
                .lock()
                .unwrap()
                .retain(|(scope, _), _| *scope != SnapshotScope::Account(uid));
        }
        fn clear(&self) {
            self.entries.lock().unwrap().clear();
        }
        fn stats(&self) -> SnapshotStats {
            SnapshotStats::default()
        }
        fn set_persist_enabled(&self, _: bool) {}
        fn revision(&self) -> u64 {
            0
        }
    }

    #[test]
    fn history_preview_keeps_only_started_and_unfinished_items() {
        let total = Some(Duration::from_secs(90));
        assert!(!unfinished(None, total));
        assert!(!unfinished(Some(Progress::Completed), total));
        for seconds in [0, 1, 89, 90, 100] {
            let at = Some(Progress::Elapsed(Duration::from_secs(seconds)));
            assert_eq!(unfinished(at, total), (1..90).contains(&seconds));
            assert_eq!(unfinished(at, None), seconds > 0);
            assert_eq!(unfinished(at, Some(Duration::ZERO)), seconds > 0);
        }
    }

    fn video(id: u64) -> ContentItem {
        let target = NonZeroU64::new(id).map_or(ItemTarget::None, |id| {
            ItemTarget::Link(LinkTarget::Video(VideoLink {
                id: VideoId::Av(id),
                part: None,
                start: None,
            }))
        });
        ContentItem {
            title: id.to_string(),
            description: String::new(),
            image: None,
            video_metadata: None,
            article_id: None,
            target,
        }
    }

    #[test]
    fn profile_previews_keep_the_first_ten_playable_items_in_order() {
        let mut previews = vec![
            (ContentKind::RecentLikes, ContentPage::done(vec![video(22)])),
            (
                ContentKind::RecentCoins,
                ContentPage::done((0..15).map(video).collect()),
            ),
        ];
        let coins = take_recent(NonZeroU64::MIN, &mut previews, ContentKind::RecentCoins);
        assert_eq!(coins.len(), 10);
        assert_eq!(coins[0].title, "1");
        assert_eq!(coins[9].title, "10");
        let likes = take_recent(NonZeroU64::MIN, &mut previews, ContentKind::RecentLikes);
        assert_eq!(likes.len(), 1);
        assert_eq!(likes[0].title, "22");
    }

    #[test]
    fn cached_mine_profile_validates_owner_and_preserves_reactions() {
        let uid = NonZeroU64::MIN;
        let other = NonZeroU64::new(2).unwrap();
        let store = MemorySnapshots::default();
        let profile = Profile {
            uid,
            name: "测试用户".into(),
            avatar: None,
            banner: None,
            description: String::new(),
            level: Some(UserLevel::Senior),
            following: Some(12),
            followers: Some(34),
            tabs: Vec::new(),
            default_tab: None,
            previews: vec![
                (ContentKind::RecentCoins, ContentPage::done(vec![video(7)])),
                (ContentKind::RecentLikes, ContentPage::done(vec![video(9)])),
            ],
            live: None,
            reservations: Vec::new(),
            medals_visible: false,
        };
        mine_profile(uid).write(&store, &profile);
        let loaded = read_mine_profile(&store, uid).into_value().unwrap();
        let summary = summary_from_profile(uid, loaded);
        assert_eq!(summary.level, Some(UserLevel::Senior));
        assert_eq!(summary.coins.len(), 1);
        assert_eq!(summary.coins[0].title, "7");
        assert_eq!(summary.likes.len(), 1);
        assert_eq!(summary.likes[0].title, "9");
        mine_profile(other).write(&store, &profile);
        assert!(read_mine_profile(&store, other).into_value().is_none());
    }
}
