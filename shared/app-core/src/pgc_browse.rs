use crate::{
    RequestError,
    list::{HistoryPosition, Progress},
    pgc::{FollowStatus, Season, SeasonKind, SeasonLink, SeasonResume},
    snapshots::{self, SnapshotStore},
    video::VideoAccount,
};
use chrono::{DateTime, Utc};
use http::HeaderValue;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    num::{NonZeroU32, NonZeroU64},
    sync::OnceLock,
    time::Duration,
};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
};

const RECENT_HISTORY_PAGES: usize = 12;
const RECENT_HISTORY_ITEMS: usize = 240;
const FOLLOW_CONCURRENCY: usize = 8;
const MAX_PLANNED_FOLLOW_PAGES: u64 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum BrowseKind {
    Anime,
    Film,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum FilmCategory {
    #[default]
    All,
    Movie,
    Series,
    Documentary,
    Variety,
}

impl FilmCategory {
    pub const ALL: [Self; 5] = [Self::All, Self::Movie, Self::Series, Self::Documentary, Self::Variety];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Movie => "电影",
            Self::Series => "电视剧",
            Self::Documentary => "纪录片",
            Self::Variety => "综艺",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum IndexCategory {
    Anime,
    Film(FilmCategory),
}

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq)]
pub struct PgcCard {
    pub target: SeasonLink,
    pub season_id: Option<NonZeroU64>,
    pub title: String,
    pub cover: Option<String>,
    pub badge: Option<String>,
    pub details: Vec<String>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct CardPage {
    pub cards: Vec<PgcCard>,
    pub has_next: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowFilter {
    All,
    #[default]
    Watching,
    Plan,
    Finished,
}

impl FollowFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Watching, Self::Plan, Self::Finished];

    pub fn status(self) -> Option<FollowStatus> {
        match self {
            Self::All => None,
            Self::Watching => Some(FollowStatus::Watching),
            Self::Plan => Some(FollowStatus::Plan),
            Self::Finished => Some(FollowStatus::Finished),
        }
    }

