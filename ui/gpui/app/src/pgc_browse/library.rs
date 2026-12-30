use ui_core::network::{Priority, ReadExecutor};
use ui_core::time::Instant;
use std::{
    cell::OnceCell,
    collections::BTreeMap,
    num::NonZeroU64,
    ops::Range,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use app_core::{
    RequestError,
    accounts::{Identity, Purpose},
    pgc::{FollowStatus, SeasonLink},
    pgc_browse::{
        FollowChange, FollowFilter, FollowLibrary, FollowSort, FollowWatchHistory, FollowWatchTargets,
        FollowedSeason,
    },
    snapshots::{self, FOLLOW_POLICY, SnapshotStore},
};
use gpui_kit::{
    Anchor, Bounds, Context, Div, Pixels, ScrollHandle, Task, Window,
    assets::IconName,
    canvas,
    component::{
        ActiveTheme,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div, point,
    prelude::*,
    px, relative, rems, rgb, size,
};

use super::{BrowseKind, FollowCardPresentation, PgcCardPreview, PgcCardStyle};
pub(super) use ui_core::format::episode_unit;
use ui_core::accounts::VideoIdentity;
use ui_core::content_links::SeasonOpen;
use ui_core::{actions::OpenSettings, navigation::SettingsSection as Section};

use ui_core::snapshot::{FollowSnapshotChanged, LoadMode, publish_follow_change};
use crate::{
    MainView,
    content::{CardGrid, copy_link_menu},
    ui::{
        self, Palette,
        browse::{BrowseSections, StripPlacement, filter_button, scroll_by, sub_tab, sub_tab_bar},
        reveal::CoverReveal,
    },
};

const UNDO_WINDOW: Duration = Duration::from_secs(5);

#[derive(PartialEq, Eq)]
struct RailPoster {
    id: NonZeroU64,
    url: Option<String>,
    title: String,
}

#[derive(Default)]
pub(super) struct RailReveal {
    posters: Rc<[RailPoster]>,
    titles: Option<super::TitleLayout>,
    covers: CoverReveal,
}

impl RailReveal {
    fn prepare(&mut self, posters: &Rc<[RailPoster]>) {
        if self.posters != *posters {
            self.covers.retain_shown(
                posters
                    .iter()
                    .map(|poster| self.posters.iter().position(|previous| previous == poster)),
            );
            self.posters = posters.clone();
            self.titles = None;
        }
    }
}

fn continue_following_rail(rail: &ScrollHandle, row: Div) -> gpui_kit::Stateful<Div> {
    ui::browse::horizontal_strip(
        div().id("continue-following").group("continue-following"),
        row.id("continue-following-rail").flex().w_full(),
        rail,
    )
}

fn visible_rail_posters(
    bounds: Bounds<Pixels>,
    viewport: Bounds<Pixels>,
    count: usize,
    width: Pixels,
    gap: Pixels,
) -> Range<usize> {
    let visible = |index| {
        Bounds::new(
            bounds.origin + point((width + gap) * index as f32, px(0.)),
            size(width, bounds.size.height),
        )
        .intersects(&viewport)
    };
    let first = (0..count).find(|&index| visible(index)).unwrap_or(count);
    let end = (first..count).find(|&index| !visible(index)).unwrap_or(count);
    first..end
}

pub(crate) struct PgcLibrary {
    updates_only: bool,
    sort: FollowSort,
    anime: FollowList,
    film: FollowList,
    rail: ScrollHandle,
    revision: u64,
}

impl Default for PgcLibrary {
    fn default() -> Self {
        Self {
            updates_only: false,
            sort: FollowSort::default(),
            anime: FollowList::default(),
            film: FollowList::default(),
            rail: ScrollHandle::new(),
            revision: 0,
        }
    }
}

#[derive(Default)]
struct FollowList {
    load: FollowLoad,
    cover_revision: u64,
    writes: BTreeMap<NonZeroU64, FollowWrite>,
    notice: Option<String>,
}

enum StagedRefresh {
    LoadingHistory { _fetch: FollowFetch },
    NeedsRevalidate,
    HistoryFailed,
}

#[derive(Default)]
enum ReadyRefresh {
    #[default]
    Idle,
    NeedsRevalidate,
    Fetching {
        _fetch: FollowFetch,
    },
}

enum FollowLoad {
    Empty {
        unapplied: Vec<FollowChange>,
    },
    Failed {
        error: RequestError,
        unapplied: Vec<FollowChange>,
    },
    LoadingList {
        _fetch: FollowFetch,
        unapplied: Vec<FollowChange>,
    },
    Staged {
        library: FollowLibrary,
        refresh: StagedRefresh,
        unapplied: Vec<FollowChange>,
    },
    Ready {
        library: FollowLibrary,
        cache_revision: Option<u64>,
        loaded_at: Option<Instant>,
        refresh: ReadyRefresh,
    },
}

impl Default for FollowLoad {
    fn default() -> Self {
        Self::Empty { unapplied: Vec::new() }
    }
}

enum ContinueWatching<'a> {
    Ready(Vec<&'a FollowedSeason>),
    Loading(usize),
    Hidden,
}

impl FollowList {
    fn library(&self) -> Option<&FollowLibrary> {
        match &self.load {
            FollowLoad::Empty { .. } | FollowLoad::Failed { .. } | FollowLoad::LoadingList { .. } => {
                None
            }
            FollowLoad::Staged { library, .. } | FollowLoad::Ready { library, .. } => Some(library),
        }
    }

    fn library_mut(&mut self) -> Option<&mut FollowLibrary> {
        match &mut self.load {
            FollowLoad::Empty { .. } | FollowLoad::Failed { .. } | FollowLoad::LoadingList { .. } => {
                None
            }
            FollowLoad::Staged { library, .. } | FollowLoad::Ready { library, .. } => Some(library),
        }
    }

    fn is_fetching(&self) -> bool {
        match &self.load {
            FollowLoad::LoadingList { .. }
            | FollowLoad::Staged { refresh: StagedRefresh::LoadingHistory { .. }, .. }
            | FollowLoad::Ready { refresh: ReadyRefresh::Fetching { .. }, .. } => true,
            FollowLoad::Empty { .. }
            | FollowLoad::Failed { .. }
            | FollowLoad::Staged {
                refresh: StagedRefresh::NeedsRevalidate | StagedRefresh::HistoryFailed,
                ..
            }
            | FollowLoad::Ready {
                refresh: ReadyRefresh::Idle | ReadyRefresh::NeedsRevalidate,
                ..
            } => false,
        }
    }

    fn needs_revalidate(&self) -> bool {
        match &self.load {
            FollowLoad::Staged { refresh: StagedRefresh::NeedsRevalidate, .. }
            | FollowLoad::Ready { refresh: ReadyRefresh::NeedsRevalidate, .. } => true,
            FollowLoad::Empty { .. }
            | FollowLoad::Failed { .. }
            | FollowLoad::LoadingList { .. }
            | FollowLoad::Staged {
                refresh: StagedRefresh::LoadingHistory { .. } | StagedRefresh::HistoryFailed,
                ..
            }
            | FollowLoad::Ready {
                refresh: ReadyRefresh::Idle | ReadyRefresh::Fetching { .. },
                ..
            } => false,
        }
    }

    fn mark_revalidate(&mut self) {
        match &mut self.load {
            FollowLoad::Staged { refresh, .. } => {
                if !matches!(refresh, StagedRefresh::LoadingHistory { .. }) {
                    *refresh = StagedRefresh::NeedsRevalidate;
                }
            }
            FollowLoad::Ready { refresh, .. } => {
                if !matches!(refresh, ReadyRefresh::Fetching { .. }) {
                    *refresh = ReadyRefresh::NeedsRevalidate;
                }
            }
            FollowLoad::Empty { .. } | FollowLoad::Failed { .. } | FollowLoad::LoadingList { .. } => {}
        }
    }

    fn cancel_fetch(&mut self, mark_revalidate: bool) {
        self.load = match std::mem::take(&mut self.load) {
            FollowLoad::LoadingList { unapplied, .. } => FollowLoad::Empty { unapplied },
            FollowLoad::Staged { library, refresh, unapplied } => {
                let refresh = match refresh {
                    StagedRefresh::LoadingHistory { .. } => StagedRefresh::NeedsRevalidate,
                    StagedRefresh::NeedsRevalidate => StagedRefresh::NeedsRevalidate,
                    StagedRefresh::HistoryFailed => {
                        if mark_revalidate {
                            StagedRefresh::NeedsRevalidate
                        } else {
                            StagedRefresh::HistoryFailed
                        }
                    }
                };
                FollowLoad::Staged { library, refresh, unapplied }
            }
            FollowLoad::Ready { library, cache_revision, loaded_at, refresh } => {
                let refresh = match refresh {
                    ReadyRefresh::Fetching { .. } => {
                        if mark_revalidate {
                            ReadyRefresh::NeedsRevalidate
                        } else {
                            ReadyRefresh::Idle
                        }
                    }
                    ReadyRefresh::NeedsRevalidate => ReadyRefresh::NeedsRevalidate,
                    ReadyRefresh::Idle => {
                        if mark_revalidate {
                            ReadyRefresh::NeedsRevalidate
                        } else {
                            ReadyRefresh::Idle
                        }
                    }
                };
                FollowLoad::Ready { library, cache_revision, loaded_at, refresh }
            }
            other @ (FollowLoad::Empty { .. } | FollowLoad::Failed { .. }) => other,
        };
    }

    fn start_fetch(&mut self, fetch: FollowFetch) {
        self.load = match std::mem::take(&mut self.load) {
            FollowLoad::Empty { unapplied }
            | FollowLoad::Failed { unapplied, .. }
            | FollowLoad::LoadingList { unapplied, .. } => {
                FollowLoad::LoadingList { _fetch: fetch, unapplied }
            }
            FollowLoad::Staged { library, unapplied, .. } => FollowLoad::Staged {
                library,
                refresh: StagedRefresh::LoadingHistory { _fetch: fetch },
                unapplied,
            },
            FollowLoad::Ready { library, cache_revision, loaded_at, .. } => FollowLoad::Ready {
                library,
                cache_revision,
                loaded_at,
                refresh: ReadyRefresh::Fetching { _fetch: fetch },
            },
        };
    }

    fn abort_fetch(&mut self, error: Option<RequestError>) {
        self.load = match std::mem::take(&mut self.load) {
            FollowLoad::LoadingList { unapplied, .. } => match error {
                Some(error) => FollowLoad::Failed { error, unapplied },
                None => FollowLoad::Empty { unapplied },
            },
            FollowLoad::Staged { library, unapplied, .. } => FollowLoad::Staged {
                library,
                refresh: StagedRefresh::NeedsRevalidate,
                unapplied,
            },
            FollowLoad::Ready { library, cache_revision, loaded_at, .. } => FollowLoad::Ready {
                library,
                cache_revision,
                loaded_at,
                refresh: ReadyRefresh::Idle,
            },
            other @ (FollowLoad::Empty { .. } | FollowLoad::Failed { .. }) => other,
        };
    }

    fn push_unapplied(&mut self, change: FollowChange) {
        let unapplied = match &mut self.load {
            FollowLoad::Empty { unapplied }
            | FollowLoad::Failed { unapplied, .. }
            | FollowLoad::LoadingList { unapplied, .. }
            | FollowLoad::Staged { unapplied, .. } => unapplied,
            FollowLoad::Ready { .. } => return,
        };
        unapplied.retain(|prior| prior.id != change.id);
        unapplied.push(change);
    }

    fn continue_watching(&self, logged_in: bool) -> ContinueWatching<'_> {
        self.continue_watching_state(self.is_fetching(), logged_in)
    }

    fn continue_watching_state(&self, loading: bool, logged_in: bool) -> ContinueWatching<'_> {
        match &self.load {
            FollowLoad::Ready { library, .. } => {
                let items = library.continue_watching();
                if items.is_empty() {
                    ContinueWatching::Hidden
                } else {
                    ContinueWatching::Ready(items)
                }
            }
            FollowLoad::Staged { library, .. } if loading => {
                let count = library
                    .select(FollowFilter::Watching, false, FollowSort::LastWatched)
                    .len()
                    .min(FollowLibrary::CONTINUE_LIMIT);
                if count == 0 {
                    ContinueWatching::Hidden
                } else {
                    ContinueWatching::Loading(count)
                }
            }
            FollowLoad::Empty { .. } | FollowLoad::LoadingList { .. } if loading && logged_in => {
                ContinueWatching::Loading(FollowLibrary::CONTINUE_LIMIT)
            }
            FollowLoad::Empty { .. }
            | FollowLoad::Failed { .. }
            | FollowLoad::LoadingList { .. }
            | FollowLoad::Staged { .. } => ContinueWatching::Hidden,
        }
    }

    fn stage(&mut self, library: FollowLibrary) -> Option<FollowLibrary> {
        if matches!(self.load, FollowLoad::Ready { .. }) {
            return Some(library);
        }
        self.load = match std::mem::take(&mut self.load) {
            FollowLoad::LoadingList { _fetch, unapplied } => FollowLoad::Staged {
                library,
                refresh: StagedRefresh::LoadingHistory { _fetch },
                unapplied,
            },
            FollowLoad::Staged { refresh, unapplied, .. } => {
                FollowLoad::Staged { library, refresh, unapplied }
            }
            FollowLoad::Empty { unapplied } | FollowLoad::Failed { unapplied, .. } => {
                FollowLoad::Staged {
                    library,
                    refresh: StagedRefresh::NeedsRevalidate,
                    unapplied,
                }
            }
            FollowLoad::Ready { .. } => unreachable!(),
        };
        self.cover_revision = self.cover_revision.wrapping_add(1);
        None
    }

    fn begin(
        &mut self,
        store: &dyn SnapshotStore,
        kind: BrowseKind,
        uid: NonZeroU64,
        forced: bool,
    ) -> (bool, bool) {
        let mode = if forced { LoadMode::Refresh } else { LoadMode::Open };
        let revision = store.revision();
        let (cached, fetch) = mode.plan(|| {
            snapshots::follows(kind, uid)
                .read(store)
                .and_then(|library| (library.account == uid).then_some(library))
        });
        let mut hydrated = false;
        if self.library().is_none()
            && let Some(cached) = cached
        {
            self.hydrate(cached, revision);
            hydrated = true;
        }
        let fresh_in_memory = !forced
            && match &self.load {
                FollowLoad::Ready { loaded_at: Some(at), .. } => at.elapsed() < FOLLOW_POLICY.fresh_for,
                FollowLoad::Empty { .. }
                | FollowLoad::Failed { .. }
                | FollowLoad::LoadingList { .. }
                | FollowLoad::Staged { .. }
                | FollowLoad::Ready { loaded_at: None, .. } => false,
            };
        (hydrated, fetch && !fresh_in_memory)
    }

    fn hydrate(&mut self, library: FollowLibrary, revision: u64) {
        self.load = FollowLoad::Ready {
            library,
            cache_revision: Some(revision),
            loaded_at: None,
            refresh: ReadyRefresh::Idle,
        };
        self.cover_revision = self.cover_revision.wrapping_add(1);
    }

    fn finish_history(
        &mut self,
        kind: BrowseKind,
        replacement: Option<FollowLibrary>,
        history: FollowWatchHistory,
    ) -> bool {
        let (mut library, mut unapplied, previous_ready) = match std::mem::take(&mut self.load) {
            FollowLoad::Ready { library: current, cache_revision, loaded_at, .. } => {
                let Some(next) = replacement else {
                    self.load = FollowLoad::Ready {
                        library: current,
                        cache_revision,
                        loaded_at,
                        refresh: ReadyRefresh::Idle,
                    };
                    return false;
                };
                (next, Vec::new(), Some((current, cache_revision, loaded_at)))
            }
            FollowLoad::Staged { library, unapplied, .. } => {
                (replacement.unwrap_or(library), unapplied, None)
            }
            other => {
                self.load = other;
                return false;
            }
        };
        library.merge_history(history);
        if library.history_error.is_none() {
            for change in std::mem::take(&mut unapplied) {
                change.apply(kind, &mut library);
            }
        }
        if let Some((current, cache_revision, loaded_at)) = previous_ready {
            if library.history_error.is_some()
                || (current.account == library.account && current.items == library.items)
            {
                self.load = FollowLoad::Ready {
                    library: current,
                    cache_revision,
                    loaded_at,
                    refresh: ReadyRefresh::Idle,
                };
                return false;
            }
            self.load = FollowLoad::Ready {
                library,
                cache_revision,
                loaded_at,
                refresh: ReadyRefresh::Idle,
            };
            self.cover_revision = self.cover_revision.wrapping_add(1);
            return true;
        }
        self.load = if library.history_error.is_none() {
            FollowLoad::Ready {
                library,
                cache_revision: None,
                loaded_at: None,
                refresh: ReadyRefresh::Idle,
            }
        } else {
            FollowLoad::Staged {
                library,
                refresh: StagedRefresh::HistoryFailed,
                unapplied,
            }
        };
        self.cover_revision = self.cover_revision.wrapping_add(1);
        true
    }

    fn mark_fresh(&mut self, revision: u64) {
        if let FollowLoad::Ready { cache_revision, loaded_at, refresh, .. } = &mut self.load {
            *cache_revision = Some(revision);
            *loaded_at = Some(Instant::now());
            *refresh = ReadyRefresh::Idle;
        }
    }

    fn persist(&self, store: &dyn SnapshotStore, kind: BrowseKind, revision: u64) {
        let FollowLoad::Ready { library, cache_revision, .. } = &self.load else {
            return;
        };
        if *cache_revision != Some(revision) {
            return;
        }
        if self.writes.is_empty() {
            snapshots::follows(kind, library.account).write_at(store, revision, library);
            return;
        }
        let mut library = library.clone();
        for item in &mut library.items {
            if let Some(FollowWrite::Undo { previous, .. } | FollowWrite::Saving { previous, .. }) =
                self.writes.get(&item.id)
            {
                item.status = *previous;
            }
        }
        library.items.retain(|item| item.status != FollowStatus::Unfollowed);
        snapshots::follows(kind, library.account).write_at(store, revision, &library);
    }
}

