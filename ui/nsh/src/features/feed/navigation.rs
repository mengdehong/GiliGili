use super::*;
use crate::kit::{
    navigation::{RailItem, RailPlacement, Reselect, destinations},
    tabs::{ScrollableTabs, TabItem},
};
use nsh_client::preferences::navigation::Navigation;
use ui_model::navigation::NavigationLayout;

#[derive(Clone, Copy)]
enum RailOwner {
    Browse,
    Detail,
    Page(PageRail),
}

#[derive(Clone, Copy)]
pub(in crate::features) struct PageRail {
    browser: Option<Stored<Browser>>,
    active: Primary,
    focus: Signal<Option<Primary>>,
    busy: Memo<bool>,
}

impl PageRail {
    pub(in crate::features) fn new(
        browser: Option<Browser>,
        active: Primary,
        busy: impl Fn() -> bool + 'static,
    ) -> Self {
        let focus = signal(None);
        if let Some(b) = browser.filter(|b| b.shell.family == UiFamily::LargeScreen) {
            effect(move || {
                if !b.shell.keys.get() {
                    focus.set(None);
                }
            });
        }
        Self {
            browser: browser.map(stored),
            active,
            focus,
            busy: computed(busy),
        }
    }

    pub(in crate::features) fn has_browser(self) -> bool {
        self.browser.is_some()
    }

    fn rail_browser(self) -> Option<Browser> {
        self.browser
            .map(|browser| browser.get())
            .filter(|b| b.shell.family == UiFamily::LargeScreen)
    }

    pub(in crate::features) fn open_history(self) {
        let Some(browser) = self.browser else { return };
        let browser = browser.get();
        browser.sheet.set(None);
        browser.go(Browse::History(String::new()));
    }

    pub(in crate::features) fn open_space(
        self,
        uid: std::num::NonZeroU64,
        section: nsh_client::creator::Section,
    ) {
        use nsh_client::creator::{Query, Shelf};
        let Some(browser) = self.browser else { return };
        let browser = browser.get();
        browser.sheet.set(None);
        let route = Browse::Creator(Query::mine(uid, Shelf::Account(section)));
        if browser.shell.family == UiFamily::Phone {
            browser.open_grid(route, None);
        } else {
            browser.go(route);
        }
    }

    pub(in crate::features) fn content_width(self, ctx: UiContext) -> f32 {
        ctx.content_width()
            - if self.rail_browser().is_some() {
                ctx.rail_width()
            } else {
                0.
            }
    }

    pub(in crate::features) fn body(
        self,
        ctx: Memo<UiContext>,
        content: View,
        covered: impl Fn() -> bool + Copy + 'static,
    ) -> View {
        let Some(b) = self.rail_browser() else {
            return content.pl(move || px(ctx.get().overscan_padding().left));
        };
        crate::kit::navigation::workspace_body(
            b.workspace_rail(RailOwner::Page(self), covered),
            content,
        )
    }

    pub(in crate::features) fn focused(self) -> bool {
        self.focus.get().is_some()
    }

    pub(in crate::features) fn key(self, key: &str, at_back: bool) -> bool {
        let Some(b) = self.rail_browser() else {
            return false;
        };
        let key = if key == "left" && at_back && !self.focused() {
            "rail"
        } else {
            key
        };
        b.rail_key(key, self.focus, self.active, |item| self.select(item))
    }

