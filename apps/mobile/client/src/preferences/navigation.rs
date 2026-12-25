//! Persistent page identities are independent of the current input mode,
//! screen size and available host services.
use crate::catalog::Home;
use app_core::search::Category;
use serde::{Deserialize, Serialize};
use ui_model::navigation::{FeedTab, FilmTab, LiveTab, NavigationLayout, PgcMode, Placement};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MineStart {
    #[default]
    Media,
    Favorites,
    Profile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Primary {
    Home,
    Search,
    History,
    Live,
    Social,
    Downloads,
    Account,
    Settings,
    Anime,
    Film,
    #[serde(skip)]
    Mine,
    #[serde(skip)]
    Notifications,
}

impl Primary {
    const ALL: [Self; 10] = [
        Self::Home,
        Self::Search,
        Self::Social,
        Self::Live,
        Self::Anime,
        Self::Film,
        Self::History,
        Self::Downloads,
        Self::Account,
        Self::Settings,
    ];

    pub fn channel(tab: Home) -> Option<Self> {
        match tab {
            Home::Anime => Some(Self::Anime),
            Home::Film => Some(Self::Film),
            _ => None,
        }
    }

    pub fn section(self) -> Option<Home> {
        match self {
            Self::Anime => Some(Home::Anime),
            Self::Film => Some(Home::Film),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "首页",
            Self::Anime => "番剧",
            Self::Film => "影视",
            Self::Search => "搜索",
            Self::History => "历史和片单",
            Self::Live => "直播",
            Self::Social => "动态和话题",
            Self::Downloads => "离线下载",
            Self::Account => "账号管理",
            Self::Settings => "设置",
            Self::Mine => "我的",
            Self::Notifications => "通知",
        }
    }

    pub fn movable(self) -> bool {
        !matches!(
            self,
            Self::Home | Self::Settings | Self::Mine | Self::Notifications | Self::Account
        )
    }

    pub fn can_hide(self) -> bool {
        self.movable() && self != Self::Search
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Navigation {
    pub layout: NavigationLayout,
    pub home_views: Vec<Placement<Home>>,
    pub destinations: Vec<Placement<Primary>>,
    pub home_start: Home,
    pub search_start: Category,
    pub dynamics_start: Option<FeedTab>,
    pub live_start: Option<LiveTab>,
    pub anime_start: Option<PgcMode>,
    pub film_start: Option<FilmTab>,
    pub mine_start: MineStart,
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            layout: NavigationLayout::default(),
            home_views: Placement::defaults(&Self::TABS),
            destinations: Placement::defaults(&Primary::ALL),
            home_start: Home::default(),
            search_start: Category::default(),
            dynamics_start: Some(FeedTab::default()),
            live_start: Some(LiveTab::default()),
            anime_start: Some(PgcMode::default()),
            film_start: Some(FilmTab::Featured),
            mine_start: MineStart::default(),
        }
    }
}

impl Navigation {
    const TABS: [Home; 5] = [
        Home::Recommended,
        Home::Popular,
        Home::Ranking,
        Home::Weekly,
        Home::Classics,
    ];
    pub fn normalize(&mut self) {
        if matches!(self.film_start, Some(FilmTab::Category(_))) {
            self.film_start = Some(FilmTab::Category(FilmTab::DEFAULT_CATEGORY));
        }
        let mut legacy: Vec<_> = self
            .home_views
            .iter()
            .filter_map(|entry| {
                Some(Placement {
                    item: Primary::channel(entry.item)?,
                    visible: entry.visible,
                })
            })
            .collect();
        self.home_views
            .retain(|entry| Primary::channel(entry.item).is_none());
        Placement::normalize_tabs(&mut self.home_views, &Self::TABS);
        for item in [Primary::Anime, Primary::Film] {
            if !self
                .destinations
                .iter()
                .chain(&legacy)
                .any(|e| e.item == item)
            {
                legacy.push(Placement {
                    item,
                    visible: true,
                });
            }
        }
        if !legacy.is_empty() {
            let original = [
                Primary::Home,
                Primary::Search,
                Primary::History,
                Primary::Live,
                Primary::Social,
                Primary::Downloads,
                Primary::Account,
                Primary::Settings,
            ];
            let default_order = self.destinations.iter().map(|e| e.item).eq(original);
            if default_order {
                self.destinations
                    .sort_by_key(|e| Primary::ALL.iter().position(|p| *p == e.item));
            }
            let mut slot = self
                .destinations
                .iter()
                .position(|e| e.item == Primary::Live)
                .map_or(self.destinations.len(), |index| index + 1);
            for entry in legacy {
                if let Some(existing) = self.destinations.iter_mut().find(|e| e.item == entry.item)
                {
                    existing.visible = entry.visible;
                } else {
                    self.destinations.insert(slot, entry);
                    slot += 1;
                }
            }
        }
        Placement::normalize(&mut self.destinations, &Primary::ALL);
        self.destinations.sort_by_key(|e| match e.item {
            Primary::Home => 0,
            Primary::Account => 2,
            Primary::Settings => 3,
            _ => 1,
        });
        for entry in &mut self.destinations {
            entry.visible |= !entry.item.can_hide();
        }
        self.home_start = self.available(self.home_start);
    }
    pub fn available(&self, preferred: Home) -> Home {
        if self.start_choices().any(|item| item == preferred) {
            preferred
        } else {
            Placement::first(&self.home_views, Some(self.home_start))
        }
    }

    pub fn start_choices(&self) -> impl Iterator<Item = Home> + '_ {
        self.tabs()
            .chain(self.primary().filter_map(Primary::section))
    }

    pub fn home_tab(&self) -> Home {
        Placement::first(&self.home_views, Some(self.home_start))
    }

    pub fn tabs(&self) -> impl Iterator<Item = Home> + '_ {
        Placement::visible(&self.home_views)
    }

    pub fn primary(&self) -> impl Iterator<Item = Primary> + '_ {
        Placement::visible(&self.destinations)
    }

    pub fn toggle_home(&mut self, tab: Home) {
        if let Some(primary) = Primary::channel(tab) {
            self.toggle_destination(primary);
            return;
        }
        Placement::toggle(&mut self.home_views, tab);
        self.home_start = self.available(self.home_start);
    }

    pub fn toggle_destination(&mut self, item: Primary) {
        if item.can_hide() {
            Placement::toggle(&mut self.destinations, item);
            self.home_start = self.available(self.home_start);
        }
    }

    pub fn move_home(&mut self, from: Home, to: Home) {
        Placement::move_to(&mut self.home_views, from, to, |_| true);
    }

    pub fn move_destination(&mut self, from: Primary, to: Primary) {
        Placement::move_to(&mut self.destinations, from, to, Primary::movable);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::Preferences;

    #[test]
    fn navigation_survives_restart_and_hiding_start_only_changes_the_fallback() {
        let mut prefs = Preferences::default();
        let nav = &mut prefs.navigation;
        nav.home_start = Home::Popular;
        nav.move_home(Home::Classics, Home::Recommended);
        nav.move_destination(Primary::Live, Primary::Search);
        nav.toggle_destination(Primary::Social);
        nav.toggle_destination(Primary::Search);
        nav.toggle_destination(Primary::Home);
        nav.move_destination(Primary::Settings, Primary::History);
        let saved = prefs.encode(serde_json::Value::Null).unwrap();
        let mut restarted = Preferences::decode(saved).unwrap();
        assert_eq!(restarted, prefs);
        let nav = &mut restarted.navigation;
        assert_eq!(
            nav.primary().collect::<Vec<_>>(),
            [
                Primary::Home,
                Primary::Live,
                Primary::Search,
                Primary::Anime,
                Primary::Film,
                Primary::History,
                Primary::Downloads,
                Primary::Account,
                Primary::Settings
            ]
        );
        assert_eq!(nav.available(Home::Ranking), Home::Ranking);
        nav.toggle_home(Home::Popular);
        assert_eq!(nav.home_start, Home::Recommended);
        nav.toggle_home(Home::Recommended);
        assert_eq!(nav.home_start, Home::Classics);
        for tab in Home::ALL {
            nav.toggle_home(tab);
        }
        assert!(nav.tabs().any(|item| item == nav.home_start));
    }

    #[test]
    fn legacy_channels_move_to_primary_without_losing_start_order_or_visibility() {
        let mut prefs = Navigation {
            home_views: Placement::defaults(&Home::ALL),
            destinations: Placement::defaults(&[
                Primary::Home,
                Primary::Search,
                Primary::History,
                Primary::Live,
                Primary::Social,
                Primary::Downloads,
                Primary::Account,
                Primary::Settings,
            ]),
            home_start: Home::Film,
            ..Default::default()
        };
        Placement::move_to(&mut prefs.home_views, Home::Film, Home::Anime, |_| true);
        Placement::toggle(&mut prefs.home_views, Home::Anime);
        prefs.normalize();
        assert_eq!(prefs.tabs().collect::<Vec<_>>(), Navigation::TABS);
        assert_eq!(prefs.home_start, Home::Film);
        assert_eq!(prefs.home_tab(), Home::Recommended);
        assert!(!prefs.primary().any(|e| e == Primary::Anime));
        prefs.toggle_destination(Primary::Anime);
        assert_eq!(
            prefs.primary().take(6).collect::<Vec<_>>(),
            [
                Primary::Home,
                Primary::Search,
                Primary::Social,
                Primary::Live,
                Primary::Film,
                Primary::Anime
            ]
        );
        prefs.toggle_destination(Primary::Film);
        assert_eq!(prefs.home_start, Home::Recommended);
        let original = prefs.clone();
        prefs.normalize();
        assert_eq!(prefs, original);
    }

    #[test]
    fn repair_deduplicates_restores_anchors_and_does_not_reset_other_fields() {
        let mut nav = Navigation::default();
        nav.destinations.reverse();
        nav.destinations.pop();
        nav.destinations.push(nav.destinations[0]);
        for entry in &mut nav.destinations {
            entry.visible = false;
        }
        for entry in &mut nav.home_views {
            entry.visible = false;
        }
        nav.normalize();
        assert_eq!(nav.tabs().collect::<Vec<_>>(), [Home::Recommended]);
        assert_eq!(
            nav.primary().collect::<Vec<_>>(),
            [
                Primary::Home,
                Primary::Search,
                Primary::Account,
                Primary::Settings
            ]
        );
        let prefs = Preferences::decode(serde_json::json!({
            "autoplay": false,
            "navigation": {"home_start": "missing_tab"},
        }))
        .unwrap();
        assert!(!prefs.autoplay);
        assert_eq!(prefs.navigation, Navigation::default());
    }
}
