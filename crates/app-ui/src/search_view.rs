use app_core::list::{ListAction, PlaylistStart};
use media_core::playlist::{Order, Playlist};
mod filters;
mod hints;
mod render;

use std::{
    cell::RefCell,
    num::{NonZeroU32, NonZeroU64},
    rc::Rc,
    time::Duration,
};

use gpui_kit::{
    App, AppContext, Context, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    Pixels, ScrollHandle, Subscription, Task, Window,
    base::input::{InputEvent, InputState},
    px,
};

use app_core::history::History as HistoryRepository;
use app_core::{
    Episode, RequestError, VideoCard,
    accounts::Purpose,
    history::SearchHint,
    links::{CommentAnchor, LinkTarget, VideoLink},
    search::{Category, Filters, SearchDefaultAction, SearchItem, SearchPage},
};

use crate::{
    Incognito, LocalHistory,
    account_view::AccountChanges,
    content::{CardGrid, GridSelection, adjacent_category},
    preferences::Settings,
    shortcuts::GridCommand,
    ui::Palette,
};
use filters::{FilterVisit, SearchFilters};
use hints::BrowseHints;

const PLACEHOLDER: &str = "搜索视频、番剧、UP主...";
const HISTORY_LIMIT: u32 = 30;
const SEARCH_WAIT_DELAY: Duration = Duration::from_millis(150);

pub(crate) enum OpenContent {
    Video {
        link: VideoLink,
        card: Option<VideoCard>,
        playlist: Option<Playlist<Episode>>,
        anchor: Option<CommentAnchor>,
        play_now: bool,
    },
    Link {
        target: LinkTarget,
        play_now: bool,
    },
    NewWindow(LinkTarget),
    CancelPendingLink,
}

pub(crate) struct SetFiltersOpen(pub(crate) bool);

#[derive(Clone)]
pub(crate) struct SearchVisit {
    input: String,
    category: Category,
    filters: FilterVisit,
    results: Option<(String, NonZeroU32, SearchAccount)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchAccount {
    Recommendations(u64),
    Incognito,
}

impl SearchAccount {
    fn current(cx: &App) -> Self {
        if cx.global::<Incognito>().is_enabled() {
            Self::Incognito
        } else {
            Self::Recommendations(AccountChanges::revision(cx, Purpose::Recommendations))
        }
    }
}

#[derive(PartialEq, Eq)]
struct SearchKey {
    keyword: String,
    category: Category,
    page: NonZeroU32,
    account: SearchAccount,
    filters: Result<Filters, &'static str>,
}

struct Results {
    key: SearchKey,
    state: ResultsState,
}

enum ResultsState {
    Loading {
        snapshot: Option<ReadyResults>,
        delay: Option<Task<()>>,
        _request: Task<()>,
    },
    Ready(ReadyResults),
    InvalidFilters(&'static str),
    Failed(RequestError),
}

struct ReadyResults {
    page: SearchPage,
    selected_video: Option<usize>,
    keyboard: Rc<RefCell<GridSelection<usize>>>,
    card_focus: RefCell<Vec<(usize, FocusHandle)>>,
}

impl Results {
    fn previous_page(&self) -> Option<NonZeroU32> {
        NonZeroU32::new(self.key.page.get() - 1)
    }

    fn is_loading(&self) -> bool {
        matches!(self.state, ResultsState::Loading { .. })
    }

    fn has_next(&self) -> bool {
        match &self.state {
            ResultsState::Ready(ready)
            | ResultsState::Loading {
                snapshot: Some(ready),
                ..
            } => ready.page.has_next,
            _ => false,
        }
    }
}

impl ReadyResults {
    fn visible_items<'a>(
        &'a self,
        history: Option<&'a History>,
    ) -> impl Iterator<Item = (usize, &'a SearchItem)> + Clone {
        self.page
            .items
            .iter()
            .enumerate()
            .filter(move |(_, item)| history.is_none_or(|history| history.shows(item)))
    }

    fn video_entries<'a>(
        &'a self,
        history: Option<&'a History>,
    ) -> impl Iterator<Item = (usize, Episode)> + 'a {
        self.visible_items(history).filter_map(|(row, item)| {
            let LinkTarget::Video(link) = &item.target else {
                return None;
            };
            Some((
                row,
                Episode {
                    cid: None,
                    link: link.clone(),
                    title: item.title.clone(),
                    duration: item.video.as_ref().and_then(|video| video.duration),
                },
            ))
        })
    }
}

