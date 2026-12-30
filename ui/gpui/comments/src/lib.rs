mod compose;
mod export;
mod feed;
mod format;
pub mod inline;
mod keyboard;
use ui_core::network::{Priority, ReadExecutor};
use ui_kit::gallery::pictures;
mod render;
mod scroll;
mod sent;
mod thread;

use std::{cell::Cell, num::NonZeroU64, rc::Rc};

use app_core::{
    Application, RequestError,
    accounts::{Account, LoginTarget, Purpose},
    download,
    comments::{
        Action, Comment, CommentAccount, Content, Page, Pin, Sort, Source, Subject, VisibilityCheck,
        Vote,
    },
    links::CommentAnchor,
};
use gpui_kit::{
    AnyElement, AnyView, App, Context, ElementId, EventEmitter, FocusHandle, Global, ListState, Pixels,
    ScrollHandle, Task, Window, component::WindowExt,
};
use http::HeaderValue;
use url::Url;

use ui_core::{
    feed::LocalBlocks,
    preferences::{CommentPrefs, InteractionPrefs},
    services::application,
    snapshot::Load,
};
use ui_kit::ui::{
    Palette,
    scroll_latch::{ScrollFrame, ScrollLatch, WheelLatch},
};
use compose::Composers;
use keyboard::KeyboardList;
use scroll::{Anchor, Position, Target};
use sent::{Filter, Sent};
use thread::{Thread, ThreadMode, ThreadTarget};

type Id = NonZeroU64;

const HISTORY_COMMENT_LIMIT: usize = 50;
const HISTORY_COMMENT_LEAD: usize = 8;

pub struct HistoryComments {
    subject: Subject,
    reader: Option<Id>,
    sort: Sort,
    page: Page,
    selected: Option<Id>,
    expanded: Vec<Id>,
    anchor: Option<(Id, f32)>,
    truncated: bool,
}

impl HistoryComments {
    pub fn estimated_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.expanded.len() * std::mem::size_of::<Id>()
            + self.page.next.as_ref().map_or(0, String::len)
            + self.page.items.iter().map(history_comment_bytes).sum::<usize>()
    }
}

fn history_comment_bytes(comment: &Comment) -> usize {
    std::mem::size_of::<Comment>()
        + comment.message.len()
        + comment.author.name.len()
        + comment.author.avatar.as_ref().map_or(0, String::len)
        + comment.author.medal.as_ref().map_or(0, |medal| medal.name.len())
        + comment
            .previews
            .iter()
            .map(|preview| {
                std::mem::size_of_val(preview)
                    + preview.author.len()
                    + preview.message.len()
                    + preview
                        .emotes
                        .iter()
                        .map(|(token, emote)| {
                            std::mem::size_of::<String>()
                                + token.len()
                                + std::mem::size_of_val(emote)
                                + emote.token.len()
                                + emote.url.len()
                                + emote.label.len()
                        })
                        .sum::<usize>()
            })
            .sum::<usize>()
        + comment
            .pictures
            .iter()
            .map(|picture| {
                std::mem::size_of_val(picture)
                    + picture.url.len()
                    + picture.motion.as_ref().map_or(0, |url| url.as_str().len())
            })
            .sum::<usize>()
        + comment
            .emotes
            .iter()
            .map(|(token, emote)| {
                std::mem::size_of::<String>()
                    + token.len()
                    + std::mem::size_of_val(emote)
                    + emote.token.len()
                    + emote.url.len()
                    + emote.label.len()
            })
            .sum::<usize>()
        + comment
            .mentions
            .iter()
            .map(|(name, id)| std::mem::size_of::<String>() + name.len() + std::mem::size_of_val(id))
            .sum::<usize>()
        + comment
            .links
            .iter()
            .map(|(token, link)| {
                std::mem::size_of_val(token)
                    + token.len()
                    + std::mem::size_of_val(link)
                    + link.url.as_str().len()
                    + link.title.as_ref().map_or(0, String::len)
                    + link.icon.as_ref().map_or(0, String::len)
            })
            .sum::<usize>()
}

fn history_comment_range(len: usize, anchor: Option<usize>) -> std::ops::Range<usize> {
    let start = anchor
        .unwrap_or(0)
        .saturating_sub(HISTORY_COMMENT_LEAD)
        .min(len.saturating_sub(HISTORY_COMMENT_LIMIT));
    start..len.min(start + HISTORY_COMMENT_LIMIT)
}

#[derive(Clone, Copy)]
pub enum CommentCountChange {
    Added,
    Removed(u64),
}

impl CommentCountChange {
    pub fn apply(self, count: u64) -> u64 {
        match self {
            Self::Added => count.saturating_add(1),
            Self::Removed(removed) => count.saturating_sub(removed),
        }
    }
}

pub struct CommentCountChanged {
    pub subject: Subject,
    pub change: CommentCountChange,
}

#[derive(Clone)]
struct Reader {
    account: Option<Account>,
    cookie: Option<HeaderValue>,
    writer: Option<CommentAccount>,
}

impl Reader {
    fn selected(api: &Application) -> Result<Self, RequestError> {
        let (session, buvid) = api.selected_session(Purpose::Main)?;
        match session {
            None => Ok(Self {
                account: None,
                cookie: app_core::accounts::account_cookie(None, buvid.as_ref()),
                writer: None,
            }),
            Some(session) => {
                let cookie = session.cookie_header(buvid.as_ref());
                let writer = session
                    .csrf()
                    .map(|csrf| CommentAccount { cookie: cookie.clone(), csrf: csrf.to_owned() });
                Ok(Self {
                    account: Some(session.account().clone()),
                    cookie: Some(cookie),
                    writer,
                })
            }
        }
    }
}

enum ContentPhase {
    Pending(Source),
    Resolving { source: Source, _task: Task<()> },
    Failed { source: Source, error: RequestError },
    Ready { source: Option<Source>, content: Content },
}

