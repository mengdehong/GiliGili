mod actions;
mod render;

use std::{collections::BTreeSet, num::NonZeroU64, time::Duration};

use app_core::{
    Application, RequestError,
    accounts::Purpose,
    links::LinkTarget,
    list::{Cursor, HistoryCategory, List, ListItem, ListKey, ListPage, Progress, WatchLaterQuery},
};
use gpui_kit::{
    App, Context, Entity, EventEmitter, ScrollHandle, Subscription, Task, Window,
    base::input::{InputEvent, InputState},
    prelude::*,
};
use http::HeaderValue;

use crate::{
    MainView, PageContent,
    account_view::AccountChanges,
    navigation::{Library, links::LinkPlayback},
    ui::{Palette, Read},
    watch_sync,
};

#[derive(Clone, Copy)]
pub enum LibraryList {
    History,
    WatchLater,
}

#[derive(Clone)]
pub(crate) struct LibraryVisit {
    list: LibraryList,
    input: String,
    keyword: String,
    watch_later: WatchLaterQuery,
    history: Option<(NonZeroU64, HistoryCategory)>,
}

impl LibraryList {
    fn label(&self) -> &'static str {
        match self {
            Self::History => Library::History.label(),
            Self::WatchLater => Library::WatchLater.label(),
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
enum LibraryEvent {
    Open {
        target: LinkTarget,
        progress: Option<Progress>,
        play_now: bool,
    },
    Playlist(crate::ListPlayback),
    WatchSync(bool),
}

#[derive(Clone)]
struct LibraryAccount {
    uid: NonZeroU64,
    cookie: HeaderValue,
    csrf: Option<String>,
}

enum Contents {
    Guest,
    Entries(Entries),
}

enum Append {
    Ready(Cursor),
    Loading { _task: Task<()> },
    Failed { cursor: Cursor, error: RequestError },
    Finished,
}

struct Entries {
    items: Vec<ListItem>,
    next: Append,
    consumed: Vec<Cursor>,
    removed: Vec<NonZeroU64>,
}

impl Entries {
    fn new(page: ListPage, removed: Vec<NonZeroU64>) -> Self {
        let mut entries = Self {
            items: Vec::new(),
            next: Append::Finished,
            consumed: Vec::new(),
            removed,
        };
        entries.append(page);
        entries
    }

    fn append(&mut self, page: ListPage) {
        let mut keys = self
            .items
            .iter()
            .filter_map(|item| item.key.clone())
            .collect::<BTreeSet<_>>();
        self.items
            .extend(page.items.into_iter().filter(|item| match &item.key {
                Some(ListKey::WatchLater(aid)) if self.removed.contains(aid) => false,
                Some(key) => keys.insert(key.clone()),
                None => true,
            }));
        self.next = page
            .next
            .filter(|cursor| !self.consumed.contains(cursor))
            .map_or(Append::Finished, Append::Ready);
    }
}

pub struct LibraryView {
    list: LibraryList,
    search: Entity<InputState>,
    _search_events: Subscription,
    _watch_sync_events: Option<Subscription>,
    keyword: String,
    watch_later: WatchLaterQuery,
    history_category: Option<HistoryCategory>,
    history_categories: Vec<HistoryCategory>,
    account: Option<LibraryAccount>,
    account_revision: u64,
    history_watermark: u64,
    contents: Read<Contents>,
    actions: actions::Actions,
    selection: Option<BTreeSet<ListKey>>,
    scroll: ScrollHandle,
    palette: Palette,
    width: f32,
}

impl EventEmitter<LibraryEvent> for LibraryView {}

impl LibraryView {
    fn restore(visit: LibraryVisit, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let LibraryVisit {
            list,
            input,
            keyword,
            watch_later,
            history,
        } = visit;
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
            watch_sync::refresh(false, cx);
            cx.observe(&sync, |_, _, cx| cx.notify())
        });
        let previous = history.as_ref().map(|(uid, _)| *uid);
        let mut view = Self {
            account_revision: AccountChanges::revision(cx, list.purpose()),
            history_watermark: 0,
            list,
            search,
            _search_events,
            _watch_sync_events,
            keyword,
            watch_later,
            history_category: history.map(|(_, category)| category),
            history_categories: Vec::new(),
            account: None,
            contents: Read::Idle,
            actions: actions::Actions::default(),
            selection: None,
            scroll: ScrollHandle::new(),
            palette: Palette::LIGHT,
            width: 720.,
        };
        view.load_first_page(&[], previous, cx);
        view
    }

