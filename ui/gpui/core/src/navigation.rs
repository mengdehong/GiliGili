use app_core::{messages::NoticeKind, pgc_browse::BrowseKind};
use gpui_kit::{Window, WindowId, assets::IconName};
use serde::{Deserialize, Serialize};

use crate::preferences::{NavigationLayout, NavigationPrefs};
pub use ui_model::navigation::{
    with_last_tab, AreaSelection, FeedTab, HomeTab, LiveTab, PgcMode, PgcCardList, FilmTab,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Destination {
    Home,
    Search,
    Dynamics,
    Live,
    Anime,
    Film,
    WatchLater,
    Favorites,
    History,
    Offline,
    Messages,
    Me,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimaryNavigationPosition {
    First,
    Second,
    Third,
    Fourth,
    Fifth,
    Sixth,
    Seventh,
    Eighth,
    Ninth,
}

impl PrimaryNavigationPosition {
    pub const ALL: [Self; 9] = [
        Self::First,
        Self::Second,
        Self::Third,
        Self::Fourth,
        Self::Fifth,
        Self::Sixth,
        Self::Seventh,
        Self::Eighth,
        Self::Ninth,
    ];

    pub fn destination(self, navigation: &NavigationPrefs) -> Option<Destination> {
        navigation.shortcut_destinations().nth(self as usize)
    }

    pub fn of(destination: Destination, navigation: &NavigationPrefs) -> Option<Self> {
        navigation
            .shortcut_destinations()
            .zip(Self::ALL)
            .find_map(|(item, position)| (item == destination).then_some(position))
    }
}

impl NavigationPrefs {
    pub fn shortcut_destinations(&self) -> impl Iterator<Item = Destination> + '_ {
        self.primary_destinations().chain(self.sidebar_library())
    }
    pub fn sidebar_tools(&self) -> impl Iterator<Item = Destination> + '_ {
        self.destinations
            .iter()
            .filter(|entry| entry.item == Destination::Messages && entry.visible)
            .map(|entry| entry.item)
            .chain([Destination::Settings, Destination::Me])
    }

    pub fn primary_destinations(&self) -> impl Iterator<Item = Destination> + '_ {
        self.destinations
            .iter()
            .filter(|entry| {
                entry.visible
                    && !entry.item.is_library()
                    && entry.item.reorderable_in(NavigationLayout::Sidebar)
            })
            .map(|entry| entry.item)
    }

    pub fn sidebar_library(&self) -> impl Iterator<Item = Destination> + '_ {
        self.destinations
            .iter()
            .filter(|entry| entry.visible && entry.item.is_library())
            .map(|entry| entry.item)
    }

    pub fn is_destination_visible(&self, item: Destination) -> bool {
        (self.layout == NavigationLayout::Bottom || item != Destination::Search)
            && self
                .destinations
                .iter()
                .any(|entry| entry.item == item && entry.visible)
    }
}

impl Destination {
    const MENU: [(Self, &'static str, IconName); 13] = [
        (Self::Home, "首页", IconName::House),
        (Self::Search, "搜索", IconName::Search),
        (Self::Dynamics, "动态", IconName::Activity),
        (Self::Live, "直播", IconName::Antenna),
        (Self::Anime, "番剧", IconName::Tv),
        (Self::Film, "影视", IconName::Clapperboard),
        (Self::WatchLater, "待看", IconName::Clock),
        (Self::Favorites, "收藏", IconName::Star),
        (Self::History, "历史", IconName::ListVideo),
        (Self::Offline, "缓存", IconName::Download),
        (Self::Messages, "消息", IconName::Bell),
        (Self::Me, "我的", IconName::CircleUser),
        (Self::Settings, "设置", IconName::Settings),
    ];

    pub const ALL: [Self; 13] = [
        Self::MENU[0].0,
        Self::MENU[1].0,
        Self::MENU[2].0,
        Self::MENU[3].0,
        Self::MENU[4].0,
        Self::MENU[5].0,
        Self::MENU[6].0,
        Self::MENU[7].0,
        Self::MENU[8].0,
        Self::MENU[9].0,
        Self::MENU[10].0,
        Self::MENU[11].0,
        Self::MENU[12].0,
    ];

    pub const fn label(self) -> &'static str {
        Self::MENU[self as usize].1
    }