impl ContentPhase {
    fn source(&self) -> Option<Source> {
        match self {
            Self::Pending(source) | Self::Resolving { source, .. } | Self::Failed { source, .. } => {
                Some(*source)
            }
            Self::Ready { source, .. } => *source,
        }
    }

    fn content(&self) -> Option<&Content> {
        match self {
            Self::Ready { content, .. } => Some(content),
            Self::Pending(_) | Self::Resolving { .. } | Self::Failed { .. } => None,
        }
    }

    fn is_resolving(&self) -> bool {
        matches!(self, Self::Resolving { .. })
    }
}

enum PageState {
    Idle,
    LoadingInitial { _task: Task<()> },
    LoadingAnchor { _anchor: Id, _task: Task<()> },
    Failed(RequestError),
    Ready { page: Page, append: AppendState },
}

enum AppendState {
    Automatic,
    Manual,
    Loading { _task: Task<()> },
    Refreshing { _task: Task<()> },
    Locating { _anchor: Id, _task: Task<()> },
    Failed(RequestError),
    RefreshFailed,
}

impl PageState {
    fn page(&self) -> Option<&Page> {
        match self {
            Self::Ready { page, .. } => Some(page),
            Self::Idle | Self::LoadingInitial { .. } | Self::LoadingAnchor { .. } | Self::Failed(_) => {
                None
            }
        }
    }

    fn page_mut(&mut self) -> Option<&mut Page> {
        match self {
            Self::Ready { page, .. } => Some(page),
            Self::Idle | Self::LoadingInitial { .. } | Self::LoadingAnchor { .. } | Self::Failed(_) => {
                None
            }
        }
    }

    fn is_loading(&self) -> bool {
        match self {
            Self::LoadingInitial { .. } | Self::LoadingAnchor { .. } => true,
            Self::Ready {
                append:
                    AppendState::Loading { .. }
                    | AppendState::Refreshing { .. }
                    | AppendState::Locating { .. },
                ..
            } => true,
            Self::Idle
            | Self::Failed(_)
            | Self::Ready {
                append:
                    AppendState::Automatic
                    | AppendState::Manual
                    | AppendState::Failed(_)
                    | AppendState::RefreshFailed,
                ..
            } => false,
        }
    }
}

enum Panel {
    Comments,
    Thread(Box<Thread>),
}

struct ReturnToComments {
    presentation: CommentsPresentation,
    offset: Position,
    selected: Option<Id>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CommentsPresentation {
    Page,
    PlayerSidebar,
}

struct ScrollBinding {
    target: Target,
    viewport_height: Rc<Cell<Pixels>>,
    top: Anchor,
    draft: Anchor,
}

impl ScrollBinding {
    fn new(target: Target) -> Self {
        Self {
            viewport_height: Rc::default(),
            top: Anchor::new(&target),
            draft: Anchor::new(&target),
            target,
        }
    }
}

struct CommentScroll {
    page: ScrollBinding,
    sidebar: ScrollBinding,
    episodes: ScrollHandle,
    presentation: CommentsPresentation,
    page_frame: Option<ScrollFrame<ElementId>>,
    frame: Option<ScrollFrame<ElementId>>,
    latch: ScrollLatch<ElementId>,
}

impl CommentScroll {
    fn new(page: ScrollHandle) -> Self {
        Self {
            page: ScrollBinding::new(Target::Area(page)),
            sidebar: ScrollBinding::new(Target::Area(ScrollHandle::new())),
            episodes: ScrollHandle::new(),
            presentation: CommentsPresentation::Page,
            page_frame: None,
            frame: None,
            latch: ScrollLatch::new(WheelLatch::KeepOuterUnderPointer),
        }
    }

    fn binding(&self, presentation: CommentsPresentation) -> &ScrollBinding {
        match presentation {
            CommentsPresentation::Page => &self.page,
            CommentsPresentation::PlayerSidebar => &self.sidebar,
        }
    }

    fn active(&self) -> &ScrollBinding {
        self.binding(self.presentation)
    }
}

struct ThreadButtons {
    opener: Option<Id>,
    open: FocusHandle,
}

type SectionHeading = Box<dyn Fn(Option<u64>, &Window, &App) -> Option<AnyElement>>;
type SeekTimestamp = Rc<dyn Fn(u64, &mut Window, &mut App)>;

type Reload = fn(&mut CommentsView, &mut Window, &mut Context<CommentsView>);
type Resume = Box<dyn FnOnce(&mut CommentsView, &mut Window, &mut Context<CommentsView>)>;

#[derive(Clone, Copy)]
pub struct Integrations {
    pub login_button: fn(&'static str, Purpose, &Context<CommentsView>, Reload) -> AnyElement,
    pub offer_login: fn(LoginTarget, &mut Window, &mut Context<CommentsView>, Resume),
    pub download_panel: fn(download::Source, &mut Window, &mut Context<CommentsView>) -> AnyView,
}

impl Global for Integrations {}

pub struct CommentsView {
    keyboard_focus: FocusHandle,
    shortcut_hints: ui_kit::ui::keycaps::FixedHints,
    shortcuts_version: u64,
    keyboard: KeyboardList,
    feed_layout: feed::FeedLayout,
    player_pane: Option<FocusHandle>,
    resizable_width: bool,
    api: Application,
    url: Url,
    content: ContentPhase,
    page: PageState,
    panel: Panel,
    section_heading: Option<SectionHeading>,
    seek_timestamp: Option<SeekTimestamp>,
    reader: Result<Reader, RequestError>,
    _block_events: [gpui_kit::Subscription; 2],
    platform: ui_core::feed::PlatformBlocks,
    blocked: LocalBlocks,
    sort: Sort,
    opening: Option<CommentAnchor>,
    selected: Option<Id>,
    pending_reveal: Option<Id>,
    history_anchor: Option<(Id, f32)>,
    history_pending: bool,
    history_truncated: bool,
    scroll: CommentScroll,
    thread_buttons: ThreadButtons,
    composers: Composers,
    expanded: std::collections::HashSet<Id>,
    notice: Option<String>,
    row_notice: Option<(Id, String)>,
    episodes_open: bool,
    download_panel: Option<AnyView>,
    integrations: Integrations,
    thread_request: Option<Task<()>>,
    sent: Sent,
    work: Option<Task<()>>,
    export: Option<gpui_kit::WeakEntity<export::Progress>>,
    checks: Vec<(Id, Task<()>)>,
    width: f32,
    palette: Palette,
    prefs: CommentPrefs,
    interactions: InteractionPrefs,
}

impl EventEmitter<CommentCountChanged> for CommentsView {}

enum CommentOrigin<'a> {
    Page(Source),
    Inline(Content, Option<&'a HistoryComments>),
}

impl CommentsView {
    pub fn inline(
        content: Content,
        url: Url,
        anchor: Option<CommentAnchor>,
        scroll: ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(CommentOrigin::Inline(content, None), url, anchor, scroll, window, cx)
    }