    pub(in crate::features) fn select(self, item: Primary) {
        let Some(b) = self.rail_browser() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        self.focus.set(None);
        if matches!(self.active, Primary::Settings | Primary::Notifications) && item == self.active
        {
            return;
        }
        if self.active == Primary::Search {
            b.search.set(false);
            dismiss_keyboard();
            b.select_rail(item);
            return;
        }
        b.sheet.set(None);
        if b.route.with_untracked(|r| destination(r, b.shell.family)) != item {
            b.select_rail(item);
        } else {
            b.focus.set(Focus::Rail(item));
        }
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Chrome {
    pub(super) start: Home,
    pub(super) home: Home,
    pub(super) layout: NavigationLayout,
    pub(super) primary: Vec<Primary>,
    pub(super) tabs: Vec<Tab>,
}

impl Chrome {
    pub(super) fn new(
        prefs: &Navigation,
        experience: crate::policy::Experience,
        supported: impl Fn(Primary) -> bool,
    ) -> Self {
        use crate::policy::Experience;
        let (tabs, primary) = match experience {
            Experience::Tablet => (
                prefs.tabs().map(Tab::Feed).collect(),
                prefs
                    .primary()
                    .filter(|&item| {
                        !matches!(
                            item,
                            Primary::Account
                                | Primary::Downloads
                                | Primary::History
                                | Primary::Settings
                        ) && supported(item)
                    })
                    .chain([Primary::Notifications, Primary::Settings, Primary::Mine])
                    .collect(),
            ),
            Experience::Tv => (
                Navigation::TABS.into_iter().map(Tab::Feed).collect(),
                [
                    Primary::Home,
                    Primary::Social,
                    Primary::Live,
                    Primary::Anime,
                    Primary::Film,
                ]
                .into_iter()
                .filter(|&item| supported(item))
                .chain([Primary::Settings, Primary::Mine])
                .collect(),
            ),
            Experience::Phone => (PHONE_TABS.to_vec(), prefs.phone_primary(&supported)),
        };
        let desktop = experience != Experience::Phone;
        let start = if !desktop && CHARTS.contains(&prefs.home_start) {
            Home::Popular
        } else {
            prefs.home_start
        };
        let home = match experience {
            Experience::Tablet => prefs.home_tab(),
            Experience::Tv => {
                if Navigation::TABS.contains(&start) {
                    start
                } else {
                    Home::Recommended
                }
            }
            Experience::Phone => start,
        };
        Self {
            start,
            home,
            layout: prefs.layout,
            primary,
            tabs,
        }
    }

    pub(super) fn uses_bottom(&self, ctx: crate::policy::UiContext) -> bool {
        ctx.uses_bottom_nav()
    }

    #[cfg(test)]
    pub(super) fn uses_rail(&self, ctx: crate::policy::UiContext) -> bool {
        ctx.uses_side_rail()
    }

    /// Group side-rail destinations into Primary Browse (top) and System Utilities
    /// (bottom), preserving user order within each group.
    pub(super) fn side_rail_groups(&self) -> (Vec<Primary>, Vec<Primary>) {
        let mut split = self.primary.len();
        while split > 0
            && matches!(
                self.primary[split - 1],
                Primary::Downloads | Primary::Notifications | Primary::Settings | Primary::Mine
            )
        {
            split -= 1;
        }
        let (browse, utility) = self.primary.split_at(split);
        (browse.to_vec(), utility.to_vec())
    }

    pub(super) fn focus(&self, ctx: crate::policy::UiContext, item: Primary) -> Focus {
        if item == Primary::Search && !self.primary.contains(&item) {
            return Focus::Tool(SEARCH_TOOL);
        }
        let item = self.resolve_primary(ctx, item);
        Focus::Rail(if self.primary.contains(&item) {
            item
        } else {
            Primary::Home
        })
    }

    pub(super) fn resolve_primary(&self, ctx: crate::policy::UiContext, item: Primary) -> Primary {
        match item {
            Primary::History | Primary::WatchLater | Primary::Favorites => {
                if ctx.family() == UiFamily::Phone && self.primary.contains(&item) {
                    item
                } else {
                    Primary::Mine
                }
            }
            Primary::Live if ctx.family() == UiFamily::Phone => Primary::Home,
            _ => item,
        }
    }

    pub(super) fn phone_active(&self, route: &Browse, entered_from_mine: bool) -> Option<Primary> {
        let dest = destination(route, UiFamily::Phone);
        match dest {
            Primary::History | Primary::WatchLater | Primary::Favorites => {
                if !entered_from_mine && self.primary.contains(&dest) {
                    Some(dest)
                } else {
                    Some(Primary::Mine)
                }
            }
            Primary::Live => Some(Primary::Home),
            _ => self.primary.contains(&dest).then_some(dest),
        }
    }

    pub(super) fn adjacent(&self, current: Focus, forward: bool) -> Focus {
        let Some(index) = self
            .primary
            .iter()
            .position(|&item| Focus::Rail(item) == current)
        else {
            return self
                .primary
                .first()
                .copied()
                .map_or(Focus::Rail(Primary::Home), Focus::Rail);
        };
        let next = if forward {
            (index + 1).min(self.primary.len().saturating_sub(1))
        } else {
            index.saturating_sub(1)
        };
        self.primary.get(next).copied().map_or(current, Focus::Rail)
    }

    pub(super) fn primary_tab(&self, tab: Tab) -> Tab {
        if self.tabs.contains(&Tab::Live) {
            tab.primary()
        } else {
            tab
        }
    }

    fn visible(&self, route: &Browse) -> bool {
        if !self.tabs.contains(&Tab::Live)
            && let Some(item) = route.tab().and_then(Primary::channel)
        {
            return self.primary.contains(&item);
        }
        route
            .tab()
            .map(Tab::Feed)
            .is_none_or(|tab| self.tabs.contains(&self.primary_tab(tab)))
    }
}

pub(super) fn tool(tab: Tab) -> usize {
    match tab {
        Tab::Feed(home) => home as usize,
        Tab::Live => LIVE_TOOL,
    }
}

fn primary(ctx: UiContext, item: Primary) -> Primary {
    match item {
        Primary::History | Primary::WatchLater | Primary::Favorites => Primary::Mine,
        Primary::Live if ctx.family() == UiFamily::Phone => Primary::Home,
        _ => item,
    }
}

pub(super) fn destination(route: &Browse, family: UiFamily) -> Primary {
    if family == UiFamily::LargeScreen
        && let Some(item) = route.tab().and_then(Primary::channel)
    {
        return item;
    }
    match route {
        Browse::Mine => Primary::Mine,
        Browse::Creator(q) if q.mine => Primary::Mine,
        Browse::Home(_) | Browse::Channel(_) => Primary::Home,
        Browse::Search(_) | Browse::Creator(_) => Primary::Search,
        Browse::History(_) => Primary::History,
        Browse::Library(q, _) if q.favorites() => Primary::Favorites,
        Browse::Library(nsh_client::library::Query::WatchLater { .. }, _) => Primary::WatchLater,
        Browse::Library(..) => Primary::History,
        Browse::Live(..) => Primary::Live,
        Browse::Social(_) => Primary::Social,
    }
}

pub(super) fn short_label(item: Primary) -> &'static str {
    match item {
        Primary::Home => "首页",
        Primary::Search => "搜索",
        Primary::History => "历史",
        Primary::WatchLater => "稍后再看",
        Primary::Favorites => "收藏",
        Primary::Live => "直播",
        Primary::Anime => "番剧",
        Primary::Film => "影视",
        Primary::Social => "动态",
        Primary::Mine => "我的",
        Primary::Downloads => "离线",
        Primary::Account => "账号",
        Primary::Notifications => "消息",
        Primary::Settings => "设置",
    }
}

pub(super) fn rail_icon(item: Primary) -> (&'static str, &'static str) {
    match item {
        Primary::Home => (HOME, "rail-home"),
        Primary::Search => (SEARCH, "rail-search"),
        Primary::History => (HISTORY, "rail-history"),
        Primary::WatchLater => (WATCH_LATER, "rail-watch-later"),
        Primary::Favorites => (STAR, "rail-favorites"),
        Primary::Live => (BROADCAST, "rail-live"),
        Primary::Anime => (ANIME, "rail-anime"),
        Primary::Film => (FILM, "rail-film"),
        Primary::Social => (ACTIVITY, "rail-social"),
        Primary::Mine => (PROFILE, "nav-mine"),
        Primary::Downloads => (DOWNLOAD, "rail-downloads"),
        Primary::Account => (PROFILE, "rail-account"),
        Primary::Notifications => (BELL, "rail-notifications"),
        Primary::Settings => (SETTINGS, "rail-settings"),
    }
}

fn double_tap<T: Copy + Eq + 'static>() -> impl Fn(T) -> bool + Copy {
    use nsh_core::time::{Instant, now};
    use std::time::Duration;
    let last = stored(None::<(T, Instant)>);
    move |item| {
        let now = now();
        if last.get().is_some_and(|(previous, at)| {
            previous == item && now.duration_since(at) <= Duration::from_millis(350)
        }) {
            last.replace(None);
            true
        } else {
            last.replace(Some((item, now)));
            false
        }
    }
}

