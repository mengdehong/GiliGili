use app_core::list::{ListAction, PlaylistStart};
use media_core::playlist::{Order, Playlist};
mod filters;
mod render;

use std::{
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use gpui_kit::{
    AppContext, Context, Entity, EventEmitter, ScrollHandle, Subscription, Task, Window,
    base::input::{InputEvent, InputState},
};

use app_core::history::History as HistoryRepository;
use app_core::{
    Episode, RequestError,
    accounts::Purpose,
    history::SearchHint,
    links::{CommentAnchor, LinkTarget, VideoLink},
    search::{Category, SearchItem, SearchPage},
};

use crate::{
    Incognito, LocalHistory, account_view::AccountChanges, content::CardGrid, ui::Palette,
};
use filters::SearchFilters;

const PLACEHOLDER: &str = "搜索关键词、AV/BV/CV 号或 B 站链接";
const HISTORY_LIMIT: u32 = 30;

pub(crate) enum OpenContent {
    Video {
        link: VideoLink,
        playlist: Option<Playlist<Episode>>,
        anchor: Option<CommentAnchor>,
        play_now: bool,
    },
    Page(url::Url),
    CancelPendingPlayback,
}

struct Results {
    keyword: String,
    page: NonZeroU32,
    state: ResultsState,
}

enum ResultsState {
    Loading { _task: Task<()> },
    Ready(ReadyResults),
    InvalidFilters(&'static str),
    Failed(RequestError),
}

struct ReadyResults {
    page: SearchPage,
    selected_video: Option<usize>,
}

impl Results {
    fn previous_page(&self) -> Option<NonZeroU32> {
        NonZeroU32::new(self.page.get() - 1)
    }

    fn has_next(&self) -> bool {
        matches!(&self.state, ResultsState::Ready(ready) if ready.page.has_next)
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
                    link: link.clone(),
                    title: item.title.clone(),
                },
            ))
        })
    }
}

#[derive(Default)]
struct Hint {
    words: Vec<String>,
    request: Option<Task<()>>,
}

struct History {
    terms: Vec<String>,
    recording: bool,
    hints_visible: [bool; SearchHint::ALL.len()],
    blocked: Vec<NonZeroU64>,
    local_blocks: Vec<NonZeroU64>,
}

impl History {
    fn read(store: &dyn HistoryRepository) -> app_core::history::HistoryResult<Self> {
        let mut hints_visible = [true; SearchHint::ALL.len()];
        for hint in SearchHint::ALL {
            hints_visible[hint as usize] = store.search_hint_visible(hint)?;
        }
        Ok(Self {
            terms: store.search_history(HISTORY_LIMIT)?,
            recording: store.search_recording_enabled()?,
            hints_visible,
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

pub struct SearchView {
    input: Entity<InputState>,
    block_input: Entity<InputState>,
    category: Category,
    filters: SearchFilters,
    results: Option<Results>,
    link_request: Option<Task<()>>,
    hints: [Hint; SearchHint::ALL.len()],
    options_open: bool,
    history: Result<History, String>,
    account_revision: u64,
    notice: Option<String>,
    scroll: ScrollHandle,
    content_width: f32,
    palette: Palette,
    grid: CardGrid,
    _input_events: Subscription,
}

impl EventEmitter<OpenContent> for SearchView {}

impl SearchView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(PLACEHOLDER));
        let block_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入 UID"));
        let input_events =
            cx.subscribe_in(&input, window, |view, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => view.submit(window, cx),
                InputEvent::Change => view.input_changed(window, cx),
                _ => {}
            });
        let mut view = Self {
            input,
            block_input,
            category: Category::default(),
            filters: SearchFilters::new(window, cx),
            results: None,
            link_request: None,
            hints: Default::default(),
            options_open: false,
            history: cx
                .global::<LocalHistory>()
                .store()
                .and_then(|store| History::read(store).map_err(|error| error.to_string())),
            account_revision: AccountChanges::revision(cx, Purpose::Recommendations),
            notice: None,
            scroll: ScrollHandle::new(),
            content_width: f32::from(window.viewport_size().width),
            palette: Palette::LIGHT,
            grid: CardGrid {
                columns: 1,
                gap: 0.,
                width: f32::from(window.viewport_size().width),
            },
            _input_events: input_events,
        };
        view.load_browse_hints(window, cx);
        view
    }

