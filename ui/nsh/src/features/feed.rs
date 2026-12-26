mod actions;
mod anime;
mod areas;
mod card;
mod channels;
mod confirm;
mod creator;
mod filters;
mod following;
mod grid_width;
mod history;
mod incoming;
mod keyboard;
mod large_screen;
mod library;
#[cfg(test)]
mod listen_test;
mod mine;
mod navigation;
mod notifications;
mod phone;
mod phone_tabs;
mod travel;
use navigation::Chrome;
pub(super) use navigation::PageRail;
mod playlist;
mod relations;
mod social;
mod social_card;

use std::{
    collections::{HashSet, VecDeque},
    rc::Rc,
};

use app_core::{feed::preferences::FeedPrefs, snapshots::SnapshotLoad};
use mobile_client::catalog::{self, Browse, Card, Channel, Cursor, Home, Target};
use mobile_client::preferences::CardDensity;
use mobile_client::snapshots;
use nsh_core::element::ImageSrc;

use super::*;
use crate::{
    kit::media::TileMetrics,
    kit::paging::TailState,
    kit::tabs::{ScrollableTabs, Swipe, swipe_from},
    layouts::feed::Geometry,
    policy::UiContext,
    tokens::{self, TypeScale},
};

const MAX_CARDS: usize = 4096;
const LIVE_TOOL: usize = Home::ALL.len();
const SEARCH_TOOL: usize = LIVE_TOOL + 1;
const AREAS_TOOL: usize = SEARCH_TOOL + 5;
const REFRESH_TOOL: usize = SEARCH_TOOL + 1;
const FORWARD_TOOL: usize = SEARCH_TOOL + 6;
const GLOBAL_TOOL: usize = SEARCH_TOOL + 7;
const BACK_TOOL: usize = SEARCH_TOOL + 2;
const MEDIA_TOOL: usize = SEARCH_TOOL + 8;
const FIND_TOOL: usize = SEARCH_TOOL + 3;
const RECORD_TOOL: usize = SEARCH_TOOL + 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sheet {
    Library,
    FavoriteFolder(Option<std::num::NonZeroU64>),
    FavoriteNote(usize),
    FavoriteBatch,
    Space,
    Unfollow(std::num::NonZeroU64),
    Social,
    Post(usize),
    Find,
    Channels(channels::Directory),
    Section(usize),
    Playlist(Option<usize>),
    Card(usize),
    MineCard(mine::Rail, usize),
    Shortcuts,
    Filters(Option<usize>),
    Areas,
    Downloads,
    Account,
    AccountFor(app_core::accounts::Purpose),
    Notifications,
    Chat(std::num::NonZeroU64),
    Settings,
    Feed,
    Recording,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Rail(Primary),
    Mine(mine::Entry),
    Tool(usize),
    Filter(usize),
    Directory(usize),
    NewFolder,
    Section(usize),
    Popular(usize),
    Author(usize),
    Topics,
    Related(bool),
    Anime(anime::Entry),
    Card(usize),
}

#[derive(Clone, Default)]
struct Rows {
    bios: mobile_client::search::Bios,
    favorite_ids: mobile_client::library::ResourceIds,
    favorite_overlap_until: Option<std::num::NonZeroU32>,
    issue: Option<app_core::feed::WeeklyIssue>,
    order: Option<mobile_client::social::Order>,
    documents: mobile_client::article::PostCache,
    items: Vec<Rc<Card>>,
    related: Option<Rc<Card>>,
    header_focus: Option<Focus>,
    keys: HashSet<String>,
    tail: TailState<Cursor>,
}

impl Rows {
    fn collect_related(&mut self) {
        if self.items.len() > 1
            && let Some(i) = self
                .items
                .iter()
                .position(|item| matches!(item.target, Target::Creator(_)))
        {
            self.related = Some(self.items.remove(i));
        }
    }
    fn append(&mut self, page: catalog::Page) {
        let before = self.items.len();
        let empty = page.items.is_empty();
        for mut card in page.items {
            if self.items.len() == MAX_CARDS {
                break;
            }
            if self.keys.insert(card.target.key()) {
                if let Some(document) = card.document.take() {
                    self.documents.insert(document);
                }
                self.items.push(Rc::new(card));
            }
        }
        let added = self.items.len() > before;
        let overlapping = match (&page.next, self.favorite_overlap_until) {
            (Some(Cursor::Library(cursor)), Some(until))
                if cursor.favorite_page().is_some_and(|next| next <= until) =>
            {
                if cursor.favorite_page() == Some(until) {
                    self.favorite_overlap_until = None;
                }
                true
            }
            _ => {
                self.favorite_overlap_until = None;
                false
            }
        };
        // A page can be entirely filtered. Keep its cursor, but never let
        // layout repeatedly issue reads in search of a visible entry.
        let paused = !added
            && !overlapping
            && self.items.len() < MAX_CARDS
            && (matches!(page.next, Some(Cursor::Social(_) | Cursor::Uploads(_)))
                || (empty
                    && matches!(
                        page.next,
                        Some(Cursor::Recommendation(_) | Cursor::Page(_) | Cursor::Library(_))
                    )))
            && page.next.as_ref() != self.tail.cursor();
        let next = page
            .next
            .filter(|_| (added || paused || overlapping) && self.items.len() < MAX_CARDS);
        self.tail.finish_append(next, paused);
    }

    fn prepend_recommendations(&mut self, page: catalog::Page) {
        let older = std::mem::take(self).items;
        self.append(page);
        for card in older {
            if self.items.len() >= app_core::feed::MAX_FEED_CARDS {
                break;
            }
            if self.keys.insert(card.target.key()) {
                self.items.push(card);
            }
        }
    }
}

struct Origin {
    grid: SavedTab,
    video: Option<detail::ReturnPath>,
}

#[derive(Clone)]
struct SavedTab {
    identity: Option<app_core::accounts::Identity>,
    route: Browse,
    rows: Rows,
    geometry: Geometry,
    anchor: usize,
    first: usize,
    offset: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Feed(Home),
    Live,
}

const PHONE_TABS: [Tab; 5] = [
    Tab::Live,
    Tab::Feed(Home::Recommended),
    Tab::Feed(Home::Popular),
    Tab::Feed(Home::Anime),
    Tab::Feed(Home::Film),
];
const CHARTS: [Home; 3] = [Home::Ranking, Home::Weekly, Home::Classics];

fn chart(route: &Browse) -> bool {
    route.tab().is_some_and(|tab| CHARTS.contains(&tab))
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Self::Live => "直播",
            Self::Feed(home) => home.label(),
        }
    }

    fn primary(self) -> Self {
        match self {
            Self::Feed(home) if CHARTS.contains(&home) => Self::Feed(Home::Popular),
            _ => self,
        }
    }

    fn of(route: &Browse) -> Option<Self> {
        match route {
            Browse::Live(..) => Some(Self::Live),
            _ => route.tab().map(Self::Feed),
        }
    }

    fn root(self) -> Browse {
        match self {
            Self::Feed(tab) => Browse::Home(tab),
            Self::Live => Browse::Live(mobile_client::live::Browse::Hot, "热门".into()),
        }
    }
}

impl Default for Tab {
    fn default() -> Self {
        Self::Feed(Home::default())
    }
}

#[derive(Default)]
struct Tabs {
    active: Tab,
    last_feed: Home,
    social: Option<mobile_client::social::Filter>,
    saved: VecDeque<SavedTab>,
    workspaces: [Option<SavedTab>; 3],
}

impl Tabs {
    fn workspace(route: &Browse) -> Option<usize> {
        Some(match route.tab()? {
            Home::Anime => 1,
            Home::Film => 2,
            _ => 0,
        })
    }

    fn retain(&mut self, keep: impl Fn(&Browse) -> bool) {
        self.saved.retain(|entry| keep(&entry.route));
        for slot in &mut self.workspaces {
            if slot.as_ref().is_some_and(|entry| !keep(&entry.route)) {
                *slot = None;
            }
        }
    }

    fn restore_section(&self, item: Primary, home: Home) -> Browse {
        let root = Browse::Home(item.section().unwrap_or(home));
        Self::workspace(&root)
            .and_then(|index| self.workspaces[index].as_ref())
            .map(|page| page.route.clone())
            .unwrap_or(root)
    }

    fn enter(&mut self, route: &Browse, family: UiFamily) -> Option<SavedTab> {
        if family == UiFamily::Phone {
            return self.take(route);
        }
        let index = Self::workspace(route)?;
        let saved = self.workspaces[index].take();
        if index != 0 {
            return saved.filter(|page| page.route == *route && !page.rows.items.is_empty());
        }
        let prior = self.take(route);
        if let Some(page) = saved {
            if page.route.tab() != route.tab() {
                self.stash(page);
            } else if page.route == *route && !page.rows.items.is_empty() {
                return Some(page);
            }
        }
        prior
    }

    fn stash(&mut self, entry: SavedTab) {
        self.saved.retain(|page| page.route != entry.route);
        if entry.rows.items.is_empty() {
            return;
        }
        self.saved.push_front(entry);
        let mut cards = 0;
        let keep = self
            .saved
            .iter()
            .take(3)
            .take_while(|page| {
                cards += page.rows.items.len();
                cards <= MAX_CARDS
            })
            .count();
        self.saved.truncate(keep);
    }

    fn last(&self, tab: Tab) -> Browse {
        self.saved
            .iter()
            .find(|entry| Tab::of(&entry.route) == Some(tab))
            .map_or_else(|| tab.root(), |entry| entry.route.clone())
    }

    fn take(&mut self, route: &Browse) -> Option<SavedTab> {
        if let Some(tab) = Tab::of(route) {
            self.active = tab;
        }
        if let Some(Tab::Feed(home)) = Tab::of(route) {
            self.last_feed = home;
        }
        let index = self.saved.iter().position(|entry| entry.route == *route)?;
        self.saved.remove(index)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Open,
    Refresh,
    More,
}

#[derive(Clone, PartialEq, Eq)]
enum FeedLoad {
    Idle,
    Loading {
        mode: Load,
        refreshing: bool,
    },
    Failed {
        mode: Load,
        message: String,
        needs_sign_in: bool,
    },
}

impl FeedLoad {
    fn is_loading(&self) -> bool {
        matches!(self, Self::Loading { .. })
    }

    fn is_refreshing(&self) -> bool {
        matches!(
            self,
            Self::Loading {
                refreshing: true,
                ..
            }
        )
    }

    fn is_loading_more(&self) -> bool {
        matches!(
            self,
            Self::Loading {
                mode: Load::More,
                ..
            }
        )
    }

    fn error(&self) -> Option<&str> {
        match self {
            Self::Failed { message, .. } => Some(message.as_str()),
            Self::Idle | Self::Loading { .. } => None,
        }
    }

    fn more_error(&self) -> Option<&str> {
        match self {
            Self::Failed {
                mode: Load::More,
                message,
                ..
            } => Some(message.as_str()),
            Self::Idle
            | Self::Loading { .. }
            | Self::Failed {
                mode: Load::Open | Load::Refresh,
                ..
            } => None,
        }
    }

    fn is_refresh_failed(&self) -> bool {
        matches!(
            self,
            Self::Failed {
                mode: Load::Open | Load::Refresh,
                ..
            }
        )
    }

    fn needs_sign_in(&self) -> bool {
        match self {
            Self::Failed { needs_sign_in, .. } => *needs_sign_in,
            Self::Idle | Self::Loading { .. } => false,
        }
    }