impl Browser {
    pub(super) fn step_focus(self, current: Focus, next: Focus) {
        if matches!(next, Focus::Rail(_)) && !matches!(current, Focus::Rail(_)) {
            self.rail_origin.replace(current);
        }
        self.focus.set(next);
    }

    pub(super) fn dismiss_tv_rail(self) -> bool {
        if !self.shell.tv || !matches!(self.focus.get_untracked(), Focus::Rail(_)) {
            return false;
        }
        let target = match self.rail_origin.get() {
            Focus::Card(i) => Focus::Card(i.min(self.count.get_untracked().saturating_sub(1))),
            Focus::Continue(i) => self
                .continue_watching
                .resolve_focus(i)
                .unwrap_or_else(|| self.top_focus()),
            other => other,
        };
        self.focus.set(target);
        true
    }

    pub(super) fn grid_top(self) {
        if self.away.get_untracked() || self.shell.tv {
            self.focus.set(self.top_focus());
            self.anchor.replace(0);
            self.list.scroll_to_offset(px(0.), !reduce_motion());
        }
    }

    pub(super) fn grid_tab_press(
        self,
        selected: impl Fn() -> usize + Copy + 'static,
        activate: impl Fn(usize) + Copy + 'static,
    ) -> impl Fn(usize) + Copy {
        let double = double_tap();
        move |index| {
            self.shell.note_touch_input();
            if self.shell.policy_untracked().is_tablet() && selected() == index {
                if double(index) {
                    self.grid_top();
                }
            } else {
                activate(index);
            }
        }
    }