fn video_preview(item: &SearchItem) -> Option<VideoCard> {
    let link = match &item.target {
        LinkTarget::Video(link) | LinkTarget::VideoComment(link, _) => link,
        _ => return None,
    };
    crate::video_card_preview(
        link,
        &item.title,
        item.video.as_ref()?.author.as_deref().unwrap_or_default(),
        item.uid,
        item.cover.as_deref(),
    )
}

#[derive(Default)]
struct Suggestions {
    words: Vec<String>,
    request: Option<Task<()>>,
}

struct History {
    terms: Vec<String>,
    recording: bool,
    suggestions_visible: bool,
    blocked: Vec<NonZeroU64>,
    local_blocks: Vec<NonZeroU64>,
}

impl History {
    fn read(store: &dyn HistoryRepository) -> app_core::history::HistoryResult<Self> {
        Ok(Self {
            terms: store.search_history(HISTORY_LIMIT)?,
            recording: store.search_recording_enabled()?,
            suggestions_visible: store.search_hint_visible(SearchHint::Suggestions)?,
            blocked: store.search_blocked_users()?,
            local_blocks: store
                .blocked_authors()?
                .into_iter()
                .map(|author| author.uid)
                .collect(),
        })
    }

    fn shows(&self, item: &SearchItem) -> bool {
        item.uid
            .is_none_or(|uid| !self.blocked.contains(&uid) && !self.local_blocks.contains(&uid))
    }
}

#[derive(Clone, Copy, PartialEq)]
struct SearchLayout {
    inset: Pixels,
    width: Pixels,
    grid: CardGrid,
    filters_open: bool,
}

impl SearchLayout {
    const MAX_WIDTH: f32 = 1120.;
    const NARROW_WIDTH: f32 = 490.;

    fn new(viewport: f32, grid_width: Option<f32>, settings: &Settings) -> Self {
        let scale = settings.scale();
        let inset = if viewport < Self::NARROW_WIDTH * scale {
            12.
        } else {
            21. * scale
        };
        let width = grid_width
            .unwrap_or_else(|| (viewport - 2. * inset).clamp(1., Self::MAX_WIDTH * scale));
        Self {
            inset: px(if grid_width.is_some() { 0. } else { inset }),
            width: px(width),
            grid: CardGrid::list(width, settings),
            filters_open: settings.search_filters_open,
        }
    }
}

pub struct SearchView {
    input: Entity<InputState>,
    block_input: Entity<InputState>,
    category: Category,
    filters: SearchFilters,
    results: Option<Results>,
    suggestions: Suggestions,
    back_on_escape: bool,
    options_open: bool,
    history: Result<History, String>,
    account_revision: u64,
    notice: Option<String>,
    scroll: ScrollHandle,
    results_focus: FocusHandle,
    palette: Palette,
    layout: SearchLayout,
    _input_events: Subscription,
    _browse_hints: Subscription,
}

impl EventEmitter<OpenContent> for SearchView {}
impl EventEmitter<SetFiltersOpen> for SearchView {}

impl SearchView {
    pub(crate) fn visit(&self, cx: &App) -> SearchVisit {
        SearchVisit {
            input: self.input.read(cx).value().to_string(),
            category: self.category,
            filters: self.filters.visit(cx),
            results: self.results.as_ref().map(|results| {
                (
                    results.key.keyword.clone(),
                    results.key.page,
                    results.key.account,
                )
            }),
        }
    }

    pub(crate) fn restore_visit(
        &mut self,
        visit: SearchVisit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.category = visit.category;
        self.filters.restore(visit.filters, window, cx);
        self.input
            .update(cx, |input, cx| input.set_value(visit.input, window, cx));
        if let Some((keyword, page, account)) = visit.results {
            let page = if account == SearchAccount::current(cx) {
                page
            } else {
                NonZeroU32::MIN
            };
            self.load_page(keyword, page, cx);
        }
    }

