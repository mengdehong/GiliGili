use ui_core::network::{Priority, ReadExecutor};
use app_core::accounts::LoginTarget;
mod actions;
pub mod compose;
mod feed;
mod render;
mod snapshot;
pub use render::upload_title;
pub use snapshot::{has_emote_token, topic_ranges};
mod viewport;

use std::{
    collections::{HashMap, HashSet, VecDeque, hash_map::Entry},
    num::NonZeroU64,
    time::Duration,
};

use app_core::{
    Application, RequestError,
    accounts::{Purpose, Session},
    dynamics::{
        DetailTarget, DynamicId, FeedItem, FeedPage, Page, Person, Post, Reaction, Source, Topic,
        TopicDetail, TopicSort,
    },
    messages::ShareCard,
    snapshots,
};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, Global, ScrollAnchor, ScrollHandle, Subscription,
    Task, Window,
    base::input::{InputEvent, InputState},
    component::WindowExt,
};
use http::HeaderValue;
use url::Url;

use ui_core::{
    accounts::AccountChanges,
    feed::LocalBlocks,
    snapshot::{LoadMode, Read},
};
use ui_account::login_and_resume;
use ui_comments::CommentsView;
use ui_core::preferences::{
    BrowseWidth, CommentPrefs, DynamicsGrid, DynamicsPrefs, FeedWidth, InteractionPrefs, Settings,
};
use ui_kit::ui::{Palette, grid::CardGrid};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReadingPage {
    DynamicsFeed,
    DynamicDetail,
}

impl ReadingPage {
    const FEED_PADDING: f32 = DynamicsGrid::PADDING;

    pub fn default_width(self, viewport: f32, scale: f32) -> f32 {
        match self {
            Self::DynamicsFeed => DynamicsGrid::default_width(viewport, scale),
            Self::DynamicDetail => 720. * scale,
        }
    }

    pub fn grid(viewport: f32, width: f32, scale: f32) -> CardGrid {
        let grid = DynamicsGrid::fit(viewport, width, scale);
        CardGrid::fit(grid.inner, grid.gap, grid.columns)
    }

    pub fn preference(self, settings: &Settings) -> Option<BrowseWidth> {
        match self {
            Self::DynamicsFeed => settings.dynamics.feed_width,
            Self::DynamicDetail => settings.dynamics.detail_width,
        }
    }

    pub fn resized(self, settings: &Settings, width: Option<BrowseWidth>) -> Option<BrowseWidth> {
        if self == Self::DynamicsFeed && width.is_none() && self.preference(settings).is_none() {
            settings.dynamics.previous_feed_width
        } else {
            width
        }
    }

    pub fn save(self, settings: &mut Settings, preference: Option<BrowseWidth>) {
        match self {
            Self::DynamicsFeed => {
                let prefs = &mut settings.dynamics;
                prefs.previous_feed_width = if preference.is_none() {
                    prefs.feed_width
                } else {
                    None
                };
                prefs.feed_width = preference;
            }
            Self::DynamicDetail => settings.dynamics.detail_width = preference,
        }
    }
}

const PREPARED_POST_LIMIT: usize = 600;
const TOPIC_SEARCH_DELAY: Duration = Duration::from_millis(260);

use self::actions::{Panel, ReactionKind};
use self::compose::{ComposeMode, ResolveComposerChrome, ComposerEvent, ComposerView};
use self::feed::Feed;
use self::snapshot::{FeedRow, PostSnapshot};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub enum Screen {
    Feed,
    User(Person),
    Post(DetailTarget),
    Topics(String),
    Topic(Topic),
    FoldedTopic { topic: Topic, sort: Option<i32> },
}

#[derive(Clone)]
pub enum DynamicsEvent {
    Open(Screen),
    SelectFeed(FeedTab),
    CommentWidth(FeedWidth),
    SignIn,
    User(NonZeroU64),
    Live(NonZeroU64),
    Search(String),
    Link(Url),
    Playlist(ui_core::playback::ListPlayback),
    Share(ShareCard),
}

pub use ui_core::navigation::FeedTab;

#[derive(Clone)]
pub struct Writer {
    pub session: Session,
    pub cookie: HeaderValue,
}

impl Writer {
    fn uid(&self) -> NonZeroU64 {
        self.session.account().mid
    }

    fn csrf(&self) -> Result<&str, RequestError> {
        self.session
            .csrf()
            .ok_or_else(|| RequestError::Unavailable("当前登录缺少操作凭据，请重新登录。".into()))
    }
}

pub struct Reader {
    pub writer: Option<Writer>,
    guest_cookie: Option<HeaderValue>,
}

impl Reader {
    pub fn selected(api: &Application) -> Result<Self, RequestError> {
        let error = |reason| RequestError::Retryable(format!("无法读取动态账号。{reason}"));
        let (session, buvid) = api
            .read_account(Purpose::Main, app_core::accounts::AccountScope::IncludeGuest)
            .and_then(|account| account.require_saved("请重新登录主账号。"))
            .map_err(error)?;
        Ok(match session {
            Some(session) => Self {
                writer: Some(Writer {
                    cookie: session.cookie_header(buvid.as_ref()),
                    session,
                }),
                guest_cookie: None,
            },
            None => Self {
                writer: None,
                guest_cookie: app_core::accounts::account_cookie(None, buvid.as_ref()),
            },
        })
    }

    pub fn cookie(&self) -> Option<&HeaderValue> {
        self.writer
            .as_ref()
            .map(|writer| &writer.cookie)
            .or(self.guest_cookie.as_ref())
    }

    fn uid(&self) -> Option<NonZeroU64> {
        self.writer.as_ref().map(Writer::uid)
    }
}

struct PageError {
    error: RequestError,
    append: bool,
}

struct Paged<Rows> {
    rows: Rows,
    next: Option<String>,
    loaded: bool,
    request: Option<Task<()>>,
    error: Option<PageError>,
}

type Pages<T> = Paged<Vec<T>>;

impl<Rows: Default> Default for Paged<Rows> {
    fn default() -> Self {
        Self {
            rows: Rows::default(),
            next: None,
            loaded: false,
            request: None,
            error: None,
        }
    }
}