struct FollowFetch {
    cancel: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Drop for FollowFetch {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

struct FollowUpdate {
    kind: BrowseKind,
    account: NonZeroU64,
    id: NonZeroU64,
    previous: FollowStatus,
    next: FollowStatus,
    persist_revision: u64,
}

enum FollowWrite {
    Undo { previous: FollowStatus, _timer: Task<()> },
    Saving { previous: FollowStatus, _task: Task<()> },
}

#[derive(Clone, Copy)]
pub(super) enum FollowAction {
    Resume,
    Episodes,
    SetStatus(FollowStatus),
}

impl PgcLibrary {
    pub(super) fn refreshing(&self, kind: BrowseKind) -> bool {
        self.list(kind).is_fetching()
    }

    fn list(&self, kind: BrowseKind) -> &FollowList {
        match kind {
            BrowseKind::Anime => &self.anime,
            BrowseKind::Film => &self.film,
        }
    }

    fn list_mut(&mut self, kind: BrowseKind) -> &mut FollowList {
        match kind {
            BrowseKind::Anime => &mut self.anime,
            BrowseKind::Film => &mut self.film,
        }
    }

    pub(super) fn visible(&self, kind: BrowseKind, filter: FollowFilter) -> Vec<&FollowedSeason> {
        self.list(kind)
            .library()
            .map_or_else(Vec::new, |library| library.select(filter, self.updates_only, self.sort))
    }

    pub(super) fn follows(&self, kind: BrowseKind, id: NonZeroU64) -> bool {
        self.list(kind).library().is_some_and(|library| {
            library
                .items
                .iter()
                .any(|item| item.id == id && item.status != FollowStatus::Unfollowed)
        })
    }

    pub(super) fn cover_revision(&self, kind: BrowseKind) -> (BrowseKind, u64, u64) {
        (kind, self.revision, self.list(kind).cover_revision)
    }

    pub(super) fn invalidate_reads(&mut self) {
        for list in [&mut self.anime, &mut self.film] {
            if list.is_fetching() {
                list.cancel_fetch(true);
            }
        }
    }

    pub(super) fn reset_account(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.anime = FollowList::default();
        self.film = FollowList::default();
    }
}

impl MainView {
    pub(crate) fn follow_snapshot_changed(&mut self, cx: &mut Context<Self>) {
        let api = crate::application(cx);
        let event = cx.global::<FollowSnapshotChanged>();
        let change = event.change.clone();
        let revision = event.revision;
        let persist = api.snapshots().revision() == revision;
        if !matches!(VideoIdentity::selected(&api), Ok(Some(identity)) if identity.mid() == change.account)
        {
            return;
        }
        ui_core::card_follow::CardFollows::apply_change(&change, cx);
        for kind in [BrowseKind::Anime, BrowseKind::Film] {
            if change.kind.is_some_and(|target| target != kind) {
                continue;
            }
            let list = self.pgc_library.list_mut(kind);
            if list.writes.contains_key(&change.id) {
                continue;
            }
            let (hydrated, changed) = match &mut list.load {
                FollowLoad::Ready { library, .. } => (false, change.apply(kind, library)),
                FollowLoad::Empty { .. }
                | FollowLoad::Failed { .. }
                | FollowLoad::LoadingList { .. }
                | FollowLoad::Staged { .. }
                    if persist =>
                {
                    let cached = snapshots::follows(kind, change.account)
                        .read(api.snapshots())
                        .into_value()
                        .filter(|library| library.account == change.account);
                    if let Some(library) = cached {
                        list.hydrate(library, revision);
                        (true, false)
                    } else {
                        (false, false)
                    }
                }
                FollowLoad::Empty { .. }
                | FollowLoad::Failed { .. }
                | FollowLoad::LoadingList { .. }
                | FollowLoad::Staged { .. } => (false, false),
            };
            if hydrated || changed {
                list.cancel_fetch(false);
                if changed {
                    list.cover_revision = list.cover_revision.wrapping_add(1);
                    if persist {
                        list.persist(api.snapshots(), kind, revision);
                    }
                }
                cx.notify();
            } else if !matches!(list.load, FollowLoad::Ready { .. }) && change.kind == Some(kind) {
                list.push_unapplied(change.clone());
                self.load_follow_library(kind, false, cx);
            }
        }
    }

    pub(super) fn load_follow_library(
        &mut self,
        kind: BrowseKind,
        refresh: bool,
        cx: &mut Context<Self>,
    ) {
        let list = self.pgc_library.list_mut(kind);
        if !list.writes.is_empty() {
            if refresh {
                list.mark_revalidate();
            }
            return;
        }
        if !refresh && list.is_fetching() {
            return;
        }
        let api = crate::application(cx);
        let identity = match VideoIdentity::selected(&api) {
            Ok(Some(identity)) => identity,
            Ok(None) => {
                *list = FollowList::default();
                return;
            }
            Err(error) => {
                if list.library().is_none() {
                    let unapplied = match std::mem::take(&mut list.load) {
                        FollowLoad::Empty { unapplied }
                        | FollowLoad::Failed { unapplied, .. }
                        | FollowLoad::LoadingList { unapplied, .. }
                        | FollowLoad::Staged { unapplied, .. } => unapplied,
                        FollowLoad::Ready { .. } => Vec::new(),
                    };
                    list.load = FollowLoad::Failed { error, unapplied };
                    cx.notify();
                }
                return;
            }
        };
        let uid = identity.mid();
        if list.library().is_some_and(|library| library.account != uid) {
            *list = FollowList::default();
        }
        let forced = refresh || list.needs_revalidate();
        let (hydrated, fetch) = list.begin(api.snapshots(), kind, uid, forced);
        if hydrated {
            cx.notify();
        }
        if !fetch {
            return;
        }

        let cancel = Arc::new(AtomicBool::new(false));
        let is_cancelled = cancel.clone();
        let persist_revision = api.snapshots().revision();
        let task = cx.spawn(async move |view, cx| {
            let targets = Arc::new(FollowWatchTargets::default());
            let history_targets = targets.clone();
            let history_stop = Arc::new(AtomicBool::new(false));
            let history_stop_flag = history_stop.clone();
            let history_cancel = is_cancelled.clone();
            let history_request = api.clone();
            let history_cookie = identity.account().cookie.clone();
            let history_task = cx.background_executor().spawn_read(Priority::Interactive, async move {
                FollowLibrary::watch_history_for(
                    history_request.season_directory(),
                    &history_cookie,
                    &history_targets,
                    || {
                        history_cancel.load(Ordering::Relaxed)
                            || history_stop_flag.load(Ordering::Relaxed)
                    },
                )
            });
            let request = api.clone();
            let cancel = is_cancelled.clone();
            let result = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move {
                    FollowLibrary::load(
                        request.season_directory(),
                        kind,
                        &identity.account(),
                        FollowFilter::All,
                        || cancel.load(Ordering::Relaxed),
                    )
                })
                .await;
            let library = match result {
                Ok(Some(loaded)) => loaded,
                Ok(None) => {
                    history_stop.store(true, Ordering::Relaxed);
                    drop(history_task);
                    let _ = view.update(cx, |view, cx| {
                        view.pgc_library.list_mut(kind).abort_fetch(None);
                        cx.notify();
                    });
                    return;
                }
                Err(error) => {
                    history_stop.store(true, Ordering::Relaxed);
                    drop(history_task);
                    let _ = view.update(cx, |view, cx| {
                        view.pgc_library.list_mut(kind).abort_fetch(Some(error));
                        cx.notify();
                    });
                    return;
                }
            };
            let seasons = library.items.iter().map(|item| item.id).collect();
            targets.set(seasons);
            let Ok(replacement) = view.update(cx, |view, cx| {
                let list = view.pgc_library.list_mut(kind);
                let replacement = list.stage(library);
                if replacement.is_none() {
                    cx.notify();
                }
                replacement
            }) else {
                history_stop.store(true, Ordering::Relaxed);
                drop(history_task);
                return;
            };
            let history = history_task.await;
            let _ = view.update(cx, |view, cx| {
                let list = view.pgc_library.list_mut(kind);
                let complete = history.is_complete();
                list.finish_history(kind, replacement, history);
                if complete {
                    list.mark_fresh(persist_revision);
                    list.persist(api.snapshots(), kind, persist_revision);
                }
                cx.notify();
            });
        });
        let notify = list.library().is_none();
        list.start_fetch(FollowFetch { cancel, _task: task });
        if notify {
            cx.notify();
        }
    }

    pub(super) fn activate_follow(
        &mut self,
        kind: BrowseKind,
        id: NonZeroU64,
        action: FollowAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = self.pgc_library.list_mut(kind);
        let Some(library) = list.library() else {
            return;
        };
        let Some(item) = library
            .items
            .iter()
            .find(|item| item.id == id && item.status != FollowStatus::Unfollowed)
        else {
            return;
        };
        let account = library.account;
        match action {
            FollowAction::Resume => {
                let resume = item.resume(account);
                list.mark_revalidate();
                self.load_season(SeasonLink::Season(id), None, SeasonOpen::Resume(resume), window, cx);
            }
            FollowAction::Episodes => {
                self.load_season(SeasonLink::Season(id), None, SeasonOpen::Episodes, window, cx);
            }
            FollowAction::SetStatus(next) => {
                let previous = item.status;
                if next == previous || list.writes.contains_key(&id) {
                    return;
                }
                list.cancel_fetch(false);
                list.notice = None;
                let update = FollowUpdate {
                    kind,
                    account,
                    id,
                    previous,
                    next,
                    persist_revision: crate::application(cx).snapshots().revision(),
                };
                if next == FollowStatus::Unfollowed {
                    let timer = cx.spawn(async move |view, cx| {
                        cx.background_executor().timer(UNDO_WINDOW).await;
                        let _ = view.update(cx, |view, cx| {
                            view.save_follow(update, cx);
                        });
                    });
                    Self::update_follow_status(list, id, next);
                    list.writes.insert(id, FollowWrite::Undo { previous, _timer: timer });
                    cx.notify();
                } else {
                    self.save_follow(update, cx);
                }
            }
        }
    }

    fn update_follow_status(list: &mut FollowList, id: NonZeroU64, status: FollowStatus) {
        if let Some(library) = list.library_mut()
            && let Some(item) = library.items.iter_mut().find(|item| item.id == id)
            && item.status != status
        {
            item.status = status;
            list.cover_revision = list.cover_revision.wrapping_add(1);
        }
    }

    fn save_follow(&mut self, update: FollowUpdate, cx: &mut Context<Self>) {
        let FollowUpdate {
            kind,
            account,
            id,
            previous,
            next,
            persist_revision,
        } = update;
        let revision = self.pgc_library.revision;
        let api = crate::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let request = api.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let identity = VideoIdentity::required(&request)?;
                    if identity.mid() != account {
                        return Err(RequestError::SignIn("主账号已切换，请重新操作。".into()));
                    }
                    let session = identity.account();
                    if session.csrf.is_none_or(str::is_empty) {
                        return Err(RequestError::SignIn("当前主账号登录已失效，请重新登录。".into()));
                    }
                    request.seasons().set_season_follow(id, previous, next, &session)
                })
                .await;
            if result.is_ok() {
                cx.update(|cx| {
                    publish_follow_change(
                        cx,
                        FollowChange::new(account, id, next, Some(kind)),
                        persist_revision,
                    )
                });
            }
            let _ = view.update(cx, |view, cx| {
                if view.pgc_library.revision != revision {
                    return;
                }
                let list = view.pgc_library.list_mut(kind);
                if list.library().map(|library| library.account) != Some(account)
                    || !matches!(list.writes.remove(&id), Some(FollowWrite::Saving { .. }))
                {
                    return;
                }
                match result {
                    Ok(()) => {
                        Self::update_follow_status(list, id, next);
                        if next == FollowStatus::Unfollowed
                            && let Some(library) = list.library_mut()
                        {
                            library.items.retain(|item| item.id != id);
                        }
                        list.persist(api.snapshots(), kind, persist_revision);
                    }
                    Err(error) => {
                        Self::update_follow_status(list, id, previous);
                        let label = follow_label(kind);
                        list.notice = Some(format!("{label}状态保存失败。{error}"));
                    }
                }
                if list.needs_revalidate() && list.writes.is_empty() {
                    view.load_follow_library(kind, true, cx);
                }
                cx.notify();
            });
        });
        self.pgc_library
            .list_mut(kind)
            .writes
            .insert(id, FollowWrite::Saving { previous, _task: task });
        cx.notify();
    }

    fn undo_unfollow(&mut self, kind: BrowseKind, id: NonZeroU64, cx: &mut Context<Self>) {
        let list = self.pgc_library.list_mut(kind);
        if matches!(list.writes.get(&id), Some(FollowWrite::Undo { .. }))
            && let Some(FollowWrite::Undo { previous, .. }) = list.writes.remove(&id)
        {
            Self::update_follow_status(list, id, previous);
            if list.needs_revalidate() && list.writes.is_empty() {
                self.load_follow_library(kind, true, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn follow_feedback(
        &self,
        kind: BrowseKind,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let list = self.pgc_library.list(kind);
        let library = list.library()?;
        if list.notice.is_none()
            && !list
                .writes
                .values()
                .any(|write| matches!(write, FollowWrite::Undo { .. }))
        {
            return None;
        }
        let pill = || {
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_1()
                .rounded_md()
                .shadow_md()
                .border_1()
                .border_color(palette.panel_border())
                .bg(palette.popover_fill())
                .text_sm()
        };
        Some(
            div()
                .absolute()
                .bottom_4()
                .right_5()
                .flex()
                .flex_col()
                .items_end()
                .gap_2()
                .children(list.notice.as_ref().map(|notice| {
                    pill().child(notice.clone()).child(
                        ui::button("dismiss-follow-notice", "关闭", false).on_click(cx.listener(
                            move |view, _, _, cx| {
                                view.pgc_library.list_mut(kind).notice = None;
                                cx.notify();
                            },
                        )),
                    )
                }))
                .children(
                    library
                        .items
                        .iter()
                        .filter(|item| {
                            matches!(list.writes.get(&item.id), Some(FollowWrite::Undo { .. }))
                        })
                        .map(|item| {
                            let id = item.id;
                            pill()
                                .child(format!("已取消{} · {}", follow_label(kind), item.card.title,))
                                .child(ui::button(("undo-unfollow", id.get()), "撤销", false).on_click(
                                    cx.listener(move |view, _, _, cx| {
                                        view.undo_unfollow(kind, id, cx);
                                    }),
                                ))
                        }),
                ),
        )
    }

    pub(super) fn follow_contents(
        &self,
        kind: BrowseKind,
        has_items: bool,
        cards: Div,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let list = self.pgc_library.list(kind);
        let message = match &list.load {
            FollowLoad::Failed { error, .. } => Some(
                ui::status(
                    palette,
                    ui::Notice::Error,
                    &format!("{}加载失败", follow_label(kind)),
                    Some(&error.to_string()),
                )
                .child(ui::button("follow-retry", "重新加载", !has_items).on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.load_follow_library(kind, true, cx);
                    }),
                )),
            ),
            FollowLoad::LoadingList { .. } => {
                Some(ui::notice(palette, &format!("正在更新{}…", follow_label(kind)), None))
            }
            FollowLoad::Empty { .. } => Some(
                ui::status(
                    palette,
                    ui::Notice::SignIn,
                    &format!("登录主账号后查看{}", follow_label(kind)),
                    None,
                )
                .child(ui::button("follow-sign-in", "账号与登录", true).on_click(
                    cx.listener(|view, _, window, cx| {
                        view.open_settings(OpenSettings::Section(Section::Accounts), window, cx);
                    }),
                )),
            ),
            FollowLoad::Staged { .. } | FollowLoad::Ready { .. } if !has_items => {
                let label = if self.pgc_library.updates_only {
                    "没有未看的连载更新"
                } else {
                    "这个状态下暂无作品"
                };
                Some(ui::notice(palette, label, None))
            }
            FollowLoad::Staged { .. } | FollowLoad::Ready { .. } => None,
        };
        BrowseSections::tabbed(self.follow_controls(kind, palette, cx), palette)
            .render()
            .children(
                list.library()
                    .and_then(|library| library.history_error.as_ref())
                    .map(|error| {
                        div()
                            .text_sm()
                            .text_color(rgb(palette.muted))
                            .child(format!("观看历史暂不可用。{error}"))
                    }),
            )
            .when(has_items, |body| body.child(cards))
            .children(message)
    }

    fn follow_controls(&self, kind: BrowseKind, palette: Palette, cx: &Context<Self>) -> Div {
        let sort = self.pgc_library.sort;
        let filter = self.settings.pgc_follow_filter;
        let updates_only = self.pgc_library.updates_only;
        let list = self.pgc_library.list(kind);
        let tabs = sub_tab_bar(
            "follow-states",
            FollowFilter::ALL.into_iter().enumerate().map(|(index, option)| {
                let name = option.status().map_or("全部", status_label);
                let label = list.library().map_or_else(
                    || name.to_owned(),
                    |library| {
                        let count =
                            library.items.iter().filter(|item| option.matches(item.status)).count();
                        format!("{name} {count}")
                    },
                );
                sub_tab(("follow-status", index), label, None, option == filter, palette).on_click(
                    cx.listener(move |view, _, window, cx| {
                        view.edit_settings(window, cx, |settings| settings.pgc_follow_filter = option);
                        view.reset_follow_grid();
                    }),
                )
            }),
            palette,
            StripPlacement::InPage,
        );
        let pill = |id, active| filter_button(id, active, palette, cx).rounded_full().px_3();
        let update = pill("follow-updates", updates_only)
            .icon(if updates_only {
                IconName::CircleCheck
            } else {
                IconName::Circle
            })
            .label("仅看有更新")
            .toggled(updates_only)
            .on_click(cx.listener(move |view, _, _, cx| {
                view.pgc_library.updates_only = !view.pgc_library.updates_only;
                view.reset_follow_grid();
                cx.notify();
            }));
        let view = cx.weak_entity();
        let sort_select = pill("follow-sort", sort != FollowSort::default())
            .icon(IconName::ArrowUpDown)
            .accessibility_label(format!("排序 · {}", sort_label(sort)))
            .label(sort_label(sort))
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopCenter, move |mut menu, _, _| {
                for option in [FollowSort::LastWatched, FollowSort::LastUpdated, FollowSort::FollowedAt]
                {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(sort_label(option)).checked(sort == option).on_click(
                            move |_, _, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    view.pgc_library.sort = option;
                                    view.reset_follow_grid();
                                    cx.notify();
                                });
                            },
                        ),
                    );
                }
                menu
            });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x_3()
            .gap_y_1()
            .child(div().w(rems(19.)).max_w_full().child(tabs))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .ml_auto()
                    .child(update)
                    .child(sort_select),
            )
    }

    fn reset_follow_grid(&self) {
        let Some(page) = self.pgc_page() else {
            return;
        };
        let mut state = page.pgc().borrow_mut();
        state.keyboard.get_mut().clear();
        *state.grid_reveal.get_mut() = super::PgcGridReveal::default();
        page.reset_scroll();
    }

    pub(super) fn continue_following(
        &self,
        page: &Rc<crate::PageState>,
        kind: BrowseKind,
        grid: CardGrid,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let logged_in = self
            .account_view
            .read(cx)
            .snapshot()
            .is_ok_and(|saved| saved.selected(Purpose::Main) != Identity::Guest);
        let state = self.pgc_library.list(kind).continue_watching(logged_in);
        let count = match &state {
            ContinueWatching::Ready(recent) => recent.len(),
            ContinueWatching::Loading(count) => *count,
            ContinueWatching::Hidden => return None,
        };
        let style = PgcCardStyle::new(kind, grid, self.settings.scale(), window);
        let scale = style.scale;
        let CardGrid { width, gap, columns } = grid;
        let pane_width = width * f32::from(columns) + gap * f32::from(columns - 1);
        let heading = match kind {
            BrowseKind::Anime => "继续追番",
            BrowseKind::Film => "继续追剧",
        };
        let section = div()
            .flex()
            .flex_col()
            .gap_2()
            .pb_3()
            .border_b_1()
            .border_color(palette.panel_border().opacity(0.65))
            .child(Self::following_section_header(page, kind, heading, palette, cx));
        let ContinueWatching::Ready(recent) = state else {
            let skeleton = cx.theme().skeleton;
            let placeholders = (0..count).map(|_| {
                div()
                    .flex_none()
                    .w(px(width))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .w_full()
                            .h(style.layout.cover)
                            .rounded(style.radius())
                            .bg(skeleton)
                            .relative()
                            .child(ui::CoverOutline(style.radius())),
                    )
                    .child(
                        div()
                            .w_full()
                            .mt(style.layout.gap)
                            .h(style.layout.title)
                            .flex()
                            .items_center()
                            .child(div().w(relative(0.75)).h(px(12. * scale)).rounded_sm().bg(skeleton)),
                    )
                    .child(
                        div()
                            .w_full()
                            .mt(style.layout.metadata_gap)
                            .h(style.layout.metadata)
                            .flex()
                            .items_center()
                            .child(div().w(relative(0.5)).h(px(10. * scale)).rounded_sm().bg(skeleton)),
                    )
            });
            return Some(
                section.child(
                    div()
                        .id("continue-following-loading")
                        .flex()
                        .w_full()
                        .gap(px(gap))
                        .overflow_hidden()
                        .children(placeholders),
                ),
            );
        };
        let page = self.pgc_page()?;
        let rail = &self.pgc_library.rail;
        let content_width = count as f32 * width + (count - 1) as f32 * gap;
        let overflow = px(content_width - pane_width).max(px(0.));
        let posters: Rc<[RailPoster]> = recent
            .iter()
            .map(|item| RailPoster {
                id: item.id,
                url: item.card.cover.clone(),
                title: item.card.title.clone(),
            })
            .collect();
        let style = {
            let state = page.pgc().borrow();
            let mut rail = state.rail_reveal.borrow_mut();
            rail.prepare(&posters);
            let titles = super::TitleLayout::prepare(
                &mut rail.titles,
                count,
                width,
                style.title_size(),
                self.card_title_style(gpui_kit::FontWeight::MEDIUM, window, cx),
            );
            style.with_wrap(
                posters
                    .iter()
                    .enumerate()
                    .any(|(index, item)| titles.wraps(index, &item.title, window)),
            )
        };
        let prepared = Rc::new(OnceCell::new());
        let coordinate_row = canvas(
            {
                let visit = Rc::downgrade(page);
                let prepared = prepared.clone();
                move |bounds, window, cx| {
                    let Some(page) = visit.upgrade() else {
                        return;
                    };
                    let indices = visible_rail_posters(
                        bounds,
                        window.content_mask().bounds,
                        count,
                        px(width),
                        px(gap),
                    );
                    if indices.is_empty() {
                        return;
                    }
                    let state = page.pgc().borrow();
                    let mut rail = state.rail_reveal.borrow_mut();
                    let batch = rail.covers.prepare(
                        ui::reveal::CoverViewport {
                            positions: indices,
                            columns: count,
                            offset: bounds.left(),
                        },
                        style.cover_style(),
                        |index| (index, posters[index].url.as_ref()),
                        window,
                        cx,
                    );
                    let _ = prepared.set(batch);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .w(px(content_width))
        .h(style.layout.cover);
        let offset = -rail.offset().x;
        let arrows = [
            ("向左翻页", IconName::ChevronLeft, 1., offset > px(0.5)),
            ("向右翻页", IconName::ChevronRight, -1., overflow - offset > px(0.5)),
        ]
        .into_iter()
        .filter(|(_, _, _, available)| *available)
        .map(|(label, icon, direction, _)| {
            let rail = rail.clone();
            let size = px(28. * scale);
            div()
                .id(label)
                .absolute()
                .top((style.layout.cover - size) / 2.)
                .when(direction > 0., |arrow| arrow.left_2())
                .when(direction < 0., |arrow| arrow.right_2())
                .opacity(0.)
                .group_hover("continue-following", |arrow| arrow.opacity(1.))
                .child(
                    ui::page::icon_button("page", icon, label)
                        .outline()
                        .rounded_full()
                        .p_0()
                        .size(size)
                        .bg(palette.popover_fill())
                        .border_color(palette.panel_border())
                        .text_color(rgb(palette.ink))
                        .tab_stop(false)
                        .on_click(move |_, window, _| {
                            scroll_by(&rail, rail.bounds().size.width * (direction * 0.75), window);
                        }),
                )
        });
        let row = div()
            .gap(px(gap))
            .child(coordinate_row)
            .children(recent.into_iter().enumerate().map(|(index, item)| {
                let tile = div()
                    .id(("continue-card", item.id.get()))
                    .flex_none()
                    .w(px(width))
                    .child(Self::pgc_card(
                        page,
                        ("continue-following-card", item.id.get()),
                        &PgcCardPreview::Following(item, FollowCardPresentation::Compact),
                        super::PgcPoster::Rail { batch: prepared.clone(), index },
                        style,
                        palette,
                        cx,
                    ));
                self.follow_tile(tile, page, item, style, false, cx)
            }));
        Some(section.child(continue_following_rail(rail, row).children(arrows)))
    }

    pub(super) fn follow_menu(
        &self,
        item: &FollowedSeason,
        kind: BrowseKind,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let id = item.id;
        let status = item.status;
        let target = item.card.target;
        let copy_link = copy_link_menu(move || target.address());
        let pending = self.pgc_library.list(kind).writes.contains_key(&id);
        let label = item.position().map_or_else(
            || "继续观看".to_owned(),
            |position| match (position.episode, position.elapsed.filter(|t| !t.is_zero())) {
                (Some(episode), _) => format!("继续观看（第{episode}{}）", episode_unit(kind)),
                (None, Some(elapsed)) => {
                    format!("继续观看（{}）", ui_core::format::format_follow_elapsed(elapsed))
                }
                (None, None) => "继续观看".to_owned(),
            },
        );
        let view = cx.weak_entity();
        let visit = self.pgc_page().map(Rc::downgrade);
        move |menu, window, cx| {
            let view = view.clone();
            let visit = visit.clone();
            let item = move |label: String, action| {
                let view = view.clone();
                let visit = visit.clone();
                PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        if visit.as_ref().and_then(|visit| view.active_page(visit)).is_some() {
                            view.activate_follow(kind, id, action, window, cx);
                        }
                    });
                })
            };
            let status_item = item.clone();
            let menu = menu
                .item(item(label.clone(), FollowAction::Resume))
                .item(item("查看选集".into(), FollowAction::Episodes))
                .separator()
                .submenu("标记为", window, cx, move |mut menu, _, _| {
                    for next in FollowStatus::FOLLOWING {
                        menu = menu.item(
                            status_item(status_label(next).into(), FollowAction::SetStatus(next))
                                .checked(next == status)
                                .disabled(pending),
                        );
                    }
                    menu
                })
                .item(
                    item(
                        format!("取消{}", follow_label(kind)),
                        FollowAction::SetStatus(FollowStatus::Unfollowed),
                    )
                    .danger()
                    .disabled(pending),
                )
                .separator();
            copy_link(menu, window, cx)
        }
    }
}

