mod merged_history;
pub use merged_history::{HistoryKeys, MergedHistory};

use crate::{
    Application, Episode, RequestError,
    accounts::Identity,
    snapshots::{self, Snapshot, SnapshotLoad, SnapshotStore},
    history::{HistoryResult, PlaybackHistory, RemotePlaybackActivity, ResumePoint, WatchProgress},
    links::{Bvid, LinkTarget, VideoId},
    video::{VideoAccount, VideoTarget},
};
use chrono::{DateTime, Utc};
use http::HeaderValue;
use media_core::playlist::Order;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    num::{NonZeroU32, NonZeroU64},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum List<'a> {
    WatchLater(WatchLaterQuery),
    History(Option<&'a HistoryCategory>),
}

/// Only an explicit P-number also matches a part in local history.
/// Bare years, titles and BVIDs retain the normal text search behavior.
pub fn part_query(input: &str) -> Option<NonZeroU32> {
    let digits = input.trim().strip_prefix(['p', 'P', 'ｐ', 'Ｐ'])?.trim_start();
    let number = digits.chars().try_fold(0u32, |value, c| {
        let digit = match c {
            '0'..='9' => c as u32 - '0' as u32,
            '０'..='９' => c as u32 - '０' as u32,
            _ => return None,
        };
        value.checked_mul(10)?.checked_add(digit)
    })?;
    NonZeroU32::new(number)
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

pub enum WatchLaterChange {
    Added,
    Removed,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HistoryCategory {
    pub kind: String,
    pub name: String,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize, serde::Deserialize)]
pub struct HistoryKey {
    pub business: String,
    pub kid: NonZeroU64,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize, serde::Deserialize)]