    pub fn matches(self, status: FollowStatus) -> bool {
        status != FollowStatus::Unfollowed && self.status().is_none_or(|selected| selected == status)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowSort {
    #[default]
    LastWatched,
    LastUpdated,
    FollowedAt,
}

impl FollowSort {
    pub const ALL: [Self; 3] = [Self::LastWatched, Self::LastUpdated, Self::FollowedAt];

    pub fn label(self, kind: BrowseKind) -> &'static str {
        match self {
            Self::LastWatched => "最近观看",
            Self::LastUpdated => "最近更新",
            Self::FollowedAt => match kind {
                BrowseKind::Anime => "追番时间",
                BrowseKind::Film => "追剧时间",
            },
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq)]
pub struct FollowedSeason {
    pub id: NonZeroU64,
    pub card: PgcCard,
    pub status: FollowStatus,
    pub total: Option<NonZeroU32>,
    pub latest: Option<NonZeroU32>,
    pub ongoing: bool,
    pub unread: bool,
    pub updated_at: Option<DateTime<Utc>>,
    pub position: Option<FollowPosition>,
    pub watch: Option<PgcWatch>,
    #[serde(default)]
    pub meta: Option<String>,
    #[serde(default)]
    pub progress_text: Option<String>,
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct FollowPosition {
    #[serde(default)]
    pub episode: Option<NonZeroU32>,
    #[serde(default)]
    pub elapsed: Option<Duration>,
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct PgcWatch {
    pub season: NonZeroU64,
    pub episode: NonZeroU64,
    pub number: Option<NonZeroU32>,
    pub viewed_at: DateTime<Utc>,
    pub progress: Option<Progress>,
    pub duration: Option<Duration>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FollowResume {
    pub account: NonZeroU64,
    pub watch: Option<PgcWatch>,
    pub position: Option<FollowPosition>,
}

impl FollowResume {
    pub fn select(self, season: &mut Season, playback_account: Option<NonZeroU64>) -> Option<Duration> {
        let remote = season.resume.filter(|_| playback_account == Some(self.account));
        let history = self.watch.map(|watch| SeasonResume {
            account: Some(self.account),
            episode: watch.episode,
            progress: watch.progress,
        });
        for resume in remote.into_iter().chain(history) {
            if let Some(selection) = season.sections.iter().enumerate().find_map(|(section, group)| {
                group
                    .episodes
                    .iter()
                    .position(|episode| episode.id == resume.episode && episode.bvid.is_some())
                    .map(|index| (section, index))
            }) {
                season.selected = Some(selection);
                return resume
                    .progress
                    .or_else(|| history.filter(|watch| watch.episode == resume.episode)?.progress)
                    .map(Progress::start);
            }
        }
        let position = self.position?;
        let index = match position.episode {
            Some(episode) => usize::try_from(episode.get() - 1).ok()?,
            None if position.elapsed.is_some() => 0,
            None => return None,
        };
        season.sections.first()?.episodes.get(index)?.bvid.as_ref()?;
        season.selected = Some((0, index));
        position.elapsed
    }
}

impl FollowedSeason {
    pub fn resume(&self, account: NonZeroU64) -> FollowResume {
        FollowResume {
            account,
            watch: self.watch,
            position: self.position(),
        }
    }

    pub fn position(&self) -> Option<FollowPosition> {
        self.watch
            .and_then(|watch| {
                let elapsed = match watch.progress {
                    Some(Progress::Elapsed(elapsed)) if !elapsed.is_zero() => Some(elapsed),
                    _ => None,
                };
                if watch.number.is_none() && elapsed.is_none() {
                    return None;
                }
                Some(FollowPosition { episode: watch.number, elapsed })
            })
            .or(self.position)
    }

    pub fn has_update(&self) -> bool {
        self.ongoing
            && (self.status != FollowStatus::Finished || self.unread)
            && match (self.latest, self.position().and_then(|position| position.episode)) {
                (Some(latest), Some(episode)) => episode < latest,
                _ => self.unread,
            }
    }

    pub fn is_complete(&self) -> bool {
        self.status == FollowStatus::Finished
            || (!self.ongoing
                && self.total.is_some_and(|total| {
                    self.watch.is_some_and(|watch| {
                        watch.progress == Some(Progress::Completed)
                            && watch.number.is_some_and(|episode| episode >= total)
                    })
                }))
    }

    pub fn completion(&self) -> Option<f32> {
        if self.is_complete() {
            return Some(1.);
        }
        if let Some(watch) = self.watch
            && watch.number.is_none()
        {
            return match (watch.progress, watch.duration) {
                (Some(Progress::Completed), _) => Some(1.),
                (Some(Progress::Elapsed(elapsed)), Some(duration)) if !duration.is_zero() => {
                    Some(elapsed.div_duration_f32(duration).min(1.))
                }
                _ => None,
            };
        }
        let total = self.total?.get();
        let watched = self
            .position()
            .and_then(|position| {
                let episode = position.episode?;
                let fraction =
                    self.watch
                        .filter(|watch| watch.number == Some(episode))
                        .map_or(0., |watch| match (watch.progress, watch.duration) {
                            (Some(Progress::Completed), _) => 1.,
                            (Some(Progress::Elapsed(elapsed)), Some(duration))
                                if !duration.is_zero() =>
                            {
                                elapsed.div_duration_f32(duration).min(1.)
                            }
                            _ => 0.,
                        });
                Some((episode.get() - 1) as f32 + fraction)
            })
            .unwrap_or(0.);
        Some((watched / total as f32).min(1.))
    }
}

pub struct FollowPage {
    pub items: Vec<FollowedSeason>,
    pub has_next: bool,
    pub total: Option<u64>,
}

#[derive(Clone)]
pub struct PgcWatchPage {
    pub scanned: usize,
    pub items: Vec<PgcWatch>,
    pub next: Option<HistoryPosition>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct FollowLibrary {
    pub account: NonZeroU64,
    pub items: Vec<FollowedSeason>,
    #[serde(skip)]
    pub history_error: Option<RequestError>,
}

#[derive(Clone)]
pub struct FollowChange {
    pub account: NonZeroU64,
    pub id: NonZeroU64,
    pub status: FollowStatus,
    pub kind: Option<BrowseKind>,
    entry: Option<FollowedSeason>,
}

impl FollowChange {
    pub fn new(
        account: NonZeroU64,
        id: NonZeroU64,
        status: FollowStatus,
        kind: Option<BrowseKind>,
    ) -> Self {
        Self { account, id, status, kind, entry: None }
    }

    pub fn with_card(
        account: NonZeroU64,
        id: NonZeroU64,
        status: FollowStatus,
        kind: BrowseKind,
        card: PgcCard,
    ) -> Self {
        let mut change = Self::new(account, id, status, Some(kind));
        if status != FollowStatus::Unfollowed {
            change.entry = Some(FollowedSeason {
                id,
                card,
                status,
                total: None,
                latest: None,
                ongoing: false,
                unread: false,
                updated_at: None,
                position: None,
                watch: None,
                meta: None,
                progress_text: None,
            });
        }
        change
    }

    pub fn for_season(account: NonZeroU64, season: &Season, status: FollowStatus) -> Self {
        let kind = match season.kind {
            SeasonKind::Anime => Some(BrowseKind::Anime),
            SeasonKind::Film => Some(BrowseKind::Film),
            SeasonKind::Course => None,
        };
        let Some(kind) = kind else {
            return Self::new(account, season.id, status, None);
        };
        let mut change = Self::with_card(
            account,
            season.id,
            status,
            kind,
            PgcCard {
                target: SeasonLink::Season(season.id),
                season_id: Some(season.id),
                title: season.title.clone(),
                cover: season.cover.clone(),
                badge: None,
                details: season.update.iter().cloned().collect(),
            },
        );
        if let Some(entry) = &mut change.entry {
            let episodes = season.sections.first().map(|section| &section.episodes);
            entry.position = season.resume.and_then(|resume| {
                let index = episodes?.iter().position(|episode| episode.id == resume.episode)?;
                Some(FollowPosition {
                    episode: Some(NonZeroU32::new(u32::try_from(index).ok()?.checked_add(1)?)?),
                    elapsed: resume.progress.map(Progress::start),
                })
            });
            entry.latest =
                episodes.and_then(|episodes| NonZeroU32::new(u32::try_from(episodes.len()).ok()?));
        }
        change
    }

    pub fn apply(&self, kind: BrowseKind, library: &mut FollowLibrary) -> bool {
        if library.account != self.account || self.kind.is_some_and(|target| target != kind) {
            return false;
        }
        if let Some(index) = library.items.iter().position(|item| item.id == self.id) {
            if self.status == FollowStatus::Unfollowed {
                library.items.remove(index);
                return true;
            }
            if library.items[index].status != self.status {
                library.items[index].status = self.status;
                return true;
            }
        } else if let Some(entry) = &self.entry {
            library.items.insert(0, entry.clone());
            return true;
        }
        false
    }

    pub fn write_through(&self, store: &dyn SnapshotStore, revision: u64) {
        for kind in [BrowseKind::Anime, BrowseKind::Film] {
            if self.kind.is_some_and(|target| target != kind) {
                continue;
            }
            snapshots::recent_follows(kind, self.account).remove(store);
            let key = snapshots::follows(kind, self.account);
            if let Some(mut library) = key.read(store).into_value()
                && self.apply(kind, &mut library)
            {
                key.write_at(store, revision, &library);
            }
        }
    }
}

#[derive(Default)]
pub struct FollowWatchTargets {
    seasons: OnceLock<HashSet<NonZeroU64>>,
    limit: Option<usize>,
}

impl FollowWatchTargets {
    pub fn set(&self, seasons: HashSet<NonZeroU64>) {
        let _ = self.seasons.set(seasons);
    }
}

pub struct FollowWatchHistory {
    watches: HashMap<NonZeroU64, PgcWatch>,
    error: Option<RequestError>,
}

impl FollowWatchHistory {
    pub fn is_complete(&self) -> bool {
        self.error.is_none()
    }

    pub fn get(&self, season: NonZeroU64) -> Option<PgcWatch> {
        self.watches.get(&season).copied()
    }
}

impl FollowLibrary {
    pub const CONTINUE_LIMIT: usize = 8;

    pub fn continue_watching(&self) -> Vec<&FollowedSeason> {
        self.select(FollowFilter::Watching, false, FollowSort::LastWatched)
            .into_iter()
            .filter(|item| item.watch.is_some() || item.position().is_some())
            .take(Self::CONTINUE_LIMIT)
            .collect()
    }

    pub fn select(
        &self,
        filter: FollowFilter,
        updates_only: bool,
        sort: FollowSort,
    ) -> Vec<&FollowedSeason> {
        let mut items: Vec<_> = self
            .items
            .iter()
            .filter(|item| filter.matches(item.status) && (!updates_only || item.has_update()))
            .collect();
        match sort {
            FollowSort::LastWatched => {
                items.sort_by_key(|item| Reverse(item.watch.map(|watch| watch.viewed_at)));
            }
            FollowSort::LastUpdated => items.sort_by_key(|item| Reverse(item.updated_at)),
            FollowSort::FollowedAt => {}
        }
        items
    }

    pub fn load(
        directory: &dyn SeasonDirectory,
        kind: BrowseKind,
        account: &VideoAccount<'_>,
        filter: FollowFilter,
        cancelled: impl Fn() -> bool + Sync,
    ) -> Result<Option<Self>, RequestError> {
        if cancelled() {
            return Ok(None);
        }
        let first = directory.pgc_follows(kind, 1, account.mid, account.cookie, filter.status())?;
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        let first_count = first.items.len() as u64;
        items.extend(first.items.into_iter().filter(|item| seen.insert(item.id)));
        if !first.has_next {
            return Ok(Some(Self { account: account.mid, items, history_error: None }));
        }
        if seen.is_empty() {
            return Err(RequestError::InvalidResponse("哔哩哔哩重复返回了同一页追番。".into()));
        }

        let context = crate::network::ReadContext::current();
        let status = filter.status();
        #[cfg(not(target_arch = "wasm32"))]
        let fetch_range = |start: u64, end: u64| -> Vec<(u64, Result<FollowPage, RequestError>)> {
            let count = usize::try_from(end.saturating_sub(start).saturating_add(1))
                .unwrap_or(FOLLOW_CONCURRENCY);
            let workers = FOLLOW_CONCURRENCY.min(count).max(1);
            let next = AtomicU64::new(start);
            let earliest_error = AtomicU64::new(u64::MAX);
            let results = Mutex::new(Vec::with_capacity(count));
            thread::scope(|scope| {
                for _ in 0..workers {
                    scope.spawn(|| {
                        context.run(|| {
                            loop {
                                if cancelled() {
                                    break;
                                }
                                let page = next.fetch_add(1, Ordering::Relaxed);
                                if page > end || page >= earliest_error.load(Ordering::Relaxed) {
                                    break;
                                }
                                let result = directory.pgc_follows(
                                    kind,
                                    page,
                                    account.mid,
                                    account.cookie,
                                    status,
                                );
                                if result.is_err() {
                                    earliest_error.fetch_min(page, Ordering::Relaxed);
                                }
                                let mut guard =
                                    results.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                                guard.push((page, result));
                            }
                        });
                    });
                }
            });
            let mut collected = results.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
            collected.sort_unstable_by_key(|(page, _)| *page);
            collected
        };
        #[cfg(target_arch = "wasm32")]
        let fetch_range = |start: u64, end: u64| -> Vec<(u64, Result<FollowPage, RequestError>)> {
            let count = usize::try_from(end.saturating_sub(start).saturating_add(1))
                .unwrap_or(FOLLOW_CONCURRENCY);
            let mut collected = Vec::with_capacity(count);
            context.run(|| {
                for page in start..=end {
                    if cancelled() {
                        break;
                    }
                    let result = directory.pgc_follows(kind, page, account.mid, account.cookie, status);
                    let failed = result.is_err();
                    collected.push((page, result));
                    if failed {
                        break;
                    }
                }
            });
            collected
        };

        let mut next_page = 2_u64;
        if let Some(total) = first.total
            && first_count > 0
        {
            let planned_last = total
                .div_ceil(first_count)
                .min(1 + MAX_PLANNED_FOLLOW_PAGES)
                .min(u64::from(u32::MAX));
            if planned_last >= next_page {
                let pages = fetch_range(next_page, planned_last);
                if cancelled() {
                    return Ok(None);
                }
                for (_, result) in pages {
                    let page = result?;
                    let before = seen.len();
                    items.extend(page.items.into_iter().filter(|item| seen.insert(item.id)));
                    if !page.has_next {
                        return Ok(Some(Self { account: account.mid, items, history_error: None }));
                    }
                    if before == seen.len() {
                        return Err(RequestError::InvalidResponse(
                            "哔哩哔哩重复返回了同一页追番。".into(),
                        ));
                    }
                }
                next_page = planned_last.saturating_add(1);
            }
        }

        loop {
            if cancelled() {
                return Ok(None);
            }
            if next_page > u64::from(u32::MAX) {
                return Err(RequestError::InvalidResponse("追番页码超出范围。".into()));
            }
            let batch_end = next_page
                .saturating_add(FOLLOW_CONCURRENCY as u64 - 1)
                .min(u64::from(u32::MAX));
            let pages = fetch_range(next_page, batch_end);
            if cancelled() {
                return Ok(None);
            }
            for (_, result) in pages {
                let page = result?;
                let before = seen.len();
                items.extend(page.items.into_iter().filter(|item| seen.insert(item.id)));
                if !page.has_next {
                    return Ok(Some(Self { account: account.mid, items, history_error: None }));
                }
                if before == seen.len() {
                    return Err(RequestError::InvalidResponse("哔哩哔哩重复返回了同一页追番。".into()));
                }
            }
            next_page = batch_end
                .checked_add(1)
                .ok_or_else(|| RequestError::InvalidResponse("追番页码超出范围。".into()))?;
        }
    }

    pub fn load_with_history(
        directory: &dyn SeasonDirectory,
        kind: BrowseKind,
        account: &VideoAccount<'_>,
        filter: FollowFilter,
        cancelled: impl Fn() -> bool + Sync,
    ) -> Result<Option<Self>, RequestError> {
        Self::load_watches(directory, kind, account, filter, FollowWatchTargets::default(), cancelled)
    }

    pub fn load_recent(
        directory: &dyn SeasonDirectory,
        kind: BrowseKind,
        account: &VideoAccount<'_>,
        cancelled: impl Fn() -> bool + Sync,
    ) -> Result<Option<Self>, RequestError> {
        let targets = FollowWatchTargets {
            limit: Some(Self::CONTINUE_LIMIT),
            ..Default::default()
        };
        let Some(mut library) =
            Self::load_watches(directory, kind, account, FollowFilter::Watching, targets, cancelled)?
        else {
            return Ok(None);
        };
        library.items = library.continue_watching().into_iter().cloned().collect();
        Ok(Some(library))
    }

    fn load_watches(
        directory: &dyn SeasonDirectory,
        kind: BrowseKind,
        account: &VideoAccount<'_>,
        filter: FollowFilter,
        targets: FollowWatchTargets,
        cancelled: impl Fn() -> bool + Sync,
    ) -> Result<Option<Self>, RequestError> {
        if cancelled() {
            return Ok(None);
        }
        let context = crate::network::ReadContext::current();
        #[cfg(not(target_arch = "wasm32"))]
        let (loaded, history) = {
            let stop_history = AtomicBool::new(false);
            thread::scope(|scope| {
                let history_handle = scope.spawn(|| {
                    context.run(|| {
                        Self::watch_history_for(directory, account.cookie, &targets, || {
                            cancelled() || stop_history.load(Ordering::Relaxed)
                        })
                    })
                });
                let loaded = Self::load(directory, kind, account, filter, &cancelled);
                match &loaded {
                    Ok(Some(library)) => {
                        targets.set(library.items.iter().map(|item| item.id).collect());
                    }
                    Ok(None) | Err(_) => {
                        stop_history.store(true, Ordering::Relaxed);
                    }
                }
                let history = history_handle.join().ok();
                (loaded, history)
            })
        };
        #[cfg(target_arch = "wasm32")]
        let (loaded, history) = {
            let loaded = Self::load(directory, kind, account, filter, &cancelled);
            let history = match &loaded {
                Ok(Some(library)) if !cancelled() => {
                    targets.set(library.items.iter().map(|item| item.id).collect());
                    Some(context.run(|| {
                        Self::watch_history_for(directory, account.cookie, &targets, &cancelled)
                    }))
                }
                _ => None,
            };
            (loaded, history)
        };
        let Some(mut library) = loaded? else {
            return Ok(None);
        };
        if cancelled() {
            return Ok(None);
        }
        if let Some(history) = history {
            library.merge_history(history);
        }
        Ok(Some(library))
    }

    pub fn watch_history(
        directory: &dyn SeasonDirectory,
        cookie: &HeaderValue,
        seasons: HashSet<NonZeroU64>,
        cancelled: impl Fn() -> bool,
    ) -> FollowWatchHistory {
        let targets = FollowWatchTargets::default();
        targets.set(seasons);
        Self::watch_history_for(directory, cookie, &targets, cancelled)
    }

    pub fn watch_history_for(
        directory: &dyn SeasonDirectory,
        cookie: &HeaderValue,
        targets: &FollowWatchTargets,
        cancelled: impl Fn() -> bool,
    ) -> FollowWatchHistory {
        let mut history = FollowWatchHistory { watches: HashMap::new(), error: None };
        let mut positions = Vec::new();
        let mut scanned = 0usize;
        for _ in 0..RECENT_HISTORY_PAGES {
            if scanned >= RECENT_HISTORY_ITEMS || cancelled() {
                break;
            }
            if let Some(seasons) = targets.seasons.get()
                && match targets.limit {
                    Some(limit) if limit < seasons.len() => {
                        history
                            .watches
                            .keys()
                            .filter(|id| seasons.contains(*id))
                            .take(limit)
                            .count()
                            == limit
                    }
                    _ => seasons.iter().all(|id| history.watches.contains_key(id)),
                }
            {
                break;
            }
            let result = match directory.pgc_watch_page(positions.last().copied(), cookie) {
                Ok(result) => result,
                Err(error) => {
                    history.error = Some(error);
                    break;
                }
            };
            scanned = scanned.saturating_add(result.scanned);
            for watch in result.items {
                history.watches.entry(watch.season).or_insert(watch);
            }
            let Some(next) = result.next.filter(|next| !positions.contains(next)) else {
                break;
            };
            positions.push(next);
        }
        if let Some(seasons) = targets.seasons.get() {
            history.watches.retain(|id, _| seasons.contains(id));
        }
        history
    }

    pub fn merge_history(&mut self, mut history: FollowWatchHistory) {
        for item in &mut self.items {
            item.watch = history.watches.remove(&item.id);
        }
        self.history_error = history.error;
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Default, PartialEq, Eq)]
pub struct IndexFilters(pub Vec<IndexGroup>);

#[derive(Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct IndexGroup {
    name: String,
    field: IndexField,
    #[serde(deserialize_with = "index_options")]
    options: Vec<IndexOption>,
    #[serde(skip)]
    selected: Vec<usize>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq, Hash)]
pub enum IndexField {
    Order,
    Region,
    Style,
    Year,
    Status,
    Version,
    Filter(String),
    ReleaseDate,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct IndexOption {
    pub name: String,
    pub keyword: String,
    pub sort: Option<String>,
}

fn index_options<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<IndexOption>, D::Error> {
    let options: Vec<IndexOption> = serde::Deserialize::deserialize(deserializer)?;
    if options.is_empty() {
        return Err(serde::de::Error::custom("empty index group"));
    }
    Ok(options)
}

impl IndexGroup {
    pub fn new(name: String, field: IndexField, options: Vec<IndexOption>) -> Option<Self> {
        if options.is_empty() {
            return None;
        }
        Some(Self { name, field, options, selected: Vec::new() })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn field(&self) -> &IndexField {
        &self.field
    }

    pub fn selected_option(&self) -> &IndexOption {
        &self.options[self.selected()]
    }

    pub fn active_option(&self) -> Option<&IndexOption> {
        self.selected.first().map(|&i| &self.options[i])
    }

    pub fn options(&self) -> impl Iterator<Item = &str> {
        self.options.iter().map(|option| option.name.as_str())
    }

    pub fn items(&self) -> &[IndexOption] {
        &self.options
    }

    pub fn selected(&self) -> usize {
        self.selected.first().copied().unwrap_or(0)
    }

    pub fn selections(&self) -> &[usize] {
        if self.selected.is_empty() {
            &[0]
        } else {
            &self.selected
        }
    }

    pub fn active_options(&self) -> impl Iterator<Item = &IndexOption> {
        self.selected.iter().map(|&i| &self.options[i])
    }

    pub fn is_year(&self) -> bool {
        matches!(self.field, IndexField::Year | IndexField::ReleaseDate)
    }

    fn set(&mut self, indices: Vec<usize>) -> bool {
        if self.selected == indices {
            return false;
        }
        self.selected = indices;
        true
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct IndexPageSnapshot {
    filters: IndexFilters,
    page: CardPage,
}

impl IndexPageSnapshot {
    pub fn new(filters: IndexFilters, page: CardPage) -> Self {
        Self { filters, page }
    }

    pub fn for_query(self, filters: &IndexFilters) -> Option<CardPage> {
        self.filters.same_query(filters).then_some(self.page)
    }
}

impl IndexFilters {
    pub fn is_default(&self) -> bool {
        self.0.iter().all(|group| group.active_option().is_none())
    }

    pub fn retain_selections(&mut self, previous: &Self) {
        for group in &mut self.0 {
            let Some(prior) = previous.0.iter().find(|prior| prior.field == group.field) else {
                continue;
            };
            group.selected = group
                .options
                .iter()
                .enumerate()
                .skip(1)
                .filter_map(|(i, option)| {
                    prior
                        .active_options()
                        .any(|old| old.keyword == option.keyword && old.sort == option.sort)
                        .then_some(i)
                })
                .collect();
            if group.is_year() && group.selected.len() > 1 {
                group.selected =
                    (group.selected[0]..=group.selected[group.selected.len() - 1]).collect();
            }
        }
    }

    pub fn same_query(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self.0.iter().all(|group| {
                other.0.iter().any(|prior| {
                    group.field == prior.field
                        && group.selections().len() == prior.selections().len()
                        && group.selections().iter().all(|&i| {
                            let option = &group.options[i];
                            prior.selections().iter().any(|&j| {
                                let selected = &prior.options[j];
                                option.keyword == selected.keyword && option.sort == selected.sort
                            })
                        })
                })
            })
    }

    pub fn groups(&self) -> &[IndexGroup] {
        &self.0
    }

    pub fn select(&mut self, group: usize, option: usize) -> bool {
        let Some(group) = self.0.get_mut(group) else {
            return false;
        };
        if option >= group.options.len() {
            return false;
        }
        group.set(if option == 0 { Vec::new() } else { vec![option] })
    }

    pub fn toggle(&mut self, group: usize, option: usize) -> bool {
        let Some(g) = self.0.get_mut(group) else {
            return false;
        };
        if option == 0 || matches!(g.field, IndexField::Order) || g.is_year() {
            return self.select(group, option);
        }
        if option >= g.options.len() {
            return false;
        }
        match g.selected.binary_search(&option) {
            Ok(i) => {
                g.selected.remove(i);
            }
            Err(i) => g.selected.insert(i, option),
        }
        true
    }

    pub fn select_years(&mut self, group: usize, a: usize, b: usize) -> bool {
        let Some(g) = self.0.get_mut(group) else {
            return false;
        };
        if !g.is_year() || a.min(b) == 0 || a.max(b) >= g.options.len() {
            return false;
        }
        g.set((a.min(b)..=a.max(b)).collect())
    }

    pub fn reset(&mut self) -> bool {
        let mut changed = false;
        for group in &mut self.0 {
            if !matches!(group.field, IndexField::Order) && group.active_option().is_some() {
                group.selected.clear();
                changed = true;
            }
        }
        changed
    }
}

mod index;
pub use index::IndexPosition;

pub trait SeasonDirectory: Send + Sync {
    fn pgc_recommendations(
        &self,
        kind: BrowseKind,
        page: NonZeroU32,
        cookie: Option<&HeaderValue>,
    ) -> Result<CardPage, RequestError>;

    fn pgc_watch_page(
        &self,
        after: Option<HistoryPosition>,
        cookie: &HeaderValue,
    ) -> Result<PgcWatchPage, RequestError>;

    fn pgc_index_filters(
        &self,
        category: IndexCategory,
        cookie: Option<&HeaderValue>,
    ) -> Result<IndexFilters, RequestError>;

    fn pgc_index_page(
        &self,
        category: IndexCategory,
        filters: &IndexFilters,
        page: NonZeroU32,
        cookie: Option<&HeaderValue>,
    ) -> Result<CardPage, RequestError>;

    fn pgc_follows(
        &self,
        kind: BrowseKind,
        page: u64,
        uid: NonZeroU64,
        cookie: &HeaderValue,
        status: Option<FollowStatus>,
    ) -> Result<FollowPage, RequestError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn season(id: u64) -> FollowedSeason {
        let id = NonZeroU64::new(id).unwrap();
        FollowedSeason {
            id,
            card: PgcCard {
                target: SeasonLink::Season(id),
                season_id: Some(id),
                title: id.to_string(),
                cover: None,
                badge: None,
                details: Vec::new(),
            },
            status: FollowStatus::Watching,
            total: None,
            latest: None,
            ongoing: false,
            unread: false,
            updated_at: None,
            position: None,
            watch: None,
            meta: None,
            progress_text: None,
        }
    }

    #[derive(Default)]
    struct MockDirectory {
        pages: Vec<Vec<u64>>,
        reported_total: Option<u64>,
        duplicate_page: Option<u64>,
        history_pages: Vec<Vec<(u64, i64)>>,
        follow_delay_ms: u64,
        history_delay_ms: u64,
        follow_inflight: AtomicUsize,
        history_inflight: AtomicUsize,
        overlapped: AtomicBool,
        history_calls: AtomicUsize,
    }

    impl SeasonDirectory for MockDirectory {
        fn pgc_recommendations(
            &self,
            _: BrowseKind,
            _: NonZeroU32,
            _: Option<&HeaderValue>,
        ) -> Result<CardPage, RequestError> {
            unreachable!()
        }

        fn pgc_index_filters(
            &self,
            _: IndexCategory,
            _: Option<&HeaderValue>,
        ) -> Result<IndexFilters, RequestError> {
            unreachable!()
        }

        fn pgc_index_page(
            &self,
            _: IndexCategory,
            _: &IndexFilters,
            _: NonZeroU32,
            _: Option<&HeaderValue>,
        ) -> Result<CardPage, RequestError> {
            unreachable!()
        }

        fn pgc_follows(
            &self,
            _: BrowseKind,
            page: u64,
            _: NonZeroU64,
            _: &HeaderValue,
            _: Option<FollowStatus>,
        ) -> Result<FollowPage, RequestError> {
            self.follow_inflight.fetch_add(1, Ordering::SeqCst);
            if self.history_inflight.load(Ordering::SeqCst) > 0 {
                self.overlapped.store(true, Ordering::SeqCst);
            }
            let delay = self
                .follow_delay_ms
                .saturating_add((self.pages.len() as u64).saturating_sub(page).saturating_mul(5));
            if delay > 0 {
                thread::sleep(Duration::from_millis(delay));
            }
            if self.history_inflight.load(Ordering::SeqCst) > 0 {
                self.overlapped.store(true, Ordering::SeqCst);
            }
            self.follow_inflight.fetch_sub(1, Ordering::SeqCst);
            if self.duplicate_page == Some(page) {
                return Ok(FollowPage {
                    items: vec![season(1)],
                    has_next: true,
                    total: self.reported_total,
                });
            }
            let index = usize::try_from(page.saturating_sub(1)).unwrap_or(usize::MAX);
            let ids = self.pages.get(index).cloned().unwrap_or_default();
            let has_next = index + 1 < self.pages.len();
            Ok(FollowPage {
                items: ids.into_iter().map(season).collect(),
                has_next,
                total: self.reported_total,
            })
        }

        fn pgc_watch_page(
            &self,
            after: Option<HistoryPosition>,
            _: &HeaderValue,
        ) -> Result<PgcWatchPage, RequestError> {
            let call = self.history_calls.fetch_add(1, Ordering::SeqCst);
            self.history_inflight.fetch_add(1, Ordering::SeqCst);
            if self.follow_inflight.load(Ordering::SeqCst) > 0 {
                self.overlapped.store(true, Ordering::SeqCst);
            }
            if self.history_delay_ms > 0 {
                thread::sleep(Duration::from_millis(self.history_delay_ms));
            }
            if self.follow_inflight.load(Ordering::SeqCst) > 0 {
                self.overlapped.store(true, Ordering::SeqCst);
            }
            self.history_inflight.fetch_sub(1, Ordering::SeqCst);
            let page = after.map_or(0, |pos| pos.item_id as usize);
            let items = self
                .history_pages
                .get(page)
                .into_iter()
                .flatten()
                .map(|&(season_id, ts)| PgcWatch {
                    season: NonZeroU64::new(season_id).unwrap(),
                    episode: NonZeroU64::MIN,
                    number: Some(NonZeroU32::MIN),
                    viewed_at: DateTime::<Utc>::from_timestamp(ts, 0).unwrap(),
                    progress: None,
                    duration: None,
                })
                .collect();
            let next = (page + 1 < self.history_pages.len()).then(|| HistoryPosition {
                item_id: (page + 1) as u64,
                viewed_at: NonZeroU64::new(1000 - page as u64).unwrap(),
                business: None,
            });
            let _ = call;
            Ok(PgcWatchPage {
                scanned: self.history_pages.get(page).map_or(0, Vec::len),
                items,
                next,
            })
        }
    }

    #[test]
    fn follow_library_load_preserves_page_order_and_handles_tail_duplicates_and_cancel() {
        let cookie = HeaderValue::from_static("SESSDATA=test");
        let account = VideoAccount {
            mid: NonZeroU64::MIN,
            cookie: &cookie,
            csrf: None,
            access_key: None,
        };
        let dir = MockDirectory {
            pages: vec![vec![1, 2], vec![3, 4], vec![4, 5], vec![6, 7], vec![8]],
            reported_total: Some(6),
            duplicate_page: None,
            history_pages: vec![],
            follow_delay_ms: 5,
            history_delay_ms: 0,
            follow_inflight: AtomicUsize::new(0),
            history_inflight: AtomicUsize::new(0),
            overlapped: AtomicBool::new(false),
            history_calls: AtomicUsize::new(0),
        };
        let loaded = FollowLibrary::load(&dir, BrowseKind::Anime, &account, FollowFilter::All, || false)
            .unwrap()
            .unwrap();
        let ids: Vec<_> = loaded.items.iter().map(|item| item.id.get()).collect();
        assert_eq!(ids, [1, 2, 3, 4, 5, 6, 7, 8]);

        let no_total = MockDirectory { reported_total: None, ..dir };
        let loaded =
            FollowLibrary::load(&no_total, BrowseKind::Anime, &account, FollowFilter::All, || false)
                .unwrap()
                .unwrap();
        let ids: Vec<_> = loaded.items.iter().map(|item| item.id.get()).collect();
        assert_eq!(ids, [1, 2, 3, 4, 5, 6, 7, 8]);

        let dup = MockDirectory { duplicate_page: Some(2), ..no_total };
        assert!(matches!(
            FollowLibrary::load(&dup, BrowseKind::Anime, &account, FollowFilter::All, || false),
            Err(RequestError::InvalidResponse(_))
        ));

        assert!(
            FollowLibrary::load(&dup, BrowseKind::Anime, &account, FollowFilter::All, || true)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn sparse_watch_history_bounds_raw_entries_and_short_pages() {
        let cookie = HeaderValue::from_static("test");
        for (size, expected) in [(30, 8), (20, 12), (5, 12)] {
            let directory = MockDirectory {
                history_pages: vec![vec![(99, 10); size]; 14],
                ..Default::default()
            };
            let history = FollowLibrary::watch_history(
                &directory,
                &cookie,
                HashSet::from([NonZeroU64::MIN]),
                || false,
            );
            assert!(history.watches.is_empty());
            assert!(history.is_complete());
            assert_eq!(directory.history_calls.load(Ordering::SeqCst), expected);
        }
    }

    #[test]
    fn recent_history_stops_after_eight_distinct_watched_seasons() {
        let dir = MockDirectory {
            pages: vec![],
            reported_total: None,
            duplicate_page: None,
            history_pages: vec![
                vec![(100, 99), (1, 98), (1, 97)],
                (2..=8).map(|id| (id, 96 - id as i64)).collect(),
                vec![(9, 77)],
            ],
            follow_delay_ms: 0,
            history_delay_ms: 0,
            follow_inflight: AtomicUsize::new(0),
            history_inflight: AtomicUsize::new(0),
            overlapped: AtomicBool::new(false),
            history_calls: AtomicUsize::new(0),
        };
        let targets = FollowWatchTargets {
            limit: Some(FollowLibrary::CONTINUE_LIMIT),
            ..Default::default()
        };
        targets.set((1..=9).filter_map(NonZeroU64::new).collect());
        let cookie = HeaderValue::from_static("test");
        let history = FollowLibrary::watch_history_for(&dir, &cookie, &targets, || false);
        assert_eq!(dir.history_calls.load(Ordering::SeqCst), 2);
        assert_eq!(history.watches.len(), 8);
        assert_eq!(history.watches[&NonZeroU64::MIN].viewed_at.timestamp(), 98);
    }

    #[test]
    fn follow_library_load_with_history_overlaps_and_stops_early_on_empty_follows() {
        let cookie = HeaderValue::from_static("SESSDATA=test");
        let account = VideoAccount {
            mid: NonZeroU64::MIN,
            cookie: &cookie,
            csrf: None,
            access_key: None,
        };
        let dir = MockDirectory {
            pages: vec![vec![1, 2], vec![3, 4], vec![5, 6]],
            reported_total: Some(6),
            duplicate_page: None,
            history_pages: vec![vec![(5, 500), (99, 900)], vec![(2, 200), (5, 100)]],
            follow_delay_ms: 25,
            history_delay_ms: 25,
            follow_inflight: AtomicUsize::new(0),
            history_inflight: AtomicUsize::new(0),
            overlapped: AtomicBool::new(false),
            history_calls: AtomicUsize::new(0),
        };
        let loaded = FollowLibrary::load_with_history(
            &dir,
            BrowseKind::Anime,
            &account,
            FollowFilter::All,
            || false,
        )
        .unwrap()
        .unwrap();
        assert!(dir.overlapped.load(Ordering::SeqCst));
        assert_eq!(
            loaded.items.iter().map(|i| i.id.get()).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5, 6]
        );
        assert_eq!(loaded.items[1].watch.unwrap().viewed_at.timestamp(), 200);
        assert_eq!(loaded.items[4].watch.unwrap().viewed_at.timestamp(), 500);
        assert!(loaded.items[0].watch.is_none());

        let empty = MockDirectory {
            pages: vec![vec![]],
            reported_total: Some(0),
            duplicate_page: None,
            history_pages: vec![vec![(1, 100)], vec![(2, 200)], vec![(3, 300)], vec![(4, 400)]],
            follow_delay_ms: 0,
            history_delay_ms: 20,
            follow_inflight: AtomicUsize::new(0),
            history_inflight: AtomicUsize::new(0),
            overlapped: AtomicBool::new(false),
            history_calls: AtomicUsize::new(0),
        };
        let empty_lib = FollowLibrary::load_with_history(
            &empty,
            BrowseKind::Anime,
            &account,
            FollowFilter::All,
            || false,
        )
        .unwrap()
        .unwrap();
        assert!(empty_lib.items.is_empty());
        assert!(empty.history_calls.load(Ordering::SeqCst) <= 1);
    }
}