    fn rail_action(self, item: Primary) -> Reselect {
        let current = self.route.with(|route| {
            destination(route, self.shell.family) == item
                && (matches!(route, Browse::Mine)
                    || matches!(
                        route,
                        Browse::Home(_) | Browse::Channel(_) | Browse::Live(..)
                    )
                    || social::timeline(route))
        });
        if !current {
            Reselect::Open
        } else if self.away.get() {
            Reselect::Top
        } else if self.load.with(FeedLoad::is_loading) {
            Reselect::Loading
        } else {
            Reselect::Refresh
        }
    }

    pub(super) fn phone_library_root(self) -> bool {
        if self.shell.family != UiFamily::Phone || self.entered_from_mine.get() {
            return false;
        }
        let dest = self.route.with(|r| destination(r, UiFamily::Phone));
        matches!(
            dest,
            Primary::WatchLater | Primary::Favorites | Primary::History
        ) && self.chrome.with(|nav| nav.primary.contains(&dest))
    }

    pub(super) fn phone_library_root_untracked(self) -> bool {
        if self.shell.family != UiFamily::Phone || self.entered_from_mine.get_untracked() {
            return false;
        }
        let dest = self
            .route
            .with_untracked(|r| destination(r, UiFamily::Phone));
        matches!(
            dest,
            Primary::WatchLater | Primary::Favorites | Primary::History
        ) && self
            .chrome
            .with_untracked(|nav| nav.primary.contains(&dest))
    }

    pub(super) fn reconcile_navigation(self, nav: &Chrome) {
        if self.shell.family == UiFamily::Phone {
            if self.phone_downloads.get_untracked() && !nav.primary.contains(&Primary::Downloads) {
                self.phone_downloads.set(false);
            }
            let current = self
                .route
                .with_untracked(|r| destination(r, UiFamily::Phone));
            if matches!(
                current,
                Primary::WatchLater | Primary::Favorites | Primary::History
            ) && !self.entered_from_mine.get_untracked()
                && !nav.primary.contains(&current)
            {
                self.entered_from_mine.set(true);
            }
        }
        if !self.route.with_untracked(|r| nav.visible(r)) {
            self.home(Tab::Feed(nav.home));
        }
        self.tabs.with(|tabs| {
            tabs.retain(|r| nav.visible(r));
            if !nav
                .tabs
                .contains(&nav.primary_tab(Tab::Feed(tabs.last_feed)))
            {
                tabs.last_feed = nav.home;
            }
            if !nav.tabs.contains(&nav.primary_tab(tabs.active)) {
                tabs.active = Tab::Feed(nav.home);
            }
        });
        for pages in [self.previous, self.forward] {
            pages.with(|stack| stack.retain(|origin| nav.visible(&origin.grid.route)));
        }
        match self.focus.get_untracked() {
            Focus::Rail(item) if !nav.primary.contains(&item) => {
                self.focus.set(Focus::Rail(Primary::Home))
            }
            Focus::Tool(id) if id < SEARCH_TOOL && !nav.tabs.iter().any(|&t| tool(t) == id) => {
                let tab = self
                    .route
                    .with_untracked(Tab::of)
                    .unwrap_or(Tab::Feed(nav.home));
                self.focus.set(Focus::Tool(tool(tab)));
            }
            _ => {}
        }
    }

