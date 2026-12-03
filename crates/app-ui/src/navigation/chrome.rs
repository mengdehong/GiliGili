use std::ops::{Range, RangeInclusive};

use app_core::{
    RequestError,
    accounts::{Identity, Purpose},
};
use gpui_kit::{
    Anchor, App, BoxShadow, Context, Div, ElementId, Focusable, Stateful, Task, Window,
    WindowButton, WindowButtonLayout,
    assets::IconName,
    base::{LayoutDirection, LogicalStyledExt, Tab, Tabs, spring},
    component::{
        ActiveTheme, Icon, Selectable, Sizable, Size, TITLE_BAR_HEIGHT, TitleBar,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    div, point,
    prelude::*,
    px, relative, rgb,
};

use super::{Destination, HomeTab, Page};
use crate::{
    MainView,
    account_view::AccountChanges,
    application,
    incognito::Incognito,
    messages_view,
    preferences::NavigationLayout,
    ui::{
        self, Palette,
        split::{HandleEdge, horizontal_split_handle},
    },
};

pub(crate) const INSET: f32 = 24.;
pub(crate) const CARD_GAP: f32 = 16.;
pub(crate) const TOP_HEIGHT: f32 = 48.;
const HOME_TOP_HEIGHT: f32 = 52.;
const TOOLBAR_INSET: f32 = 8.;
const TOOLBAR_BUTTON: f32 = 32.;
const TOOLBAR_GAP: f32 = 4.;
const TITLEBAR_START_INSET: f32 = if cfg!(target_os = "macos") { 80. } else { 12. };
const HOME_TAB_GAP: f32 = 20.;
pub(crate) const BOTTOM_HEIGHT: f32 = 56.;
const SIDEBAR: f32 = 144.;
const MIN_SIDEBAR: f32 = 128.;
const RAIL: f32 = 76.;
const MAX_SIDEBAR_SHARE: f32 = 1. / 10.;
const SIDEBAR_ROW: f32 = 45.;
const SIDEBAR_ICON: f32 = 20.;

fn toolbar_height(page: Option<Page>) -> f32 {
    if matches!(page, Some(Page::Home(_))) {
        HOME_TOP_HEIGHT
    } else {
        TOP_HEIGHT
    }
}

fn titlebar_insets(sidebar: f32, window: &Window, cx: &App) -> (f32, f32) {
    if cfg!(target_os = "macos") {
        return (
            if sidebar > 0. {
                sidebar
            } else {
                TITLEBAR_START_INSET
            },
            0.,
        );
    }
    #[cfg(target_os = "linux")]
    let layout = cx
        .button_layout()
        .unwrap_or_else(WindowButtonLayout::linux_default);
    #[cfg(not(target_os = "linux"))]
    let layout = WindowButtonLayout {
        left: [None; gpui_kit::MAX_BUTTONS_PER_SIDE],
        right: [
            Some(WindowButton::Minimize),
            Some(WindowButton::Maximize),
            Some(WindowButton::Close),
        ],
    };
    let controls = window.window_controls();
    let width = |buttons: [Option<WindowButton>; gpui_kit::MAX_BUTTONS_PER_SIDE]| {
        let count = buttons
            .into_iter()
            .flatten()
            .filter(|button| match button {
                WindowButton::Minimize => controls.minimize,
                WindowButton::Maximize => controls.maximize,
                WindowButton::Close => true,
            })
            .count();
        count as f32 * f32::from(TITLE_BAR_HEIGHT)
    };
    let insets = (
        TITLEBAR_START_INSET + width(layout.left),
        width(layout.right),
    );
    if cfg!(target_os = "linux") || !LayoutDirection::global(cx).is_rtl() {
        insets
    } else {
        (insets.1, insets.0)
    }
}

pub(crate) fn content_width(width: f32, scale: f32) -> f32 {
    (width / scale - 2. * INSET).max(1.)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SidebarMode {
    Expanded,
    Rail,
}

struct SidebarLayout {
    mode: SidebarMode,
    width: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Sidebar {
    requested_mode: SidebarMode,
    expanded_width: f32,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self {
            requested_mode: SidebarMode::Rail,
            expanded_width: SIDEBAR,
        }
    }
}

impl Sidebar {
    fn toggle(&mut self) {
        self.requested_mode = match self.requested_mode {
            SidebarMode::Expanded => SidebarMode::Rail,
            SidebarMode::Rail => SidebarMode::Expanded,
        };
    }

    fn control_scale(scale: f32) -> f32 {
        if cfg!(target_os = "macos") {
            scale.max(1.)
        } else {
            scale
        }
    }

    fn expanded_width_range(viewport: f32, scale: f32) -> Option<RangeInclusive<f32>> {
        let minimum = MIN_SIDEBAR * Self::control_scale(scale);
        let maximum = viewport * MAX_SIDEBAR_SHARE;
        (minimum <= maximum).then_some(minimum..=maximum)
    }

    fn layout(&self, viewport: f32, scale: f32) -> SidebarLayout {
        if self.requested_mode == SidebarMode::Expanded
            && let Some(widths) = Self::expanded_width_range(viewport, scale)
        {
            return SidebarLayout {
                mode: SidebarMode::Expanded,
                width: (self.expanded_width * scale).clamp(*widths.start(), *widths.end()),
            };
        }
        SidebarLayout {
            mode: SidebarMode::Rail,
            width: RAIL * Self::control_scale(scale),
        }
    }

    fn resized(self, width: Option<f32>, viewport: f32, scale: f32) -> Self {
        let Some(width) = width else {
            return Self::default();
        };
        let snap_at = (RAIL + MIN_SIDEBAR) * Self::control_scale(scale) / 2.;
        if width < snap_at {
            return Self {
                requested_mode: SidebarMode::Rail,
                ..self
            };
        }
        let Some(widths) = Self::expanded_width_range(viewport, scale) else {
            return self;
        };
        Self {
            requested_mode: SidebarMode::Expanded,
            expanded_width: width.clamp(*widths.start(), *widths.end()) / scale,
        }
    }
}

pub(crate) struct NavigationAccount {
    identity: Identity,
    name: String,
    revision: u64,
    avatar: Option<String>,
    avatar_request: Option<Task<()>>,
}

impl NavigationAccount {
    pub(crate) fn new(cx: &Context<MainView>) -> Self {
        let (identity, name) = Self::read(cx);
        let mut account = Self {
            identity,
            name,
            revision: AccountChanges::revision(cx, Purpose::Main),
            avatar: None,
            avatar_request: None,
        };
        account.load_avatar(cx);
        account
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<MainView>) {
        let previous = self.identity;
        (self.identity, self.name) = Self::read(cx);
        let account_changed = previous != self.identity;
        let revision = AccountChanges::revision(cx, Purpose::Main);
        if account_changed {
            self.avatar = None;
        }
        if account_changed || revision != self.revision {
            self.revision = revision;
            self.load_avatar(cx);
        }
        cx.notify();
    }

    fn load_avatar(&mut self, cx: &Context<MainView>) {
        let Identity::Saved(uid) = self.identity else {
            self.avatar_request = None;
            return;
        };
        let api = application(cx);
        self.avatar_request = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.own_space_client(uid)?.avatar() })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.navigation_account.avatar_request = None;
                match result {
                    Ok(avatar) => {
                        view.navigation_account.avatar = avatar;
                        cx.notify();
                    }
                    Err(error) => {
                        let reason = match error {
                            RequestError::Retryable(_) => "请求失败",
                            RequestError::InvalidResponse(_) => "响应格式错误",
                            RequestError::Unavailable(_) => "资料不可用",
                            RequestError::SignIn(_) => "需要登录",
                        };
                        eprintln!("无法读取主账号头像（UID {uid}）：{reason}");
                    }
                }
            });
        }));
    }

    fn read(cx: &App) -> (Identity, String) {
        let store = application(cx).accounts().ok();
        let identity = store
            .as_ref()
            .and_then(|store| store.selected(Purpose::Main).ok())
            .unwrap_or_default();
        let name = match identity {
            Identity::Guest => "游客".to_owned(),
            Identity::Saved(uid) => store
                .and_then(|store| store.accounts().ok())
                .and_then(|accounts| accounts.into_iter().find(|account| account.mid == uid))
                .map_or_else(|| format!("UID {uid}"), |account| account.name),
        };
        (identity, name)
    }
}

