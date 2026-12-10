pub(crate) mod chrome;
mod inactive;
pub(crate) mod links;
mod returning;
mod snapshots;
mod subpages;
pub(crate) mod swipe;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    num::NonZeroU64,
    rc::Rc,
};

use app_core::{comments::Source as CommentSource, messages::NoticeKind};
use gpui_kit::{App, Entity, Subscription, WeakEntity, assets::IconName};
use serde::{Deserialize, Serialize};

use crate::{
    article_view::ArticleView,
    background_playback::Departure,
    browse_nav::{BrowseSubpage, LiveTab},
    detail::{DetailView, DetailVisit},
    preferences::NavigationPrefs,
    settings_view::Section as SettingsSection,
};

pub(crate) use inactive::InactiveRoute;
pub(crate) use returning::PlaybackReturn;
pub(crate) use snapshots::{PageSnapshot, PageSnapshotCache, VisitKey};

const MAX_VISITS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Destination {
    Home,
    Search,
    Dynamics,
    Live,
    Anime,
    Film,
    Messages,
    Me,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SidebarSlot {
    Main,
    Utilities,
    Profile,
    Toolbar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrimaryNavigationPosition {
    First,
    Second,
    Third,
    Fourth,
    Fifth,
}

impl PrimaryNavigationPosition {
    pub(crate) const ALL: [Self; 5] = [
        Self::First,
        Self::Second,
        Self::Third,
        Self::Fourth,
        Self::Fifth,
    ];

    pub(crate) fn destination(self, navigation: &NavigationPrefs) -> Option<Destination> {
        navigation.primary_destinations().nth(self as usize)
    }

    pub(crate) fn of(destination: Destination, navigation: &NavigationPrefs) -> Option<Self> {
        navigation
            .primary_destinations()
            .zip(Self::ALL)
            .find_map(|(item, position)| (item == destination).then_some(position))
    }
}

impl NavigationPrefs {
    pub(crate) fn primary_destinations(&self) -> impl Iterator<Item = Destination> + '_ {
        self.destinations
            .iter()
            .filter(|entry| entry.visible && entry.item.sidebar_slot() == SidebarSlot::Main)
            .map(|entry| entry.item)
    }
}

impl Destination {
    const MENU: [(Self, &'static str, IconName); 9] = [
        (Self::Home, "首页", IconName::House),
        (Self::Search, "搜索", IconName::Search),
        (Self::Dynamics, "动态", IconName::Activity),
        (Self::Live, "直播", IconName::Antenna),
        (Self::Anime, "番剧", IconName::Tv),
        (Self::Film, "影视", IconName::Clapperboard),
        (Self::Messages, "消息", IconName::Bell),
        (Self::Me, "我的", IconName::CircleUser),
        (Self::Settings, "设置", IconName::Settings),
    ];

    pub const ALL: [Self; 9] = [
        Self::MENU[0].0,
        Self::MENU[1].0,
        Self::MENU[2].0,
        Self::MENU[3].0,
        Self::MENU[4].0,
        Self::MENU[5].0,
        Self::MENU[6].0,
        Self::MENU[7].0,
        Self::MENU[8].0,
    ];

    pub const fn label(self) -> &'static str {
        Self::MENU[self as usize].1
    }

    pub fn icon(self) -> IconName {
        Self::MENU[self as usize].2
    }

    pub(crate) fn sidebar_slot(self) -> SidebarSlot {
        match self {
            Self::Home | Self::Dynamics | Self::Live | Self::Anime | Self::Film => SidebarSlot::Main,
            Self::Messages | Self::Settings => SidebarSlot::Utilities,
            Self::Me => SidebarSlot::Profile,
            Self::Search => SidebarSlot::Toolbar,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeTab {
    #[default]
    Recommend,
    Popular,
    Ranking,
    Weekly,
    Classics,
}

impl HomeTab {
    pub const ALL: [Self; 5] = [
        Self::Recommend,
        Self::Popular,
        Self::Ranking,
        Self::Weekly,
        Self::Classics,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Recommend => "推荐",
            Self::Popular => "热门",
            Self::Ranking => "排行榜",
            Self::Weekly => "每周必看",
            Self::Classics => "入站必刷",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Library {
    History,
    WatchLater,
    Favorites,
    Subscriptions,
    Offline,
}

impl Library {
    pub const ALL: [Self; 5] = [
        Self::History,
        Self::WatchLater,
        Self::Favorites,
        Self::Subscriptions,
        Self::Offline,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::History => "观看记录",
            Self::WatchLater => "稍后再看",
            Self::Favorites => "我的收藏",
            Self::Subscriptions => "我的订阅",
            Self::Offline => "离线缓存",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::History => IconName::ListVideo,
            Self::WatchLater => IconName::Clock,
            Self::Favorites => IconName::Star,
            Self::Subscriptions => IconName::Bookmark,
            Self::Offline => IconName::Download,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MineTab {
    Library(Library),
    Profile,
    Connections,
    Blacklist,
}

impl MineTab {
    pub(crate) const PERSONAL_SPACE: [Self; 3] =
        [Self::Profile, Self::Connections, Self::Blacklist];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Library(item) => item.label(),
            Self::Profile => "我的主页",
            Self::Connections => "关注与粉丝",
            Self::Blacklist => "屏蔽与黑名单",
        }
    }

    pub(crate) fn icon(self) -> IconName {
        match self {
            Self::Library(item) => item.icon(),
            Self::Profile => IconName::CircleUser,
            Self::Connections => IconName::Users,
            Self::Blacklist => IconName::Shield,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum MessageTab {
    Inbox,
    Notices(NoticeKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Home(HomeTab),
    Section(Destination),
    Mine(MineTab),
    Messages(MessageTab),
    Settings(SettingsSection),
}

impl Page {
    pub fn destination(self) -> Destination {
        match self {
            Self::Home(_) => Destination::Home,
            Self::Section(destination) => destination,
            Self::Mine(_) => Destination::Me,
            Self::Messages(_) => Destination::Messages,
            Self::Settings(_) => Destination::Settings,
        }
    }
}

#[derive(Clone)]
pub enum Route {
    List(Page, Rc<crate::PageState>),
    Comments {
        view: Entity<crate::comments::CommentsView>,
        visit: Rc<CommentsVisit>,
    },
    Article {
        view: Entity<crate::article_view::ArticleView>,
        _events: Rc<Subscription>,
    },
    PgcReviews(Entity<crate::pgc_reviews::PgcReviews>),
    Dynamics {
        view: Entity<crate::dynamics_view::DynamicsView>,
        _subscriptions: Rc<[Subscription; 2]>,
    },
    Space {
        view: Entity<crate::space_view::SpaceView>,
        _events: Rc<Subscription>,
    },
    Favorites {
        view: Entity<crate::favorites_view::FavoritesView>,
        _events: Rc<Subscription>,
        mine: Option<MineTab>,
    },
    Detail {
        view: Entity<DetailView>,
        _subscriptions: Rc<[Subscription; 6]>,
    },
    Live {
        view: Entity<crate::live_view::LiveView>,
        _subscriptions: Rc<[Subscription; 2]>,
    },
    Archived(ArchivedRoute),
}

#[derive(Clone)]
pub(crate) enum ArchivedRoute {
    Detail(Rc<DetailVisit>),
    Live(NonZeroU64),
    Comments(Rc<CommentsVisit>),
    Inactive(Rc<InactiveRoute>),
}

pub(crate) struct CommentsVisit {
    pub source: CommentSource,
    pub url: url::Url,
    pub article: Option<WeakEntity<ArticleView>>,
}

impl Route {
    pub(crate) fn list_page(&self) -> Option<Page> {
        match self {
            Self::List(page, _) => Some(*page),
            Self::Archived(ArchivedRoute::Inactive(route)) => route.page(),
            _ => None,
        }
    }

    pub(crate) fn same_view(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::List(_, a), Self::List(_, b)) => Rc::ptr_eq(a, b),
            (Self::Article { view: a, .. }, Self::Article { view: b, .. }) => a == b,
            (Self::PgcReviews(a), Self::PgcReviews(b)) => a == b,
            (Self::Dynamics { view: a, .. }, Self::Dynamics { view: b, .. }) => a == b,
            (Self::Space { view: a, .. }, Self::Space { view: b, .. }) => a == b,
            (Self::Favorites { view: a, .. }, Self::Favorites { view: b, .. }) => a == b,
            _ => self.same_player(other),
        }
    }

    pub(crate) fn same_player(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Detail { view: a, .. }, Self::Detail { view: b, .. }) => a == b,
            (Self::Live { view: a, .. }, Self::Live { view: b, .. }) => a == b,
            _ => false,
        }
    }

    pub(crate) fn is_playback(&self) -> bool {
        matches!(
            self,
            Self::Detail { .. }
                | Self::Live { .. }
                | Self::Archived(ArchivedRoute::Detail(_) | ArchivedRoute::Live(_))
        )
    }

    fn destination(&self) -> Option<Destination> {
        match self {
            Self::List(page, _) => Some(page.destination()),
            Self::Favorites { mine: Some(_), .. } => Some(Destination::Me),
            Self::Live { .. } | Self::Archived(ArchivedRoute::Live(_)) => Some(Destination::Live),
            Self::Archived(ArchivedRoute::Inactive(route)) => route.destination(),
            Self::Dynamics { .. } => Some(Destination::Dynamics),
            _ => None,
        }
    }

    pub(crate) fn mine_tab(&self) -> Option<MineTab> {
        match self {
            Self::List(Page::Mine(tab), _) => Some(*tab),
            Self::Favorites { mine, .. } => *mine,
            Self::Archived(ArchivedRoute::Inactive(route)) => route.mine_tab(),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RouteEntry {
    Open,
    History,
    NewLive,
    NewDetail,
}

pub(crate) struct RouteTransition {
    departure: Departure,
    entry: RouteEntry,
}

impl RouteTransition {
    pub(crate) fn open(departure: Departure) -> Self {
        Self { departure, entry: RouteEntry::Open }
    }

    pub(crate) fn new_live() -> Self {
        Self {
            departure: Departure::Playback,
            entry: RouteEntry::NewLive,
        }
    }

    pub(crate) fn new_detail(departure: Departure) -> Self {
        Self { departure, entry: RouteEntry::NewDetail }
    }

    pub(crate) fn travel(history: &History, direction: isize, home_mini_player: bool) -> Option<Self> {
        let target = history.route_at_offset(direction)?;
        let departure = if target.is_playback() {
            Departure::Playback
        } else if target.same_view(history.current()) {
            Departure::SameView
        } else if let Some(page) = target.list_page() {
            Departure::to_page(page, home_mini_player)
        } else {
            Departure::Other
        };
        Some(Self { departure, entry: RouteEntry::History })
    }

    pub(crate) fn run<S, R>(
        self,
        state: &mut S,
        leave: impl FnOnce(&mut S, Departure, RouteEntry),
        change: impl FnOnce(&mut S) -> R,
        enter: impl FnOnce(&mut S, RouteEntry),
    ) -> R {
        leave(state, self.departure, self.entry);
        let result = change(state);
        enter(state, self.entry);
        result
    }
}

pub struct History {
    routes: VecDeque<Visit>,
    current: usize,
    next_visit_id: u64,
    previous_destination: Option<Destination>,
    retained_home: HashMap<HomeTab, Rc<crate::PageState>>,
    live_tab: Option<LiveTab>,
    dynamics_tab: Option<crate::dynamics_view::FeedTab>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Subpage {
    Browse(crate::browse_nav::BrowseSubpage),
    Search(app_core::search::Category),
    Dynamics(crate::dynamics_view::FeedTab),
    Mine(crate::mine::MineSubpage),
    Space(crate::space_view::SpaceSubpage),
}

impl Subpage {
    fn belongs_to(&self, route: &Route) -> bool {
        match (self, route) {
            (Self::Browse(tab), Route::List(page, _)) => *page == tab.page(),
            (Self::Search(_), Route::List(Page::Section(Destination::Search), _)) => true,
            (Self::Mine(tab), Route::List(Page::Mine(page), _)) => *page == tab.page(),
            (Self::Dynamics(_), Route::Dynamics { .. })
            | (
                Self::Space(_),
                Route::Space { .. } | Route::List(Page::Mine(MineTab::Profile), _),
            ) => true,
            _ => false,
        }
    }
}

struct Visit {
    id: u64,
    route: Route,
    subpage: Option<Subpage>,
}

impl History {
    pub fn new(route: Route) -> Self {
        let mut history = Self {
            routes: VecDeque::new(),
            current: 0,
            next_visit_id: 0,
            previous_destination: None,
            retained_home: HashMap::new(),
            live_tab: None,
            dynamics_tab: None,
        };
        history.push(route);
        history
    }

    pub fn current(&self) -> &Route {
        &self.routes[self.current].route
    }

    pub(crate) fn current_visit_id(&self) -> u64 {
        self.routes[self.current].id
    }

    pub(crate) fn contains_visit(&self, id: u64) -> bool {
        self.routes
            .binary_search_by_key(&id, |visit| visit.id)
            .is_ok()
    }

    pub(crate) fn replace_current(&mut self, route: Route) {
        let route = self.retain_home(route);
        self.routes[self.current].route = route;
    }

    pub(crate) fn archive(&mut self, id: u64, route: ArchivedRoute) {
        if let Ok(index) = self.routes.binary_search_by_key(&id, |visit| visit.id) {
            self.routes[index].route = Route::Archived(route);
        }
    }

    pub(crate) fn archive_inactive(&mut self, current: &Route, cx: &App) {
        for visit in &mut self.routes {
            if visit.route.same_view(current)
                && let Some(route) = InactiveRoute::capture(&visit.route, cx)
            {
                visit.route = Route::Archived(ArchivedRoute::Inactive(Rc::new(route)));
            }
        }
    }

    pub(crate) fn subpage(&self) -> Option<Subpage> {
        self.routes[self.current].subpage.clone()
    }

    pub(crate) fn remember_subpage(&mut self, subpage: Subpage) {
        debug_assert!(subpage.belongs_to(self.current()));
        if let Subpage::Browse(BrowseSubpage::Live(tab)) = &subpage {
            self.live_tab = Some(*tab);
        }
        if let Subpage::Dynamics(tab) = &subpage {
            self.dynamics_tab = Some(*tab);
        }
        self.routes[self.current].subpage.get_or_insert(subpage);
    }

    pub(crate) fn dynamics_tab(&self) -> Option<Subpage> {
        self.dynamics_tab.map(Subpage::Dynamics)
    }

    pub(crate) fn home_page(&self, tab: HomeTab) -> Option<&Rc<crate::PageState>> {
        self.retained_page(Page::Home(tab))
    }

    pub(crate) fn home_depth(&self) -> Option<usize> {
        self.routes
            .range(..=self.current)
            .rev()
            .position(|visit| matches!(visit.route.list_page(), Some(Page::Home(_))))
    }

    pub(crate) fn retained_page(&self, page: Page) -> Option<&Rc<crate::PageState>> {
        let Page::Home(tab) = page else {
            return None;
        };
        self.retained_home.get(&tab)
    }

    pub(crate) fn pages(&self) -> impl Iterator<Item = (Page, &crate::PageState)> {
        let mut seen = HashSet::new();
        self.routes
            .iter()
            .filter_map(move |visit| match &visit.route {
                Route::List(page, state)
                    if self
                        .retained_page(*page)
                        .is_none_or(|home| !Rc::ptr_eq(home, state))
                        && seen.insert(Rc::as_ptr(state)) =>
                {
                    Some((*page, state.as_ref()))
                }
                _ => None,
            })
            .chain(
                self.retained_home
                    .iter()
                    .map(|(tab, state)| (Page::Home(*tab), state.as_ref())),
            )
    }

    pub fn route_at_offset(&self, direction: isize) -> Option<&Route> {
        self.routes
            .get(self.current.checked_add_signed(direction)?)
            .map(|visit| &visit.route)
    }

    pub fn travel(&mut self, direction: isize) -> bool {
        if self.route_at_offset(direction).is_none() {
            return false;
        }
        self.remember_live_tab();
        self.current = self.current.saturating_add_signed(direction);
        true
    }

    pub fn destination(&self) -> Option<Destination> {
        self.routes
            .range(..=self.current)
            .rev()
            .find_map(|visit| visit.route.destination())
            .or(self.previous_destination)
    }

    pub fn push(&mut self, route: Route) {
        self.push_at(route, None);
    }

    pub(crate) fn push_at(&mut self, route: Route, subpage: Option<Subpage>) {
        debug_assert!(subpage.as_ref().is_none_or(|tab| tab.belongs_to(&route)));
        if !self.routes.is_empty() {
            self.remember_live_tab();
        }
        if subpage.is_none()
            && let Some(tab) = self.live_tab
            && let Route::List(Page::Section(Destination::Live), state) = &route
            && let crate::PageContent::Live(browse) = &state.content
        {
            browse.borrow_mut().select_tab(tab);
        }
        let route = self.retain_home(route);
        self.routes.truncate(self.current + 1);
        if self.routes.len() == MAX_VISITS
            && let Some(oldest) = self.routes.pop_front()
        {
            self.previous_destination = oldest.route.destination().or(self.previous_destination);
        }
        self.current = self.routes.len();
        let id = self.next_visit_id;
        self.next_visit_id = id.checked_add(1).expect("visit ID exhausted");
        self.routes.push_back(Visit { id, route, subpage });
    }

    fn remember_live_tab(&mut self) {
        if let Some(BrowseSubpage::Live(tab)) = BrowseSubpage::selected_in(self.current()) {
            self.live_tab = Some(tab);
        }
    }

    fn retain_home(&mut self, route: Route) -> Route {
        let Route::List(page @ Page::Home(tab), state) = route else {
            return route;
        };
        let state = self.retained_home.entry(tab).or_insert(state).clone();
        Route::List(page, state)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{ScrollHandle, point, px};

    use crate::{
        PageContent, PageState,
        browse_nav::{BrowseSubpage, LiveTab},
    };

    use super::*;

    #[test]
    fn opening_and_travelling_leave_the_outgoing_visit_before_entering_the_target() {
        let home = Page::Home(HomeTab::Recommend);
        let live = Page::Section(Destination::Live);
        let route = |page| PageState::list(page, ScrollHandle::new(), PageContent::Plain);
        let mut state = (History::new(route(home)), Vec::new());
        let leave = |(history, left): &mut (History, Vec<_>), departure, entry| {
            left.push((history.current().list_page().unwrap(), departure, entry));
        };
        let enter = |(history, left): &mut (History, Vec<(Page, Departure, RouteEntry)>), _| {
            assert_ne!(history.current().list_page(), Some(left.last().unwrap().0));
        };

        RouteTransition::open(Departure::Other).run(
            &mut state,
            leave,
            |(history, left)| {
                assert_eq!(left.len(), 1);
                history.push(route(live));
            },
            enter,
        );
        for (index, (direction, expected)) in [(-1, home), (1, live)].into_iter().enumerate() {
            RouteTransition::travel(&state.0, direction, true).unwrap().run(
                &mut state,
                leave,
                |(history, left)| {
                    assert_eq!(left.len(), index + 2);
                    assert!(history.travel(direction));
                },
                enter,
            );
            assert_eq!(state.0.current().list_page(), Some(expected));
        }
        assert!(RouteTransition::travel(&state.0, 1, true).is_none());
        assert_eq!(
            state.1,
            [
                (home, Departure::Other, RouteEntry::Open),
                (live, Departure::HomeMiniPlayer, RouteEntry::History),
                (home, Departure::Other, RouteEntry::History),
            ],
        );
    }

    #[test]
    fn fifth_primary_position_follows_the_visible_sidebar_order() {
        let mut navigation = NavigationPrefs::default();
        assert_eq!(
            navigation.primary_destinations().collect::<Vec<_>>(),
            [
                Destination::Home,
                Destination::Dynamics,
                Destination::Live,
                Destination::Anime,
                Destination::Film,
            ],
        );
        let fifth = PrimaryNavigationPosition::Fifth;
        assert_eq!(fifth.destination(&navigation), Some(Destination::Film));
        assert_eq!(
            PrimaryNavigationPosition::of(Destination::Film, &navigation),
            Some(fifth),
        );

        let home = navigation.destinations.remove(0);
        navigation.destinations.push(home);
        assert_eq!(fifth.destination(&navigation), Some(Destination::Home));

        navigation.destinations.last_mut().unwrap().visible = false;
        assert_eq!(fifth.destination(&navigation), None);
        assert_eq!(
            PrimaryNavigationPosition::of(Destination::Film, &navigation),
            Some(PrimaryNavigationPosition::Fourth),
        );
    }

    #[test]
    fn archived_visit_materializes_in_place_without_replacing_forward_history() {
        let page = |destination| {
            PageState::list(
                Page::Section(destination),
                ScrollHandle::new(),
                PageContent::Plain,
            )
        };
        let mut history = History::new(page(Destination::Search));
        history.push(page(Destination::Anime));
        let archived_id = history.current_visit_id();
        history.push(page(Destination::Live));
        let forward_id = history.current_visit_id();

        let visit = Rc::new(CommentsVisit {
            source: CommentSource::Dynamic(std::num::NonZeroU64::MIN),
            url: url::Url::parse("https://t.bilibili.com/1").unwrap(),
            article: None,
        });
        history.archive(archived_id, ArchivedRoute::Comments(visit.clone()));
        assert!(history.travel(-1));
        assert!(
            matches!(history.current(), Route::Archived(ArchivedRoute::Comments(saved)) if Rc::ptr_eq(saved, &visit))
        );
        assert_eq!(history.destination(), Some(Destination::Search));

        history.replace_current(page(Destination::Anime));
        assert_eq!(history.current_visit_id(), archived_id);
        assert!(history.travel(1));
        assert_eq!(history.current_visit_id(), forward_id);

        assert!(history.travel(-1));
        history.push(page(Destination::Dynamics));
        assert!(history.current_visit_id() > forward_id);
        history.archive(forward_id, ArchivedRoute::Comments(visit));
        assert!(matches!(
            history.current(),
            Route::List(Page::Section(Destination::Dynamics), _)
        ));
        assert!(history.route_at_offset(1).is_none());
    }

    #[test]
    fn home_cover_depth_follows_the_current_branch_without_replacing_home_state() {
        let home = || {
            PageState::list(
                Page::Home(HomeTab::Recommend),
                ScrollHandle::new(),
                PageContent::Plain,
            )
        };
        let search = || {
            PageState::list(
                Page::Section(Destination::Search),
                ScrollHandle::new(),
                PageContent::Plain,
            )
        };
        let mut history = History::new(search());
        assert_eq!(history.home_depth(), None);
        history.push(home());
        let state = history.home_page(HomeTab::Recommend).unwrap().clone();
        assert_eq!(history.home_depth(), Some(0));

        history.push(search());
        assert_eq!(history.home_depth(), Some(1));
        history.push(search());
        assert_eq!(history.home_depth(), Some(2));
        assert!(history.travel(-1));
        assert_eq!(history.home_depth(), Some(1));
        assert!(history.travel(-1));
        assert_eq!(history.home_depth(), Some(0));

        history.push(search());
        assert!(history.route_at_offset(1).is_none());
        assert!(Rc::ptr_eq(
            &state,
            history.home_page(HomeTab::Recommend).unwrap()
        ));
    }

    #[test]
    fn history_releases_old_views_and_keeps_recent_back_and_forward() {
        let page = |destination| {
            PageState::list(
                Page::Section(destination),
                ScrollHandle::new(),
                PageContent::Plain,
            )
        };
        let first = page(Destination::Search);
        let Route::List(_, first_state) = &first else {
            unreachable!();
        };
        let first_state = Rc::downgrade(first_state);
        let mut history = History::new(first);
        for _ in 0..MAX_VISITS {
            history.push(page(Destination::Anime));
        }
        assert!(
            first_state.upgrade().is_none(),
            "oldest page is still retained"
        );
        let current = history.current().clone();
        assert!(history.travel(-((MAX_VISITS - 1) as isize)));
        assert!(!history.travel(-1));
        assert!(history.travel((MAX_VISITS - 1) as isize));
        assert!(matches!((history.current(), current),
            (Route::List(_, a), Route::List(_, b)) if Rc::ptr_eq(a, &b)
        ));
    }

    #[test]
    fn reopening_live_preserves_the_selected_tab_after_replacing_its_visit() {
        let home = || {
            PageState::list(
                Page::Home(HomeTab::Recommend),
                ScrollHandle::new(),
                PageContent::Plain,
            )
        };
        let live = || {
            PageState::list(
                Page::Section(Destination::Live),
                ScrollHandle::new(),
                PageContent::Live(Default::default()),
            )
        };
        let mut history = History::new(home());
        history.push(live());
        let Route::List(_, state) = history.current() else {
            panic!("expected the live browse page");
        };
        let PageContent::Live(state) = &state.content else {
            panic!("expected live browse state");
        };
        state.borrow_mut().select_tab(LiveTab::Following);

        assert!(history.travel(-1));
        history.push(home());
        assert!(history.route_at_offset(1).is_none());
        history.push(live());

        assert_eq!(
            BrowseSubpage::selected_in(history.current()),
            Some(BrowseSubpage::Live(LiveTab::Following)),
        );
    }

    #[test]
    fn home_tabs_keep_independent_state_through_history_and_revisits() {
        let home = |tab| PageState::list(Page::Home(tab), ScrollHandle::new(), PageContent::Plain);
        let mut history = History::new(home(HomeTab::Recommend));
        for tab in HomeTab::ALL.into_iter().skip(1) {
            history.push(home(tab));
        }
        let snapshots = HomeTab::ALL.map(|tab| history.home_page(tab).unwrap().clone());
        let offsets: [_; HomeTab::ALL.len()] = std::array::from_fn(|index| {
            point(px(0.), px(-100. * (index + 1) as f32))
        });
        for (state, offset) in snapshots.iter().zip(offsets) {
            state.scroll.set_offset(offset);
        }
        let assert_tab = |history: &History, index: usize| {
            assert!(matches!(
                history.current(),
                Route::List(Page::Home(tab), state)
                    if *tab == HomeTab::ALL[index] && Rc::ptr_eq(state, &snapshots[index])
            ));
            assert_eq!(snapshots[index].scroll.offset(), offsets[index]);
            assert!(history.subpage().is_none());
        };

        history.push(PageState::list(
            Page::Section(Destination::Live),
            ScrollHandle::new(),
            PageContent::Plain,
        ));
        for index in (0..HomeTab::ALL.len()).rev() {
            assert!(history.travel(-1));
            assert_tab(&history, index);
        }
        for index in 1..HomeTab::ALL.len() {
            assert!(history.travel(1));
            assert_tab(&history, index);
        }
        assert!(history.travel(1));
        assert_eq!(history.destination(), Some(Destination::Live));

        for (index, tab) in HomeTab::ALL.into_iter().enumerate() {
            history.push(home(tab));
            assert_tab(&history, index);
        }
        assert!(history.travel(-1));
        history.push(home(HomeTab::Recommend));
        assert_tab(&history, 0);
        assert!(history.route_at_offset(1).is_none());
    }

    #[test]
    fn search_category_subpages_support_back_and_forward_before_leaving_search() {
        use app_core::search::Category;

        let anime = PageState::list(
            Page::Section(Destination::Anime),
            ScrollHandle::new(),
            PageContent::Plain,
        );
        let search = PageState::list(
            Page::Section(Destination::Search),
            ScrollHandle::new(),
            PageContent::Plain,
        );
        let mut history = History::new(anime);
        history.push(search.clone());
        history.remember_subpage(Subpage::Search(Category::All));
        history.push_at(search.clone(), Some(Subpage::Search(Category::Bangumi)));
        history.push_at(search, Some(Subpage::Search(Category::Film)));

        assert!(history.travel(-1));
        assert!(history.subpage() == Some(Subpage::Search(Category::Bangumi)));
        assert!(history.travel(-1));
        assert!(history.subpage() == Some(Subpage::Search(Category::All)));
        assert!(history.travel(-1));
        assert!(matches!(
            history.current(),
            Route::List(Page::Section(Destination::Anime), _)
        ));

        assert!(history.travel(1));
        assert!(history.subpage() == Some(Subpage::Search(Category::All)));
        assert!(history.travel(1));
        assert!(history.subpage() == Some(Subpage::Search(Category::Bangumi)));
        assert!(history.travel(1));
        assert!(history.subpage() == Some(Subpage::Search(Category::Film)));
    }
}