    pub(super) fn select_rail(self, item: Primary) {
        if self.shell.tv {
            if item == Primary::Mine && self.route.get_untracked() == Browse::Mine {
                return self.select_mine_section(0);
            }
            if self.rail_action(item) != Reselect::Open {
                return self.grid_top();
            }
        }
        if self.shell.family == UiFamily::Phone {
            self.entered_from_mine.set(false);
            if item != Primary::Downloads {
                self.phone_downloads.set(false);
            }
        }
        match item {
            Primary::Mine if self.shell.policy_untracked().is_tablet() => self.enter_mine(),
            Primary::Mine => self.go(Browse::Mine),
            Primary::Home if self.shell.family == UiFamily::Phone => {
                self.home(self.tabs.with(|tabs| tabs.active))
            }
            Primary::Home | Primary::Anime | Primary::Film => {
                let current = self.route.get_untracked();
                let route = if destination(&current, self.shell.family) == item {
                    current
                } else {
                    let home = self.chrome.with_untracked(|c| c.home);
                    let fixed = if self.shell.policy_untracked().is_tablet() {
                        item.section().and_then(|tab| {
                            self.shell
                                .preferences
                                .with_untracked(|p| channels::start(tab, &p.navigation))
                        })
                    } else {
                        None
                    };
                    fixed.unwrap_or_else(|| self.tabs.with(|tabs| tabs.restore_section(item, home)))
                };
                self.go(route)
            }
            Primary::Search if self.shell.family == UiFamily::Phone => {
                if self.search.get_untracked() {
                    self.search_focus.update(|n| *n = n.wrapping_add(1));
                } else if self
                    .route
                    .with_untracked(|r| matches!(r, Browse::Search(_)))
                {
                    self.search.set(true);
                } else if let Some(saved) = self.tabs.with(|tabs| tabs.last_search.clone()) {
                    self.go(saved);
                } else {
                    self.search.set(true);
                }
            }
            Primary::Search => self.search.set(true),
            Primary::WatchLater => {
                let route = self
                    .tabs
                    .with(|tabs| tabs.last_watch_later.clone())
                    .unwrap_or_else(|| library::section(1));
                self.go(route);
            }
            Primary::Favorites => {
                let route = self
                    .tabs
                    .with(|tabs| tabs.last_favorites.clone())
                    .unwrap_or_else(|| library::section(2));
                self.go(route);
            }
            Primary::History if self.shell.family == UiFamily::Phone => {
                let route = self
                    .tabs
                    .with(|tabs| tabs.last_history.clone())
                    .unwrap_or_else(|| Self::initial_history(self.shell));
                self.go(route);
            }
            Primary::History => self.history_page(),
            Primary::Live if self.shell.family == UiFamily::LargeScreen => {
                if !matches!(self.route.get_untracked(), Browse::Live(..)) {
                    let tablet = self.shell.policy_untracked().is_tablet();
                    let tab = tablet
                        .then(|| {
                            self.shell
                                .preferences
                                .with_untracked(|p| p.navigation.live_start)
                        })
                        .flatten()
                        .or_else(|| {
                            self.previous.with(|stack| {
                                stack.iter().find_map(|page| match page.grid.route {
                                    Browse::Live(section, _) => Some(section.tab()),
                                    _ => None,
                                })
                            })
                        })
                        .unwrap_or(if tablet {
                            ui_model::navigation::LiveTab::default()
                        } else {
                            ui_model::navigation::LiveTab::Hot
                        });
                    self.go(channels::live_route(self, tab));
                }
            }
            Primary::Live => self.go(Browse::Live(nsh_client::live::Browse::Hot, "热门".into())),
            Primary::Social => self.social_page(),
            Primary::Downloads
                if self.shell.caps.offline && self.shell.family == UiFamily::Phone =>
            {
                self.search.set(false);
                dismiss_keyboard();
                self.phone_downloads.set(true);
            }
            Primary::Downloads if self.shell.caps.offline => self.sheet.set(Some(Sheet::Downloads)),
            Primary::Downloads => {}
            Primary::Account => self.sheet.set(Some(Sheet::Account)),
            Primary::Notifications if !self.shell.tv => self.sheet.set(Some(Sheet::Notifications)),
            Primary::Notifications => {}
            Primary::Settings => self.sheet.set(Some(Sheet::Settings)),
        }
    }

    pub(super) fn browse_rail(self) -> impl IntoElement {
        self.workspace_rail(RailOwner::Browse, move || {
            (self.shell.tv && self.search.get()) || self.page_open() || self.detail.is_open()
        })
    }

    fn workspace_rail(
        self,
        owner: RailOwner,
        covered: impl Fn() -> bool + Copy + 'static,
    ) -> impl IntoElement {
        when(
            move || !covered(),
            move || dynamic(move || self.destination_rail(false, owner, None)),
        )
        .otherwise(move || {
            view().w(move || {
                let p = self.shell.ui_ctx.get();
                px(p.rail_width() + p.overscan_padding().left)
            })
        })
    }

    pub(super) fn rail(self, horizontal: bool, search_open_id: Memo<bool>) -> View {
        self.destination_rail(horizontal, RailOwner::Browse, Some(search_open_id))
    }

    pub(in crate::features) fn detail_rail(self) -> View {
        self.destination_rail(false, RailOwner::Detail, None)
    }

    pub(in crate::features) fn detail_search(self) {
        self.departed.replace(self.detail.depart());
        self.search.set(true);
    }

    pub(in crate::features) fn detail_can_forward(self) -> bool {
        self.can_travel(true)
    }

    pub(in crate::features) fn detail_forward(self) -> bool {
        self.travel(true)
    }