impl<Rows> Paged<Rows> {
    fn offset(&mut self, append: bool) -> Option<Option<String>> {
        if append && self.request.is_some() {
            return None;
        }
        let offset = if append { Some(self.next.clone()?) } else { None };
        self.error = None;
        self.request.take();
        Some(offset)
    }

    fn finish<T>(
        &mut self,
        result: Result<Page<T>, RequestError>,
        offset: Option<&str>,
    ) -> Option<Vec<T>> {
        self.request.take();
        match result {
            Ok(Page { items, next }) => {
                self.next = next.filter(|next| Some(next.as_str()) != offset);
                self.loaded = true;
                Some(items)
            }
            Err(error) => {
                self.error = Some(PageError { error, append: offset.is_some() });
                None
            }
        }
    }
}

impl<T> Paged<Vec<T>> {
    fn receive(&mut self, result: Result<Page<T>, RequestError>, offset: Option<&str>) {
        if let Some(items) = self.finish(result, offset) {
            if offset.is_none() {
                self.rows.clear();
            }
            self.rows.extend(items);
        }
    }
}

#[derive(Default)]
struct FeedRows {
    items: Vec<FeedRow>,
    positions: HashMap<DynamicId, usize>,
    prepared: VecDeque<DynamicId>,
}

impl FeedRows {
    fn len(&self) -> usize {
        self.items.len()
    }

    fn iter_from(&self, position: usize) -> impl Iterator<Item = (usize, &FeedRow)> {
        (position..).zip(&self.items[position..])
    }

    fn get(&self, position: usize) -> Option<&FeedRow> {
        self.items.get(position)
    }

    fn contains(&self, id: DynamicId) -> bool {
        self.positions.contains_key(&id)
    }

    fn post_mut(&mut self, id: DynamicId) -> Option<&mut PostSnapshot> {
        let position = *self.positions.get(&id)?;
        match &mut self.items[position] {
            FeedRow::Post(post) => Some(post),
            FeedRow::Folded(_) => unreachable!(),
        }
    }

    fn prepare(&mut self, position: usize) {
        let Some(FeedRow::Post(post)) = self.items.get_mut(position) else {
            return;
        };
        if !post.prepare() {
            return;
        }
        let id = post.id;
        if self.prepared.len() == PREPARED_POST_LIMIT
            && let Some(oldest) = self.prepared.pop_front()
            && let Some(post) = self.post_mut(oldest)
        {
            post.discard_prepared();
        }
        self.prepared.push_back(id);
    }

    fn extend(&mut self, items: Vec<FeedItem>) {
        for item in items {
            if let FeedItem::Post(post) = &item {
                let position = self.len();
                match self.positions.entry(post.id) {
                    Entry::Occupied(_) => continue,
                    Entry::Vacant(entry) => {
                        entry.insert(position);
                    }
                }
            }
            self.items.push(FeedRow::from(item));
        }
    }

    fn clear(&mut self) {
        self.items.clear();
        self.positions.clear();
        self.prepared.clear();
    }

    fn retain(&mut self, keep: impl FnMut(&FeedRow) -> bool) -> bool {
        let previous = self.len();
        self.items.retain(keep);
        if self.len() == previous {
            return false;
        }
        self.positions.clear();
        self.positions
            .extend(self.items.iter().enumerate().filter_map(|(position, row)| match row {
                FeedRow::Post(post) => Some((post.id, position)),
                FeedRow::Folded(_) => None,
            }));
        self.prepared.retain(|id| self.positions.contains_key(id));
        true
    }
}

struct Listing {
    pages: u64,
    source: Source,
    posts: Paged<FeedRows>,
    empty_pages: usize,
    sorts: Vec<TopicSort>,
    viewport: viewport::Viewport,
}

impl Listing {
    const EMPTY_PAGE_LIMIT: usize = 3;

    fn new(source: Source) -> Self {
        Self {
            source,
            pages: 0,
            posts: Paged::default(),
            empty_pages: 0,
            sorts: Vec::new(),
            viewport: viewport::Viewport::default(),
        }
    }

    fn receive(&mut self, result: Result<FeedPage, RequestError>, offset: Option<&str>) {
        let result = result.map(|page| {
            if !page.sorts.is_empty() {
                self.sorts = page.sorts;
            }
            if let Source::Topic { id, sort: None } = self.source
                && let Some(sort) = page.default_sort
            {
                self.source = Source::Topic { id, sort: Some(sort) };
            }
            Page { items: page.items, next: page.next }
        });
        let Some(items) = self.posts.finish(result, offset) else {
            return;
        };
        self.pages = if offset.is_none() { 1 } else { self.pages + 1 };
        if offset.is_none() {
            self.posts.rows.clear();
            self.viewport.invalidate();
        }
        let previous = self.posts.rows.len();
        self.posts.rows.extend(items);
        if matches!(
            self.source,
            Source::TextAndImage | Source::Forward | Source::Video | Source::User(_)
        ) {
            if offset.is_none() || self.pagination_paused() {
                self.empty_pages = 0;
            }
            if previous == self.posts.rows.len() {
                self.empty_pages += 1;
            } else {
                self.empty_pages = 0;
            }
        }
    }

    fn prefetch_cursor(&self) -> Option<&str> {
        if self.pagination_paused() || self.posts.request.is_some() || self.posts.error.is_some() {
            return None;
        }
        self.posts.next.as_deref()
    }

    fn pagination_paused(&self) -> bool {
        self.empty_pages >= Self::EMPTY_PAGE_LIMIT && self.posts.next.is_some()
    }