    fn retry_mode(&self) -> Option<Load> {
        match self {
            Self::Failed { mode, .. } => Some(*mode),
            Self::Idle | Self::Loading { .. } => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::features) struct Browser {
    shell: Shell,
    route: Signal<Browse>,
    rows: Stored<Rows>,
    tabs: Stored<Tabs>,
    home_tabs: ScrollableTabs,
    sections: channels::Sections,
    search_tabs: ScrollableTabs,
    filter_anchors: [ElementRef; 4],
    previous: Stored<VecDeque<Origin>>,
    forward: Stored<VecDeque<Origin>>,
    creator: creator::Header,
    space: mine::space::Space,
    social: social::Header,
    follows: relations::Follows,
    following: following::Following,
    anime: anime::Featured,
    offset: Stored<f32>,
    away: Signal<bool>,
    restore: Task,
    history: history::Manager,
    confirm: confirm::Confirm,
    count: Signal<usize>,
    revision: Signal<u64>,
    list: ElementRef,
    visible: Stored<Option<(usize, usize)>>,
    geometry: Memo<Geometry>,
    grid_width: grid_width::GridResize,
    chrome: Memo<Rc<Chrome>>,
    focus: Signal<Focus>,
    rail_origin: Stored<Focus>,
    mine_state: mine::State,
    favorites: library::favorites::Directory,
    mine_focus: Stored<Option<Focus>>,
    load: Signal<FeedLoad>,
    request: Task,
    collection_request: Task,
    search: Signal<bool>,
    detail: detail::Navigation,
    departed: Stored<Option<detail::ReturnPath>>,
    detail_focus: Signal<Option<Primary>>,
    gallery: gallery::Gallery,
    sheet: Signal<Option<Sheet>>,
    notices: notifications::Badges,
    banner: Signal<Option<String>>,
    banner_timeout: Task,
    anchor: Stored<usize>,
}

fn browser(shell: Shell) -> Browser {
    let chrome = computed(move || {
        shell.preferences.with(|prefs| {
            Rc::new(Chrome::new(&prefs.navigation, shell.family, |item| {
                shell.supports(item)
            }))
        })
    });
    let start = chrome.with_untracked(|c| c.start);
    let home = chrome.with_untracked(|c| c.home);
    let initial = shell
        .policy_untracked()
        .is_tablet()
        .then(|| {
            shell
                .preferences
                .with_untracked(|p| channels::start(start, &p.navigation))
        })
        .flatten()
        .unwrap_or(Browse::Home(start));
    let route = signal(initial);
    let in_chart = computed(move || shell.family == UiFamily::Phone && route.with(chart));
    let grid_width = grid_width::GridResize::new(shell, route);
    let favorites = library::favorites::Directory::new();
    let history = history::Manager::new();
    let previous_grid = stored(None);
    Browser {
        shell,
        route,
        rows: stored(Rows::default()),
        tabs: stored(Tabs {
            active: Tab::Feed(home),
            last_feed: home,
            ..Default::default()
        }),
        home_tabs: ScrollableTabs::new(),
        sections: channels::Sections::new(),
        search_tabs: ScrollableTabs::new(),
        departed: stored(None),
        detail_focus: signal(None),
        filter_anchors: std::array::from_fn(|_| element_ref()),
        chrome,
        previous: stored(VecDeque::new()),
        forward: stored(VecDeque::new()),
        creator: creator::Header::new(),
        space: mine::space::Space::new(),
        social: social::Header::new(),
        follows: relations::Follows::new(),
        following: following::Following::new(),
        anime: anime::Featured::new(),
        offset: stored(0.),
        away: signal(false),
        restore: Task::new(),
        history,
        confirm: confirm::Confirm::new(),
        count: signal(0),
        revision: signal(0),
        list: element_ref(),
        visible: stored(None),
        grid_width,
        favorites,
        geometry: computed(move || {
            let ctx = shell.policy();
            let favorite = route.with(|r| library::favorites::active(ctx, r));
            let directory = route.with(social::directory);
            let density = if directory {
                CardDensity::Standard
            } else {
                shell.preferences.with(|p| p.card_density)
            };
            let (layout, primary_count) = chrome.with(|nav| (nav.layout, nav.primary.len()));
            let kind = route.with(|r| {
                use ui_model::grid::GridKind;
                if ctx.is_tablet() && matches!(r, Browse::Live(..)) {
                    GridKind::Live
                } else if r.portrait() {
                    GridKind::Posters
                } else {
                    GridKind::Home
                }
            });
            let previous = previous_grid
                .get()
                .and_then(|(k, d, n)| (k == kind && d == density).then_some(n));
            let mut geometry = Geometry::for_pane(
                if favorite {
                    library::favorites::width(ctx)
                } else {
                    0.
                },
                ctx,
                kind,
                layout,
                if in_chart.get() { 0 } else { primary_count },
                density,
                previous,
            );
            previous_grid.replace(Some((kind, density, geometry.columns as u16)));
            let history_rows =
                ctx.is_tablet() && route.with(library::history) && history.list_mode.get();
            if history_rows || (favorite && favorites.list_mode.get()) {
                geometry.columns = 1;
                geometry.estimated = 104.;
                let space = ctx.content_width()
                    - ctx.rail_width()
                    - if favorite {
                        library::favorites::width(ctx)
                    } else {
                        0.
                    };
                geometry.margin =
                    ((space - 880.) * 0.5).max(ctx.grid_margin()) - TileMetrics::INSET;
            } else if let Some((width, minimum)) = grid_width.manual(shell) {
                geometry.fit_width(ctx, width, minimum);
            } else if shell.family == UiFamily::LargeScreen
                && route.with(|r| {
                    matches!(r, Browse::Search(_)) || (ctx.is_tablet() && library::history(r))
                })
            {
                let space = (ctx.content_width() - ctx.rail_width()).max(1.);
                let inset = TileMetrics::INSET;
                let margin = ctx.grid_margin().max((space - 1120.) * 0.5) - inset;
                let available = space - margin * 2.;
                let gap = geometry.spacing;
                geometry.margin = margin;
                geometry.width = (available + gap) / geometry.columns as f32 - gap;
                geometry.metrics = TileMetrics::new(ctx, geometry.width, geometry.portrait);
                geometry.estimated = geometry.metrics.estimated;
            }
            if ctx.is_tablet() && route.with(filters::users) {
                use ui_model::design::{SEARCH_USER_COLUMNS, SEARCH_USER_MIN, grid_columns};
                let width = (ctx.content_width() - ctx.rail_width() - geometry.margin * 2.).max(1.);
                let gap = ctx.grid_spacing();
                geometry.columns =
                    usize::from(grid_columns(width, SEARCH_USER_MIN, gap).min(SEARCH_USER_COLUMNS));
                geometry.spacing = gap;
                geometry.width = (width + gap) / geometry.columns as f32 - gap;
                geometry.estimated = 96.;
            } else if route.with(social::posts) {
                geometry.columns = 1;
                geometry.spacing = 0.;
                geometry.margin = 0.;
                geometry.width = ctx.content_width()
                    - if geometry.bottom {
                        0.
                    } else {
                        ctx.rail_width()
                    };
                geometry.estimated = match shell.family {
                    UiFamily::LargeScreen => {
                        social::large_geometry(&mut geometry, ctx, route.with(social::timeline));
                        360.
                    }
                    UiFamily::Phone => geometry.width * 0.56 + 146.,
                };
            } else if directory {
                geometry.columns = if geometry.compact {
                    1
                } else {
                    geometry.columns.min(3)
                };
                geometry.estimated = social::directory_height(ctx);
            }
            geometry
        }),
        focus: signal(Focus::Card(0)),
        rail_origin: stored(Focus::Card(0)),
        mine_state: mine::State::new(),
        mine_focus: stored(None),
        load: signal(FeedLoad::Idle),
        request: Task::new(),
        collection_request: Task::new(),
        search: signal(false),
        detail: detail::Navigation::new(),
        gallery: gallery::Gallery::new(shell),
        sheet: signal(None),
        notices: notifications::Badges::new(shell),
        banner: signal(None),
        banner_timeout: Task::new(),
        anchor: stored(0),
    }
}

pub(crate) fn page(shell: Shell) -> View {
    let b = browser(shell);
    let chrome = b.chrome;
    if shell.family == UiFamily::LargeScreen {
        b.mine_state.observe_account(shell);
    }
    if shell.policy_untracked().is_tablet() {
        b.anime.listen(b);
        b.follows.observe(b);
    }
    b.confirm.listen(b);
    b.history.listen(b);
    b.listen_for_shortcuts();
    b.fetch(Load::Open);
    effect(move || {
        let ctx = shell.policy();
        let nav = b.chrome.get();
        let current = b.focus.get_untracked();
        match current {
            Focus::Directory(_) | Focus::NewFolder
                if library::favorites::width(ctx) == 0.
                    && !b.favorites.expanded.get_untracked() =>
            {
                b.focus.set(Focus::Filter(0));
            }
            Focus::Tool(REFRESH_TOOL)
                if b.route.with(Browse::tab).is_some() && !ctx.shows_top_bar_refresh() =>
            {
                let tab = b
                    .route
                    .with_untracked(Tab::of)
                    .unwrap_or(Tab::Feed(nav.start));
                b.focus.set(Focus::Tool(navigation::tool(tab)));
            }
            Focus::Rail(item) => {
                let resolved = nav.focus(ctx, item);
                if resolved != current {
                    b.focus.set(resolved);
                }
            }
            _ => {}
        }
    });
    // NSH preserves the first visible item on a column change. A keyboard
    // selection can sit several rows below it and fall outside the new page.
    let columns = stored(untracked(|| b.geometry.get().columns));
    effect(move || {
        let count = b.geometry.get().columns;
        if columns.replace(count) != count
            && shell.keys.get_untracked()
            && let Focus::Card(index) = b.focus.get_untracked()
            && index < b.count.get_untracked()
        {
            b.list
                .scroll_to_index(index as u32, Percentage(0.4), px(0.), false);
        }
    });
    let previous = stored(chrome.get_untracked());
    effect(move || {
        if b.sheet.get().is_none() {
            let current = chrome.get();
            if previous.get() != current {
                untracked(|| b.reconcile_navigation(&current));
                previous.replace(current);
            }
        }
    });
    let mode = stored(shell.preferences.with_untracked(|p| p.history_mode));
    effect(move || {
        if b.sheet.get().is_none() {
            let next = shell.preferences.with(|p| p.history_mode);
            if mode.replace(next) != next {
                // Avoid restoring a cached home page from another recording
                // policy. Keep the currently visible grid and its focus.
                b.tabs.with(|tabs| tabs.retain(|_| false));
                b.notify(format!("本机观看和搜索记录 · {}", next.label()));
            }
        }
    });
    let feed = stored(
        shell
            .preferences
            .with_untracked(|p| (p.feed.clone(), p.dynamics.clone())),
    );
    effect(move || {
        if b.sheet.get().is_none() {
            shell.preferences.with(|prefs| {
                feed.with(|previous| {
                    if previous.0 != prefs.feed || previous.1 != prefs.dynamics {
                        untracked(|| {
                            b.feed_changed(&previous.0, &prefs.feed, previous.1 != prefs.dynamics)
                        });
                        *previous = (prefs.feed.clone(), prefs.dynamics.clone());
                    }
                })
            });
        }
    });
    if shell.incoming {
        incoming::listen(b);
    }
    effect(move || {
        if b.detail.is_open() {
            b.departed.replace(None);
            return;
        }
        b.detail_focus.set(None);
        if !b.search.get() && b.sheet.get().is_none() {
            untracked(|| {
                if let Some(path) = b.departed.replace(None) {
                    b.detail.restore(path);
                }
            });
        }
    });
    if shell.system_menu {
        let can_back = computed(move || {
            b.detail.is_open()
                || b.gallery.visible()
                || b.sheet.get().is_some()
                || b.search.get()
                || b.away.get()
                || (shell.tv && matches!(b.focus.get(), Focus::Rail(_)))
                || (shell.family == UiFamily::Phone && b.route.with(chart))
                || (shell.family == UiFamily::LargeScreen && b.can_travel(false))
                || !matches!(b.route.get(), Browse::Home(_))
        });
        effect(move || host_post("giligili.canBack", Value::Bool(can_back.get())));
    }
    effect(move || {
        if shell.identity_epoch.get() > 0 {
            untracked(|| {
                b.departed.replace(None);
                b.sections.clear();
                b.tabs.with(|tabs| tabs.retain(|_| false));
                b.tabs.with(|tabs| tabs.social = None);
                b.search.set(false);
                b.mine_focus.replace(None);
                b.space.clear();
                b.following.clear();
                b.anime.clear();
                b.favorites.clear();
                b.previous.with(VecDeque::clear);
                b.forward.with(VecDeque::clear);
                if let Some(reset) = b.route.with_untracked(|r| {
                    social::reset_account(r, shell.secure_storage)
                        .or_else(|| library::reset_account(r))
                        .or_else(|| mine::space::own(r).then_some(Browse::Mine))
                }) {
                    b.route.set(reset);
                }
                b.reset();
                b.fetch(Load::Open);
            });
        }
    });
    b.observe_platform_blocks();
    effect(move || {
        if let Some(change) = shell.creator_change.get() {
            untracked(|| b.creator_changed(change));
        }
    });
    on_host_event("giligili.key", move |event| {
        if b.detail.is_open_untracked()
            || b.sheet.get_untracked().is_some()
            || b.search.get_untracked()
        {
            return;
        }
        if let Some(key) = event.as_str() {
            b.key(key);
        }
    });
    on_back_press(move || b.back());

    // B12: Hide Browse container with `.invisible()` (View.INVISIBLE on Android)
    // when covered by opaque fullscreen overlays so scroll/focus state is
    // preserved while preventing uiautomator node bleed-through. Keep Browse
    // visible behind translucent sheets and dialogs.
    let opaque_covered = move || b.detail.is_open() || b.gallery.visible() || b.page_open();
    let ctx = shell.ui_ctx;

    view()
        .size_full()
        .bg(tokens::BG)
        .child(crate::theme::local::wallpaper())
        .child(
            view()
                .flex_1()
                .flex_col()
                .accessibility_elements_hidden(move || b.covered())
                .map(crate::kit::transition::changes(
                    ctx,
                    opaque_covered,
                    |_, covered| if *covered { 0. } else { -10. },
                ))
                .style_when(opaque_covered, |s| s.invisible())
                .child(match shell.family {
                    UiFamily::Phone => b.phone_workspace(),
                    UiFamily::LargeScreen => b.large_workspace(),
                }),
        )
        .child(dynamic(move || {
            let message = b.banner.get()?;
            Some(
                view()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_end()
                    .pointer_events(PointerEvents::None)
                    .pb(move || px(ctx.get().overscan_padding().bottom + 74.))
                    .child(
                        view()
                            .rounded(px(tokens::radius::LG))
                            .px(px(18.))
                            .py(px(tokens::space::MD))
                            .bg(rgb(tokens::player::SCRIM).opacity(0.94))
                            .border_1()
                            .border_color(tokens::hairline)
                            .child(
                                text(message)
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).body)
                                    })
                                    .text_color(tokens::INK)
                                    .number_of_lines(2),
                            ),
                    ),
            )
        }))
        .child(b.history.dialog(b))
        .child(when(b.search, move || b.global_search()))
        .child(dynamic(move || {
            let close = move || b.sheet.set(None);
            b.sheet.get().map(|sheet| {
                untracked(|| {
                    let content = match sheet {
                        Sheet::Find => b.find().into_element(),
                        Sheet::Library => library::page(b).into_element(),
                        Sheet::FavoriteBatch => b.favorites.batch(b).into_element(),
                        Sheet::FavoriteFolder(id) => b.favorites.editor(b, id).into_element(),
                        Sheet::FavoriteNote(index) => {
                            library::favorites::note(b, index).into_element()
                        }
                        Sheet::Space if b.route.with(mine::space::own) => {
                            b.space.menu(b).into_element()
                        }
                        Sheet::Space => creator::more(b).into_element(),
                        Sheet::Unfollow(uid) => b.follows.confirm(b, uid).into_element(),
                        Sheet::Social => social::more(b).into_element(),
                        Sheet::Post(i) => social::post_menu(b, i).into_element(),
                        Sheet::Areas => areas::page(b).into_element(),
                        Sheet::Section(i) => b.sections.options(b, i).into_element(),
                        Sheet::Channels(directory) => channels::page(b, directory).into_element(),
                        Sheet::MineCard(rail, index) => b.mine_actions(rail, index).into_element(),
                        Sheet::Card(index) => actions::page(b, index).into_element(),
                        Sheet::Playlist(index) => playlist::page(b, index).into_element(),
                        Sheet::Filters(group) => filters::page(b, group).into_element(),
                        Sheet::Downloads => {
                            downloads::page(shell, b, move || b.detail.is_open(), b.detail, close)
                                .into_element()
                        }
                        Sheet::Recording => settings::recording(shell, close).into_element(),
                        Sheet::Feed => settings::feed::page(shell, close).into_element(),
                        Sheet::Notifications => notifications::page(b, None, close).into_element(),
                        Sheet::Chat(uid) => notifications::page(b, Some(uid), close).into_element(),
                        Sheet::Settings => settings::page(shell, b, close).into_element(),
                        Sheet::Shortcuts => super::shortcuts::help(shell, close).into_element(),
                        Sheet::AccountFor(purpose) => {
                            account::scoped_page(shell, Some(b), true, Some(purpose), close)
                                .into_element()
                        }
                        Sheet::Account => account::page(shell, Some(b), true, close).into_element(),
                    };
                    if b.page_open() {
                        crate::kit::transition::page(ctx).bg(tokens::BG)
                    } else {
                        view()
                    }
                    .absolute()
                    .inset_0()
                    .child(content)
                })
            })
        }))
        .child(dynamic(move || match b.detail.route.get() {
            detail::DetailRoute::Closed => None,
            detail::DetailRoute::Open {
                target: Target::Live(room),
                ..
            } => Some(untracked(|| {
                live::page(
                    shell,
                    move || b.detail.pop(),
                    |leave| b.detail.on_leave(move || leave()),
                    room,
                    b.adjacent(room, false).is_some(),
                    b.adjacent(room, true).is_some(),
                    move |forward| b.change_room(room, forward),
                )
            })),
            route @ (detail::DetailRoute::Open { .. } | detail::DetailRoute::Restoring { .. }) => {
                Some(untracked(|| {
                    detail::page(
                        shell,
                        route,
                        b.detail,
                        move |route, path| b.open_grid(route, Some(path)),
                        Some(b),
                    )
                }))
            }
        }))
        .child(b.gallery.view())
}