impl MainView {
    pub(crate) fn sidebar_width(&self, viewport: f32) -> Option<f32> {
        (self.settings.navigation.layout == NavigationLayout::Sidebar)
            .then(|| self.sidebar.layout(viewport, self.settings.scale()).width)
    }

    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        if self.settings.navigation.layout == NavigationLayout::Sidebar {
            self.sidebar.toggle();
            cx.notify();
        }
    }

    pub(crate) fn sidebar_bar(
        &self,
        active: Option<Destination>,
        width: f32,
        titlebar: bool,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let scale = self.settings.scale();
        let mode = self
            .sidebar
            .layout(f32::from(window.viewport_size().width), scale)
            .mode;
        let destinations = self
            .launch_navigation
            .destinations
            .iter()
            .filter(|entry| entry.visible)
            .map(|entry| entry.item);
        let main = destinations.clone().filter(|destination| {
            matches!(
                destination,
                Destination::Home | Destination::Dynamics | Destination::Live | Destination::Anime
            )
        });
        let tools = destinations
            .clone()
            .filter(|destination| {
                matches!(destination, Destination::Messages | Destination::Settings)
            })
            .chain(destinations.filter(|&destination| destination == Destination::Me));
        div()
            .flex()
            .flex_none()
            .flex_col()
            .min_h_0()
            .w(px(width))
            .relative()
            .bg(rgb(palette.chrome))
            .when(titlebar, |bar| {
                bar.child(
                    div().id("sidebar-titlebar").child(
                        TitleBar::new()
                            .pl_0()
                            .bg(rgb(palette.chrome))
                            .border_b_0()
                            .rounded_none(),
                    ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .p(px(12. * scale))
                    .child(
                        div()
                            .id("sidebar-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(div().flex().flex_col().gap(px(15. * scale)).children(
                                main.map(|destination| {
                                    self.navigation_item(
                                        destination,
                                        active,
                                        Some(mode),
                                        palette,
                                        cx,
                                    )
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .flex_col()
                            .mt(px(10. * scale))
                            .pt(px(10. * scale))
                            .gap(px(10. * scale))
                            .border_t_1()
                            .border_color(rgb(palette.border))
                            .children(tools.map(|destination| {
                                self.navigation_item(destination, active, Some(mode), palette, cx)
                            })),
                    ),
            )
            .child(horizontal_split_handle(
                "sidebar-divider",
                px(width),
                HandleEdge::Trailing,
                window,
                cx,
                |view, width, window, cx| {
                    let sidebar = view.sidebar.resized(
                        width.map(f32::from),
                        f32::from(window.viewport_size().width),
                        view.settings.scale(),
                    );
                    if view.sidebar != sidebar {
                        view.sidebar = sidebar;
                        cx.notify();
                    }
                },
            ))
    }

    pub(crate) fn bottom_navigation_bar(
        &self,
        active: Option<Destination>,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let scale = self.settings.scale();
        let mut destinations: Vec<_> = self
            .launch_navigation
            .destinations
            .iter()
            .filter(|entry| entry.visible)
            .map(|entry| entry.item)
            .collect();
        let overflow = if destinations.len() > 5 {
            destinations.split_off(4)
        } else {
            Vec::new()
        };
        let overflow_selected = active.is_some_and(|active| overflow.contains(&active));
        let weak = cx.weak_entity();
        div()
            .flex()
            .flex_none()
            .bg(rgb(palette.chrome))
            .border_color(rgb(palette.border))
            .w_full()
            .h(px(BOTTOM_HEIGHT * scale))
            .border_t_1()
            .track_focus(&self.bottom_navigation_focus)
            .children(
                destinations.into_iter().map(|destination| {
                    self.navigation_item(destination, active, None, palette, cx)
                }),
            )
            .when(!overflow.is_empty(), |bar| {
                bar.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .relative()
                        .child(
                            nav_button(
                                "navigation-more",
                                Icon::new(IconName::Ellipsis).size(px(16. * scale)),
                                "更多",
                                overflow_selected,
                                None,
                                scale,
                                palette,
                            )
                            .dropdown_menu_with_anchor(
                                Anchor::BottomRight,
                                move |mut menu, _, _| {
                                    for &destination in &overflow {
                                        let weak = weak.clone();
                                        menu = menu.item(
                                            PopupMenuItem::new(destination.label())
                                                .icon(destination.icon())
                                                .on_click(move |_, window, cx| {
                                                    let _ = weak.update(cx, |view, cx| {
                                                        view.navigate(destination, window, cx)
                                                    });
                                                }),
                                        );
                                    }
                                    menu
                                },
                            ),
                        )
                        .children(overflow_selected.then(|| bottom_marker(scale, palette))),
                )
            })
    }

    fn navigation_item(
        &self,
        destination: Destination,
        active: Option<Destination>,
        sidebar: Option<SidebarMode>,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let scale = self.settings.scale();
        let selected = active == Some(destination);
        let bottom = sidebar.is_none();
        let compact_badge = sidebar == Some(SidebarMode::Rail);
        let unread = if destination == Destination::Messages {
            self.messages.read(cx).badge(self.settings.messages)
        } else {
            0
        };
        let me = destination == Destination::Me;
        let icon_size = px(if bottom { 16. } else { SIDEBAR_ICON } * scale);
        let icon = match self.navigation_account.avatar.as_ref().filter(|_| me) {
            Some(url) => ui::avatar(Some(url))
                .size(icon_size)
                .flex_none()
                .rounded_full()
                .into_any_element(),
            None => {
                let icon = if bottom {
                    Icon::new(destination.icon())
                } else {
                    ui::icons::sidebar_icon(destination.icon())
                };
                icon.size(icon_size).into_any_element()
            }
        };
        let label = if me {
            format!("{} · {}", destination.label(), self.navigation_account.name)
        } else {
            messages_view::count_label(destination.label(), unread)
        };
        div()
            .relative()
            .when(bottom, |item| item.flex_1().min_w_0().h_full())
            .when(!bottom, |item| item.w_full().flex_none())
            .child(
                nav_button(
                    ("navigate", destination as usize),
                    icon,
                    destination.label(),
                    selected,
                    sidebar,
                    scale,
                    palette,
                )
                .when(me, |button| button.tooltip(label.clone()))
                .accessibility_label(label)
                .on_click(
                    cx.listener(move |view, _, window, cx| view.navigate(destination, window, cx)),
                ),
            )
            .children((selected && bottom).then(|| bottom_marker(scale, palette)))
            .children((unread > 0).then(|| {
                Self::message_badge(unread, compact_badge, if bottom { 1. } else { scale })
            }))
    }

    pub(crate) fn style_toolbar_titlebar(
        &self,
        titlebar: TitleBar,
        page: Option<Page>,
        beside_sidebar: bool,
        palette: Palette,
        cx: &App,
    ) -> TitleBar {
        let inset = px(if beside_sidebar {
            0.
        } else {
            TITLEBAR_START_INSET
        });
        let titlebar = titlebar
            .h(px(toolbar_height(page) * self.settings.scale()))
            .bg(rgb(palette.chrome))
            .border_b_1()
            .border_color(rgb(palette.border));
        if cfg!(any(target_os = "linux", target_os = "macos")) {
            titlebar.pl(inset)
        } else {
            titlebar.ps(inset, cx)
        }
    }

    pub(crate) fn toolbar(
        &self,
        page: Option<Page>,
        sidebar: Option<f32>,
        fused: bool,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let scale = self.settings.scale();
        let inset = TOOLBAR_INSET * scale;
        let viewport = f32::from(window.viewport_size().width);
        let sidebar = sidebar.unwrap_or_default();
        let row = div()
            .id("page-toolbar")
            .w_full()
            .h(px(toolbar_height(page) * scale))
            .flex_none()
            .flex()
            .items_center()
            .when(!fused, |row| {
                row.bg(rgb(palette.chrome))
                    .border_b_1()
                    .border_color(rgb(palette.border))
            });
        let (start, end) = if fused {
            titlebar_insets(sidebar, window, cx)
        } else {
            (sidebar, 0.)
        };
        if let Some(Page::Home(tab)) = page {
            return row.children(self.home_toolbar(
                tab,
                start..(viewport - end),
                sidebar..viewport,
                palette,
                window,
                cx,
            ));
        }

        let width = viewport - start - end;
        let search_width = (width >= 760. * scale
            && page != Some(Page::Section(Destination::Search)))
        .then_some((width * 0.34).min(360. * scale));
        row.px(px(inset))
            .gap(px(inset))
            .child(self.toolbar_search(search_width, palette))
            .child(div().flex_1().min_w_0())
            .when(
                cx.global::<Incognito>().is_enabled()
                    || page == Some(Page::Section(Destination::Me)),
                |row| row.child(self.incognito_button(width, cx)),
            )
    }

    fn toolbar_search(&self, width: Option<f32>, palette: Palette) -> gpui_kit::AnyElement {
        let scale = self.settings.scale();
        match width {
            Some(width) => div()
                .w(px(width))
                .flex_none()
                .child(
                    ui::input(&self.toolbar_search, palette)
                        .prefix(Icon::new(IconName::Search).size(px(16. * scale)))
                        .h(px(TOOLBAR_BUTTON * scale))
                        .accessibility_id("global-search"),
                )
                .into_any_element(),
            None => Self::icon_button(
                "global-search",
                IconName::Search,
                "搜索",
                TOOLBAR_BUTTON * scale,
            )
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::Search), cx))
            .into_any_element(),
        }
    }

    fn home_toolbar(
        &self,
        tab: HomeTab,
        span: Range<f32>,
        content: Range<f32>,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Div; 3] {
        let items: Vec<_> = self
            .launch_navigation
            .home_tabs
            .iter()
            .filter(|entry| entry.visible)
            .map(|entry| entry.item)
            .collect();
        let selected = items
            .iter()
            .position(|item| *item == tab)
            .unwrap_or_default();
        let scale = self.settings.scale();
        let inset = TOOLBAR_INSET * scale;
        let button = TOOLBAR_BUTTON * scale;
        let gap = TOOLBAR_GAP * scale;
        let actions_width = 3. * button + 2. * gap;
        let row_left = span.start + inset;
        let tabs_left = row_left + button + gap;
        let tabs_right = span.end - actions_width - inset - gap;
        let content_center = (content.start + content.end) / 2.;
        let tab_gaps = items.len().saturating_sub(1) as f32 * HOME_TAB_GAP;
        let preferred_tab_width = 44. * scale;
        let minimum_tab_width = 2. * f32::from(window.rem_size()) + 2. * scale;
        let all_tabs = items.len() as f32;
        let minimum = all_tabs * minimum_tab_width + tab_gaps;
        let preferred = all_tabs * preferred_tab_width + tab_gaps;
        let centered_width = 2. * (content_center - tabs_left).min(tabs_right - content_center);
        let tabs_width = centered_width
            .clamp(minimum, preferred)
            .min((tabs_right - tabs_left).max(0.));
        let half = tabs_width / 2.;
        let center =
            content_center.clamp(tabs_left + half, (tabs_right - half).max(tabs_left + half));
        let search_end = center - half - gap;
        let search_start = row_left.max(content.start + inset).min(search_end - button);
        let search_width = (search_end - search_start).min(240. * scale);

        let tab_height = px(44. * scale);
        let tabs = if tabs_width < minimum {
            let view = cx.weak_entity();
            Button::new("home-tabs-menu")
                .ghost()
                .label(tab.label())
                .dropdown_caret(true)
                .accessibility_label(format!("切换首页页签，当前{}", tab.label()))
                .h(tab_height)
                .dropdown_menu(move |mut menu, _, _| {
                    for &item in &items {
                        let view = view.clone();
                        menu = menu.item(
                            PopupMenuItem::new(item.label())
                                .checked(item == tab)
                                .on_click(move |_, window, cx| {
                                    let _ = view.update(cx, |view, cx| {
                                        view.open_page(Page::Home(item), window, cx);
                                    });
                                }),
                        );
                    }
                    menu
                })
                .into_any_element()
        } else {
            let item_width = px(((tabs_width - tab_gaps) / all_tabs.max(1.))
                .clamp(minimum_tab_width, preferred_tab_width));
            let tab_gap = px(HOME_TAB_GAP);
            let motion = cx.theme().motion_tokens().spring_move;
            let indicator_start = spring(
                ("home-tab-indicator", "start"),
                (item_width + tab_gap) * selected as f32,
                motion,
                window,
                cx,
            );
            let indicator_width = spring(
                ("home-tab-indicator", "width"),
                item_width,
                motion,
                window,
                cx,
            );
            let theme = cx.theme();
            let ring = theme.ring;
            let active = theme.tab_active_foreground;
            Tabs::new("home-tabs")
                .relative()
                .flex_row_dir(cx)
                .w_full()
                .h(tab_height)
                .gap(tab_gap)
                .text_base()
                .text_color(theme.tab_foreground)
                .children((!items.is_empty()).then(|| {
                    div()
                        .absolute()
                        .bottom_0()
                        .inset_s(indicator_start, cx)
                        .w(indicator_width)
                        .h(px(2.))
                        .bg(theme.tokens.primary)
                }))
                .children(items.into_iter().enumerate().map(|(index, item)| {
                    Tab::new(("home-tab", item as usize))
                        .accessibility_label(item.label())
                        .selected(index == selected)
                        .w(item_width)
                        .h_full()
                        .flex_shrink_0()
                        .pb(px(3.))
                        .line_height(relative(1.25))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .styles(|styles| styles.selected(|style| style.text_color(active)))
                        .hover(move |style| style.text_color(active))
                        .focus_visible(move |style| {
                            style.shadow(vec![BoxShadow {
                                color: ring,
                                offset: point(px(0.), px(0.)),
                                blur_radius: px(0.),
                                spread_radius: px(2.),
                                inset: true,
                            }])
                        })
                        .child(item.label())
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.open_page(Page::Home(item), window, cx);
                        }))
                }))
                .into_any_element()
        };

        let hide_controls = self.settings.hide_top_on_scroll
            && self
                .current_page()
                .is_some_and(|state| state.chrome_hidden.get())
            && !self
                .toolbar_search
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
        [
            div()
                .flex()
                .flex_none()
                .items_center()
                .w(px(center - half - span.start))
                .pl(px(search_start - span.start))
                .when(!hide_controls, |left| {
                    left.child(self.toolbar_search(
                        (search_width >= 160. * scale).then_some(search_width),
                        palette,
                    ))
                }),
            div()
                .flex()
                .flex_none()
                .w(px(tabs_width))
                .justify_center()
                .child(tabs),
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_end()
                .pr(px(inset))
                .gap(px(gap))
                .when(
                    !hide_controls && tab.has_feed() && self.settings.home_refresh,
                    |right| {
                        right.child(
                            Self::icon_button(
                                "home-refresh",
                                IconName::RefreshCw,
                                "刷新首页",
                                button,
                            )
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.refresh_home_tab(tab, cx)),
                            ),
                        )
                    },
                )
                .child(self.home_feed_actions(tab, cx))
                .when(cx.global::<Incognito>().is_enabled(), |right| {
                    right.child(
                        self.incognito_button(0., cx)
                            .with_size(Size::Size(px(button))),
                    )
                }),
        ]
    }

    pub(crate) fn icon_button(
        id: impl Into<ElementId>,
        icon: IconName,
        label: &'static str,
        size: f32,
    ) -> Button {
        Button::new(id)
            .ghost()
            .with_size(Size::Size(px(size)))
            .icon(Icon::new(icon).size(px(size * 0.5)))
            .tooltip(label)
            .accessibility_label(label)
    }

    fn message_badge(count: u64, compact: bool, scale: f32) -> Div {
        let max_count = if compact { 9 } else { 99 };
        let height = if compact { 12. } else { 16. };
        div()
            .absolute()
            .top_0()
            .right_0()
            .min_w(px(height * scale))
            .px(px(if compact { 2. } else { 4. } * scale))
            .rounded(px(4.))
            .bg(rgb(ui::ACCENT))
            .text_size(px(if compact { 9. } else { 11. } * scale))
            .line_height(px(height * scale))
            .text_center()
            .text_color(rgb(ui::ACCENT_INK))
            .child(if count > max_count {
                format!("{max_count}+")
            } else {
                count.to_string()
            })
    }
}

