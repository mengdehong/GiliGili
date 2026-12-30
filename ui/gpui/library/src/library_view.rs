mod actions;
mod render;

use ui_core::network::{Priority, ReadExecutor};
use std::{collections::BTreeSet, num::NonZeroU64};

use app_core::{
    Application, RequestError,
    accounts::{Identity, Purpose},
    links::LinkTarget,
    list::{
        Cursor, HistoryCategory, List, ListItem, ListKey, ListPage, MergedHistory, Progress,
        WatchLaterQuery,
    },
};
use gpui_kit::{
    App, Context, Entity, EventEmitter, ScrollHandle, Subscription, Task, Window,
    base::input::{InputEvent, InputState},
    prelude::*,
};
use http::HeaderValue;

use ui_core::snapshot::LoadMode;
use ui_core::{accounts::AccountChanges, watch_sync};
use ui_core::navigation::Library;
use ui_kit::ui::{Palette, page::MediaLayout};

#[derive(Clone, Copy)]
pub enum LibraryList {
    History,
    WatchLater,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HistorySource {
    All,
    Local,
    Cloud,
}

#[derive(Clone, PartialEq, Eq)]
struct HistoryFilter {
    source: HistorySource,
    category: Option<HistoryCategory>,
}

impl HistoryFilter {
    fn initial(cx: &App) -> Self {
        let source = if cx.global::<ui_core::services::CurrentSettings>().0.watch_sync_enabled() {
            HistorySource::All
        } else {
            HistorySource::Local
        };
        Self { source, category: None }
    }

    fn local_identity(&self, uid: Option<NonZeroU64>) -> Option<Identity> {
        match uid {
            None => Some(Identity::Guest),
            Some(uid) if self.source == HistorySource::Local => Some(Identity::Saved(uid)),
            Some(_) => None,
        }
    }

    fn merge_local(&self) -> bool {
        self.source == HistorySource::All
            && self
                .category
                .as_ref()
                .is_none_or(|category| matches!(category.kind.as_str(), "archive" | "pgc"))
    }
}

struct LoadedPage {
    page: ListPage,
    stale: bool,
    merged: Option<Box<MergedHistory>>,
    unavailable: Option<&'static str>,
}

impl LoadedPage {
    fn single(page: ListPage, stale: bool) -> Self {
        Self { page, stale, merged: None, unavailable: None }
    }

    fn combined(
        local: Result<ListPage, RequestError>,
        cloud: Result<(ListPage, bool), RequestError>,
    ) -> Result<Self, RequestError> {
        let (local, cloud, stale, unavailable) = match (local, cloud) {
            (Ok(local), Ok((cloud, stale))) => (local, cloud, stale, None),
            (Ok(local), Err(error)) => {
                let message = if error.needs_sign_in() {
                    "请重新登录以查看云端记录"
                } else {
                    "云端记录加载失败"
                };
                (local, Self::empty(), false, Some(message))
            }
            (Err(_), Ok((cloud, stale))) => (Self::empty(), cloud, stale, Some("本机记录加载失败")),
            (Err(_), Err(error)) => return Err(error),
        };
        let (merged, page) = MergedHistory::start(local, cloud);
        Ok(Self {
            page,
            stale,
            merged: Some(Box::new(merged)),
            unavailable,
        })
    }

    fn empty() -> ListPage {
        ListPage { items: Vec::new(), next: None, categories: None }
    }
}

#[derive(Clone)]
pub struct LibraryVisit {
    list: LibraryList,
    input: String,
    keyword: String,
    watch_later: WatchLaterQuery,
    history: Option<(NonZeroU64, HistoryFilter)>,
    layout: MediaLayout,
}

impl LibraryVisit {
    pub fn new(list: LibraryList) -> Self {
        Self {
            list,
            input: String::new(),
            keyword: String::new(),
            watch_later: WatchLaterQuery::default(),
            history: None,
            layout: MediaLayout::default(),
        }
    }

    pub fn is_history(&self) -> bool {
        matches!(self.list, LibraryList::History)
    }
}

impl LibraryList {
    fn open_mode(self) -> LoadMode {
        match self {
            Self::History => LoadMode::Open,
            Self::WatchLater => LoadMode::Revalidate,
        }
    }

    fn refresh_due(self, elapsed: std::time::Duration) -> bool {
        match self {
            Self::History => elapsed >= app_core::snapshots::LIBRARY_FRESH,
            Self::WatchLater => elapsed >= crate::REENTRY_INTERVAL,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::History => Library::History.label(),
            Self::WatchLater => Library::WatchLater.label(),
        }
    }

    fn preview_item(self, item: &ListItem) -> bool {
        if item.target.is_none() {
            return false;
        }
        match self {
            Self::WatchLater => true,
            Self::History => matches!(item.progress, Some(Progress::Elapsed(elapsed))
                if !elapsed.is_zero() && item.duration.is_none_or(|duration| duration.is_zero() || elapsed < duration)),
        }
    }

    fn purpose(&self) -> Purpose {
        match self {
            Self::History => Purpose::History,
            _ => Purpose::Main,
        }
    }

    fn source(self, category: Option<&HistoryCategory>, watch_later: WatchLaterQuery) -> List<'_> {
        match self {
            Self::History => List::History(category),
            Self::WatchLater => List::WatchLater(watch_later),
        }
    }
}

#[derive(Clone)]
pub enum LibraryEvent {
    ViewAll,
    Open {
        target: LinkTarget,
        progress: Option<Progress>,
        play_now: bool,
    },
    Playlist(ui_core::playback::ListPlayback),
    ManageAccounts,
}

#[derive(Clone)]
struct LibraryAccount {
    uid: NonZeroU64,
    cookie: HeaderValue,
    csrf: Option<String>,
}

enum Contents {
    Guest,
    Entries(Box<Entries>),
}

enum Append {
    Ready(Cursor),
    Loading { cursor: Cursor, _task: Task<()> },
    Failed { cursor: Cursor, error: RequestError },
    Finished,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SelectionPreset {
    All,
    Completed,
}

impl SelectionPreset {
    fn keys(self, entries: &Entries) -> &BTreeSet<ListKey> {
        match self {
            Self::All => &entries.keys,
            Self::Completed => &entries.completed,
        }
    }
}

#[derive(Default)]
struct Selection {
    keys: BTreeSet<ListKey>,
    preset: Option<SelectionPreset>,
}

impl Selection {
    fn active(&self, entries: &Entries) -> Option<SelectionPreset> {
        if self.keys.is_empty() {
            return None;
        }
        let preset = self.preset.unwrap_or(SelectionPreset::All);
        (self.keys.len() == preset.keys(entries).len()).then_some(preset)
    }
}

struct Entries {
    preview: Option<LibraryList>,
    merged: Option<Box<MergedHistory>>,
    unavailable: Option<&'static str>,
    empty_pages: usize,
    items: Vec<ListItem>,
    keys: BTreeSet<ListKey>,
    completed: BTreeSet<ListKey>,
    history: Box<render::HistoryGroups>,
    later_rows: ui_kit::ui::grid::VideoRows,
    next: Append,
    consumed: Vec<Cursor>,
    removed: Vec<NonZeroU64>,
}

impl Entries {
    const MAX_EMPTY_PAGES: usize = 3;

