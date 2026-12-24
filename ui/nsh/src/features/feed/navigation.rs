use super::*;
use crate::{
    kit::{
        focus::{focus_chrome, shows_focus},
        tabs::{ScrollableTabs, TabItem},
    },
    tokens::{self, ControlScale, TypeScale},
};
use mobile_client::preferences::navigation::Navigation;
use ui_model::navigation::NavigationLayout;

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
        family: UiFamily,
        supported: impl Fn(Primary) -> bool,
    ) -> Self {
        let desktop = family == UiFamily::LargeScreen;
        let (tabs, primary) = if desktop {
            (
                prefs.tabs().map(Tab::Feed).collect(),
                prefs
                    .primary()
                    .filter(|&item| item != Primary::Account && supported(item))
                    .chain([Primary::Mine])
                    .collect(),
            )
        } else {
            (
                PHONE_TABS.to_vec(),
                vec![Primary::Home, Primary::Social, Primary::Mine],
            )
        };
        let start = if !desktop && CHARTS.contains(&prefs.home_start) {
            Home::Popular
        } else {
            prefs.home_start
        };
        Self {
            start,
            home: if desktop { prefs.home_tab() } else { start },
            layout: prefs.layout,
            primary,
            tabs,
        }
    }

    pub(super) fn uses_bottom(&self, ctx: crate::policy::UiContext) -> bool {
        ctx.uses_bottom_nav(self.layout, self.primary.len())
    }

    #[cfg(test)]
    pub(super) fn uses_rail(&self, ctx: crate::policy::UiContext) -> bool {
        ctx.uses_side_rail(self.layout, self.primary.len())
    }

    /// Group side-rail destinations into Primary Browse (top) and System Utilities
    /// (bottom), preserving user order within each group.
    pub(super) fn side_rail_groups(&self) -> (Vec<Primary>, Vec<Primary>) {
        let mut split = self.primary.len();
        while split > 0
            && matches!(
                self.primary[split - 1],
                Primary::Downloads | Primary::Settings | Primary::Mine
            )
        {
            split -= 1;
        }
        let (browse, utility) = self.primary.split_at(split);
        (browse.to_vec(), utility.to_vec())
    }

    pub(super) fn focus(&self, ctx: crate::policy::UiContext, item: Primary) -> Focus {
        if item == Primary::Search {
            return Focus::Tool(SEARCH_TOOL);
        }
        let item = primary(ctx, item);
        Focus::Rail(if self.primary.contains(&item) {
            item
        } else {
            Primary::Home
        })
    }

    pub(super) fn adjacent(
        &self,
        _ctx: crate::policy::UiContext,
        current: Focus,
        forward: bool,
    ) -> Focus {
        let (browse, utility) = self.side_rail_groups();
        let slots: Vec<_> = browse.into_iter().chain(utility).map(Focus::Rail).collect();
        let Some(index) = slots.iter().position(|&slot| slot == current) else {
            return slots.first().copied().unwrap_or(Focus::Rail(Primary::Home));
        };
        let next = if forward {
            (index + 1).min(slots.len().saturating_sub(1))
        } else {
            index.saturating_sub(1)
        };
        slots.get(next).copied().unwrap_or(current)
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
        Primary::History if ctx.family() == UiFamily::Phone => Primary::Mine,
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
        Browse::Home(_) | Browse::Channel(_) => Primary::Home,
        Browse::Search(_) | Browse::Creator(_) => Primary::Search,
        Browse::History(_) | Browse::Library(..) | Browse::Saved(_) => Primary::History,
        Browse::Live(..) => Primary::Live,
        Browse::Social(_) => Primary::Social,
    }
}

pub(super) fn short_label(item: Primary) -> &'static str {
    match item {
        Primary::Home => "首页",
        Primary::Search => "搜索",
        Primary::History => "历史",
        Primary::Live => "直播",
        Primary::Anime => "番剧",
        Primary::Film => "影视",
        Primary::Social => "动态",
        Primary::Mine => "我的",
        Primary::Downloads => "离线",
        Primary::Account => "账号",
        Primary::Settings => "设置",
    }
}