    fn sync(&mut self, allows: impl Fn(&Post) -> bool) {
        self.viewport.sync(&self.posts.rows, |row| match row {
            FeedRow::Post(post) => allows(post),
            FeedRow::Folded(_) => true,
        });
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum DiscussionTab {
    #[default]
    Comments,
    Reactions(ReactionKind),
}

#[derive(Default)]
struct Discussion {
    post: Option<DynamicId>,
    active: DiscussionTab,
    reaction_list: std::cell::OnceCell<gpui_kit::ListState>,
    reposts: Pages<Reaction>,
    likes: Pages<Reaction>,
}

impl Discussion {
    fn reactions(&self, kind: ReactionKind) -> &Pages<Reaction> {
        match kind {
            ReactionKind::Reposts => &self.reposts,
            ReactionKind::Likes => &self.likes,
        }
    }

    fn reactions_mut(&mut self, kind: ReactionKind) -> &mut Pages<Reaction> {
        match kind {
            ReactionKind::Reposts => &mut self.reposts,
            ReactionKind::Likes => &mut self.likes,
        }
    }
}

enum Body {
    Feed(Box<Feed>),
    User(Person, Listing),
    Topic {
        topic: Topic,
        details: Read<TopicDetail>,
        listing: Listing,
    },
    Folded(Topic, Listing),
    Post(DetailTarget, Read<PostSnapshot>, Discussion),
    Topics {
        query: Entity<InputState>,
        keyword: String,
        results: Read<Vec<Topic>>,
    },
}

impl Body {
    fn listing(&self) -> Option<&Listing> {
        match self {
            Self::Feed(feed) => Some(&feed.active.listing),
            Self::User(_, listing) | Self::Topic { listing, .. } | Self::Folded(_, listing) => {
                Some(listing)
            }
            _ => None,
        }
    }

    fn listing_mut(&mut self) -> Option<&mut Listing> {
        match self {
            Self::Feed(feed) => Some(&mut feed.active.listing),
            Self::User(_, listing) | Self::Topic { listing, .. } | Self::Folded(_, listing) => {
                Some(listing)
            }
            _ => None,
        }
    }

    fn for_each_listing(&mut self, mut visit: impl FnMut(&mut Listing)) {
        if let Self::Feed(feed) = self {
            for entry in feed.entries_mut() {
                visit(&mut entry.listing);
            }
        } else if let Some(listing) = self.listing_mut() {
            visit(listing);
        }
    }

    fn update_post(&mut self, id: DynamicId, mut update: impl FnMut(&mut PostSnapshot)) {
        if let Self::Post(_, Read::Ready(post), _) = self {
            if post.id == id {
                update(post);
            }
        } else {
            self.for_each_listing(|listing| {
                if let Some(post) = listing.posts.rows.post_mut(id) {
                    update(post);
                }
            });
        }
    }

    fn for_each_post(&mut self, mut visit: impl FnMut(&mut PostSnapshot)) {
        if let Self::Post(_, Read::Ready(post), _) = self {
            visit(post);
        } else {
            self.for_each_listing(|listing| {
                for row in &mut listing.posts.rows.items {
                    if let FeedRow::Post(post) = row {
                        visit(post);
                    }
                }
            });
        }
    }

    fn retain_posts(&mut self, mut keep: impl FnMut(&Post) -> bool) {
        self.for_each_listing(|listing| {
            if listing.posts.rows.retain(|row| match row {
                FeedRow::Post(post) => keep(post),
                FeedRow::Folded(_) => true,
            }) {
                listing.viewport.invalidate();
            }
        });
    }

    fn needs_initial_load(&self) -> bool {
        match self {
            Self::Post(_, post, _) => matches!(post, Read::Idle),
            Self::Topics { results, .. } => matches!(results, Read::Idle),
            Self::Topic { details, listing, .. } => {
                matches!(details, Read::Idle)
                    || (!listing.posts.loaded && listing.posts.request.is_none())
            }
            Self::User(_, listing) | Self::Folded(_, listing) => {
                !listing.posts.loaded && listing.posts.request.is_none()
            }
            Self::Feed(_) => false,
        }
    }

    fn needs_refresh(&self, content_revision: u64, latest_revision: u64) -> bool {
        !matches!(self, Self::Feed(_))
            && (self.needs_initial_load() || content_revision != latest_revision)
    }

    fn reset_inactive(&mut self) {
        match self {
            Self::Post(_, state, _) => *state = Read::Idle,
            Self::Topic { details, listing, .. } => {
                *details = Read::Idle;
                *listing = Listing::new(listing.source);
            }
            Self::Topics { results, .. } => *results = Read::Idle,
            Self::User(_, listing) | Self::Folded(_, listing) => {
                *listing = Listing::new(listing.source);
            }
            Self::Feed(_) => {}
        }
    }
}

#[derive(Clone, Copy, Default)]
struct DynamicsRevision(u64);

impl Global for DynamicsRevision {}

pub struct DynamicsView {
    space: Option<(FeedTab, String)>,
    body: Body,
    api: Application,
    reader: Result<Reader, RequestError>,
    account_revision: u64,
    content_revision: u64,
    composer: Option<(Entity<ComposerView>, Subscription)>,
    composer_chrome: ResolveComposerChrome,
    comments: Option<InlineComments>,
    panel: Option<Panel>,
    work: Option<Task<()>>,
    visibility_check: Option<Task<()>>,
    expanded: HashSet<DynamicId>,
    notice: Option<String>,
    scroll: ScrollHandle,
    panel_scroll: ScrollHandle,
    discussion_anchor: ScrollAnchor,
    palette: Palette,
    width: f32,
    column_width: Option<f32>,
    comment_width: FeedWidth,
    comment_resize: ui_kit::ui::width::WidthResize<()>,
    scale: f32,
    prefs: DynamicsPrefs,
    blocked_authors: BlockedAuthors,
    _block_events: [Subscription; 2],
    comment_prefs: CommentPrefs,
    interactions: InteractionPrefs,
}

struct InlineComments {
    post: DynamicId,
    view: Entity<CommentsView>,
    _count: Subscription,
}

#[derive(Default)]
struct BlockedAuthors {
    local: LocalBlocks,
    platform: ui_core::feed::PlatformBlocks,
}

fn allows_post(prefs: &DynamicsPrefs, blocked_authors: &BlockedAuthors, post: &Post) -> bool {
    prefs.filters.allows(post, &|id| {
        blocked_authors.local.contains(id) || blocked_authors.platform.contains(id)
    })
}

impl EventEmitter<DynamicsEvent> for DynamicsView {}

impl DynamicsView {
    pub fn new(
        screen: Screen,
        composer_chrome: ResolveComposerChrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let api = ui_core::services::application(cx);
        let reader = Reader::selected(&api);
        let body = match screen {
            Screen::Feed => Body::Feed(Box::new(Feed::new(
                FeedTab::default(),
                reader.as_ref().ok().and_then(Reader::uid),
            ))),
            Screen::User(person) => {
                let id = person.id;
                Body::User(person, Listing::new(Source::User(id)))
            }
            Screen::Post(target) => Body::Post(target, Read::Idle, Discussion::default()),
            Screen::Topics(text) => {
                let query = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("搜索动态话题…")
                        .default_value(text)
                });
                cx.subscribe(&query, |view, _, event, cx| match event {
                    InputEvent::Change => view.search_topics(TOPIC_SEARCH_DELAY, cx),
                    InputEvent::PressEnter { .. } => view.search_topics(Duration::ZERO, cx),
                    _ => {}
                })
                .detach();
                Body::Topics { query, keyword: String::new(), results: Read::Idle }
            }
            Screen::Topic(topic) => Body::Topic {
                listing: Listing::new(Source::Topic { id: topic.id, sort: None }),
                topic,
                details: Read::Idle,
            },
            Screen::FoldedTopic { topic, sort } => {
                let listing = Listing::new(Source::FoldedTopic { id: topic.id, sort });
                Body::Folded(topic, listing)
            }
        };
        cx.observe_global::<ui_core::feed::WatchLater>(|_, cx| cx.notify())
            .detach();
        let scroll = ScrollHandle::new();
        Self {
            body,
            space: None,
            api,
            reader,
            account_revision: AccountChanges::revision(cx, Purpose::Main),
            content_revision: Self::revision(cx),
            composer: None,
            composer_chrome,
            comments: None,
            panel: None,
            work: None,
            visibility_check: None,
            expanded: HashSet::new(),
            notice: None,
            discussion_anchor: ScrollAnchor::for_handle(scroll.clone()),
            scroll,
            panel_scroll: ScrollHandle::new(),
            palette: Palette::LIGHT,
            width: 800.,
            column_width: None,
            comment_width: FeedWidth::fixed(ui_core::preferences::DEFAULT_COMMENT_WIDTH),
            comment_resize: Default::default(),
            scale: 1.,
            prefs: DynamicsPrefs::default(),
            blocked_authors: BlockedAuthors {
                platform: ui_core::feed::PlatformBlocks::current(cx),
                local: LocalBlocks::current(cx),
            },
            _block_events: [
                cx.observe_global::<ui_core::feed::PlatformBlocks>(|view, cx| {
                    view.blocked_authors.platform = ui_core::feed::PlatformBlocks::current(cx);
                    view.body.for_each_listing(|listing| listing.viewport.invalidate());
                    cx.notify();
                }),
                cx.observe_global::<LocalBlocks>(|view, cx| {
                    let local = LocalBlocks::current(cx);
                    if view.blocked_authors.local != local {
                        view.blocked_authors.local = local;
                        view.body.for_each_listing(|listing| listing.viewport.invalidate());
                        cx.notify();
                    }
                }),
            ],
            comment_prefs: CommentPrefs::default(),
            interactions: InteractionPrefs::default(),
        }
    }