    fn boxed(page: ListPage, removed: Vec<NonZeroU64>, preview: Option<LibraryList>) -> Box<Self> {
        let mut entries = Self {
            preview,
            merged: None,
            unavailable: None,
            empty_pages: 0,
            items: Vec::new(),
            keys: BTreeSet::new(),
            completed: BTreeSet::new(),
            history: Default::default(),
            later_rows: Default::default(),
            next: Append::Finished,
            consumed: Vec::new(),
            removed,
        };
        entries.append(page);
        Box::new(entries)
    }

    fn play_from(&self, link: &app_core::links::VideoLink) -> Option<ui_core::playback::ListPlayback> {
        let episodes: Vec<_> = self
            .items
            .iter()
            .cloned()
            .filter_map(ListItem::into_queued_episode)
            .collect();
        ui_core::playback::ListPlayback::from_video(
            ui_core::playback::ListOrigin::WatchLater,
            episodes,
            link,
        )
    }

    fn prefetch(&self) -> bool {
        matches!(self.next, Append::Ready(_)) && self.empty_pages < Self::MAX_EMPTY_PAGES
    }

    fn append(&mut self, page: ListPage) {
        let start = self.items.len();
        self.items.extend(page.items.into_iter().filter(|item| {
            let fresh = match &item.key {
                Some(ListKey::WatchLater(aid)) if self.removed.contains(aid) => false,
                Some(key) => self.keys.insert(key.clone()),
                None => true,
            };
            fresh && self.preview.is_none_or(|list| list.preview_item(item))
        }));
        if start == self.items.len() {
            self.empty_pages += 1;
        } else {
            self.empty_pages = 0;
        }
        self.completed.extend(self.items[start..].iter().filter_map(|item| {
            match (&item.key, item.progress) {
                (Some(key @ ListKey::History(_)), Some(Progress::Completed)) => Some(key.clone()),
                _ => None,
            }
        }));
        self.next = page
            .next
            .filter(|cursor| !self.consumed.contains(cursor))
            .map_or(Append::Finished, Append::Ready);
    }
}

#[derive(Default)]
enum Revalidation {
    #[default]
    Fresh,
    Refreshing {
        _task: Task<()>,
    },
    Pending(Box<ListPage>),
    Failed,
}

#[derive(Default)]
enum ContentsState {
    #[default]
    Idle,
    Loading {
        _task: Task<()>,
    },
    Ready {
        contents: Contents,
        revalidation: Revalidation,
    },
    Failed(RequestError),
}

impl ContentsState {
    fn from_result(result: Result<Contents, RequestError>) -> Self {
        match result {
            Ok(contents) => Self::Ready { contents, revalidation: Revalidation::Fresh },
            Err(error) => Self::Failed(error),
        }
    }

    fn is_revalidating(&self) -> bool {
        matches!(self, Self::Ready { revalidation: Revalidation::Refreshing { .. }, .. })
    }

    fn preview_failed(&self) -> bool {
        matches!(self, Self::Ready { revalidation: Revalidation::Failed, .. })
    }

    fn cancel_revalidation(&mut self) {
        if let Self::Ready { revalidation, .. } = self {
            *revalidation = Revalidation::Fresh;
        }
    }
}

pub struct LibraryView {
    preview: bool,
    last_checked: ui_core::time::Instant,
    restore_offset: Option<f32>,
    list: LibraryList,
    search: Entity<InputState>,
    _search_events: Subscription,
    _watch_sync_events: Option<Subscription>,
    keyword: String,
    watch_later: WatchLaterQuery,
    history_filter: HistoryFilter,
    history_categories: Vec<HistoryCategory>,
    account: Option<LibraryAccount>,
    account_revision: u64,
    history_watermark: u64,
    hovered: Option<usize>,
    contents: ContentsState,
    actions: actions::Actions,
    selection: Option<Selection>,
    layout: MediaLayout,
    scroll: ScrollHandle,
    palette: Palette,
    width: f32,
    content_width: Option<f32>,
}

impl EventEmitter<LibraryEvent> for LibraryView {}

impl LibraryView {
    pub fn restore(visit: LibraryVisit, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::create(visit, false, window, cx)
    }

    fn create(visit: LibraryVisit, preview: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let previous = visit.history.as_ref().map(|(uid, _)| *uid);
        let mut view = Self::new(visit, preview, window, cx);
        if matches!(view.list, LibraryList::History) {
            watch_sync::refresh(false, cx);
        }
        view.load_first_page(&[], previous, view.list.open_mode(), false, cx);
        view
    }