    pub(crate) fn visit(&self, cx: &App) -> LibraryVisit {
        LibraryVisit {
            list: self.list,
            input: self.search.read(cx).value().to_string(),
            keyword: self.keyword.clone(),
            watch_later: self.watch_later,
            history: self
                .account
                .as_ref()
                .zip(self.history_category.clone())
                .map(|(account, category)| (account.uid, category)),
        }
    }

    pub fn set_layout(&mut self, width: f32, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette || self.width != width {
            self.palette = palette;
            self.width = width;
            cx.notify();
        }
    }

    pub fn refresh_account(&mut self, cx: &mut Context<Self>) {
        let history = matches!(self.list, LibraryList::History);
        if history {
            watch_sync::refresh(false, cx);
        }
        if self.account_revision != AccountChanges::revision(cx, self.list.purpose()) {
            self.actions = actions::Actions::default();
            self.first_page(&[], cx);
        } else if history
            && !self.actions.working()
            && self.account.as_ref().is_some_and(|account| {
                watch_sync::history_revision(account.uid, cx) > self.history_watermark
            })
        {
            self.first_page(&[], cx);
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.actions.working() {
            return;
        }
        self.actions.notice = None;
        self.keyword = self.search.read(cx).value().trim().to_owned();
        self.first_page(&[], cx);
    }

    pub(crate) fn can_refresh(&self) -> bool {
        !self.actions.working()
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.actions.notice = None;
        self.refresh_history_status(cx);
        self.first_page(&[], cx);
    }

    fn first_page(&mut self, removed: &[NonZeroU64], cx: &mut Context<Self>) {
        let previous = self.account.as_ref().map(|account| account.uid);
        self.load_first_page(removed, previous, cx);
    }

    fn load_first_page(
        &mut self,
        removed: &[NonZeroU64],
        previous: Option<NonZeroU64>,
        cx: &mut Context<Self>,
    ) {
        let list = self.list;
        if matches!(list, LibraryList::History) {
            self.history_watermark = watch_sync::history_watermark(cx);
        }
        let revision = AccountChanges::revision(cx, list.purpose());
        if revision != self.account_revision {
            self.account = None;
            self.selection = None;
        } else if let Some(selection) = &mut self.selection {
            selection.clear();
        }
        self.account_revision = revision;
        self.actions.transfer = None;
        self.scroll.set_offset(Default::default());

        let api = crate::application(cx);
        let watch_later = self.watch_later;
        let category = self.history_category.clone();
        let keyword = self.keyword.clone();
        let removed = removed.to_vec();
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    account(&api, list.purpose()).map(|account| {
                        account.map(|account| {
                            let source = list.source(
                                category.as_ref().filter(|_| previous == Some(account.uid)),
                                watch_later,
                            );
                            let page =
                                api.library()
                                    .content_list(source, &keyword, None, &account.cookie);
                            (account, page)
                        })
                    })
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if revision != AccountChanges::revision(cx, list.purpose()) {
                    return;
                }
                let current = result
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .map(|(account, _)| account.uid);
                if current != previous {
                    view.history_category = None;
                    view.history_categories.clear();
                    view.selection = None;
                }
                view.contents = match result {
                    Ok(Some((account, page))) => {
                        view.account = Some(account);
                        page.map(|mut page| {
                            if let Some(categories) = page.categories.take() {
                                view.history_categories = categories;
                            }
                            let removed = if current == previous {
                                removed
                            } else {
                                Vec::new()
                            };
                            Contents::Entries(Entries::new(page, removed))
                        })
                        .into()
                    }
                    result => {
                        view.account = None;
                        view.actions = actions::Actions::default();
                        result.map(|_| Contents::Guest).into()
                    }
                };
                cx.notify();
            });
        });
        self.contents = Read::Loading { _task: task };
        cx.notify();
    }

    fn entries(&self) -> Option<&Entries> {
        match &self.contents {
            Read::Ready(Contents::Entries(entries)) => Some(entries),
            _ => None,
        }
    }

    fn append(&mut self, cx: &mut Context<Self>) {
        let revision = self.account_revision;
        if revision != AccountChanges::revision(cx, self.list.purpose()) || self.actions.working() {
            return;
        }
        let (Some(account), Read::Ready(Contents::Entries(entries))) =
            (&self.account, &mut self.contents)
        else {
            return;
        };
        let Append::Ready(cursor) = &entries.next else {
            return;
        };
        let cursor = cursor.clone();
        let request_cursor = cursor.clone();
        let api = crate::application(cx);
        let list = self.list;
        let watch_later = self.watch_later;
        let category = self.history_category.clone();
        let keyword = self.keyword.clone();
        let cookie = account.cookie.clone();
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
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
                let Read::Ready(Contents::Entries(entries)) = &mut view.contents else {
                    return;
                };
                match result {
                    Ok(page) => {
                        entries.consumed.push(cursor);
                        entries.append(page);
                    }
                    Err(error) => entries.next = Append::Failed { cursor, error },
                }
                cx.notify();
            });
        });
        entries.next = Append::Loading { _task: task };
        cx.notify();
    }

    fn retry_append(&mut self, cx: &mut Context<Self>) {
        if let Read::Ready(Contents::Entries(entries)) = &mut self.contents
            && let Append::Failed { cursor, .. } = &entries.next
        {
            entries.next = Append::Ready(cursor.clone());
            self.append(cx);
        }
    }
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