    #[cfg(feature = "memory-soak")]
    pub fn loaded_posts(&self) -> usize {
        self.body.listing().map_or(0, |listing| listing.posts.rows.len())
    }

    pub fn screen(&self, cx: &App) -> Screen {
        match &self.body {
            Body::Feed(_) => Screen::Feed,
            Body::User(person, _) => Screen::User(person.clone()),
            Body::Post(target, ..) => Screen::Post(*target),
            Body::Topics { query, .. } => Screen::Topics(query.read(cx).value().to_string()),
            Body::Topic { topic, .. } => Screen::Topic(topic.clone()),
            Body::Folded(topic, listing) => Screen::FoldedTopic {
                topic: topic.clone(),
                sort: match listing.source {
                    Source::FoldedTopic { sort, .. } => sort,
                    _ => unreachable!(),
                },
            },
        }
    }

    pub fn is_screen(&self, screen: &Screen) -> bool {
        match (&self.body, screen) {
            (Body::Feed(_), Screen::Feed) | (Body::Topics { .. }, Screen::Topics(_)) => true,
            (Body::Post(target, ..), Screen::Post(next)) => target == next,
            (Body::User(person, _), Screen::User(next)) => person.id == next.id,
            (Body::Topic { topic, .. }, Screen::Topic(next)) => topic.id == next.id,
            (Body::Folded(_, listing), Screen::FoldedTopic { topic, sort }) => {
                listing.source == Source::FoldedTopic { id: topic.id, sort: *sort }
            }
            _ => false,
        }
    }

    pub fn set_layout(
        &mut self,
        width: f32,
        column_width: Option<f32>,
        palette: Palette,
        settings: &Settings,
        cx: &mut Context<Self>,
    ) {
        let scale = settings.scale();
        if self.width == width
            && self.column_width == column_width
            && self.comment_width == settings.dynamic_comment_width
            && self.scale == scale
            && self.palette == palette
            && self.prefs == settings.dynamics
            && self.comment_prefs == settings.comments
            && self.interactions == settings.interactions
        {
            return;
        }
        if self.width != width
            || self.column_width != column_width
            || self.scale != scale
            || self.prefs != settings.dynamics
        {
            self.body.for_each_listing(|listing| listing.viewport.state.remeasure());
        }
        self.width = width;
        self.column_width = column_width;
        self.comment_width = settings.dynamic_comment_width;
        if self.scale != scale
            && let Body::Feed(feed) = &mut self.body
        {
            feed.followed_sizes.take();
        }
        self.scale = scale;
        self.palette = palette;
        if self.prefs.filters.hide_commercial != settings.dynamics.filters.hide_commercial
            || self.prefs.filters.keywords != settings.dynamics.filters.keywords
        {
            self.body.for_each_listing(|listing| listing.viewport.invalidate());
        }
        self.prefs = settings.dynamics.clone();
        self.comment_prefs = settings.comments.clone();
        self.interactions = settings.interactions;
        if let Some((editor, _)) = &self.composer {
            editor.update(cx, |editor, cx| editor.set_palette(palette, cx));
        }
        if !matches!(self.body, Body::Post(..))
            && let Some(comments) = &self.comments
        {
            comments.view.update(cx, |comments, cx| {
                comments.set_layout(
                    self.comments_width(),
                    palette,
                    &self.comment_prefs,
                    self.interactions,
                    cx,
                );
            });
        }
        cx.notify();
    }