    fn new(visit: LibraryVisit, preview: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<ui_core::feed::WatchLater>(|_, cx| cx.notify())
            .detach();
        let LibraryVisit { list, input, keyword, watch_later, history, layout } = visit;
        let (search, _search_events) = {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(format!("搜索{}", list.label()))
                    .default_value(input)
            });
            let events = cx.subscribe(&input, |view, _, event, cx| {
                if matches!(event, InputEvent::PressEnter { .. })
                    || (matches!(event, InputEvent::Change)
                        && !view.keyword.is_empty()
                        && view.search.read(cx).value().trim().is_empty())
                {
                    view.submit(cx);
                }
            });
            (input, events)
        };
        let _watch_sync_events = matches!(list, LibraryList::History).then(|| {
            let sync = watch_sync::global(cx).clone();
            cx.observe(&sync, |_, _, cx| cx.notify())
        });
        Self {
            preview,
            last_checked: ui_core::time::Instant::now(),
            restore_offset: None,
            account_revision: AccountChanges::revision(cx, list.purpose()),
            history_watermark: 0,
            hovered: None,
            list,
            search,
            _search_events,
            _watch_sync_events,
            keyword,
            watch_later,
            history_filter: history.map_or_else(|| HistoryFilter::initial(cx), |(_, filter)| filter),
            history_categories: Vec::new(),
            account: None,
            contents: ContentsState::Idle,
            actions: actions::Actions::default(),
            selection: None,
            layout,
            scroll: ScrollHandle::new(),
            palette: Palette::LIGHT,
            width: 720.,
            content_width: None,
        }
    }

    pub fn preview(list: LibraryList, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::create(LibraryVisit::new(list), true, window, cx)
    }

    pub fn activate_preview(&mut self, entering: bool, cx: &mut Context<Self>) {
        if entering
            && self.can_refresh()
            && !self.refreshing()
            && (matches!(self.list, LibraryList::History) || self.entries().is_none())
        {
            let previous = self.account.as_ref().map(|account| account.uid);
            self.load_first_page(&[], previous, self.list.open_mode(), true, cx);
        } else {
            self.refresh_account(cx);
        }
    }

    pub fn session_offset(&self) -> f32 {
        if self.keyword.is_empty()
            && self.watch_later == WatchLaterQuery::default()
            && self.history_filter.category.is_none()
        {
            self.scroll.offset().y.into()
        } else {
            0.
        }
    }

    pub fn restore_offset(&mut self, offset: f32) {
        self.restore_offset = (offset < 0.).then_some(offset);
    }

    pub fn visit(&self, cx: &App) -> LibraryVisit {
        LibraryVisit {
            list: self.list,
            input: self.search.read(cx).value().to_string(),
            keyword: self.keyword.clone(),
            watch_later: self.watch_later,
            layout: self.layout,
            history: self
                .account
                .as_ref()
                .filter(|_| matches!(self.list, LibraryList::History))
                .map(|account| (account.uid, self.history_filter.clone())),
        }
    }

    pub fn set_layout(
        &mut self,
        width: f32,
        content_width: Option<f32>,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> ui_kit::ui::grid::CardGrid {
        if self.palette != palette || self.width != width || self.content_width != content_width {
            self.palette = palette;
            self.width = width;
            self.content_width = content_width;
            cx.notify();
        }
        let settings = &cx.global::<ui_core::services::CurrentSettings>().0;
        self.layout.row_grid(content_width.unwrap_or(width), settings)
    }

    pub fn refresh_account(&mut self, cx: &mut Context<Self>) {
        let history = matches!(self.list, LibraryList::History);
        if history {
            watch_sync::refresh(false, cx);
        }
        if self.account_revision != AccountChanges::revision(cx, self.list.purpose()) {
            self.actions = actions::Actions::default();
            self.first_page(&[], cx);
        } else if !self.actions.working()
            && !self.contents.is_revalidating()
            && (self.entries().is_some()
                || !history
                    && matches!(&self.contents, ContentsState::Failed(error) if error.can_retry()))
            && (self.local_history().is_some()
                || self.entries().is_some_and(|entries| entries.merged.is_some())
                || self.list.refresh_due(self.last_checked.elapsed())
                || history
                    && self.account.as_ref().is_some_and(|account| {
                        watch_sync::history_revision(account.uid, cx) > self.history_watermark
                    }))
        {
            self.revalidate(cx);
        }
    }

    fn revalidate(&mut self, cx: &mut Context<Self>) {
        let previous = self.account.as_ref().map(|account| account.uid);
        self.load_first_page(&[], previous, LoadMode::Refresh, true, cx);
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.actions.working() {
            return;
        }
        self.keyword = self.search.read(cx).value().trim().to_owned();
        self.first_page(&[], cx);
    }

    pub fn content_scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    pub fn refreshing(&self) -> bool {
        matches!(self.contents, ContentsState::Loading { .. }) || self.contents.is_revalidating()
    }

    pub fn can_refresh(&self) -> bool {
        !self.actions.working()
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.refreshing() {
            return;
        }
        if matches!(self.list, LibraryList::History) && !self.actions.working() {
            watch_sync::refresh(true, cx);
        }
        self.first_page(&[], cx);
    }

    fn first_page(&mut self, removed: &[NonZeroU64], cx: &mut Context<Self>) {
        let previous = self.account.as_ref().map(|account| account.uid);
        self.load_first_page(removed, previous, LoadMode::Refresh, self.preview, cx);
    }

    fn load_first_page(
        &mut self,
        removed: &[NonZeroU64],
        previous: Option<NonZeroU64>,
        mode: LoadMode,
        background: bool,
        cx: &mut Context<Self>,
    ) {
        let list = self.list;
        let history = matches!(list, LibraryList::History);
        if history {
            self.history_watermark = watch_sync::history_watermark(cx);
        }
        let revision = AccountChanges::revision(cx, list.purpose());
        let keep = background && revision == self.account_revision && self.entries().is_some();
        self.contents.cancel_revalidation();
        self.last_checked = ui_core::time::Instant::now();
        if revision != self.account_revision {
            self.account = None;
            self.selection = None;
        } else if !keep && let Some(selection) = &mut self.selection {
            *selection = Selection::default();
        }
        self.account_revision = revision;
        if !keep {
            self.restore_offset = None;
            self.actions.transfer = None;
            self.scroll.set_offset(Default::default());
        }

        let api = ui_core::services::application(cx);
        let watch_later = self.watch_later;
        let filter = self.history_filter.clone();
        let initial = HistoryFilter::initial(cx);
        let keyword = self.keyword.clone();
        let removed = removed.to_vec();
        let cacheable = removed.is_empty();
        let history_flush = matches!(list, LibraryList::History)
            .then(|| ui_core::services::LocalHistory::pending_flush(cx));
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::page(keep), async move {
                    if let Some(flush) = history_flush {
                        flush.await;
                    }
                    account(&api, list.purpose()).map(|account| {
                        let uid = account.as_ref().map(|account| account.uid);
                        let filter = if uid == previous { filter } else { initial };
                        if matches!(list, LibraryList::History)
                            && let Some(identity) = filter.local_identity(uid)
                        {
                            let page = local_page(&api, identity, &keyword, None);
                            return Some((
                                account,
                                filter,
                                page.map(|page| LoadedPage::single(page, false)),
                            ));
                        }
                        account.map(|account| {
                            let source = list.source(filter.category.as_ref(), watch_later);
                            let page = if cacheable {
                                api.library_first_page(
                                    source,
                                    &keyword,
                                    &account.cookie,
                                    account.uid,
                                    mode,
                                )
                            } else {
                                api.library()
                                    .content_list(source, &keyword, None, &account.cookie)
                                    .map(|page| (page, false))
                            };
                            let page = if matches!(list, LibraryList::History) && filter.merge_local() {
                                let local =
                                    local_page(&api, Identity::Saved(account.uid), &keyword, None)
                                        .map(|page| filter_local(page, filter.category.as_ref()));
                                LoadedPage::combined(local, page)
                            } else {
                                page.map(|(page, stale)| LoadedPage::single(page, stale))
                            };
                            (Some(account), filter, page)
                        })
                    })
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if revision != AccountChanges::revision(cx, list.purpose()) {
                    return;
                }
                view.contents.cancel_revalidation();
                let current = result
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .and_then(|(account, _, _)| account.as_ref().map(|a| a.uid));
                if current != previous {
                    view.history_categories.clear();
                    view.selection = None;
                }
                let mut revalidate = false;
                view.contents = match result {
                    Ok(Some((account, filter, page))) => {
                        view.history_filter = filter;
                        view.account = account;
                        if keep && current == previous && removed.is_empty() {
                            let lost_source = page
                                .as_ref()
                                .is_ok_and(|loaded| loaded.unavailable.is_some())
                                && view.entries().is_some_and(|entries| entries.unavailable.is_none());
                            if lost_source
                                || matches!(
                                    page,
                                    Err(RequestError::Network(_)
                                        | RequestError::Retryable(_)
                                        | RequestError::Cooldown { .. })
                                )
                            {
                                if let ContentsState::Ready { revalidation, .. } = &mut view.contents {
                                    *revalidation = Revalidation::Failed;
                                }
                                cx.notify();
                                return;
                            }
                            if !view.preview
                                && !history
                                && let ContentsState::Ready { revalidation, .. } = &mut view.contents
                                && let Ok(loaded) = page
                            {
                                *revalidation = Revalidation::Pending(Box::new(loaded.page));
                                view.apply_pending();
                                cx.notify();
                                return;
                            }
                            if !view.preview
                                && page.is_ok()
                                && (view.scroll.offset().y != gpui_kit::Pixels::ZERO
                                    || view.actions.working()
                                    || view.selection.is_some()
                                    || view.entries().is_some_and(|entries| {
                                        !entries.consumed.is_empty()
                                            || matches!(entries.next, Append::Loading { .. })
                                    }))
                            {
                                cx.notify();
                                return;
                            }
                        }
                        ContentsState::from_result(page.map(
                            |LoadedPage { mut page, stale, merged, unavailable }| {
                                revalidate = stale;
                                if let Some(categories) = page.categories.take() {
                                    view.history_categories = categories;
                                }
                                let removed = if current == previous { removed } else { Vec::new() };
                                let mut entries =
                                    Entries::boxed(page, removed, view.preview.then_some(list));
                                entries.merged = merged;
                                entries.unavailable = unavailable;
                                Contents::Entries(entries)
                            },
                        ))
                    }
                    result => {
                        view.account = None;
                        view.actions = actions::Actions::default();
                        ContentsState::from_result(result.map(|_| Contents::Guest))
                    }
                };
                if view.entries().is_none_or(|entries| entries.items.is_empty()) {
                    view.selection = None;
                }
                if let Some(offset) = view.restore_offset.take()
                    && view.entries().is_some()
                {
                    view.scroll
                        .set_offset(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(offset)));
                }
                if revalidate {
                    view.revalidate(cx);
                } else {
                    cx.notify();
                }
            });
        });
        if keep && let ContentsState::Ready { revalidation, .. } = &mut self.contents {
            *revalidation = Revalidation::Refreshing { _task: task };
        } else {
            self.contents = ContentsState::Loading { _task: task };
        }
        cx.notify();
    }

    fn apply_pending(&mut self) {
        if self.scroll.offset().y == gpui_kit::Pixels::ZERO
            && self.selection.is_none()
            && !self.actions.working()
            && let ContentsState::Ready { contents, revalidation } = &mut self.contents
            && matches!(revalidation, Revalidation::Pending(_))
            && let Revalidation::Pending(page) = std::mem::take(revalidation)
        {
            *contents = Contents::Entries(Entries::boxed(*page, Vec::new(), None));
        }
    }

    fn combined_history(&self) -> bool {
        matches!(self.list, LibraryList::History)
            && self.account.is_some()
            && self.history_filter.source == HistorySource::All
    }

    fn local_history(&self) -> Option<Identity> {
        if !matches!(self.list, LibraryList::History) {
            return None;
        }
        self.entries()?;
        self.history_filter
            .local_identity(self.account.as_ref().map(|account| account.uid))
    }

    fn entries(&self) -> Option<&Entries> {
        match &self.contents {
            ContentsState::Ready { contents: Contents::Entries(entries), .. } => Some(entries),
            ContentsState::Idle
            | ContentsState::Loading { .. }
            | ContentsState::Ready { contents: Contents::Guest, .. }
            | ContentsState::Failed(_) => None,
        }
    }

    fn append(&mut self, cx: &mut Context<Self>) {
        let revision = self.account_revision;
        if revision != AccountChanges::revision(cx, self.list.purpose())
            || self.actions.working()
            || self.contents.is_revalidating()
        {
            return;
        }
        let mut local = self.local_history();
        let ContentsState::Ready { contents: Contents::Entries(entries), .. } = &mut self.contents
        else {
            return;
        };
        let Append::Ready(cursor) = &entries.next else {
            return;
        };
        if entries.merged.is_some() && matches!(cursor, Cursor::Local(_)) {
            let Some(account) = &self.account else { return };
            local = Some(Identity::Saved(account.uid));
        }
        let cursor = cursor.clone();
        let request_cursor = cursor.clone();
        let loading_cursor = cursor.clone();
        let api = ui_core::services::application(cx);
        let list = self.list;
        let watch_later = self.watch_later;
        let category = self.history_filter.category.clone();
        let keyword = self.keyword.clone();
        let cookie = self.account.as_ref().map(|a| a.cookie.clone());
        let history_flush = local
            .is_some()
            .then(|| ui_core::services::LocalHistory::pending_flush(cx));
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Background, async move {
                    if let Some(identity) = local {
                        if let Some(flush) = history_flush {
                            flush.await;
                        }
                        let Cursor::Local(before) = request_cursor else {
                            return Err(RequestError::Unavailable("本机分页位置无效".into()));
                        };
                        return local_page(&api, identity, &keyword, Some(before))
                            .map(|page| filter_local(page, category.as_ref()));
                    }
                    let cookie =
                        cookie.ok_or_else(|| RequestError::SignIn("请重新登录此账号。".into()))?;
                    api.library().content_list(
                        list.source(category.as_ref(), watch_later),
                        &keyword,
                        Some(&request_cursor),
                        &cookie,
                    )
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if revision != AccountChanges::revision(cx, list.purpose()) {
                    return;
                }
                let ContentsState::Ready { contents: Contents::Entries(entries), .. } =
                    &mut view.contents
                else {
                    return;
                };
                match result {
                    Ok(mut page) => {
                        if let Some(merged) = &mut entries.merged {
                            page.next = page
                                .next
                                .filter(|next| next != &cursor && !entries.consumed.contains(next));
                            page = merged.append(&cursor, page);
                        }
                        entries.consumed.push(cursor);
                        entries.append(page);
                    }
                    Err(error) => entries.next = Append::Failed { cursor, error },
                }
                cx.notify();
            });
        });
        entries.next = Append::Loading { cursor: loading_cursor, _task: task };
        cx.notify();
    }

    fn retry_append(&mut self, cx: &mut Context<Self>) {
        if let ContentsState::Ready { contents: Contents::Entries(entries), .. } = &mut self.contents {
            if let Append::Failed { cursor, .. } = &entries.next {
                entries.next = Append::Ready(cursor.clone());
            }
            entries.empty_pages = 0;
            self.append(cx);
        }
    }
}

