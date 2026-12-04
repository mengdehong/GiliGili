mod actions;
mod render;

use std::{collections::BTreeSet, num::NonZeroU64, time::Duration};

use app_core::{
    Application, Episode, RequestError,
    accounts::Purpose,
    comments::Source,
    links::LinkTarget,
    list::{Cursor, HistoryCategory, List, ListItem, ListKey, ListPage, Progress, WatchLaterQuery},
};
use gpui_kit::{
    Context, Entity, EventEmitter, ScrollHandle, Subscription, Task, Window,
    base::input::{InputEvent, InputState},
    prelude::*,
};
use http::HeaderValue;
use media_core::playlist::Playlist;

use crate::{
    MainView, PageContent, PlaybackLink,
    account_view::AccountChanges,
    navigation::Library,
    settings_view::Section,
    ui::{Palette, Read},
};

#[derive(Clone, Copy)]
pub enum LibraryList {
    History,
    WatchLater,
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
    Playlist(Playlist<Episode>),
    SignIn,
}

#[derive(Clone)]
struct LibraryAccount {
    uid: NonZeroU64,
    cookie: HeaderValue,
    csrf: Option<String>,
}

enum Contents {
    SignIn,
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
    keyword: String,
    watch_later: WatchLaterQuery,
    history_category: Option<HistoryCategory>,
    history_categories: Vec<HistoryCategory>,
    account: Option<LibraryAccount>,
    account_revision: u64,
    contents: Read<Contents>,
    actions: actions::Actions,
    selection: Option<BTreeSet<ListKey>>,
    scroll: ScrollHandle,
    palette: Palette,
    width: f32,
}

impl EventEmitter<LibraryEvent> for LibraryView {}

impl LibraryView {
    fn new(list: LibraryList, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (search, _search_events) = {
            let input = cx
                .new(|cx| InputState::new(window, cx).placeholder(format!("搜索{}", list.label())));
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
        let mut view = Self {
            account_revision: AccountChanges::revision(cx, list.purpose()),
            list,
            search,
            _search_events,
            keyword: String::new(),
            watch_later: WatchLaterQuery::default(),
            history_category: None,
            history_categories: Vec::new(),
            account: None,
            contents: Read::Idle,
            actions: actions::Actions::default(),
            selection: None,
            scroll: ScrollHandle::new(),
            palette: Palette::LIGHT,
            width: 720.,
        };
        view.first_page(&[], cx);
        view
    }

    pub fn set_layout(&mut self, width: f32, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette || self.width != width {
            self.palette = palette;
            self.width = width;
            cx.notify();
        }
    }

    pub fn refresh_account(&mut self, cx: &mut Context<Self>) {
        if self.account_revision != AccountChanges::revision(cx, self.list.purpose()) {
            self.actions = actions::Actions::default();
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

    fn first_page(&mut self, removed: &[NonZeroU64], cx: &mut Context<Self>) {
        let list = self.list;
        let revision = AccountChanges::revision(cx, list.purpose());
        let previous = self.account.as_ref().map(|account| account.uid);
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
                        view.ensure_history_status(&account, cx);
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
                        result.map(|_| Contents::SignIn).into()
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
    let selected = api
        .read_account(purpose, app_core::accounts::AccountScope::SavedOnly)
        .map_err(|reason| RequestError::Retryable(format!("无法读取列表账号。{reason}")))?;
    Ok(selected.session.map(|session| LibraryAccount {
        uid: session.account().mid,
        cookie: session.cookie_header(selected.buvid.as_ref()),
        csrf: session.csrf().map(str::to_owned),
    }))
}

impl MainView {
    pub(crate) fn library_content(
        list: LibraryList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PageContent {
        let history = matches!(list, LibraryList::History);
        let library = cx.new(|cx| LibraryView::new(list, window, cx));
        let events = cx.subscribe_in(&library, window, move |view, library, event, window, cx| {
            if !matches!(view.current_page().map(|page| &page.content), Some(PageContent::Library { view: current, .. }) if current == library) {
                return;
            }
            match event {
                LibraryEvent::SignIn => view.open_settings_section(Section::Accounts, window, cx),
                LibraryEvent::Playlist(playlist) => {
                    let link = playlist.current().playback_link(true);
                    view.open_detail(link, None, Some(playlist.clone()), None, true, window, cx);
                }
                LibraryEvent::Open { target, progress, play_now } => match target {
                    LinkTarget::Video(link) => {
                        view.open_detail(link.clone(), None, None, None, history || *play_now, window, cx);
                    }
                    LinkTarget::VideoComment(link, anchor) => {
                        view.open_detail(link.clone(), None, None, Some(*anchor), *play_now, window, cx);
                    }
                    LinkTarget::Page(url) | LinkTarget::Short(url) => {
                        if let Some(link) = PlaybackLink::from_url(url) {
                            let start = history.then(|| progress.map_or(Duration::ZERO, Progress::start));
                            view.open_playback_link(link, start, window, cx);
                        } else if let Some(source) = Source::from_url(url) {
                            view.open_comments(source, url.clone(), window, cx);
                        } else {
                            Self::open_web_page(url.as_str(), view.settings.browser, window, cx);
                        }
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
