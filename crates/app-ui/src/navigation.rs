pub(crate) mod chrome;
pub(crate) mod links;
mod subpages;
pub(crate) mod swipe;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
};

use app_core::{comments::Source as CommentSource, messages::NoticeKind};
use gpui_kit::{Entity, Subscription, WeakEntity, assets::IconName};
use serde::{Deserialize, Serialize};

use crate::{
    article_view::ArticleView,
    detail::{DetailView, DetailVisit},
    preferences::NavigationPrefs,
    settings_view::Section as SettingsSection,
};

const MAX_VISITS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Destination {
    Home,
    Search,
    Dynamics,
    Live,
    Anime,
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
}

impl PrimaryNavigationPosition {
    const ALL: [Self; 4] = [Self::First, Self::Second, Self::Third, Self::Fourth];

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
    const MENU: [(Self, &'static str, IconName); 8] = [
        (Self::Home, "首页", IconName::House),
        (Self::Search, "搜索", IconName::Search),
        (Self::Dynamics, "动态", IconName::Activity),
        (Self::Live, "直播", IconName::Radio),
        (Self::Anime, "番剧", IconName::Clapperboard),
        (Self::Messages, "消息", IconName::Bell),
        (Self::Me, "我的", IconName::CircleUser),
        (Self::Settings, "设置", IconName::Settings),
    ];

    pub const ALL: [Self; 8] = [
        Self::MENU[0].0,
        Self::MENU[1].0,
        Self::MENU[2].0,
        Self::MENU[3].0,
        Self::MENU[4].0,
        Self::MENU[5].0,
        Self::MENU[6].0,
        Self::MENU[7].0,
    ];

    pub const fn label(self) -> &'static str {
        Self::MENU[self as usize].1
    }

    pub fn icon(self) -> IconName {
        Self::MENU[self as usize].2
    }

    pub(crate) fn sidebar_slot(self) -> SidebarSlot {
        match self {
            Self::Home | Self::Dynamics | Self::Live | Self::Anime => SidebarSlot::Main,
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
    Film,
}

impl HomeTab {
    pub const ALL: [Self; 3] = [Self::Recommend, Self::Popular, Self::Film];

    pub fn label(self) -> &'static str {
        match self {
            Self::Recommend => "推荐",
            Self::Popular => "热门",
            Self::Film => "影视",
        }
    }

    pub fn has_feed(self) -> bool {
        matches!(self, Self::Recommend | Self::Popular)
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
        _volume: Rc<Subscription>,
    },
    Archived(ArchivedRoute),
}

#[derive(Clone)]
pub(crate) enum ArchivedRoute {
    Detail(Rc<DetailVisit>),
    Comments(Rc<CommentsVisit>),
}

pub(crate) struct CommentsVisit {
    pub source: CommentSource,
    pub url: url::Url,
    pub article: Option<WeakEntity<ArticleView>>,
}

impl Route {
    pub(crate) fn is_playback(&self) -> bool {
        matches!(
            self,
            Self::Detail { .. } | Self::Live { .. } | Self::Archived(ArchivedRoute::Detail(_))
        )
    }

    fn destination(&self) -> Option<Destination> {
        match self {
            Self::List(page, _) => Some(page.destination()),
            Self::Favorites { mine: Some(_), .. } => Some(Destination::Me),
            Self::Live { .. } => Some(Destination::Live),
            Self::Dynamics { .. } => Some(Destination::Dynamics),
            _ => None,
        }
    }

