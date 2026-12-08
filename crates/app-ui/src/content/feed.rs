use app_core::list::{ListAction, PlaylistStart};
use media_core::playlist::{Order, Playlist};
mod account;
mod actions;
mod preview;
mod render;
mod reveal;
mod weekly;

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    num::NonZeroU64,
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};

use app_core::{
    Application, Episode, RequestError, VideoCard,
    accounts::{Account, Purpose},
    feed::{Card, CardTarget, Page as CardPage, PageRequest, RankCategory, Source, WeeklyIssue},
    links::{Bvid, VideoId, VideoLink},
};
use gpui_kit::{Context, FocusHandle, ScrollHandle, Task, Window, point};

use crate::{
    LocalHistory, MainView, PageContent, PageState,
    account_view::AccountChanges,
    browse_nav::PopularTab as Popular,
    navigation::{HomeTab, Page, Route},
    preferences::{
        Settings,
        feed::{FeedPrefs, Filters, Scope},
    },
    ui::{Read, feedback::Feedback},
};

use super::grid::{BrowseColumns, CardGrid};
use account::Reader;
pub(crate) use account::platform_blocks;
use actions::CardActions;
use reveal::CoverReveal;

const RECOMMENDATION_REFRESH_INTERVAL: Duration = Duration::from_millis(500);
const MAX_FEED_CARDS: usize = 384;
const MAX_CACHED_FEEDS: usize = 8;
const MAX_RECENT_CURSORS: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Feed {
    Recommended(Source),
    Popular,
    Ranking(RankCategory),
    Weekly(u32),
    Classics,
}

impl Feed {
    fn scope(self) -> Scope {
        match self {
            Self::Recommended(source) => Scope::Recommendation(source),
            _ => Scope::Browse,
        }
    }

    fn start(self, operation: LoadKind, cx: &gpui_kit::App) -> FeedRequest {
        let api = crate::application(cx);
        FeedRequest {
            started: Instant::now(),
            task: cx
                .background_executor()
                .spawn(async move { self.fetch(&api, operation) }),
        }
    }

    fn fetch(self, api: &Application, operation: LoadKind) -> Result<CardPage, RequestError> {
        let unpaged = |cards| CardPage { cards, next: None };
        let page = match operation {
            LoadKind::More(page) => page,
            _ => 1,
        };
        match self {
            Self::Recommended(source) => {
                let reader = Reader::selected(api, Purpose::Recommendations)?;
                api.feeds().recommendations(
                    source,
                    match operation {
                        LoadKind::Initial => PageRequest::Initial,
                        LoadKind::Refresh(index) => PageRequest::Refresh(index),
                        LoadKind::More(index) => PageRequest::More(index),
                    },
                    reader.cookie().as_ref(),
                    reader
                        .session
                        .as_ref()
                        .and_then(|session| session.access_key()),
                    reader.buvid.as_ref(),
                )
            }
            Self::Popular => api.feeds().popular_page(page),
            Self::Ranking(category) => {
                let reader = Reader::selected(api, Purpose::Recommendations)?;
                api.feeds()
                    .ranking_cards(category, reader.cookie().as_ref())
                    .map(unpaged)
            }
            Self::Weekly(number) => api.feeds().weekly(number).map(unpaged),
            Self::Classics => api.feeds().classics(page),
        }
    }
}

#[derive(Clone, Copy)]
enum LoadKind {
    Initial,
    Refresh(u32),
    More(u32),
}

struct FeedRequest {
    started: Instant,
    task: Task<Result<CardPage, RequestError>>,
}

enum AppendTrigger {
    Prefetch { visible_cards: usize },
    Button,
}

enum Status {
    Loading {
        id: u64,
        visible: bool,
        _request: Task<()>,
        _delay: Task<()>,
    },
    Ready,
    Failed(LoadKind, RequestError),
}

struct FeedState {
    keyboard: RefCell<super::GridSelection<CardTarget>>,
    cards: Vec<Card>,
    next: Option<u32>,
    loaded_cursors: VecDeque<u32>,
    retained: Option<Range<usize>>,
    refresh_buffer: Vec<Card>,
    cover_reveal: RefCell<CoverReveal>,
    selected: Option<VideoId>,
    status: Status,
    request_started: Instant,
    last_used: Instant,
    last_prefetch_card_count: Option<usize>,
    refreshed_unchanged: Option<gpui_kit::Entity<Feedback>>,
}

impl FeedState {
    fn has_new_cards(&self, cards: &[Card]) -> bool {
        let visible: HashSet<_> = self.cards.iter().map(|card| &card.target).collect();
        cards.iter().any(|card| !visible.contains(&card.target))
    }