    pub fn inline_in_list(
        content: Content,
        url: Url,
        list: ListState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let anchor = CommentAnchor::parse(&url);
        let mut view = Self::inline(content, url, anchor, ScrollHandle::new(), window, cx);
        view.set_parent_list(list);
        view
    }

    pub fn set_parent_list(&mut self, list: ListState) {
        self.scroll.page = ScrollBinding::new(Target::List(list));
    }

    pub fn page(source: Source, url: Url, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let anchor = CommentAnchor::parse(&url);
        Self::new(CommentOrigin::Page(source), url, anchor, ScrollHandle::new(), window, cx)
    }

    pub fn inline_history(
        content: Content,
        url: Url,
        anchor: Option<CommentAnchor>,
        scroll: ScrollHandle,
        history: &HistoryComments,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(CommentOrigin::Inline(content, Some(history)), url, anchor, scroll, window, cx)
    }

    pub fn history_snapshot(&self) -> Option<HistoryComments> {
        let page = self.page.page()?;
        if self.sent.active() {
            return None;
        }
        let rows = self.displayed_feed();
        let anchor = self
            .history_anchor
            .or_else(|| self.feed_layout.history_anchor(self.scroll.active().target.bounds()));
        let index = anchor.and_then(|(id, _)| rows.iter().position(|row| row.id == id));
        let range = history_comment_range(rows.len(), index);
        let truncated = self.history_truncated || range.start > 0 || range.end < rows.len();
        let next = (range.end == rows.len()).then(|| page.next.clone()).flatten();
        let items = rows[range].iter().map(|row| (*row).clone()).collect::<Vec<_>>();
        Some(HistoryComments {
            subject: self.subject()?,
            reader: self.uid(),
            sort: self.sort,
            expanded: items
                .iter()
                .filter(|row| self.expanded.contains(&row.id))
                .map(|row| row.id)
                .collect(),
            selected: self.selected.filter(|id| items.iter().any(|row| row.id == *id)),
            page: Page { items, next, total: page.total },
            anchor,
            truncated,
        })
    }

    fn new(
        origin: CommentOrigin<'_>,
        url: Url,
        anchor: Option<CommentAnchor>,
        scroll: ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (content, history) = match origin {
            CommentOrigin::Page(source) => (ContentPhase::Pending(source), None),
            CommentOrigin::Inline(content, history) => {
                (ContentPhase::Ready { source: None, content }, history)
            }
        };
        let keyboard_focus = cx.focus_handle().tab_stop(true);
        let mut view = Self {
            shortcut_hints: Default::default(),
            shortcuts_version: 0,
            keyboard: KeyboardList::new(&keyboard_focus, window, cx),
            feed_layout: feed::FeedLayout::default(),
            keyboard_focus,
            player_pane: None,
            resizable_width: false,
            api: application(cx),
            url,
            content,
            page: PageState::Idle,
            panel: Panel::Comments,
            section_heading: None,
            seek_timestamp: None,
            reader: Reader::selected(&application(cx)),
            _block_events: [
                cx.observe_global::<ui_core::feed::PlatformBlocks>(|view, cx| {
                    view.platform = ui_core::feed::PlatformBlocks::current(cx);
                    view.invalidate_visibility();
                    cx.notify();
                }),
                cx.observe_global::<LocalBlocks>(|view, cx| {
                    view.sync_blocked(cx);
                    cx.notify();
                }),
            ],
            platform: ui_core::feed::PlatformBlocks::current(cx),
            blocked: LocalBlocks::current(cx),
            sort: Sort::Hot,
            opening: anchor,
            selected: None,
            pending_reveal: None,
            history_anchor: None,
            history_pending: history.is_some(),
            history_truncated: false,
            thread_buttons: ThreadButtons {
                opener: None,
                open: cx.focus_handle().tab_stop(true),
            },
            composers: Composers::new(window, cx),
            scroll: CommentScroll::new(scroll),
            expanded: Default::default(),
            notice: None,
            row_notice: None,
            episodes_open: false,
            download_panel: None,
            integrations: *cx.global::<Integrations>(),
            thread_request: None,
            sent: Sent::default(),
            export: None,
            work: None,
            checks: Vec::new(),
            width: f32::from(window.viewport_size().width),
            palette: Palette::LIGHT,
            prefs: CommentPrefs::default(),
            interactions: InteractionPrefs::default(),
        };
        if let Some(error) = view.blocked.error() {
            view.notice = Some(format!("无法读取本地黑名单。{error}"));
        }
        if let Some(history) = history {
            if view.uid() == history.reader && view.subject() == Some(history.subject) {
                view.sort = history.sort;
                view.page = PageState::Ready {
                    page: history.page.clone(),
                    append: AppendState::Automatic,
                };
                view.history_anchor = history.anchor;
                view.history_truncated = history.truncated;
                view.selected = history.selected;
                view.expanded.extend(history.expanded.iter().copied());
                view.opening = None;
                view.observe_page();
                view.check_sent(cx);
            }
        } else {
            view.start(cx);
        }
        view
    }

