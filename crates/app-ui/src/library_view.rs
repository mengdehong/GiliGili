mod actions;
mod render;

use std::{collections::BTreeSet, num::NonZeroU64, rc::Rc, time::Duration};

use app_core::{
    Application, Episode, RequestError,
    accounts::Purpose,
    comments::Source,
    links::LinkTarget,
    list::{
        Cursor, HistoryCategory, HistoryKey, List, ListKey, ListPage, Progress, WatchLaterQuery,
    },
};
use gpui_kit::{
    Context, Entity, EventEmitter, ScrollHandle, Subscription, Window,
    base::input::{InputEvent, InputState},
    prelude::*,
};
use http::HeaderValue;
use media_core::playlist::Playlist;

use crate::{
    MainView, PlaybackLink,
    account_view::{self, AccountChanges},
    navigation::{Library, Route},
    ui::{Palette, Read},
};

#[derive(Clone)]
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
    Entries(ListPage),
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
    position: Option<Cursor>,
    previous: Vec<Option<Cursor>>,
    contents: Read<Contents>,
    actions: actions::Actions,
    selected: BTreeSet<ListKey>,
    completed: BTreeSet<HistoryKey>,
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
                if matches!(event, InputEvent::PressEnter { .. }) {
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
            position: None,
            previous: Vec::new(),
            contents: Read::Idle,
            actions: actions::Actions::default(),
            selected: BTreeSet::new(),
            completed: BTreeSet::new(),
            scroll: ScrollHandle::new(),
            palette: Palette::LIGHT,
            width: 720.,
        };
        view.load(&[], cx);
        view
    }

    pub fn title(&self) -> &'static str {
        self.list.label()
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
            if self.account.as_ref().is_some_and(|previous| {
                account(&crate::application(cx), self.list.purpose())
                    .ok()
                    .flatten()
                    .is_some_and(|current| current.uid == previous.uid)
            }) {
                self.load(&[], cx);
                return;
            }
            self.account = None;
            self.history_category = None;
            self.history_categories.clear();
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
        self.position = None;
        self.previous.clear();
        self.selected.clear();
        self.completed.clear();
        self.actions.transfer = None;
        self.load(removed, cx);
    }

    fn load(&mut self, removed: &[NonZeroU64], cx: &mut Context<Self>) {
        self.account_revision = AccountChanges::revision(cx, self.list.purpose());
        self.scroll.set_offset(Default::default());
        let api = crate::application(cx);
        let list = self.list.clone();
        let purpose = list.purpose();
        let uid = self.account.as_ref().map(|account| account.uid);
        let watch_later = self.watch_later;
        let category = self.history_category.clone();
        let keyword = self.keyword.clone();
        let position = self.position.clone();
        let removed = removed.to_vec();
        let task = cx.spawn(async move |view, cx| {
            let account_api = api.clone();
            let current = cx
                .background_executor()
                .spawn(async move { account(&account_api, purpose) })
                .await;
            let Some(account) = (match current {
                Ok(Some(account)) => view
                    .update(cx, |view, cx| {
                        if uid != Some(account.uid) {
                            view.position = None;
                            view.previous.clear();
                            view.selected.clear();
                            view.completed.clear();
                        }
                        view.account = Some(account.clone());
                        view.ensure_history_status(&account, cx);
                        account
                    })
                    .ok(),
                result => {
                    let _ = view.update(cx, |view, cx| {
                        view.account = None;
                        view.position = None;
                        view.previous.clear();
                        view.actions = actions::Actions::default();
                        view.contents = result.map(|_| Contents::SignIn).into();
                        cx.notify();
                    });
                    None
                }
            }) else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    let same_account = uid == Some(account.uid);
                    let position = position.as_ref().filter(|_| same_account);
                    match list {
                        LibraryList::History => fetch(
                            &api,
                            List::History(category.as_ref().filter(|_| same_account)),
                            account,
                            &keyword,
                            position,
                        ),
                        LibraryList::WatchLater => {
                            let mut page = fetch(
                                &api,
                                List::WatchLater(watch_later),
                                account,
                                &keyword,
                                position,
                            )?;
                            if same_account && !removed.is_empty() {
                                page.items.retain(|item| match &item.key {
                                    Some(ListKey::WatchLater(aid)) => !removed.contains(aid),
                                    _ => true,
                                });
                            }
                            Ok(page)
                        }
                    }
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.contents = result
                    .map(|mut page| {
                        if let Some(categories) = page.categories.take() {
                            view.history_categories = categories;
                        }
                        for item in &page.items {
                            if let Some(ListKey::History(key)) = &item.key {
                                if item.progress == Some(Progress::Completed) {
                                    view.completed.insert(key.clone());
                                } else {
                                    view.completed.remove(key);
                                }
                            }
                        }
                        Contents::Entries(page)
                    })
                    .into();
                cx.notify();
            });
        });
        self.contents = Read::Loading { _task: task };
        cx.notify();
    }

    fn entries(&self) -> Option<&ListPage> {
        match &self.contents {
            Read::Ready(Contents::Entries(entries)) => Some(entries),
            _ => None,
        }
    }

    fn next_page(&mut self, cx: &mut Context<Self>) {
        if !self.actions.working()
            && let Some(entries) = self.entries()
            && let Some(next) = entries.next.clone()
        {
            self.previous.push(self.position.replace(next));
            self.load(&[], cx);
        }
    }

    fn previous_page(&mut self, cx: &mut Context<Self>) {
        if !self.actions.working()
            && let Some(previous) = self.previous.pop()
        {
            self.position = previous;
            self.load(&[], cx);
        }
    }
}

fn fetch(
    api: &Application,
    source: List<'_>,
    account: LibraryAccount,
    keyword: &str,
    position: Option<&Cursor>,
) -> Result<ListPage, RequestError> {
    api.library()
        .content_list(source, keyword, position, &account.cookie)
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
    pub(crate) fn open_library(
        &mut self,
        list: LibraryList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_current(window, cx);
        let history = matches!(list, LibraryList::History);
        let library = cx.new(|cx| LibraryView::new(list, window, cx));
        let events = cx.subscribe_in(&library, window, move |view, library, event, window, cx| {
            if !matches!(view.history.current(), Route::Library { view: current, .. } if current == library) {
                return;
            }
            match event {
                LibraryEvent::SignIn => account_view::open_or_focus(&mut view.account_window, cx),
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
                            view.open_web_page(url.as_str(), window, cx);
                        }
                    }
                },
            }
        });
        self.history.push(Route::Library {
            view: library,
            _events: Rc::new(events),
        });
        self.show_current(window, cx);
    }
}