impl Browser {
    fn adjacent(&self, room: std::num::NonZeroU64, forward: bool) -> Option<usize> {
        self.rows.with(|rows| {
            let current = rows
                .items
                .iter()
                .position(|c| c.target == Target::Live(room))?;
            let is_room = |index: &usize| matches!(rows.items[*index].target, Target::Live(_));
            if forward {
                (current + 1..rows.items.len()).find(is_room)
            } else {
                (0..current).rev().find(is_room)
            }
        })
    }

    fn change_room(self, room: std::num::NonZeroU64, forward: bool) {
        if let Some(index) = self.adjacent(room, forward) {
            self.anchor.replace(index);
            self.list
                .scroll_to_index(index as u32, Percentage(0.5), px(0.), false);
            self.show(index);
            if index + 3 >= self.count.get_untracked() {
                self.fetch(Load::More);
            }
        }
    }

    fn scrolled(self, offset: f32) {
        self.offset.replace(offset.max(0.));
        self.away.set(offset > 4.);
    }

    fn reset(self) {
        self.favorites.expanded.set(false);
        self.creator.reset();
        self.social.reset();
        self.reset_grid();
    }

    fn reset_grid(self) {
        self.collection_request.cancel();
        self.favorites.finish_batch();
        self.confirm.cancel();
        self.history.reset();
        self.request.cancel();
        self.anime.cancel();
        self.restore.cancel();
        self.rows.replace(Rows::default());
        self.count.set(0);
        self.visible.replace(None);
        self.anchor.replace(0);
        self.scrolled(0.);
        self.load.set(FeedLoad::Idle);
        self.focus.set(Focus::Card(0));
        self.list.scroll_to_offset(px(0.), false);
    }

    fn feed_changed(self, before: &FeedPrefs, after: &FeedPrefs, dynamics: bool) {
        let changed = |route: &Browse| match route.tab() {
            _ if dynamics
                && (matches!(route, Browse::Social(_))
                    || matches!(route, Browse::Creator(q) if q.at.shelf.posts())) =>
            {
                true
            }
            Some(Home::Recommended) => {
                before.source != after.source || before.filters != after.filters
            }
            Some(Home::Popular | Home::Ranking | Home::Weekly | Home::Classics) => {
                before.filters != after.filters
            }
            _ => false,
        };
        self.tabs.with(|tabs| tabs.retain(|route| !changed(route)));
        for pages in [self.previous, self.forward] {
            pages.with(|stack| {
                for origin in stack {
                    if changed(&origin.grid.route) {
                        origin.grid.rows = Rows::default();
                    }
                }
            });
        }
        if self.route.with_untracked(changed) {
            self.reset_grid();
            self.fetch(Load::Open);
        }
    }

    fn load_header(self, route: &Browse, refresh: bool) {
        if self.shell.family == UiFamily::LargeScreen {
            self.sections.load(self, route, refresh);
        }
        if library::favorites::active(self.shell.policy_untracked(), route) {
            self.favorites.load(self, refresh);
        }
        match route {
            Browse::Home(Home::Anime) => self.anime.load(self, refresh),
            Browse::Creator(query) if query.mine => self.space.load(self, query.at.uid, refresh),
            Browse::Creator(query) => self.creator.load(self.shell, query.at.uid, refresh),
            Browse::Social(query) => {
                if self.shell.secure_storage && social::timeline(route) {
                    self.following.load(self.shell, refresh);
                }
                self.social.load(self.shell, query, refresh);
            }
            _ => {}
        }
    }

    fn fetch(self, mode: Load) {
        if self.route.get_untracked() == Browse::Mine {
            self.focus
                .set(self.mine_focus.get().unwrap_or_else(|| self.mine_start()));
            return;
        }
        let append = mode == Load::More;
        let cursor = if append {
            if self.load.with_untracked(FeedLoad::is_loading)
                || self.count.get_untracked() >= MAX_CARDS
            {
                return;
            }
            let Some(next) = self.rows.with(|rows| rows.tail.cursor().cloned()) else {
                return;
            };
            Some(next)
        } else {
            None
        };
        let route = self.route.get_untracked();
        if !append {
            self.favorites.finish_batch();
            self.history.cancel_update();
            if let Browse::Creator(query) = &route
                && self.shell.policy_untracked().is_tablet()
                && matches!(
                    query.at.shelf,
                    mobile_client::creator::Shelf::Start | mobile_client::creator::Shelf::Overview
                )
            {
                self.creator.enter(self, query.clone(), mode);
                return;
            }
            self.load_header(&route, mode == Load::Refresh);
            if self.shell.policy_untracked().is_tablet() && route == library::section(2) {
                return;
            }
            if mine::space::account(&route).is_some() {
                if mode == Load::Refresh {
                    self.space.refresh_account();
                }
                return;
            }
        }
        let retry_mode = if append { Load::More } else { Load::Refresh };
        let refreshing = !append
            && (self.count.get_untracked() > 0
                || (mode == Load::Refresh && self.shell.policy_untracked().is_tablet()));
        self.load.set(FeedLoad::Loading {
            mode: retry_mode,
            refreshing,
        });
        let client = self.shell.client.get();
        let prefs = self
            .shell
            .preferences
            .with_untracked(|prefs| prefs.feed.clone());
        self.request.start(async move {
            let route = match route {
                Browse::Live(section, _)
                    if !append
                        && self.shell.policy_untracked().is_tablet()
                        && section.tab() == ui_model::navigation::LiveTab::Area =>
                {
                    self.sections
                        .live_area(self, &client, section, mode == Load::Refresh)
                        .await
                }
                _ => Ok(route),
            };
            let result = match route {
                Err(error) => Err(error),
                Ok(Browse::Home(tab)) if !append => self.load_home(&client, tab, mode, prefs).await,
                Ok(Browse::Channel(Channel::Today))
                    if self.shell.family == UiFamily::LargeScreen =>
                {
                    self.sections
                        .schedule(&client, None, mode == Load::Refresh)
                        .await
                }
                Ok(Browse::Channel(Channel::Schedule { day, .. }))
                    if self.shell.family == UiFamily::LargeScreen =>
                {
                    self.sections
                        .schedule(&client, Some(day), mode == Load::Refresh)
                        .await
                }
                Ok(route) => {
                    catalog::load(&client, route, cursor, prefs)
                        .await
                        .and_then(|loaded| {
                            let identity = loaded.identity;
                            if append && self.history.identity.get() != identity {
                                return Err(RequestError::Unavailable(
                                    "内容库账号已切换，请刷新".into(),
                                ));
                            }
                            self.history.identity.replace(identity);
                            Ok(Some(loaded))
                        })
                }
            };
            match result {
                Err(error) => {
                    log::warn!("browse: {}", error.diagnostic());
                    let needs_sign_in = error.needs_sign_in()
                        && matches!(
                            self.route.get_untracked(),
                            Browse::Library(..)
                                | Browse::Social(_)
                                | Browse::Live(mobile_client::live::Browse::Following, _)
                                | Browse::Channel(Channel::Following(_))
                        );
                    if needs_sign_in {
                        self.rows.replace(Rows::default());
                        self.count.set(0);
                        self.focus.set(Focus::Card(0));
                        if self.route.with_untracked(social::timeline) {
                            self.following.clear();
                        }
                    }
                    self.load.set(FeedLoad::Failed {
                        mode: retry_mode,
                        message: describe(&error),
                        needs_sign_in,
                    });
                }
                Ok(Some(page)) => {
                    self.display(page, mode);
                    self.load.set(FeedLoad::Idle);
                }
                Ok(None) => {
                    self.load.set(FeedLoad::Idle);
                }
            }
        });
    }

    async fn load_home(
        self,
        client: &Client,
        tab: Home,
        mode: Load,
        prefs: FeedPrefs,
    ) -> Result<Option<catalog::Loaded>, RequestError> {
        let refresh = (mode == Load::Refresh).then(|| {
            self.rows.with(|rows| match rows.tail.cursor() {
                Some(Cursor::Recommendation(index)) => *index,
                _ => 1,
            })
        });
        let selection = prefs.clone();
        let mode = if mode == Load::Open {
            SnapshotLoad::Open
        } else {
            SnapshotLoad::Refresh
        };
        let opening = client
            .read(Priority::Interactive, move |app| {
                snapshots::open(app, tab, mode, &selection)
            })
            .await?;
        if let Some(page) = opening.cached {
            log::info!("home snapshot stale={}", opening.stale);
            if self.shell.initial_page.get().is_some() {
                let source = if opening.stale { "stale" } else { "snapshot" };
                self.shell.initial_page.replace(Some(source));
            }
            if tab == Home::Weekly
                && self.shell.family == UiFamily::LargeScreen
                && !opening.refresh
                && let Some(issue) = page.issue.as_ref()
            {
                self.sections.load(
                    self,
                    &Browse::Channel(Channel::Weekly(issue.clone())),
                    false,
                );
            }
            self.display(page, Load::Open);
        }
        if !opening.refresh {
            return Ok(None);
        }
        let mut page = client
            .read(Priority::Interactive, move |app| {
                snapshots::fetch(app, opening.ticket, prefs, refresh)
            })
            .await?;
        if tab == Home::Weekly && self.shell.family == UiFamily::LargeScreen {
            self.sections
                .issues(std::mem::take(&mut page.weekly_issues));
        }
        // A background refresh can prime the next open without moving the
        // card under the viewer or replacing a grid behind the player.
        let engaged = self.detail.is_open_untracked()
            || self.away.get_untracked()
            || !matches!(self.focus.get_untracked(), Focus::Card(0));
        Ok((!opening.stale || !engaged).then_some(page))
    }

    fn display(self, mut loaded: catalog::Loaded, mode: Load) {
        if self.route.with_untracked(Browse::filters_creators) {
            self.shell.platform_blocks.with(|blocked| {
                loaded
                    .page
                    .items
                    .retain(|card| card.owner_id.is_none_or(|uid| !blocked.contains(&uid)));
            });
        }
        let append = mode == Load::More;
        if !append
            && matches!(
                self.sheet.get_untracked(),
                Some(Sheet::Card(_) | Sheet::Post(_) | Sheet::Playlist(_))
            )
        {
            return;
        }
        let retain = mode == Load::Refresh
            && self.route.with_untracked(Browse::tab) == Some(Home::Recommended)
            && self
                .shell
                .preferences
                .with_untracked(|prefs| prefs.feed.keep_on_refresh);
        let count = self.rows.with(|rows| {
            if retain {
                rows.prepend_recommendations(loaded.page);
                return rows.items.len();
            }
            if !append {
                *rows = Rows::default();
                rows.issue = loaded.issue;
            }
            if let Some(order) = loaded.order {
                if let Some(previous) = rows.order.as_mut() {
                    previous.folded |= order.folded;
                } else {
                    rows.order = Some(order);
                }
            }
            rows.append(loaded.page);
            rows.bios.extend(loaded.bios);
            for (key,id) in loaded.favorite_ids {
                if rows.keys.contains(&key) {
                    rows.favorite_ids.entry(key).or_insert(id);
                }
            }
            if !append && self.shell.family==UiFamily::LargeScreen && self.route.with_untracked(|r|matches!(r,Browse::Search(q) if q.category==app_core::search::Category::All)) {
                rows.collect_related();
            }
            rows.items.len()
        });
        if !append {
            self.revision.update(|n| *n += 1);
            self.list.scroll_to_offset(px(0.), false);
            self.anchor.replace(0);
            self.scrolled(0.);
            if matches!(self.focus.get_untracked(), Focus::Card(_)) {
                self.focus.set(Focus::Card(0));
            }
        }
        self.count.set(count);
        log::info!("browse ready items={count}");
    }