    pub fn reading_resize(&self) -> Option<(ReadingPage, Option<ScrollHandle>)> {
        if self.composer.is_some() || self.panel.is_some() {
            return None;
        }
        match self.body {
            Body::Feed(_) if self.signed_in().is_some() => Some((ReadingPage::DynamicsFeed, None)),
            Body::Post(..) => Some((ReadingPage::DynamicDetail, Some(self.scroll.clone()))),
            _ => None,
        }
    }

    pub fn feed_scroll(&self) -> Option<&gpui_kit::ListState> {
        let Body::Feed(feed) = &self.body else { return None };
        self.can_refresh().then_some(&feed.active.listing.viewport.state)
    }

    fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll
    }

    fn revision(cx: &gpui_kit::App) -> u64 {
        cx.try_global::<DynamicsRevision>().map_or(0, |revision| revision.0)
    }

    fn mark_changed(&mut self, cx: &mut Context<Self>) {
        self.content_revision = Self::note_change(cx);
        if let Body::Feed(feed) = &mut self.body {
            feed.invalidate();
        }
    }

    pub fn note_change(cx: &mut gpui_kit::App) -> u64 {
        let revision = Self::revision(cx).wrapping_add(1);
        cx.set_global(DynamicsRevision(revision));
        revision
    }

    pub fn account_changed(&mut self, active: bool, cx: &mut Context<Self>) {
        let revision = AccountChanges::revision(cx, Purpose::Main);
        if self.account_revision == revision {
            return;
        }
        self.account_revision = revision;
        let previous = self.signed_in().map(Writer::uid);
        self.reader = Reader::selected(&ui_core::services::application(cx));
        let current = self.signed_in().map(Writer::uid);
        if let Some(comments) = &self.comments {
            comments.view.update(cx, |comments, cx| comments.activate(cx));
        }
        if current.is_some() && previous == current {
            cx.notify();
            return;
        }
        self.work.take();
        self.visibility_check.take();
        self.notice = None;
        self.comments = None;
        if let Body::Post(_, _, discussion) = &mut self.body {
            *discussion = Discussion::default();
        }
        self.close_panel();
        if self.composer.as_ref().is_some_and(|(editor, _)| {
            let editor = editor.read(cx);
            Some(editor.owner()) != current && !editor.is_submitting()
        }) {
            self.composer.take();
        }
        if let Body::Feed(feed) = &mut self.body {
            feed.set_owner(current);
            if active {
                self.resume_feed(cx);
            }
            cx.notify();
            return;
        }
        if active {
            self.refresh(cx);
        } else {
            self.expanded.clear();
            self.body.reset_inactive();
            cx.notify();
        }
    }

    fn allows_post(&self, post: &Post) -> bool {
        allows_post(&self.prefs, &self.blocked_authors, post)
    }

    pub fn feed_anchor(&self) -> Option<(DynamicId, f32)> {
        let Body::Feed(feed) = &self.body else { return None };
        feed.active.listing.viewport.anchor()
    }

    pub fn resume_tab(&mut self, tab: FeedTab, anchor: Option<(DynamicId, f32)>) {
        self.change_feed_tab(tab);
        if let Body::Feed(feed) = &mut self.body {
            feed.active.listing.viewport.resume = anchor;
        }
    }

    pub fn enter(&mut self, target: Option<FeedTab>, cx: &mut Context<Self>) {
        if let Some(tab) = target
            && self.feed_tab() != Some(tab)
        {
            self.change_feed_tab(tab);
        }
        self.activate(cx);
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        if self.account_revision != AccountChanges::revision(cx, Purpose::Main) {
            self.account_changed(false, cx);
        }
        if matches!(self.body, Body::Feed(_)) {
            self.resume_feed(cx);
            return;
        }
        if self.body.needs_refresh(self.content_revision, Self::revision(cx)) {
            self.refresh(cx);
        }
    }

    fn visible_comments(&self) -> Option<&InlineComments> {
        match &self.body {
            Body::Post(_, Read::Ready(_), discussion)
                if discussion.active == DiscussionTab::Comments =>
            {
                self.comments.as_ref()
            }
            Body::Post(..) => None,
            _ => self.comments.as_ref(),
        }
    }

    pub fn has_overlay(&self) -> bool {
        self.composer.is_some() || self.panel.is_some()
    }

    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.comment_resize.pressed() {
            self.comment_resize.cancel();
            cx.notify();
            return true;
        }
        if let Some((editor, _)) = &self.composer {
            if !editor.read(cx).is_submitting() {
                self.composer.take();
                cx.notify();
            }
            return true;
        }
        if self.panel.is_some() {
            if self.work.is_none() {
                self.close_panel();
                cx.notify();
            }
            return true;
        }
        if let Some(comments) = self.visible_comments() {
            if comments.view.update(cx, |view, cx| view.dismiss_panel(window, cx)) {
                cx.notify();
                return true;
            }
            if !matches!(self.body, Body::Post(..)) {
                self.comments = None;
                cx.notify();
                return true;
            }
        }
        self.dismiss_refresh_error(cx)
    }

    fn sign_in_and_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match LoginTarget::selected(&ui_core::services::application(cx), Purpose::Main) {
            Ok(target) => login_and_resume(target, window, cx, |view, _, cx| {
                view.account_changed(false, cx);
                view.refresh(cx);
            }),
            Err(_) => cx.emit(DynamicsEvent::SignIn),
        }
    }

    fn cookie(&self) -> Option<HeaderValue> {
        self.reader.as_ref().ok().and_then(Reader::cookie).cloned()
    }

    fn signed_in(&self) -> Option<&Writer> {
        self.reader.as_ref().ok()?.writer.as_ref()
    }

    fn writer(&self, cx: &mut Context<Self>) -> Option<Writer> {
        let Some(writer) = self.signed_in() else {
            cx.emit(DynamicsEvent::SignIn);
            return None;
        };
        Some(writer.clone())
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if matches!(self.body, Body::Feed(_)) {
            self.refresh_feed(cx);
            return;
        }
        self.content_revision = Self::revision(cx);
        let api = self.api.clone();
        let cookie = self.cookie();
        self.expanded.clear();
        match &mut self.body {
            Body::Post(target, state, discussion) => {
                let target = *target;
                discussion.likes = Pages::default();
                discussion.reposts = Pages::default();
                let task = cx.spawn(async move |view, cx| {
                    let result = cx
                        .background_executor()
                        .spawn_read(Priority::Interactive, async move {
                            api.dynamic_feed().dynamic_detail(target, cookie.as_ref()).map(Box::new)
                        })
                        .await;
                    let _ = view.update(cx, |view, cx| {
                        if let Body::Post(_, state, discussion) = &mut view.body {
                            if let Ok(post) = &result
                                && discussion.post != Some(post.id)
                            {
                                *discussion =
                                    Discussion { post: Some(post.id), ..Discussion::default() };
                            }
                            *state = result.map(|post| PostSnapshot::from(*post)).into();
                            let active = discussion.active;
                            view.select_discussion(active, cx);
                        }
                        cx.notify();
                    });
                });
                *state = Read::Loading { _task: task };
            }
            Body::Topic { topic, details, .. } => {
                let id = topic.id;
                let task = cx.spawn(async move |view, cx| {
                    let result = cx
                        .background_executor()
                        .spawn_read(Priority::Interactive, async move {
                            api.dynamic_feed().dynamic_topic(id, cookie.as_ref())
                        })
                        .await;
                    let _ = view.update(cx, |view, cx| {
                        if let Body::Topic { topic, details, .. } = &mut view.body {
                            if let Ok(detail) = &result {
                                *topic = detail.topic.clone();
                            }
                            *details = result.into();
                        }
                        cx.notify();
                    });
                });
                *details = Read::Loading { _task: task };
                self.load_feed(false, cx);
            }
            Body::Topics { .. } => self.search_topics(Duration::ZERO, cx),
            Body::Feed(_) | Body::User(..) | Body::Folded(..) => self.load_feed(false, cx),
        }
        cx.notify();
    }

    fn load_feed(&mut self, append: bool, cx: &mut Context<Self>) {
        if let Body::Feed(feed) = &self.body {
            if !append {
                self.refresh_feed(cx);
                return;
            }
            if self.signed_in().is_none() || feed.active.loading_head() {
                return;
            }
        }
        let api = self.api.clone();
        let cookie = self.cookie();
        let space = match (&self.body, &self.space) {
            (Body::User(person, listing), Some((_, keyword))) => {
                Some((person.id, keyword.clone(), if append { listing.pages + 1 } else { 1 }))
            }
            _ => None,
        };
        let viewer = self.reader.as_ref().ok().and_then(Reader::uid);
        let Some(listing) = self.body.listing_mut() else {
            return;
        };
        let Some(offset) = listing.posts.offset(append) else {
            return;
        };
        if !append {
            listing.viewport.reset();
        }
        let source = listing.source;
        let cursor = offset.clone();
        listing.posts.request = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move {
                    if let Some((uid, keyword, page)) = space {
                        let client = api.space_client()?;
                        if client.uid() != viewer {
                            return Err(RequestError::Unavailable(
                                "主账号已切换，请重新打开用户空间。".into(),
                            ));
                        }
                        return client.dynamic_posts(uid, &keyword, page, cursor.as_deref(), source);
                    }
                    api.dynamic_feed()
                        .dynamic_feed(source, cursor.as_deref(), cookie.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                let listing = match &mut view.body {
                    Body::Feed(feed) => feed.entry_mut(source).map(|entry| &mut entry.listing),
                    body => body.listing_mut(),
                };
                if let Some(listing) = listing {
                    listing.receive(result, offset.as_deref());
                }
                cx.notify();
            });
        }));
        if !append {
            self.scroll.set_offset(Default::default());
        }
        cx.notify();
    }

    pub fn space_keyword(&self) -> &str {
        self.space.as_ref().map_or("", |(_, keyword)| keyword.as_str())
    }

    pub fn space_filter(&self) -> Option<FeedTab> {
        self.space.as_ref().map(|(tab, _)| *tab)
    }

    pub fn set_space_filter(&mut self, tab: FeedTab, keyword: String, cx: &mut Context<Self>) {
        let Body::User(person, listing) = &mut self.body else {
            return;
        };
        self.space = Some((tab, keyword));
        *listing = Listing::new(if tab == FeedTab::All {
            Source::User(person.id)
        } else {
            tab.source()
        });
        self.comments = None;
        self.refresh(cx);
    }

    pub fn feed_tab(&self) -> Option<FeedTab> {
        match &self.body {
            Body::Feed(feed) => Some(feed.tab),
            _ => None,
        }
    }

    pub fn select_feed_tab(&mut self, tab: FeedTab, cx: &mut Context<Self>) {
        if self.change_feed_tab(tab) {
            self.resume_feed(cx);
        }
        cx.notify();
    }

    fn change_feed_tab(&mut self, tab: FeedTab) -> bool {
        self.apply_feed_selection(|feed| feed.select_tab(tab))
    }

    fn choose_followed_author(&mut self, id: Option<NonZeroU64>, cx: &mut Context<Self>) {
        if self.apply_feed_selection(|feed| feed.select_followed_author(id)) {
            self.resume_feed(cx);
        }
        cx.notify();
    }

    fn apply_feed_selection(&mut self, select: impl FnOnce(&mut Feed) -> bool) -> bool {
        if let Body::Feed(feed) = &mut self.body
            && select(feed)
        {
            self.expanded.clear();
            self.comments = None;
            return true;
        }
        false
    }

    fn choose_sort(&mut self, sort: i32, cx: &mut Context<Self>) {
        if let Body::Topic { listing, topic, .. } = &mut self.body {
            let source = Source::Topic { id: topic.id, sort: Some(sort) };
            if listing.source != source {
                listing.source = source;
                listing.posts = Paged::default();
                listing.viewport.reset();
                self.load_feed(false, cx);
            }
        }
    }

    fn load_followed(&mut self, append: bool, cx: &mut Context<Self>) {
        if append {
            self.request_followed(true, false, cx);
        } else {
            self.open_followed(LoadMode::Refresh, cx);
        }
    }

    fn open_followed(&mut self, mode: LoadMode, cx: &mut Context<Self>) {
        let Body::Feed(feed) = &mut self.body else {
            return;
        };
        let (hydrated, fetch) = feed.begin_followed(mode, self.api.snapshots());
        if hydrated {
            cx.notify();
        }
        if fetch {
            let silent = mode == LoadMode::Open && feed.followed.loaded;
            self.request_followed(false, silent, cx);
        }
    }

    fn request_followed(&mut self, append: bool, silent: bool, cx: &mut Context<Self>) {
        let Some(writer) = self.signed_in() else {
            return;
        };
        let uid = writer.uid();
        let cookie = writer.cookie.clone();
        let api = self.api.clone();
        let revision = api.snapshots().revision();
        if let Body::Feed(feed) = &mut self.body
            && feed.shows_followed()
            && let Some(offset) = if silent {
                Some(None)
            } else {
                feed.followed.offset(append)
            }
        {
            if !append && !silent {
                feed.followed_refresh = None;
            }
            let cursor = offset.clone();
            let task = cx.spawn(async move |view, cx| {
                let request = api.clone();
                let result = cx
                    .background_executor()
                    .spawn_read(Priority::page(silent), async move {
                        let page = request
                            .dynamic_feed()
                            .dynamic_followed(cursor.as_deref(), Some(&cookie))?;
                        let rooms = if cursor.is_none() {
                            app_core::live_browse::followed_rooms(|number| {
                                request
                                    .live_directory()
                                    .live_following(number, &cookie)
                                    .inspect_err(|error| {
                                        eprintln!("动态页关注直播加载失败：{}", error.diagnostic());
                                    })
                                    .ok()
                            })
                        } else {
                            Vec::new()
                        };
                        Ok((page, rooms))
                    })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    if view.account_revision != AccountChanges::revision(cx, Purpose::Main) {
                        view.account_changed(false, cx);
                    }
                    if view.signed_in().map(Writer::uid) != Some(uid) {
                        return;
                    }
                    let Body::Feed(feed) = &mut view.body else {
                        return;
                    };
                    let result = result.map(|(mut page, rooms)| {
                        if offset.is_none() {
                            if Reader::selected(&api).is_ok_and(|reader| reader.uid() == Some(uid)) {
                                snapshots::followed_authors(uid).write_at(
                                    api.snapshots(),
                                    revision,
                                    &page,
                                );
                            }
                            ui_core::dynamics::merge_followed(&mut page.items, &rooms);
                        }
                        page
                    });
                    if silent {
                        feed.followed_refresh = None;
                        if result.is_ok_and(|page| feed.replace_followed_head(page)) {
                            cx.notify();
                        }
                    } else {
                        feed.receive_followed(result, offset.as_deref());
                        cx.notify();
                    }
                });
            });
            if silent {
                feed.followed_refresh = Some(task);
            } else {
                feed.followed.request = Some(task);
                cx.notify();
            }
        }
    }

    fn search_topics(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let Body::Topics { query, keyword, .. } = &mut self.body else {
            return;
        };
        let phrase = query.read(cx).value().trim().to_owned();
        if !delay.is_zero() && phrase == *keyword {
            return;
        }
        *keyword = phrase.clone();
        self.scroll.set_offset(Default::default());
        let api = self.api.clone();
        let cookie = self.cookie();
        let task = cx.spawn(async move |view, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let result = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move {
                    api.dynamic_feed()
                        .dynamic_topics((!phrase.is_empty()).then_some(phrase.as_str()), cookie.as_ref())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Body::Topics { results, .. } = &mut view.body {
                    *results = result.into();
                }
                cx.notify();
            });
        });
        if let Body::Topics { results, .. } = &mut self.body {
            *results = Read::Loading { _task: task };
        }
        cx.notify();
    }

    fn own_posts(&self, cx: &mut Context<Self>) {
        if let Some(writer) = self.writer(cx) {
            let account = writer.session.account();
            cx.emit(DynamicsEvent::Open(Screen::User(Person {
                id: account.mid,
                name: account.name.clone(),
                avatar: None,
            })));
        }
    }

    fn open_edit(&mut self, post: &Post, window: &mut Window, cx: &mut Context<Self>) {
        if self.work.is_some() {
            return;
        }
        let Some(writer) = self.writer(cx) else {
            return;
        };
        if post.author.as_ref().is_none_or(|author| author.id != writer.uid()) {
            return;
        }
        let id = post.id;
        let api = self.api.clone();
        self.notice = Some("正在读取动态原文…".into());
        self.work = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Interactive, async move {
                    api.dynamic_feed()
                        .dynamic_detail(DetailTarget::Dynamic(id), Some(&writer.cookie))
                })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.work.take();
                match result {
                    Ok(post) if !post.full_text_in_opus => {
                        view.notice = None;
                        view.open_editor(ComposeMode::Edit(Box::new(post)), window, cx);
                    }
                    Ok(_) => view.notice = Some("暂时无法读取完整正文，编辑未打开。".into()),
                    Err(error) => view.notice = Some(error.to_string()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn open_editor(&mut self, mode: ComposeMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer.is_some() || self.work.is_some() {
            return;
        }
        let Some(writer) = self.signed_in().cloned() else {
            match LoginTarget::selected(&ui_core::services::application(cx), Purpose::Main) {
                Ok(target) => login_and_resume(target, window, cx, move |view, window, cx| {
                    view.open_editor(mode, window, cx);
                }),
                Err(error) => {
                    self.notice = Some(error);
                    cx.notify();
                }
            }
            return;
        };
        let repost = matches!(mode, ComposeMode::Repost(_));
        let editor = cx.new(|cx| {
            ComposerView::new(
                mode,
                self.api.clone(),
                writer,
                Some(self.interactions.check_visibility),
                self.composer_chrome,
                window,
                cx,
            )
        });
        editor.update(cx, |editor, cx| editor.set_palette(self.palette, cx));
        let events =
            cx.subscribe_in(&editor, window, move |view, _, event: &ComposerEvent, window, cx| {
                view.composer.take();
                match event {
                    ComposerEvent::Cancel => {}
                    ComposerEvent::Published { id, check_public, warning } => {
                        view.notice = warning.clone().or_else(|| {
                            (id.is_none() && *check_public).then(|| {
                                "动态已提交。哔哩哔哩未返回编号，暂时无法自动检查可见性。".into()
                            })
                        });
                        if view.notice.is_none() {
                            window.push_notification(
                                if repost {
                                    "已转发到动态"
                                } else {
                                    "已提交动态"
                                },
                                cx,
                            );
                        }
                        view.mark_changed(cx);
                        view.refresh(cx);
                        if let Some(id) = id
                            && *check_public
                        {
                            view.check_visibility(*id, Duration::from_secs(5), cx);
                        }
                    }
                    ComposerEvent::Edited => {
                        view.notice = None;
                        window.push_notification("已更新动态", cx);
                        view.mark_changed(cx);
                        view.refresh(cx);
                    }
                }
                cx.notify();
            });
        self.composer = Some((editor, events));
        cx.notify();
    }

    fn check_visibility(&mut self, id: DynamicId, delay: Duration, cx: &mut Context<Self>) {
        let api = self.api.clone();
        if delay.is_zero() {
            self.notice = Some("正在检查动态在游客模式下是否可见…".into());
        }
        self.visibility_check = Some(cx.spawn(async move |view, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let result = cx
                .background_executor()
                .spawn_read(Priority::Background, async move {
                    api.dynamic_feed().check_dynamic_visibility(id)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.visibility_check.take();
                view.notice = Some(match result {
                    Ok(true) => "游客模式下可查看此动态。".into(),
                    Ok(false) => "游客模式下无法查看此动态。".into(),
                    Err(error) => format!("无法确认动态可见性。{error}"),
                });
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn update_post(&mut self, id: DynamicId, mut update: impl FnMut(&mut PostSnapshot)) {
        self.body.update_post(id, &mut update);
        if let Some(Panel::Folded(Read::Ready(posts))) = &mut self.panel {
            for post in posts {
                if post.id == id {
                    update(post);
                }
            }
        }
    }

    fn retain_posts(&mut self, mut keep: impl FnMut(&Post) -> bool) {
        self.body.retain_posts(&mut keep);
        if let Some(Panel::Folded(Read::Ready(posts))) = &mut self.panel {
            posts.retain(|post| keep(post));
        }
    }

    fn close_panel(&mut self) {
        if matches!(self.panel.take(), Some(Panel::Folded(_))) && !matches!(self.body, Body::Post(..)) {
            self.comments = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn inactive_dynamics_body_resets_read_and_listing_on_account_change() {
        struct DropFlag(Arc<AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let app = gpui_kit::TestAppContext::build(gpui_kit::TestDispatcher::new(0), None);
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = DropFlag(cancelled.clone());
        let task = app.background_spawn(async move {
            let _keep = flag;
            std::future::pending::<()>().await;
        });
        let mut body = Body::Post(
            DetailTarget::Dynamic(DynamicId(NonZeroU64::MIN)),
            Read::Loading { _task: task },
            Discussion::default(),
        );
        assert!(!cancelled.load(Ordering::SeqCst));
        body.reset_inactive();
        app.run_until_parked();
        assert!(cancelled.load(Ordering::SeqCst));
        assert!(matches!(body, Body::Post(_, Read::Idle, _)));

        let mut topic_body = Body::Topic {
            topic: Topic { id: NonZeroU64::MIN, name: "t".into() },
            details: Read::Failed(RequestError::Unavailable("stale".into())),
            listing: Listing::new(Source::Topic { id: NonZeroU64::MIN, sort: None }),
        };
        if let Some(listing) = topic_body.listing_mut() {
            listing.posts.loaded = true;
            listing.posts.request = Some(Task::ready(()));
        }
        topic_body.reset_inactive();
        match topic_body {
            Body::Topic { details, listing, .. } => {
                assert!(matches!(details, Read::Idle));
                assert!(!listing.posts.loaded);
                assert!(listing.posts.request.is_none());
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn non_feed_screens_need_refresh_when_idle_stale_or_reset_after_account_sync() {
        let mut app = gpui_kit::TestAppContext::build(gpui_kit::TestDispatcher::new(0), None);
        let cx = app.add_empty_window();
        cx.update(|window, cx| {
            let initial_revision = DynamicsView::revision(cx);

            let idle_post = Body::Post(
                DetailTarget::Dynamic(DynamicId(NonZeroU64::MIN)),
                Read::Idle,
                Discussion::default(),
            );
            assert!(idle_post.needs_refresh(initial_revision, initial_revision));

            let loaded_post = Body::Post(
                DetailTarget::Dynamic(DynamicId(NonZeroU64::MIN)),
                Read::Failed(RequestError::Unavailable("loaded".into())),
                Discussion::default(),
            );
            assert!(!loaded_post.needs_refresh(initial_revision, initial_revision));

            let bumped = DynamicsView::note_change(cx);
            assert!(loaded_post.needs_refresh(initial_revision, bumped));
            assert!(!loaded_post.needs_refresh(bumped, bumped));

            let query = cx.new(|cx| InputState::new(window, cx));
            let mut topics = Body::Topics { query, keyword: String::new(), results: Read::Idle };
            assert!(topics.needs_refresh(bumped, bumped));
            if let Body::Topics { results, .. } = &mut topics {
                *results = Read::Ready(Vec::new());
            }
            assert!(!topics.needs_refresh(bumped, bumped));
            topics.reset_inactive();
            assert!(topics.needs_refresh(bumped, bumped));

            let mut user = Body::User(
                Person {
                    id: NonZeroU64::MIN,
                    name: "u".into(),
                    avatar: None,
                },
                Listing::new(Source::User(NonZeroU64::MIN)),
            );
            assert!(user.needs_refresh(bumped, bumped));
            if let Some(listing) = user.listing_mut() {
                listing.posts.loaded = true;
            }
            assert!(!user.needs_refresh(bumped, bumped));
            let next = DynamicsView::note_change(cx);
            assert!(user.needs_refresh(bumped, next));
            user.reset_inactive();
            assert!(user.needs_refresh(next, next));

            let mut topic = Body::Topic {
                topic: Topic { id: NonZeroU64::MIN, name: "t".into() },
                details: Read::Idle,
                listing: Listing::new(Source::Topic { id: NonZeroU64::MIN, sort: None }),
            };
            assert!(topic.needs_refresh(next, next));
            if let Body::Topic { details, listing, .. } = &mut topic {
                *details = Read::Failed(RequestError::Unavailable("x".into()));
                listing.posts.loaded = true;
            }
            assert!(!topic.needs_refresh(next, next));
            topic.reset_inactive();
            assert!(topic.needs_refresh(next, next));
        });
    }
}
