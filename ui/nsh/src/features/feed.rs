mod actions;
mod anime;
mod areas;
mod card;
mod channels;
mod confirm;
mod continue_watching;
mod creator;
mod discovery;
mod filters;
mod following;
mod grid_width;
mod history;
mod incoming;
mod index;
mod keyboard;
mod large_screen;
mod later;
mod library;
#[cfg(test)]
mod listen_test;
mod live_following;
mod live_preview;
#[cfg(test)]
mod live_test;
mod mine;
mod modular;
mod navigation;
pub(in crate::features) mod notifications;
mod pgc_home;
mod phone;
mod phone_tabs;
mod ranking;
#[cfg(test)]
mod space_dm_test;
mod travel;
use navigation::Chrome;
pub(super) use navigation::PageRail;
mod playlist;
mod relations;
#[cfg(feature = "screenshots")]
pub(crate) mod screenshots;
pub(super) mod social;
mod social_card;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
};

use app_core::{feed::preferences::FeedPrefs, snapshots::SnapshotLoad};
use nsh_client::catalog::{self, Browse, Card, Channel, Cursor, Home, Target};
use nsh_client::preferences::CardDensity;
use nsh_client::snapshots;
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
const REFRESH_TOOL: usize = SEARCH_TOOL + 1;
const FORWARD_TOOL: usize = SEARCH_TOOL + 6;
const GLOBAL_TOOL: usize = SEARCH_TOOL + 7;
const BACK_TOOL: usize = SEARCH_TOOL + 2;
const DIRECTORY_TOOL: usize = SEARCH_TOOL + 8;
const MEDIA_TOOL: usize = SEARCH_TOOL + 9;
const FIND_TOOL: usize = SEARCH_TOOL + 3;
const RECORD_TOOL: usize = SEARCH_TOOL + 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sheet {
    Library(library::Mode),
    FavoriteDirectory,
    FavoriteFolder(Option<std::num::NonZeroU64>),
    FavoriteFolderActions(app_core::favorites::SubscriptionId),
    FavoriteShare(std::num::NonZeroU64),
    FavoriteDeleteConfirm(std::num::NonZeroU64),
    FavoriteFolderOrder,
    FavoriteResourceOrder(std::num::NonZeroU64),
    FavoriteNote(usize),
    FavoriteBatch,
    WatchLaterBatch,
    WatchLaterCleanup(Option<library::CleanupMode>),
    CloudHistoryConfirm(bool),
    FollowGroups(std::num::NonZeroU64),
    AssignFollowGroups(std::num::NonZeroU64),
    RelationBatchConfirm(
        std::num::NonZeroU64,
        ui_nsh_widgets::relations::RelationBatchAction,
    ),
    RelationUser(std::num::NonZeroU64, nsh_client::creator::Shelf),
    RemoveFan(std::num::NonZeroU64),
    ReportUser(std::num::NonZeroU64),
    Space,
    Social,
    Post(usize),
    Find,
    Ranks,
    Weeks,
    Section(usize),
    Playlist(Option<usize>),
    Card(usize),
    Follow(usize),
    FollowSort,
    MineCard(mine::Rail, usize),
    Shortcuts,
    Filters(Option<usize>),
    Index(index::Page),
    Downloads,
    Account,
    AccountFor(app_core::accounts::Purpose),
    Notifications,
    NotificationsFor(app_core::messages::NoticeKind),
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
    Author(usize),
    Topics,
    Related(bool),
    Anime(anime::Entry),
    LiveFollowing(live_following::Entry),
    Continue(usize),
    Card(usize),
}

