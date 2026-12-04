pub(crate) mod chrome;
pub(crate) mod swipe;

use std::{collections::HashMap, rc::Rc};

use gpui_kit::{Entity, Subscription, assets::IconName};
use serde::{Deserialize, Serialize};

use crate::{detail::DetailView, preferences::NavigationPrefs};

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

impl SidebarSlot {
    pub(crate) const ALL: [Self; 4] = [Self::Main, Self::Utilities, Self::Profile, Self::Toolbar];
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
    Ranking,
    Film,
}

impl HomeTab {
    pub const ALL: [Self; 4] = [Self::Recommend, Self::Popular, Self::Ranking, Self::Film];

    pub fn label(self) -> &'static str {
        match self {
            Self::Recommend => "推荐",
            Self::Popular => "热门",
            Self::Ranking => "分区",
            Self::Film => "影视",
        }
    }

    pub fn has_feed(self) -> bool {
        matches!(self, Self::Recommend | Self::Popular | Self::Ranking)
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
pub enum Page {
    Home(HomeTab),
    Section(Destination),
    Mine(MineTab),
}

impl Page {
    pub fn destination(self) -> Destination {
        match self {
            Self::Home(_) => Destination::Home,
            Self::Section(destination) => destination,
            Self::Mine(_) => Destination::Me,
        }
    }
}

#[derive(Clone)]
pub enum Route {
    List(Page, Rc<crate::PageState>),
    Comments(Entity<crate::comments::CommentsView>),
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
        _subscriptions: Rc<[Subscription; 5]>,
    },
    Live {
        view: Entity<crate::live_view::LiveView>,
        _volume: Rc<Subscription>,
    },
}

impl Route {
    pub(crate) fn mine_tab(&self) -> Option<MineTab> {
        match self {
            Self::List(Page::Mine(tab), _) => Some(*tab),
            Self::Favorites { mine, .. } => *mine,
            _ => None,
        }
    }
}

pub struct History {
    routes: Vec<Route>,
    current: usize,
    home_pages: HashMap<HomeTab, Rc<crate::PageState>>,
}

impl History {
    pub fn new(route: Route) -> Self {
        let mut history = Self {
            routes: Vec::new(),
            current: 0,
            home_pages: HashMap::new(),
        };
        history.push(route);
        history
    }

    pub fn current(&self) -> &Route {
        &self.routes[self.current]
    }

    pub(crate) fn home_page(&self, tab: HomeTab) -> Option<&Rc<crate::PageState>> {
        self.home_pages.get(&tab)
    }

    pub(crate) fn pages(&self) -> impl Iterator<Item = (Page, &crate::PageState)> {
        self.routes
            .iter()
            .filter_map(|route| match route {
                Route::List(page, state) if !matches!(page, Page::Home(_)) => {
                    Some((*page, state.as_ref()))
                }
                _ => None,
            })
            .chain(
                self.home_pages
                    .iter()
                    .map(|(&tab, state)| (Page::Home(tab), state.as_ref())),
            )
    }

    pub fn route_at_offset(&self, direction: isize) -> Option<&Route> {
        self.routes.get(self.current.checked_add_signed(direction)?)
    }

    pub fn travel(&mut self, direction: isize) -> bool {
        if self.route_at_offset(direction).is_none() {
            return false;
        }
        self.current = self.current.saturating_add_signed(direction);
        true
    }

    pub fn destination(&self) -> Option<Destination> {
        self.routes[..=self.current]
            .iter()
            .rev()
            .find_map(|route| match route {
                Route::List(page, _) => Some(page.destination()),
                Route::Favorites { mine: Some(_), .. } => Some(Destination::Me),
                Route::Live { .. } => Some(Destination::Live),
                Route::Dynamics { .. } => Some(Destination::Dynamics),
                Route::Detail { .. }
                | Route::Comments(_)
                | Route::Article { .. }
                | Route::PgcReviews(_)
                | Route::Space { .. }
                | Route::Favorites { .. } => None,
            })
    }

    pub fn push(&mut self, route: Route) {
        let route = match route {
            Route::List(page @ Page::Home(tab), state) => {
                Route::List(page, self.home_pages.entry(tab).or_insert(state).clone())
            }
            route => route,
        };
        self.routes.truncate(self.current + 1);
        self.current = self.routes.len();
        self.routes.push(route);
    }
}