    fn capture(self, route: Browse) -> SavedTab {
        let mut rows = self.rows.replace(Rows::default());
        rows.header_focus = match self.focus.get_untracked() {
            focus @ (Focus::Related(_) | Focus::Anime(_)) => Some(focus),
            _ => None,
        };
        let (first, last) = self.visible.get().unwrap_or((0, rows.items.len()));
        let anchor = match self.focus.get_untracked() {
            Focus::Card(index) => index,
            _ => self.anchor.get(),
        };
        let anchor = if (first..=last).contains(&anchor) {
            anchor
        } else {
            first
        };
        let saved = SavedTab {
            identity: self.history.identity.get(),
            route,
            rows,
            geometry: untracked(|| self.geometry.get()),
            first,
            anchor,
            offset: self.offset.get(),
        };
        if self.shell.family == UiFamily::LargeScreen
            && let Some(index) = Tabs::workspace(&saved.route)
        {
            self.tabs
                .with(|tabs| tabs.workspaces[index] = Some(saved.clone()));
        }
        saved
    }

    fn recall(self, saved: SavedTab) {
        let count = saved.rows.items.len();
        let anchor = saved.anchor.min(count.saturating_sub(1));
        self.history.identity.replace(saved.identity);
        let focus = saved.rows.header_focus.unwrap_or(Focus::Card(anchor));
        self.rows.replace(saved.rows);
        self.focus.set(focus);
        self.anchor.replace(anchor);
        self.count.set(count);
        self.revision.update(|n| *n += 1);
        self.restore.start(async move {
            next_frame().await;
            if untracked(|| self.geometry.get()) == saved.geometry {
                self.list.scroll_to_offset(px(saved.offset), false);
            } else {
                let index = if self.shell.keys.get_untracked() {
                    anchor
                } else {
                    saved.first
                };
                self.list
                    .scroll_to_index(index as u32, Percentage(0.25), px(0.), false);
            }
        });
        log::info!("grid restored items={count} anchor={anchor}");
    }

    fn go(self, route: Browse) {
        self.navigate(route, None)
    }

    fn covered(self) -> bool {
        self.detail.is_open()
            || self.gallery.visible()
            || self.search.get()
            || self.sheet.get().is_some()
            || self.history.confirming()
    }

    fn swipe(self, swipe: Swipe, x: f32) {
        if self.covered() {
            return;
        }
        let route = self.route.get_untracked();
        if self.shell.family == UiFamily::LargeScreen && channels::large_swipe(self, swipe) {
            return;
        }
        if self.shell.family == UiFamily::Phone && chart(&route) {
            if swipe == Swipe::Previous
                && x <= self.shell.policy_untracked().overscan_padding().left + 24.
            {
                self.back();
            }
            return;
        }
        if let Some(tab) = Tab::of(&route) {
            let nav = self.chrome.get_untracked();
            if let Some(index) = swipe.index(&nav.tabs, nav.primary_tab(tab)) {
                self.home(nav.tabs[index]);
            }
        } else if let Some((current, _)) = library::controls(&route, self.shell.secure_storage) {
            let next = if self.shell.family == UiFamily::LargeScreen {
                library::swipe_target(swipe, current, self.shell.secure_storage)
            } else {
                swipe.adjacent(current, library::sections(self.shell.secure_storage))
            };
            if let Some(index) = next {
                library::select(self, index);
            }
        } else {
            match route {
                Browse::Search(q) => {
                    if let Some(index) = swipe.index(&filters::CATEGORIES, filters::tab(&q)) {
                        filters::select(self, q, index);
                    }
                }
                Browse::Creator(q) if q.mine => self.space.swipe(self, &q, swipe),
                Browse::Creator(q) => {
                    self.creator.swipe(self, q.at.shelf, swipe);
                }
                Browse::Social(q) => social::swipe(self, &q, swipe),
                _ => {}
            }
        }
    }

    fn home(self, tab: Tab) {
        let route = if self.route.with_untracked(Tab::of) == Some(tab) {
            if self.shell.family == UiFamily::LargeScreen {
                return;
            }
            tab.root()
        } else {
            self.tabs.with(|tabs| tabs.last(tab))
        };
        self.go(route);
    }

    fn navigate(self, route: Browse, prepared: Option<catalog::Page>) {
        self.search.set(false);
        let old = self.route.get_untracked();
        if old == Browse::Mine && route == old {
            self.focus.set(self.mine_start());
            return;
        }
        if old == route {
            self.focus.set(Focus::Card(0));
            self.anchor.replace(0);
            if self.away.get_untracked() {
                self.list.scroll_to_offset(px(0.), true);
            } else {
                self.fetch(Load::Refresh);
            }
            return;
        }
        if self.shell.family == UiFamily::Phone && chart(&route) && chart(&old) {
            self.reset_grid();
            self.route.set(route);
            self.fetch(Load::Open);
            return;
        }
        if self.shell.family == UiFamily::LargeScreen {
            self.remember_visit(old.clone(), None);
        } else {
            self.previous.with(VecDeque::clear);
        }
        if old == Browse::Mine
            && let focus @ Focus::Mine(_) = self.focus.get_untracked()
        {
            self.mine_focus.replace(Some(focus));
        }
        if self.shell.family == UiFamily::Phone
            && (old.tab().is_some()
                || (matches!(old, Browse::Live(..)) || social::phone_index(&old).is_some()))
        {
            let saved = self.capture(old);
            self.tabs.with(|tabs| tabs.stash(saved));
        }
        if self.shell.policy_untracked().is_tablet() && self.route.with_untracked(|previous|
            matches!((previous, &route), (Browse::Creator(a),Browse::Creator(b)) if !a.mine && !b.mine && a.at.uid==b.at.uid)) {
            self.reset_grid();
        }else{
            self.reset();
        }
        self.route.set(route.clone());
        if self.shell.family == UiFamily::Phone
            && let Browse::Social(mobile_client::social::Query {
                stream: mobile_client::social::Stream::Timeline(filter),
                ..
            }) = &route
        {
            self.tabs.with(|tabs| tabs.social = Some(*filter));
        }
        if (self.shell.family == UiFamily::Phone || !matches!(route, Browse::Live(..)))
            && let Some(saved) = self
                .tabs
                .with(|tabs| tabs.enter(&route, self.shell.family))
                .or_else(|| self.section_snapshot(&route))
        {
            self.load_header(&route, false);
            self.recall(saved);
        } else if let Some(page) = prepared {
            self.display(page.into(), Load::Open);
        } else {
            self.fetch(Load::Open);
        }
    }

    fn section_snapshot(self, route: &Browse) -> Option<SavedTab> {
        if self.shell.family != UiFamily::LargeScreen
            || !(matches!(
                route,
                Browse::Channel(_)
                    | Browse::Creator(_)
                    | Browse::Social(_)
                    | Browse::Home(Home::Anime | Home::Film | Home::Weekly | Home::Ranking)
            ))
        {
            return None;
        }
        self.previous.with(|visits| {
            visits
                .iter()
                .find(|entry| entry.grid.route == *route)
                .filter(|entry| !entry.grid.rows.items.is_empty() && entry.video.is_none())
                .map(|entry| entry.grid.clone())
        })
    }

    fn open_grid(self, mut route: Browse, video: Option<detail::ReturnPath>) {
        if let Browse::Creator(q) = &mut route
            && q.at.shelf == mobile_client::creator::Shelf::Start
            && !self.shell.policy_untracked().is_tablet()
        {
            q.at.shelf = mobile_client::creator::Shelf::Videos;
        }
        let old = self.route.get_untracked();
        if matches!((&old,&route),(Browse::Creator(a),Browse::Creator(b)) if a.at == b.at)
            && video.is_none()
        {
            return;
        }
        let title_for = |target| {
            self.rows.with(|rows| {
                rows.items
                    .iter()
                    .find(|c| c.target == target)
                    .map(|c| c.title.clone())
                    .unwrap_or_default()
            })
        };
        match &mut route {
            Browse::Creator(q) if matches!(q.at.shelf, mobile_client::creator::Shelf::List(_)) => {
                q.caption = title_for(Target::Creator(q.at));
                q.mine = matches!(&old, Browse::Creator(parent) if parent.mine && parent.at.uid == q.at.uid);
            }
            Browse::Social(q) => {
                if q.title.is_empty()
                    && let Some(link) = q.stream.link()
                {
                    q.title = title_for(Target::Social(link));
                }
            }
            _ => {}
        }
        self.remember_visit(old, video);
        if !matches!(route, Browse::Creator(_)) {
            self.creator.reset();
        }
        if !matches!(route, Browse::Social(_)) {
            self.social.reset();
        }
        self.reset_grid();
        self.route.set(route);
        self.fetch(Load::Open);
    }

    fn open(self, target: Target) {
        self.collection_request.cancel();
        if let Target::Creator(place) = &target
            && matches!(
                place.shelf,
                mobile_client::creator::Shelf::List(
                    app_core::space::content::CollectionId::Season(_)
                        | app_core::space::content::CollectionId::Series(_)
                        | app_core::space::content::CollectionId::SubscribedSeason(_)
                )
            )
            && let Some(guard) = mobile_client::history::recording(
                self.shell.preferences.with_untracked(|p| p.remember()),
            )
        {
            let place = *place;
            let sync = self.shell.preferences.with_untracked(|p| p.watch_sync);
            let route = self.route.get_untracked();
            self.shell.load(
                self.collection_request,
                Priority::Playback,
                move |app| mobile_client::playlist::Queue::open_collection(app, place, sync, guard),
                move |result| {
                    if self.route.get_untracked() != route || !guard.is_current() {
                        return;
                    }
                    if let Ok(Some(queue)) = result {
                        self.detail.start_queue(queue);
                    } else {
                        self.open_grid(Browse::Creator(place.into()), None);
                    }
                },
            );
            return;
        }
        if let Target::Course(id) = target {
            spawn(async move {
                if !open_url(format!("https://www.bilibili.com/cheese/play/ss{id}")).await {
                    self.notify("无法打开课程页面");
                }
            });
        } else if let Some(route) = target.grid() {
            self.open_grid(route, None);
        } else {
            self.detail.start(target);
        }
    }

    fn show(self, index: usize) {
        if self.favorites.toggle(self, index) {
            return;
        }
        if self.history.editing.get_untracked() {
            self.ask_remove(index);
            return;
        }
        if self.history.opening(index) {
            return;
        }
        if let Some(target) = self
            .rows
            .with(|rows| rows.items.get(index).map(|item| item.target.clone()))
        {
            self.focus.set(Focus::Card(index));
            if matches!(target, Target::Note(_)) {
                self.sheet.set(Some(Sheet::FavoriteNote(index)));
            } else if let Target::Reading(source) = &target
                && let Some(document) = self.rows.with(|rows| rows.documents.get(*source))
            {
                self.detail.read(document);
            } else {
                self.open(target);
            }
        } else if self.count.get_untracked() == 0 && !self.load.with_untracked(FeedLoad::is_loading)
        {
            self.empty_action();
        }
    }

    fn empty_action(self) {
        let route = self.route.get_untracked();
        if self.load.with_untracked(FeedLoad::needs_sign_in) && self.shell.secure_storage {
            self.sheet
                .set(Some(if self.shell.policy_untracked().is_tablet() {
                    Sheet::AccountFor(match &route {
                        Browse::Library(q, _) => q.purpose(),
                        _ => app_core::accounts::Purpose::Main,
                    })
                } else {
                    Sheet::Account
                }));
        } else if let Some(retry) = self.load.with_untracked(FeedLoad::retry_mode) {
            self.fetch(retry);
        } else if self.rows.with(|rows| rows.tail.is_paused()) {
            self.fetch(Load::More);
        } else if self.shell.family == UiFamily::Phone
            && social::timeline(&route)
            && self.following.empty()
        {
            self.search.set(true);
        } else if social::filtered(&route) {
            self.search_topics("");
        } else if matches!(&route,Browse::Creator(q) if !q.keyword.is_empty()) {
            self.search_space("");
        } else if library::keyword(&route).is_some_and(|s| !s.is_empty()) {
            self.go(library::with_keyword(route, ""));
        } else if matches!(route, Browse::History(_)) {
            self.home(self.tabs.with(|tabs| tabs.active));
        } else {
            self.fetch(Load::Refresh);
        }
    }

    fn ask_remove(self, index: usize) {
        if self.history.removing(index) {
            return;
        }
        if let Some(card) = self.rows.with(|rows| rows.items.get(index).cloned())
            && card.history_key.is_some()
        {
            self.focus.set(Focus::Card(index));
            self.history.ask(Some(&card));
        }
    }