#[derive(Clone, Default)]
struct Rows {
    discovery: Option<discovery::Snapshot>,
    pgc_discovery: Option<pgc_home::Snapshot>,
    history: Option<std::sync::Arc<nsh_client::library::HistoryPage>>,
    bios: nsh_client::search::Bios,
    favorite_ids: nsh_client::library::ResourceIds,
    watch_later_aids: nsh_client::library::WatchLaterIds,
    follows: nsh_client::series::FollowMap,
    follow_total: Option<usize>,
    favorite_overlap_until: Option<std::num::NonZeroU32>,
    issue: Option<app_core::feed::WeeklyIssue>,
    order: Option<nsh_client::social::Order>,
    documents: nsh_client::article::PostCache,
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
            && (matches!(
                page.next,
                Some(Cursor::Social(_) | Cursor::Uploads(_) | Cursor::Index(_))
            ) || (empty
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

fn phone_subpage(route: &Browse) -> bool {
    chart(route)
        || discovery::subpage(route)
        || discovery::personal(route)
        || matches!(
            route,
            Browse::Channel(Channel::Following(_) | Channel::Index(..))
        )
}

fn same_phone_subpage(a: &Browse, b: &Browse) -> bool {
    (chart(a) && chart(b))
        || (discovery::subpage(a) && discovery::subpage(b))
        || (discovery::personal(a) && discovery::personal(b))
        || matches!(
            (a, b),
            (
                Browse::Channel(Channel::Following(x)),
                Browse::Channel(Channel::Following(y))
            ) if x.kind == y.kind
        )
        || matches!(
            (a, b),
            (
                Browse::Channel(Channel::Index(..)),
                Browse::Channel(Channel::Index(..))
            )
        )
}

fn subpage_slide(old: &Browse, new: &Browse) -> Option<f32> {
    match (old, new) {
        (Browse::Live(..), Browse::Live(..)) => {
            let from = discovery::personal_index(old)?;
            let to = discovery::personal_index(new)?;
            (from != to).then(|| crate::kit::transition::ordered(&from, &to))
        }
        (Browse::Search(a), Browse::Search(b)) => {
            let delta = filters::slide(a, b);
            (delta != 0.).then_some(delta)
        }
        (Browse::Channel(Channel::Following(a)), Browse::Channel(Channel::Following(b))) => {
            channels::follow_slide(a, b)
        }
        (
            Browse::Library(nsh_client::library::Query::Category(a), _),
            Browse::Library(nsh_client::library::Query::Category(b), _),
        ) => library::favorites::category_slide(*a, *b),
        (Browse::Creator(a), Browse::Creator(b)) if a.mine && b.mine && a.at.uid == b.at.uid => {
            mine::space::secondary_slide(a.at.shelf, b.at.shelf)
        }
        _ => library::history_slide(old, new),
    }
}

fn tv_home_grid(ctx: UiContext, route: &Browse) -> bool {
    ctx.is_tv() && route.tab().is_some() && !route.portrait()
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
            Self::Live => Browse::Live(nsh_client::live::Browse::Hot, "热门".into()),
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
    social: Option<nsh_client::social::Filter>,
    last_search: Option<Browse>,
    last_watch_later: Option<Browse>,
    last_favorites: Option<Browse>,
    last_history: Option<Browse>,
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
        for slot in [
            &mut self.last_search,
            &mut self.last_watch_later,
            &mut self.last_favorites,
            &mut self.last_history,
        ] {
            if slot.as_ref().is_some_and(|route| !keep(route)) {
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
            .take(6)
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
    Restricted(String),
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
            Self::Idle | Self::Loading { .. } | Self::Restricted(_) => None,
        }
    }

    fn restricted(&self) -> Option<&str> {
        match self {
            Self::Restricted(message) => Some(message.as_str()),
            Self::Idle | Self::Loading { .. } | Self::Failed { .. } => None,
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
            | Self::Restricted(_)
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
            Self::Idle | Self::Loading { .. } | Self::Restricted(_) => false,
        }
    }

    fn retry_mode(&self) -> Option<Load> {
        match self {
            Self::Failed { mode, .. } => Some(*mode),
            Self::Idle | Self::Loading { .. } | Self::Restricted(_) => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::features) struct Browser {
    pasted_link: Signal<Option<nsh_client::incoming::Incoming>>,
    shell: Shell,
    route: Signal<Browse>,
    rows: Stored<Rows>,
    tabs: Stored<Tabs>,
    prepared_home: Stored<Option<Recent<(FeedPrefs, snapshots::Opening)>>>,
    home_tabs: ScrollableTabs,
    sections: channels::Sections,
    search_tabs: ScrollableTabs,
    filter_anchors: [ElementRef; 4],
    previous: Stored<VecDeque<Origin>>,
    forward: Stored<VecDeque<Origin>>,
    creator: creator::Header,
    space: mine::space::Space,
    later: later::Later,
    social: social::Header,
    follows: relations::Follows,
    following: following::Following,
    live_following: live_following::Following,
    live_home: discovery::Home,
    live_preview: live_preview::Preview,
    pgc_home: pgc_home::Home,
    anime: anime::Featured,
    continue_watching: continue_watching::ContinueWatching,
    offset: Stored<f32>,
    away: Signal<bool>,
    restore: Task,
    history: history::Manager,
    history_sections: Memo<Option<Rc<history::Sections>>>,
    watch_later_removing: Signal<HashSet<String>>,
    watch_later_pref: Task,
    watch_later_batch: library::WatchLaterBatch,
    cloud_history: library::CloudHistory,
    dismissed: Signal<HashMap<String, Option<nsh_client::catalog::feed::FeedbackReceipt>>>,
    undo_request: Task,
    confirm: confirm::Confirm,
    count: Signal<usize>,
    revision: Signal<u64>,
    list: ElementRef,
    visible: Stored<Option<(usize, usize)>>,
    viewable_lines: Stored<Option<(usize, usize)>>,
    grid_reveal: crate::kit::reveal::CoverReveal,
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
    search_focus: Signal<u64>,
    phone_downloads: Signal<bool>,
    entered_from_mine: Signal<bool>,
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
        let experience = shell.policy().experience;
        shell.preferences.with(|prefs| {
            Rc::new(Chrome::new(&prefs.navigation, experience, |item| {
                if experience == crate::policy::Experience::Phone {
                    shell.supports_phone(item)
                } else {
                    shell.supports(item)
                }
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
    let anime = anime::Featured::new(shell.family == UiFamily::Phone);
    let count = signal(0);
    let previous_grid = stored(None);
    let geometry = computed(move || {
        let ctx = shell.policy();
        let favorite = route.with(|r| library::favorites::active(ctx, r));
        let directory = route.with(social::directory);
        let density = if route.with(|r| tv_home_grid(ctx, r)) {
            CardDensity::Compact
        } else if directory || ctx.is_tv() {
            CardDensity::Standard
        } else {
            shell.preferences.with(|p| p.card_density)
        };
        let primary_count = chrome.with(|nav| nav.primary.len());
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
        let pane = if favorite {
            library::favorites::pane_width(ctx)
        } else {
            0.
        };
        let mut geometry = Geometry::for_pane(
            pane,
            ctx,
            kind,
            if in_chart.get() { 0 } else { primary_count },
            density,
            previous,
        );
        previous_grid.replace(Some((kind, density, geometry.columns as u16)));
        if ctx.is_phone() && route.get() == Browse::Home(Home::Recommended) {
            geometry.feature_first(ctx, count.get());
        }
        let history_rows = route.with(discovery::is_history)
            || (route.with(|r| library::uses_rows(ctx, r)) && history.list_mode.get());
        let follow_rows = !ctx.is_tv()
            && route.with(|r| matches!(r, Browse::Channel(Channel::Following(_))))
            && anime.list_mode.get();
        if history_rows || follow_rows || (favorite && favorites.list_mode.get()) {
            geometry.columns = 1;
            geometry.estimated = if follow_rows { 112. } else { 104. };
            let space = ctx.content_width()
                - if geometry.bottom {
                    0.
                } else {
                    ctx.rail_width()
                }
                - pane;
            geometry.margin = ((space - 880.) * 0.5).max(ctx.grid_margin()) - TileMetrics::INSET;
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
                    social::large_geometry(
                        &mut geometry,
                        ctx,
                        route.with(social::timeline),
                        grid_width.manual_dynamics(shell),
                    );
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
    });
    let rows = stored(Rows::default());
    let revision = signal(0);
    Browser {
        pasted_link: signal_with(None, SignalEquals::Never),
        shell,
        route,
        rows,
        prepared_home: stored(None),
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
        later: later::Later::new(),
        social: social::Header::new(),
        follows: relations::Follows::new(),
        following: following::Following::new(),
        live_following: live_following::Following::new(),
        live_home: discovery::Home::new(),
        live_preview: live_preview::Preview::new(),
        pgc_home: pgc_home::Home::new(),
        anime,
        continue_watching: continue_watching::ContinueWatching::new(),
        offset: stored(0.),
        away: signal(false),
        restore: Task::new(),
        history,
        watch_later_removing: signal(HashSet::new()),
        watch_later_pref: Task::new(),
        watch_later_batch: library::WatchLaterBatch::new(),
        cloud_history: library::CloudHistory::new(),
        dismissed: signal(HashMap::new()),
        undo_request: Task::new(),
        confirm: confirm::Confirm::new(),
        count,
        revision,
        list: element_ref(),
        visible: stored(None),
        viewable_lines: stored(None),
        grid_reveal: crate::kit::reveal::CoverReveal::new(6),
        grid_width,
        favorites,
        geometry,
        history_sections: computed(move || {
            if shell.tv || !route.with(library::history) || count.get() == 0 {
                return None;
            }
            revision.get();
            let columns = geometry.get().columns;
            Some(Rc::new(rows.with(|rows| {
                history::Sections::new(
                    rows.items.iter().map(|card| card.viewed_at),
                    columns,
                    chrono::Local::now().date_naive(),
                )
            })))
        }),
        focus: signal(Focus::Card(0)),
        rail_origin: stored(Focus::Card(0)),
        mine_state: mine::State::new(),
        mine_focus: stored(None),
        load: signal(FeedLoad::Idle),
        request: Task::new(),
        collection_request: Task::new(),
        search: signal(false),
        search_focus: signal(0),
        phone_downloads: signal(false),
        entered_from_mine: signal(false),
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
    shell.web.bind_handlers(
        move |target| {
            b.sheet.set(None);
            b.open(target);
        },
        move |message| b.notify(message),
    );
    let root = view().size_full();
    #[cfg(feature = "screenshots")]
    let root = if let Some(route) = shell.screenshot_route.get() {
        screenshots::open(root, b, &route)
    } else {
        b.fetch(Load::Open);
        root
    };
    #[cfg(not(feature = "screenshots"))]
    b.fetch(Load::Open);
    b.mine_state.observe_account(shell);
    if !shell.tv {
        b.follows.observe(b);
    }
    if !shell.tv {
        b.anime.listen(b);
    }
    if !shell.tv {
        spawn(async move {
            loop {
                let id = next_notification_press().await;
                let Some(target) = nsh_client::messages::NotificationTarget::decode(&id) else {
                    continue;
                };
                match target {
                    nsh_client::messages::NotificationTarget::Direct(uid) => {
                        b.sheet.set(Some(Sheet::Chat(uid)));
                    }
                    nsh_client::messages::NotificationTarget::Notice(kind) => {
                        b.sheet.set(Some(Sheet::NotificationsFor(kind)));
                    }
                }
            }
        });
    }
    if shell.policy_untracked().is_tv() {
        b.continue_watching.listen(b);
    }
    if shell.supports_keyboard_navigation() {
        b.confirm.listen(b);
    }
    b.history.listen(b);
    b.listen_for_shortcuts();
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
            b.scroll_to_card(index, 0.4, 0.);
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
                if shell.policy_untracked().is_tv()
                    && b.route.get_untracked() == Browse::Home(Home::Recommended)
                {
                    b.continue_watching.load(b, false);
                }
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
    effect(move || {
        if b.detail.is_open() {
            if shell.policy_untracked().is_tablet()
                && b.detail
                    .route
                    .with_untracked(|route| matches!(route, detail::DetailRoute::Open { .. }))
            {
                b.forward.with(VecDeque::clear);
            }
            b.departed.replace(None);
            return;
        }
        b.live_following.finish_playback();
        b.detail_focus.set(None);
        if !b.search.get() && b.sheet.get().is_none() {
            untracked(|| {
                if let Some(path) = b.departed.replace(None) {
                    b.detail.restore(path);
                }
            });
        }
    });
    let can_back = computed(move || {
        shell.web.visible()
            || b.detail.is_open()
            || b.detail.audio_queue_open.get()
            || b.gallery.visible()
            || b.sheet.get().is_some()
            || b.search.get()
            || b.phone_downloads.get()
            || b.away.get()
            || (shell.tv && matches!(b.focus.get(), Focus::Rail(_)))
            || (shell.family == UiFamily::Phone && b.route.with(chart))
            || (shell.family == UiFamily::LargeScreen && b.can_travel(false))
            || !matches!(b.route.get(), Browse::Home(_))
    });
    if shell.caps.system_menu {
        effect(move || crate::host::post(crate::host::CAN_BACK, Value::Bool(can_back.get())));
    }
    effect(move || {
        if shell.identity_epoch.get() > 0 {
            untracked(|| {
                b.detail.close_audio();
                b.departed.replace(None);
                b.sections.clear();
                b.tabs.with(|tabs| tabs.retain(|_| false));
                b.tabs.with(|tabs| tabs.social = None);
                b.search.set(false);
                b.mine_focus.replace(None);
                b.space.clear();
                b.follows.clear_management();
                b.following.clear();
                b.live_following.clear();
                b.live_home.clear();
                b.pgc_home.clear();
                b.anime.clear();
                b.continue_watching.clear();
                b.favorites.clear();
                b.watch_later_batch.finish();
                b.cloud_history.clear();
                b.previous.with(VecDeque::clear);
                b.forward.with(VecDeque::clear);
                b.detail.clear_forward();
                if let Some(reset) = b.route.with_untracked(|r| {
                    if !shell.tv && library::history(r) {
                        return Some(Browser::initial_history(shell));
                    }
                    social::reset_account(r, shell.caps.secure_storage, shell.tv)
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
    shell.on_key(move |key| {
        if b.detail.is_open_untracked()
            || b.detail.audio_key(key)
            || b.detail.audio_queue_open.get_untracked()
            || b.sheet.get_untracked().is_some()
            || b.search.get_untracked()
        {
            return;
        }
        b.key(key);
    });
    let root = kit::back::root(
        root,
        shell.ui_ctx,
        move || can_back.get(),
        move || !can_back.get() || shell.web.visible() || b.gallery.visible(),
    );
    on_back_press(move || b.back());

    // B12: Hide Browse container with `.invisible()` (View.INVISIBLE on Android)
    // when covered by opaque fullscreen overlays so scroll/focus state is
    // preserved while preventing uiautomator node bleed-through. Keep Browse
    // visible behind translucent sheets and dialogs.
    let index_opaque = signal(false);
    let opaque_covered = move || {
        shell.web.visible()
            || b.detail.is_open()
            || b.gallery.visible()
            || b.page_open()
            || (shell.family == UiFamily::LargeScreen && !shell.tv && b.search.get())
    };
    let wallpaper_covered =
        move || shell.web.visible() || b.detail.is_open() || b.gallery.visible();
    let ctx = shell.ui_ctx;
    let rail_page = move || {
        ctx.get().is_tablet()
            && matches!(
                b.sheet.get(),
                Some(
                    Sheet::Settings
                        | Sheet::Notifications
                        | Sheet::NotificationsFor(_)
                        | Sheet::Chat(_)
                )
            )
    };

    root.bg(tokens::BG)
        .child(crate::theme::local::wallpaper_hidden(wallpaper_covered))
        .child(
            view()
                .flex_1()
                .flex_col()
                .accessibility_elements_hidden(move || b.covered())
                .map(crate::kit::transition::reveal(
                    ctx,
                    move || !rail_page() && opaque_covered(),
                    move || {
                        (!rail_page() && b.sheet.get().is_some())
                            || b.history.confirming()
                            || b.detail.audio_queue_open.get()
                    },
                ))
                .pointer_events(move || {
                    if matches!(b.sheet.get(), Some(Sheet::Index(_))) {
                        PointerEvents::None
                    } else {
                        PointerEvents::Auto
                    }
                })
                .style_when(
                    move || {
                        opaque_covered()
                            && (!matches!(b.sheet.get(), Some(Sheet::Index(_)))
                                || index_opaque.get())
                    },
                    |s| s.invisible(),
                )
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
                    .pb(move || {
                        let policy = ctx.get();
                        let nav = if b.geometry.get().bottom {
                            policy.bottom_nav_height()
                        } else {
                            0.
                        };
                        px(policy.overscan_padding().bottom + nav + tokens::space::LG)
                    })
                    .child(ui_nsh_widgets::status::toast(ctx, message)),
            )
        }))
        .child(b.history.dialog(b))
        .child(when(
            move || b.search.get() && shell.family == UiFamily::LargeScreen,
            move || b.global_search(),
        ))
        .child(dynamic(move || {
            let close = move || b.sheet.set(None);
            b.sheet.get().map(|sheet| {
                untracked(|| {
                    let surface = if matches!(sheet, Sheet::Index(_)) {
                        kit::back::page(index::surface(index_opaque))
                    } else if b.page_open()
                        && !rail_page()
                        && !matches!(sheet, Sheet::Account | Sheet::AccountFor(_))
                    {
                        kit::back::page(kit::transition::page(ctx).bg(tokens::BG))
                    } else {
                        view()
                    };
                    let content = match sheet {
                        Sheet::Find => b.find().into_element(),
                        Sheet::Library(mode) => library::page(b, mode).into_element(),
                        Sheet::FavoriteDirectory => b.favorites.sheet(b).into_element(),
                        Sheet::FavoriteBatch => b.favorites.batch(b).into_element(),
                        Sheet::FavoriteFolder(id) => b.favorites.editor(b, id).into_element(),
                        Sheet::FavoriteFolderActions(id) => {
                            b.favorites.folder_actions(b, id).into_element()
                        }
                        Sheet::FavoriteShare(id) => b.favorites.share_sheet(b, id).into_element(),
                        Sheet::FavoriteDeleteConfirm(id) => {
                            b.favorites.delete_confirm(b, id).into_element()
                        }
                        Sheet::FavoriteFolderOrder => {
                            b.favorites.folder_order_sheet(b).into_element()
                        }
                        Sheet::FavoriteResourceOrder(folder) => {
                            b.favorites.resource_order_sheet(b, folder).into_element()
                        }
                        Sheet::FavoriteNote(index) => {
                            library::favorites::note(b, index).into_element()
                        }
                        Sheet::WatchLaterBatch => b.watch_later_batch.batch_sheet(b).into_element(),
                        Sheet::WatchLaterCleanup(mode) => {
                            b.watch_later_batch.cleanup_sheet(b, mode).into_element()
                        }
                        Sheet::CloudHistoryConfirm(clear_all) => {
                            b.cloud_history.confirm_sheet(b, clear_all).into_element()
                        }
                        Sheet::FollowGroups(uid) => b.follows.groups_sheet(b, uid).into_element(),
                        Sheet::AssignFollowGroups(uid) => {
                            b.follows.assign_groups_sheet(b, uid).into_element()
                        }
                        Sheet::RelationBatchConfirm(uid, action) => {
                            b.follows.confirm_batch_sheet(b, uid, action).into_element()
                        }
                        Sheet::RelationUser(uid, shelf) => {
                            b.follows.user_menu(b, uid, shelf).into_element()
                        }
                        Sheet::RemoveFan(uid) => {
                            b.follows.confirm_remove_fan(b, uid).into_element()
                        }
                        Sheet::ReportUser(uid) => {
                            b.follows.report_user_sheet(b, uid).into_element()
                        }
                        Sheet::Space if b.route.with(mine::space::own) => {
                            b.space.menu(b).into_element()
                        }
                        Sheet::Space => creator::more(b).into_element(),
                        Sheet::Social => social::more(b).into_element(),
                        Sheet::Post(i) => social::post_menu(b, i).into_element(),
                        Sheet::Index(page) => index::page(b, page).into_element(),
                        Sheet::Section(i) => b.sections.options(b, i).into_element(),
                        Sheet::Ranks => ranking::sheet(b).into_element(),
                        Sheet::Weeks => channels::weeks(b).into_element(),
                        Sheet::MineCard(rail, index) => b.mine_actions(rail, index).into_element(),
                        Sheet::Card(index) => actions::page(b, index).into_element(),
                        Sheet::Follow(index) => b.anime.follow_sheet(b, index).into_element(),
                        Sheet::FollowSort => b.anime.sort_sheet(b).into_element(),
                        Sheet::Playlist(index) => playlist::page(b, index).into_element(),
                        Sheet::Filters(group) => filters::page(b, group).into_element(),
                        Sheet::Downloads if shell.caps.offline => {
                            downloads::page(shell, b, move || b.detail.is_open(), b.detail, close)
                                .into_element()
                        }
                        Sheet::Downloads => view().into_element(),
                        Sheet::Recording => settings::recording(shell, close).into_element(),
                        Sheet::Feed if !shell.tv => {
                            settings::feed::page(shell, close).into_element()
                        }
                        Sheet::Feed => view().into_element(),

                        Sheet::Notifications | Sheet::NotificationsFor(_) | Sheet::Chat(_)
                            if shell.tv =>
                        {
                            view().into_element()
                        }
                        Sheet::Notifications => {
                            notifications::page(b, None, None, close).into_element()
                        }
                        Sheet::NotificationsFor(kind) => {
                            notifications::page(b, None, Some(kind), close).into_element()
                        }
                        Sheet::Chat(uid) => {
                            notifications::page(b, Some(uid), None, close).into_element()
                        }
                        Sheet::Settings => settings::page(shell, b, close).into_element(),
                        Sheet::Shortcuts => super::shortcuts::help(shell, close).into_element(),
                        Sheet::AccountFor(purpose) => {
                            account::scoped_page(shell, Some(b), true, Some(purpose), close)
                                .into_element()
                        }
                        Sheet::Account => account::page(shell, Some(b), true, close).into_element(),
                    };
                    surface.absolute().inset_0().child(content)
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
        .child(b.anime.undo_toast(b))
        .child(b.detail.audio_queue(shell))
        .child(b.gallery.view())
        .child(shell.web.view(shell))
        .child(shell.caps.incoming.then(|| incoming::listen(b)))
}

impl Browser {
    pub(super) fn remove_relation_cards(
        self,
        removed: &std::collections::BTreeSet<std::num::NonZeroU64>,
    ) {
        if removed.is_empty() {
            return;
        }
        if self.load.with_untracked(FeedLoad::is_loading) {
            self.request.cancel();
            self.load.set(FeedLoad::Idle);
        }
        self.remove_cards(|card| card.owner_id.is_some_and(|uid| removed.contains(&uid)));
    }

    fn adjacent(&self, room: std::num::NonZeroU64, forward: bool) -> Option<usize> {
        if self.live_following.playing(room) {
            return self.live_following.adjacent(room, forward);
        }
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
            if self.live_following.playing(room) {
                return self.live_following.open(self, index);
            }
            self.anchor.replace(index);
            self.scroll_to_card(index, 0.5, 0.);
            self.show(index);
            if index + 3 >= self.count.get_untracked() {
                self.fetch(Load::More);
            }
        }
    }

    fn scroll_to_card(self, index: usize, position: f32, offset: f32) {
        let layout = self.geometry.get_untracked();
        if layout.featured && index == 0 {
            self.list.scroll_to_offset(px(0.), false);
        } else {
            let list_pos = if self.shell.family == UiFamily::Phone
                && self.route.with_untracked(discovery::active)
            {
                discovery::position(self, index)
            } else if self.shell.family == UiFamily::Phone
                && self.route.with_untracked(pgc_home::active)
            {
                pgc_home::position(self, index)
            } else if self.route.with_untracked(social::posts) {
                index / layout.columns.max(1)
            } else {
                self.history_sections.with_untracked(|s| {
                    s.as_ref()
                        .map_or_else(|| layout.list_index(index), |g| g.position(index))
                })
            };
            self.list
                .scroll_to_index(list_pos as u32, Percentage(position), px(offset), false);
        }
    }

    fn scrolled(self, offset: f32) {
        let y = offset.max(0.);
        self.offset.replace(y);
        self.away.set(offset > 4.);
        if y > 1. {
            self.grid_reveal.on_scroll();
        }
    }

    fn prefetch_grid_range(self, start: usize, end: usize) {
        if start >= end {
            return;
        }
        let mut layout = self.geometry.get_untracked();
        let ctx = self.shell.policy_untracked();
        self.rows.with(|rows| {
            if self
                .route
                .with_untracked(|route| matches!(route, Browse::Home(Home::Recommended)))
            {
                layout.feature_first(ctx, rows.items.len());
            }
            for (index, card) in rows.items.iter().enumerate().skip(start).take(end - start) {
                let (width, portrait) = layout.card_metrics(ctx, index).cover_size();
                if let Some(url) = catalog::cover_url(card.cover.as_deref(), width, portrait) {
                    drop(prefetch_image(url));
                }
            }
        });
    }

    fn reset(self) {
        self.favorites.expanded.set(false);
        self.creator.reset();
        self.social.reset();
        self.reset_grid();
    }

    fn cancel_grid_work(self) {
        self.collection_request.cancel();
        self.favorites.finish_batch();
        self.watch_later_batch.finish();
        self.cloud_history.finish();
        self.follows.clear_selection_for_route();
        self.confirm.cancel();
        self.history.reset();
        self.request.cancel();
        self.anime.cancel();
        self.continue_watching.cancel();
        self.following.cancel();
        self.live_following.cancel();
        self.live_preview.stop();
        self.restore.cancel();
    }

    fn reset_grid(self) {
        self.cancel_grid_work();
        self.rows.replace(Rows::default());
        self.count.set(0);
        self.visible.replace(None);
        modular::reset_viewable_to_top(self.viewable_lines);
        self.grid_reveal.reset();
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
        if refresh {
            self.later.invalidate();
        }
        if self.shell.family == UiFamily::LargeScreen {
            self.sections.load(self, route, refresh);
        }
        if library::favorites::active(self.shell.policy_untracked(), route) {
            self.favorites.load(self, refresh);
        }
        if library::cloud_history(route) {
            self.cloud_history.load_status(self);
        }
        match route {
            Browse::Live(section, _)
                if matches!(section, nsh_client::live::Browse::Hot)
                    || (self.shell.family == UiFamily::Phone && !discovery::personal(route)) =>
            {
                if self.shell.family != UiFamily::Phone
                    || (!discovery::subpage(route)
                        && self
                            .shell
                            .preferences
                            .with_untracked(|p| p.live_home.following))
                {
                    self.live_following.load(self, refresh)
                }
            }
            Browse::Home(Home::Recommended) => self.continue_watching.load(self, refresh),
            Browse::Home(Home::Anime) => {
                if self.shell.family != UiFamily::Phone
                    || self.shell.preferences.with_untracked(|p| {
                        p.pgc_home(app_core::pgc_browse::BrowseKind::Anime)
                            .continue_watching
                    })
                {
                    self.anime
                        .load(self, app_core::pgc_browse::BrowseKind::Anime, refresh)
                }
            }
            Browse::Home(Home::Film) => {
                if self.shell.family != UiFamily::Phone
                    || self.shell.preferences.with_untracked(|p| {
                        p.pgc_home(app_core::pgc_browse::BrowseKind::Film)
                            .continue_watching
                    })
                {
                    self.anime
                        .load(self, app_core::pgc_browse::BrowseKind::Film, refresh)
                }
            }
            Browse::Creator(query) if query.mine => {
                self.space.load(self, query.at.uid, refresh);
                if !self.shell.policy_untracked().is_tv() && query.at.shelf.is_following() {
                    self.follows.load_groups(self, query.at.uid, refresh);
                }
            }
            Browse::Creator(query) => {
                self.creator.load(self.shell, query.at.uid, refresh);
                if refresh {
                    self.follows.refresh_creator();
                }
            }
            Browse::Social(query) => {
                if self.shell.caps.secure_storage && social::timeline(route) {
                    self.following.load(self, refresh);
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
            self.watch_later_batch.finish();
            self.cloud_history.finish();
            self.history.cancel_update();
            if self.history.editing.get_untracked() && !self.history.confirming() {
                self.history.back();
            }
            if let Browse::Creator(query) = &route
                && !self.shell.tv
                && matches!(
                    query.at.shelf,
                    nsh_client::creator::Shelf::Start | nsh_client::creator::Shelf::Overview
                )
            {
                if mode == Load::Refresh {
                    self.follows.refresh_creator();
                }
                self.creator.enter(self, query.clone(), mode);
                return;
            }
            self.load_header(&route, mode == Load::Refresh);
            if library::favorites::active(self.shell.policy_untracked(), &route)
                && route == library::section(2)
            {
                return;
            }
            if mine::space::account(&route).is_some() {
                if mode == Load::Refresh {
                    self.space.refresh_account();
                }
                return;
            }
        }
        if self.shell.family == UiFamily::Phone
            && let Browse::Live(
                section @ (nsh_client::live::Browse::Hot | nsh_client::live::Browse::Ranking),
                _,
            ) = &route
        {
            self.live_home
                .load(self, mode, *section == nsh_client::live::Browse::Ranking);
            return;
        }
        if self.shell.family == UiFamily::Phone
            && let Browse::Home(tab @ (Home::Anime | Home::Film)) = &route
        {
            let kind = if *tab == Home::Anime {
                app_core::pgc_browse::BrowseKind::Anime
            } else {
                app_core::pgc_browse::BrowseKind::Film
            };
            self.pgc_home.load(self, kind, mode);
            return;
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
                        && self.shell.family == UiFamily::LargeScreen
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
                Ok(route) => {
                    let cloud = !self.shell.tv
                        && (library::cloud_history(&route) || discovery::is_history(&route));
                    let load_mode = if mode == Load::Refresh {
                        SnapshotLoad::Refresh
                    } else {
                        SnapshotLoad::Open
                    };
                    let result = if cloud {
                        let previous = if append {
                            self.rows.with(|r| r.history.clone())
                        } else {
                            None
                        };
                        catalog::load_history_with_mode(
                            &client,
                            route.clone(),
                            cursor,
                            previous,
                            load_mode,
                        )
                        .await
                    } else {
                        catalog::load(
                            &client,
                            route.clone(),
                            cursor,
                            prefs.clone(),
                            mode == Load::Refresh,
                        )
                        .await
                    };
                    match result {
                        Ok(loaded) => {
                            let identity = loaded.identity;
                            if append && self.history.identity.get() != identity {
                                Err(RequestError::Unavailable("内容库账号已切换，请刷新".into()))
                            } else if !append && mode == Load::Open && loaded.stale {
                                self.display(loaded, Load::Open);
                                self.load.set(FeedLoad::Idle);
                                let refreshed = catalog::load_with_priority(
                                    &client,
                                    route,
                                    None,
                                    prefs,
                                    true,
                                    Priority::Background,
                                )
                                .await;
                                match refreshed {
                                    Ok(fresh) => {
                                        let engaged = self.detail.is_open_untracked()
                                            || self.away.get_untracked()
                                            || !matches!(
                                                self.focus.get_untracked(),
                                                Focus::Card(0)
                                            );
                                        Ok((!engaged).then_some(fresh))
                                    }
                                    Err(error) => {
                                        log::warn!("browse revalidate: {}", error.diagnostic());
                                        Ok(None)
                                    }
                                }
                            } else {
                                Ok(Some(loaded))
                            }
                        }
                        Err(error) => Err(error),
                    }
                }
            };
            match result {
                Err(error) => {
                    log::warn!("browse: {}", error.diagnostic());
                    let route = self.route.get_untracked();
                    let restricted = match &route {
                        Browse::Creator(q) if q.at.shelf == nsh_client::creator::Shelf::Medals => {
                            Some(if q.mine {
                                "暂未公开粉丝勋章"
                            } else {
                                "UP 主未公开粉丝勋章"
                            })
                        }
                        Browse::Creator(q) if q.at.shelf == nsh_client::creator::Shelf::Mutual => {
                            Some("对方的关注列表不可见。")
                        }
                        _ => None,
                    };
                    if let Some(message) = restricted
                        && matches!(error, RequestError::PermissionDenied)
                    {
                        self.rows.replace(Rows::default());
                        self.count.set(0);
                        self.focus.set(Focus::Card(0));
                        self.load.set(FeedLoad::Restricted(message.into()));
                        return;
                    }
                    let needs_sign_in = error.needs_sign_in()
                        && (restricted.is_some()
                            || matches!(
                                route,
                                Browse::Library(..)
                                    | Browse::Social(_)
                                    | Browse::Live(
                                        nsh_client::live::Browse::Following
                                            | nsh_client::live::Browse::History,
                                        _
                                    )
                                    | Browse::Channel(Channel::Following(_))
                            ));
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
        let prepared = self.prepared_home.replace(None).filter(|entry| {
            mode == Load::Open
                && entry
                    .get(self.shell.identity_epoch.get_untracked())
                    .is_some_and(|(selection, opening)| {
                        selection == &prefs && opening.ticket.home() == tab
                    })
        });
        let opening = if let Some(entry) = prepared {
            entry.value.1
        } else if self.shell.family == UiFamily::Phone
            && tab == Home::Recommended
            && mode == Load::Open
        {
            let selection = prefs.clone();
            match client
                .read(Priority::Interactive, move |app| {
                    snapshots::recommendations(app, &selection)
                })
                .await?
            {
                snapshots::Recommendations::Fetched(page) => return Ok(Some(page)),
                snapshots::Recommendations::Cached(opening) => opening,
            }
        } else {
            let selection = prefs.clone();
            let mode = if mode == Load::Open {
                SnapshotLoad::Open
            } else {
                SnapshotLoad::Refresh
            };
            client
                .read_local(move |app| snapshots::open(app, tab, mode, &selection))
                .await?
        };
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
            if opening.stale {
                self.load.set(FeedLoad::Idle);
                if tab == Home::Recommended && self.shell.family == UiFamily::Phone {
                    next_frame().await;
                }
            }
        }
        if !opening.refresh {
            return Ok(None);
        }
        let mut page = match client
            .read(Priority::page(opening.stale), move |app| {
                snapshots::fetch(app, opening.ticket, prefs, refresh)
            })
            .await
        {
            Ok(page) => page,
            Err(error) if opening.stale && self.count.get_untracked() > 0 => {
                log::warn!("home revalidate: {}", error.diagnostic());
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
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

    fn filter_blocked(self, page: &mut catalog::Page) {
        if self.route.with_untracked(Browse::filters_creators) {
            self.shell.platform_blocks.with(|blocked| {
                page.items
                    .retain(|card| card.owner_id.is_none_or(|uid| !blocked.contains(&uid)));
            });
        }
    }

    fn display(self, mut loaded: catalog::Loaded, mode: Load) {
        self.filter_blocked(&mut loaded.page);
        let append = mode == Load::More;
        if !append
            && matches!(
                self.sheet.get_untracked(),
                Some(Sheet::Card(_) | Sheet::Post(_) | Sheet::Playlist(_))
            )
        {
            return;
        }
        self.history.identity.replace(loaded.identity);
        if !append && !self.shell.tv {
            self.cloud_history.remember_categories(self, &loaded);
        }
        if !self.shell.tv
            && loaded.identity == Some(app_core::accounts::Identity::Guest)
            && let Browse::Library(
                nsh_client::library::Query::History {
                    merged: true,
                    keyword,
                    ..
                },
                _,
            ) = self.route.get_untracked()
        {
            self.route.set(Browse::History(keyword));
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
                rows.follow_total = loaded.follow_total;
            }
            rows.history = loaded.history;
            if let Some(order) = loaded.order {
                if let Some(previous) = rows.order.as_mut() {
                    previous.folded |= order.folded;
                } else {
                    rows.order = Some(order);
                }
            }
            rows.append(loaded.page);
            rows.bios.extend(loaded.bios);
            for (key, meta) in loaded.follows {
                if rows.keys.contains(&key) {
                    rows.follows.insert(key, meta);
                }
            }
            for (key,id) in loaded.favorite_ids {
                if rows.keys.contains(&key) {
                    rows.favorite_ids.entry(key).or_insert(id);
                }
            }
            for (key, aid) in loaded.watch_later_aids {
                if rows.keys.contains(&key) {
                    rows.watch_later_aids.entry(key).or_insert(aid);
                }
            }
            if !append && self.shell.family==UiFamily::LargeScreen && self.route.with_untracked(|r|matches!(r,Browse::Search(q) if q.category==app_core::search::Category::All)) {
                rows.collect_related();
            }
            rows.items.len()
        });
        let layout = self.geometry.get_untracked();
        let cols = layout.columns.max(1);
        let visible_rows = if self.shell.family == UiFamily::LargeScreen {
            4
        } else {
            5
        };
        self.grid_reveal.set_grid_layout(cols, visible_rows);
        if !append {
            if !retain {
                self.dismissed.update(|map| map.clear());
            }
            self.grid_reveal.reset_viewport();
            self.revision.update(|n| *n += 1);
            self.list.scroll_to_offset(px(0.), false);
            self.anchor.replace(0);
            self.scrolled(0.);
            if matches!(self.focus.get_untracked(), Focus::Card(_)) {
                self.focus.set(Focus::Card(0));
            }
            if self.shell.family == UiFamily::LargeScreen {
                self.prefetch_grid_range(0, (cols * visible_rows).min(count));
            } else if self
                .route
                .with_untracked(|route| matches!(route, Browse::Home(Home::Recommended)))
            {
                self.prefetch_grid_range(0, (1 + cols * 2).min(count));
            }
        }
        self.count.set(count);
        if append && self.route.with_untracked(library::history) {
            self.revision.update(|v| *v += 1);
        }
        if self.shell.family == UiFamily::Phone && self.route.with_untracked(discovery::active) {
            self.live_home.filter(self);
        }
        log::info!("browse ready items={count}");
    }

    fn capture(self, route: Browse) -> SavedTab {
        let mut rows = self.rows.replace(Rows::default());
        rows.header_focus = match self.focus.get_untracked() {
            focus @ (Focus::Related(_)
            | Focus::Anime(_)
            | Focus::LiveFollowing(_)
            | Focus::Continue(_)) => Some(focus),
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
        let focus = match saved.rows.header_focus {
            Some(Focus::Continue(i)) => self
                .continue_watching
                .resolve_focus(i)
                .unwrap_or(Focus::Card(anchor)),
            Some(focus) => focus,
            None => Focus::Card(anchor),
        };
        self.rows.replace(saved.rows);
        if self.shell.family == UiFamily::Phone && self.route.with_untracked(discovery::active) {
            self.count.set(count);
            self.live_home.filter(self);
            if self.rows.with(|r| {
                r.discovery
                    .as_ref()
                    .is_some_and(discovery::Snapshot::pending)
            }) {
                self.live_home.resume(self, Load::Open);
            }
        }
        if self.shell.family == UiFamily::Phone && self.route.with_untracked(pgc_home::active) {
            self.count.set(count);
            self.pgc_home.apply(self);
            if let Some(kind) = self.route.with_untracked(pgc_home::route_kind)
                && self.rows.with(|r| {
                    r.pgc_discovery
                        .as_ref()
                        .is_some_and(pgc_home::Snapshot::pending)
                })
            {
                self.pgc_home.resume(self, kind, Load::Open);
            }
        }
        let count = self.rows.with(|r| r.items.len());
        self.focus.set(focus);
        self.anchor.replace(anchor);
        self.scrolled(saved.offset);
        self.count.set(count);
        self.revision.update(|n| *n += 1);
        if untracked(|| self.geometry.get()) == saved.geometry {
            self.list.scroll_to_offset(px(saved.offset), false);
        }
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
                self.scroll_to_card(index, 0.25, 0.);
            }
        });
        log::info!("grid restored items={count} anchor={anchor}");
    }

    fn initial_history(shell: Shell) -> Browse {
        if shell.tv
            || !shell.caps.secure_storage
            || !shell.preferences.with_untracked(|p| p.watch_sync)
        {
            return Browse::History(String::new());
        }
        Browse::Library(
            nsh_client::library::Query::History {
                merged: true,
                category: Default::default(),
                keyword: String::new(),
            },
            String::new(),
        )
    }

    fn history_page(self) {
        self.go(Self::initial_history(self.shell));
    }

    fn history_account(self) -> bool {
        self.revision.get();
        self.load.get();
        matches!(
            self.history.identity.get(),
            Some(app_core::accounts::Identity::Saved(_))
        )
    }

    fn go(self, route: Browse) {
        self.navigate(route, None)
    }

    fn covered(self) -> bool {
        self.detail.is_open()
            || self.detail.audio_queue_open.get()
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
        if self.shell.family == UiFamily::Phone && phone_subpage(&route) {
            if swipe == Swipe::Previous
                && x <= self.shell.policy_untracked().overscan_padding().left + 24.
            {
                self.back();
                return;
            }
            if let Browse::Channel(Channel::Following(query)) = route {
                channels::swipe_following(self, query, swipe);
            } else if let Some(index) = discovery::personal_index(&route) {
                discovery::swipe_personal(self, index, swipe);
            } else {
                ranking::swipe(self, &route, swipe);
            }
            return;
        }
        if let Some(tab) = Tab::of(&route) {
            let nav = self.chrome.get_untracked();
            if let Some(index) = swipe.index(&nav.tabs, nav.primary_tab(tab)) {
                self.home(nav.tabs[index]);
            }
        } else if !self.shell.tv && library::history(&route) {
            library::swipe_history(self, &route, swipe);
        } else if library::favorites::active(self.shell.policy_untracked(), &route) {
            self.favorites.swipe(self, &route, swipe);
        } else if let Some((current, _)) = library::controls(&route, self.shell.caps.secure_storage)
        {
            let next = if self.shell.family == UiFamily::LargeScreen {
                library::swipe_target(
                    swipe,
                    current,
                    self.shell.caps.secure_storage,
                    self.shell.tv,
                )
            } else {
                swipe.adjacent(
                    current,
                    library::phone_sections(self.shell.caps.secure_storage),
                )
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
        self.phone_downloads.set(false);
        if self.shell.family == UiFamily::Phone
            && !matches!(route, Browse::History(_) | Browse::Library(..))
        {
            self.entered_from_mine.set(false);
        }
        let old = self.route.get_untracked();
        if old == Browse::Mine && route == old {
            self.focus.set(self.mine_start());
            return;
        }
        if old == route {
            self.focus.set(self.top_focus());
            self.anchor.replace(0);
            if self.away.get_untracked() {
                self.list.scroll_to_offset(px(0.), true);
            } else {
                self.fetch(Load::Refresh);
            }
            return;
        }
        if self.shell.family == UiFamily::Phone && same_phone_subpage(&route, &old) {
            self.reset_grid();
            self.route.set(route);
            if let Some(page) = prepared {
                self.display(page.into(), Load::Open);
            } else {
                self.fetch(Load::Open);
            }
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
            && !phone_subpage(&old)
            && (old.tab().is_some()
                || matches!(
                    old,
                    Browse::Live(..) | Browse::Search(_) | Browse::History(_) | Browse::Library(..)
                )
                || social::phone_index(&old).is_some())
        {
            let saved = self.capture(old);
            self.tabs.with(|tabs| tabs.stash(saved));
        }
        let saved = (self.shell.family == UiFamily::Phone || !matches!(route, Browse::Live(..)))
            .then(|| {
                self.tabs
                    .with(|tabs| tabs.enter(&route, self.shell.family))
                    .or_else(|| self.section_snapshot(&route))
            })
            .flatten();
        let same_creator = self.route.with_untracked(|previous| {
            matches!(
                (previous, &route),
                (Browse::Creator(a), Browse::Creator(b))
                    if !a.mine && !b.mine && a.at.uid == b.at.uid
            )
        });
        if saved.is_some() {
            self.favorites.expanded.set(false);
            if !same_creator {
                self.creator.reset();
            }
            self.social.reset();
            self.cancel_grid_work();
            self.visible.replace(None);
            self.load.set(FeedLoad::Idle);
        } else if self.shell.policy_untracked().is_tablet() && same_creator {
            self.reset_grid();
        } else {
            self.reset();
        }
        self.route.set(route.clone());
        if self.shell.family == UiFamily::Phone {
            self.tabs.with(|tabs| match &route {
                Browse::Social(nsh_client::social::Query {
                    stream: nsh_client::social::Stream::Timeline(filter),
                    ..
                }) => tabs.social = Some(*filter),
                Browse::Search(_) => tabs.last_search = Some(route.clone()),
                _ if !self.entered_from_mine.get_untracked() => {
                    match navigation::destination(&route, UiFamily::Phone) {
                        Primary::WatchLater => tabs.last_watch_later = Some(route.clone()),
                        Primary::Favorites => tabs.last_favorites = Some(route.clone()),
                        Primary::History => tabs.last_history = Some(route.clone()),
                        _ => {}
                    }
                }
                _ => {}
            });
        }
        if let Some(saved) = saved {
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
            && q.at.shelf == nsh_client::creator::Shelf::Start
            && self.shell.tv
        {
            q.at.shelf = nsh_client::creator::Shelf::Videos;
        }
        let old = self.route.get_untracked();
        if matches!((&old,&route),(Browse::Creator(a),Browse::Creator(b)) if a.at == b.at && a.mine == b.mine)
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
            Browse::Creator(q) if matches!(q.at.shelf, nsh_client::creator::Shelf::List(_)) => {
                q.caption = title_for(Target::Creator(q.at));
                q.mine = matches!(&old, Browse::Creator(parent) if parent.mine && parent.at.uid == q.at.uid);
            }
            Browse::Social(q) => {
                if q.title.is_empty()
                    && let Some(link) = q.stream.link()
                {
                    q.title = title_for(Target::Social(link));
                }
                if self.shell.tv {
                    social::restrict_tv(q);
                }
            }
            _ => {}
        }
        self.remember_visit(old, video);
        let reset_creator = match &route {
            Browse::Creator(q) if !q.mine => self.creator.owner.get() != Some(q.at.uid),
            _ => true,
        };
        if reset_creator {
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
                nsh_client::creator::Shelf::List(
                    app_core::space::content::CollectionId::Season(_)
                        | app_core::space::content::CollectionId::Series(_)
                        | app_core::space::content::CollectionId::SubscribedSeason(_)
                )
            )
            && let Some(guard) = nsh_client::history::recording(
                self.shell.preferences.with_untracked(|p| p.remember()),
            )
        {
            let place = *place;
            let sync = self.shell.preferences.with_untracked(|p| p.watch_sync);
            let route = self.route.get_untracked();
            self.shell.load(
                self.collection_request,
                Priority::Playback,
                move |app| nsh_client::playlist::Queue::open_collection(app, place, sync, guard),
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
            self.shell.open_web(
                crate::features::web::WebRequest::bilibili(format!(
                    "https://www.bilibili.com/cheese/play/ss{id}"
                ))
                .title("课程")
                .on_error(move |msg| self.notify(msg.to_owned())),
            );
        } else if let Some(route) = target.grid() {
            self.open_grid(route, None);
        } else {
            self.detail.start(target);
        }
    }

    fn show(self, index: usize) {
        if self.history.toggle(self, index) || self.favorites.toggle(self, index) {
            return;
        }
        if self.watch_later_batch.toggle(self, index) {
            return;
        }
        if self.cloud_history.toggle(self, index) {
            return;
        }
        if self.follows.toggle(self, index) {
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
            if self
                .dismissed
                .with_untracked(|map| map.contains_key(&target.key()))
            {
                return;
            }
            self.focus.set(Focus::Card(index));
            if matches!(target, Target::Note(_)) {
                if !self.shell.tv {
                    self.sheet.set(Some(Sheet::FavoriteNote(index)));
                }
            } else if let Target::Reading(source) = &target
                && let Some(document) = self.rows.with(|rows| rows.documents.get(*source))
            {
                if !self.shell.tv {
                    self.detail.read(document);
                }
            } else if !(self.shell.tv
                && matches!(
                    target,
                    Target::Reading(_) | Target::Social(nsh_client::social::Link::Topic(_))
                ))
            {
                if matches!(target, Target::Online(_)) {
                    let watch_later = self.route.with_untracked(library::watch_later);
                    if let Some(mut queue) = self.feed_queue(index) {
                        self.collection_request.cancel();
                        queue.watch_later = watch_later;
                        self.detail.start_queue(queue);
                        return;
                    }
                    if watch_later {
                        self.detail.start_watch_later(target);
                        return;
                    }
                }
                if let Some(meta) = self
                    .rows
                    .with(|rows| rows.follows.get(&target.key()).cloned())
                    && let Some(resume) = meta.resume
                {
                    self.detail.resume_season(meta.season, resume);
                    return;
                }
                self.open(target);
            }
        } else if self.count.get_untracked() == 0 && !self.load.with_untracked(FeedLoad::is_loading)
        {
            self.empty_action();
        }
    }

    fn empty_action(self) {
        let route = self.route.get_untracked();
        if self.load.with_untracked(FeedLoad::needs_sign_in) && self.shell.caps.secure_storage {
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
        } else if let Browse::Channel(Channel::Following(query)) = &route
            && (query.status.is_some() || query.updates_only)
            && self.rows.with(|rows| rows.follow_total.unwrap_or(0) > 0)
        {
            self.go(Browse::Channel(Channel::Following(
                nsh_client::catalog::channels::FollowQuery {
                    status: None,
                    updates_only: false,
                    ..*query
                },
            )));
        } else if let Browse::Library(
            nsh_client::library::Query::Category(app_core::favorites::FavoriteCategory::Pgc(
                kind,
                _,
            )),
            _,
        ) = &route
            && self.rows.with(|rows| rows.follow_total.unwrap_or(0) > 0)
        {
            let target = Browse::Channel(Channel::Following(
                nsh_client::catalog::channels::FollowQuery::new(*kind, None),
            ));
            if self.shell.family == UiFamily::Phone {
                self.open_grid(target, None);
            } else {
                self.go(target);
            }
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
                Sheet::Index(_)
                    | Sheet::Downloads
                    | Sheet::Settings
                    | Sheet::Account
                    | Sheet::AccountFor(_)
                    | Sheet::Notifications
                    | Sheet::NotificationsFor(_)
                    | Sheet::Chat(_)
            )
        )
    }

    fn back(self) -> bool {
        if self.shell.web.key("back") {
            return true;
        }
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
        } else if self.phone_downloads.get_untracked() {
            self.phone_downloads.set(false);
        } else if self.dismiss_tv_rail() {
            return true;
        } else if self.favorites.expanded.get_untracked() {
            self.favorites.expanded.set(false);
            self.focus.set(Focus::Filter(0));
        } else if self.favorites.finish_batch()
            || self.watch_later_batch.finish()
            || self.cloud_history.finish()
            || self.follows.finish_batch()
        {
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
        } else if self.shell.family == UiFamily::Phone
            && self.route.with_untracked(mine::space::own)
        {
            self.go(Browse::Mine);
        } else if self.shell.family == UiFamily::Phone && self.route.with_untracked(chart) {
            self.home(Tab::Feed(Home::Popular));
        } else if let Browse::Channel(channel) = self.route.get_untracked() {
            self.go(Browse::Home(channel.tab()));
        } else if self.shell.family == UiFamily::Phone
            && self.route.with_untracked(|r| {
                matches!(
                    navigation::destination(r, self.shell.family),
                    Primary::History | Primary::WatchLater | Primary::Favorites
                )
            })
            && !self.phone_library_root_untracked()
        {
            self.go(Browse::Mine);
        } else if self.shell.family == UiFamily::Phone
            && matches!(self.route.get_untracked(), Browse::Search(_))
        {
            self.tabs.with(|tabs| tabs.last_search = None);
            self.home(self.tabs.with(|tabs| tabs.active));
        } else if self.shell.family == UiFamily::Phone
            && matches!(self.route.get_untracked(), Browse::Live(..))
        {
            let last = self.tabs.with(|tabs| tabs.last_feed);
            self.home(Tab::Feed(last));
        } else if !matches!(self.route.get_untracked(), Browse::Home(_)) {
            self.home(self.tabs.with(|tabs| tabs.active));
        } else if self.away.get_untracked() {
            self.focus.set(self.top_focus());
            self.list.scroll_to_offset(px(0.), true);
        } else {
            return false;
        }
        true
    }

    fn top_focus(self) -> Focus {
        if self.shell.policy_untracked().is_tv()
            && self.route.get_untracked() == Browse::Home(Home::Recommended)
            && !self.continue_watching.is_empty()
        {
            Focus::Continue(0)
        } else {
            Focus::Card(0)
        }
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
            DIRECTORY_TOOL if self.route.with_untracked(Browse::tab) == Some(Home::Ranking) => {
                self.sheet.set(Some(Sheet::Ranks))
            }
            DIRECTORY_TOOL => self.sheet.set(Some(Sheet::FavoriteDirectory)),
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
                    if self.history.editing.get_untracked() {
                        self.history.back();
                    } else {
                        self.history.editing.set(true);
                    }
                    if self.history.editing.get_untracked() {
                        self.focus.set(Focus::Card(
                            self.anchor.get().min(self.count.get_untracked() - 1),
                        ));
                    }
                }
            }
            LIVE_TOOL => self.home(Tab::Live),
            SEARCH_TOOL
                if self.shell.policy_untracked().is_tablet()
                    && matches!(self.route.get_untracked(), Browse::Live(..)) =>
            {
                self.sheet.set(Some(Sheet::Find))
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
                        && !(self.shell.policy_untracked().is_tablet()
                            && library::favorites::active(self.shell.policy_untracked(), r))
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

    fn home_tools(self, nav: &Chrome) -> Vec<usize> {
        let mut list: Vec<usize> = nav.tabs.iter().copied().map(navigation::tool).collect();
        if self.shell.family == UiFamily::LargeScreen {
            list.push(SEARCH_TOOL);
        }
        list
    }

    fn key(self, key: &str) {
        if self.shell.web.key(key) {
            return;
        }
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
                crate::host::post(crate::host::FINISH, Value::Null);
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
        let is_search_results =
            self.shell.family == UiFamily::Phone && matches!(route, Browse::Search(_));
        let filter = match &route {
            Browse::Search(query) => Some((filters::index(query), filters::last(ctx, query))),
            Browse::Creator(q) if q.mine => Some(self.space.controls(self, q)),
            Browse::Creator(q) => Some(self.creator.controls(self, q.at.shelf)),
            Browse::Social(_) if self.shell.tv => None,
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
        let section = (self.shell.family == UiFamily::LargeScreen
            || matches!(route, Browse::Channel(Channel::Following(_))))
        .then(|| self.sections.range(&route))
        .flatten();
        let has_related = self.rows.with(|r| r.related.is_some());
        let pgc_kind = if self.shell.family == UiFamily::LargeScreen {
            match route {
                Browse::Home(Home::Anime) => Some(app_core::pgc_browse::BrowseKind::Anime),
                Browse::Home(Home::Film) => Some(app_core::pgc_browse::BrowseKind::Film),
                _ => None,
            }
        } else {
            None
        };
        let live_following = matches!(route, Browse::Live(nsh_client::live::Browse::Hot, _))
            && self.live_following.has_items();
        let continue_len = if ctx.is_tv() && route == Browse::Home(Home::Recommended) {
            self.continue_watching.len()
        } else {
            0
        };
        let has_continue = continue_len > 0;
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
                self.following.last(ctx.experience)
            } else {
                None
            };
        let guest = timeline && self.load.with_untracked(FeedLoad::needs_sign_in);
        let phone_rank = self.shell.family == UiFamily::Phone && route.tab() == Some(Home::Ranking);
        let mut tools: Vec<usize> = if phone_rank {
            vec![BACK_TOOL, DIRECTORY_TOOL]
        } else if timeline_tab.is_some() {
            Vec::new()
        } else if self.shell.family == UiFamily::Phone && library::favorites::active(ctx, &route) {
            let mut list = Vec::new();
            if !self.favorites.selecting.get_untracked() {
                list.push(BACK_TOOL);
                if !self.load.with_untracked(FeedLoad::needs_sign_in)
                    && library::keyword(&route).is_none_or(str::is_empty)
                {
                    list.push(DIRECTORY_TOOL);
                }
            }
            list
        } else if matches!(route, Browse::History(_)) && !self.history.editing.get_untracked() {
            let mut list = vec![BACK_TOOL, FIND_TOOL];
            if n > 0 {
                list.push(SEARCH_TOOL);
            }
            list
        } else if active_rail != Primary::Home
            && (self.shell.family == UiFamily::LargeScreen || active_rail != Primary::Live)
        {
            let mut list = vec![BACK_TOOL];
            if self.shell.family == UiFamily::LargeScreen
                || !matches!(route, Browse::Creator(_))
                || creator::searchable(&route)
            {
                list.push(SEARCH_TOOL);
            }
            list
        } else {
            self.home_tools(&nav)
        };
        let desktop = self.shell.family == UiFamily::LargeScreen;
        let is_library = matches!(
            active_rail,
            Primary::History | Primary::WatchLater | Primary::Favorites
        );
        if self.phone_library_root_untracked() {
            tools.retain(|&id| id != BACK_TOOL);
        }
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
            Primary::History | Primary::WatchLater | Primary::Favorites
                if (!desktop && !self.phone_library_root_untracked()) || self.can_travel(false) =>
            {
                BACK_TOOL
            }
            _ if tools.contains(&DIRECTORY_TOOL) => DIRECTORY_TOOL,
            _ if tools.contains(&SEARCH_TOOL) => SEARCH_TOOL,
            _ => BACK_TOOL,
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
        let inline = phone_rank || timeline_tab.is_some() || untracked(|| self.inline_sections());
        let toolbar = || {
            let mut row: Vec<_> = tools.iter().copied().map(Focus::Tool).collect();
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
            (_, "tab" | "shiftTab") if !had_keys => restore(),
            (_, "tab" | "shiftTab") => {
                let mut chrome: Vec<_> = if is_search_results && !desktop {
                    let mut row = vec![Focus::Tool(BACK_TOOL), Focus::Tool(SEARCH_TOOL)];
                    if let Some((_, last)) = filter {
                        row.extend((0..=last).map(Focus::Filter));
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
                if guest && !self.shell.tv {
                    chrome.push(Focus::Topics);
                }
                chrome.extend(nav.primary.iter().copied().map(Focus::Rail));
                if has_related {
                    chrome.extend([Focus::Related(true), Focus::Related(false)]);
                }
                if let Some(kind) = pgc_kind {
                    chrome.extend(self.anime.entries(kind));
                }
                if has_continue {
                    chrome.extend((0..continue_len).map(Focus::Continue));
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
                if is_library
                    || (active_rail == Primary::Social
                        && self.shell.policy_untracked().is_tablet())
                    || creator::searchable(&route) =>
            {
                return self.select_tool(FIND_TOOL);
            }
            (_, "search") => return self.search.set(true),
            (Focus::Tool(i), "menu")
                if !self.shell.tv
                    && matches!(Home::ALL.get(i), Some(Home::Recommended | Home::Popular)) =>
            {
                return self.sheet.set(Some(Sheet::Feed));
            }
            (_, "menu") if desktop && section.is_some() => {
                Focus::Section(section.map_or(0, |s| s.0))
            }
            (_, "menu") if phone_rank => return self.sheet.set(Some(Sheet::Ranks)),
            (_, "menu") if !desktop && route.tab() == Some(Home::Weekly) => {
                return self.sheet.set(Some(Sheet::Weeks));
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
            (Focus::Anime(entry), "ok") => {
                if let Some(kind) = pgc_kind {
                    return self.anime.open(self, kind, entry);
                }
                current
            }
            (Focus::Anime(entry), _) => {
                if let Some(kind) = pgc_kind {
                    self.anime.step(kind, entry, key, rail_focus)
                } else {
                    current
                }
            }
            (Focus::Tool(_) | Focus::Filter(_), "down") if pgc_kind.is_some() => {
                Focus::Anime(anime::Entry::All)
            }
            (Focus::Card(i), "up") if i < columns && pgc_kind.is_some() => {
                Focus::Anime(anime::Entry::Index)
            }
            (Focus::LiveFollowing(entry), "ok") => {
                return self.live_following.activate(self, entry);
            }
            (Focus::LiveFollowing(entry), _) => {
                self.live_following.step(entry, key, rail_focus, n > 0)
            }
            (Focus::Tool(_) | Focus::Filter(_), "down") if live_following => {
                self.live_following.entries()[0]
            }
            (Focus::Card(i), "up") if i < columns && live_following => self
                .live_following
                .entries()
                .get(1)
                .copied()
                .unwrap_or(Focus::LiveFollowing(live_following::Entry::All)),
            (Focus::Continue(i), "ok" | "toggle") => return self.continue_watching.open(self, i),
            (Focus::Continue(i), "left") if i > 0 => Focus::Continue(i - 1),
            (Focus::Continue(_), "left") => rail_focus,
            (Focus::Continue(i), "right") => {
                Focus::Continue((i + 1).min(continue_len.saturating_sub(1)))
            }
            (Focus::Continue(_), "up") => Focus::Tool(top),
            (Focus::Continue(i), "down") if n > 0 => {
                Focus::Card(i.min(columns.saturating_sub(1)).min(n - 1))
            }
            (Focus::Continue(_), "down") => current,
            (Focus::Tool(_), "down") if has_continue => {
                Focus::Continue(self.continue_watching.entry_index())
            }
            (Focus::Card(i), "up") if i < columns && has_continue => {
                Focus::Continue(i.min(continue_len - 1))
            }
            (Focus::Tool(_), "down") if desktop && section.is_some() => {
                Focus::Section(section.map_or(0, |s| s.0))
            }
            (Focus::Filter(_), "down") if section.is_some() => {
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
                    && geo.row(i).end >= n =>
            {
                return self.fetch(Load::More);
            }
            (Focus::Topics, "ok") if guest && !self.shell.tv => return self.search_topics(""),
            (Focus::Topics, "left" | "down") => restore(),
            (Focus::Topics, "up") => Focus::Filter(timeline_tab.unwrap_or_default()),
            (Focus::Card(_), "right") if guest && !self.shell.tv => Focus::Topics,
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
            (Focus::Rail(i), "ok") => return self.select_rail(i),
            (Focus::Rail(_), "left") if geo.bottom => nav.adjacent(current, false),
            (Focus::Rail(_), "right") if geo.bottom => nav.adjacent(current, true),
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
            (Focus::Rail(_), "up") => nav.adjacent(current, false),
            (Focus::Rail(_), "down") if !geo.bottom => nav.adjacent(current, true),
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
            (Focus::Tool(BACK_TOOL), "left") if is_search_results => rail_focus,
            (Focus::Tool(BACK_TOOL), "right") if is_search_results => Focus::Tool(SEARCH_TOOL),
            (Focus::Tool(SEARCH_TOOL), "left") if is_search_results => Focus::Tool(BACK_TOOL),
            (Focus::Tool(SEARCH_TOOL), "right") if is_search_results => Focus::Filter(0),
            (Focus::Tool(_), "down") if is_search_results => restore(),
            (Focus::Filter(0), "left") if is_search_results => Focus::Tool(SEARCH_TOOL),
            (Focus::Filter(i), "right")
                if is_search_results && Some(i) == filter.map(|(_, last)| last) =>
            {
                Focus::Filter(i)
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
                if desktop && is_library && filter.is_some_and(|(_, last)| i == last) =>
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
                if is_library {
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
            (Focus::Filter(_), "up") => Focus::Tool(top),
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
            (Focus::Card(i), _) if let Some(groups) = self.history_sections.get_untracked() => {
                let cell = groups.position(i);
                let row = geo.row(cell);
                match key {
                    "up" if row.start == 0 => {
                        filter.map_or(Focus::Tool(top), |(active, _)| Focus::Filter(active))
                    }
                    "left" if row.start == cell => rail_focus,
                    "down"
                        if geo.bottom
                            && row.end >= groups.len()
                            && self.rows.with(|r| !r.tail.has_more()) =>
                    {
                        rail_focus
                    }
                    _ => Focus::Card(groups.nearest(grid_move(geo, cell, groups.len(), key))),
                }
            }
            (Focus::Card(i), "up") if geo.row(i).start == 0 => {
                filter.map_or(Focus::Tool(top), |(active, _)| Focus::Filter(active))
            }
            (Focus::Card(i), "left") if geo.row(i).start == i => rail_focus,
            (Focus::Card(i), "down")
                if geo.bottom
                    && (n == 0
                        || (geo.row(i).end >= n && self.rows.with(|r| !r.tail.has_more()))) =>
            {
                rail_focus
            }
            (Focus::Card(i), _) if n > 0 => Focus::Card(grid_move(geo, i, n, key)),
            _ => return,
        };
        if let Focus::Continue(i) = next {
            self.continue_watching.remember_index(i);
        }
        if matches!(
            next,
            Focus::Related(_) | Focus::Anime(_) | Focus::LiveFollowing(_) | Focus::Continue(_)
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
            let leading = first > 0 && index < first + columns;
            if leading || index + columns > last || (geo.featured && index == 0) {
                let (position, offset) = if tv_home_grid(ctx, &route) {
                    if leading {
                        (0., TileMetrics::INSET)
                    } else {
                        (1., -TileMetrics::INSET)
                    }
                } else {
                    (if index < first + columns { 0.12 } else { 0.82 }, 0.)
                };
                self.scroll_to_card(index, position, offset);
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

    pub(super) fn global_search(self) -> View {
        use nsh_client::search::Destination;
        use search::Selection;

        let query = self.route.with_untracked(|route| match route {
            Browse::Search(query) => query.clone(),
            _ if self.shell.policy_untracked().is_tablet() => nsh_client::search::Query {
                category: self
                    .shell
                    .preferences
                    .with_untracked(|p| p.navigation.search_start),
                ..Default::default()
            },
            _ => Default::default(),
        });
        let finish = move |result: Option<Selection>| match result {
            None => self.search.set(false),
            Some(Selection::Link(link)) => self.pasted_link.set(Some(link)),
            Some(Selection::Topics(term)) => {
                self.search.set(false);
                self.open_grid(
                    Browse::Social(nsh_client::social::Query::topics(&term)),
                    None,
                );
            }
            Some(Selection::Content(Destination::Open(target))) => {
                self.search.set(false);
                if let Some(meta) = self
                    .rows
                    .with(|rows| rows.follows.get(&target.key()).cloned())
                    && let Some(resume) = meta.resume
                {
                    self.detail.resume_season(meta.season, resume);
                    return;
                }
                self.open(target);
            }
            Some(Selection::Content(Destination::Results(query))) => {
                self.search.set(false);
                self.go(Browse::Search(query));
            }
        };
        if self.shell.family == UiFamily::Phone {
            search::global_embedded(self.shell, query, self.search_focus, finish)
        } else {
            search::global(
                self.shell,
                query,
                self.shell
                    .tv
                    .then(|| PageRail::new(Some(self), Primary::Search, || false)),
                finish,
            )
        }
    }

    fn find(self) -> View {
        use search::Area;

        let (area, initial) = self.route.with_untracked(|route| match route {
            Browse::Social(q) => (
                Area::Topics,
                match &q.stream {
                    nsh_client::social::Stream::Topics(keyword) => keyword.clone(),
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
                    if let Some(room) = nsh_client::live::room_input(term) {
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
                Browse::Live(..) => true,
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
                    .child(when(
                        move || self.count.get() > 0,
                        move || self.tool_icon(SEARCH_TOOL, EDIT, "管理历史", "history-edit"),
                    ))
            }),
        )
    }

    fn page_title(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        dynamic(move || {
            let (heading, id) = match self.route.get() {
                Browse::Creator(q) if q.mine => {
                    use nsh_client::creator::{Section, Shelf};
                    let title = if !q.keyword.is_empty() || matches!(q.at.shelf, Shelf::List(_)) {
                        q.title()
                    } else if q.at.shelf.directory()
                        || matches!(
                            q.at.shelf,
                            Shelf::Account(
                                Section::Privacy
                                    | Section::Security
                                    | Section::Coins
                                    | Section::Experience
                            )
                        )
                    {
                        q.at.shelf.label().to_owned()
                    } else {
                        "个人空间".to_owned()
                    };
                    (title, "creator-heading")
                }
                Browse::Creator(q) => (q.title(), "creator-heading"),
                Browse::Social(q) => (
                    if matches!(&q.stream,nsh_client::social::Stream::Topics(s) if s.is_empty()) {
                        "话题广场".to_owned()
                    } else {
                        self.social.title(&q)
                    },
                    "social-heading",
                ),
                Browse::Live(_, name) => (format!("直播  ·  {name}"), "live-heading"),
                Browse::Channel(Channel::Following(query)) => (
                    match query.kind {
                        app_core::pgc_browse::BrowseKind::Anime => "我的追番",
                        app_core::pgc_browse::BrowseKind::Film => "我的追剧",
                    }
                    .to_owned(),
                    "follows-heading",
                ),
                Browse::History(_) if self.history.editing.get() => (
                    (if self.shell.family == UiFamily::Phone {
                        "管理本机历史"
                    } else {
                        "选择记录移除"
                    })
                    .into(),
                    "history-heading",
                ),
                route if !self.shell.tv && library::history(&route) => {
                    (library::history_heading(&route), "history-heading")
                }
                route @ (Browse::History(_) | Browse::Library(..)) => (
                    library::heading(&route, self.shell.caps.secure_storage),
                    "history-heading",
                ),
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
        let failure = computed(move || {
            if b.load.with(FeedLoad::is_refresh_failed) && b.count.get() > 0 {
                return Some("更新失败，已保留原内容");
            }
            if b.route.with(library::history) && !b.load.with(FeedLoad::is_loading) {
                b.revision.get();
                return b.rows.with(|r| r.history.as_ref().and_then(|h| h.warning));
            }
            None
        });
        when(
            move || failure.get().is_some(),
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
                    .label(move || format!("{}。重试", failure.get().unwrap_or_default()))
                    .on_press(move || b.fetch(Load::Refresh))
                    .child(
                        text(move || failure.get().unwrap_or_default())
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
        self.grid_content(directory, posts, header, None)
    }

    fn grid_content(
        self,
        directory: bool,
        posts: bool,
        header: GridHeader,
        preview_offset: Option<f32>,
    ) -> View {
        use crate::kit::status::Notice;
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(Focus::Card(0));
        let geo = self.geometry;
        let phone_live = header == GridHeader::Live && self.shell.family == UiFamily::Phone;
        let phone_pgc = matches!(header, GridHeader::Anime | GridHeader::Film)
            && self.shell.family == UiFamily::Phone;
        let phone_modular = phone_live || phone_pgc;
        let paged = self.in_home_pager();
        let live_lines = computed(move || {
            if phone_live {
                discovery::lines(self)
            } else {
                Vec::new()
            }
        });
        let pgc_lines = computed(move || {
            if phone_pgc {
                pgc_home::lines(self)
            } else {
                Vec::new()
            }
        });
        if phone_modular && preview_offset.is_none() {
            self.viewable_lines.replace(None);
            cleanup(move || {
                self.viewable_lines.replace(None);
            });
            if phone_live {
                effect(move || {
                    live_lines.with(|lines| {
                        if let Some((first, last)) = self.viewable_lines.get() {
                            untracked(|| self.live_home.sync(self, lines, first, last));
                        }
                    });
                });
            }
            if phone_pgc {
                let last_cols = stored(geo.get_untracked().columns);
                effect(move || {
                    let cols = geo.get().columns;
                    if last_cols.replace(cols) != cols
                        && self.rows.with(|r| r.pgc_discovery.is_some())
                    {
                        untracked(|| self.pgc_home.apply(self));
                    }
                });
                effect(move || {
                    pgc_lines.with(|lines| {
                        if let Some((first, last)) = self.viewable_lines.get() {
                            untracked(|| self.pgc_home.sync(self, lines, first, last));
                        }
                    });
                });
            }
        }
        let tv_home = computed(move || self.route.with(|r| tv_home_grid(ctx.get(), r)));
        let layout = move || {
            let g = geo.get();
            ui_nsh_widgets::browse::Grid {
                columns: if posts || phone_modular {
                    1
                } else {
                    g.columns as u32
                },
                estimated_height: g.estimated,
                margin: g.margin,
                gap: if posts { 0. } else { g.spacing },
                row_gap: if phone_modular {
                    0.
                } else if self.shell.family == UiFamily::LargeScreen && !posts && !tv_home.get() {
                    g.metrics.row_gap()
                } else {
                    g.spacing
                },
            }
        };
        let skeleton = computed(move || {
            !directory
                && !posts
                && !ctx.get().is_tv()
                && self.count.get() == 0
                && self.load.with(FeedLoad::is_loading)
                && self.route.with(|route| {
                    matches!(
                        route,
                        Browse::Home(_) | Browse::Live(..) | Browse::Search(_) | Browse::Channel(_)
                    )
                })
        });
        let padding = move || {
            px(if posts {
                0.
            } else if self.shell.family == UiFamily::LargeScreen {
                if self.route.with(|route| {
                    tv_home.get()
                        || matches!(route.tab(), Some(Home::Ranking | Home::Weekly))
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
        };
        #[derive(Hash)]
        enum GridKey {
            Live(discovery::Line),
            Pgc(pgc_home::Line),
            Cell(Result<String, usize>),
            Row(usize, Vec<String>),
        }
        let items = ui_nsh_widgets::browse::grid(
            self.list,
            layout,
            move || {
                self.revision.get();
                if phone_live {
                    return live_lines.with(Vec::len);
                }
                if phone_pgc {
                    return pgc_lines.with(Vec::len);
                }
                if posts {
                    self.count.get().div_ceil(geo.get().columns.max(1))
                } else {
                    self.history_sections.with(|s| {
                        s.as_ref()
                            .map_or_else(|| geo.get().list_index(self.count.get()), |g| g.len())
                    })
                }
            },
            move |i| {
                if phone_live && let Some(line) = live_lines.with(|lines| lines.get(i).copied()) {
                    return GridKey::Live(line);
                }
                if phone_pgc && let Some(line) = pgc_lines.with(|lines| lines.get(i).copied()) {
                    return GridKey::Pgc(line);
                }
                if posts {
                    let cols = geo.get().columns.max(1);
                    let start = i * cols;
                    let keys = self.rows.with(|r| {
                        (start..start + cols)
                            .filter_map(|idx| r.items.get(idx).map(|c| c.target.key()))
                            .collect::<Vec<_>>()
                    });
                    return if keys.is_empty() {
                        GridKey::Cell(Err(i))
                    } else {
                        GridKey::Row(cols, keys)
                    };
                }
                let index = self.history_sections.with(|s| {
                    s.as_ref()
                        .map_or_else(|| Some(geo.get().card_index(i)), |g| g.item(i))
                });
                GridKey::Cell(
                    self.rows
                        .with(|r| r.items.get(index?).map(|c| c.target.key()))
                        .ok_or(i),
                )
            },
            move |at| {
                if phone_live {
                    discovery::line(self, at, live_lines, preview_offset.is_some())
                } else if phone_pgc {
                    pgc_home::line(self, at, pgc_lines, preview_offset.is_some())
                } else if preview_offset.is_some() {
                    self.video_card(move || geo.get().card_index(at.index()), None, false, true)
                } else if posts {
                    self.social_row(at)
                } else {
                    self.card(at, directory)
                }
            },
        )
        .scrollable(move || {
            preview_offset.is_none()
                && !self.covered()
                && (matches!(
                    header,
                    GridHeader::Anime | GridHeader::Film | GridHeader::Live
                ) || !skeleton.get())
        })
        .content_padding_y(padding);
        let popular = move || {
            self.shell.family == UiFamily::Phone && self.route.get() == Browse::Home(Home::Popular)
        };
        let recommendations = self.shell.family == UiFamily::Phone
            && self.route.get() == Browse::Home(Home::Recommended);
        let items = if phone_modular {
            items.sticky_header_indices([0])
        } else if header == GridHeader::Live {
            items.header(self.live_following.header(self, preview_offset.is_none()))
        } else if popular() {
            items.header(when(
                move || self.count.get() > 0 || skeleton.get(),
                move || self.popular_entries(),
            ))
        } else if recommendations {
            items.header(
                when(
                    move || geo.get().featured && self.count.get() > 0,
                    move || self.video_card(|| 0, None, false, preview_offset.is_some()),
                )
                .otherwise(move || {
                    dynamic(move || {
                        if !skeleton.get() {
                            return None;
                        }
                        featured_placeholder(geo.get(), ctx.get())
                            .map(|metrics| view().flex_row().child(metrics.skeleton(false, paged)))
                    })
                }),
            )
        } else if header == GridHeader::Anime {
            items.header(
                self.anime
                    .header(self, app_core::pgc_browse::BrowseKind::Anime),
            )
        } else if header == GridHeader::Film {
            items.header(
                self.anime
                    .header(self, app_core::pgc_browse::BrowseKind::Film),
            )
        } else if header == GridHeader::ContinueWatching {
            items.header(self.continue_watching.header(self))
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
        let loading = dynamic(move || {
            skeleton.get().then(|| {
                let policy = ctx.get();
                let metrics = geo.get().metrics;
                layout()
                    .skeleton(policy.content_height(), move || {
                        metrics.skeleton(policy.is_tablet(), paged)
                    })
                    .when(!paged, crate::kit::transition::skeleton_pulse(ctx))
            })
        });
        if let Some(offset) = preview_offset {
            return view().flex_1().child(items.empty(loading).on_layout(
                move |_: &Bounds<Points>| {
                    if offset > 0. {
                        self.list.scroll_to_offset(px(offset), false);
                    }
                },
            ));
        }
        let pull = animated_value(0.);
        let refreshing = move || self.load.with(FeedLoad::is_refreshing);
        let more = move || {
            if self.load.with_untracked(|l| l.error().is_none())
                && !self.rows.with(|r| r.tail.is_paused())
                && !self.detail.is_open_untracked()
                && self.sheet.get_untracked().is_none()
            {
                self.fetch(Load::More);
            }
        };
        let items = items
            .test_id("videos")
            .on_viewable_items_change(move |v: &ViewableItems| {
                // List visibility follows layout. A successful response by
                // itself does not mean the first card can be selected yet.
                let layout = geo.get_untracked();
                if phone_modular {
                    self.viewable_lines.replace(v.viewable);
                }
                let visible = v
                    .viewable
                    .and_then(|(first, last)| {
                        if phone_live {
                            let lookahead = modular::allows_lookahead(v.previous, (first, last));
                            return live_lines.with_untracked(|lines| {
                                self.live_home.visible(self, lines, first, last, lookahead);
                                let mut cards =
                                    lines.iter().take(last + 1).skip(first).filter_map(|line| {
                                        match line {
                                            discovery::Line::Cards(i, n) => Some((*i, *i + *n - 1)),
                                            _ => None,
                                        }
                                    });
                                let start = cards.next()?;
                                Some((start.0, cards.next_back().unwrap_or(start).1))
                            });
                        }
                        if phone_pgc {
                            let lookahead = modular::allows_lookahead(v.previous, (first, last));
                            return pgc_lines.with_untracked(|lines| {
                                self.pgc_home.visible(self, lines, first, last, lookahead);
                                let mut cards =
                                    lines.iter().take(last + 1).skip(first).filter_map(|line| {
                                        match line {
                                            pgc_home::Line::Cards(i, n) => Some((*i, *i + *n - 1)),
                                            _ => None,
                                        }
                                    });
                                let start = cards.next()?;
                                Some((start.0, cards.next_back().unwrap_or(start).1))
                            });
                        }
                        if posts {
                            let cols = layout.columns.max(1);
                            let total = self.count.get_untracked();
                            let first_card = first * cols;
                            let last_card = ((last + 1) * cols)
                                .saturating_sub(1)
                                .min(total.saturating_sub(1));
                            return Some((first_card, last_card));
                        }
                        if let Some(groups) = self.history_sections.get_untracked() {
                            return Some((groups.nearest(first), groups.nearest(last)));
                        }
                        let first = if first == 0 {
                            0
                        } else {
                            layout.card_index(first)
                        };
                        Some((first, layout.card_index(last)))
                    })
                    .or_else(|| {
                        (layout.featured && self.count.get_untracked() > 0).then_some((0, 0))
                    });
                let previous = self.visible.replace(visible);
                if !directory
                    && !posts
                    && let Some(range) = next_covers(
                        previous,
                        visible,
                        layout.columns,
                        self.count.get_untracked(),
                    )
                {
                    self.prefetch_grid_range(range.start, range.end);
                }
                if previous.is_none()
                    && visible.is_some()
                    && let Some(source) = self.shell.initial_page.replace(None)
                    && self.route.with_untracked(|r| matches!(r, Browse::Home(_)))
                {
                    crate::host::post(crate::host::HOME_VISIBLE, Value::String(source.into()));
                }
            })
            .event_throttle(100.)
            .on_scroll(move |e: &ScrollEvent| {
                let previous = self.offset.get();
                self.scrolled(e.offset.y.0);
                if recommendations
                    && recommendation_tail(
                        previous,
                        e.offset.y.0,
                        e.size.height.0,
                        e.content_size.height.0,
                    )
                {
                    more();
                }
            })
            .on_scroll_end(move |offset: &Point<Points>| self.scrolled(offset.y.0))
            .on_scroll_drag_start(move |_: &Point<Points>| {
                self.live_preview.stop();
                self.restore.cancel();
                self.grid_reveal.on_scroll();
                self.shell.note_touch_input();
            })
            .refreshing(refreshing)
            .pull_value(&pull)
            .refresh_indicator(Some(px(ui_nsh_widgets::status::pull_refresh_height())))
            .on_refresh(move || self.fetch(Load::Refresh))
            .load_more_threshold(if recommendations { 0. } else { PAGE_LOOKAHEAD })
            .on_load_more(more)
            .footer(dynamic(move || {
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
        let has_header = matches!(
            header,
            GridHeader::Anime | GridHeader::Film | GridHeader::ContinueWatching | GridHeader::Live
        );
        let empty = when(
            move || self.count.get() == 0 && !skeleton.get(),
            move || {
                view()
                    .when(
                        matches!(
                            header,
                            GridHeader::Anime | GridHeader::Film | GridHeader::Live
                        ),
                        |v| v.h(px(180.)),
                    )
                    .when(header == GridHeader::ContinueWatching, |v| {
                        v.h(move || {
                            px(if self.continue_watching.has_items() {
                                220.
                            } else {
                                (ctx.get().content_height() - ctx.get().top_bar_height()).max(220.)
                            })
                        })
                    })
                    .when(!has_header, |v| v.absolute().inset_0())
                    .bg(tokens::BG)
                    .child(when(popular, move || {
                        view()
                            .px(move || px(geo.get().margin))
                            .pt(padding)
                            .child(self.popular_entries())
                    }))
                    .child(dynamic(move || {
                        if self.load.with(FeedLoad::is_loading) {
                            return Notice::Loading.panel(ctx, "正在加载…", None).into_element();
                        }
                        if self.load.with(FeedLoad::needs_sign_in) && self.shell.caps.secure_storage
                        {
                            if self.shell.family == UiFamily::Phone
                                && posts
                                && self.route.with(social::timeline)
                            {
                                return following::guest(self).into_element();
                            }
                            if let Some((title, caption)) = self.route.with(|route| match route {
                                Browse::Channel(Channel::Following(query)) => Some((
                                    match query.kind {
                                        app_core::pgc_browse::BrowseKind::Anime => {
                                            "登录后查看我的追番"
                                        }
                                        app_core::pgc_browse::BrowseKind::Film => {
                                            "登录后查看我的追剧"
                                        }
                                    },
                                    "登录主账号",
                                )),
                                Browse::Social(_)
                                    if ctx.get().is_tablet() && social::timeline(route) =>
                                {
                                    Some(("登录后查看动态", "登录主账号"))
                                }
                                Browse::Live(nsh_client::live::Browse::Following, _) => {
                                    Some(("登录后查看关注的直播", "登录主账号"))
                                }
                                _ => None,
                            }) {
                                return Notice::SignIn
                                    .action(ctx, title, caption, focused, move || {
                                        self.empty_action()
                                    })
                                    .test_id("library-sign-in")
                                    .into_element();
                            }
                            let (message, caption) = self.route.with(|route| match route {
                                Browse::Library(nsh_client::library::Query::History { .. }, _) => {
                                    ("请选择用于「观看记录」的账号", "选择账号")
                                }
                                Browse::Creator(q)
                                    if q.at.shelf == nsh_client::creator::Shelf::Medals =>
                                {
                                    ("登录后查看粉丝勋章", "登录主账号")
                                }
                                _ => ("请登录并选择主账号", "登录主账号"),
                            });
                            return Notice::SignIn
                                .action(ctx, message, caption, focused, move || self.empty_action())
                                .test_id("library-sign-in")
                                .into_element();
                        }
                        if let Some(message) = self
                            .load
                            .with(|l| l.restricted().map(str::to_owned))
                            .or_else(|| {
                                self.route.with(|route| match route {
                                    Browse::Creator(q)
                                        if q.at.shelf == nsh_client::creator::Shelf::Medals =>
                                    {
                                        if q.mine && self.space.medals_hidden() {
                                            Some("暂未公开粉丝勋章".into())
                                        } else if !q.mine && self.creator.medals_hidden(q.at.uid) {
                                            Some("UP 主未公开粉丝勋章".into())
                                        } else {
                                            None
                                        }
                                    }
                                    _ => None,
                                })
                            })
                        {
                            return Notice::Restricted
                                .panel(ctx, message, None)
                                .test_id("grid-empty")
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
                                Browse::Live(nsh_client::live::Browse::History, _) => {
                                    "暂无直播观看历史".into()
                                }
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
                                Browse::Social(q) => match q.stream {
                                    nsh_client::social::Stream::Timeline(
                                        nsh_client::social::Filter::Video,
                                    ) => "暂无视频动态".into(),
                                    nsh_client::social::Stream::Timeline(
                                        nsh_client::social::Filter::Pictures,
                                    ) => "暂无图文动态".into(),
                                    nsh_client::social::Stream::Timeline(
                                        nsh_client::social::Filter::Forward,
                                    ) => "暂无转发动态".into(),
                                    nsh_client::social::Stream::Timeline(
                                        nsh_client::social::Filter::Series,
                                    ) => "暂无追番或追剧更新".into(),
                                    _ => "暂无动态".into(),
                                },
                                Browse::Creator(q) if !q.keyword.is_empty() => {
                                    "此栏目没有匹配结果".into()
                                }
                                Browse::Creator(q) if q.at.shelf.posts() => "暂无动态".into(),
                                Browse::Creator(q)
                                    if q.mine
                                        && q.at.shelf == nsh_client::creator::Shelf::Medals =>
                                {
                                    "暂无粉丝勋章".into()
                                }
                                Browse::Creator(q) if q.mine => "暂无内容".into(),
                                Browse::Creator(q) => {
                                    format!("{}中暂无可查看的内容", q.at.shelf.label())
                                }
                                Browse::Channel(Channel::Following(query)) => {
                                    let kind = match query.kind {
                                        app_core::pgc_browse::BrowseKind::Anime => "追番",
                                        app_core::pgc_browse::BrowseKind::Film => "追剧",
                                    };
                                    if query.updates_only {
                                        format!("当前筛选下暂无有更新的{kind}")
                                    } else {
                                        match query.status {
                                            Some(status) => {
                                                format!("「{}」中暂无{kind}", status.label())
                                            }
                                            None => format!("暂无{kind}"),
                                        }
                                    }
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
                            Some("重试".to_owned())
                        } else {
                            self.route.with(|r| match r {
                                _ if library::keyword(r).is_some_and(|s| !s.is_empty()) => {
                                    Some("查看全部".into())
                                }
                                Browse::Creator(q) if !q.keyword.is_empty() => {
                                    Some("查看全部".into())
                                }
                                r if social::filtered(r) => Some("查看全部话题".into()),
                                Browse::Channel(Channel::Following(query))
                                    if query.status.is_some() || query.updates_only =>
                                {
                                    let total =
                                        self.rows.with(|rows| rows.follow_total).unwrap_or(0);
                                    (total > 0).then(|| {
                                        let kind = match query.kind {
                                            app_core::pgc_browse::BrowseKind::Anime => "追番",
                                            app_core::pgc_browse::BrowseKind::Film => "追剧",
                                        };
                                        format!("查看全部 {total} 部{kind}")
                                    })
                                }
                                Browse::Library(
                                    nsh_client::library::Query::Category(
                                        app_core::favorites::FavoriteCategory::Pgc(kind, _),
                                    ),
                                    _,
                                ) => {
                                    let total =
                                        self.rows.with(|rows| rows.follow_total).unwrap_or(0);
                                    (total > 0).then(|| {
                                        let label = match kind {
                                            app_core::pgc_browse::BrowseKind::Anime => "追番",
                                            app_core::pgc_browse::BrowseKind::Film => "追剧",
                                        };
                                        format!("查看全部 {total} 部{label}")
                                    })
                                }
                                Browse::History(_) => Some("回到首页".into()),
                                r if posts && social::timeline(r) && self.following.empty() => {
                                    Some("搜索 UP 主".into())
                                }
                                _ if ctx.get_untracked().is_tv() => Some("重新加载".into()),
                                _ => None,
                            })
                        };
                        let status = if has_error {
                            Notice::Error
                        } else {
                            Notice::Empty
                        };
                        match caption {
                            Some(caption) => status
                                .action(ctx, message, caption, focused, move || self.empty_action())
                                .test_id("grid-empty")
                                .into_element(),
                            None => status
                                .panel(ctx, message, None)
                                .test_id("grid-empty")
                                .into_element(),
                        }
                    }))
            },
        );
        let viewport_h = signal(0.0_f32);
        view()
            .relative()
            .flex_1()
            .on_layout(move |bounds: &Bounds<Points>| {
                if bounds.size.height.0 > 0. {
                    viewport_h.set(bounds.size.height.0);
                }
            })
            .child(
                items.empty(
                    view()
                        .w_full()
                        .when(!has_header, |v| {
                            v.min_h(move || px(viewport_h.get().max(220.)))
                        })
                        .child(loading)
                        .child(empty),
                ),
            )
            .child(ui_nsh_widgets::status::pull_refresh_indicator(
                pull, refreshing,
            ))
    }
}

fn featured_placeholder(mut layout: Geometry, ctx: UiContext) -> Option<TileMetrics> {
    layout.feature_first(ctx, layout.columns);
    layout.featured.then(|| layout.card_metrics(ctx, 0))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GridHeader {
    None,
    Live,
    Related,
    Anime,
    Film,
    ContinueWatching,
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

fn grid_move(geo: Geometry, index: usize, count: usize, key: &str) -> usize {
    let last = count.saturating_sub(1);
    let row = geo.row(index);
    let next = index + row.len();
    match key {
        "down" if row.end < count => next.min(last),
        "up" => index.saturating_sub(geo.columns),
        "left" => index.saturating_sub(1),
        "right" if index + 1 < row.end => (index + 1).min(last),
        "pageUp" => index.saturating_sub(geo.columns * 3),
        "pageDown" => (next + geo.columns * 2).min(last),
        _ => index.min(last),
    }
}

const PAGE_LOOKAHEAD: f32 = 0.75;

fn recommendation_tail(previous: f32, offset: f32, viewport: f32, content: f32) -> bool {
    offset > previous
        && offset > 4.
        && viewport > 0.
        && content > viewport
        && content - offset - viewport <= viewport * PAGE_LOOKAHEAD
}

fn next_covers(
    previous: Option<(usize, usize)>,
    visible: Option<(usize, usize)>,
    columns: usize,
    count: usize,
) -> Option<std::ops::Range<usize>> {
    let (old_first, old_last) = previous?;
    let (first, last) = visible?;
    let ahead = columns.max(1) * 2;
    let range = if first < old_first {
        first.saturating_sub(ahead)..first.min(old_first.saturating_sub(ahead))
    } else if last > old_last {
        (last + 1).max(old_last + 1 + ahead)..(last + 1 + ahead).min(count)
    } else {
        return None;
    };
    (!range.is_empty()).then_some(range)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recommendation_tail_anticipates_only_forward_scroll_near_the_end() {
        assert!(!recommendation_tail(0., 0., 700., 1100.));
        assert!(!recommendation_tail(0., 20., 700., 1800.));
        assert!(recommendation_tail(0., 600., 700., 1800.));
        assert!(!recommendation_tail(620., 600., 700., 1800.));
        assert!(!recommendation_tail(0., 50., 0., 0.));
    }

    #[test]
    fn cover_prediction_stays_near_the_viewport_in_both_directions() {
        assert_eq!(next_covers(None, Some((0, 5)), 2, 100), None);
        assert_eq!(
            next_covers(Some((0, 5)), Some((72, 77)), 2, 100),
            Some(78..82)
        );
        assert_eq!(
            next_covers(Some((72, 77)), Some((10, 15)), 2, 100),
            Some(6..10)
        );
        assert_eq!(
            next_covers(Some((10, 15)), Some((92, 97)), 2, 100),
            Some(98..100)
        );
    }

    use crate::policy::{DeviceKind, Inset};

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
            viewed_at: None,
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
        let anime = Browse::Channel(Channel::Following(
            nsh_client::catalog::channels::FollowQuery::new(
                app_core::pgc_browse::BrowseKind::Anime,
                None,
            ),
        ));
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
        let mut query = nsh_client::search::Query::default();
        let last = |query: &nsh_client::search::Query| {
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
            CardDensity::ALL.map(|d| Geometry::from_policy(c, false, 7, d).columns)
        };
        assert_eq!(columns(320., 680., false), [2, 2, 1]);
        assert_eq!(columns(412., 915., false), [3, 2, 1]);
        assert_eq!(columns(1280., 800., false), [5, 4, 3]);
        assert_eq!(columns(960., 540., true), [4, 3, 2]);
        assert_eq!(columns(1920., 1080., true), [6, 5, 4]);
        for width in (300..=2200).step_by(11) {
            for tv in [false, true] {
                for portrait in [false, true] {
                    let c = test_ctx(width as f32, 800., tv);
                    let [dense, normal, wide] =
                        CardDensity::ALL.map(|d| Geometry::from_policy(c, portrait, 7, d));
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
    fn recommendations_keep_the_first_item_out_of_the_regular_grid() {
        let ctx = test_ctx(390., 844., false);
        let mut geo = Geometry::from_policy(ctx, false, 7, CardDensity::Standard);
        let mut only = geo;
        only.feature_first(ctx, 1);
        assert_eq!(featured_placeholder(geo, ctx), Some(only.metrics));
        assert_eq!(featured_placeholder(only, ctx), None);
        assert_eq!(only.list_index(1), 1);
        assert_eq!(only.columns, 1);
        geo.feature_first(ctx, 4);
        assert_eq!(geo.card_metrics(ctx, 0), only.metrics);
        assert_eq!(geo.row(0), 0..1);
        assert_eq!(geo.row(1), 1..3);
        assert_eq!(geo.row(2), 1..3);
        assert_eq!(geo.row(3), 3..5);
        assert_eq!(geo.list_index(0), 0);
        assert_eq!(geo.list_index(1), 0);
        assert_eq!(geo.card_index(0), 1);
        assert_eq!(grid_move(geo, 0, 1, "down"), 0);
        assert_eq!(grid_move(geo, 0, 4, "right"), 0);
        assert_eq!(grid_move(geo, 0, 4, "down"), 1);
        assert_eq!(grid_move(geo, 1, 4, "right"), 2);
        assert_eq!(grid_move(geo, 2, 4, "up"), 0);
        assert_eq!(grid_move(geo, 2, 4, "down"), 3);
    }

    #[test]
    fn dpad_keeps_columns_and_reaches_a_short_last_row() {
        let geo = Geometry::from_policy(
            test_ctx(1280., 800., false),
            false,
            7,
            CardDensity::Standard,
        );
        assert_eq!(geo.columns, 4);
        assert_eq!(grid_move(geo, 3, 10, "right"), 3);
        assert_eq!(grid_move(geo, 7, 10, "down"), 9);
        assert_eq!(grid_move(geo, 8, 10, "down"), 8);
        assert_eq!(grid_move(geo, 9, 10, "up"), 5);
        assert_eq!(grid_move(geo, 7, 1000, "pageDown"), 19);
    }

    #[test]
    fn secondary_tab_slides_follow_tab_order_without_sliding_on_filters() {
        use app_core::{
            favorites::{FavoriteCategory, NoteKind},
            pgc::FollowStatus,
            pgc_browse::{BrowseKind, FollowSort},
        };
        use nsh_client::{
            catalog::channels::FollowQuery,
            creator::{Query as CreatorQuery, Section, Shelf},
            library::{HistoryFilter, Query as LibraryQuery},
        };

        let follow = |kind, status, updates_only, sort| {
            Browse::Channel(Channel::Following(FollowQuery {
                kind,
                status,
                updates_only,
                sort,
            }))
        };
        assert_eq!(
            subpage_slide(
                &follow(BrowseKind::Anime, None, false, FollowSort::LastWatched),
                &follow(
                    BrowseKind::Anime,
                    Some(FollowStatus::Plan),
                    false,
                    FollowSort::LastWatched,
                ),
            ),
            Some(12.)
        );
        assert_eq!(
            subpage_slide(
                &follow(
                    BrowseKind::Anime,
                    Some(FollowStatus::Finished),
                    false,
                    FollowSort::LastWatched,
                ),
                &follow(
                    BrowseKind::Anime,
                    Some(FollowStatus::Watching),
                    false,
                    FollowSort::LastWatched,
                ),
            ),
            Some(-12.)
        );
        assert_eq!(
            subpage_slide(
                &follow(BrowseKind::Anime, None, false, FollowSort::LastWatched),
                &follow(BrowseKind::Anime, None, true, FollowSort::FollowedAt),
            ),
            None
        );

        let category = |c| Browse::Library(LibraryQuery::Category(c), String::new());
        assert_eq!(
            subpage_slide(
                &category(FavoriteCategory::Pgc(BrowseKind::Anime, FollowStatus::Plan)),
                &category(FavoriteCategory::Pgc(
                    BrowseKind::Anime,
                    FollowStatus::Watching,
                )),
            ),
            Some(12.)
        );
        assert_eq!(
            subpage_slide(
                &category(FavoriteCategory::Notes(NoteKind::Published)),
                &category(FavoriteCategory::Notes(NoteKind::Private)),
            ),
            Some(-12.)
        );

        let uid = std::num::NonZeroU64::new(42).unwrap();
        assert_eq!(
            subpage_slide(
                &Browse::Creator(CreatorQuery::mine(uid, Shelf::Account(Section::Coins))),
                &Browse::Creator(CreatorQuery::mine(uid, Shelf::Account(Section::Experience))),
            ),
            Some(12.)
        );
        assert_eq!(
            subpage_slide(
                &Browse::Creator(CreatorQuery::mine(uid, Shelf::MutualFans)),
                &Browse::Creator(CreatorQuery::mine(uid, Shelf::Fans)),
            ),
            Some(-12.)
        );

        let history = |cat| {
            Browse::Library(
                LibraryQuery::History {
                    merged: true,
                    category: cat,
                    keyword: String::new(),
                },
                String::new(),
            )
        };
        assert_eq!(
            subpage_slide(&history(HistoryFilter::All), &history(HistoryFilter::Video)),
            Some(12.)
        );
        assert_eq!(
            subpage_slide(&history(HistoryFilter::Video), &history(HistoryFilter::All)),
            Some(-12.)
        );
    }
}