    pub(in crate::features) fn detail_nav_key(self, key: &str) -> bool {
        self.rail_key(key, self.detail_focus, self.current_destination(), |item| {
            self.leave_for(item)
        })
    }

    fn current_destination(self) -> Primary {
        self.route.with_untracked(|r| {
            primary(
                self.shell.policy_untracked(),
                destination(r, self.shell.family),
            )
        })
    }

    fn rail_key(
        self,
        key: &str,
        focus: Signal<Option<Primary>>,
        active: Primary,
        activate: impl Fn(Primary),
    ) -> bool {
        if key == "rail" {
            let nav = self.chrome.get_untracked();
            focus.set(
                nav.primary
                    .iter()
                    .copied()
                    .find(|item| *item == active)
                    .or_else(|| nav.primary.first().copied()),
            );
            return true;
        }
        let Some(current) = focus.get_untracked() else {
            return false;
        };
        match key {
            "back" | "right" => focus.set(None),
            "up" | "down" | "tab" | "shiftTab" => {
                if let Focus::Rail(next) = self
                    .chrome
                    .get_untracked()
                    .adjacent(Focus::Rail(current), matches!(key, "down" | "tab"))
                {
                    focus.set(Some(next));
                }
            }
            "ok" => activate(current),
            _ => {}
        }
        true
    }

    fn leave_for(self, item: Primary) {
        let place = self.current_destination();
        if place == item && self.shell.policy_untracked().is_tablet() {
            self.detail.return_to_grid();
            return;
        }
        let path = self.detail.depart();
        if place != item {
            self.departed.replace(path);
            self.select_rail(item);
        }
    }

    fn destination_rail(
        self,
        horizontal: bool,
        owner: RailOwner,
        search_open_id: Option<Memo<bool>>,
    ) -> View {
        let nav = self.chrome.get();
        let placement = if horizontal {
            RailPlacement::Bottom
        } else {
            RailPlacement::Sidebar {
                main: nav.side_rail_groups().0.len(),
            }
        };
        let reselect =
            matches!(owner, RailOwner::Browse) && self.shell.policy_untracked().is_tablet();
        let double = double_tap();
        let search_open = search_open_id.is_some_and(|flag| flag.get());
        let items = nav
            .primary
            .iter()
            .copied()
            .map(|value| {
                let (glyph, id) = if value == Primary::Search
                    && self.shell.family == UiFamily::Phone
                    && search_open
                {
                    (SEARCH, "search-open")
                } else if value == Primary::Mine && self.shell.family == UiFamily::LargeScreen {
                    (PROFILE, "rail-account")
                } else {
                    rail_icon(value)
                };
                let label = if horizontal || self.shell.family == UiFamily::LargeScreen {
                    short_label(value)
                } else {
                    value.label()
                };
                RailItem {
                    value,
                    profile: (value == Primary::Mine).then(|| self.mine_state.rail_profile()),
                    unread: (value == Primary::Notifications).then_some(self.notices.total),
                    reselect: (reselect
                        && matches!(
                            value,
                            Primary::Home
                                | Primary::Mine
                                | Primary::Anime
                                | Primary::Film
                                | Primary::Social
                                | Primary::Live
                        ))
                    .then(|| computed(move || self.rail_action(value))),
                    id,
                    glyph,
                    label,
                }
            })
            .collect();
        destinations(
            self.shell,
            placement,
            items,
            move |item| {
                if let RailOwner::Page(page) = owner {
                    return item == page.active;
                }
                if self.shell.family == UiFamily::Phone {
                    if self.phone_downloads.get() {
                        return item == Primary::Downloads;
                    }
                    if self.search.get() {
                        return item == Primary::Search;
                    }
                    let from_mine = self.entered_from_mine.get();
                    return self.route.with(|route| {
                        self.chrome
                            .with(|nav| nav.phone_active(route, from_mine) == Some(item))
                    });
                }
                self.route.with(|route| {
                    !self.search.get()
                        && primary(
                            self.shell.ui_ctx.get(),
                            destination(route, self.shell.family),
                        ) == item
                })
            },
            move |item| match owner {
                RailOwner::Page(page) => self.shell.keys.get() && page.focus.get() == Some(item),
                RailOwner::Detail => self.shell.keys.get() && self.detail_focus.get() == Some(item),
                RailOwner::Browse => self.focused(Focus::Rail(item)),
            },
            move |item| match owner {
                RailOwner::Page(page) => page.select(item),
                RailOwner::Detail => self.leave_for(item),
                RailOwner::Browse => {
                    if self.shell.family == UiFamily::Phone {
                        let leaving_search = self.search.get_untracked() && item != Primary::Search;
                        let leaving_downloads =
                            self.phone_downloads.get_untracked() && item != Primary::Downloads;
                        if leaving_search {
                            self.search.set(false);
                            dismiss_keyboard();
                        }
                        if leaving_downloads {
                            self.phone_downloads.set(false);
                        }
                        if (leaving_search || leaving_downloads)
                            && self.route.with_untracked(|r| {
                                self.chrome.with_untracked(|nav| {
                                    nav.phone_active(r, self.entered_from_mine.get_untracked())
                                        == Some(item)
                                })
                            })
                        {
                            return;
                        }
                    } else if self.search.get_untracked() {
                        self.search.set(false);
                        dismiss_keyboard();
                    }
                    if !reselect || self.rail_action(item) == Reselect::Open {
                        self.select_rail(item);
                    } else if double(item) && !self.load.with_untracked(FeedLoad::is_loading) {
                        self.select_tool(REFRESH_TOOL);
                    } else if item == Primary::Mine {
                        self.mine_top();
                    } else {
                        self.grid_top();
                    }
                }
            },
        )
        .when(
            !horizontal && self.shell.policy_untracked().is_tablet(),
            |rail| rail.child(crate::sidebar::Sidebar::Navigation.divider(self.shell)),
        )
    }