    pub fn icon(self) -> IconName {
        Self::MENU[self as usize].2
    }

    pub fn library(self) -> Option<Library> {
        match self {
            Self::WatchLater => Some(Library::WatchLater),
            Self::Favorites => Some(Library::Favorites),
            Self::History => Some(Library::History),
            Self::Offline => Some(Library::Offline),
            _ => None,
        }
    }

    pub fn from_library(library: Library) -> Option<Self> {
        match library {
            Library::WatchLater => Some(Self::WatchLater),
            Library::Favorites => Some(Self::Favorites),
            Library::History => Some(Self::History),
            Library::Offline => Some(Self::Offline),
            Library::Subscriptions => None,
        }
    }

    pub fn is_library(self) -> bool {
        self.library().is_some()
    }

    pub fn default_visible(self) -> bool {
        !self.is_library()
    }

    pub fn can_start(self) -> bool {
        !matches!(self, Self::Messages | Self::Settings)
    }

    pub fn is_fixed(self) -> bool {
        matches!(self, Self::Me | Self::Settings)
    }

    pub fn editable_in(self, layout: NavigationLayout) -> bool {
        !self.is_fixed() && (layout == NavigationLayout::Bottom || self != Self::Search)
    }

    pub fn reorderable_in(self, layout: NavigationLayout) -> bool {
        self.editable_in(layout) && (layout == NavigationLayout::Bottom || self != Self::Messages)
    }