pub(super) fn follow_details(
    item: &FollowedSeason,
    kind: BrowseKind,
    presentation: FollowCardPresentation,
) -> String {
    if let FollowCardPresentation::Compact = presentation {
        return ui_core::format::compact_follow_details(item, kind);
    }
    let unit = episode_unit(kind);
    let total = item.total.map(|total| format!("全{total}{unit}"));
    if item.is_complete() {
        return total.map_or_else(|| "已看完".into(), |total| format!("已看完 · {total}"));
    }
    if let Some(position) = item.position() {
        let mut label = if let Some(episode) = position.episode {
            format!("看到第{episode}{unit}")
        } else {
            "看到".into()
        };
        if let Some(time) = position.elapsed.filter(|time| !time.is_zero()) {
            label.push(' ');
            label.push_str(&ui_core::format::format_follow_elapsed(time));
        }
        if position.episode.is_some()
            && let Some(total) = total
        {
            label.push_str(&format!(" / {total}"));
        }
        return label;
    }
    total.or_else(|| item.card.details.first().cloned()).unwrap_or_default()
}

fn status_label(status: FollowStatus) -> &'static str {
    match status {
        FollowStatus::Finished => "看过",
        _ => status.label(),
    }
}

fn follow_label(kind: BrowseKind) -> &'static str {
    match kind {
        BrowseKind::Anime => "追番",
        BrowseKind::Film => "追剧",
    }
}