    pub fn set_timestamp_handler(&mut self, seek: impl Fn(u64, &mut Window, &mut App) + 'static) {
        self.seek_timestamp = Some(Rc::new(seek));
    }

    pub fn set_section_heading(
        &mut self,
        heading: impl Fn(Option<u64>, &Window, &App) -> Option<AnyElement> + 'static,
    ) {
        self.section_heading = Some(Box::new(heading));
    }

    pub fn set_layout(
        &mut self,
        width: f32,
        palette: Palette,
        prefs: &CommentPrefs,
        interactions: InteractionPrefs,
        cx: &mut Context<Self>,
    ) {
        if self.width != width
            || self.palette != palette
            || self.prefs != *prefs
            || self.interactions != interactions
        {
            let visual_changed = self.width != width || self.palette != palette || self.prefs != *prefs;
            self.width = width;
            self.palette = palette;
            if self.prefs != *prefs {
                self.invalidate_visibility();
                self.prefs = prefs.clone();
            }
            self.interactions = interactions;
            if visual_changed {
                self.feed_layout.notify_mounted(cx);
            }
            cx.notify();
        }
    }

    pub fn subject(&self) -> Option<Subject> {
        self.content().map(|content| content.subject)
    }

    pub fn total_count(&self) -> Option<u64> {
        self.page.page().and_then(|page| page.total)
    }

    fn request_in_flight(&self) -> bool {
        self.content.is_resolving() || self.page.is_loading()
    }

    pub fn set_presentation(&mut self, presentation: CommentsPresentation, cx: &mut Context<Self>) {
        if self.scroll.presentation != presentation {
            self.scroll.presentation = presentation;
            self.scroll.page_frame = None;
            self.scroll.frame = None;
            self.feed_layout.notify_mounted(cx);
            cx.notify();
        }
    }

    pub fn set_page_scroll_frame(&mut self, frame: ScrollFrame<ElementId>) {
        self.scroll.page_frame = Some(frame);
    }

    pub fn scroll_to_top(&self, window: &mut Window, cx: &mut Context<Self>) {
        scroll_to(&self.scroll.active().top, window, cx);
        cx.notify();
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.sync_blocked(cx);
        let pending = std::mem::take(&mut self.history_pending);
        if !self.sync_reader(cx) && pending && self.page.page().is_none() {
            self.start(cx);
        }
        cx.notify();
    }

    fn observe_page(&mut self) {
        let uid = self.uid();
        if let Some(page) = self.page.page() {
            for row in &page.items {
                self.sent.index.observe(uid, row);
            }
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.check_sent(cx);
        self.history_pending = false;
        let unresolved = match &self.content {
            ContentPhase::Pending(source)
            | ContentPhase::Resolving { source, .. }
            | ContentPhase::Failed { source, .. } => Some(*source),
            ContentPhase::Ready { .. } => None,
        };
        if let Some(source) = unresolved {
            let api = self.api.clone();
            let cookie = self.cookie();
            let task = cx.spawn(async move |view, cx| {
                let content = cx
                    .background_executor()
                    .spawn_read(Priority::Interactive, async move {
                        api.comments().comment_content(source, cookie.as_ref())
                    })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    view.content = match content {
                        Ok(content) => ContentPhase::Ready { source: Some(source), content },
                        Err(error) => ContentPhase::Failed { source, error },
                    };
                    if view.content().is_some() {
                        view.start(cx);
                    }
                    cx.notify();
                });
            });
            self.content = ContentPhase::Resolving { source, _task: task };
        } else if let Some(anchor) = self.opening.take() {
            self.open_anchor(anchor, cx);
        } else {
            self.load_page(true, cx);
        }
        cx.notify();
    }

    fn content(&self) -> Option<&Content> {
        self.content.content()
    }

    fn cookie(&self) -> Option<HeaderValue> {
        self.reader.as_ref().ok().and_then(|reader| reader.cookie.clone())
    }

    fn uid(&self) -> Option<Id> {
        self.account().map(|account| account.mid)
    }

    fn account(&self) -> Option<&Account> {
        self.reader.as_ref().ok()?.account.as_ref()
    }

    fn sync_reader(&mut self, cx: &mut Context<Self>) -> bool {
        let previous = self.uid();
        self.reader = Reader::selected(&self.api);
        let changed = previous != self.uid();
        if changed {
            self.thread_request.take();
            self.work.take();
            self.checks.clear();
            self.sent = Sent::default();
            self.panel = Panel::Comments;
            self.page = PageState::Idle;
            self.feed_layout.reset();
            self.history_anchor = None;
            self.history_truncated = false;
            self.clear_selection();
            self.keyboard.reset();
            self.notice = None;
            self.row_notice = None;
            self.composers.reset_account();
            self.start(cx);
        }
        changed
    }

    fn writer(&mut self, cx: &mut Context<Self>) -> Option<CommentAccount> {
        if self.work.is_some() {
            return None;
        }
        if self.sync_reader(cx) {
            self.notice = Some("主账号已切换，请确认后再操作。".into());
            cx.notify();
            return None;
        }
        let writer = match &self.reader {
            Ok(reader) => match &reader.writer {
                Some(writer) => return Some(writer.clone()),
                None if reader.account.is_some() => "主账号的会话缺少验证信息，请重新登录。".into(),
                None => "请先在「我的」登录并选择主账号。".into(),
            },
            Err(error) => error.to_string(),
        };
        self.notice = Some(writer);
        cx.notify();
        None
    }

    pub fn set_resizable_width(&mut self) {
        self.resizable_width = true;
    }

    pub fn as_player_pane(mut self, player_focus: FocusHandle) -> Self {
        self.set_resizable_width();
        self.player_pane = Some(player_focus);
        self
    }