    pub(crate) fn set_layout(
        &mut self,
        width: f32,
        palette: Palette,
        grid: CardGrid,
        cx: &mut Context<Self>,
    ) {
        if (self.content_width, self.palette, self.grid) != (width, palette, grid) {
            self.content_width = width;
            self.palette = palette;
            self.grid = grid;
            cx.notify();
        }
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.history = cx
            .global::<LocalHistory>()
            .store()
            .and_then(|store| History::read(store).map_err(|error| error.to_string()));
        self.refresh_account(window, cx);
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub(crate) fn refresh_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let revision = AccountChanges::revision(cx, Purpose::Recommendations);
        if self.account_revision == revision {
            return;
        }
        self.account_revision = revision;
        self.hints = Default::default();
        self.refresh_placeholder(window, cx);
        self.load_browse_hints(window, cx);
        let input = self.input.read(cx).value();
        self.load_suggestions(input.trim(), window, cx);
        if let Some(results) = &self.results {
            self.load_page(results.keyword.clone(), NonZeroU32::MIN, cx);
        }
        cx.notify();
    }

    pub(crate) fn incognito_changed(&mut self, cx: &mut Context<Self>) {
        self.hints[SearchHint::Suggestions as usize] = Hint::default();
        cx.notify();
    }

    fn clear_input_feedback(&mut self, cx: &mut Context<Self>) {
        self.hints[SearchHint::Suggestions as usize] = Hint::default();
        self.cancel_link_request();
        cx.emit(OpenContent::CancelPendingPlayback);
        self.notice = None;
    }

    pub fn cancel_link_request(&mut self) {
        self.link_request.take();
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
    }

    pub(crate) fn submit_text(
        &mut self,
        term: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input
            .update(cx, |input, cx| input.set_value(term, window, cx));
        self.submit(window, cx);
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.input.read(cx).value();
        let term = input.trim();
        self.clear_input_feedback(cx);
        if let Some(target) = LinkTarget::parse(term) {
            self.open_target(target, None, false, cx);
        } else if looks_like_url(term) {
            self.notice = Some("无法识别这个链接，请粘贴支持的哔哩哔哩内容链接。".into());
        } else if !term.is_empty() {
            self.search_keyword(term.to_owned(), cx);
        } else if let Some(term) = self.hints[SearchHint::Default as usize]
            .words
            .first()
            .cloned()
        {
            self.search_term(term, window, cx);
        }
        cx.notify();
    }