    fn ready_cursor(&self) -> Option<u32> {
        match self.status {
            Status::Ready => self.next,
            _ => None,
        }
    }

    fn can_prefetch(&self, visible_cards: usize) -> bool {
        self.last_prefetch_card_count
            .is_none_or(|count| visible_cards > count)
    }

    fn accept(
        &mut self,
        page: CardPage,
        operation: LoadKind,
        retained_columns: Option<usize>,
        allows: impl Fn(&Card) -> bool,
    ) -> bool {
        match operation {
            LoadKind::More(cursor) => {
                if self.loaded_cursors.len() == MAX_RECENT_CURSORS {
                    self.loaded_cursors.pop_front();
                }
                self.loaded_cursors.push_back(cursor);
            }
            _ => {
                self.loaded_cursors.clear();
                self.last_prefetch_card_count = None;
            }
        }
        self.next = page
            .next
            .filter(|cursor| !self.loaded_cursors.contains(cursor));
        self.status = Status::Ready;
        let mut seen = HashSet::new();
        if matches!(operation, LoadKind::More(_)) {
            seen.extend(self.cards.iter().map(|card| card.target.clone()));
            seen.extend(self.refresh_buffer.iter().map(|card| card.target.clone()));
        }
        let mut unique = |card: &Card| seen.insert(card.target.clone());
        match operation {
            LoadKind::More(_) => {
                self.cards.extend(page.cards.into_iter().filter(unique));
                false
            }
            LoadKind::Refresh(_) if let Some(columns) = retained_columns => {
                let candidates: Vec<_> = self
                    .refresh_buffer
                    .drain(..)
                    .chain(page.cards)
                    .filter(&mut unique)
                    .collect();
                let visible = candidates.iter().filter(|card| allows(card)).count();
                let mut remaining = visible / columns * columns;
                let mut fresh = Vec::new();
                for card in candidates {
                    if !allows(&card) {
                        fresh.push(card);
                    } else if remaining > 0 {
                        remaining -= 1;
                        fresh.push(card);
                    } else {
                        self.refresh_buffer.push(card);
                    }
                }
                let mut seen: HashSet<_> = fresh.iter().map(|card| card.target.clone()).collect();
                let changed = self.has_new_cards(&fresh);
                if !fresh.is_empty() {
                    let boundary = fresh.len();
                    fresh.extend(
                        self.cards
                            .drain(..)
                            .filter(|card| seen.insert(card.target.clone()))
                            .take(MAX_FEED_CARDS.saturating_sub(boundary)),
                    );
                    self.retained = (fresh.len() > boundary).then_some(boundary..fresh.len());
                    self.cards = fresh;
                    *self.cover_reveal.get_mut() = CoverReveal::new(boundary);
                }
                changed
            }
            _ => {
                let cards: Vec<_> = page.cards.into_iter().filter(unique).collect();
                let changed =
                    matches!(operation, LoadKind::Refresh(_)) && self.has_new_cards(&cards);
                self.cards = cards;
                self.retained = None;
                self.refresh_buffer.clear();
                *self.cover_reveal.get_mut() = CoverReveal::new(self.cards.len());
                self.selected = None;
                changed
            }
        }
    }

    fn trim_appended_cards(&mut self, scroll: &ScrollHandle) {
        let excess = self.cards.len().saturating_sub(MAX_FEED_CARDS);
        if excess == 0 {
            return;
        }
        let keyboard = self.keyboard.borrow();
        let (removed, visible_removed, height) = if keyboard.has_items() {
            let remaining: HashSet<_> = self.cards[excess..]
                .iter()
                .map(|card| &card.target)
                .collect();
            let Some(prefix) = keyboard.prefix_above(|key| remaining.contains(key)) else {
                return;
            };
            let Some(index) = self
                .cards
                .iter()
                .position(|card| &card.target == prefix.first_remaining)
            else {
                return;
            };
            (index, prefix.removed, prefix.height)
        } else {
            (excess, 0, gpui_kit::px(0.))
        };
        drop(keyboard);
        let offset = scroll.offset();
        scroll.set_offset(point(offset.x, offset.y + height));
        self.cards.drain(..removed);
        self.cover_reveal.get_mut().trim(removed);
        self.retained = self.retained.take().and_then(|range| {
            let start = range.start.saturating_sub(removed);
            let end = range.end.saturating_sub(removed);
            (start < end).then_some(start..end)
        });
        if let Some(count) = &mut self.last_prefetch_card_count {
            *count = count.saturating_sub(visible_removed);
        }
    }
}