pub enum ListKey {
    WatchLater(NonZeroU64),
    History(HistoryKey),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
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

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Cursor {
    Local(NonZeroU64),
    Page(NonZeroU32),
    History(HistoryPosition),
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct ListPage {
    pub items: Vec<ListItem>,
    pub next: Option<Cursor>,
    pub categories: Option<Vec<HistoryCategory>>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_live: Option<bool>,
    pub queueable: bool,
}

impl ListItem {
    pub fn into_queued_episode(self) -> Option<Episode> {
        if self.queueable
            && let Some(LinkTarget::Video(link)) = self.target
        {
            return Some(Episode {
                cover: self.cover,
                link,
                cid: None,
                title: self.title,
                duration: self.duration,
            });
        }
        None
    }
}

#[derive(Clone, Default)]
pub struct WatchLaterQueue {
    pub query: WatchLaterQuery,
    pub keyword: String,
    pub next: Option<Cursor>,
    pub excluded: BTreeSet<ListKey>,
}

impl WatchLaterQueue {
    pub fn load_page(
        &mut self,
        api: &Application,
        cookie: &HeaderValue,
    ) -> Result<Vec<Episode>, RequestError> {
        let page = api.library().content_list(
            List::WatchLater(self.query),
            &self.keyword,
            self.next.as_ref(),
            cookie,
        )?;
        Ok(self.accept(page))
    }

    fn accept(&mut self, page: ListPage) -> Vec<Episode> {
        self.next = page.next.filter(|next| match (&self.next, next) {
            (Some(Cursor::Page(current)), Cursor::Page(next)) => next > current,
            (None, Cursor::Page(_)) => true,
            _ => false,
        });
        page.items
            .into_iter()
            .filter(|item| item.key.as_ref().is_none_or(|key| self.excluded.insert(key.clone())))
            .filter_map(ListItem::into_queued_episode)
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct HistoryPosition {
    pub item_id: u64,
    pub viewed_at: NonZeroU64,
    pub business: Option<HistoryBusiness>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum HistoryBusiness {
    Video,
    Season,
    Live,
    Article,
    ArticleSeries,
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

    fn watch_later_contains(&self, cookie: &HeaderValue, aid: NonZeroU64) -> Result<bool, RequestError>;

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

#[derive(Default)]
pub(crate) struct FirstPages {
    history: Mutex<u64>,
    later: Mutex<u64>,
    favorites: AtomicU64,
    folder_writes: Mutex<()>,
}

struct FirstPage<'a> {
    generation: &'a Mutex<u64>,
    snapshot: Snapshot<ListPage>,
    store: &'a dyn SnapshotStore,
}

impl FirstPage<'_> {
    fn invalidate(&self) {
        let mut generation = self.generation.lock().unwrap_or_else(|error| error.into_inner());
        *generation += 1;
        self.snapshot.remove(self.store);
    }

    fn load(
        &self,
        mode: SnapshotLoad,
        fetch: impl FnOnce() -> Result<ListPage, RequestError>,
    ) -> Result<(ListPage, bool, u64), RequestError> {
        let revision = self.store.revision();
        let request = {
            let mut generation = self.generation.lock().unwrap_or_else(|error| error.into_inner());
            let (cached, refresh) = mode.plan(|| self.snapshot.read(self.store));
            if let Some(page) = cached {
                return Ok((page, refresh, *generation));
            }
            *generation += 1;
            *generation
        };
        let page = fetch()?;
        let generation = self.generation.lock().unwrap_or_else(|error| error.into_inner());
        if *generation == request {
            self.snapshot.write_at(self.store, revision, &page);
        }
        Ok((page, false, request))
    }
}

fn later_ids(page: &ListPage) -> impl Iterator<Item = NonZeroU64> + '_ {
    page.items.iter().filter_map(|item| match item.key {
        Some(ListKey::WatchLater(aid)) => Some(aid),
        _ => None,
    })
}

fn matches_index(page: &ListPage, index: &[NonZeroU64]) -> bool {
    let mut saved = index.iter().copied();
    later_ids(page).all(|aid| saved.next() == Some(aid))
        && (page.next.is_some() == saved.next().is_some())
}

impl Application {
    pub fn favorites_revision(&self) -> u64 {
        self.library_pages.favorites.load(Ordering::Acquire)
    }

    pub fn invalidate_folders(&self, uid: NonZeroU64, folders: &[NonZeroU64]) {
        let _guard = self
            .library_pages
            .folder_writes
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.library_pages.favorites.fetch_add(1, Ordering::AcqRel);
        for &id in folders {
            snapshots::favorite_page(uid, id).remove(self.snapshots());
        }
    }

    pub fn set_video_folders(
        &self,
        target: &VideoTarget,
        account: &VideoAccount<'_>,
        add: &[NonZeroU64],
        remove: &[NonZeroU64],
    ) -> Result<(), RequestError> {
        self.video_actions().set_video_folders(target, account, add, remove)?;
        self.invalidate_folders(account.mid, &[add, remove].concat());
        Ok(())
    }

    pub fn favorite_folder_head(
        &self,
        account: &VideoAccount<'_>,
        id: NonZeroU64,
        mode: SnapshotLoad,
    ) -> Result<(crate::favorites::FavoritePage, bool), RequestError> {
        use crate::favorites::{FavoriteOrder, FavoriteScope};
        let generation = self.favorites_revision();
        let store = self.snapshots();
        let revision = store.revision();
        let snapshot = snapshots::favorite_page(account.mid, id);
        let (cached, refresh) = mode.plan(|| snapshot.read(store));
        if let Some(page) = cached {
            return Ok((page, refresh));
        }
        let page = self.favorites().favorite_page(
            FavoriteScope::Folder(id),
            "",
            FavoriteOrder::Added,
            1,
            Some(account.cookie),
        )?;
        let _guard = self
            .library_pages
            .folder_writes
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if self.favorites_revision() == generation {
            snapshot.write_at(store, revision, &page);
        }
        Ok((page, false))
    }

    fn history_page(&self, uid: NonZeroU64) -> FirstPage<'_> {
        FirstPage {
            generation: &self.library_pages.history,
            snapshot: snapshots::history(uid),
            store: self.snapshots(),
        }
    }

    fn later_page(&self, uid: NonZeroU64) -> FirstPage<'_> {
        FirstPage {
            generation: &self.library_pages.later,
            snapshot: snapshots::watch_later(uid),
            store: self.snapshots(),
        }
    }

    pub fn library_first_page(
        &self,
        list: List<'_>,
        keyword: &str,
        cookie: &HeaderValue,
        uid: NonZeroU64,
        mode: SnapshotLoad,
    ) -> Result<(ListPage, bool), RequestError> {
        let fetch = || self.library().content_list(list, keyword, None, cookie);
        let page = match list {
            List::History(None) if keyword.is_empty() => self.history_page(uid),
            List::WatchLater(query) if keyword.is_empty() && query == WatchLaterQuery::default() => {
                self.later_page(uid)
            }
            _ => return fetch().map(|page| (page, false)),
        };
        let (result, stale, _) = page.load(mode, fetch)?;
        if matches!(list, List::WatchLater(_)) && mode == SnapshotLoad::Refresh {
            let index = snapshots::watch_later_index(uid);
            if let Some(ids) = index.read(self.snapshots()).into_value()
                && !matches_index(&result, &ids)
            {
                index.remove(self.snapshots());
            }
        }
        Ok((result, stale))
    }

    pub fn watch_later_index(
        &self,
        uid: NonZeroU64,
        cookie: &HeaderValue,
        refresh: bool,
    ) -> Result<Vec<NonZeroU64>, RequestError> {
        let first = self.later_page(uid);
        let key = snapshots::watch_later_index(uid);
        let revision = first.store.revision();
        if !refresh && let Some(ids) = key.read(first.store).into_value() {
            return Ok(ids);
        }
        let context = crate::network::ReadContext::current();
        let list = List::WatchLater(WatchLaterQuery::default());
        let fetch = || self.library().content_list(list, "", None, cookie);
        let mode = if refresh {
            SnapshotLoad::Refresh
        } else {
            SnapshotLoad::Open
        };
        let (mut page, stale, mut generation) = first.load(mode, fetch)?;
        if stale {
            (page, _, generation) = first.load(SnapshotLoad::Refresh, fetch)?;
        }
        let mut ids = Vec::new();
        let mut number = NonZeroU32::MIN;
        loop {
            ids.extend(later_ids(&page));
            let Some(next) = page.next else { break };
            if context.cancelled() {
                return Err(RequestError::Unavailable("稍后再看读取已取消".into()));
            }
            let Cursor::Page(n) = next else {
                return Err(RequestError::InvalidResponse("稍后再看分页无效".into()));
            };
            if n <= number || n.get() > 256 {
                return Err(RequestError::InvalidResponse("稍后再看分页无效".into()));
            }
            number = n;
            page = self.library().content_list(list, "", Some(&next), cookie)?;
        }
        let current = first.generation.lock().unwrap_or_else(|e| e.into_inner());
        if *current == generation && !context.cancelled() {
            key.write_at(first.store, revision, &ids);
        }
        Ok(ids)
    }

    pub fn invalidate_watch_later(&self, uid: NonZeroU64) {
        self.later_page(uid).invalidate();
        snapshots::watch_later_index(uid).remove(self.snapshots());
    }

    pub fn invalidate_history(&self, uid: NonZeroU64) {
        self.history_page(uid).invalidate();
    }

    pub fn add_watch_later(
        &self,
        uid: NonZeroU64,
        cookie: &HeaderValue,
        csrf: &str,
        id: &VideoId,
    ) -> Result<(), RequestError> {
        self.feed_actions().watch_later(cookie, csrf, id)?;
        self.invalidate_watch_later(uid);
        Ok(())
    }

    pub fn set_watch_later(
        &self,
        id: &crate::links::VideoId,
        aid: Option<NonZeroU64>,
        account: &VideoAccount<'_>,
        add: bool,
    ) -> Result<(), RequestError> {
        let csrf = account.csrf()?;
        let _guard = self
            .watch_later_toggle
            .lock()
            .map_err(|_| RequestError::Unavailable("稍后再看暂不可用。".into()))?;
        if add {
            return self.add_watch_later(account.mid, account.cookie, csrf, id);
        }
        let aid = match (id, aid) {
            (crate::links::VideoId::Av(aid), _) => *aid,
            (_, Some(aid)) => aid,
            _ => self
                .catalog()
                .detail_for_playback(id, Some(account.cookie), true)?
                .aid
                .ok_or_else(|| RequestError::InvalidResponse("缺少视频编号。".into()))?,
        };
        self.library().delete_watch_later(account.cookie, csrf, &[aid])?;
        self.invalidate_watch_later(account.mid);
        Ok(())
    }

    pub fn toggle_watch_later(
        &self,
        target: &VideoTarget,
        account: &VideoAccount<'_>,
    ) -> Result<WatchLaterChange, RequestError> {
        let csrf = account.csrf()?;
        let _guard = self
            .watch_later_toggle
            .lock()
            .map_err(|_| RequestError::Unavailable("稍后再看暂不可用。".into()))?;
        let library = self.library();
        let change = if library.watch_later_contains(account.cookie, target.aid)? {
            library.delete_watch_later(account.cookie, csrf, &[target.aid])?;
            WatchLaterChange::Removed
        } else {
            self.feed_actions().watch_later(
                account.cookie,
                csrf,
                &crate::links::VideoId::Av(target.aid),
            )?;
            WatchLaterChange::Added
        };
        self.invalidate_watch_later(account.mid);
        Ok(change)
    }
}

#[derive(Clone, Copy)]
pub struct PlaylistStart {
    pub index: usize,
    pub order: Order,
    pub from_beginning: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Continuation {
    #[default]
    First,
    Resume {
        index: usize,
        part: Option<NonZeroU32>,
        position: Duration,
    },
    Next(usize),
    Replay,
}

impl Continuation {
    pub fn index(self) -> usize {
        match self {
            Self::Resume { index, .. } | Self::Next(index) => index,
            Self::First | Self::Replay => 0,
        }
    }