    fn input_changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.clear_input_feedback(cx);
        let input = self.input.read(cx).value();
        let term = input.trim();
        if term.is_empty() {
            self.results = None;
            self.scroll.set_offset(Default::default());
        } else {
            self.load_suggestions(term, window, cx);
        }
        cx.notify();
    }

    fn search_keyword(&mut self, keyword: String, cx: &mut Context<Self>) {
        self.clear_input_feedback(cx);
        if !cx.global::<Incognito>().is_enabled() {
            self.change_history(|store| store.record_search(&keyword), cx);
        }
        self.load_page(keyword, NonZeroU32::MIN, cx);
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
            self.load_page(results.keyword.clone(), page, cx);
        }
    }

    fn load_page(&mut self, keyword: String, page: NonZeroU32, cx: &mut Context<Self>) {
        self.scroll.set_offset(Default::default());
        let category = self.category;
        let state = match self.filters.read(category, cx) {
            Ok(filters) => {
                let api = crate::application(cx);
                let anonymous = cx.global::<Incognito>().is_enabled();
                let term = keyword.clone();
                ResultsState::Loading {
                    _task: cx.spawn(async move |view, cx| {
                        let result = cx
                            .background_executor()
                            .spawn(async move {
                                let cookie = api.search_cookie(anonymous)?;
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
                                    }),
                                    Err(error) => ResultsState::Failed(error),
                                };
                                cx.notify();
                            }
                        });
                    }),
                }
            }
            Err(message) => ResultsState::InvalidFilters(message),
        };
        self.results = Some(Results {
            keyword,
            page,
            state,
        });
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
            state: ResultsState::Ready(ready),
            ..
        }) = &mut self.results
        else {
            return;
        };
        let history = self.history.as_ref().ok();
        let Some(item) = ready.page.items.get(index).filter(|item| {
            item.target == *target && history.is_none_or(|history| history.shows(item))
        }) else {
            return;
        };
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
        self.open_target(target, playlist, play_now, cx);
    }

    fn play_results(&mut self, action: ListAction, cx: &mut Context<Self>) {
        let Some(Results {
            state: ResultsState::Ready(ready),
            ..
        }) = &mut self.results
        else {
            return;
        };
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
        let history = history.filter(|_| !cx.global::<Incognito>().is_enabled());
        let Some(PlaylistStart {
            index,
            order,
            from_beginning,
        }) = action.start(&entries, selected, reverse_from_first, history)
        else {
            return;
        };
        if let Some(playlist) = Playlist::new(entries, index, order) {
            ready.selected_video = rows.get(index).copied();
            self.clear_input_feedback(cx);
            cx.emit(OpenContent::Video {
                link: playlist.current().playback_link(from_beginning),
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
        playlist: Option<Playlist<Episode>>,
        play_now: bool,
        cx: &mut Context<Self>,
    ) {
        self.clear_input_feedback(cx);
        match target {
            LinkTarget::Video(link) => cx.emit(OpenContent::Video {
                link,
                playlist,
                anchor: None,
                play_now,
            }),
            LinkTarget::VideoComment(link, anchor) => cx.emit(OpenContent::Video {
                link,
                playlist,
                anchor: Some(anchor),
                play_now,
            }),
            LinkTarget::Page(url) => cx.emit(OpenContent::Page(url)),
            LinkTarget::Short(url) => {
                let api = crate::application(cx);
                self.link_request = Some(cx.spawn(async move |view, cx| {
                    let target = cx
                        .background_executor()
                        .spawn(async move { api.links().resolve_short_link(&url) })
                        .await;
                    let _ = view.update(cx, |view, cx| {
                        view.link_request.take();
                        match target {
                            Ok(target) => view.open_target(target, None, play_now, cx),
                            Err(error) => {
                                view.notice = Some(format!("打开短链接失败。{error}"));
                                cx.notify();
                            }
                        }
                    });
                }));
            }
        }
        cx.notify();
    }

    fn hint_visible(&self, hint: SearchHint) -> bool {
        self.history
            .as_ref()
            .map_or(true, |history| history.hints_visible[hint as usize])
    }

    fn load_suggestions(&mut self, term: &str, window: &Window, cx: &mut Context<Self>) {
        if !term.is_empty() && !looks_like_url(term) && LinkTarget::parse(term).is_none() {
            self.load_hint(SearchHint::Suggestions, term.to_owned(), window, cx);
        }
    }

    fn load_browse_hints(&mut self, window: &Window, cx: &mut Context<Self>) {
        for hint in [SearchHint::Hot, SearchHint::Discovery, SearchHint::Default] {
            self.load_hint(hint, String::new(), window, cx);
        }
    }

    fn load_hint(
        &mut self,
        hint: SearchHint,
        keyword: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.hint_visible(hint) {
            return;
        }
        let api = crate::application(cx);
        let anonymous = cx.global::<Incognito>().is_enabled();
        self.hints[hint as usize].request = Some(cx.spawn_in(window, async move |view, cx| {
            let executor = cx.background_executor();
            if hint == SearchHint::Suggestions {
                executor.timer(Duration::from_millis(250)).await;
            }
            let response = executor
                .spawn(async move {
                    let cookie = api.search_cookie(anonymous)?;
                    let cookie = cookie.as_ref();
                    match hint {
                        SearchHint::Suggestions => {
                            api.search().search_suggestions(&keyword, cookie)
                        }
                        SearchHint::Hot => api.search().search_hot(cookie),
                        SearchHint::Discovery => api.search().search_discovery(cookie),
                        SearchHint::Default => api
                            .search()
                            .search_default(cookie)
                            .map(|word| word.into_iter().collect()),
                    }
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.hints[hint as usize].words = response.unwrap_or_default();
                if hint == SearchHint::Default {
                    view.refresh_placeholder(window, cx);
                }
                cx.notify();
            });
        }));
    }

    fn toggle_hint(
        &mut self,
        hint: SearchHint,
        visible: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_history(|store| store.set_search_hint_visible(hint, visible), cx);
        if self.notice.is_some() {
            return;
        }
        self.hints[hint as usize] = Hint::default();
        if hint == SearchHint::Default {
            self.refresh_placeholder(window, cx);
        }
        if !visible {
            return;
        }
        if hint == SearchHint::Suggestions {
            let input = self.input.read(cx).value();
            self.load_suggestions(input.trim(), window, cx);
        } else {
            self.load_hint(hint, String::new(), window, cx);
        }
    }

    fn refresh_placeholder(&self, window: &mut Window, cx: &mut Context<Self>) {
        let hint = self.hints[SearchHint::Default as usize]
            .words
            .first()
            .map_or(PLACEHOLDER, String::as_str);
        self.input.update(cx, |input, cx| {
            input.set_placeholder(hint.to_owned(), window, cx)
        });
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