struct Weekly {
    issues: Rc<[WeeklyIssue]>,
    selected: usize,
}

impl Weekly {
    fn new(mut issues: Vec<WeeklyIssue>) -> Self {
        issues.sort_by_key(|issue| std::cmp::Reverse(issue.number));
        issues.dedup_by_key(|issue| issue.number);
        Self {
            issues: issues.into(),
            selected: 0,
        }
    }

    fn selected(&self) -> Option<&WeeklyIssue> {
        self.issues.get(self.selected)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct AccountRevision {
    main: u64,
    recommendations: u64,
}

impl AccountRevision {
    fn read(cx: &gpui_kit::App) -> Self {
        Self {
            main: AccountChanges::revision(cx, Purpose::Main),
            recommendations: AccountChanges::revision(cx, Purpose::Recommendations),
        }
    }
}

#[derive(Clone)]
struct CardFocus {
    play: FocusHandle,
    later: FocusHandle,
}

pub(crate) struct HomeFeed {
    focus: RefCell<HashMap<CardTarget, CardFocus>>,
    lists: HashMap<Feed, FeedState>,
    columns: BrowseColumns,
    next_request: u64,
    region: RankCategory,
    popular: Popular,
    weekly: Read<Weekly>,
    source: Source,
    initial: Option<(Feed, FeedRequest)>,
}

impl HomeFeed {
    pub(crate) fn new(source: Source) -> Self {
        Self {
            focus: RefCell::default(),
            lists: HashMap::new(),
            columns: BrowseColumns::default(),
            next_request: 0,
            region: RankCategory::All,
            popular: Popular::default(),
            weekly: Read::Idle,
            source,
            initial: None,
        }
    }

    pub(crate) fn prepare(tab: HomeTab, source: Source, cx: &gpui_kit::App) -> Self {
        let mut state = Self::new(source);
        state.initial = state
            .current(tab)
            .map(|feed| (feed, feed.start(LoadKind::Initial, cx)));
        state
    }

    pub(super) fn grid(&mut self, width: f32, settings: &Settings) -> CardGrid {
        self.columns.layout(width, settings)
    }

    pub(crate) fn popular_tab(&self) -> Popular {
        self.popular
    }

    fn current(&self, tab: HomeTab) -> Option<Feed> {
        match tab {
            HomeTab::Recommend => Some(Feed::Recommended(self.source)),
            HomeTab::Popular => match self.popular {
                Popular::Videos => Some(Feed::Popular),
                Popular::Ranking => Some(Feed::Ranking(self.region)),
                Popular::Weekly => match &self.weekly {
                    Read::Ready(weekly) => {
                        weekly.selected().map(|issue| Feed::Weekly(issue.number))
                    }
                    _ => None,
                },
                Popular::Classics => Some(Feed::Classics),
            },
            _ => None,
        }
    }

    fn prune_focus(&mut self) {
        let targets: HashSet<_> = self
            .lists
            .values()
            .flat_map(|list| list.cards.iter().map(|card| &card.target))
            .collect();
        self.focus
            .get_mut()
            .retain(|target, _| targets.contains(target));
    }
}

pub(crate) struct HomeFeeds {
    account_revision: AccountRevision,
    recommendation_account: Option<Account>,
    platform_owner: Option<NonZeroU64>,
    platform_blocks: HashSet<NonZeroU64>,
    pub(crate) local_blocks: BTreeMap<NonZeroU64, String>,
    platform_notice: Option<String>,
    platform_request: Option<Task<()>>,
    actions: CardActions,
    preview: Option<preview::Preview>,
}

impl HomeFeeds {
    pub(crate) fn new(cx: &gpui_kit::App) -> Self {
        Self {
            account_revision: AccountRevision::read(cx),
            recommendation_account: recommendation_account(cx),
            platform_owner: None,
            platform_blocks: HashSet::new(),
            local_blocks: BTreeMap::new(),
            platform_notice: None,
            platform_request: None,
            actions: CardActions::default(),
            preview: None,
        }
    }

    pub(crate) fn recommendation_source(&self, prefs: &FeedPrefs) -> Source {
        prefs.source.unwrap_or_else(|| {
            Source::for_account(
                self.recommendation_account
                    .as_ref()
                    .map(|account| account.method),
            )
        })
    }

    fn allows(&self, prefs: &FeedPrefs, feed: Feed, card: &Card) -> bool {
        let blocked = card.owner_id.is_some_and(|uid| {
            self.platform_blocks.contains(&uid) || self.local_blocks.contains_key(&uid)
        });
        !blocked
            && !self
                .actions
                .hidden(feed, &card.target, self.feedback_uid(feed))
            && prefs.filters.allows(card, feed.scope())
    }

    fn feedback_uid(&self, feed: Feed) -> Option<NonZeroU64> {
        match feed {
            Feed::Recommended(Source::App) => self
                .recommendation_account
                .as_ref()
                .map(|account| account.mid),
            Feed::Recommended(_) => self.platform_owner,
            _ => None,
        }
    }
}

fn recommendation_account(cx: &gpui_kit::App) -> Option<Account> {
    Reader::selected(&crate::application(cx), Purpose::Recommendations)
        .ok()?
        .session
        .map(|session| session.account().clone())
}

enum Start {
    Video { id: VideoId, play_now: bool },
    List(ListAction),
}

impl PageState {
    fn feed(&self) -> &RefCell<HomeFeed> {
        match &self.content {
            PageContent::HomeFeed(state) => state,
            _ => unreachable!(),
        }
    }

    fn reset_feed(&self, source: Source) {
        let mut feed = self.feed().borrow_mut();
        feed.source = source;
        feed.initial = None;
        feed.lists.clear();
        feed.focus.get_mut().clear();
        self.resume_focus.take();
        self.reset_scroll();
    }
}

impl MainView {
    fn feed_page(&self) -> &Rc<PageState> {
        self.current_page().expect("home feed is active")
    }

    fn home_feed(&self) -> &RefCell<HomeFeed> {
        self.feed_page().feed()
    }

    pub fn home_accounts_changed(&mut self, cx: &mut Context<Self>) {
        let revision = AccountRevision::read(cx);
        let previous = std::mem::replace(&mut self.home_feeds.account_revision, revision);
        let tab = match self.history.current() {
            Route::List(Page::Home(tab), _) if tab.has_feed() => Some(*tab),
            _ => None,
        };
        if previous.main != revision.main {
            self.home_feeds.actions.summary = None;
            self.home_feeds.platform_request = None;
            if tab.is_some() {
                self.refresh_platform_blocks(cx);
            }
        }
        if previous.recommendations != revision.recommendations {
            self.home_feeds.recommendation_account = recommendation_account(cx);
            self.sync_recommendations(true, cx);
            if let Some(page) = self.history.home_page(HomeTab::Popular) {
                let mut feed = page.feed().borrow_mut();
                feed.lists.retain(|key, _| !matches!(key, Feed::Ranking(_)));
                let ranking_active =
                    tab == Some(HomeTab::Popular) && feed.popular == Popular::Ranking;
                drop(feed);
                if ranking_active {
                    page.reset_scroll();
                    Self::ensure_home_feed(page, HomeTab::Popular, cx);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn enter_popular(&mut self, tab: Popular, cx: &mut Context<Self>) {
        let page = self.feed_page();
        let mut feed = page.feed().borrow_mut();
        if feed.popular != tab {
            feed.popular = tab;
            page.reset_scroll();
        }
        drop(feed);
        self.refresh_home_blocks(cx);
        Self::ensure_home_feed(self.feed_page(), HomeTab::Popular, cx);
    }

    pub(crate) fn enter_recommendations(&mut self, cx: &mut Context<Self>) {
        self.refresh_home_blocks(cx);
        self.sync_recommendations(false, cx);
    }

    fn refresh_home_blocks(&mut self, cx: &mut Context<Self>) {
        self.refresh_local_blocks(cx);
        self.refresh_platform_blocks(cx);
    }

    pub fn refresh_local_blocks(&mut self, cx: &mut Context<Self>) {
        match local_blocks(cx) {
            Ok(blocked) => self.home_feeds.local_blocks = blocked,
            Err(error) => self.home_feeds.actions.notice = Some(error.to_string()),
        }
        cx.notify();
    }

    fn ensure_home_feed(page: &Rc<PageState>, tab: HomeTab, cx: &mut Context<Self>) {
        let mut state = page.feed().borrow_mut();
        let load_weekly = tab == HomeTab::Popular
            && state.popular == Popular::Weekly
            && matches!(state.weekly, Read::Idle);
        let feed = state.current(tab).filter(|feed| {
            if let Some(list) = state.lists.get_mut(feed) {
                list.last_used = Instant::now();
                false
            } else {
                true
            }
        });
        drop(state);
        if load_weekly {
            Self::load_weekly_issues(page, cx);
        }
        if let Some(feed) = feed {
            Self::load_home_feed(page, feed, LoadKind::Initial, cx);
        }
    }

    pub fn refresh_home_tab(&mut self, tab: HomeTab, cx: &mut Context<Self>) {
        let page = self.feed_page().clone();
        let state = page.feed().borrow();
        if let Some(feed) = state.current(tab) {
            let loaded = state.lists.get(&feed);
            if tab == HomeTab::Recommend
                && loaded.is_some_and(|list| {
                    list.request_started.elapsed() < RECOMMENDATION_REFRESH_INTERVAL
                })
            {
                return;
            }
            let kind = match loaded {
                Some(state) if !state.cards.is_empty() => {
                    LoadKind::Refresh(state.next.unwrap_or(1))
                }
                _ => LoadKind::Initial,
            };
            drop(state);
            self.refresh_platform_blocks(cx);
            page.reset_scroll();
            Self::load_home_feed(&page, feed, kind, cx);
        } else if tab == HomeTab::Popular && state.popular == Popular::Weekly {
            drop(state);
            self.refresh_platform_blocks(cx);
            Self::load_weekly_issues(&page, cx);
        }
    }

    pub(crate) fn home_refresh_unchanged(
        page: &PageState,
        tab: HomeTab,
        cx: &gpui_kit::App,
    ) -> bool {
        let PageContent::HomeFeed(feed) = &page.content else {
            return false;
        };
        let home = feed.borrow();
        home.current(tab)
            .and_then(|feed| home.lists.get(&feed))
            .and_then(|list| list.refreshed_unchanged.as_ref())
            .is_some_and(|feedback| feedback.read(cx).active())
    }

    pub fn choose_recommendation_source(
        &mut self,
        source: Option<Source>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.feed.source != source {
            self.edit_settings(window, cx, |settings| settings.feed.source = source);
        }
    }

    pub(crate) fn sync_recommendations(&self, account_changed: bool, cx: &mut Context<Self>) {
        let Some(page) = self.history.home_page(HomeTab::Recommend) else {
            return;
        };
        let source = self.home_feeds.recommendation_source(&self.settings.feed);
        if account_changed || page.feed().borrow().source != source {
            page.reset_feed(source);
        }
        if matches!(
            self.history.current(),
            Route::List(Page::Home(HomeTab::Recommend), _)
        ) {
            Self::ensure_home_feed(page, HomeTab::Recommend, cx);
        }
    }

    fn select_ranking(&mut self, region: RankCategory, cx: &mut Context<Self>) {
        let page = self.feed_page();
        if page.feed().borrow().region != region {
            page.feed().borrow_mut().region = region;
            page.reset_scroll();
            Self::ensure_home_feed(page, HomeTab::Popular, cx);
            cx.notify();
        }
    }

    fn select_weekly(&mut self, issue: u32, cx: &mut Context<Self>) {
        let Some(page) = self
            .current_page()
            .filter(|page| matches!(&page.content, PageContent::HomeFeed(_)))
        else {
            return;
        };
        let mut state = page.feed().borrow_mut();
        let Read::Ready(weekly) = &mut state.weekly else {
            return;
        };
        if let Some(index) = weekly.issues.iter().position(|entry| entry.number == issue)
            && weekly.selected != index
        {
            weekly.selected = index;
            drop(state);
            page.reset_scroll();
            Self::ensure_home_feed(page, HomeTab::Popular, cx);
            cx.notify();
        }
    }

    fn load_weekly_issues(page: &Rc<PageState>, cx: &mut Context<Self>) {
        if matches!(page.feed().borrow().weekly, Read::Loading { .. }) {
            return;
        }
        let target = Rc::downgrade(page);
        let api = crate::application(cx);
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.feeds().weekly_issues() })
                .await;
            let Some(target) = target.upgrade() else {
                return;
            };
            let _ = view.update(cx, |view, cx| {
                target.feed().borrow_mut().weekly = result.map(Weekly::new).into();
                if view
                    .current_page()
                    .is_some_and(|page| Rc::ptr_eq(page, &target))
                {
                    Self::ensure_home_feed(&target, HomeTab::Popular, cx);
                }
                cx.notify();
            });
        });
        page.feed().borrow_mut().weekly = Read::Loading { _task: task };
        cx.notify();
    }

    fn append_home_feed(
        &self,
        page: &Rc<PageState>,
        feed: Feed,
        cursor: u32,
        trigger: AppendTrigger,
        cx: &mut Context<Self>,
    ) {
        let Route::List(Page::Home(tab), _) = self.history.current() else {
            return;
        };
        let mut home = page.feed().borrow_mut();
        if home.current(*tab) != Some(feed) {
            return;
        }
        let Some(state) = home.lists.get_mut(&feed) else {
            return;
        };
        if state.ready_cursor() != Some(cursor) {
            return;
        }
        if let (Feed::Recommended(_), AppendTrigger::Prefetch { visible_cards }) = (feed, trigger) {
            if !state.can_prefetch(visible_cards) {
                return;
            }
            state.last_prefetch_card_count = Some(visible_cards);
        }
        drop(home);
        Self::load_home_feed(page, feed, LoadKind::More(cursor), cx);
    }

    fn load_home_feed(
        page: &Rc<PageState>,
        feed: Feed,
        operation: LoadKind,
        cx: &mut Context<Self>,
    ) {
        let mut state = page.feed().borrow_mut();
        if !matches!(operation, LoadKind::Refresh(_))
            && state
                .lists
                .get(&feed)
                .is_some_and(|state| matches!(state.status, Status::Loading { .. }))
        {
            return;
        }
        let target = Rc::downgrade(page);
        let FeedRequest {
            started: request_started,
            task: request,
        } = match state.initial.take() {
            Some((initial, request))
                if initial == feed && matches!(operation, LoadKind::Initial) =>
            {
                request
            }
            _ => feed.start(operation, cx),
        };
        state.next_request += 1;
        let id = state.next_request;
        let task = cx.spawn(async move |view, cx| {
            let result = request.await;
            let Some(target) = target.upgrade() else {
                return;
            };
            let _ = view.update(cx, |view, cx| {
                let mut home = target.feed().borrow_mut();
                let current = matches!(view.history.current(), Route::List(Page::Home(tab), page)
                    if Rc::ptr_eq(page, &target) && home.current(*tab) == Some(feed));
                let columns = home.columns.count();
                let Some(state) = home.lists.get_mut(&feed) else {
                    return;
                };
                if !matches!(state.status, Status::Loading { id: active, .. } if active == id) {
                    return;
                }
                let retained_columns = (matches!(feed, Feed::Recommended(_))
                    && view.settings.feed.keep_on_refresh
                    && !state.cards.is_empty())
                .then_some(columns);
                match result {
                    Ok(page) => {
                        let changed = state.accept(page, operation, retained_columns, |card| {
                            view.home_feeds.allows(&view.settings.feed, feed, card)
                        });
                        if matches!(operation, LoadKind::Refresh(_)) && !changed {
                            state.refreshed_unchanged = Some(Feedback::pulse(cx));
                        }
                        if current && matches!(operation, LoadKind::More(_)) {
                            state.trim_appended_cards(&target.scroll);
                        }
                        home.prune_focus();
                    }
                    Err(error) => state.status = Status::Failed(operation, error),
                }
                cx.notify();
            });
        });
        let target = Rc::downgrade(page);
        let delay = cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let Some(target) = target.upgrade() else {
                return;
            };
            let _ = view.update(cx, |_, cx| {
                let mut state = target.feed().borrow_mut();
                if let Some(FeedState {
                    status:
                        Status::Loading {
                            id: active,
                            visible,
                            ..
                        },
                    ..
                }) = state.lists.get_mut(&feed)
                    && *active == id
                {
                    *visible = true;
                    cx.notify();
                }
            });
        });
        let status = Status::Loading {
            id,
            visible: false,
            _request: task,
            _delay: delay,
        };
        if let Some(state) = state.lists.get_mut(&feed) {
            state.status = status;
            state.request_started = request_started;
            state.last_used = request_started;
            state.refreshed_unchanged = None;
        } else {
            if state.lists.len() >= MAX_CACHED_FEEDS
                && let Some((&oldest, _)) =
                    state.lists.iter().min_by_key(|(_, list)| list.last_used)
            {
                state.lists.remove(&oldest);
                state.prune_focus();
            }
            state.lists.insert(
                feed,
                FeedState {
                    keyboard: RefCell::default(),
                    cards: Vec::new(),
                    next: None,
                    loaded_cursors: VecDeque::new(),
                    retained: None,
                    refresh_buffer: Vec::new(),
                    cover_reveal: RefCell::default(),
                    selected: None,
                    status,
                    request_started,
                    last_used: request_started,
                    last_prefetch_card_count: None,
                    refreshed_unchanged: None,
                },
            );
        }
        cx.notify();
    }