fn nav_button(
    id: impl Into<ElementId>,
    icon: impl IntoElement,
    label: &'static str,
    selected: bool,
    sidebar: Option<SidebarMode>,
    scale: f32,
    palette: Palette,
) -> Button {
    let bottom = sidebar.is_none();
    let content = div()
        .flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap(px(if bottom { 2. } else { 8. } * scale))
        .when(bottom, |content| content.flex_col())
        .when(sidebar == Some(SidebarMode::Rail), |content| {
            content.justify_center()
        })
        .child(icon)
        .when(sidebar != Some(SidebarMode::Rail), |content| {
            content.child(
                div()
                    .text_size(px(13. * scale))
                    .line_height(px(18. * scale))
                    .whitespace_nowrap()
                    .when(!bottom, |label| label.min_w_0().truncate())
                    .child(label),
            )
        });
    Button::new(id)
        .ghost()
        .selected(selected)
        .w_full()
        .h(px(if bottom { BOTTOM_HEIGHT } else { SIDEBAR_ROW } * scale))
        .px(px(if bottom { 0. } else { 10. } * scale))
        .rounded(px(if bottom { 0. } else { 4. }))
        .when(selected, |button| {
            button
                .bg(rgb(palette.selection))
                .text_color(rgb(palette.accent))
        })
        .tooltip_show_delay(std::time::Duration::from_millis(400))
        .tooltip(label)
        .accessibility_label(label)
        .child(content)
}

fn bottom_marker(scale: f32, palette: Palette) -> Div {
    div()
        .absolute()
        .bg(rgb(palette.accent))
        .top(px(4. * scale))
        .left_1_2()
        .ml(px(-12. * scale))
        .w(px(24. * scale))
        .h(px(2. * scale))
}