    fn page_open(self) -> bool {
        matches!(
            self.sheet.get(),
            Some(
                Sheet::Downloads
                    | Sheet::Settings
                    | Sheet::Account
                    | Sheet::AccountFor(_)
                    | Sheet::Notifications
                    | Sheet::Chat(_)
            )
        )
    }

    fn back(self) -> bool {
        if self.gallery.key("back") {
            return true;
        }
        if self.detail.is_open_untracked() {
            self.detail.pop();
        } else if self.sheet.get_untracked().is_some() {
            self.sheet.set(None);
        } else if self.search.get_untracked() {
            self.search.set(false);
            dismiss_keyboard();
        } else if self.dismiss_tv_rail() {
            return true;
        } else if self.favorites.expanded.get_untracked() {
            self.favorites.expanded.set(false);
            self.focus.set(Focus::Filter(0));
        } else if self.favorites.finish_batch() {
            self.focus.set(Focus::Filter(0));
        } else if self.history.back()
            || (self.shell.family == UiFamily::LargeScreen && self.travel(false))
        {
            return true;
        } else if self.route.with_untracked(social::filtered) {
            self.search_topics("");
        } else if self
            .route
            .with_untracked(|r| matches!(r,Browse::Creator(q) if !q.keyword.is_empty()))
        {
            self.search_space("");
        } else if self
            .route
            .with_untracked(|r| library::keyword(r).is_some_and(|s| !s.is_empty()))
        {
            self.go(library::with_keyword(self.route.get_untracked(), ""));
        } else if self.shell.family == UiFamily::Phone && self.travel(false) {
            return true;
        } else if self.shell.family == UiFamily::Phone && self.route.with_untracked(chart) {
            self.home(Tab::Feed(Home::Popular));
        } else if let Browse::Channel(channel) = self.route.get_untracked() {
            self.go(Browse::Home(channel.tab()));
        } else if self.shell.family == UiFamily::Phone
            && self.route.with_untracked(|r| {
                navigation::destination(r, self.shell.family) == Primary::History
            })
        {
            self.go(Browse::Mine);
        } else if self.shell.family == UiFamily::Phone
            && matches!(self.route.get_untracked(), Browse::Live(..))
        {
            let last = self.tabs.with(|tabs| tabs.last_feed);
            self.home(Tab::Feed(last));
        } else if !matches!(self.route.get_untracked(), Browse::Home(_)) {
            self.home(self.tabs.with(|tabs| tabs.active));
        } else if self.away.get_untracked() {
            self.focus.set(Focus::Card(0));
            self.list.scroll_to_offset(px(0.), true);
        } else {
            return false;
        }
        true
    }

    fn select_tool(self, index: usize) {
        match index {
            FORWARD_TOOL => {
                self.travel(true);
            }
            BACK_TOOL if self.shell.family == UiFamily::LargeScreen => {
                self.travel(false);
            }
            GLOBAL_TOOL => self.search.set(true),
            SEARCH_TOOL
                if self.shell.family == UiFamily::LargeScreen
                    && self.route.with_untracked(channels::rank_queue) =>
            {
                self.offer_queue(None)
            }
            i if i >= MEDIA_TOOL => self.select_mine_section(i - MEDIA_TOOL),
            RECORD_TOOL => self.sheet.set(Some(Sheet::Recording)),
            FIND_TOOL => self.sheet.set(Some(Sheet::Find)),
            SEARCH_TOOL
                if self.shell.family == UiFamily::LargeScreen
                    && self.route.with_untracked(|r| {
                        matches!(r, Browse::Social(_)) && !social::topics(r)
                    }) =>
            {
                self.search_topics("")
            }
            SEARCH_TOOL if matches!(self.route.get_untracked(), Browse::History(_)) => {
                if self.count.get_untracked() > 0 {
                    self.history.editing.update(|edit| *edit = !*edit);
                    if self.history.editing.get_untracked() {
                        self.focus.set(Focus::Card(
                            self.anchor.get().min(self.count.get_untracked() - 1),
                        ));
                    }
                }
            }
            LIVE_TOOL => self.home(Tab::Live),
            AREAS_TOOL => self.sheet.set(Some(Sheet::Areas)),
            SEARCH_TOOL
                if self.shell.family == UiFamily::LargeScreen
                    && matches!(self.route.get_untracked(), Browse::Live(..)) =>
            {
                self.sheet
                    .set(Some(if self.shell.policy_untracked().is_tablet() {
                        Sheet::Find
                    } else {
                        Sheet::Areas
                    }))
            }
            SEARCH_TOOL
                if self.route.with_untracked(|r| {
                    creator::searchable(r)
                        || (self.shell.family == UiFamily::LargeScreen
                            && matches!(r, Browse::Social(_)))
                }) =>
            {
                self.sheet.set(Some(Sheet::Find))
            }
            SEARCH_TOOL
                if self.route.with_untracked(|r| {
                    library::keyword(r).is_some()
                        && !library::favorites::active(self.shell.policy_untracked(), r)
                }) =>
            {
                self.sheet.set(Some(Sheet::Find))
            }
            SEARCH_TOOL => self.search.set(true),
            REFRESH_TOOL if self.history.editing.get_untracked() => self.history.ask(None),
            REFRESH_TOOL if self.route.get_untracked() == Browse::Mine => self.refresh_mine(),
            REFRESH_TOOL => self.fetch(Load::Refresh),
            BACK_TOOL => {
                self.back();
            }
            _ => {
                if let Some(home) = Home::ALL.get(index) {
                    self.home(Tab::Feed(*home));
                }
            }
        }
    }

    fn home_tools(self, ctx: UiContext, nav: &Chrome, route: &Browse) -> Vec<usize> {
        let mut list: Vec<usize> = nav.tabs.iter().copied().map(navigation::tool).collect();
        if matches!(route, Browse::Live(..)) {
            list.push(AREAS_TOOL);
        }
        list.push(SEARCH_TOOL);
        if ctx.shows_top_bar_refresh() {
            list.push(REFRESH_TOOL);
        }
        list
    }