    fn refresh_platform_blocks(&mut self, cx: &mut Context<Self>) {
        let reader = match Reader::selected(&crate::application(cx), Purpose::Main) {
            Ok(reader) => reader,
            Err(error) => {
                self.home_feeds.platform_notice = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        if self.home_feeds.platform_owner != reader.uid() {
            self.home_feeds.platform_owner = reader.uid();
            self.home_feeds.platform_blocks.clear();
            self.home_feeds.platform_request = None;
        }
        if reader.uid().is_none() {
            self.home_feeds.platform_notice = None;
            self.home_feeds.platform_request = None;
            return;
        }
        if self.home_feeds.platform_request.is_some() {
            return;
        }
        let api = crate::application(cx);
        self.home_feeds.platform_request = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { reader.blocked_creators(&api) })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.home_feeds.platform_request = None;
                match result {
                    Ok(blocked) => {
                        view.home_feeds.platform_blocks = blocked;
                        view.home_feeds.platform_notice = None;
                    }
                    Err(error) => {
                        view.home_feeds.platform_notice =
                            Some(format!("无法更新平台黑名单。{error}"))
                    }
                }
                cx.notify();
            });
        }));
    }

    fn open_card(
        &mut self,
        feed: Feed,
        target: &CardTarget,
        play_now: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            CardTarget::Video(id) => self.open_feed_video(
                feed,
                Start::Video {
                    id: id.clone(),
                    play_now,
                },
                window,
                cx,
            ),
            CardTarget::Season(url) => self.open_pgc_url(url, window, cx),
            CardTarget::Dynamic(url) => {
                if let Some(source) = app_core::comments::Source::from_url(url) {
                    self.open_comments(source, url.clone(), window, cx);
                }
            }
        }
    }

    fn open_feed_video(
        &mut self,
        feed: Feed,
        start: Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut feed_state = self.home_feed().borrow_mut();
        let Some(state) = feed_state.lists.get_mut(&feed) else {
            return;
        };
        let cards: Vec<_> = state
            .cards
            .iter()
            .filter_map(|card| {
                let CardTarget::Video(id) = &card.target else {
                    return None;
                };
                self.home_feeds
                    .allows(&self.settings.feed, feed, card)
                    .then_some((card, id))
            })
            .collect();
        let entries: Vec<_> = cards
            .iter()
            .map(|(card, id)| Episode {
                cid: None,
                link: VideoLink {
                    id: (*id).clone(),
                    part: None,
                    start: None,
                },
                title: card.title.clone(),
                duration: card
                    .duration
                    .filter(|&seconds| seconds > 0)
                    .map(std::time::Duration::from_secs),
            })
            .collect();
        let (index, order, from_beginning, play_now) = match start {
            Start::Video { id, play_now } => {
                let Some(index) = cards.iter().position(|(_, card_id)| **card_id == id) else {
                    return;
                };
                (index, Order::Forward, false, play_now)
            }
            Start::List(action) => {
                let history = cx.global::<LocalHistory>().store().ok();
                let reverse_from_first = history
                    .and_then(|store| store.player_options().ok())
                    .unwrap_or_default()
                    .reverse_from_first;
                let selected = state
                    .selected
                    .as_ref()
                    .and_then(|id| cards.iter().position(|(_, card_id)| *card_id == id));
                let Some(PlaylistStart {
                    index,
                    order,
                    from_beginning,
                }) = action.start(
                    &entries,
                    selected,
                    reverse_from_first,
                    LocalHistory::recent_playback(cx),
                )
                else {
                    return;
                };
                (index, order, from_beginning, true)
            }
        };
        if let Some(playlist) = Playlist::new(entries, index, order) {
            let (card, id) = cards[index];
            let preview = card.preview().map(|video| crate::detail::DetailPreview {
                card: video,
                cid: card.cid,
            });
            state.selected = Some(id.clone());
            drop(feed_state);
            self.open_detail(
                playlist.current().playback_link(from_beginning),
                preview,
                Some(playlist),
                None,
                play_now,
                window,
                cx,
            );
        }
    }
}