    pub(crate) fn new(window: &mut Window, settings: &Settings, cx: &mut Context<Self>) -> Self {
        let (input, browse_hints) = BrowseHints::input(PLACEHOLDER, window, cx);
        let block_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入 UID"));
        let input_events =
            cx.subscribe_in(&input, window, |view, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => view.submit(window, cx),
                InputEvent::Change => view.input_changed(cx),
                _ => {}
            });
        Self {
            input,
            block_input,
            category: Category::default(),
            filters: SearchFilters::new(window, cx),
            results: None,
            suggestions: Suggestions::default(),
            back_on_escape: false,
            options_open: false,
            history: cx
                .global::<LocalHistory>()
                .store()
                .and_then(|store| History::read(store).map_err(|error| error.to_string())),
            account_revision: AccountChanges::revision(cx, Purpose::Recommendations),
            notice: None,
            scroll: ScrollHandle::new(),
            results_focus: cx.focus_handle(),
            palette: Palette::LIGHT,
            layout: SearchLayout::new(f32::from(window.viewport_size().width), None, settings),
            _input_events: input_events,
            _browse_hints: browse_hints,
        }
    }

    pub(crate) fn enable_back_on_escape(&mut self) {
        self.back_on_escape = true;
    }

    pub(crate) fn back_on_escape(&self) -> bool {
        self.back_on_escape
    }

    pub(crate) fn dismiss_composition(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let input = [&self.input, &self.block_input].into_iter().find(|input| {
            let input = input.read(cx);
            input.focus_handle(cx).is_focused(window) && input.is_composing()
        });
        if self.back_on_escape
            && let Some(input) = input
        {
            input.update(cx, |input, cx| input.unmark_text(window, cx));
            return true;
        }
        false
    }

    pub(crate) fn set_layout(
        &mut self,
        width: f32,
        grid_width: Option<f32>,
        palette: Palette,
        settings: &Settings,
        cx: &mut Context<Self>,
    ) -> CardGrid {
        let layout = SearchLayout::new(width, grid_width, settings);
        if (self.palette, self.layout) != (palette, layout) {
            self.palette = palette;
            self.layout = layout;
            cx.notify();
        }
        layout.grid
    }

    pub(crate) fn results_scroll(&self) -> Option<&ScrollHandle> {
        self.results.as_ref().map(|_| &self.scroll)
    }

    pub(crate) fn set_notice(&mut self, notice: Option<String>, cx: &mut Context<Self>) {
        if self.notice != notice {
            self.notice = notice;
            cx.notify();
        }
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history = cx
            .global::<LocalHistory>()
            .store()
            .and_then(|store| History::read(store).map_err(|error| error.to_string()));
        BrowseHints::entity(cx)
            .clone()
            .update(cx, BrowseHints::refresh);
        self.refresh_account(cx);
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub(crate) fn refresh_account(&mut self, cx: &mut Context<Self>) {
        let revision = AccountChanges::revision(cx, Purpose::Recommendations);
        if self.account_revision == revision {
            return;
        }
        self.account_revision = revision;
        self.suggestions = Suggestions::default();
        let input = self.input.read(cx).value();
        self.load_suggestions(input.trim(), cx);
        if let Some(results) = &self.results {
            self.load_page(results.key.keyword.clone(), NonZeroU32::MIN, cx);
        }
        cx.notify();
    }

    pub(crate) fn incognito_changed(&mut self, cx: &mut Context<Self>) {
        self.suggestions = Suggestions::default();
        if let Some(results) = &self.results {
            self.load_page(results.key.keyword.clone(), NonZeroU32::MIN, cx);
        }
        cx.notify();
    }

    fn clear_input_feedback(&mut self, cx: &mut Context<Self>) {
        self.suggestions = Suggestions::default();
        cx.emit(OpenContent::CancelPendingLink);
        self.notice = None;
    }

    pub fn search_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let keyword = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !keyword.is_empty() {
            self.search_term(keyword, window, cx);
        }
    }

    fn search_term(&mut self, term: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.set_value(term.clone(), window, cx));
        self.search_keyword(term, cx);
        self.results_focus.focus(window, cx);
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.input.read(cx).value();
        let term = input.trim();
        self.clear_input_feedback(cx);
        if let Some(target) = LinkTarget::parse(term) {
            self.open_target(target, None, None, false, cx);
        } else if looks_like_url(term) {
            self.notice = Some("无法识别这个链接，请粘贴支持的哔哩哔哩内容链接。".into());
        } else if !term.is_empty() {
            self.search_keyword(term.to_owned(), cx);
            self.results_focus.focus(window, cx);
        } else if let Some(action) = BrowseHints::entity(cx)
            .read(cx)
            .default_candidate()
            .map(|candidate| candidate.action.clone())
        {
            match action {
                SearchDefaultAction::Search(term) => self.search_term(term, window, cx),
                SearchDefaultAction::Open(target) => {
                    self.open_target(target, None, None, false, cx)
                }
            }
        }
        cx.notify();
    }

    fn input_changed(&mut self, cx: &mut Context<Self>) {
        self.clear_input_feedback(cx);
        let input = self.input.read(cx).value();
        let term = input.trim();
        if term.is_empty() {
            self.results = None;
            self.scroll.set_offset(Default::default());
        } else {
            self.load_suggestions(term, cx);
        }
        cx.notify();
    }

    fn search_keyword(&mut self, keyword: String, cx: &mut Context<Self>) {
        self.back_on_escape = false;
        self.clear_input_feedback(cx);
        if !cx.global::<Incognito>().is_enabled() {
            self.change_history(|store| store.record_search(&keyword), cx);
        }
        self.load_page(keyword, NonZeroU32::MIN, cx);
    }

    pub(crate) fn results_focused(&self, window: &Window) -> bool {
        self.results_focus.is_focused(window)
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(results) = &self.results {
            self.load_page(results.key.keyword.clone(), results.key.page, cx);
        } else {
            BrowseHints::entity(cx)
                .clone()
                .update(cx, BrowseHints::reload_default);
        }
    }

    pub(crate) fn grid_available(&self, command: GridCommand, cx: &App) -> bool {
        let Some(results) = &self.results else {
            return false;
        };
        match command {
            GridCommand::PreviousCategory | GridCommand::NextCategory | GridCommand::Top => true,
            _ => matches!(&results.state, ResultsState::Ready(ready)
            if results.key.account == SearchAccount::current(cx)
                && ready.visible_items(self.history.as_ref().ok()).next().is_some()),
        }
    }

    pub(crate) fn navigate_grid(
        &mut self,
        command: GridCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.grid_available(command, cx) {
            return false;
        }
        match command {
            GridCommand::Top => {
                self.scroll.set_offset(Default::default());
                if let Some(Results {
                    state: ResultsState::Ready(ready),
                    ..
                }) = &self.results
                {
                    ready.keyboard.borrow_mut().clear();
                }
            }
            GridCommand::PreviousCategory | GridCommand::NextCategory => {
                if let Some(category) = adjacent_category(
                    &Category::ALL,
                    self.category,
                    command == GridCommand::NextCategory,
                ) {
                    self.select_category(category, cx);
                }
            }
            _ => {
                let Some(Results {
                    state: ResultsState::Ready(ready),
                    ..
                }) = &self.results
                else {
                    return false;
                };
                let mut keyboard = ready.keyboard.borrow_mut();
                if let Some((index, _)) = ready
                    .card_focus
                    .borrow()
                    .iter()
                    .find(|(_, focus)| focus.is_focused(window))
                {
                    keyboard.select(index);
                }
                let Some(index) = keyboard.navigate(command) else {
                    return false;
                };
                drop(keyboard);
                let target = ready.page.items[index].target.clone();
                match command {
                    GridCommand::Open => self.open_result(index, &target, true, cx),
                    GridCommand::OpenInNewWindow => cx.emit(OpenContent::NewWindow(target)),
                    _ => self.results_focus.focus(window, cx),
                }
            }
        }
        cx.notify();
        true
    }

    fn select_category(&mut self, category: Category, cx: &mut Context<Self>) {
        if self.category != category {
            self.category = category;
            self.reload_results(cx);
        }
    }

    fn reload_results(&mut self, cx: &mut Context<Self>) {
        self.change_page(NonZeroU32::MIN, cx);
    }

    fn change_page(&mut self, page: NonZeroU32, cx: &mut Context<Self>) {
        self.clear_input_feedback(cx);
        if let Some(results) = &self.results {
            self.load_page(results.key.keyword.clone(), page, cx);
        }
    }

    fn load_page(&mut self, keyword: String, page: NonZeroU32, cx: &mut Context<Self>) {
        let category = self.category;
        let filters = self.filters.read(category, cx);
        let account = SearchAccount::current(cx);
        let key = SearchKey {
            keyword,
            category,
            page,
            account,
            filters,
        };
        let previous = self.results.take();
        let snapshot = previous
            .filter(|previous| filters.is_ok() && key == previous.key)
            .and_then(|previous| match previous.state {
                ResultsState::Ready(ready) => Some(ready),
                ResultsState::Loading { snapshot, .. } => snapshot,
                _ => None,
            });
        if snapshot.is_none() {
            self.scroll.set_offset(Default::default());
        }
        let state = match filters {
            Ok(filters) => {
                let api = crate::application(cx);
                let term = key.keyword.clone();
                let request = cx.spawn(async move |view, cx| {
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            let cookie = api.search_cookie(account == SearchAccount::Incognito)?;
                            api.search()
                                .search(&term, category, filters, page, cookie.as_ref())
                        })
                        .await;
                    let _ = view.update(cx, |view, cx| {
                        if let Some(Results { state, .. }) = &mut view.results
                            && matches!(state, ResultsState::Loading { .. })
                        {
                            *state = match result {
                                Ok(page) => ResultsState::Ready(ReadyResults {
                                    page,
                                    selected_video: None,
                                    keyboard: Rc::default(),
                                    card_focus: RefCell::default(),
                                }),
                                Err(error) => ResultsState::Failed(error),
                            };
                            cx.notify();
                        }
                    });
                });
                let delay = cx.spawn(async move |view, cx| {
                    cx.background_executor().timer(SEARCH_WAIT_DELAY).await;
                    let _ = view.update(cx, |view, cx| {
                        if let Some(Results {
                            state: ResultsState::Loading { delay, .. },
                            ..
                        }) = &mut view.results
                        {
                            delay.take();
                            cx.notify();
                        }
                    });
                });
                ResultsState::Loading {
                    snapshot,
                    delay: Some(delay),
                    _request: request,
                }
            }
            Err(message) => ResultsState::InvalidFilters(message),
        };
        self.results = Some(Results { key, state });
        cx.notify();
    }

    fn open_result(
        &mut self,
        index: usize,
        target: &LinkTarget,
        play_now: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(Results {
            key,
            state: ResultsState::Ready(ready),
        }) = &mut self.results
        else {
            return;
        };
        if key.account != SearchAccount::current(cx) {
            return;
        }
        let history = self.history.as_ref().ok();
        let Some(item) = ready.page.items.get(index).filter(|item| {
            item.target == *target && history.is_none_or(|history| history.shows(item))
        }) else {
            return;
        };
        let card = video_preview(item);
        let target = item.target.clone();
        let playlist = if matches!(target, LinkTarget::Video(_)) {
            let mut selected = None;
            let entries = ready
                .video_entries(history)
                .enumerate()
                .map(|(position, (row, episode))| {
                    if row == index {
                        selected = Some(position);
                    }
                    episode
                })
                .collect();
            let Some(selected) = selected else {
                return;
            };
            ready.selected_video = Some(index);
            Playlist::new(entries, selected, Order::Forward)
        } else {
            None
        };
        self.open_target(target, card, playlist, play_now, cx);
    }

    fn play_results(&mut self, action: ListAction, cx: &mut Context<Self>) {
        let Some(Results {
            key,
            state: ResultsState::Ready(ready),
        }) = &mut self.results
        else {
            return;
        };
        if key.account != SearchAccount::current(cx) {
            return;
        }
        let (rows, entries): (Vec<_>, Vec<_>) =
            ready.video_entries(self.history.as_ref().ok()).unzip();
        let selected = ready
            .selected_video
            .and_then(|row| rows.iter().position(|entry| *entry == row));
        let history = cx.global::<LocalHistory>().store().ok();
        let reverse_from_first = history
            .and_then(|store| store.player_options().ok())
            .unwrap_or_default()
            .reverse_from_first;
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
        if let Some(playlist) = Playlist::new(entries, index, order) {
            ready.selected_video = rows.get(index).copied();
            let card = ready
                .selected_video
                .and_then(|row| ready.page.items.get(row))
                .and_then(video_preview);
            self.clear_input_feedback(cx);
            cx.emit(OpenContent::Video {
                link: playlist.current().playback_link(from_beginning),
                card,
                playlist: Some(playlist),
                anchor: None,
                play_now: true,
            });
            cx.notify();
        }
    }

    fn open_target(
        &mut self,
        target: LinkTarget,
        card: Option<VideoCard>,
        playlist: Option<Playlist<Episode>>,
        play_now: bool,
        cx: &mut Context<Self>,
    ) {
        self.back_on_escape = false;
        self.clear_input_feedback(cx);
        match target {
            LinkTarget::Video(link) => cx.emit(OpenContent::Video {
                link,
                card,
                playlist,
                anchor: None,
                play_now,
            }),
            LinkTarget::VideoComment(link, anchor) => cx.emit(OpenContent::Video {
                link,
                card,
                playlist,
                anchor: Some(anchor),
                play_now,
            }),
            LinkTarget::Page(_) | LinkTarget::Short(_) => {
                cx.emit(OpenContent::Link { target, play_now });
            }
        }
        cx.notify();
    }

    fn hint_visible(&self, hint: SearchHint, cx: &App) -> bool {
        match hint {
            SearchHint::Suggestions => self
                .history
                .as_ref()
                .map_or(true, |history| history.suggestions_visible),
            _ => BrowseHints::entity(cx).read(cx).visible(hint),
        }
    }

    fn load_suggestions(&mut self, term: &str, cx: &mut Context<Self>) {
        if term.is_empty()
            || looks_like_url(term)
            || LinkTarget::parse(term).is_some()
            || !self.hint_visible(SearchHint::Suggestions, cx)
        {
            return;
        }
        let api = crate::application(cx);
        let anonymous = cx.global::<Incognito>().is_enabled();
        let keyword = term.to_owned();
        self.suggestions.request = Some(cx.spawn(async move |view, cx| {
            let executor = cx.background_executor();
            executor.timer(Duration::from_millis(250)).await;
            let response = executor
                .spawn(async move {
                    let cookie = api.search_cookie(anonymous)?;
                    api.search().search_suggestions(&keyword, cookie.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.suggestions.request.take();
                view.suggestions.words = response.unwrap_or_default();
                cx.notify();
            });
        }));
    }

    fn toggle_hint(&mut self, hint: SearchHint, visible: bool, cx: &mut Context<Self>) {
        self.change_history(|store| store.set_search_hint_visible(hint, visible), cx);
        if self.notice.is_some() {
            return;
        }
        if hint == SearchHint::Suggestions {
            self.suggestions = Suggestions::default();
            if visible {
                let input = self.input.read(cx).value();
                self.load_suggestions(input.trim(), cx);
            }
        } else {
            BrowseHints::entity(cx)
                .clone()
                .update(cx, BrowseHints::refresh);
        }
    }

    pub(crate) fn refresh_local_blocks(&mut self, cx: &mut Context<Self>) {
        self.change_history(|_| Ok(()), cx);
    }

    fn change_history(
        &mut self,
        change: impl FnOnce(&dyn HistoryRepository) -> app_core::history::HistoryResult<()>,
        cx: &mut Context<Self>,
    ) {
        let result = cx.global::<LocalHistory>().store().and_then(|store| {
            change(store)
                .and_then(|_| History::read(store))
                .map_err(|error| error.to_string())
        });
        match result {
            Ok(history) => {
                self.history = Ok(history);
                self.notice = None;
            }
            Err(error) => self.notice = Some(format!("无法更新搜索设置或历史记录。{error}")),
        }
        cx.notify();
    }

    fn block_user(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.block_input.read(cx).value();
        let Some(uid) = numeric_uid(value.trim()) else {
            self.notice = Some("请输入有效的数字 UID。".into());
            cx.notify();
            return;
        };
        self.change_history(|store| store.set_search_user_blocked(uid, true), cx);
        if self.notice.is_none() {
            self.block_input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }
}

fn numeric_uid(term: &str) -> Option<NonZeroU64> {
    if term.bytes().all(|byte| byte.is_ascii_digit()) {
        term.parse().ok()
    } else {
        None
    }
}

fn looks_like_url(term: &str) -> bool {
    term.contains("://") || term.starts_with("//") || term.starts_with("www.")
}
