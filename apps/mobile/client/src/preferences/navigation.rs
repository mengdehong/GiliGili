//! Persistent page identities are independent of the current input mode,
//! screen size and available host services.
use crate::catalog::Home;
use serde::{Deserialize, Serialize};
use ui_model::navigation::{NavigationLayout, Placement};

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
    #[serde(skip)]
    Mine,
}

impl Primary {
    const ALL: [Self; 8] = [
        Self::Home,
        Self::Search,
        Self::History,
        Self::Live,
        Self::Social,
        Self::Downloads,
        Self::Account,
        Self::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "首页",
            Self::Search => "搜索",
            Self::History => "历史和片单",
            Self::Live => "直播",
            Self::Social => "动态和话题",
            Self::Downloads => "离线下载",
            Self::Account => "账号管理",
            Self::Settings => "设置",
            Self::Mine => "我的",
        }
    }

    pub fn movable(self) -> bool {
        !matches!(self, Self::Home | Self::Settings | Self::Mine)
    }

    pub fn can_hide(self) -> bool {
        // A narrow window does not have a second search button.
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
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            layout: NavigationLayout::default(),
            home_views: Placement::defaults(&Home::ALL),
            destinations: Placement::defaults(&Primary::ALL),
            home_start: Home::default(),
        }
    }
}

impl Navigation {
    pub fn normalize(&mut self) {
        Placement::normalize_tabs(&mut self.home_views, &Home::ALL);
        self.home_start = Placement::first(&self.home_views, Some(self.home_start));
        Placement::normalize(&mut self.destinations, &Primary::ALL);
        self.destinations.sort_by_key(|e| match e.item {
            Primary::Home => 0,
            Primary::Settings => 2,
            _ => 1,
        });
        for entry in &mut self.destinations {
            entry.visible |= !entry.item.can_hide();
        }
    }

    pub fn available(&self, preferred: Home) -> Home {
        Placement::available(&self.home_views, preferred, Some(self.home_start))
    }

    pub fn tabs(&self) -> impl Iterator<Item = Home> + '_ {
        Placement::visible(&self.home_views)
    }

    pub fn primary(&self) -> impl Iterator<Item = Primary> + '_ {
        Placement::visible(&self.destinations)
    }

    pub fn toggle_home(&mut self, tab: Home) {
        Placement::toggle(&mut self.home_views, tab);
        self.home_start = self.available(self.home_start);
    }

    pub fn toggle_destination(&mut self, item: Primary) {
        if item.can_hide() {
            Placement::toggle(&mut self.destinations, item);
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
        nav.move_home(Home::Film, Home::Recommended);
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
        assert_eq!(nav.home_start, Home::Film);
        for tab in Home::ALL {
            nav.toggle_home(tab);
        }
        assert!(nav.tabs().any(|item| item == nav.home_start));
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
            [Primary::Home, Primary::Search, Primary::Settings,]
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