    pub(super) fn tab_strip(self, tabs_ctl: ScrollableTabs) -> View {
        let ctx = self.shell.ui_ctx;
        let items = move || {
            self.chrome.with(|nav| {
                nav.tabs
                    .iter()
                    .copied()
                    .map(|tab| match tab {
                        Tab::Feed(home) => TabItem::new(home.label())
                            .with_test_id(format!("home-tab-{}", tool(tab))),
                        Tab::Live => TabItem::new("直播").with_test_id("home-tab-live"),
                    })
                    .collect()
            })
        };
        let selected = move || {
            let active = self.route.with(Tab::of);
            self.chrome.with(|nav| {
                active
                    .and_then(|tab| nav.tabs.iter().position(|&t| t == tab))
                    .unwrap_or(0)
            })
        };
        let focused = move || match self.focus.get() {
            Focus::Tool(id) if self.shell.keys.get() && id < SEARCH_TOOL => self
                .chrome
                .with(|nav| nav.tabs.iter().position(|&t| tool(t) == id)),
            _ => None,
        };
        let on_select = self.grid_tab_press(selected, move |index: usize| {
            let tab = self
                .chrome
                .with_untracked(|nav| nav.tabs.get(index).copied());
            if let Some(tab) = tab {
                self.select_tool(tool(tab));
            }
        });
        tabs_ctl.view(ctx, items, selected, focused, on_select)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{DeviceKind, Inset, UiContext};

    fn ctx(device: DeviceKind, width: f32, height: f32, sw: Option<f32>) -> UiContext {
        UiContext::from_metrics(
            device,
            device.default_input(),
            Size {
                width: px(width),
                height: px(height),
            },
            Inset::ZERO,
            sw,
        )
    }

    #[test]
    fn traversal_uses_visible_order_and_skips_unsupported_services() {
        for (id, tab) in Home::ALL.into_iter().enumerate() {
            assert_eq!(tool(Tab::Feed(tab)), id);
        }
        let mut prefs = Navigation::default();
        prefs.move_destination(Primary::Social, Primary::Search);
        prefs.toggle_destination(Primary::History);
        prefs.move_home(Home::Film, Home::Recommended);
        prefs.toggle_home(Home::Weekly);
        let chrome = Chrome::new(&prefs, crate::policy::Experience::Tablet, |p| {
            !matches!(p, Primary::Account | Primary::Downloads | Primary::Search)
        });
        assert_eq!(
            chrome.primary,
            [
                Primary::Home,
                Primary::Social,
                Primary::Live,
                Primary::Anime,
                Primary::Film,
                Primary::Notifications,
                Primary::Settings,
                Primary::Mine
            ]
        );
        let tv_chrome = Chrome::new(&prefs, crate::policy::Experience::Tv, |p| {
            !matches!(
                p,
                Primary::Account | Primary::Downloads | Primary::Search | Primary::Notifications
            )
        });
        assert_eq!(
            tv_chrome.primary,
            [
                Primary::Home,
                Primary::Social,
                Primary::Live,
                Primary::Anime,
                Primary::Film,
                Primary::Settings,
                Primary::Mine
            ]
        );
        assert!(tv_chrome.visible(&Browse::Home(Home::Weekly)));
        let tv = ctx(DeviceKind::AndroidTv, 960., 540., Some(540.));
        assert_eq!(
            tv_chrome.adjacent(Focus::Rail(Primary::Home), true),
            Focus::Rail(Primary::Social)
        );
        assert_eq!(
            tv_chrome.adjacent(Focus::Rail(Primary::Live), false),
            Focus::Rail(Primary::Social)
        );
        assert_eq!(
            tv_chrome.focus(tv, Primary::History),
            Focus::Rail(Primary::Mine)
        );
        assert!(!chrome.visible(&Browse::Home(Home::Weekly)));
        assert!(chrome.visible(&Browse::History(String::new())));
    }

    #[test]
    fn tablet_defaults_to_sidebar_and_preserves_every_entry_on_explicit_bottom_bar() {
        let mut prefs: Navigation = serde_json::from_str("{}").expect("legacy settings");
        let full = ctx(DeviceKind::Handheld, 1280., 800., Some(800.));
        let split = ctx(DeviceKind::Handheld, 390., 800., Some(800.));
        let desktop = |prefs: &Navigation| {
            Chrome::new(prefs, crate::policy::Experience::Tablet, |item| {
                item != Primary::Search
            })
        };
        let default = desktop(&prefs);
        assert!(default.uses_rail(full) && default.uses_rail(split));
        prefs.layout = NavigationLayout::Bottom;
        let custom = desktop(&prefs);
        assert!(custom.uses_rail(full) && custom.uses_rail(split));
        assert_eq!(custom.primary, default.primary);
        assert_eq!(
            custom.side_rail_groups().1,
            [Primary::Notifications, Primary::Settings, Primary::Mine]
        );
    }

    #[test]
    fn handheld_navigation_places_mine_last_and_respects_configured_phone_bar() {
        let mut prefs = Navigation {
            home_start: Home::Popular,
            ..Default::default()
        };
        for chart in CHARTS {
            prefs.home_start = chart;
            assert_eq!(
                Chrome::new(&prefs, crate::policy::Experience::Phone, |_| true).start,
                Home::Popular
            );
            assert_eq!(
                Chrome::new(&prefs, crate::policy::Experience::Tablet, |_| true).start,
                chart
            );
            assert_eq!(
                Chrome::new(&prefs, crate::policy::Experience::Tv, |_| true).start,
                chart
            );
        }
        prefs.toggle_destination(Primary::Social);
        prefs.move_home(Home::Film, Home::Recommended);
        prefs.toggle_home(Home::Weekly);
        let nav = Chrome::new(&prefs, crate::policy::Experience::Phone, |_| true);
        assert_eq!(nav.start, Home::Popular);
        assert_eq!(nav.tabs, PHONE_TABS);
        assert!(nav.visible(&Browse::Home(Home::Weekly)));
        assert_eq!(
            nav.primary_tab(Tab::Feed(Home::Ranking)),
            Tab::Feed(Home::Popular)
        );
        assert_eq!(
            nav.primary,
            [
                Primary::Home,
                Primary::Social,
                Primary::Search,
                Primary::Mine
            ]
        );
        assert_eq!(
            nav.phone_active(&Browse::History(String::new()), false),
            Some(Primary::Mine)
        );
        for policy in [
            ctx(DeviceKind::Handheld, 412., 915., Some(412.)),
            ctx(DeviceKind::Handheld, 915., 412., Some(412.)),
            ctx(DeviceKind::Handheld, 640., 800., Some(412.)),
        ] {
            assert_eq!(
                nav.focus(policy, Primary::History),
                Focus::Rail(Primary::Mine)
            );
            assert_eq!(nav.focus(policy, Primary::Live), Focus::Rail(Primary::Home));
            assert_eq!(
                nav.focus(policy, Primary::Search),
                Focus::Rail(Primary::Search)
            );
            assert_eq!(
                nav.adjacent(Focus::Rail(Primary::Social), true),
                Focus::Rail(Primary::Search)
            );
            assert_eq!(
                nav.adjacent(Focus::Rail(Primary::Search), true),
                Focus::Rail(Primary::Mine)
            );
        }

        assert!(prefs.toggle_phone_destination(Primary::WatchLater, |_| true));
        assert!(prefs.toggle_phone_destination(Primary::Social, |_| true));
        assert!(prefs.toggle_phone_destination(Primary::History, |_| true));
        let custom = Chrome::new(&prefs, crate::policy::Experience::Phone, |_| true);
        assert_eq!(
            custom.primary,
            [
                Primary::Home,
                Primary::Search,
                Primary::WatchLater,
                Primary::History,
                Primary::Mine
            ]
        );
        assert_eq!(
            custom.phone_active(&Browse::History(String::new()), false),
            Some(Primary::History)
        );
        assert_eq!(
            custom.phone_active(&Browse::History(String::new()), true),
            Some(Primary::Mine)
        );
    }
}