fn filter_local(mut page: ListPage, category: Option<&HistoryCategory>) -> ListPage {
    if let Some(category) = category {
        page.items.retain(|item| match category.kind.as_str() {
            "archive" => matches!(item.target, Some(LinkTarget::Video(_))),
            "pgc" => matches!(item.target, Some(LinkTarget::Page(_))),
            _ => false,
        });
    }
    page
}

fn local_page(
    api: &Application,
    identity: Identity,
    keyword: &str,
    before: Option<NonZeroU64>,
) -> Result<ListPage, RequestError> {
    api.history()
        .map_err(RequestError::Unavailable)?
        .local_history(identity, keyword, before)
        .map_err(|_| RequestError::Unavailable("无法读取本机观看记录".into()))
}

fn account(api: &Application, purpose: Purpose) -> Result<Option<LibraryAccount>, RequestError> {
    let (session, buvid) = api
        .read_account(purpose, app_core::accounts::AccountScope::SavedOnly)
        .map_err(|reason| purpose.read_error(reason))?
        .require_saved("请重新登录此账号。")
        .map_err(RequestError::SignIn)?;
    Ok(session.map(|session| LibraryAccount {
        uid: session.account().mid,
        cookie: session.cookie_header(buvid.as_ref()),
        csrf: session.csrf().map(str::to_owned),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, TestDispatcher, base::test_support::find, component::Root};
    use std::{num::NonZeroU32, time::Duration};
    use ui_core::{incognito::Incognito, services::CurrentSettings};

    fn library_app(incognito: Incognito) -> TestAppContext {
        let app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(CurrentSettings(Default::default()));
            cx.set_global(incognito);
            watch_sync::init(cx);
        });
        app
    }

    fn page(ids: std::ops::RangeInclusive<u64>, next: u32) -> ListPage {
        let items = ids
            .map(|id| ListItem {
                title: id.to_string(),
                subtitle: String::new(),
                owner_id: None,
                cover: None,
                target: LinkTarget::parse(&format!("av{id}")),
                key: Some(ListKey::WatchLater(NonZeroU64::new(id).unwrap())),
                progress: Some(Progress::Elapsed(Duration::from_secs(1))),
                duration: None,
                viewed_at: None,
                is_live: None,
                queueable: true,
            })
            .collect();
        ListPage {
            items,
            next: NonZeroU32::new(next).map(Cursor::Page),
            categories: None,
        }
    }

    #[test]
    fn watch_later_rechecks_fresh_snapshots_and_coalesces_quick_reentry() {
        use app_core::snapshots::SnapshotLookup;
        let fresh = || SnapshotLookup::Fresh(1);
        let later = LibraryList::WatchLater;
        assert_eq!(later.open_mode().plan(fresh), (Some(1), true));
        assert!(!later.refresh_due(Duration::from_millis(500)));
        assert!(later.refresh_due(Duration::from_secs(2)));
        assert_eq!(LibraryList::History.open_mode().plan(fresh), (Some(1), false));
        assert!(!LibraryList::History.refresh_due(Duration::from_secs(2)));
    }

    #[test]
    fn watch_later_keeps_scrolled_pages_until_returning_to_the_top() {
        use gpui_kit::{ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px};

        struct Pane(Entity<LibraryView>);
        impl Render for Pane {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                gpui_kit::div()
                    .flex()
                    .flex_col()
                    .w(px(720.))
                    .h(px(480.))
                    .child(self.0.clone())
            }
        }

        let mut app = library_app(Incognito::Off);
        let mut library = None;
        let (_, cx) = app.add_window_view(|window, cx| {
            window.set_rem_size(ui_kit::ui::BASE_REM_SIZE);
            let view = cx.new(|cx| {
                let visit = LibraryVisit::new(LibraryList::WatchLater);
                let mut view = LibraryView::new(visit, false, window, cx);
                let mut entries = Entries::boxed(page(1..=20, 2), vec![], None);
                entries.append(page(21..=40, 0));
                view.contents = ContentsState::Ready {
                    contents: Contents::Entries(entries),
                    revalidation: Revalidation::Fresh,
                };
                view
            });
            library = Some(view.clone());
            Root::new(cx.new(|_| Pane(view)), window, cx)
        });
        let library = library.unwrap();
        cx.run_until_parked();
        let position = cx.update(|_, cx| library.read(cx).scroll.bounds().center());
        cx.simulate_mouse_move(position, None, Default::default());
        let scroll = |y| ScrollEvent {
            position,
            source: ScrollSource::Trackpad,
            delta: ScrollDelta::Pixels(point(px(0.), px(y))),
            touch_phase: TouchPhase::Moved,
            ..Default::default()
        };
        cx.simulate_event(scroll(-240.));
        cx.run_until_parked();
        let offset = cx.update(|_, cx| {
            library.update(cx, |view, cx| {
                let offset = view.scroll.offset().y;
                assert!(
                    offset < px(0.),
                    "bounds={:?} max={:?}",
                    view.scroll.bounds(),
                    view.scroll.max_offset()
                );
                if let ContentsState::Ready { revalidation, .. } = &mut view.contents {
                    *revalidation = Revalidation::Pending(Box::new(page(2..=18, 0)));
                }
                view.apply_pending();
                cx.notify();
                offset
            })
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            let view = library.read(cx);
            assert_eq!(view.scroll.offset().y, offset);
            assert_eq!(view.entries().unwrap().items.len(), 40);
        });
        cx.simulate_event(scroll(400.));
        cx.run_until_parked();
        cx.update(|_, cx| {
            let view = library.read(cx);
            assert_eq!(view.scroll.offset().y, px(0.));
            let entries = view.entries().unwrap();
            assert_eq!(entries.items[0].title, "2");
            assert_eq!(entries.items.len(), 17);
            assert!(matches!(entries.next, Append::Finished));
        });
    }

    #[test]
    fn history_preview_scrolls_over_video_cards() {
        use gpui_kit::{ScrollDelta, ScrollEvent, ScrollHandle, ScrollSource, TouchPhase, point, px};
        let mut app = library_app(Incognito::Off);
        let scroll = ScrollHandle::new();
        let (_, cx) = app.add_window_view(|window, cx| {
            window.set_rem_size(ui_kit::ui::BASE_REM_SIZE);
            let view = cx.new(|cx| {
                let list = LibraryList::History;
                let mut view = LibraryView::new(LibraryVisit::new(list), true, window, cx);
                view.scroll = scroll.clone();
                let mut page = page(1..=20, 0);
                for (index, item) in page.items.iter_mut().enumerate() {
                    item.key = Some(ListKey::History(app_core::list::HistoryKey {
                        business: "archive".into(),
                        kid: NonZeroU64::new(index as u64 + 1).unwrap(),
                    }));
                }
                view.contents = ContentsState::Ready {
                    contents: Contents::Entries(Entries::boxed(page, vec![], Some(list))),
                    revalidation: Revalidation::Fresh,
                };
                view
            });
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        assert!(scroll.max_offset().x > px(0.));
        let position = scroll.bounds().origin + point(px(40.), px(60.));
        cx.simulate_mouse_move(position, None, Default::default());
        for (source, delta) in [
            (ScrollSource::Trackpad, ScrollDelta::Pixels(point(px(-50.), px(0.)))),
            (ScrollSource::Wheel, ScrollDelta::Lines(point(-1., 0.))),
            (ScrollSource::Wheel, ScrollDelta::Lines(point(0., -1.))),
            (ScrollSource::Pointer, ScrollDelta::Pixels(point(px(0.), px(-15.)))),
        ] {
            let before = scroll.offset().x;
            cx.simulate_event(ScrollEvent {
                position,
                source,
                delta,
                touch_phase: TouchPhase::Moved,
                ..Default::default()
            });
            cx.run_until_parked();
            assert!(scroll.offset().x < before, "{source:?} {delta:?}");
        }
    }

    #[test]
    fn history_defaults_to_the_recording_source_and_keeps_guests_local() {
        let app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(|cx| {
            let uid = NonZeroU64::MIN;
            for enabled in [false, true] {
                cx.set_global(CurrentSettings(ui_core::preferences::Settings {
                    watch_sync_enabled: Some(enabled),
                    ..Default::default()
                }));
                let filter = HistoryFilter::initial(cx);
                assert_eq!(
                    filter.source,
                    if enabled {
                        HistorySource::All
                    } else {
                        HistorySource::Local
                    }
                );
                assert_eq!(filter.local_identity(None), Some(Identity::Guest));
                assert_eq!(filter.local_identity(Some(uid)), (!enabled).then_some(Identity::Saved(uid)));
            }
        });
    }

    #[test]
    fn combined_history_retains_available_source_and_reports_partial_failure() {
        let failure = || RequestError::Retryable("加载失败".into());
        let local = LoadedPage::combined(Ok(page(1..=2, 0)), Err(failure())).unwrap();
        assert_eq!(local.page.items.len(), 2);
        assert_eq!(local.unavailable, Some("云端记录加载失败"));
        let remote = LoadedPage::combined(Err(failure()), Ok((page(1..=1, 0), false))).unwrap();
        assert_eq!(remote.page.items.len(), 1);
        assert_eq!(remote.unavailable, Some("本机记录加载失败"));
        assert!(LoadedPage::combined(Err(failure()), Err(failure())).is_err());
    }

    #[test]
    fn all_sources_never_offers_clear_and_local_hides_cloud_categories() {
        let mut app = library_app(Incognito::Off);
        let mut library = None;
        let (_, cx) = app.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                let mut view =
                    LibraryView::new(LibraryVisit::new(LibraryList::History), false, window, cx);
                view.account = Some(LibraryAccount {
                    uid: NonZeroU64::MIN,
                    cookie: HeaderValue::from_static(""),
                    csrf: None,
                });
                view.width = 1100.;
                view.history_categories =
                    vec![HistoryCategory { kind: "archive".into(), name: "视频".into() }];
                view.history_filter.source = HistorySource::All;
                view.contents = ContentsState::Ready {
                    contents: Contents::Entries(Entries::boxed(page(1..=2, 0), vec![], None)),
                    revalidation: Revalidation::Fresh,
                };
                view.set_selection_mode(true, cx);
                view
            });
            library = Some(view.clone());
            Root::new(view, window, cx)
        });
        let library = library.unwrap();
        for (source, label) in [
            (HistorySource::All, None),
            (HistorySource::Local, Some("清空本机记录")),
            (HistorySource::Cloud, Some("清空云端记录")),
        ] {
            library.update(cx, |view, cx| {
                view.history_filter.source = source;
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(|window, _| {
                let clear = find(window, &[], &"clear-history".into());
                assert_eq!(clear.as_ref().and_then(|button| button.label()), label);
                assert_eq!(
                    gpui_kit::base::test_support::snapshots(window)
                        .iter()
                        .any(|node| node.label() == Some("视频")),
                    source != HistorySource::Local
                );
            });
        }
    }

    #[test]
    fn local_history_opens_from_preview_and_full_list_with_progress() {
        check_history_open("https://www.bilibili.com/video/BV1xx411c7mD?p=2&t=18", Identity::Guest);
        check_history_open(
            "https://www.bilibili.com/bangumi/play/ep42?start_progress=18000",
            Identity::Saved(NonZeroU64::MIN),
        );
    }

    fn check_history_open(url: &str, identity: Identity) {
        use std::{cell::RefCell, rc::Rc};

        let target = LinkTarget::parse(url).unwrap();
        let progress = Some(Progress::Elapsed(Duration::from_secs(18)));
        for layout in [None, Some(MediaLayout::Grid), Some(MediaLayout::List)] {
            let mut app = library_app(Incognito::Off);
            let opened = Rc::new(RefCell::new(Vec::new()));
            let (_, cx) = app.add_window_view(|window, cx| {
                window.set_rem_size(ui_kit::ui::BASE_REM_SIZE);
                let view = cx.new(|cx| {
                    let list = LibraryList::History;
                    let mut visit = LibraryVisit::new(list);
                    visit.layout = layout.unwrap_or_default();
                    let mut view = LibraryView::new(visit, layout.is_none(), window, cx);
                    if let Identity::Saved(uid) = identity {
                        view.account = Some(LibraryAccount {
                            uid,
                            cookie: HeaderValue::from_static(""),
                            csrf: None,
                        });
                    }
                    let mut page = page(1..=1, 0);
                    let item = &mut page.items[0];
                    item.title = "BV1xx411c7mD".into();
                    item.key = Some(ListKey::History(app_core::list::HistoryKey {
                        business: item.title.clone(),
                        kid: NonZeroU64::MIN,
                    }));
                    item.target = Some(target.clone());
                    item.progress = progress;
                    view.contents = ContentsState::Ready {
                        contents: Contents::Entries(Entries::boxed(
                            page,
                            vec![],
                            view.preview.then_some(list),
                        )),
                        revalidation: Revalidation::Fresh,
                    };
                    view
                });
                assert_eq!(view.read(cx).local_history(), Some(identity));
                let events = opened.clone();
                cx.subscribe(&view, move |_, _, event, _| {
                    if let LibraryEvent::Open { target, progress, .. } = event {
                        events.borrow_mut().push((target.clone(), *progress));
                    }
                })
                .detach();
                Root::new(view, window, cx)
            });
            cx.run_until_parked();
            let card = cx.update(|window, _| {
                let remove = find(window, &[], &"card-remove".into()).unwrap();
                remove.bounds().center() - gpui_kit::point(gpui_kit::px(72.), gpui_kit::px(0.))
            });
            cx.simulate_click(card, Default::default());
            cx.run_until_parked();
            assert_eq!(opened.take(), [(target.clone(), progress)]);
        }
    }

    #[test]
    fn watch_later_cards_start_a_queue_in_preview_grid_and_list() {
        use std::{cell::RefCell, rc::Rc};

        let mut app = library_app(Incognito::Off);
        let opened = Rc::new(RefCell::new(None));
        let mut library = None;
        let list = LibraryList::WatchLater;
        let (_, cx) = app.add_window_view(|window, cx| {
            window.set_rem_size(ui_kit::ui::BASE_REM_SIZE);
            let view = cx.new(|cx| LibraryView::new(LibraryVisit::new(list), true, window, cx));
            let events = opened.clone();
            cx.subscribe(&view, move |_, _, event, _| {
                if let LibraryEvent::Playlist(playback) = event {
                    events.replace(Some(playback.clone()));
                }
            })
            .detach();
            library = Some(view.clone());
            Root::new(view, window, cx)
        });
        let library = library.unwrap();
        for layout in [None, Some(MediaLayout::Grid), Some(MediaLayout::List)] {
            library.update(cx, |view, cx| {
                view.preview = layout.is_none();
                view.layout = layout.unwrap_or_default();
                let mut page = page(1..=4, 0);
                page.items[2].queueable = false;
                view.contents = ContentsState::Ready {
                    contents: Contents::Entries(Entries::boxed(
                        page,
                        vec![],
                        view.preview.then_some(list),
                    )),
                    revalidation: Revalidation::Fresh,
                };
                cx.notify();
            });
            cx.run_until_parked();
            let card = cx.update(|window, _| {
                let remove = gpui_kit::base::test_support::find_all(window, &[], &"card-remove".into());
                remove[1].bounds().center() - gpui_kit::point(gpui_kit::px(72.), gpui_kit::px(0.))
            });
            cx.simulate_click(card, Default::default());
            cx.run_until_parked();
            let playback = opened.take().expect("watch later playlist");
            cx.update(|window, _| {
                assert_eq!(find(window, &[], &"play-all".into()).is_some(), layout.is_some());
            });
            assert_eq!(playback.link().start, None);
            let open = playback.open();
            assert!(open.play_now);
            let list = open.playlist.unwrap();
            assert_eq!(list.current().title, "2");
            assert_eq!(list.entries()[list.previous_index().unwrap()].title, "1");
            assert_eq!(list.entries()[list.next_index().unwrap()].title, "4");
        }
    }

    #[test]
    fn library_cards_share_removal_without_activating_the_video() {
        use gpui_kit::component::WindowExt;

        for (list, quick, label) in [
            (LibraryList::WatchLater, "card-favorite", "从稍后再看移除"),
            (LibraryList::History, "watch-later", "删除此条观看记录"),
        ] {
            let mut app = library_app(Incognito::Temporary);
            let mut library = None;
            let (_, cx) = app.add_window_view(|window, cx| {
                window.set_rem_size(ui_kit::ui::BASE_REM_SIZE);
                let view = cx.new(|cx| {
                    let mut view = LibraryView::new(LibraryVisit::new(list), true, window, cx);
                    view.account = Some(LibraryAccount {
                        uid: NonZeroU64::MIN,
                        cookie: HeaderValue::from_static(""),
                        csrf: None,
                    });
                    let mut page = page(1..=1, 0);
                    if matches!(list, LibraryList::History) {
                        page.items[0].key = Some(ListKey::History(app_core::list::HistoryKey {
                            business: "archive".into(),
                            kid: NonZeroU64::MIN,
                        }));
                    }
                    view.contents = ContentsState::Ready {
                        contents: Contents::Entries(Entries::boxed(page, vec![], Some(list))),
                        revalidation: Revalidation::Fresh,
                    };
                    view
                });
                cx.subscribe(&view, |_, _, event, _| {
                    assert!(!matches!(event, LibraryEvent::Open { .. } | LibraryEvent::Playlist(..)));
                })
                .detach();
                library = Some(view.clone());
                Root::new(view, window, cx)
            });
            let library = library.unwrap();
            for layout in [None, Some(MediaLayout::Grid), Some(MediaLayout::List)] {
                library.update(cx, |view, cx| {
                    view.preview = layout.is_none();
                    view.layout = layout.unwrap_or_default();
                    cx.notify();
                });
                cx.run_until_parked();
                let remove = cx.update(|window, _| {
                    let remove = find(window, &[], &"card-remove".into()).expect("removal button");
                    assert_eq!(remove.label(), Some(label));
                    let quick = find(window, &[], &quick.into()).expect("quick action");
                    assert!(quick.bounds().right() <= remove.bounds().left());
                    assert!(find(window, &[], &"card-more".into()).is_some());
                    remove.bounds().center()
                });
                if layout.is_none() {
                    let cover = remove - gpui_kit::point(gpui_kit::px(72.), gpui_kit::px(0.));
                    cx.simulate_mouse_move(cover, None, Default::default());
                    cx.update(|window, cx| {
                        window.draw(cx).clear(cx);
                        assert!(window.painted_quads().iter().any(|quad| {
                            quad.bounds.contains(&remove.scale(window.scale_factor()))
                                && quad.background == Palette::LIGHT.card_action_fill().into()
                        }));
                    });
                }
                cx.simulate_mouse_move(remove, None, Default::default());
                cx.simulate_click(remove, Default::default());
                cx.run_until_parked();
                cx.update(|window, cx| assert!(window.has_active_dialog(cx)));
                cx.simulate_keystrokes("escape");
                cx.run_until_parked();
                cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
                library.update(cx, |view, _| assert!(!view.actions.working()));
            }
            library.update(cx, |view, cx| view.set_selection_mode(true, cx));
            cx.run_until_parked();
            cx.update(|window, _| {
                for id in [quick, "card-remove", "card-more"] {
                    assert!(find(window, &[], &id.into()).is_none());
                }
            });
        }
    }

    #[test]
    fn history_selection_does_not_include_later_pages_or_confuse_identical_presets() {
        let completed = |id| {
            let mut page = page(id..=id, 0);
            page.items[0].key = Some(ListKey::History(app_core::list::HistoryKey {
                business: "archive".into(),
                kid: NonZeroU64::new(id).unwrap(),
            }));
            page.items[0].progress = Some(Progress::Completed);
            page
        };
        let mut entries = Entries::boxed(completed(1), vec![], None);
        let selection = Selection {
            keys: entries.completed.clone(),
            preset: Some(SelectionPreset::Completed),
        };
        assert_eq!(selection.active(&entries), Some(SelectionPreset::Completed));
        entries.append(completed(2));
        assert_eq!(selection.active(&entries), None);
        assert_eq!(selection.keys.len(), 1);
    }

    #[test]
    fn management_separates_list_cleanup_from_deleting_selected_items() {
        use gpui_kit::{component::WindowExt, base::test_support::snapshots};
        let segment = |window: &Window, label: &str| {
            snapshots(window)
                .into_iter()
                .find(|node| node.label() == Some(label))
                .unwrap()
        };
        for list in [LibraryList::History, LibraryList::WatchLater] {
            let history = matches!(list, LibraryList::History);
            let mut app = library_app(Incognito::Off);
            let mut library = None;
            let (_, cx) = app.add_window_view(|window, cx| {
                window.set_rem_size(ui_kit::ui::BASE_REM_SIZE);
                let view = cx.new(|cx| {
                    let mut view = LibraryView::new(LibraryVisit::new(list), false, window, cx);
                    let mut page = page(1..=3, 0);
                    page.items[0].title =
                        "从地球出发，一艘载人飞船如何抵达空间站？回顾整个航天发射和轨道对接过程".into();
                    page.items[0].progress = Some(Progress::Completed);
                    if history {
                        for (index, item) in page.items.iter_mut().enumerate() {
                            item.key = Some(ListKey::History(app_core::list::HistoryKey {
                                business: "archive".into(),
                                kid: NonZeroU64::new(index as u64 + 1).unwrap(),
                            }));
                        }
                    } else {
                        view.account = Some(LibraryAccount {
                            uid: NonZeroU64::MIN,
                            cookie: HeaderValue::from_static(""),
                            csrf: None,
                        });
                    }
                    view.contents = ContentsState::Ready {
                        contents: Contents::Entries(Entries::boxed(page, vec![], None)),
                        revalidation: Revalidation::Fresh,
                    };
                    view
                });
                library = Some(view.clone());
                Root::new(view, window, cx)
            });
            let library = library.unwrap();
            cx.run_until_parked();
            let clear = if history { "clear-history" } else { "clear-later" };
            let manage = cx.update(|window, _| {
                assert!(find(window, &[], &clear.into()).is_none());
                find(window, &[], &"library-selection-mode".into())
                    .unwrap()
                    .bounds()
                    .center()
            });
            cx.simulate_click(manage, Default::default());
            cx.run_until_parked();
            let select = cx.update(|window, _| {
                assert!(find(window, &[], &clear.into()).is_some());
                assert!(find(window, &[], &"delete-selected-library".into()).is_none());
                assert!(find(window, &[], &"library-selection-mode".into()).is_none());
                if history {
                    let completed = segment(window, "选择已加载的 1 条已看完记录");
                    assert_eq!(completed.selected(), Some(false));
                    completed.bounds().center()
                } else {
                    find(window, &[], &"select-loaded-library".into())
                        .unwrap()
                        .bounds()
                        .center()
                }
            });
            cx.simulate_click(select, Default::default());
            cx.run_until_parked();
            library.update(cx, |view, _| {
                let selected = &view.selection.as_ref().unwrap().keys;
                assert_eq!(selected.len(), if history { 1 } else { 3 });
                assert!(selected.contains(view.entries().unwrap().items[0].key.as_ref().unwrap()));
            });
            let remove = cx.update(|window, cx| {
                assert!(!window.has_active_dialog(cx));
                assert!(find(window, &[], &clear.into()).is_none());
                find(window, &[], &"delete-selected-library".into())
                    .unwrap()
                    .bounds()
                    .center()
            });
            cx.simulate_click(remove, Default::default());
            cx.run_until_parked();
            cx.update(|window, cx| assert!(window.has_active_dialog(cx)));
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            library.update(cx, |view, cx| {
                let entries = view.entries().unwrap();
                assert_eq!(entries.items.len(), 3);
                assert_eq!(view.selection.as_ref().unwrap().keys.len(), if history { 1 } else { 3 });
                if history {
                    let unfinished = entries.items[1].key.clone().unwrap();
                    view.set_selected(&unfinished, true, cx);
                }
            });
            cx.run_until_parked();
            if history {
                let all = cx.update(|window, _| {
                    let all = segment(window, "全选已加载的 3 条记录");
                    assert_eq!(all.selected(), Some(false));
                    assert_eq!(segment(window, "选择已加载的 1 条已看完记录").selected(), Some(false));
                    all.bounds().center()
                });
                for (position, expected, count) in [
                    (all, Some(SelectionPreset::All), 3),
                    (select, Some(SelectionPreset::Completed), 1),
                    (select, None, 0),
                ] {
                    cx.simulate_click(position, Default::default());
                    cx.run_until_parked();
                    library.update(cx, |view, _| {
                        let selection = view.selection.as_ref().unwrap();
                        assert_eq!(selection.keys.len(), count);
                        assert_eq!(selection.active(view.entries().unwrap()), expected);
                    });
                    cx.update(|window, _| {
                        assert_eq!(
                            segment(window, "全选已加载的 3 条记录").selected(),
                            Some(expected == Some(SelectionPreset::All))
                        );
                        assert_eq!(
                            segment(window, "选择已加载的 1 条已看完记录").selected(),
                            Some(expected == Some(SelectionPreset::Completed))
                        );
                    });
                }
            }
            library.update(cx, |view, cx| {
                assert!(view.dismiss_management(cx));
                assert!(view.selection.is_none());
                assert!(!view.dismiss_management(cx));
            });
            cx.run_until_parked();
            cx.update(|window, _| {
                assert!(find(window, &[], &"library-selection-mode".into()).is_some());
                assert!(find(window, &[], &"delete-selected-library".into()).is_none());
            });
        }
    }

    #[test]
    fn watch_later_preview_keeps_full_pages_and_skips_overlap_and_unavailable_items() {
        let mut entries = Entries::boxed(page(1..=20, 2), vec![], Some(LibraryList::WatchLater));
        let mut more = page(20..=40, 0);
        more.items[1].target = None;
        entries.append(more);
        assert_eq!(entries.items.len(), 39);
        assert_eq!(entries.items[19].title, "20");
        assert_eq!(entries.items[20].title, "22");
        assert!(matches!(entries.next, Append::Finished));
    }

    #[test]
    fn continue_watching_filters_every_page_and_pauses_after_consecutive_empty_pages() {
        let history = |id, progress| {
            let mut page = page(id..=id, 0);
            let kid = NonZeroU64::new(id).unwrap();
            page.items[0].key = Some(ListKey::History(app_core::list::HistoryKey {
                business: "archive".into(),
                kid,
            }));
            page.items[0].progress = Some(progress);
            page.next = Some(Cursor::History(app_core::list::HistoryPosition {
                item_id: id,
                viewed_at: kid,
                business: Some(app_core::list::HistoryBusiness::Video),
            }));
            page
        };
        let mut entries =
            Entries::boxed(history(1, Progress::Completed), vec![], Some(LibraryList::History));
        assert!(entries.prefetch());
        entries.append(history(2, Progress::Completed));
        assert!(entries.prefetch());
        entries.append(history(3, Progress::Completed));
        assert!(entries.items.is_empty());
        assert!(!entries.prefetch());
        assert!(matches!(entries.next, Append::Ready(_)));
        entries.append(history(4, Progress::Elapsed(Duration::from_secs(3))));
        assert_eq!(entries.items[0].title, "4");
        assert!(entries.prefetch());
    }
}