    pub fn can_move_with(self, other: Self, layout: NavigationLayout) -> bool {
        self.reorderable_in(layout)
            && other.reorderable_in(layout)
            && (layout == NavigationLayout::Bottom || self.is_library() == other.is_library())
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
pub enum MineTab {
    Media,
    Library(Library),
    Profile,
    Connections,
    Blacklist,
}

impl MineTab {
    pub fn all() -> impl Iterator<Item = Self> {
        [Self::Media, Self::Library(Library::Favorites), Self::Profile].into_iter()
    }

    pub fn primary(self) -> Self {
        match self {
            Self::Connections | Self::Blacklist => Self::Profile,
            Self::Library(Library::Subscriptions) => Self::Library(Library::Favorites),
            Self::Library(Library::History | Library::WatchLater | Library::Offline) => Self::Media,
            tab => tab,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Library(Library::Favorites) => "收藏",
            Self::Library(Library::Subscriptions) => "订阅",
            Self::Library(Library::Offline) => "离线",
            Self::Library(item) => item.label(),
            Self::Media => "媒体库",
            Self::Profile => "空间",
            Self::Connections => "关注与粉丝",
            Self::Blacklist => "屏蔽与黑名单",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Media => IconName::ListVideo,
            Self::Library(item) => item.icon(),
            Self::Profile => IconName::CircleUser,
            Self::Connections => IconName::Users,
            Self::Blacklist => IconName::Shield,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum MessageTab {
    Inbox,
    Notices(NoticeKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Page {
    Home(HomeTab),
    Section(Destination),
    Mine(MineTab),
    Messages(MessageTab),
    Settings(SettingsSection),
}

impl Page {
    pub fn pgc_kind(self) -> Option<BrowseKind> {
        match self {
            Self::Section(Destination::Anime) => Some(BrowseKind::Anime),
            Self::Section(Destination::Film) => Some(BrowseKind::Film),
            _ => None,
        }
    }

    pub fn library(self) -> Option<Library> {
        match self {
            Self::Mine(MineTab::Library(library)) => Some(library),
            Self::Section(destination) => destination.library(),
            _ => None,
        }
    }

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

pub use ui_model::settings::{SettingsCategory, SettingsSection};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct VisitKey {
    pub window: WindowId,
    pub id: u64,
}

impl VisitKey {
    pub fn new(window: &Window, id: u64) -> Self {
        Self { window: window.window_handle().window_id(), id }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BrowseSubpage {
    Live(LiveTab),
    Anime(PgcMode),
    Film(FilmTab),
}

impl BrowseSubpage {
    pub fn page(self) -> Page {
        match self {
            Self::Live(_) => Page::Section(Destination::Live),
            Self::Anime(_) => Page::Section(Destination::Anime),
            Self::Film(_) => Page::Section(Destination::Film),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_open_on_accounts_first_in_the_toolbar() {
        assert_eq!(SettingsSection::default(), SettingsSection::Accounts);
        assert_eq!(
            SettingsCategory::ALL.map(SettingsCategory::label),
            ["账号", "外观", "观看", "内容", "系统"]
        );
    }

    #[test]
    fn sidebar_places_messages_above_settings_regardless_of_saved_order() {
        let mut prefs: NavigationPrefs = serde_json::from_str(
            r#"{"destinations":[{"item":"settings","visible":true},{"item":"messages","visible":true}]}"#,
        ).unwrap();
        assert_eq!(
            prefs.sidebar_tools().collect::<Vec<_>>(),
            [Destination::Messages, Destination::Settings, Destination::Me]
        );
        assert_eq!(prefs.editable_destinations().last().unwrap().item, Destination::Messages);
        assert_eq!(PrimaryNavigationPosition::of(Destination::Messages, &prefs), None);
        prefs.toggle_destination(Destination::Messages);
        assert_eq!(
            prefs.sidebar_tools().collect::<Vec<_>>(),
            [Destination::Settings, Destination::Me]
        );
        prefs.toggle_destination(Destination::Messages);
        assert_eq!(prefs.sidebar_tools().next(), Some(Destination::Messages));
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
        assert_eq!(PrimaryNavigationPosition::of(Destination::Film, &navigation), Some(fifth),);

        navigation.move_destination(Destination::Home, Destination::Film);
        assert_eq!(fifth.destination(&navigation), Some(Destination::Home));

        navigation.toggle_destination(Destination::Home);
        assert_eq!(fifth.destination(&navigation), None);
        assert_eq!(
            PrimaryNavigationPosition::of(Destination::Film, &navigation),
            Some(PrimaryNavigationPosition::Fourth),
        );
    }

    #[test]
    fn library_sidebar_destinations_default_hidden_and_reorder_within_their_own_group() {
        let mut prefs: NavigationPrefs =
            serde_json::from_str(r#"{"destinations":[{"item":"home","visible":true}]}"#).unwrap();
        assert!(prefs.sidebar_library().next().is_none());
        for item in [
            Destination::WatchLater,
            Destination::Favorites,
            Destination::History,
            Destination::Offline,
        ] {
            assert!(!prefs.is_destination_visible(item));
            assert_eq!(PrimaryNavigationPosition::of(item, &prefs), None);
        }

        prefs.toggle_destination(Destination::WatchLater);
        prefs.toggle_destination(Destination::Offline);
        assert_eq!(
            prefs.sidebar_library().collect::<Vec<_>>(),
            [Destination::WatchLater, Destination::Offline]
        );
        assert_eq!(
            PrimaryNavigationPosition::of(Destination::WatchLater, &prefs),
            Some(PrimaryNavigationPosition::Sixth)
        );
        assert_eq!(
            PrimaryNavigationPosition::of(Destination::Offline, &prefs),
            Some(PrimaryNavigationPosition::Seventh)
        );
        assert_eq!(
            PrimaryNavigationPosition::Sixth.destination(&prefs),
            Some(Destination::WatchLater)
        );
        assert_eq!(
            PrimaryNavigationPosition::Eighth.destination(&prefs),
            None
        );
        assert_eq!(
            prefs.primary_destinations().collect::<Vec<_>>(),
            [
                Destination::Home,
                Destination::Dynamics,
                Destination::Live,
                Destination::Anime,
                Destination::Film,
            ]
        );

        prefs.move_destination(Destination::Offline, Destination::WatchLater);
        assert_eq!(
            prefs.sidebar_library().collect::<Vec<_>>(),
            [Destination::Offline, Destination::WatchLater]
        );
        prefs.move_destination(Destination::Offline, Destination::Home);
        assert_eq!(
            prefs.sidebar_library().collect::<Vec<_>>(),
            [Destination::Offline, Destination::WatchLater]
        );
        assert_eq!(prefs.primary_destinations().next(), Some(Destination::Home));
    }
}