    fn key(self, key: &str) {
        if self.gallery.key(key) {
            return;
        }
        if key != "ok" {
            self.confirm.cancel();
        }
        let had_keys = self.shell.keys.get_untracked();
        self.shell.note_key_event(key);
        if key == "back" {
            if !self.back() {
                host_post("giligili.finish", Value::Null);
            }
            return;
        }
        if self.search.get_untracked() || self.history.intercept(self, step_key(key, true)) {
            return;
        }
        if key == "right" && self.dismiss_tv_rail() {
            return;
        }
        let ctx = self.shell.policy_untracked();
        let current = self.focus.get_untracked();
        let n = self.count.get_untracked();
        let geo = untracked(|| self.geometry.get());
        let columns = geo.columns;
        let route = self.route.get_untracked();
        if route == Browse::Mine {
            if self.shell.family == UiFamily::LargeScreen && self.mine_tools(current, key) {
                return;
            }
            if key == "search" {
                self.search.set(true);
            } else {
                self.mine_key(key);
            }
            return;
        }
        if library::favorites::active(ctx, &route)
            && self.favorites.key(self, current, key, columns)
        {
            return;
        }
        let popular = (self.shell.family == UiFamily::Phone
            && route == Browse::Home(Home::Popular))
        .then_some(0);
        let is_search_results =
            self.shell.family == UiFamily::Phone && matches!(route, Browse::Search(_));
        let filter = match &route {
            Browse::Search(query) => Some((filters::index(query), filters::last(ctx, query))),
            Browse::Creator(q) if q.mine => Some(self.space.controls(self, q)),
            Browse::Creator(q) => Some(self.creator.controls(self, q.at.shelf)),
            Browse::Social(_)
                if self.shell.family == UiFamily::LargeScreen && social::topics(&route) =>
            {
                None
            }
            Browse::Social(q)
                if self.shell.family == UiFamily::LargeScreen || social::topic(&route) =>
            {
                Some(social::controls(self, q))
            }
            Browse::Social(_) => {
                social::phone_index(&route).map(|i| (i, social::PHONE_FILTERS.len() - 1))
            }
            _ => library::focus_range(self, &route).or_else(|| channels::focus_range(self, &route)),
        };
        let section = (self.shell.family == UiFamily::LargeScreen)
            .then(|| self.sections.range(&route))
            .flatten();
        let has_related = self.rows.with(|r| r.related.is_some());
        let anime = ctx.is_tablet() && route == Browse::Home(Home::Anime);
        let active_rail = navigation::destination(&route, self.shell.family);
        let nav = self.chrome.get_untracked();
        let rail_focus = match nav.focus(ctx, active_rail) {
            Focus::Tool(_) if !geo.bottom => nav
                .side_rail_groups()
                .0
                .into_iter()
                .next()
                .map_or(Focus::Rail(Primary::Home), Focus::Rail),
            other => other,
        };
        let timeline = self.shell.family == UiFamily::Phone && social::timeline(&route);
        let timeline_tab = social::phone_index(&route).filter(|_| timeline);
        let authors =
            if social::timeline(&route) && !self.load.with_untracked(FeedLoad::needs_sign_in) {
                self.following.last(self.shell.family)
            } else {
                None
            };
        let guest = timeline && self.load.with_untracked(FeedLoad::needs_sign_in);
        let mut tools: Vec<usize> = if timeline_tab.is_some() {
            vec![SEARCH_TOOL]
        } else if matches!(route, Browse::History(_)) && !self.history.editing.get_untracked() {
            let mut list = vec![BACK_TOOL, FIND_TOOL, SEARCH_TOOL];
            if ctx.shows_top_bar_refresh() {
                list.push(REFRESH_TOOL);
            }
            list
        } else if active_rail != Primary::Home
            && (self.shell.family == UiFamily::LargeScreen || active_rail != Primary::Live)
        {
            let mut list = vec![BACK_TOOL, SEARCH_TOOL];
            if ctx.shows_top_bar_refresh() {
                list.push(REFRESH_TOOL);
            }
            list
        } else {
            self.home_tools(ctx, &nav, &route)
        };
        let desktop = self.shell.family == UiFamily::LargeScreen;
        if desktop {
            tools.retain(|&id| id != BACK_TOOL && id != REFRESH_TOOL);
            if self.mine_primary(&route).is_some() && !self.history.editing.get_untracked() {
                tools.splice(0..0, (0..self.mine_tabs()).map(|i| MEDIA_TOOL + i));
            }
            if self.can_travel(true) {
                tools.insert(0, FORWARD_TOOL);
            }
            if self.can_travel(false) {
                tools.insert(0, BACK_TOOL);
            }
            if self.local_tool(&route).is_some() {
                tools.push(GLOBAL_TOOL);
            }
            tools.push(REFRESH_TOOL);
            if self.shows_recording(ctx, &route) {
                tools.push(RECORD_TOOL);
            }
        }
        let top = match active_rail {
            Primary::Live if self.shell.family == UiFamily::Phone => LIVE_TOOL,
            Primary::Home => Tab::of(&route)
                .map(|t| nav.primary_tab(t))
                .map_or_else(|| tools.first().copied().unwrap_or(0), navigation::tool),
            _ if desktop
                && !self.history.editing.get_untracked()
                && self.mine_primary(&route).is_some() =>
            {
                MEDIA_TOOL + self.mine_primary(&route).unwrap_or_default()
            }
            Primary::History if !desktop || self.can_travel(false) => BACK_TOOL,
            _ => SEARCH_TOOL,
        };
        let restore = || {
            let index = self.anchor.get().min(n.saturating_sub(1));
            let (start, end) = self.visible.get().unwrap_or((0, n));
            Focus::Card(if index < start || index > end {
                start.min(n.saturating_sub(1))
            } else {
                index
            })
        };
        let inline = timeline_tab.is_some() || untracked(|| self.inline_sections());
        let toolbar = || {
            let mut row: Vec<_> = tools.iter().copied().map(Focus::Tool).collect();
            if popular.is_some() {
                row.extend((0..CHARTS.len()).map(Focus::Popular));
            }
            if let Some((_, last)) = filter {
                let index = if timeline_tab.is_some() {
                    0
                } else if desktop && inline {
                    tools
                        .iter()
                        .take_while(|&&id| matches!(id, BACK_TOOL | FORWARD_TOOL))
                        .count()
                } else if inline {
                    1
                } else {
                    row.len()
                };
                row.splice(index..index, (0..=last).map(Focus::Filter));
            }
            row
        };
        let next = match (current, key) {
            _ if self.shell.family == UiFamily::Phone && chart(&route) => {
                let Some(next) = self.chart_key(key, &route, current, restore()) else {
                    return;
                };
                next
            }
            (_, "tab" | "shiftTab") if !had_keys => restore(),
            (_, "tab" | "shiftTab") => {
                let mut chrome: Vec<_> = if is_search_results && !desktop {
                    let mut row = if ctx.is_tv() {
                        vec![Focus::Tool(SEARCH_TOOL)]
                    } else {
                        vec![Focus::Tool(BACK_TOOL), Focus::Tool(SEARCH_TOOL)]
                    };
                    if let Some((_, last)) = filter {
                        row.extend((0..=last).map(Focus::Filter));
                    }
                    if ctx.shows_top_bar_refresh() {
                        row.push(Focus::Tool(REFRESH_TOOL));
                    }
                    row
                } else {
                    toolbar()
                };
                if let Some((_, last)) = section {
                    chrome.extend((0..=last).map(Focus::Section));
                }
                if let Some(last) = authors {
                    chrome.extend((0..=last).map(Focus::Author));
                }
                if guest {
                    chrome.push(Focus::Topics);
                }
                chrome.extend(nav.primary.iter().copied().map(Focus::Rail));
                if has_related {
                    chrome.extend([Focus::Related(true), Focus::Related(false)]);
                }
                if anime {
                    chrome.extend(self.anime.entries());
                }
                tab_move(current, key == "tab", n, &chrome)
            }
            (_, "search")
                if library::favorites::active(ctx, &route)
                    && library::keyword(&route).is_none() =>
            {
                return self.search.set(true);
            }
            (_, "search")
                if active_rail == Primary::History
                    || (active_rail == Primary::Social
                        && self.shell.family == UiFamily::LargeScreen)
                    || creator::searchable(&route) =>
            {
                return self.select_tool(FIND_TOOL);
            }
            (_, "search") => return self.search.set(true),
            (Focus::Tool(i), "menu")
                if matches!(Home::ALL.get(i), Some(Home::Recommended | Home::Popular)) =>
            {
                return self.sheet.set(Some(Sheet::Feed));
            }
            (_, "menu") if section.is_some() => Focus::Section(section.map_or(0, |s| s.0)),
            (_, "menu") if channels::controls(&route).is_some() && !desktop => {
                return channels::open(self);
            }
            (Focus::Section(i), "ok") => return self.sections.activate(self, i),
            (Focus::Section(0), "left") => rail_focus,
            (Focus::Section(i), "left") => Focus::Section(i - 1),
            (Focus::Section(i), "right") => Focus::Section((i + 1).min(section.map_or(0, |s| s.1))),
            (Focus::Section(_), "down") => restore(),
            (Focus::Section(_), "up") => filter.map_or(Focus::Tool(top), |(i, _)| Focus::Filter(i)),
            (Focus::Card(i), "up") if i < columns && section.is_some() => {
                Focus::Section(section.map_or(0, |s| s.0))
            }
            (Focus::Anime(entry), "ok") => return self.anime.open(self, entry),
            (Focus::Anime(entry), _) => self.anime.step(entry, key, rail_focus),
            (Focus::Tool(_) | Focus::Filter(_), "down") if anime => self.anime.entries()[0],
            (Focus::Card(i), "up") if i < columns && anime => Focus::Anime(anime::Entry::Index),
            (Focus::Tool(_) | Focus::Filter(_), "down") if section.is_some() => {
                Focus::Section(section.map_or(0, |s| s.0))
            }
            (Focus::Card(i), "menu") if matches!(route, Browse::History(_)) && n > 0 => {
                return self.ask_remove(i);
            }
            (Focus::Card(i), "menu")
                if self.rows.with(|r| {
                    r.items
                        .get(i)
                        .is_some_and(|c| matches!(c.target, Target::Online(_)))
                }) =>
            {
                return self.options(i);
            }
            (_, "menu") => return self.fetch(Load::Refresh),
            (Focus::Card(i), "down" | "pageDown")
                if (self.load.with_untracked(|l| l.more_error().is_some())
                    || self.rows.with(|rows| rows.tail.is_paused()))
                    && i / columns == n.saturating_sub(1) / columns =>
            {
                return self.fetch(Load::More);
            }
            (Focus::Topics, "ok") if guest => return self.search_topics(""),
            (Focus::Topics, "left" | "down") => restore(),
            (Focus::Topics, "up") => Focus::Filter(timeline_tab.unwrap_or_default()),
            (Focus::Card(_), "right") if guest => Focus::Topics,
            (Focus::Author(i), "ok") => return self.following.open(self, i),
            (Focus::Author(i), "left") => Focus::Author(i.saturating_sub(1)),
            (Focus::Author(i), "right") => Focus::Author((i + 1).min(authors.unwrap_or_default())),
            (Focus::Author(_), "up") => filter.map_or(Focus::Tool(top), |(i, _)| Focus::Filter(i)),
            (Focus::Author(_), "down") => restore(),
            (Focus::Card(0), "up") if authors.is_some() => Focus::Author(0),
            (Focus::Tool(_) | Focus::Filter(_), "down") if authors.is_some() => Focus::Author(0),
            (Focus::Card(i), "ok") => return self.confirm.down(self, i),
            (Focus::Card(i), "toggle") => return self.show(i),
            (Focus::Tool(i), "ok") if ctx.is_tv() && i == top && active_rail == Primary::Home => {
                return self.grid_top();
            }
            (Focus::Tool(i), "ok") => return self.select_tool(i),
            (Focus::Popular(i), "ok") => return self.open_grid(Browse::Home(CHARTS[i]), None),
            (Focus::Popular(i), "left") => Focus::Popular(i.saturating_sub(1)),
            (Focus::Popular(i), "right") => Focus::Popular((i + 1).min(CHARTS.len() - 1)),
            (Focus::Popular(_), "up") => Focus::Tool(top),
            (Focus::Popular(_), "down") => filter.map_or_else(restore, |(i, _)| Focus::Filter(i)),
            (Focus::Tool(_), "down") if popular.is_some() => {
                Focus::Popular(popular.unwrap_or_default())
            }
            (Focus::Rail(i), "ok") => return self.select_rail(i),
            (Focus::Rail(_), "left") if geo.bottom => nav.adjacent(ctx, current, false),
            (Focus::Rail(_), "right") if geo.bottom => nav.adjacent(ctx, current, true),
            (Focus::Rail(_), "up") if geo.bottom => restore(),
            (Focus::Rail(item), "up") if nav.primary.first() == Some(&item) => {
                if is_search_results {
                    Focus::Tool(BACK_TOOL)
                } else if inline {
                    filter.map_or(Focus::Tool(top), |(active, _)| Focus::Filter(active))
                } else {
                    Focus::Tool(top)
                }
            }
            (Focus::Rail(_), "up") => nav.adjacent(ctx, current, false),
            (Focus::Rail(_), "down") if !geo.bottom => nav.adjacent(ctx, current, true),
            (Focus::Rail(_), "right") => restore(),
            (Focus::Tool(_) | Focus::Filter(_), "left" | "right") if inline => {
                let row = toolbar();
                let Some(at) = row.iter().position(|&entry| entry == current) else {
                    return;
                };
                if key == "left" {
                    if at == 0 { rail_focus } else { row[at - 1] }
                } else {
                    row.get(at + 1).copied().unwrap_or(current)
                }
            }
            (Focus::Tool(_), "down") if inline => restore(),
            (Focus::Filter(_), "up") if inline => current,
            // Single-row Search Results header: Back -> Query Pill -> Categories..Filter -> Refresh
            (Focus::Tool(BACK_TOOL), "left") if is_search_results => rail_focus,
            (Focus::Tool(BACK_TOOL), "right") if is_search_results => Focus::Tool(SEARCH_TOOL),
            (Focus::Tool(SEARCH_TOOL), "left") if is_search_results => {
                if ctx.is_tv() {
                    rail_focus
                } else {
                    Focus::Tool(BACK_TOOL)
                }
            }
            (Focus::Tool(SEARCH_TOOL), "right") if is_search_results => Focus::Filter(0),
            (Focus::Tool(REFRESH_TOOL), "left") if is_search_results => {
                filter.map_or(Focus::Tool(SEARCH_TOOL), |(_, last)| Focus::Filter(last))
            }
            (Focus::Tool(REFRESH_TOOL), "right") if is_search_results => Focus::Tool(REFRESH_TOOL),
            (Focus::Tool(_), "down") if is_search_results => restore(),
            (Focus::Filter(0), "left") if is_search_results => Focus::Tool(SEARCH_TOOL),
            (Focus::Filter(i), "right")
                if is_search_results && Some(i) == filter.map(|(_, last)| last) =>
            {
                if ctx.shows_top_bar_refresh() {
                    Focus::Tool(REFRESH_TOOL)
                } else {
                    Focus::Filter(i)
                }
            }
            (Focus::Filter(_), "up") if is_search_results => current,
            // Standard two-row (toolbar + optional sub-bar) header traversal
            (Focus::Tool(FIND_TOOL), "left") if desktop && matches!(route, Browse::History(_)) => {
                filter.map_or(rail_focus, |(_, last)| Focus::Filter(last))
            }
            (Focus::Tool(i), "left" | "right") => {
                let at = tools
                    .iter()
                    .position(|choice| *choice == i)
                    .unwrap_or_default();
                if tools.is_empty() || (at == 0 && key == "left") {
                    rail_focus
                } else {
                    Focus::Tool(
                        tools[if key == "left" {
                            at.saturating_sub(1)
                        } else {
                            (at + 1).min(tools.len() - 1)
                        }],
                    )
                }
            }
            (Focus::Tool(_), "down") => {
                filter.map_or_else(restore, |(active, _)| Focus::Filter(active))
            }
            (Focus::Filter(i), "left") => {
                if i == 0 {
                    rail_focus
                } else {
                    Focus::Filter(i - 1)
                }
            }
            (Focus::Filter(i), "right")
                if desktop
                    && active_rail == Primary::History
                    && filter.is_some_and(|(_, last)| i == last) =>
            {
                Focus::Tool(if matches!(route, Browse::History(_)) {
                    FIND_TOOL
                } else {
                    SEARCH_TOOL
                })
            }
            (Focus::Filter(i), "right") => Focus::Filter((i + 1).min(filter.map_or(0, |f| f.1))),
            (Focus::Filter(i), "ok")
                if ctx.is_tv() && inline && filter.is_some_and(|(selected, _)| selected == i) =>
            {
                return self.grid_top();
            }
            (Focus::Filter(i), "ok") => {
                if active_rail == Primary::History {
                    library::select(self, i);
                } else if let Browse::Search(query) = route {
                    filters::select(self, query, i);
                } else if route.tab().is_some() || matches!(route, Browse::Live(..)) {
                    channels::select_tab(self, i);
                } else if matches!(route, Browse::Creator(_)) {
                    if mine::space::own(&route) {
                        self.space.activate(self, i);
                    } else {
                        self.creator.activate(self, i);
                    }
                } else if matches!(route, Browse::Social(_)) {
                    social::activate(self, i);
                }
                return;
            }
            (Focus::Filter(_), "up") => popular.map_or(Focus::Tool(top), Focus::Popular),
            (Focus::Related(more), "ok") => return filters::open_related(self, more),
            (Focus::Related(_), "left") => rail_focus,
            (Focus::Related(_), "right") => Focus::Related(true),
            (Focus::Related(true), "up") => Focus::Filter(0),
            (Focus::Related(false), "up") => Focus::Related(true),
            (Focus::Related(true), "down") => Focus::Related(false),
            (Focus::Related(false), "down") => Focus::Card(0),
            (Focus::Filter(_), "down") if has_related => Focus::Related(true),
            (Focus::Card(i), "up") if i < columns && has_related => Focus::Related(false),
            (Focus::Filter(_), "down") => restore(),
            (Focus::Card(i), "up") if i < columns => filter.map_or_else(
                || popular.map_or(Focus::Tool(top), Focus::Popular),
                |(active, _)| Focus::Filter(active),
            ),
            (Focus::Card(i), "left") if i.is_multiple_of(columns) => rail_focus,
            (Focus::Card(i), "down")
                if geo.bottom
                    && (n == 0
                        || (i / columns == (n - 1) / columns
                            && self.rows.with(|r| !r.tail.has_more()))) =>
            {
                rail_focus
            }
            (Focus::Card(i), _) if n > 0 => Focus::Card(grid_move(i, n, columns, key)),
            _ => return,
        };
        if matches!(
            next,
            Focus::Popular(_) | Focus::Related(_) | Focus::Anime(_)
        ) {
            self.list.scroll_to_offset(px(0.), false);
        }
        if let Focus::Card(i) = current {
            self.anchor.replace(i);
        }
        self.step_focus(current, next);
        if next != current {
            log::debug!("focus {next:?}");
        }
        if let Focus::Card(index) = next {
            let (first, last) = self.visible.get().unwrap_or((0, 0));
            if index < first + columns && first > 0 || index + columns > last {
                self.list.scroll_to_index(
                    index as u32,
                    Percentage(if index < first + columns { 0.12 } else { 0.82 }),
                    px(0.),
                    false,
                );
            }
            if index + columns * 2 >= n && self.load.with_untracked(|l| l.error().is_none()) {
                self.fetch(Load::More);
            }
        }
    }

    fn focused(self, target: Focus) -> bool {
        self.shell.keys.get()
            && self.focus.get() == target
            && !(matches!(self.sheet.get(), Some(Sheet::Section(_)))
                && self.shell.policy().is_tablet())
    }

    fn global_search(self) -> View {
        use mobile_client::search::Destination;
        use search::Selection;

        let query = self.route.with_untracked(|route| match route {
            Browse::Search(query) => query.clone(),
            _ if self.shell.policy_untracked().is_tablet() => mobile_client::search::Query {
                category: self
                    .shell
                    .preferences
                    .with_untracked(|p| p.navigation.search_start),
                ..Default::default()
            },
            _ => Default::default(),
        });
        search::global(
            self.shell,
            query,
            (self.shell.family == UiFamily::LargeScreen)
                .then(|| PageRail::new(Some(self), Primary::Search, || false)),
            move |result| match result {
                None => self.search.set(false),
                Some(Selection::Topics(term)) => {
                    self.search.set(false);
                    self.open_grid(
                        Browse::Social(mobile_client::social::Query::topics(&term)),
                        None,
                    );
                }
                Some(Selection::Content(Destination::Open(target))) => {
                    self.search.set(false);
                    self.open(target);
                }
                Some(Selection::Content(Destination::Results(query))) => {
                    self.search.set(false);
                    self.go(Browse::Search(query));
                }
            },
        )
    }