impl MainView {
    pub(crate) fn library_content(
        list: LibraryList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageContent {
        Self::restore_library_content(
            LibraryVisit {
                list,
                input: String::new(),
                keyword: String::new(),
                watch_later: WatchLaterQuery::default(),
                history: None,
            },
            window,
            cx,
        )
    }

    pub(crate) fn restore_library_content(
        visit: LibraryVisit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageContent {
        let history = matches!(visit.list, LibraryList::History);
        let library = cx.new(|cx| LibraryView::restore(visit, window, cx));
        let events = cx.subscribe_in(&library, window, move |view, library, event, window, cx| {
            if !matches!(view.current_page().map(|page| &page.content), Some(PageContent::Library { view: current, .. }) if current == library) {
                return;
            }
            match event {
                LibraryEvent::WatchSync(enabled) => {
                    if cx.global::<crate::incognito::Incognito>().is_enabled() {
                        return;
                    }
                    let saved = watch_sync::set_enabled(*enabled, cx);
                    library.update(cx, |library, cx| {
                        library.actions.notice = saved.err();
                        cx.notify();
                    });
                }
                LibraryEvent::Playlist(playback) => {
                    view.open_list_playback(playback, window, cx);
                }
                LibraryEvent::Open { target, progress, play_now } => match target {
                    LinkTarget::Video(link) => {
                        view.open_detail(link.clone(), None, None, None, history || *play_now, window, cx);
                    }
                    LinkTarget::VideoComment(link, anchor) => {
                        view.open_detail(link.clone(), None, None, Some(*anchor), *play_now, window, cx);
                    }
                    LinkTarget::Page(_) | LinkTarget::Short(_) => {
                        view.open_link_target_with_playback(
                            target,
                            LinkPlayback {
                                play_now: *play_now,
                                history_start: history.then(|| progress.map_or(Duration::ZERO, Progress::start)),
                            },
                            window,
                            cx,
                        );
                    }
                },
            }
        });
        PageContent::Library {
            view: library,
            _events: events,
        }
    }
}