    pub fn keyboard_focus(&self) -> &FocusHandle {
        &self.keyboard_focus
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.work.is_some() || self.sync_reader(cx) {
            return;
        }
        if self.content().is_none() {
            self.start(cx);
        } else if let Panel::Thread(thread) = &mut self.panel {
            self.keyboard.cancel_advance();
            thread.data = Load::Loading;
            thread.reset_order();
            self.load_thread(cx);
        } else if self.sent.active() {
            self.load_sent(cx);
        } else {
            self.check_sent(cx);
            self.load_page(true, cx);
        }
    }

    fn next_offset(&self) -> Option<&str> {
        let PageState::Ready { page, append } = &self.page else {
            return None;
        };
        if self.sent.active() || matches!(append, AppendState::RefreshFailed) {
            return None;
        }
        page.next.as_deref()
    }

    fn prefetch_offset(&self) -> Option<&str> {
        if self.work.is_some() || self.content.is_resolving() {
            return None;
        }
        let PageState::Ready { append: AppendState::Automatic, .. } = &self.page else {
            return None;
        };
        self.next_offset()
    }

    fn append_page(&mut self, cx: &mut Context<Self>) {
        if !self.request_in_flight()
            && self.work.is_none()
            && self.next_offset().is_some()
            && !self.sync_reader(cx)
        {
            self.load_page(false, cx);
        }
    }

    fn load_page(&mut self, reset: bool, cx: &mut Context<Self>) {
        self.fetch_page(reset, None, cx);
    }