    fn find(self) -> View {
        use search::Area;

        let (area, initial) = self.route.with_untracked(|route| match route {
            Browse::Social(q) => (
                Area::Topics,
                match &q.stream {
                    mobile_client::social::Stream::Topics(keyword) => keyword.clone(),
                    _ => String::new(),
                },
            ),
            Browse::Live(..) => (Area::Live, String::new()),
            Browse::Creator(q) => (Area::Creator, q.keyword.clone()),
            _ => (
                Area::Library,
                library::keyword(route).unwrap_or_default().to_owned(),
            ),
        });
        search::within(self.shell, area, initial, move |term| {
            self.sheet.set(None);
            let Some(term) = term else { return };
            match area {
                Area::Live => {
                    if let Some(room) = mobile_client::live::room_input(term) {
                        self.open(Target::Live(room));
                    }
                }
                Area::Topics => self.search_topics(term),
                Area::Creator => self.search_space(term),
                Area::Library => self.go(library::with_keyword(self.route.get_untracked(), term)),
            }
        })
    }

    fn inline_sections(self) -> bool {
        self.shell.family == UiFamily::LargeScreen
            && self.route.with(|r| match r {
                Browse::Live(..) => self.shell.policy_untracked().is_tablet(),
                Browse::Social(_) => !social::topic(r) && !social::topics(r),
                _ if r.tab().and_then(Primary::channel).is_some() => true,
                _ => false,
            })
    }

    fn tool_icon(
        self,
        id: usize,
        glyph: &'static str,
        name: &'static str,
        test_id: &'static str,
    ) -> View {
        crate::kit::navigation::toolbar_button(
            self.shell.ui_ctx,
            glyph,
            name,
            move || self.focused(Focus::Tool(id)),
            || false,
            move || {
                self.shell.note_touch_input();
                self.select_tool(id)
            },
        )
        .test_id(test_id)
    }

    fn history_tools(self) -> View {
        view().flex_row().items_center().child(
            when(self.history.editing, move || {
                view()
                    .flex_row()
                    .child(self.tool_icon(SEARCH_TOOL, DONE, "完成", "history-done"))
                    .child(self.tool_icon(REFRESH_TOOL, ERASE, "清空本机历史", "history-clear"))
            })
            .otherwise(move || {
                view()
                    .flex_row()
                    .child(self.tool_icon(FIND_TOOL, SEARCH, "搜索本机历史", "history-find"))
                    .child(self.tool_icon(SEARCH_TOOL, EDIT, "管理历史", "history-edit"))
            }),
        )
    }