fn sort_label(sort: FollowSort) -> &'static str {
    match sort {
        FollowSort::LastWatched => "最近观看",
        FollowSort::LastUpdated => "最近更新",
        FollowSort::FollowedAt => "追番时间",
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use app_core::{
        list::HistoryPosition,
        pgc_browse::{
            CardPage, FollowPage, FollowPosition, IndexCategory, IndexFilters, PgcCard, PgcWatch,
            PgcWatchPage, SeasonDirectory,
        },
    };
    use chrono::{DateTime, Utc};
    use http::HeaderValue;

    use super::*;

    struct History(Result<Vec<PgcWatch>, RequestError>);

    impl SeasonDirectory for History {
        fn pgc_watch_page(
            &self,
            _: Option<HistoryPosition>,
            _: &HeaderValue,
        ) -> Result<PgcWatchPage, RequestError> {
            self.0
                .clone()
                .map(|items| PgcWatchPage { scanned: items.len(), items, next: None })
        }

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
            _: u64,
            _: NonZeroU64,
            _: &HeaderValue,
            _: Option<FollowStatus>,
        ) -> Result<FollowPage, RequestError> {
            unreachable!()
        }
    }

    fn library(ids: &[u64]) -> FollowLibrary {
        FollowLibrary {
            account: NonZeroU64::MIN,
            items: ids
                .iter()
                .map(|&id| {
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
                        ongoing: true,
                        unread: false,
                        updated_at: None,
                        position: Some(FollowPosition { episode: Some(NonZeroU32::MIN), elapsed: None }),
                        watch: None,
                        meta: None,
                        progress_text: None,
                    }
                })
                .collect(),
            history_error: None,
        }
    }

    fn history(results: Result<&[(u64, i64)], RequestError>, ids: &[u64]) -> FollowWatchHistory {
        let watches = results.map(|watches| {
            watches
                .iter()
                .map(|&(id, timestamp)| PgcWatch {
                    season: NonZeroU64::new(id).unwrap(),
                    episode: NonZeroU64::MIN,
                    number: Some(NonZeroU32::MIN),
                    viewed_at: DateTime::<Utc>::from_timestamp(timestamp, 0).unwrap(),
                    progress: None,
                    duration: None,
                })
                .collect()
        });
        FollowLibrary::watch_history(
            &History(watches),
            &HeaderValue::from_static("test"),
            ids.iter().map(|&id| NonZeroU64::new(id).unwrap()).collect(),
            || false,
        )
    }

    fn continue_ids(list: &FollowList) -> Vec<u64> {
        match list.continue_watching_state(false, true) {
            ContinueWatching::Ready(items) => items.iter().map(|item| item.id.get()).collect(),
            ContinueWatching::Loading(_) | ContinueWatching::Hidden => Vec::new(),
        }
    }

    #[test]
    fn continue_rail_limits_the_list_after_filtering_and_ordering() {
        let ids = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let mut library = library(&ids);
        library.items[0].status = FollowStatus::Plan;
        library.items[1].status = FollowStatus::Finished;
        library.items[2].position = None;
        library.merge_history(history(Ok(&[(1, 30), (2, 40), (11, 10), (12, 20)]), &ids));
        let recent: Vec<_> = library.continue_watching().iter().map(|item| item.id.get()).collect();
        assert_eq!(recent, [12, 11, 4, 5, 6, 7, 8, 9]);
    }

    #[test]
    fn continue_rail_reserves_skeleton_while_loading_for_signed_in_users() {
        let mut list = FollowList::default();
        assert!(matches!(list.continue_watching_state(true, false), ContinueWatching::Hidden));
        assert!(matches!(
            list.continue_watching_state(true, true),
            ContinueWatching::Loading(8)
        ));

        let pending = list.stage(library(&[1, 2]));
        assert!(matches!(
            list.continue_watching_state(true, true),
            ContinueWatching::Loading(2)
        ));
        assert!(matches!(list.continue_watching_state(false, true), ContinueWatching::Hidden));

        list.finish_history(BrowseKind::Anime, pending, history(Ok(&[(1, 10), (2, 20)]), &[1, 2]));
        assert_eq!(continue_ids(&list), [2, 1]);
    }

    #[test]
    fn follows_can_render_before_history_but_continue_waits_for_the_merged_order() {
        let mut list = FollowList::default();
        let pending = list.stage(library(&[1, 2]));
        assert!(list.library().is_some());
        assert!(continue_ids(&list).is_empty());

        list.finish_history(BrowseKind::Anime, pending, history(Ok(&[(1, 10), (2, 20)]), &[1, 2]));
        assert_eq!(continue_ids(&list), [2, 1]);
    }

    #[test]
    fn refresh_keeps_the_previous_merged_order_until_the_new_history_is_ready() {
        let mut list = FollowList::default();
        let pending = list.stage(library(&[1, 2]));
        list.finish_history(BrowseKind::Anime, pending, history(Ok(&[(1, 10), (2, 20)]), &[1, 2]));

        let pending = list.stage(library(&[2, 3]));
        assert_eq!(continue_ids(&list), [2, 1]);

        list.finish_history(BrowseKind::Anime, pending, history(Ok(&[(2, 20), (3, 30)]), &[2, 3]));
        assert_eq!(continue_ids(&list), [3, 2]);
    }

    #[test]
    fn a_failed_history_refresh_preserves_the_last_merged_rail() {
        let mut list = FollowList::default();
        let pending = list.stage(library(&[1, 2]));
        list.finish_history(BrowseKind::Anime, pending, history(Ok(&[(1, 10), (2, 20)]), &[1, 2]));

        let pending = list.stage(library(&[2, 3]));
        let error = RequestError::InvalidResponse("history unavailable".into());
        list.finish_history(BrowseKind::Anime, pending, history(Err(error), &[2, 3]));
        assert_eq!(continue_ids(&list), [2, 1]);
        assert!(list.library().unwrap().history_error.is_none());
    }

    #[test]
    fn merged_snapshots_restore_the_continue_order_and_only_change_revision_for_new_data() {
        use ui_core::snapshot::fixtures::Snapshots;

        let kind = BrowseKind::Anime;
        let store = Snapshots::stale();
        let mut original = FollowList::default();
        let pending = original.stage(library(&[1, 2]));
        original.finish_history(kind, pending, history(Ok(&[(1, 10), (2, 20)]), &[1, 2]));
        original.mark_fresh(0);
        original.persist(&store, kind, 0);

        let mut reopened = FollowList::default();
        assert_eq!(reopened.begin(&store, kind, library(&[]).account, false), (true, true));
        assert!(matches!(reopened.load, FollowLoad::Ready { .. }));
        assert_eq!(continue_ids(&reopened), [2, 1]);
        let revision = reopened.cover_revision;
        let next = reopened.stage(library(&[1, 2]));
        assert!(!reopened.finish_history(kind, next, history(Ok(&[(1, 10), (2, 20)]), &[1, 2])));
        assert_eq!(reopened.cover_revision, revision);

        let next = reopened.stage(library(&[1, 2]));
        assert!(reopened.finish_history(kind, next, history(Ok(&[(1, 30), (2, 20)]), &[1, 2])));
        assert_eq!(reopened.cover_revision, revision + 1);
        assert_eq!(continue_ids(&reopened), [1, 2]);
    }

    #[test]
    fn a_confirmed_local_follow_edit_writes_through_without_disturbing_other_follow_progress() {
        use ui_core::snapshot::fixtures::Snapshots;

        let kind = BrowseKind::Anime;
        let store = Snapshots::default();
        let mut list = FollowList::default();
        let pending = list.stage(library(&[1, 2]));
        list.finish_history(kind, pending, history(Ok(&[(1, 10), (2, 20)]), &[1, 2]));
        list.mark_fresh(0);
        list.persist(&store, kind, 0);
        let change =
            FollowChange::new(library(&[]).account, NonZeroU64::MIN, FollowStatus::Plan, Some(kind));
        change.write_through(&store, 0);
        let mut reopened = FollowList::default();
        assert_eq!(reopened.begin(&store, kind, change.account, false), (true, false));
        assert_eq!(reopened.library().unwrap().items[0].status, FollowStatus::Plan);
        assert_eq!(continue_ids(&reopened), [2]);

        FollowChange::new(change.account, change.id, FollowStatus::Watching, Some(kind))
            .write_through(&store, 0);
        let mut again = FollowList::default();
        assert_eq!(again.begin(&store, kind, change.account, false), (true, false));
        assert_eq!(continue_ids(&again), [2, 1]);
    }

    #[test]
    fn continue_following_scrolls_with_the_wheel_and_preserves_trackpad_direction() {
        use gpui_kit::{ScrollDelta, ScrollEvent, ScrollSource, TestAppContext, TestDispatcher, TouchPhase};

        struct Page(ScrollHandle, ScrollHandle);
        impl Render for Page {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let row = div().child(div().flex_none().w(px(900.)).h(px(180.)));
                div()
                    .id("page")
                    .w(px(400.))
                    .h(px(300.))
                    .overflow_y_scroll()
                    .track_scroll(&self.0)
                    .child(continue_following_rail(&self.1, row))
                    .child(div().h(px(600.)))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let page = ScrollHandle::new();
        let rail = ScrollHandle::new();
        let (_, cx) = app.add_window_view(|_, _| Page(page.clone(), rail.clone()));
        cx.run_until_parked();
        let mut scroll = |source, delta| {
            cx.simulate_event(ScrollEvent {
                position: point(px(50.), px(60.)),
                source,
                delta,
                touch_phase: TouchPhase::Moved,
                ..Default::default()
            });
            cx.run_until_parked();
        };
        scroll(ScrollSource::Wheel, ScrollDelta::Lines(point(0., -1.)));
        let left = rail.offset().x;
        assert!(left < px(0.));
        assert_eq!(page.offset().y, px(0.));
        scroll(ScrollSource::Trackpad, ScrollDelta::Pixels(point(px(-30.), px(-3.))));
        assert_eq!(rail.offset().x, left - px(30.));
        assert_eq!(page.offset().y, px(0.));
        scroll(ScrollSource::Trackpad, ScrollDelta::Pixels(point(px(-1.), px(-25.))));
        assert_eq!(rail.offset().x, left - px(30.));
        assert!(page.offset().y < px(0.));
        let top = page.offset().y;
        scroll(ScrollSource::Wheel, ScrollDelta::Lines(point(-1000., 0.)));
        assert_eq!(rail.offset().x, -rail.max_offset().x);
        scroll(ScrollSource::Wheel, ScrollDelta::Lines(point(-1., 0.)));
        assert_eq!(page.offset().y, top);
        scroll(ScrollSource::Wheel, ScrollDelta::Lines(point(0., -1.)));
        assert!(page.offset().y < top);
        assert_eq!(rail.offset().x, -rail.max_offset().x);
    }

    #[test]
    fn a_scrolled_rail_reveals_only_the_posters_intersecting_the_viewport() {
        let rail = Bounds::new(point(px(-135.), px(0.)), size(px(506.), px(160.)));
        let viewport = Bounds::new(point(px(0.), px(10.)), size(px(240.), px(300.)));
        let visible = visible_rail_posters(rail, viewport, 4, px(120.), px(10.));
        assert_eq!(visible, 1..3);
    }

    #[test]
    fn cancelling_history_fetch_while_staged_marks_list_for_revalidation() {
        let mut list = FollowList::default();
        let cancel = Arc::new(AtomicBool::new(false));
        list.start_fetch(FollowFetch { cancel: cancel.clone(), _task: Task::ready(()) });
        assert!(list.stage(library(&[1, 2])).is_none());
        assert!(list.is_fetching());
        assert!(!list.needs_revalidate());

        list.cancel_fetch(false);
        assert!(cancel.load(Ordering::Relaxed));
        assert!(!list.is_fetching());
        assert!(list.needs_revalidate());
    }

    #[test]
    fn follow_library_account_switch_and_double_refresh_cancel_stale_fetches_and_commit_fresh_data() {
        let mut pgc = PgcLibrary::default();
        let cancel_a = Arc::new(AtomicBool::new(false));
        pgc.list_mut(BrowseKind::Anime)
            .start_fetch(FollowFetch { cancel: cancel_a.clone(), _task: Task::ready(()) });
        assert!(pgc.refreshing(BrowseKind::Anime));

        pgc.reset_account();
        assert!(cancel_a.load(Ordering::Relaxed));
        assert!(!pgc.refreshing(BrowseKind::Anime));
        assert!(pgc.list(BrowseKind::Anime).library().is_none());

        let cancel_r1 = Arc::new(AtomicBool::new(false));
        let cancel_r2 = Arc::new(AtomicBool::new(false));
        let list = pgc.list_mut(BrowseKind::Anime);
        list.start_fetch(FollowFetch { cancel: cancel_r1.clone(), _task: Task::ready(()) });
        list.start_fetch(FollowFetch { cancel: cancel_r2.clone(), _task: Task::ready(()) });
        assert!(cancel_r1.load(Ordering::Relaxed));
        assert!(!cancel_r2.load(Ordering::Relaxed));
        assert!(list.is_fetching());

        let pending = list.stage(library(&[1, 2]));
        assert!(pending.is_none());
        assert!(list.finish_history(
            BrowseKind::Anime,
            pending,
            history(Ok(&[(1, 10), (2, 20)]), &[1, 2]),
        ));
        assert!(!list.is_fetching());
        assert_eq!(continue_ids(list), [2, 1]);
    }
}