    fn fetch_page(&mut self, reset: bool, locate: Option<Id>, cx: &mut Context<Self>) {
        let Some(subject) = self.subject() else {
            return;
        };
        let offset = if reset {
            self.keyboard.cancel_advance();
            self.notice = None;
            None
        } else if let Some(next) = self.next_offset() {
            Some(next.to_owned())
        } else {
            return;
        };
        let api = self.api.clone();
        let cookie = self.cookie();
        let sort = self.sort;
        let task = cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::page(!reset && locate.is_none()), async move {
                    let located =
                        locate.map(|id| api.comments().comment_at(subject, id, cookie.as_ref()));
                    let page =
                        api.comments()
                            .comments(subject, sort, offset.as_deref(), cookie.as_ref());
                    (page, located)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                match (result.0, &mut view.page) {
                    (Ok(incoming), PageState::Ready { page: current, append }) if !reset => {
                        *append = append_page_items(current, incoming);
                    }
                    (Ok(page), _) => {
                        view.history_truncated = false;
                        view.feed_layout.reset();
                        view.page = PageState::Ready { page, append: AppendState::Automatic };
                        view.keyboard.request_reveal();
                    }
                    (Err(error), PageState::Ready { append, .. }) if !reset => {
                        *append = AppendState::Failed(error);
                    }
                    (Err(error), PageState::Ready { append, .. }) => {
                        *append = AppendState::RefreshFailed;
                        view.notice = Some(error.to_string());
                    }
                    (Err(error), _) => view.page = PageState::Failed(error),
                }
                match result.1 {
                    Some(Ok(row)) => {
                        if let Some(root) = row.root {
                            view.open_thread(Thread::new(root, Some(ThreadTarget::Link(row.id))), cx);
                        } else {
                            let id = row.id;
                            if view.page.page().is_none() {
                                view.page = PageState::Ready {
                                    page: Page { items: Vec::new(), next: None, total: None },
                                    append: AppendState::Automatic,
                                };
                            }
                            if let Some(page) = view.page.page_mut()
                                && !page.items.iter().any(|item| item.id == id)
                            {
                                page.items.insert(0, row);
                                view.feed_layout.invalidate_entries();
                            }
                            view.select(id);
                        }
                    }
                    Some(Err(error)) => view.notice = Some(format!("无法定位评论。{error}")),
                    None => {}
                }
                let roots = view.sent.active().then(|| view.sent.index.roots());
                view.observe_page();
                if roots.is_some_and(|previous| previous != view.sent.index.roots()) {
                    view.load_sent(cx);
                }
                view.feed_layout.notify_mounted(cx);
                cx.notify();
            });
        });
        match &mut self.page {
            PageState::Ready { append, .. } => {
                *append = match (reset, locate) {
                    (true, Some(anchor)) => AppendState::Locating { _anchor: anchor, _task: task },
                    (true, None) => AppendState::Refreshing { _task: task },
                    (false, _) => AppendState::Loading { _task: task },
                };
            }
            PageState::Idle
            | PageState::LoadingInitial { .. }
            | PageState::LoadingAnchor { .. }
            | PageState::Failed(_) => {
                self.page = match locate {
                    Some(anchor) => PageState::LoadingAnchor { _anchor: anchor, _task: task },
                    None => PageState::LoadingInitial { _task: task },
                };
            }
        }
        self.feed_layout.notify_mounted(cx);
        cx.notify();
    }

    fn open_anchor(&mut self, anchor: CommentAnchor, cx: &mut Context<Self>) {
        if let Some(root) = anchor.root.filter(|root| *root != anchor.id) {
            self.load_page(true, cx);
            self.open_thread(Thread::new(root, Some(ThreadTarget::Link(anchor.id))), cx);
        } else {
            self.thread_request.take();
            self.panel = Panel::Comments;
            self.fetch_page(true, Some(anchor.id), cx);
        }
    }

    fn can_open_replies(&self, row: &Comment) -> bool {
        row.root.is_none()
            && (row.reply_count > 0 || self.inline_thread().is_some_and(|thread| thread.root == row.id))
    }

    fn toggle_reply_branch(&mut self, id: Id, cx: &mut Context<Self>) {
        if let Panel::Thread(thread) = &mut self.panel {
            if !thread.open_branches.remove(&id) {
                thread.open_branches.insert(id);
            }
            thread.invalidate();
        }
        cx.notify();
    }

    fn open_thread_from_list(&mut self, root: Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.inline_thread().is_some_and(|thread| thread.root == root) {
            self.close_panel(window, cx);
            return;
        }
        if let Some(previous) = self.thread_buttons.opener.replace(root)
            && previous != root
        {
            self.feed_layout.mark_row_changed(previous, cx);
        }
        let offset = self.scroll.active().target.position();
        let target = self.sent.reply_target(root);
        let reveal_panel = target.is_none();
        let mut thread = Thread::new(root, target);
        thread.return_to = Some(ReturnToComments {
            presentation: self.scroll.presentation,
            offset,
            selected: self.selected,
        });
        if reveal_panel {
            thread.open_reveal = Some(Rc::new(scroll::OpenReveal::new(offset)));
        }
        self.keyboard.clear_reveal();
        self.open_thread(thread, cx);
        if !self.keyboard_focus.is_focused(window) {
            self.thread_buttons.open.focus(window, cx);
        }
    }

    fn inline_thread(&self) -> Option<&Thread> {
        match &self.panel {
            Panel::Thread(thread) => Some(thread),
            _ => None,
        }
    }

    fn open_thread(&mut self, mut thread: Thread, cx: &mut Context<Self>) {
        self.keyboard.cancel_advance();
        if let Panel::Thread(current) = &mut self.panel
            && current.root == thread.root
            && thread.return_to.is_none()
        {
            thread.return_to = current.return_to.take();
        }
        if self
            .composers
            .target
            .as_ref()
            .is_some_and(|reply| reply.root != thread.root)
        {
            self.composers.cancel_reply();
        }
        self.panel = Panel::Thread(Box::new(thread));
        self.clear_selection();
        self.notice = None;
        self.load_thread(cx);
    }

    fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keyboard.cancel_advance();
        self.thread_request.take();
        let previous = std::mem::replace(&mut self.panel, Panel::Comments);
        self.composers.cancel_reply();
        self.notice = None;
        self.clear_selection();
        if matches!(self.page, PageState::Idle) && self.content().is_some() {
            self.load_page(true, cx);
        }
        if let Panel::Thread(thread) = previous
            && let Some(origin) = thread.return_to
        {
            self.selected = origin.selected;
            let scroll = self.scroll.binding(origin.presentation).target.clone();
            let owner = cx.weak_entity();
            window.on_next_frame(move |window, cx| {
                if owner
                    .upgrade()
                    .is_some_and(|view| matches!(view.read(cx).panel, Panel::Comments))
                {
                    scroll.restore(origin.offset);
                    window.refresh();
                }
            });
            if !self.keyboard_focus.is_focused(window)
                && self
                    .displayed_feed()
                    .into_iter()
                    .any(|row| row.id == thread.root && row.reply_count > 0)
            {
                self.thread_buttons.open.focus(window, cx);
            }
            cx.notify();
        } else {
            self.scroll_to_top(window, cx);
        }
    }

    fn dismiss_thread(&mut self, root: Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.inline_thread().is_some_and(|thread| thread.root == root) {
            self.close_panel(window, cx);
        } else {
            cx.propagate();
        }
    }

    pub fn dismiss_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if matches!(self.panel, Panel::Comments) {
            return false;
        }
        self.close_panel(window, cx);
        true
    }

    fn clear_selection(&mut self) {
        self.selected = None;
        self.pending_reveal = None;
    }

    fn select(&mut self, id: Id) {
        self.selected = Some(id);
        self.pending_reveal = Some(id);
        self.keyboard.reset();
        self.expanded.insert(id);
        if let Panel::Thread(thread) = &mut self.panel {
            thread.open_reveal = None;
            thread.reveal.set(Some(id));
        }
    }

    fn invalidate_visibility(&mut self) {
        self.feed_layout.invalidate_filter();
        if let Panel::Thread(thread) = &mut self.panel {
            thread.invalidate();
            thread.list.remeasure();
        }
    }

    fn sync_blocked(&mut self, cx: &Context<Self>) {
        let blocked = LocalBlocks::current(cx);
        if let Some(error) = blocked.error() {
            self.notice = Some(format!("无法读取本地黑名单。{error}"));
        } else if self.blocked != blocked {
            self.blocked = blocked;
            self.invalidate_visibility();
        }
    }

    fn block_user(&mut self, uid: Id, name: &str, cx: &mut Context<Self>) -> bool {
        self.notice = None;
        let result = LocalBlocks::block(uid, name, cx);
        let saved = result.is_ok();
        match result {
            Ok(()) => {
                self.sync_blocked(cx);
                self.clear_selection();
            }
            Err(error) => self.notice = Some(format!("无法保存屏蔽设置。{error}")),
        }
        cx.notify();
        saved
    }

    fn visible(&self, row: &Comment) -> bool {
        let description = self
            .content
            .source()
            .is_none()
            .then(|| self.content())
            .flatten()
            .map(|content| content.description.as_str());
        self.prefs
            .allows(row, description, |id| self.platform.contains(id) || self.blocked.contains(id))
    }

    fn check_visibility(&mut self, anchor: CommentAnchor, automatic: bool, cx: &mut Context<Self>) {
        let id = anchor.id;
        if self.checks.iter().any(|(pending, _)| *pending == id) {
            return;
        }
        let Some(subject) = self.subject() else {
            return;
        };
        let api = self.api.clone();
        let previous_notice = self.row_notice.as_ref().map(|(target, _)| *target);
        self.row_notice = Some((id, "正在检查评论在游客模式下是否可见…".into()));
        if let Some(previous) = previous_notice {
            self.feed_layout.mark_row_changed(previous, cx);
        }
        self.feed_layout.mark_row_changed(id, cx);
        let task = cx.spawn(async move |view, cx| {
            let check = if automatic {
                cx.background_executor().timer(VisibilityCheck::DELAY).await;
                VisibilityCheck::AfterPost
            } else {
                VisibilityCheck::Manual
            };
            let result =
                cx.background_executor()
                    .spawn_read(Priority::Background, async move {
                        check.run(api.comments(), subject, anchor)
                    })
                    .await;
            let _ = view.update(cx, |view, cx| {
                view.checks.retain(|(pending, _)| *pending != id);
                let previous_notice = view.row_notice.as_ref().map(|(target, _)| *target);
                view.row_notice = Some((
                    id,
                    match result {
                        Ok(true) => format!("游客模式下可见评论 {id}。"),
                        Ok(false) | Err(RequestError::Unavailable(_)) => {
                            format!("游客模式下暂时看不到评论 {id}。")
                        }
                        Err(error) => format!("无法检查评论 {id}。{error}"),
                    },
                ));
                if let Some(previous) = previous_notice {
                    view.feed_layout.mark_row_changed(previous, cx);
                }
                view.feed_layout.mark_row_changed(id, cx);
                cx.notify();
            });
        });
        self.checks.push((id, task));
        cx.notify();
    }

    fn vote(
        &mut self,
        id: Id,
        previous: Vote,
        target: Vote,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.request_in_flight() && self.thread_request.is_none() {
            let next = if previous == target { Vote::None } else { target };
            self.action(id, Action::Vote { previous, next }, window, cx);
        }
    }

    fn action(&mut self, id: Id, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.writer(cx) else {
            if let Some(message) = self.notice.take() {
                if let Some((previous, _)) = self.row_notice.replace((id, message)) {
                    self.feed_layout.mark_row_changed(previous, cx);
                }
                self.feed_layout.mark_row_changed(id, cx);
            }
            return;
        };
        let Some(subject) = self.subject() else {
            return;
        };
        let api = self.api.clone();
        if let Some((previous, _)) = self.row_notice.take() {
            self.feed_layout.mark_row_changed(previous, cx);
        }
        let uid = self.uid();
        self.work = Some(cx.spawn_in(window, async move |view, cx| {
            let (action, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = api.comments().comment_action(subject, id, action.clone(), &account);
                    (action, result)
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.work.take();
                view.feed_layout.notify_mounted(cx);
                match result {
                    Ok(()) if view.uid() == uid => view.apply_action(subject, id, action, window, cx),
                    Ok(()) => {}
                    Err(error) if matches!(action, Action::Report { .. }) => {
                        view.notice = Some(error.to_string());
                    }
                    Err(error) => {
                        if let Some((previous, _)) = view.row_notice.replace((id, error.to_string())) {
                            view.feed_layout.mark_row_changed(previous, cx);
                        }
                        view.feed_layout.mark_row_changed(id, cx);
                    }
                }
                cx.notify();
            });
        }));
        self.feed_layout.notify_mounted(cx);
        cx.notify();
    }

    fn apply_action(
        &mut self,
        subject: Subject,
        id: Id,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            Action::Vote { next, .. } => {
                self.edit_comment(id, cx, |row| {
                    row.likes = match (row.vote, next) {
                        (Vote::Like, Vote::Like) => row.likes,
                        (Vote::Like, _) => row.likes.saturating_sub(1),
                        (_, Vote::Like) => row.likes.saturating_add(1),
                        _ => row.likes,
                    };
                    row.vote = next;
                });
            }
            Action::Delete => {
                let mut removed = 1;
                if let Some(page) = self.page.page_mut()
                    && let Some(index) = page.items.iter().position(|row| row.id == id)
                {
                    removed = page.items.remove(index).reply_count.saturating_add(1);
                }
                if let Filter::Ready(rows) = &mut self.sent.filter
                    && let Some(index) = rows.iter().position(|row| row.id == id)
                {
                    removed = removed.max(rows.remove(index).reply_count.saturating_add(1));
                }
                self.sent.remove(id);
                self.feed_layout.invalidate_entries();
                self.feed_layout.notify_mounted(cx);
                let mut parent = None;
                if let Panel::Thread(thread) = &mut self.panel {
                    if thread.root == id {
                        if let Load::Ready(data) = &thread.data {
                            removed = removed.max(data.replies.root.reply_count.saturating_add(1));
                        }
                        self.thread_request.take();
                        self.panel = Panel::Comments;
                    } else if let Load::Ready(data) = &mut thread.data {
                        data.remove(id);
                        thread.invalidate();
                        parent = Some(thread.root);
                    }
                }
                if let Some(root) = parent {
                    self.edit_comment(root, cx, |row| {
                        row.reply_count = row.reply_count.saturating_sub(1)
                    });
                }
                self.change_comment_count(subject, CommentCountChange::Removed(removed), cx);
                if matches!(self.page, PageState::Idle) && matches!(self.panel, Panel::Comments) {
                    self.load_page(true, cx);
                }
            }
            Action::Pin(pin) => {
                let mut cleared = Vec::new();
                if let Some(page) = self.page.page_mut() {
                    clear_owner_pin(&mut page.items, id, pin, &mut cleared);
                }
                if let Filter::Ready(rows) = &mut self.sent.filter {
                    clear_owner_pin(rows, id, pin, &mut cleared);
                }
                if let Panel::Thread(thread) = &mut self.panel
                    && let Load::Ready(data) = &mut thread.data
                {
                    clear_owner_pin(std::slice::from_mut(&mut data.replies.root), id, pin, &mut cleared);
                }
                for cleared_id in cleared {
                    self.feed_layout.mark_row_changed(cleared_id, cx);
                }
                self.edit_comment(id, cx, |row| {
                    if pin {
                        row.pin = Some(Pin::Owner);
                    } else if row.pin == Some(Pin::Owner) {
                        row.pin = None;
                    }
                });
                if let Some(page) = self.page.page_mut() {
                    page.items.sort_by_key(|row| match row.pin {
                        Some(Pin::Owner) => 0,
                        Some(Pin::Platform) => 1,
                        None => 2,
                    });
                }
                self.feed_layout.invalidate_entries();
                self.feed_layout.notify_mounted(cx);
            }
            Action::Report { .. } => {
                self.composers.report = None;
                self.notice = None;
                window.push_notification("已提交举报", cx);
            }
        }
        cx.notify();
    }

    fn change_comment_count(
        &mut self,
        subject: Subject,
        change: CommentCountChange,
        cx: &mut Context<Self>,
    ) {
        if self.subject() == Some(subject)
            && let Some(page) = self.page.page_mut()
        {
            page.total = page.total.map(|total| change.apply(total));
        }
        cx.emit(CommentCountChanged { subject, change });
    }

    fn edit_comment(&mut self, id: Id, cx: &mut Context<Self>, mut edit: impl FnMut(&mut Comment)) {
        if let Some(page) = self.page.page_mut()
            && let Some(row) = page.items.iter_mut().find(|row| row.id == id)
        {
            edit(row);
            self.feed_layout.mark_row_changed(id, cx);
        }
        if let Filter::Ready(rows) = &mut self.sent.filter
            && let Some(row) = rows.iter_mut().find(|row| row.id == id)
        {
            edit(row);
            self.feed_layout.mark_row_changed(id, cx);
        }
        if let Panel::Thread(thread) = &mut self.panel
            && let Load::Ready(data) = &mut thread.data
        {
            if data.replies.root.id == id {
                edit(&mut data.replies.root);
            } else if let Some(row) = data.replies.items.iter_mut().find(|row| row.id == id) {
                edit(row);
                thread.invalidate();
            }
        }
    }

    fn link_for(&self, row: &Comment) -> Url {
        CommentAnchor { id: row.id, root: row.root }.url(&self.url)
    }
}