    fn page_title(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        dynamic(move || {
            let (heading, id) = match self.route.get() {
                Browse::Creator(q) => (q.title(), "creator-heading"),
                Browse::Social(q) => (
                    if matches!(&q.stream,mobile_client::social::Stream::Topics(s) if s.is_empty())
                    {
                        "话题广场".to_owned()
                    } else {
                        self.social.title(&q)
                    },
                    "social-heading",
                ),
                Browse::Live(_, name) => (format!("直播  ·  {name}"), "live-heading"),
                Browse::History(_) if self.history.editing.get() => {
                    ("选择记录移除".into(), "history-heading")
                }
                route @ (Browse::History(_) | Browse::Library(..)) => {
                    (library::heading(&route), "history-heading")
                }
                _ => return None,
            };
            Some(
                text(heading)
                    .test_id(id)
                    .flex_1()
                    .min_w_0()
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).section))
                    .text_color(tokens::INK)
                    .font_weight(tokens::TITLE_WEIGHT)
                    .number_of_lines(1),
            )
        })
    }

    fn left_inset(self) -> f32 {
        if self.geometry.get().bottom {
            self.shell.policy().overscan_padding().left
        } else {
            0.
        }
    }

    fn refresh_failure(self) -> impl IntoElement {
        let b = self;
        let ctx = self.shell.ui_ctx;
        when(
            move || b.load.with(FeedLoad::is_refresh_failed) && b.count.get() > 0,
            move || {
                view()
                    .test_id("refresh-failed")
                    .w_full()
                    .min_h(move || px(if ctx.get().is_tv() { 50. } else { 44. }))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(tokens::space::MD))
                    .pl(move || px(b.left_inset() + tokens::space::MD))
                    .pr(move || px(ctx.get().overscan_padding().right + tokens::space::MD))
                    .bg(tokens::RAISED)
                    .role(AccessibilityRole::Button)
                    .label("更新失败，已保留原内容。重试")
                    .on_press(move || b.fetch(Load::Refresh))
                    .child(
                        text("更新失败，已保留原内容")
                            .text_size(
                                move || px(TypeScale::for_distance(ctx.get().distance).label),
                            )
                            .text_color(tokens::INK)
                            .number_of_lines(1)
                            .flex_shrink(1.),
                    )
                    .child(
                        text("重试")
                            .text_size(
                                move || px(TypeScale::for_distance(ctx.get().distance).label),
                            )
                            .text_color(tokens::ACCENT)
                            .number_of_lines(1),
                    )
            },
        )
    }

    fn grid(self, directory: bool, posts: bool) -> View {
        self.grid_with_header(directory, posts, GridHeader::None)
    }

    fn grid_with_header(self, directory: bool, posts: bool, header: GridHeader) -> View {
        use crate::kit::status::Notice;
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(Focus::Card(0));
        let geo = self.geometry;
        let items = ui_nsh_widgets::browse::grid(
            self.list,
            move || {
                let g = geo.get();
                ui_nsh_widgets::browse::Grid {
                    columns: g.columns as u32,
                    estimated_height: g.estimated,
                    margin: g.margin,
                    gap: g.spacing,
                    row_gap: if self.shell.family == UiFamily::LargeScreen && !posts {
                        g.metrics.row_gap()
                    } else {
                        g.spacing
                    },
                }
            },
            move || self.count.get(),
            move |i| self.rows.with(|r| r.items.get(i).map(|c| c.target.key())),
            move |at| {
                if posts {
                    self.social_card(at)
                } else {
                    self.card(at, directory)
                }
            },
        )
        .test_id("videos")
        .content_padding_y(move || {
            px(if posts {
                0.
            } else if self.shell.family == UiFamily::LargeScreen {
                if self.route.with(|route| {
                    matches!(route.tab(), Some(Home::Ranking | Home::Weekly))
                        || matches!(route, Browse::Channel(_))
                }) {
                    9.
                } else {
                    (ctx.get().grid_margin() - TileMetrics::INSET).max(0.)
                }
            } else if geo.get().compact {
                10.
            } else {
                18.
            })
        })
        .on_viewable_items_change(move |v: &ViewableItems| {
            // List visibility follows layout. A successful response by
            // itself does not mean the first card can be selected yet.
            let previous = self.visible.replace(v.viewable);
            if previous.is_none()
                && v.viewable.is_some()
                && let Some(source) = self.shell.initial_page.replace(None)
                && self.route.with_untracked(|r| matches!(r, Browse::Home(_)))
            {
                host_post("giligili.homeVisible", Value::String(source.into()));
            }
        })
        .event_throttle(100.)
        .on_scroll(move |e: &ScrollEvent| self.scrolled(e.offset.y.0))
        .on_scroll_end(move |offset: &Point<Points>| self.scrolled(offset.y.0))
        .on_scroll_drag_start(move |_: &Point<Points>| {
            self.restore.cancel();
            self.shell.note_touch_input();
        })
        .refreshing(move || self.load.with(FeedLoad::is_refreshing))
        .on_refresh(move || self.fetch(Load::Refresh))
        .load_more_threshold(0.75)
        .on_load_more(move || {
            if self.load.with_untracked(|l| l.error().is_none())
                && !self.rows.with(|r| r.tail.is_paused())
                && !self.detail.is_open_untracked()
                && self.sheet.get_untracked().is_none()
            {
                self.fetch(Load::More);
            }
        });
        let items = if self.shell.family == UiFamily::Phone {
            items.header(when(
                move || self.route.get() == Browse::Home(Home::Popular) && self.count.get() > 0,
                move || self.popular_entries(),
            ))
        } else if header == GridHeader::Anime {
            items.header(self.anime.header(self))
        } else if header == GridHeader::Related {
            items.header(dynamic(move || {
                self.revision.get();
                self.rows
                    .with(|rows| rows.related.clone())
                    .map(|card| filters::related(self, card))
            }))
        } else {
            items
        };
        let items = items.footer(dynamic(move || {
            if self.count.get() == 0 {
                return None;
            }
            let error = self.load.with(|l| l.more_error().map(str::to_owned));
            let loading = self.load.with(FeedLoad::is_loading_more);
            let paused = self.rows.with(|r| r.tail.is_paused()) && !loading;
            (loading || error.is_some() || paused).then(move || {
                view()
                    .h(px(54.))
                    .items_center()
                    .justify_center()
                    .on_press(move || {
                        if !self.load.with_untracked(FeedLoad::is_loading) {
                            self.fetch(Load::More);
                        }
                    })
                    .child(label(
                        error.map_or_else(
                            || {
                                if paused {
                                    "继续查找匹配内容".into()
                                } else {
                                    "正在加载…".into()
                                }
                            },
                            |e| format!("{e} · 重试"),
                        ),
                        14.,
                        tokens::MUTED,
                    ))
            })
        }));
        let empty = when(
            move || self.count.get() == 0,
            move || {
                view()
                    .when(header == GridHeader::Anime, |v| v.h(px(180.)))
                    .when(header != GridHeader::Anime, |v| v.absolute().inset_0())
                    .bg(tokens::BG)
                    .child(when(
                        move || {
                            self.shell.family == UiFamily::Phone
                                && self.route.get() == Browse::Home(Home::Popular)
                        },
                        move || {
                            view()
                                .px(move || px(geo.get().margin))
                                .pt(px(10.))
                                .child(self.popular_entries())
                        },
                    ))
                    .child(dynamic(move || {
                        if self.load.with(FeedLoad::is_loading) {
                            return Notice::Loading.panel(ctx, "正在加载…", None).into_element();
                        }
                        if self.load.with(FeedLoad::needs_sign_in) && self.shell.secure_storage {
                            if self.shell.family == UiFamily::Phone
                                && posts
                                && self.route.with(social::timeline)
                            {
                                return following::guest(self).into_element();
                            }
                            if ctx.get().is_tablet()
                                && let Some((title, caption)) = self.route.with(|route| match route
                                {
                                    Browse::Social(_) if social::timeline(route) => {
                                        Some(("登录后查看动态", "登录主账号"))
                                    }
                                    Browse::Live(mobile_client::live::Browse::Following, _) => {
                                        Some(("登录后查看关注的直播", "账号与登录"))
                                    }
                                    _ => None,
                                })
                            {
                                use crate::kit::controls::{ButtonVariant, button};
                                return Notice::SignIn
                                    .panel(ctx, title, None)
                                    .child(button(
                                        ctx,
                                        None,
                                        caption,
                                        ButtonVariant::Primary,
                                        focused,
                                        || false,
                                        || true,
                                        move || self.empty_action(),
                                    ))
                                    .test_id("library-sign-in")
                                    .into_element();
                            }
                            let message = self.route.with(|route| match route {
                                Browse::Library(
                                    mobile_client::library::Query::History { .. },
                                    _,
                                ) => "请选择用于「观看记录」的账号",
                                _ => "请登录并选择主账号",
                            });
                            return Notice::SignIn
                                .action(ctx, message, "账号管理", focused, move || {
                                    self.empty_action()
                                })
                                .test_id("library-sign-in")
                                .into_element();
                        }
                        let error = self.load.with(|l| l.error().map(str::to_owned));
                        if self.rows.with(|rows| rows.tail.is_paused()) && error.is_none() {
                            let social = self.route.with(|r| matches!(r, Browse::Social(_)));
                            return Notice::Empty
                                .action(
                                    ctx,
                                    if social {
                                        "暂无匹配的动态"
                                    } else {
                                        "本页没有符合条件的内容"
                                    },
                                    "继续查找",
                                    focused,
                                    move || self.empty_action(),
                                )
                                .test_id(if social {
                                    "social-continue"
                                } else {
                                    "feed-continue"
                                })
                                .into_element();
                        }
                        let has_error = error.is_some();
                        let message = error.unwrap_or_else(|| {
                            self.route.with(|r| match r {
                                _ if library::keyword(r).is_some_and(|s| !s.is_empty()) => {
                                    "没有符合条件的条目".into()
                                }
                                Browse::History(_) => "还没有观看记录".into(),
                                Browse::Library(q, _) if q.favorites() => "暂无收藏内容".into(),
                                Browse::Library(..) => "这个列表暂无可播放的内容".into(),
                                Browse::Live(section, _) => section.tab().empty_text().into(),
                                Browse::Search(_) => "没有找到相关内容".into(),
                                Browse::Social(_)
                                    if posts
                                        && self.route.with(social::timeline)
                                        && self.following.empty() =>
                                {
                                    "还没有关注的 UP 主".into()
                                }
                                Browse::Social(q) if q.stream.directory() => {
                                    "没有找到相关条目".into()
                                }
                                Browse::Social(_) => "暂无可查看的动态".into(),
                                Browse::Creator(q) if !q.keyword.is_empty() => {
                                    "此栏目没有匹配结果".into()
                                }
                                Browse::Creator(q) if q.at.shelf.posts() => "暂无动态".into(),
                                Browse::Creator(q) if q.mine => "暂无内容".into(),
                                Browse::Creator(q) => {
                                    format!("{}中暂无可查看的内容", q.at.shelf.label())
                                }
                                Browse::Home(_) | Browse::Channel(_)
                                    if self.shell.preferences.with(|p| p.feed.filters.active())
                                        && !matches!(r.tab(), Some(Home::Anime | Home::Film)) =>
                                {
                                    "没有符合条件的内容，可在设置中调整过滤规则".into()
                                }
                                _ => "暂无内容".into(),
                            })
                        });
                        let caption = if has_error {
                            "重试"
                        } else {
                            self.route.with(|r| match r {
                                _ if library::keyword(r).is_some_and(|s| !s.is_empty()) => {
                                    "查看全部"
                                }
                                Browse::Creator(q) if !q.keyword.is_empty() => "查看全部",
                                r if social::filtered(r) => "查看全部话题",
                                Browse::History(_) => "回到首页",
                                r if posts && social::timeline(r) && self.following.empty() => {
                                    "搜索 UP 主"
                                }
                                _ => "重新加载",
                            })
                        };
                        let status = if has_error {
                            Notice::Error
                        } else {
                            Notice::Empty
                        };
                        status
                            .action(ctx, message, caption, focused, move || self.empty_action())
                            .test_id("grid-empty")
                            .into_element()
                    }))
            },
        );
        if header == GridHeader::Anime {
            view().flex_1().child(items.empty(empty))
        } else {
            view().flex_1().child(items).child(empty)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GridHeader {
    None,
    Related,
    Anime,
}

fn tab_move(current: Focus, forward: bool, count: usize, chrome: &[Focus]) -> Focus {
    let end = chrome.len() + count.max(1);
    let index = match current {
        Focus::Card(i) => chrome.len() + i.min(count.saturating_sub(1)),
        _ => chrome.iter().position(|e| *e == current).unwrap_or(0),
    };
    let next = (index + if forward { 1 } else { end - 1 }) % end;
    chrome
        .get(next)
        .copied()
        .unwrap_or_else(|| Focus::Card(next - chrome.len()))
}

fn grid_move(index: usize, count: usize, columns: usize, key: &str) -> usize {
    let last = count.saturating_sub(1);
    match key {
        "down" if index / columns < last / columns => (index + columns).min(last),
        "up" => index.saturating_sub(columns),
        "left" => index.saturating_sub(1),
        "right" if !(index + 1).is_multiple_of(columns) => (index + 1).min(last),
        "pageUp" => index.saturating_sub(columns * 3),
        "pageDown" => (index + columns * 3).min(last),
        _ => index.min(last),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{DeviceKind, Inset};
    use ui_model::navigation::NavigationLayout;

    fn test_ctx(width: f32, height: f32, tv: bool) -> UiContext {
        let device = if tv {
            DeviceKind::AndroidTv
        } else {
            DeviceKind::Handheld
        };
        UiContext::from_metrics(
            device,
            device.default_input(),
            Size {
                width: px(width),
                height: px(height),
            },
            Inset::ZERO,
            None,
        )
    }

    #[allow(clippy::unwrap_used)]
    pub(super) fn sample_page(id: u64) -> catalog::Page {
        use app_core::links::{VideoId, VideoLink};
        use std::num::{NonZeroU32, NonZeroU64};
        let card = Card {
            target: Target::Online(VideoLink {
                id: VideoId::Av(NonZeroU64::new(id).unwrap()),
                part: None,
                start: None,
            }),
            title: String::new(),
            owner: String::new(),
            cover: None,
            views: None,
            duration: None,
            progress: None,
            document: None,
            post: None,
            published: None,
            owner_id: None,
            danmaku: None,
            history_key: None,
            badge: None,
        };
        catalog::Page {
            items: vec![card],
            next: Some(Cursor::Page(NonZeroU32::new(2).unwrap())),
        }
    }

    #[test]
    fn related_creator_only_leaves_the_grid_when_other_results_remain() {
        let creator = || {
            let mut page = sample_page(1);
            page.items[0].target = Target::Creator(std::num::NonZeroU64::MIN.into());
            page
        };
        let mut rows = Rows::default();
        rows.append(creator());
        rows.collect_related();
        assert!(rows.related.is_none());
        assert_eq!(rows.items.len(), 1);
        let original = rows.items[0].clone();
        rows.append(sample_page(2));
        rows.collect_related();
        assert!(
            rows.related
                .as_ref()
                .is_some_and(|row| Rc::ptr_eq(row, &original))
        );
        assert!(matches!(rows.items[0].target, Target::Online(_)));
        assert!(rows.keys.contains(&original.target.key()));
        rows.append(creator());
        assert_eq!(rows.items.len(), 1);
        assert_eq!(rows.keys.len(), 2);
    }

    #[test]
    fn desktop_channels_keep_separate_routes_and_reading_positions() {
        let mut tabs = Tabs::default();
        let home = Browse::Home(Home::Popular);
        let anime = Browse::Channel(Channel::Schedule {
            day: 4,
            label: "周四".into(),
        });
        let film = Browse::Home(Home::Film);
        for (i, route) in [home.clone(), anime.clone(), film.clone()]
            .into_iter()
            .enumerate()
        {
            let mut rows = Rows::default();
            rows.append(sample_page(i as u64 + 1));
            let slot = Tabs::workspace(&route).unwrap();
            tabs.workspaces[slot] = Some(SavedTab {
                route,
                rows,
                geometry: Geometry::from_policy(
                    test_ctx(1280., 800., false),
                    false,
                    NavigationLayout::Sidebar,
                    9,
                    CardDensity::ALL[1],
                ),
                first: 0,
                anchor: 0,
                identity: None,
                offset: 100. * i as f32,
            });
        }
        let other = Browse::Home(Home::Recommended);
        assert!(tabs.enter(&other, UiFamily::LargeScreen).is_none());
        let mut restored = tabs.saved.front().unwrap().clone();
        restored.route = other.clone();
        restored.offset = 400.;
        tabs.workspaces[0] = Some(restored);
        assert!(tabs.last(Tab::Feed(Home::Popular)) == home);
        assert!(tabs.restore_section(Primary::Home, Home::Popular) == other);
        let restored = tabs.enter(&home, UiFamily::LargeScreen).unwrap();
        assert_eq!(restored.offset, 0.);
        tabs.workspaces[0] = Some(restored);
        for (item, route, expected) in [
            (Primary::Film, film, 200.),
            (Primary::Anime, anime, 100.),
            (Primary::Home, home, 0.),
        ] {
            assert!(tabs.restore_section(item, Home::Recommended) == route);
            assert_eq!(navigation::destination(&route, UiFamily::LargeScreen), item);
            assert_eq!(
                navigation::destination(&route, UiFamily::Phone),
                Primary::Home
            );
            assert_eq!(
                tabs.enter(&route, UiFamily::LargeScreen).unwrap().offset,
                expected
            );
        }
        assert_eq!(tabs.active, Tab::Feed(Home::Popular));
    }

    #[test]
    fn only_tablet_search_adds_a_reset_focus_stop_to_filtered_queries() {
        let mut query = mobile_client::search::Query::default();
        let last = |query: &mobile_client::search::Query| {
            [
                test_ctx(412., 915., false),
                test_ctx(1280., 800., false),
                test_ctx(960., 540., true),
            ]
            .map(|ctx| filters::last(ctx, query))
        };
        let [phone, tablet, tv] = last(&query);
        query.published(Some(7));
        assert_eq!(last(&query), [phone, tablet + 1, tv]);
        query.reset_filters();
        assert_eq!(last(&query), [phone, tablet, tv]);
    }

    #[test]
    fn density_adapts_to_the_available_content_width() {
        let columns = |width, height, tv| {
            let c = test_ctx(width, height, tv);
            CardDensity::ALL
                .map(|d| Geometry::from_policy(c, false, NavigationLayout::Sidebar, 7, d).columns)
        };
        assert_eq!(columns(412., 915., false), [3, 2, 1]);
        assert_eq!(columns(1280., 800., false), [5, 4, 3]);
        assert_eq!(columns(960., 540., true), [4, 3, 2]);
        assert_eq!(columns(1920., 1080., true), [6, 5, 4]);
        for width in (300..=2200).step_by(11) {
            for tv in [false, true] {
                for portrait in [false, true] {
                    let c = test_ctx(width as f32, 800., tv);
                    let [dense, normal, wide] = CardDensity::ALL.map(|d| {
                        Geometry::from_policy(c, portrait, NavigationLayout::Sidebar, 7, d)
                    });
                    assert!(dense.columns >= normal.columns && normal.columns >= wide.columns);
                    assert!(
                        dense.width > 0.
                            && dense.width <= normal.width
                            && normal.width <= wide.width
                    );
                    assert!(dense.estimated.is_finite());
                }
            }
        }
    }

    #[test]
    fn refreshed_recommendations_are_unique_and_empty_filtered_pages_need_a_user_step() {
        let mut rows = Rows::default();
        for id in 1..=450 {
            rows.append(sample_page(id));
        }
        let mut page = sample_page(100);
        page.items.extend(sample_page(999).items);
        rows.prepend_recommendations(page);
        assert_eq!(rows.items.len(), 384);
        assert_eq!(rows.keys.len(), rows.items.len());
        assert_eq!(rows.items[0].target.key(), "av100/1");
        assert_eq!(rows.items[1].target.key(), "av999/1");
        assert_eq!(rows.items[2].target.key(), "av1/1");
        let page = catalog::Page {
            items: vec![],
            next: Some(Cursor::Recommendation(13)),
        };
        rows.append(page.clone());
        assert!(rows.tail.is_paused() && rows.tail.has_more());
        rows.append(page);
        assert!(!rows.tail.is_paused() && !rows.tail.has_more());
    }

    #[test]
    fn filtered_social_pages_require_a_user_step_and_cannot_spin_on_the_same_cursor() {
        let next = serde_json::from_value::<Cursor>(serde_json::json!({
            "Social":{"reader":null, "stream":{"Timeline":"Pictures"}, "effective_sort":null, "page":3, "offset":"test"}
        })).expect("test continuation");
        let mut rows = Rows::default();
        let page = catalog::Page {
            items: Vec::new(),
            next: Some(next.clone()),
        };
        rows.append(page.clone());
        assert!(rows.tail.is_paused());
        assert_eq!(rows.tail.cursor(), Some(&next));
        rows.append(page);
        assert!(!rows.tail.is_paused());
        assert!(!rows.tail.has_more());
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn duplicate_continuation_stops_and_restoring_a_tab_keeps_its_page() {
        let mut tabs = Tabs::default();
        let mut rows = Rows::default();
        rows.append(sample_page(7));
        rows.append(sample_page(8));
        assert_eq!(rows.items.len(), 2);
        assert!(rows.tail.has_more());
        tabs.stash(SavedTab {
            identity: None,
            route: Browse::Home(Home::Popular),
            rows,
            geometry: Geometry::from_policy(
                test_ctx(1080., 608., true),
                false,
                NavigationLayout::Sidebar,
                7,
                CardDensity::Standard,
            ),
            anchor: 1,
            first: 0,
            offset: 75.,
        });
        assert!(tabs.take(&Browse::Home(Home::Film)).is_none());
        let mut saved = tabs.take(&Browse::Home(Home::Popular)).unwrap();
        assert_eq!(saved.rows.items[saved.anchor].target.key(), "av8/1");
        assert_eq!(saved.offset, 75.);
        saved.rows.append(sample_page(8));
        assert_eq!(saved.rows.items.len(), 2);
        assert_eq!(saved.rows.tail.cursor(), None);
    }

    #[test]
    fn switching_tabs_remembers_the_active_channel_without_overwriting_its_parent() {
        let mut tabs = Tabs::default();
        let parent = Browse::Home(Home::Ranking);
        let channel = Browse::Channel(Channel::Rank(app_core::feed::RankCategory::Tech));
        for (route, id) in [(parent.clone(), 1), (channel.clone(), 2)] {
            let mut rows = Rows::default();
            rows.append(sample_page(id));
            tabs.stash(SavedTab {
                identity: None,
                route,
                rows,
                geometry: Geometry::from_policy(
                    test_ctx(960., 540., true),
                    false,
                    NavigationLayout::Sidebar,
                    7,
                    CardDensity::Standard,
                ),
                anchor: 0,
                first: 0,
                offset: 0.,
            });
        }
        assert!(tabs.take(&Browse::Home(Home::Weekly)).is_none());
        assert_eq!(tabs.active, Tab::Feed(Home::Weekly));
        assert!(tabs.last(Tab::Feed(Home::Ranking)) == channel);
        let saved = tabs.take(&channel).expect("channel grid");
        assert_eq!(saved.rows.items[0].target.key(), "av2/1");
        assert_eq!(tabs.active, Tab::Feed(Home::Ranking));
        assert!(tabs.last(Tab::Feed(Home::Ranking)) == parent);
        let original = tabs.take(&parent).expect("parent grid");
        assert_eq!(original.rows.items[0].target.key(), "av1/1");
    }

    #[test]
    fn tab_uses_the_same_card_identity_as_enter_across_rows_and_disabled_rails() {
        use Focus::*;
        let chrome = [
            Tool(1),
            Filter(0),
            Rail(Primary::Home),
            Rail(Primary::History),
        ];
        assert_eq!(tab_move(Card(0), true, 4, &chrome), Card(1));
        assert_eq!(tab_move(Card(0), false, 4, &chrome), Rail(Primary::History));
        assert_eq!(
            tab_move(Rail(Primary::Home), true, 4, &chrome),
            Rail(Primary::History)
        );
        assert_eq!(tab_move(Card(3), true, 4, &chrome), Tool(1));
        assert_eq!(tab_move(Tool(1), false, 4, &chrome), Card(3));
    }

    #[test]
    fn dpad_keeps_columns_and_reaches_a_short_last_row() {
        assert_eq!(grid_move(3, 10, 4, "right"), 3);
        assert_eq!(grid_move(7, 10, 4, "down"), 9);
        assert_eq!(grid_move(8, 10, 4, "down"), 8);
        assert_eq!(grid_move(9, 10, 4, "up"), 5);
        assert_eq!(grid_move(7, 1000, 4, "pageDown"), 19);
    }
}