    pub fn position(self) -> Option<Duration> {
        match self {
            Self::Resume { position, .. } => Some(position),
            Self::Next(_) | Self::Replay => Some(Duration::ZERO),
            Self::First => None,
        }
    }

    pub fn link(self, entry: &Episode) -> crate::links::VideoLink {
        let mut link = entry.link.clone();
        if let Self::Resume { part, .. } = self {
            link.part = link.part.or(part);
        }
        link.start = self.position().or(Some(Duration::ZERO));
        link
    }

    pub fn label(self) -> String {
        match self {
            Self::First => "播放全部".into(),
            Self::Replay => "重新播放".into(),
            _ => format!("继续播放 · 第 {} 集", self.index() + 1),
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct EpisodeHistory {
    watched: Vec<Option<Progress>>,
    latest: Option<usize>,
    last: Option<(Progress, Option<NonZeroU32>)>,
}

pub struct EpisodeKey {
    bvid: Option<Bvid>,
    part: Option<NonZeroU32>,
    cid: Option<NonZeroU64>,
    episode: Option<NonZeroU64>,
}

impl From<&Episode> for EpisodeKey {
    fn from(item: &Episode) -> Self {
        Self {
            bvid: item.link.id.bvid().map(|id| id.into_owned()),
            part: item.link.part,
            cid: item.cid,
            episode: None,
        }
    }
}

impl Application {
    pub fn episode_history(
        &self,
        entries: &[Episode],
        identity: Identity,
        sync: bool,
    ) -> Result<EpisodeHistory, RequestError> {
        let remote = match identity {
            Identity::Saved(uid) if sync => self.latest_watches(uid).ok(),
            _ => None,
        };
        let store = self
            .playback_reader()
            .map_err(|_| RequestError::Retryable("无法读取播放进度。".into()))?;
        EpisodeHistory::load(
            entries,
            identity,
            store.as_ref(),
            remote.as_ref().map_or(&[], |data| data.videos.as_slice()),
        )
        .map_err(|_| RequestError::Retryable("无法读取分集进度。".into()))
    }
}

impl EpisodeHistory {
    pub fn parts(
        video: &crate::VideoDetail,
        identity: Identity,
        history: &dyn PlaybackHistory,
    ) -> HistoryResult<Self> {
        let entries = history.playback_activity(identity, std::slice::from_ref(&video.bvid))?;
        let Some(rows) = entries.get(&video.bvid) else {
            return Ok(Self::default());
        };
        let positions: HashMap<_, _> = video
            .parts
            .iter()
            .enumerate()
            .map(|(index, part)| (part.number, (index, part.cid)))
            .collect();
        let mut result = Self {
            watched: vec![None; video.parts.len()],
            ..Self::default()
        };
        let mut latest = None;
        for row in rows {
            let Some(&(index, cid)) = positions.get(&row.part) else {
                continue;
            };
            if row.cid.is_some_and(|saved| saved != cid) {
                continue;
            }
            let status = Progress::from(row.progress);
            result.watched[index] = Some(status);
            if !row.review && latest.is_none_or(|recency| row.recency > recency) {
                latest = Some(row.recency);
                result.latest = Some(index);
                result.last = Some((status, Some(row.part)));
            }
        }
        Ok(result)
    }

    pub fn part_resume(
        &self,
        video: &crate::VideoDetail,
        requested: Option<NonZeroU32>,
    ) -> Option<ResumePoint> {
        let (index, position) = if let Some(number) = requested {
            let index = video.parts.iter().position(|part| part.number == number)?;
            (index, self.status(index)?.start())
        } else {
            let target = self.continuation();
            (target.index(), target.position()?)
        };
        let part = video.parts.get(index)?;
        if part.duration.is_some_and(|duration| position > duration) {
            return None;
        }
        Some(ResumePoint { cid: part.cid, part: part.number, position })
    }

    pub fn for_season(
        work: &crate::pgc::Season,
        identity: Identity,
        history: &dyn PlaybackHistory,
        remote: Option<&crate::watch_sync::RecentWatches>,
        allow_resume: bool,
    ) -> HistoryResult<Self> {
        Self::season_sections(work, identity, history, remote, allow_resume, work.sections.len())
    }

    pub(crate) fn season_sections(
        work: &crate::pgc::Season,
        identity: Identity,
        history: &dyn PlaybackHistory,
        remote: Option<&crate::watch_sync::RecentWatches>,
        allow_resume: bool,
        count: usize,
    ) -> HistoryResult<Self> {
        let keys: Vec<_> = work
            .sections
            .iter()
            .take(count)
            .flat_map(|group| &group.episodes)
            .map(|item| EpisodeKey {
                bvid: item.bvid.clone(),
                part: Some(NonZeroU32::MIN),
                cid: item.cid,
                episode: Some(item.id),
            })
            .collect();
        let mut watches = HashMap::new();
        if let Some(remote) = remote.filter(|_| {
            matches!(identity, Identity::Saved(_)) && work.kind != crate::pgc::SeasonKind::Course
        }) {
            for watch in remote.seasons.iter().filter(|watch| watch.season == work.id) {
                let status = match watch.progress {
                    Some(Progress::Completed) => Progress::Completed,
                    Some(Progress::Elapsed(time)) if !time.is_zero() => Progress::Elapsed(time),
                    _ => continue,
                };
                let activity = Activity {
                    review: false,
                    rank: (Some(watch.viewed_at), None, EpisodeMatch::Cid),
                    status,
                    part: None,
                };
                watches
                    .entry(watch.episode)
                    .and_modify(|prev: &mut Activity| {
                        if activity.rank > prev.rank {
                            *prev = activity;
                        }
                    })
                    .or_insert(activity);
            }
        }
        let mut result = Self::resolve(
            &keys,
            identity,
            history,
            remote.map_or(&[], |data| data.videos.as_slice()),
            &watches,
        )?;
        if allow_resume
            && let Some(resume) = work.resume
            && resume.account.map(Identity::Saved) == Some(identity)
            && let Some(index) = keys.iter().position(|key| key.episode == Some(resume.episode))
            && result.status(index).is_none()
        {
            result.watched[index] = Some(resume.progress.unwrap_or(Progress::Elapsed(Duration::ZERO)));
            if result.latest.is_none() {
                result.latest = Some(index);
                result.last = result.watched[index].map(|status| (status, None));
            }
        }
        Ok(result)
    }

    pub fn load(
        episodes: &[Episode],
        identity: Identity,
        history: &dyn PlaybackHistory,
        remote: &[RemotePlaybackActivity],
    ) -> HistoryResult<Self> {
        let keys: Vec<_> = episodes.iter().map(EpisodeKey::from).collect();
        Self::load_keys(&keys, identity, history, remote)
    }

    pub fn load_keys(
        episodes: &[EpisodeKey],
        identity: Identity,
        history: &dyn PlaybackHistory,
        remote: &[RemotePlaybackActivity],
    ) -> HistoryResult<Self> {
        Self::resolve(episodes, identity, history, remote, &HashMap::new())
    }

    fn resolve(
        episodes: &[EpisodeKey],
        identity: Identity,
        history: &dyn PlaybackHistory,
        remote: &[RemotePlaybackActivity],
        watches: &HashMap<NonZeroU64, Activity>,
    ) -> HistoryResult<Self> {
        let mut occurrences = HashMap::<_, usize>::new();
        for bvid in episodes.iter().filter_map(|item| item.bvid.as_ref()) {
            *occurrences.entry(bvid).or_default() += 1;
        }
        let bvids: Vec<_> = occurrences.keys().map(|&bvid| bvid.clone()).collect();
        let activity = history.playback_activity(identity, &bvids)?;
        let mut cloud = HashMap::<_, Vec<_>>::new();
        if matches!(identity, Identity::Saved(_)) {
            for entry in remote {
                cloud.entry(&entry.bvid).or_default().push(entry);
            }
        }
        let mut latest = None;
        let mut last = None;
        let watched = episodes
            .iter()
            .enumerate()
            .map(|(index, episode)| {
                let bvid = episode.bvid.as_ref();
                let local =
                    bvid.and_then(|id| activity.get(id))
                        .into_iter()
                        .flatten()
                        .filter_map(|entry| {
                            let matched =
                                match_episode(episode, Some(entry.part), entry.cid).or_else(|| {
                                    (entry.cid.is_none()
                                        && episode.part.is_none()
                                        && occurrences.get(bvid?) == Some(&1))
                                    .then_some(EpisodeMatch::Video)
                                })?;
                            Some(Activity {
                                review: entry.review,
                                rank: (entry.watched_at, Some(entry.recency), matched),
                                part: Some(entry.part),
                                status: entry.progress.into(),
                            })
                        });
                let remote =
                    bvid.and_then(|id| cloud.get(id))
                        .into_iter()
                        .flatten()
                        .filter_map(|entry| {
                            let matched = match_episode(episode, entry.part, entry.cid)?;
                            Some(Activity {
                                review: false,
                                rank: (Some(entry.watched_at), None, matched),
                                part: entry.part,
                                status: entry.progress.into(),
                            })
                        });
                let season = episode.episode.and_then(|id| watches.get(&id).copied());
                let observed = [
                    local.max_by_key(|entry| entry.rank),
                    remote.max_by_key(|entry| entry.rank),
                    season,
                ];
                let newest = observed.iter().flatten().max_by_key(|entry| entry.rank)?;
                if let Some(active) = observed
                    .iter()
                    .flatten()
                    .filter(|entry| !entry.review)
                    .max_by_key(|entry| entry.rank)
                    && latest.is_none_or(|(previous, _)| active.rank > previous)
                {
                    latest = Some((active.rank, index));
                    last = Some((active.status, active.part));
                }
                Some(
                    if observed
                        .iter()
                        .flatten()
                        .any(|entry| entry.status == Progress::Completed)
                    {
                        Progress::Completed
                    } else {
                        newest.status
                    },
                )
            })
            .collect();
        Ok(Self {
            watched,
            last,
            latest: latest.map(|(_, index)| index),
        })
    }

    pub fn continuation(&self) -> Continuation {
        let Some(index) = self.latest else {
            return Continuation::First;
        };
        match self.last {
            Some((Progress::Completed, _)) if index + 1 < self.watched.len() => {
                Continuation::Next(index + 1)
            }
            Some((Progress::Completed, _)) => Continuation::Replay,
            Some((Progress::Elapsed(position), part)) => Continuation::Resume { index, part, position },
            None => Continuation::First,
        }
    }

    pub fn reviewing(&self, index: usize) -> bool {
        self.latest.is_some_and(|last| index < last)
    }

    pub fn latest(&self) -> Option<usize> {
        self.latest
    }

    pub fn status(&self, index: usize) -> Option<Progress> {
        self.watched.get(index).copied().flatten()
    }
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum EpisodeMatch {
    Video,
    Part,
    Cid,
}

#[derive(Clone, Copy)]
struct Activity {
    review: bool,
    part: Option<NonZeroU32>,
    rank: (Option<DateTime<Utc>>, Option<i64>, EpisodeMatch),
    status: Progress,
}

impl From<WatchProgress> for Progress {
    fn from(progress: WatchProgress) -> Self {
        match progress {
            WatchProgress::At(time) => Self::Elapsed(time),
            WatchProgress::Completed => Self::Completed,
        }
    }
}

fn match_episode(
    episode: &EpisodeKey,
    part: Option<NonZeroU32>,
    cid: Option<NonZeroU64>,
) -> Option<EpisodeMatch> {
    if let (Some(expected), Some(actual)) = (episode.cid, cid) {
        return (expected == actual).then_some(EpisodeMatch::Cid);
    }
    match (episode.part, part) {
        (Some(expected), Some(actual)) if expected == actual => Some(EpisodeMatch::Part),
        (None, _) if episode.cid.is_none() => Some(EpisodeMatch::Video),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ListAction {
    Audio,
    All,
    Continue,
    Reverse,
}

impl ListAction {
    pub fn start(
        self,
        entries: &[Episode],
        load_resumes: impl FnOnce(&[Bvid]) -> HashMap<Bvid, (i64, ResumePoint)>,
    ) -> Option<PlaylistStart> {
        let last = entries.len().checked_sub(1)?;
        let recent = || {
            let resolved: Vec<_> = entries.iter().map(|episode| episode.link.id.bvid()).collect();
            let mut unique = Vec::new();
            let mut seen = HashSet::new();
            for bvid in resolved.iter().flatten() {
                if seen.insert(bvid.as_ref()) {
                    unique.push(bvid.as_ref().clone());
                }
            }
            if unique.is_empty() {
                return None;
            }
            let resumes = load_resumes(&unique);
            entries
                .iter()
                .zip(&resolved)
                .enumerate()
                .filter_map(|(index, (episode, bvid))| {
                    let &(recency, point) = resumes.get(bvid.as_deref()?)?;
                    episode.link.part.is_none_or(|part| part == point.part).then_some((
                        recency,
                        episode.link.part.is_some(),
                        index,
                    ))
                })
                .max_by_key(|&(recency, exact_part, _)| (recency, exact_part))
                .map(|(_, _, index)| index)
        };
        let (index, order, from_beginning) = match self {
            Self::All | Self::Audio => (0, Order::Forward, true),
            Self::Continue => {
                recent()
                    .map(|index| (index, Order::Forward, false))
                    .unwrap_or((0, Order::Forward, true))
            }
            Self::Reverse => (last, Order::Reverse, true),
        };
        Some(PlaylistStart { index, order, from_beginning })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_positive_part_numbers_extend_text_search() {
        for query in ["P314", " p 00314 ", "Ｐ３１4", "ｐ　314"] {
            assert_eq!(part_query(query), NonZeroU32::new(314));
        }
        assert_eq!(part_query("P4294967295"), NonZeroU32::new(u32::MAX));
        for query in ["", "P", "314", "P0", "P-1", "p+2", "PP4", "P3 14", "P2D", "P4294967296"] {
            assert_eq!(part_query(query), None, "{query}");
        }
    }
    use crate::links::VideoLink;

    #[test]
    fn watch_later_pages_skip_removed_duplicate_and_unavailable_videos() {
        let key = |id| ListKey::WatchLater(NonZeroU64::new(id).unwrap());
        let mut queue = WatchLaterQueue {
            next: NonZeroU32::new(2).map(Cursor::Page),
            excluded: BTreeSet::from([key(1), key(3)]),
            ..Default::default()
        };
        let items = [1, 2, 3, 4, 2, 5]
            .into_iter()
            .map(|id| ListItem {
                title: id.to_string(),
                subtitle: String::new(),
                cover: None,
                owner_id: None,
                target: LinkTarget::parse(&format!("av{id}")),
                key: Some(key(id)),
                progress: None,
                duration: None,
                viewed_at: None,
                is_live: None,
                queueable: id != 4,
            })
            .collect();
        let page = ListPage { items, next: queue.next.clone(), categories: None };
        let mut ids = later_ids(&page).collect::<Vec<_>>();
        assert!(!matches_index(&page, &ids));
        ids.push(NonZeroU64::MIN);
        assert!(matches_index(&page, &ids));
        ids.swap(0, 1);
        assert!(!matches_index(&page, &ids));
        let episodes = queue.accept(page);
        assert_eq!(episodes.iter().map(|item| &*item.title).collect::<Vec<_>>(), ["2", "5"]);
        assert!(queue.next.is_none());
    }

    #[test]
    fn continue_matches_av_links_to_history_stored_by_bvid() {
        let episode = Episode {
            cover: None,
            link: VideoLink::parse("av170001").unwrap(),
            cid: None,
            title: String::new(),
            duration: None,
        };
        let start = ListAction::Continue
            .start(&[episode], |bvids| {
                bvids
                    .iter()
                    .filter(|bvid| bvid.as_str() == "BV17x411w7KC")
                    .map(|bvid| {
                        (
                            bvid.clone(),
                            (
                                1,
                                ResumePoint {
                                    cid: NonZeroU64::MIN,
                                    part: NonZeroU32::MIN,
                                    position: Duration::from_secs(30),
                                },
                            ),
                        )
                    })
                    .collect()
            })
            .unwrap();
        assert!(!start.from_beginning);
    }

    #[test]
    fn reverse_starts_at_the_beginning_of_the_last_episode_without_resuming() {
        let entries = ["BV1xx411c7mD", "BV17x411w7KC"].map(|id| Episode {
            cover: None,
            link: VideoLink::parse(id).unwrap(),
            cid: None,
            title: id.to_owned(),
            duration: None,
        });
        let start = ListAction::Reverse
            .start(&entries, |_| panic!("unexpected history lookup"))
            .unwrap();
        assert_eq!(start.index, entries.len() - 1);
        assert_eq!(start.order, Order::Reverse);
        assert!(start.from_beginning);
        assert!(ListAction::Reverse.start(&[], |_| HashMap::new()).is_none());
    }
}