pub(super) fn rail_icon(item: Primary) -> (&'static str, &'static str) {
    match item {
        Primary::Home => (HOME, "rail-home"),
        Primary::Search => (SEARCH, "rail-search"),
        Primary::History => (HISTORY, "rail-history"),
        Primary::Live => (BROADCAST, "rail-live"),
        Primary::Anime => (ANIME, "rail-anime"),
        Primary::Film => (FILM, "rail-film"),
        Primary::Social => (SOCIAL, "rail-social"),
        Primary::Mine => (PROFILE, "nav-mine"),
        Primary::Downloads => (DOWNLOAD, "rail-downloads"),
        Primary::Account => (PROFILE, "rail-account"),
        Primary::Settings => (SETTINGS, "rail-settings"),
    }
}

impl Browser {
    pub(super) fn reconcile_navigation(self, nav: &Chrome) {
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
        match item {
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
                    self.tabs.with(|tabs| tabs.restore_section(item, home))
                };
                self.go(route)
            }
            Primary::Search => self.search.set(true),
            Primary::History => self.go(Browse::History(String::new())),
            Primary::Live if matches!(self.route.get_untracked(), Browse::Live(..)) => {
                self.sheet.set(Some(Sheet::Areas))
            }
            Primary::Live => self.go(Browse::Live(
                mobile_client::live::Browse::Hot,
                "热门".into(),
            )),
            Primary::Social => self.social_page(),
            Primary::Downloads => self.sheet.set(Some(Sheet::Downloads)),
            Primary::Account => self.sheet.set(Some(Sheet::Account)),
            Primary::Settings => self.sheet.set(Some(Sheet::Settings)),
        }
    }

    pub(super) fn rail(self, horizontal: bool) -> View {
        let ctx = self.shell.ui_ctx;
        let nav = self.chrome.get();
        if horizontal {
            let direct = nav.primary.clone();
            return view()
                .test_id("bottom-nav")
                .bg(rgb(tokens::CHROME))
                .flex_none()
                .w_full()
                .border_t_1()
                .border_color(tokens::hairline())
                .pb(move || px(ctx.get().overscan_padding().bottom))
                .pl(move || px(ctx.get().overscan_padding().left + tokens::space::XS))
                .pr(move || px(ctx.get().overscan_padding().right + tokens::space::XS))
                .child(
                    view()
                        .flex_row()
                        .w_full()
                        .h(move || px(ctx.get().bottom_nav_height()))
                        .items_center()
                        .justify_center()
                        .gap(px(tokens::space::XS))
                        .children(direct.into_iter().map(move |item| {
                            let (glyph, id) = rail_icon(item);
                            let focused = move || self.focused(Focus::Rail(item));
                            let active = move || {
                                self.route.with(|route| {
                                    primary(ctx.get(), destination(route, self.shell.family))
                                        == item
                                })
                            };
                            let tint = move || {
                                rgb(if active() {
                                    tokens::ACCENT
                                } else {
                                    tokens::MUTED
                                })
                            };
                            let button = view()
                                .test_id(id)
                                .flex_1()
                                .h(move || px(ctx.get().bottom_nav_height() - 4.))
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap(px(2.))
                                .role(AccessibilityRole::Button)
                                .label(short_label(item))
                                .accessibility_state(move || selection(active()))
                                .on_press(move || {
                                    self.shell.note_touch_input();
                                    self.select_rail(item);
                                })
                                .child(icon(glyph, 23., tint))
                                .child(
                                    text(short_label(item))
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(tint)
                                        .number_of_lines(1),
                                );
                            focus_chrome(button, ctx, focused, || false, tokens::radius::MD)
                        })),
                );
        }

        let policy = ctx.get();
        let (browse_items, utility_items) = nav.side_rail_groups();
        let has_groups = !browse_items.is_empty() && !utility_items.is_empty();
        let count = (browse_items.len() + utility_items.len()) as f32;
        let gaps = browse_items.len().saturating_sub(1) + utility_items.len().saturating_sub(1);
        let natural = ui_model::design::RAIL_BUTTON * if policy.is_tv() { 1.2 } else { 1. };
        let button = ((policy.content_height() - policy.top_bar_height() - 39.) / count)
            .clamp(if policy.is_tv() { 40. } else { 36. }, natural);
        let measured = signal(policy.content_height());
        let spacing = computed(move || {
            let room = measured.get() - button * count - 1.;
            let ideal = 32. + 12. * gaps as f32 + if has_groups { 20. } else { 0. };
            (room / ideal).clamp(0.25, button / 40.)
        });
        let render_item = move |item: Primary| {
            let (glyph, id) = if item == Primary::Mine && self.shell.family == UiFamily::LargeScreen
            {
                (PROFILE, "rail-account")
            } else {
                rail_icon(item)
            };
            let focused = move || self.focused(Focus::Rail(item));
            let active = move || {
                self.route
                    .with(|route| primary(ctx.get(), destination(route, self.shell.family)) == item)
            };
            let base = view()
                .test_id(id)
                .element_ref(&crate::kit::focus::reveal_focused(ctx, focused))
                .size(px(button))
                .flex_none()
                .items_center()
                .justify_center()
                .role(AccessibilityRole::Button)
                .label(item.label())
                .accessibility_state(move || {
                    selection(shows_focus(ctx.get(), focused()) || active())
                })
                .on_press(move || {
                    self.shell.note_touch_input();
                    self.select_rail(item);
                })
                .child(icon(glyph, button * 0.5, move || {
                    rgb(if shows_focus(ctx.get(), focused()) || active() {
                        tokens::ACCENT
                    } else {
                        tokens::MUTED
                    })
                }));
            focus_chrome(base, ctx, focused, active, tokens::radius::SM)
        };

        view()
            .test_id("side-rail")
            .bg(rgb(tokens::CHROME))
            .flex_none()
            .flex_col()
            .border_r_1()
            .border_color(tokens::hairline())
            .pl(move || px(ctx.get().overscan_padding().left))
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .child(
                scroll()
                    .flex_1()
                    .w(move || px(ctx.get().rail_width()))
                    .on_layout(move |bounds: &Bounds<Points>| {
                        if bounds.size.height.0 > 0. {
                            measured.set(bounds.size.height.0);
                        }
                    })
                    .child(
                        view()
                            .w_full()
                            .min_h(move || px(measured.get()))
                            .flex_col()
                            .items_center()
                            .py(move || px(16. * spacing.get()))
                            .child(
                                view()
                                    .flex_none()
                                    .flex_col()
                                    .gap(move || px(12. * spacing.get()))
                                    .children(browse_items.into_iter().map(render_item)),
                            )
                            .children(has_groups.then(|| {
                                view()
                                    .flex_grow(1.)
                                    .justify_end()
                                    .py(move || px(10. * spacing.get()))
                                    .child(view().w(px(button)).h(px(1.)).bg(tokens::hairline()))
                            }))
                            .child(
                                view()
                                    .flex_none()
                                    .flex_col()
                                    .gap(move || px(12. * spacing.get()))
                                    .children(utility_items.into_iter().map(render_item)),
                            ),
                    ),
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
        let on_select = move |index: usize| {
            self.shell.note_touch_input();
            let tab = self
                .chrome
                .with_untracked(|nav| nav.tabs.get(index).copied());
            if let Some(tab) = tab {
                self.select_tool(tool(tab));
            }
        };
        tabs_ctl.view(ctx, items, selected, focused, on_select)
    }

    pub(super) fn toolbar_button(
        self,
        glyph: &'static str,
        name: &'static str,
        focused: impl Fn() -> bool + Copy + 'static,
        active: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let base = view()
            .size(move || {
                let c = ControlScale::for_distance(ctx.get().distance);
                px(c.button.min(ctx.get().top_bar_height() - 6.))
            })
            .flex_none()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(2.))
            .label(name)
            .role(AccessibilityRole::Button)
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
            .on_press(press)
            .child(dynamic(move || {
                let size = ControlScale::for_distance(ctx.get().distance).icon;
                icon(glyph, size, move || {
                    let is_focused = shows_focus(ctx.get(), focused());
                    rgb(if is_focused || active() {
                        tokens::ACCENT
                    } else {
                        tokens::INK
                    })
                })
            }));
        focus_chrome(base, ctx, focused, active, tokens::radius::MD)
    }

    pub(super) fn toolbar_pill(
        self,
        glyph: Option<&'static str>,
        caption: impl IntoReactive<SharedString>,
        focused: impl Fn() -> bool + Copy + 'static,
        active: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let caption = caption.into_reactive();
        let a11y_label = caption.clone();
        let base = view()
            .h(move || {
                px(ControlScale::for_distance(ctx.get().distance)
                    .pill_height
                    .min(ctx.get().top_bar_height() - 8.))
            })
            .px(move || {
                px(if ctx.get().is_tv() {
                    tokens::space::MD
                } else {
                    tokens::space::SM
                })
            })
            .flex_none()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(tokens::space::XS))
            .role(AccessibilityRole::Button)
            .label(move || a11y_label.get())
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused()) || active()))
            .on_press(press)
            .children(glyph.map(|source| {
                dynamic(move || {
                    let size = ControlScale::for_distance(ctx.get().distance).icon * 0.85;
                    icon(source, size, move || {
                        let is_focused = shows_focus(ctx.get(), focused());
                        rgb(if is_focused || active() {
                            tokens::ACCENT
                        } else {
                            tokens::INK
                        })
                    })
                })
            }))
            .child(
                text(caption)
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                    .text_color(move || {
                        let is_focused = shows_focus(ctx.get(), focused());
                        rgb(if is_focused || active() {
                            tokens::ACCENT
                        } else {
                            tokens::INK
                        })
                    })
                    .font_weight(FontWeight::MEDIUM)
                    .number_of_lines(1),
            );
        focus_chrome(base, ctx, focused, active, tokens::radius::MD)
    }

    pub(super) fn search_pill(
        self,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let full_pill = move || {
            let w = ctx.get().content_width();
            self.route.with(|r| match r {
                Browse::Search(_) => w >= 480.,
                Browse::Home(_) | Browse::Channel(_) => w >= 840.,
                _ => false,
            })
        };
        view()
            .test_id("search-open")
            .h(move || {
                px(if full_pill() {
                    36.
                } else {
                    ControlScale::for_distance(ctx.get().distance).button
                })
            })
            .flex_none()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(tokens::space::XS + 2.))
            .w(move || {
                let p = ctx.get();
                px(if full_pill() {
                    (p.content_width() * 0.20).clamp(112., 236.)
                } else {
                    ControlScale::for_distance(p.distance).button
                })
            })
            .px(move || {
                px(if full_pill() {
                    tokens::space::MD
                } else {
                    tokens::space::SM + 2.
                })
            })
            .rounded(px(tokens::radius::SM))
            .border(move || {
                px(if shows_focus(ctx.get(), focused()) {
                    crate::kit::focus::focus_border_width(ctx.get())
                } else {
                    1.
                })
            })
            .border_color(move || {
                if shows_focus(ctx.get(), focused()) {
                    rgb(tokens::FOCUS_RING)
                } else if full_pill() {
                    rgb(tokens::INPUT).opacity(0.55)
                } else {
                    tokens::transparent()
                }
            })
            .bg(move || {
                if shows_focus(ctx.get(), focused()) {
                    rgb(tokens::FOCUS_SURFACE)
                } else if full_pill() {
                    rgb(tokens::SURFACE)
                } else {
                    tokens::transparent()
                }
            })
            .hover(|s| s.bg(rgb(tokens::RAISED)))
            .active(|s| s.opacity(0.76))
            .role(AccessibilityRole::Button)
            .label("搜索")
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
            .on_press(press)
            .child(dynamic(move || {
                let size = if full_pill() {
                    16.
                } else {
                    ControlScale::for_distance(ctx.get().distance).icon
                };
                icon(SEARCH, size, move || {
                    rgb(if shows_focus(ctx.get(), focused()) {
                        tokens::ACCENT
                    } else {
                        tokens::MUTED
                    })
                })
            }))
            .child(when(full_pill, move || {
                text(move || {
                    self.route.with(|r| match r {
                        Browse::Search(q) => q.term.clone(),
                        _ if ctx.get().content_width() < 980. => "搜索".to_owned(),
                        _ => "搜索视频、番剧、UP主".to_owned(),
                    })
                })
                .flex_shrink(1.)
                .min_w_0()
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                .text_color(rgb(tokens::META))
                .number_of_lines(1)
            }))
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
        let chrome = Chrome::new(&prefs, UiFamily::LargeScreen, |p| {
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
                Primary::Settings,
                Primary::Mine
            ]
        );
        let tv = ctx(DeviceKind::AndroidTv, 960., 540., Some(540.));
        assert_eq!(
            chrome.adjacent(tv, Focus::Rail(Primary::Home), true),
            Focus::Rail(Primary::Social)
        );
        assert_eq!(
            chrome.adjacent(tv, Focus::Rail(Primary::Live), false),
            Focus::Rail(Primary::Social)
        );
        assert_eq!(
            chrome.focus(tv, Primary::History),
            Focus::Rail(Primary::Home)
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
            Chrome::new(prefs, UiFamily::LargeScreen, |item| item != Primary::Search)
        };
        let default = desktop(&prefs);
        assert!(default.uses_rail(full) && default.uses_rail(split));
        prefs.layout = NavigationLayout::Bottom;
        let custom = desktop(&prefs);
        assert!(custom.uses_rail(full) && custom.uses_rail(split));
        assert_eq!(custom.primary, default.primary);
        assert_eq!(custom.primary.len(), 9);
    }

    #[test]
    fn handheld_navigation_keeps_three_entries_and_respects_configured_home() {
        let mut prefs = Navigation {
            home_start: Home::Popular,
            ..Default::default()
        };
        for chart in CHARTS {
            prefs.home_start = chart;
            assert_eq!(
                Chrome::new(&prefs, UiFamily::Phone, |_| true).start,
                Home::Popular
            );
            assert_eq!(
                Chrome::new(&prefs, UiFamily::LargeScreen, |_| true).start,
                chart
            );
        }
        prefs.toggle_destination(Primary::Social);
        prefs.move_home(Home::Film, Home::Recommended);
        prefs.toggle_home(Home::Weekly);
        let nav = Chrome::new(&prefs, UiFamily::Phone, |_| true);
        assert_eq!(nav.start, Home::Popular);
        assert_eq!(nav.tabs, PHONE_TABS);
        assert!(nav.visible(&Browse::Home(Home::Weekly)));
        assert_eq!(
            nav.primary_tab(Tab::Feed(Home::Ranking)),
            Tab::Feed(Home::Popular)
        );
        assert_eq!(nav.primary, [Primary::Home, Primary::Social, Primary::Mine]);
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
            assert_eq!(nav.focus(policy, Primary::Search), Focus::Tool(SEARCH_TOOL));
            assert_eq!(
                nav.adjacent(policy, Focus::Rail(Primary::Social), true),
                Focus::Rail(Primary::Mine)
            );
        }
    }
}