pub(crate) fn local_blocks(
    cx: &gpui_kit::App,
) -> Result<BTreeMap<NonZeroU64, String>, RequestError> {
    let blocked = cx
        .global::<LocalHistory>()
        .store()
        .and_then(|store| store.blocked_authors().map_err(|error| error.to_string()))
        .map_err(RequestError::Retryable)?;
    Ok(blocked
        .into_iter()
        .map(|entry| (entry.uid, entry.label()))
        .collect())
}

pub(crate) fn related_videos(
    api: &Application,
    bvid: &Bvid,
    filters: &Filters,
    local: &BTreeMap<NonZeroU64, String>,
) -> Result<Vec<VideoCard>, RequestError> {
    let blocked = platform_blocks(api)?;
    Ok(api
        .feeds()
        .related_cards(bvid)?
        .into_iter()
        .filter_map(|card| {
            let blocked = card
                .owner_id
                .is_some_and(|uid| blocked.contains(&uid) || local.contains_key(&uid));
            (!blocked && filters.allows(&card, Scope::Related))
                .then(|| card.preview())
                .flatten()
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready_feed() -> FeedState {
        FeedState {
            keyboard: RefCell::default(),
            cards: Vec::new(),
            next: None,
            loaded_cursors: VecDeque::new(),
            retained: None,
            refresh_buffer: Vec::new(),
            cover_reveal: RefCell::default(),
            selected: None,
            status: Status::Ready,
            request_started: Instant::now(),
            last_used: Instant::now(),
            last_prefetch_card_count: None,
            refreshed_unchanged: None,
        }
    }

    fn card(id: usize) -> Card {
        Card {
            target: CardTarget::Video(VideoId::Av(NonZeroU64::new(id as u64).unwrap())),
            title: String::new(),
            cover: None,
            owner: String::new(),
            owner_id: None,
            aid: None,
            cid: None,
            duration: None,
            views: None,
            danmaku: None,
            likes: None,
            published: None,
            category: None,
            reason: None,
            badge: None,
            followed: false,
            app_feedback: None,
        }
    }

    #[test]
    fn refresh_retains_the_front_of_the_old_batch_below_new_cards() {
        let mut state = ready_feed();
        state.cards.extend((2..=MAX_FEED_CARDS + 4).map(card));
        state.accept(
            CardPage {
                cards: vec![card(1), card(2)],
                next: Some(5),
            },
            LoadKind::Refresh(4),
            Some(2),
            |_| true,
        );
        assert_eq!(state.cards.len(), MAX_FEED_CARDS);
        assert_eq!(state.retained, Some(2..MAX_FEED_CARDS));
        assert_eq!(state.cards[2].target, card(3).target);
        assert_eq!(
            state.cards.last().unwrap().target,
            card(MAX_FEED_CARDS).target
        );
        assert_eq!(state.ready_cursor(), Some(5));
    }

    #[test]
    fn repeated_cursor_stops_pagination_until_refresh() {
        let mut state = ready_feed();
        let page = |next| CardPage {
            cards: Vec::new(),
            next: Some(next),
        };

        state.accept(page(1), LoadKind::Initial, None, |_| true);
        state.accept(page(2), LoadKind::More(1), None, |_| true);
        assert_eq!(state.ready_cursor(), Some(2));
        state.accept(page(1), LoadKind::More(2), None, |_| true);
        assert_eq!(state.ready_cursor(), None);
        state.accept(page(1), LoadKind::Refresh(2), None, |_| true);
        assert_eq!(state.ready_cursor(), Some(1));
    }

    #[test]
    fn refreshed_rows_use_visible_cards_and_reuse_overflow_before_the_next_batch() {
        let mut state = ready_feed();
        state.cards.push(card(20));
        let allows = |item: &Card| item.target != card(2).target;
        state.accept(
            CardPage {
                cards: (1..=10).map(card).collect(),
                next: Some(2),
            },
            LoadKind::Refresh(1),
            Some(4),
            allows,
        );
        assert_eq!(state.retained, Some(9..10));
        assert_eq!(state.cards[..9].iter().filter(|item| allows(item)).count(), 8);
        assert_eq!(state.refresh_buffer[0].target, card(10).target);

        state.accept(
            CardPage {
                cards: (10..=17).map(card).collect(),
                next: Some(3),
            },
            LoadKind::Refresh(2),
            Some(3),
            allows,
        );
        assert_eq!(state.retained, Some(6..16));
        assert_eq!(state.cards[0].target, card(10).target);
        assert_eq!(state.cards[1].target, card(11).target);
        assert_eq!(state.refresh_buffer[0].target, card(16).target);
        assert_eq!(state.refresh_buffer.len(), 2);
    }

    #[test]
    fn prefetch_requires_visible_growth_after_first_request() {
        let mut state = ready_feed();
        let page = |next| CardPage {
            cards: Vec::new(),
            next: Some(next),
        };

        state.accept(page(1), LoadKind::Initial, None, |_| true);
        assert!(state.can_prefetch(0));
        state.last_prefetch_card_count = Some(0);
        state.accept(page(2), LoadKind::More(1), None, |_| true);
        assert!(!state.can_prefetch(0));
        assert!(state.can_prefetch(1));
        state.last_prefetch_card_count = Some(1);
        assert!(!state.can_prefetch(1));
        assert!(!state.can_prefetch(0));
        state.accept(page(1), LoadKind::Refresh(2), None, |_| true);
        assert!(state.can_prefetch(1));
    }
}