    pub(crate) fn mine_tab(&self) -> Option<MineTab> {
        match self {
            Self::List(Page::Mine(tab), _) => Some(*tab),
            Self::Favorites { mine, .. } => *mine,
            _ => None,
        }
    }
}

pub struct History {
    routes: VecDeque<Visit>,
    current: usize,
    next_visit_id: u64,
    previous_destination: Option<Destination>,
    retained_pages: HashMap<Page, Rc<crate::PageState>>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Subpage {
    Browse(crate::browse_nav::BrowseSubpage),
    Dynamics(crate::dynamics_view::FeedTab),
    Mine(crate::mine::MineSubpage),
    Space(crate::space_view::SpaceSubpage),
}

impl Subpage {
    fn belongs_to(&self, route: &Route) -> bool {
        match (self, route) {
            (Self::Browse(tab), Route::List(page, _)) => *page == tab.page(),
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
            retained_pages: HashMap::new(),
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

    pub(crate) fn replace_current(&mut self, route: Route) {
        self.routes[self.current].route = route;
    }

    pub(crate) fn archive(&mut self, id: u64, route: ArchivedRoute) {
        if let Ok(index) = self.routes.binary_search_by_key(&id, |visit| visit.id) {
            self.routes[index].route = Route::Archived(route);
        }
    }

    pub(crate) fn subpage(&self) -> Option<Subpage> {
        self.routes[self.current].subpage.clone()
    }

    pub(crate) fn remember_subpage(&mut self, subpage: Subpage) {
        debug_assert!(subpage.belongs_to(self.current()));
        self.routes[self.current].subpage.get_or_insert(subpage);
    }

    pub(crate) fn home_page(&self, tab: HomeTab) -> Option<&Rc<crate::PageState>> {
        self.retained_page(Page::Home(tab))
    }

    pub(crate) fn home_depth(&self) -> Option<usize> {
        self.routes
            .range(..=self.current)
            .rev()
            .position(|visit| matches!(visit.route, Route::List(Page::Home(_), _)))
    }

    pub(crate) fn retained_page(&self, page: Page) -> Option<&Rc<crate::PageState>> {
        self.retained_pages.get(&page)
    }

    pub(crate) fn pages(&self) -> impl Iterator<Item = (Page, &crate::PageState)> {
        let mut seen = HashSet::new();
        self.routes
            .iter()
            .filter_map(move |visit| match &visit.route {
                Route::List(page, state)
                    if !self.retained_pages.contains_key(page)
                        && seen.insert(Rc::as_ptr(state)) =>
                {
                    Some((*page, state.as_ref()))
                }
                _ => None,
            })
            .chain(
                self.retained_pages
                    .iter()
                    .map(|(&page, state)| (page, state.as_ref())),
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
        let route = match route {
            Route::List(page @ (Page::Home(_) | Page::Section(Destination::Live)), state) => {
                Route::List(
                    page,
                    self.retained_pages.entry(page).or_insert(state).clone(),
                )
            }
            route => route,
        };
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
}

#[cfg(test)]
mod tests {
    use gpui_kit::ScrollHandle;

    use crate::{
        PageContent, PageState,
        browse_nav::{BrowseSubpage, LiveTab, PopularTab},
    };

    use super::*;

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
    fn traverses_subpages_before_leaving_their_page_and_replaces_the_forward_branch() {
        let home = PageState::list(
            Page::Home(HomeTab::Recommend),
            ScrollHandle::new(),
            PageContent::Plain,
        );
        let parent = PageState::list(
            Page::Home(HomeTab::Popular),
            ScrollHandle::new(),
            PageContent::Plain,
        );
        let popular = |tab| Subpage::Browse(BrowseSubpage::Popular(tab));
        let mut history = History::new(home);
        history.push(parent.clone());
        history.remember_subpage(popular(PopularTab::Videos));
        history.push_at(parent.clone(), Some(popular(PopularTab::Ranking)));
        history.push_at(parent.clone(), Some(popular(PopularTab::Weekly)));
        history.push_at(parent.clone(), Some(popular(PopularTab::Classics)));

        assert!(history.travel(-1));
        assert!(history.subpage() == Some(popular(PopularTab::Weekly)));
        assert!(history.travel(-1));
        assert!(history.subpage() == Some(popular(PopularTab::Ranking)));
        assert!(matches!(
            history.current(),
            Route::List(Page::Home(HomeTab::Popular), _)
        ));
        assert!(history.travel(-1));
        assert!(history.subpage() == Some(popular(PopularTab::Videos)));
        assert!(history.travel(-1));
        assert!(matches!(
            history.current(),
            Route::List(Page::Home(HomeTab::Recommend), _)
        ));
        assert!(history.travel(1));
        assert!(history.subpage() == Some(popular(PopularTab::Videos)));

        history.push_at(parent, Some(popular(PopularTab::Classics)));
        assert!(history.route_at_offset(1).is_none());
        assert_eq!(history.pages().count(), 2);
    }
}