fn clear_owner_pin(rows: &mut [Comment], id: Id, pin: bool, cleared: &mut Vec<Id>) {
    for row in rows {
        if row.pin == Some(Pin::Owner) && (pin || row.id == id) {
            row.pin = None;
            cleared.push(row.id);
        }
    }
}

fn append_page_items(current: &mut Page, incoming: Page) -> AppendState {
    let previous = current.items.len();
    let mut seen: std::collections::HashSet<_> = current.items.iter().map(|row| row.id).collect();
    current
        .items
        .extend(incoming.items.into_iter().filter(|row| seen.insert(row.id)));
    current.next = incoming.next;
    current.total = incoming.total.or(current.total);
    if current.items.len() == previous && current.next.is_some() {
        AppendState::Manual
    } else {
        AppendState::Automatic
    }
}

fn scroll_to(anchor: &Anchor, window: &mut Window, cx: &mut App) {
    anchor.scroll_to(window, cx);
    window.on_next_frame(|window, _| window.refresh());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_append_pauses_prefetch_without_losing_the_next_cursor() {
        let mut page = Page {
            items: vec![],
            next: Some("first".into()),
            total: Some(42),
        };
        let empty = Page {
            items: vec![],
            next: Some("second".into()),
            total: None,
        };
        assert!(matches!(append_page_items(&mut page, empty), AppendState::Manual));
        assert_eq!(page.next.as_deref(), Some("second"));
        assert_eq!(page.total, Some(42));
        let end = Page { items: vec![], next: None, total: Some(40) };
        append_page_items(&mut page, end);
        assert!(page.next.is_none());
        assert_eq!(page.total, Some(40));
    }

    #[test]
    fn cached_comments_keep_the_current_row_and_at_most_fifty_rows() {
        assert_eq!(history_comment_range(24, None), 0..24);
        assert_eq!(history_comment_range(110, None), 0..50);
        assert_eq!(history_comment_range(110, Some(64)), 56..106);
        assert_eq!(history_comment_range(110, Some(105)), 60..110);
    }

    #[test]
    fn player_sidebar_comments_preserve_independent_scroll_positions() {
        let page = ScrollHandle::new();
        let mut scroll = CommentScroll::new(page.clone());
        let page_offset = gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-560.));
        let sidebar_offset = gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-124.));
        page.set_offset(page_offset);

        scroll.presentation = CommentsPresentation::PlayerSidebar;
        assert_eq!(scroll.active().target.area().offset(), gpui_kit::Point::default());
        scroll.active().target.area().set_offset(sidebar_offset);

        scroll.presentation = CommentsPresentation::Page;
        assert_eq!(scroll.active().target.area().offset(), page_offset);
        scroll.presentation = CommentsPresentation::PlayerSidebar;
        assert_eq!(scroll.active().target.area().offset(), sidebar_offset);
    }

    #[test]
    fn clear_owner_pin_reports_every_unpinned_comment() {
        let make = |n, pin| Comment {
            id: Id::new(n).unwrap(),
            root: None,
            parent: None,
            author: Default::default(),
            message: String::new(),
            posted_at: 0,
            ip_location: None,
            likes: 0,
            vote: Vote::None,
            reply_count: 0,
            previews: Vec::new(),
            pictures: Vec::new(),
            emotes: Default::default(),
            mentions: Default::default(),
            links: Default::default(),
            folded: false,
            pin,
            author_liked: false,
            author_replied: false,
            commercial: false,
        };
        let mut rows = vec![make(1, Some(Pin::Owner)), make(2, Some(Pin::Platform)), make(3, None)];
        let mut cleared = Vec::new();
        clear_owner_pin(&mut rows, Id::new(3).unwrap(), true, &mut cleared);
        assert_eq!(cleared, [Id::new(1).unwrap()]);
        assert_eq!(rows[0].pin, None);
        assert_eq!(rows[1].pin, Some(Pin::Platform));

        rows[2].pin = Some(Pin::Owner);
        cleared.clear();
        clear_owner_pin(&mut rows, Id::new(3).unwrap(), false, &mut cleared);
        assert_eq!(cleared, [Id::new(3).unwrap()]);
        assert_eq!(rows[2].pin, None);
    }
}
