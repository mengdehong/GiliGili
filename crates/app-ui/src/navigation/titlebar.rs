use std::rc::Rc;

use gpui_kit::{
    Action, Anchor, AnyElement, App, BoxShadow, ClickEvent, Context, Div, FontWeight, Stateful, Window,
    WindowButton, WindowButtonLayout,
    assets::IconName,
    base::{LayoutDirection, LogicalStyledExt, Tab, Tabs},
    component::{
        ActiveTheme, Disableable, Icon, Sizable, Size, TITLE_BAR_HEIGHT, TitleBar,
        button::{Button, ButtonVariants},
        input::Input,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div, point,
    prelude::*,
    px, rgb,
};

use ui_core::playback::PlaybackTitlePlacement;
use ui_core::{actions::OpenSettings, navigation::SettingsSection as Section};

use crate::{
    Back, Forward, MainView, Search, Settings,
    incognito::Incognito,
    live_view::RoomStatus,
    navigation::{Destination, HomeTab, Page, Route},
    ui::{self, Palette},
};

use super::{TheaterView, theater};

pub(crate) const TOP_HEIGHT: f32 = 48.;
const TOOLBAR_INSET: f32 = 8.;
pub(crate) const TOOLBAR_BUTTON: f32 = 32.;
const TOOLBAR_GAP: f32 = 4.;
const HISTORY_BUTTONS_WIDTH: f32 = 2. * TOOLBAR_BUTTON + TOOLBAR_GAP;
const PAGE_ACTIONS: [TitleBarAction; 3] = [
    TitleBarAction::Search,
    TitleBarAction::Refresh,
    TitleBarAction::Incognito,
];
const GLOBAL_ACTION_COUNT: usize = PAGE_ACTIONS.len();
const GLOBAL_ACTIONS_WIDTH: f32 =
    GLOBAL_ACTION_COUNT as f32 * TOOLBAR_BUTTON + (GLOBAL_ACTION_COUNT - 1) as f32 * TOOLBAR_GAP;
const COMPOSER_TITLE_MIN_WIDTH: f32 = 72.;
const TITLEBAR_START_INSET: f32 = if cfg!(target_os = "macos") { 80. } else { 12. };
const SEGMENT_INSET: f32 = 3.;
const COLLAPSED_TABS: f32 = 96.;
const SEARCH_MIN_WIDTH: f32 = 168.;
const SEARCH_MAX_WIDTH: f32 = 560.;

fn scroll_reselected_home_tab(route: &Route, tab: HomeTab, click_count: usize) -> bool {
    let Route::List(Page::Home(active), state) = route else {
        return false;
    };
    ui::browse::scroll_reselected_tab(*active == tab, click_count, || state.reset_scroll())
}

fn toolbar_center_bounds(width: f32, left: f32, right: f32, scale: f32) -> (f32, f32) {
    let inset = (TOOLBAR_INSET + TOOLBAR_GAP) * scale;
    (inset + left * scale, width - inset - right * scale)
}

fn composer_title_span(scale: f32, window: &Window, cx: &App) -> Option<(f32, f32)> {
    if window.is_fullscreen() || !crate::desktop::Desktop::draws_custom_titlebar(window, cx) {
        return None;
    }
    let (start, end) = titlebar_insets(window, cx);
    let viewport = f32::from(window.viewport_size().width);
    let (left, right) = toolbar_center_bounds(
        viewport - start - end,
        HISTORY_BUTTONS_WIDTH,
        GLOBAL_ACTIONS_WIDTH,
        scale,
    );
    theater::title_span(true, viewport / 2. - start, left, right)
        .filter(|&(_, width)| width >= COMPOSER_TITLE_MIN_WIDTH * scale)
}

fn titlebar_insets(window: &Window, cx: &App) -> (f32, f32) {
    if cfg!(target_os = "macos") {
        return (TITLEBAR_START_INSET, 0.);
    }
    #[cfg(target_os = "linux")]
    let layout = cx.button_layout().unwrap_or_else(WindowButtonLayout::linux_default);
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
    let insets = (TITLEBAR_START_INSET + width(layout.left), width(layout.right));
    if cfg!(target_os = "linux") || !LayoutDirection::global(cx).is_rtl() {
        insets
    } else {
        (insets.1, insets.0)
    }
}

impl MainView {
    pub(crate) fn toolbar_tabs(&self, cx: &Context<Self>) -> Vec<ToolbarTab> {
        match self.title_bar_page(cx).center {
            TitleBarCenter::Tabs(tabs) => tabs,
            _ => Vec::new(),
        }
    }

    fn home_toolbar_tabs(&self, tab: HomeTab, cx: &Context<Self>) -> Vec<ToolbarTab> {
        self.settings
            .navigation
            .home_views
            .iter()
            .filter(|entry| entry.visible)
            .map(|entry| {
                let item = entry.item;
                ToolbarTab::new(
                    item.label(),
                    item == tab,
                    cx.listener(move |view, event: &ClickEvent, window, cx| {
                        if scroll_reselected_home_tab(view.history.current(), item, event.click_count())
                        {
                            cx.stop_propagation();
                            cx.notify();
                        } else {
                            view.open_page(Page::Home(item), window, cx);
                        }
                    }),
                )
            })
            .collect()
    }

    pub(crate) fn navigate_toolbar(
        &mut self,
        command: crate::shortcuts::TabCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::shortcuts::TabCommand;
        let tabs = self.toolbar_tabs(cx);
        let index = match command {
            TabCommand::Position(index) => index,
            TabCommand::Cycle { backwards } if tabs.len() > 1 => {
                let count = tabs.len();
                match (tabs.iter().position(|tab| tab.selected), backwards) {
                    (Some(index), true) => (index + count - 1) % count,
                    (Some(index), false) => (index + 1) % count,
                    (None, true) => count - 1,
                    (None, false) => 0,
                }
            }
            TabCommand::Cycle { .. } => {
                cx.propagate();
                return;
            }
        };
        let Some(tab) = tabs.get(index) else {
            cx.propagate();
            return;
        };
        let select = tab.select.clone();
        window.defer(cx, move |window, cx| select(&ClickEvent::default(), window, cx));
    }

    pub(crate) fn style_toolbar_titlebar(
        &self,
        titlebar: TitleBar,
        palette: Palette,
        cx: &App,
    ) -> TitleBar {
        let inset = px(TITLEBAR_START_INSET);
        let titlebar = titlebar
            .h(px(TOP_HEIGHT * self.settings.scale()))
            .bg(rgb(palette.chrome))
            .border_b_1()
            .border_color(rgb(palette.border))
            .window_controls_divider(rgb(palette.border));
        if cfg!(any(target_os = "linux", target_os = "macos")) {
            titlebar.pl(inset)
        } else {
            titlebar.ps(inset, cx)
        }
    }

    pub(crate) fn composer_title_span(&self, window: &Window, cx: &App) -> Option<(f32, f32)> {
        composer_title_span(self.settings.scale(), window, cx)
    }

    fn title_bar_page(&self, cx: &Context<Self>) -> TitleBarSpec {
        let mut spec = TitleBarSpec {
            center: TitleBarCenter::Plain,
            actions: Vec::new(),
            refresh: RefreshState {
                can_refresh: self.page_can_refresh(cx),
                ..RefreshState::default()
            },
            can_back: self.history.route_at_offset(-1).is_some(),
            can_forward: self.history.route_at_offset(1).is_some(),
        };
        spec.center =
            match self.history.current() {
                Route::List(page, state) => {
                    if let Some(browse) = BrowseTitleBar::for_page(*page) {
                        let tabs = match browse {
                            BrowseTitleBar::Home(tab) => {
                                spec.refresh.refreshed = Self::home_refresh_unchanged(state, tab, cx);
                                self.home_toolbar_tabs(tab, cx)
                            }
                            BrowseTitleBar::Anime => self.anime_shortcut_tabs(cx),
                            BrowseTitleBar::Film => self.film_shortcut_tabs(cx),
                            BrowseTitleBar::Live => self.live_toolbar_tabs(cx),
                        };
                        browse.configure(&mut spec.actions, tabs, || {
                            ToolbarButton::icon(
                                Self::icon_button(
                                    "live-room-entry-trigger",
                                    IconName::LogIn,
                                    "打开直播间",
                                    TOOLBAR_BUTTON,
                                )
                                .accessibility_id("live-room-entry-trigger")
                                .on_click(cx.listener(
                                    |view, _, window, cx| view.open_live_room_dialog(window, cx),
                                )),
                            )
                        })
                    } else if let crate::PageContent::Search { view, .. } = &state.content {
                        let search = view.clone();
                        TitleBarCenter::SearchInput(Box::new(move |scale, _, window, cx| {
                            search.read(cx).toolbar_input(&search, scale, window)
                        }))
                    } else {
                        TitleBarCenter::Plain
                    }
                }
                Route::Dynamics { view, .. } => {
                    let dynamics = view.read(cx);
                    spec.can_back |= dynamics.has_overlay(cx);
                    (spec.refresh.refreshed, spec.refresh.refreshing) = dynamics.refresh_feedback(cx);
                    spec.actions
                        .extend(dynamics.toolbar_actions(view).into_iter().flatten());
                    let topic_search = dynamics.topic_query().map(|input| {
                        let input = input.clone();
                        Box::new(move |scale, palette: Palette, _: &Window, _: &App| {
                            crate::ui::page::titlebar_search_input(&input, scale, palette)
                                .prefix(
                                    Icon::new(IconName::Hash)
                                        .size(px(16. * scale))
                                        .text_color(rgb(palette.muted)),
                                )
                                .accessibility_id("dynamic-topic-query")
                        }) as TitleBarSearch
                    });
                    TitleBarCenter::dynamics(dynamics.composer_title(cx), topic_search, || {
                        dynamics.toolbar_tabs(view)
                    })
                }
                Route::Detail { view, .. } => {
                    TitleBarCenter::PlaybackTitle(PlaybackTitle::Video(view.read(cx).playback_title()))
                }
                Route::Live { view, .. } => {
                    let (title, status) = view.read(cx).playback_title();
                    TitleBarCenter::PlaybackTitle(PlaybackTitle::Live(title, status))
                }
                _ => TitleBarCenter::Plain,
            };
        spec
    }

    fn title_bar_spec(&self, palette: Palette, window: &Window, cx: &Context<Self>) -> TitleBarSpec {
        let mut spec = self.title_bar_page(cx);
        let mode = match &self.theater_view {
            Some(view) => TitleBarMode::Theater {
                live_chat: match view {
                    TheaterView::Live(live) => {
                        Some(theater::live_chat_button(live, palette, window, cx))
                    }
                    TheaterView::Detail(_) => None,
                },
                pin: theater::pin_button(view, palette, cx),
            },
            None => TitleBarMode::Page,
        };
        spec.configure_actions(mode, |action, refresh| {
            Self::title_bar_button(action, refresh, palette, cx)
        });
        spec
    }

    fn title_bar_button(
        action: TitleBarAction,
        refresh: RefreshState,
        palette: Palette,
        cx: &Context<Self>,
    ) -> ToolbarButton {
        let id = action.id();
        let button = match action {
            TitleBarAction::SearchSettings => {
                Self::icon_button(id, IconName::Settings, "搜索设置", TOOLBAR_BUTTON)
                    .custom(
                        ui::browse::ghost_colors(palette.muted, palette, cx)
                            .hover(ui::browse::filter_fill(palette).into()),
                    )
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.open_settings(OpenSettings::Section(Section::Search), window, cx);
                    }))
            }
            TitleBarAction::Search => Self::icon_button(id, IconName::Search, "搜索", TOOLBAR_BUTTON)
                .tooltip_with_action("搜索", &Search, Some("Global"))
                .on_click(cx.listener(|view, _, window, cx| view.open_search(window, cx))),
            TitleBarAction::Refresh => {
                let label = if refresh.can_refresh {
                    "刷新当前页面"
                } else {
                    "当前页面无需刷新"
                };
                Self::icon_button(
                    id,
                    if refresh.refreshed {
                        IconName::Check
                    } else {
                        IconName::RefreshCw
                    },
                    label,
                    TOOLBAR_BUTTON,
                )
                .when(refresh.can_refresh, |button| {
                    button.tooltip_with_action(label, &crate::RefreshPage, Some("Global"))
                })
                .disabled(!refresh.can_refresh)
                .loading(refresh.refreshing)
                .on_click(cx.listener(|view, _, window, cx| view.refresh_page(window, cx)))
            }
            TitleBarAction::Incognito => {
                let incognito = *cx.global::<Incognito>();
                let enabled = incognito.is_enabled();
                Self::icon_button(
                    id,
                    if enabled { IconName::EyeOff } else { IconName::Eye },
                    if enabled {
                        incognito.label()
                    } else {
                        "开启无痕模式"
                    },
                    TOOLBAR_BUTTON,
                )
                .custom(ui::browse::ghost_colors(
                    if enabled { palette.accent } else { palette.muted },
                    palette,
                    cx,
                ))
                .when(enabled, |button| button.bg(rgb(palette.accent).opacity(0.14)))
                .toggled(enabled)
                .on_click(cx.listener(move |view, _, window, cx| {
                    let mode = cx.global::<Incognito>().toggled();
                    view.set_incognito(mode, window, cx);
                }))
            }
        };
        ToolbarButton::icon(button)
    }

    pub(crate) fn toolbar(
        &self,
        sidebar: Option<f32>,
        titlebar: bool,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> (Stateful<Div>, PlaybackTitlePlacement) {
        self.title_bar_spec(palette, window, cx).render(
            sidebar,
            titlebar,
            &self.settings,
            palette,
            window,
            cx,
        )
    }
}

struct TitleBarSpec {
    center: TitleBarCenter,
    actions: Vec<ToolbarButton>,
    refresh: RefreshState,
    can_back: bool,
    can_forward: bool,
}

type TitleBarSearch = Box<dyn FnOnce(f32, Palette, &Window, &App) -> Input>;

enum TitleBarCenter {
    Tabs(Vec<ToolbarTab>),
    SearchInput(TitleBarSearch),
    TopicSearch(TitleBarSearch),
    PlaybackTitle(PlaybackTitle),
    ComposerTitle(&'static str),
    Plain,
}

impl TitleBarCenter {
    fn dynamics(
        composer_title: Option<&'static str>,
        topic_search: Option<TitleBarSearch>,
        tabs: impl FnOnce() -> Vec<ToolbarTab>,
    ) -> Self {
        if let Some(title) = composer_title {
            Self::ComposerTitle(title)
        } else if let Some(search) = topic_search {
            Self::TopicSearch(search)
        } else {
            Self::Tabs(tabs())
        }
    }

    fn is_search(&self) -> bool {
        matches!(self, Self::SearchInput(_) | Self::TopicSearch(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BrowseTitleBar {
    Home(HomeTab),
    Anime,
    Film,
    Live,
}

impl BrowseTitleBar {
    fn for_page(page: Page) -> Option<Self> {
        Some(match page {
            Page::Home(tab) => Self::Home(tab),
            Page::Section(Destination::Anime) => Self::Anime,
            Page::Section(Destination::Film) => Self::Film,
            Page::Section(Destination::Live) => Self::Live,
            _ => return None,
        })
    }

    fn configure(
        self,
        actions: &mut Vec<ToolbarButton>,
        tabs: Vec<ToolbarTab>,
        live_room: impl FnOnce() -> ToolbarButton,
    ) -> TitleBarCenter {
        actions.extend(matches!(self, Self::Live).then(live_room));
        TitleBarCenter::Tabs(tabs)
    }
}

enum PlaybackTitle {
    Video(String),
    Live(String, Option<RoomStatus>),
}

#[derive(Clone, Copy, Default)]
struct RefreshState {
    can_refresh: bool,
    refreshed: bool,
    refreshing: bool,
}

enum TitleBarMode {
    Page,
    Theater {
        live_chat: Option<ToolbarButton>,
        pin: ToolbarButton,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TitleBarAction {
    Search,
    SearchSettings,
    Refresh,
    Incognito,
}

impl TitleBarAction {
    fn id(self) -> &'static str {
        match self {
            Self::Search => "global-search",
            Self::SearchSettings => "search-settings",
            Self::Refresh => "global-refresh",
            Self::Incognito => "global-incognito",
        }
    }
}

impl TitleBarSpec {
    fn configure_actions(
        &mut self,
        mode: TitleBarMode,
        mut build: impl FnMut(TitleBarAction, RefreshState) -> ToolbarButton,
    ) {
        let mut button = |action| build(action, self.refresh);
        match mode {
            TitleBarMode::Page => {
                let search_settings = matches!(self.center, TitleBarCenter::SearchInput(_));
                self.actions.extend(PAGE_ACTIONS.map(|action| {
                    button(if search_settings && action == TitleBarAction::Search {
                        TitleBarAction::SearchSettings
                    } else {
                        action
                    })
                }));
            }
            TitleBarMode::Theater { live_chat, pin } => {
                self.actions = std::iter::once(button(TitleBarAction::Incognito))
                    .chain(live_chat)
                    .chain([pin])
                    .collect();
            }
        }
    }

    fn render(
        self,
        sidebar: Option<f32>,
        titlebar: bool,
        settings: &Settings,
        palette: Palette,
        window: &Window,
        cx: &Context<MainView>,
    ) -> (Stateful<Div>, PlaybackTitlePlacement) {
        let Self { center, actions, can_back, can_forward, .. } = self;
        let requested_scale = settings.scale();
        let title_search = center.is_search();
        let titlebar_controls = titlebar && cfg!(target_os = "windows");
        let viewport = f32::from(window.viewport_size().width);
        let (start, end) = if titlebar {
            titlebar_insets(window, cx)
        } else {
            (0., 0.)
        };
        let width = viewport - start - end;
        let content_center = (viewport + sidebar.unwrap_or_default()) / 2. - start;
        let left = HISTORY_BUTTONS_WIDTH;
        let right = actions.iter().map(|action| action.width).sum::<f32>()
            + actions.len().saturating_sub(1) as f32 * TOOLBAR_GAP;
        let center_inset = TOOLBAR_INSET + TOOLBAR_GAP;
        let window_center = viewport / 2. - start;
        let scale_limit = if title_search {
            let reserve = center_inset + SEARCH_MIN_WIDTH / 2.;
            (window_center / (left + reserve))
                .min((width - window_center) / (right + reserve))
                .max(0.)
        } else {
            let minimum = 2. * center_inset
                + left
                + right
                + if matches!(&center, TitleBarCenter::Tabs(tabs) if !tabs.is_empty()) {
                    COLLAPSED_TABS
                } else {
                    0.
                };
            width / minimum
        };
        let scale = requested_scale.min(scale_limit);
        let inset = TOOLBAR_INSET * scale;
        let gap = TOOLBAR_GAP * scale;
        let (center_left, center_right) = toolbar_center_bounds(width, left, right, scale);
        let mut title_placement = PlaybackTitlePlacement::Page;
        let center = match center {
            TitleBarCenter::ComposerTitle(title) => composer_title_span(requested_scale, window, cx)
                .map(|(start, width)| {
                    div()
                        .absolute()
                        .top_0()
                        .left(px(start))
                        .w(px(width))
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .id("dynamic-composer-title")
                                .role(gpui_kit::Role::Label)
                                .text_size(px(14. * scale))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(palette.ink))
                                .when(titlebar_controls, |label| label.occlude())
                                .child(title),
                        )
                }),
            TitleBarCenter::PlaybackTitle(title) => {
                theater::title_span(titlebar, window_center, center_left, center_right).and_then(
                    |span| {
                        let title = match title {
                            PlaybackTitle::Video(title) => (title, None),
                            PlaybackTitle::Live(title, status)
                                if theater::live_title_fits(span.1, scale) =>
                            {
                                (title, status)
                            }
                            PlaybackTitle::Live(..) => return None,
                        };
                        let font_family = cx.global::<crate::InterfaceFonts>().resolve(settings);
                        title_placement = PlaybackTitlePlacement::TitleBar;
                        Some(theater::title(
                            title,
                            span,
                            scale,
                            palette,
                            titlebar_controls,
                            font_family.to_owned().into(),
                            window,
                        ))
                    },
                )
            }
            TitleBarCenter::SearchInput(search) | TitleBarCenter::TopicSearch(search) => {
                let search = search(scale, palette, window, cx);
                let available = 2. * (window_center - center_left).min(center_right - window_center);
                let input_width = available.clamp(0., SEARCH_MAX_WIDTH * scale);
                Some(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(window_center - input_width / 2.))
                        .w(px(input_width))
                        .h_full()
                        .flex()
                        .items_center()
                        .child(div().w_full().when(titlebar, |input| input.occlude()).child(search)),
                )
            }
            TitleBarCenter::Tabs(tabs) if !tabs.is_empty() => {
                let tabs_width = (tabs.iter().map(ToolbarTab::width).sum::<f32>()
                    + SEGMENT_INSET * (tabs.len() + 1) as f32)
                    * scale;
                let available = 2. * (content_center - center_left).min(center_right - content_center);
                let collapsed = tabs_width > available;
                let center_width = if collapsed {
                    COLLAPSED_TABS * scale
                } else {
                    tabs_width
                };
                let half = center_width / 2.;
                let start = (content_center - half)
                    .clamp(center_left, (center_right - center_width).max(center_left));
                Some(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(start))
                        .w(px(center_width))
                        .h_full()
                        .flex()
                        .items_center()
                        .when(titlebar_controls, |tabs| tabs.occlude())
                        .child(if collapsed {
                            toolbar_tabs_menu("toolbar-tabs-menu", tabs, "切换视图").render(scale)
                        } else {
                            Tabs::new("toolbar-tabs")
                                .flex()
                                .flex_row_dir(cx)
                                .items_center()
                                .p(px(SEGMENT_INSET * scale))
                                .gap(px(SEGMENT_INSET * scale))
                                .rounded(px(8. * scale))
                                .bg(cx.theme().tab_bar_segmented)
                                .children(tabs.into_iter().map(|tab| tab.segment(scale, palette, cx)))
                                .into_any_element()
                        }),
                )
            }
            TitleBarCenter::Tabs(_) | TitleBarCenter::Plain => None,
        };
        let history_button = |id, icon, label, direction, action: &dyn Action| {
            ToolbarButton::icon(
                MainView::icon_button(id, icon, label, TOOLBAR_BUTTON)
                    .tooltip_with_action(label, action, Some("Global"))
                    .disabled(if direction < 0 { !can_back } else { !can_forward })
                    .on_click(
                        cx.listener(move |view, _, window, cx| view.travel(direction, window, cx)),
                    ),
            )
            .render(scale)
        };
        let toolbar = div()
            .id("page-toolbar")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .w_full()
            .h(px(TOP_HEIGHT * requested_scale))
            .px(px(inset))
            .when(!titlebar, |row| {
                row.bg(rgb(palette.chrome))
                    .border_b_1()
                    .border_color(rgb(palette.border))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(gap))
                    .when(titlebar_controls, |history| history.occlude())
                    .child(history_button("history-back", IconName::ChevronLeft, "后退", -1, &Back))
                    .child(history_button(
                        "history-forward",
                        IconName::ChevronRight,
                        "前进",
                        1,
                        &Forward,
                    )),
            )
            .children(center)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(gap))
                    .when(titlebar_controls || (titlebar && title_search), |actions| actions.occlude())
                    .children(actions.into_iter().map(|action| action.render(scale))),
            );
        (toolbar, title_placement)
    }
}

type BuildMenu = Box<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

pub(crate) struct ToolbarButton {
    button: Button,
    width: f32,
    label: Option<&'static str>,
    menu: Option<BuildMenu>,
}

impl ToolbarButton {
    pub(crate) fn labeled(button: Button, label: &'static str, width: f32) -> Self {
        Self { button, width, label: Some(label), menu: None }
    }

    pub(crate) fn menu(
        mut self,
        build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        self.menu = Some(Box::new(build));
        self
    }

    pub(crate) fn icon(button: Button) -> Self {
        Self {
            button,
            width: TOOLBAR_BUTTON,
            label: None,
            menu: None,
        }
    }

    fn render(self, scale: f32) -> AnyElement {
        let button = self
            .button
            .with_size(Size::Size(px(TOOLBAR_BUTTON * 2. / 3. * scale)))
            .w(px(self.width * scale))
            .h(px(TOOLBAR_BUTTON * scale))
            .px(px(8. * scale))
            .flex_none()
            .when_some(self.label, |button, label| {
                button.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6. * scale))
                        .text_size(px(13. * scale))
                        .whitespace_nowrap()
                        .child(label)
                        .children(
                            self.menu
                                .is_some()
                                .then(|| Icon::new(IconName::ChevronDown).size(px(12. * scale))),
                        ),
                )
            });
        match self.menu {
            Some(build) => button
                .dropdown_menu_with_anchor(Anchor::TopRight, build)
                .into_any_element(),
            None => button.into_any_element(),
        }
    }
}

type SelectTab = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub(crate) struct ToolbarTab {
    label: &'static str,
    selected: bool,
    select: SelectTab,
}

impl ToolbarTab {
    pub(crate) fn new(
        label: &'static str,
        selected: bool,
        select: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self { label, selected, select: Rc::new(select) }
    }

    fn width(&self) -> f32 {
        14. * self.label.chars().count() as f32 + 18.
    }

    fn segment(self, scale: f32, palette: Palette, cx: &App) -> Tab {
        let width = self.width();
        let Self { label, selected, select } = self;
        let ring = cx.theme().ring;
        Tab::new(label)
            .selected(selected)
            .accessibility_label(label)
            .rounded(px(6. * scale))
            .w(px(width * scale))
            .h(px(28. * scale))
            .text_size(px(13. * scale))
            .text_color(rgb(palette.muted))
            .styles(|styles| {
                styles.selected(|tab| {
                    let tab = if palette.is_dark() {
                        tab.bg(rgb(palette.pressed))
                    } else {
                        gpui_kit::component::tab::light_segment_thumb(tab)
                    };
                    tab.text_color(rgb(palette.ink)).font_weight(FontWeight::MEDIUM)
                })
            })
            .hover(move |tab| tab.text_color(rgb(palette.ink)))
            .focus_visible(move |tab| {
                tab.shadow(vec![BoxShadow {
                    color: ring,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                    inset: true,
                }])
            })
            .whitespace_nowrap()
            .child(label)
            .on_click(move |event, window, cx| select(event, window, cx))
    }
}

fn toolbar_tabs_menu(id: &'static str, tabs: Vec<ToolbarTab>, tooltip: &'static str) -> ToolbarButton {
    let label = tabs.iter().find(|tab| tab.selected).unwrap_or(&tabs[0]).label;
    ToolbarButton::labeled(
        Button::new(id)
            .ghost()
            .tooltip(tooltip)
            .accessibility_label(format!("{tooltip}，当前{label}")),
        label,
        COLLAPSED_TABS,
    )
    .menu(move |mut menu, _, _| {
        for tab in &tabs {
            let select = tab.select.clone();
            menu = menu.item(
                PopupMenuItem::new(tab.label)
                    .checked(tab.selected)
                    .on_click(move |event, window, cx| select(event, window, cx)),
            );
        }
        menu
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PageContent, PageState};
    use gpui_kit::ScrollHandle;

    fn spec(center: TitleBarCenter, leading: Vec<ToolbarButton>) -> TitleBarSpec {
        TitleBarSpec {
            center,
            actions: leading,
            refresh: RefreshState::default(),
            can_back: false,
            can_forward: false,
        }
    }

    fn test_button(label: &'static str) -> ToolbarButton {
        ToolbarButton::labeled(Button::new(label), label, TOOLBAR_BUTTON)
    }

    fn actions(spec: &mut TitleBarSpec, mode: TitleBarMode) -> Vec<&'static str> {
        spec.configure_actions(mode, |action, _| test_button(action.id()));
        spec.actions.iter().map(|button| button.label.unwrap()).collect()
    }

    fn search_input() -> TitleBarSearch {
        Box::new(|_, _, _, _| panic!("the search control is only built during layout"))
    }

    #[test]
    fn browse_pages_select_their_tab_set_and_only_live_adds_a_room_entry() {
        for (page, source) in [
            (Page::Home(HomeTab::Recommend), BrowseTitleBar::Home(HomeTab::Recommend)),
            (Page::Section(Destination::Anime), BrowseTitleBar::Anime),
            (Page::Section(Destination::Film), BrowseTitleBar::Film),
            (Page::Section(Destination::Live), BrowseTitleBar::Live),
        ] {
            let browse = BrowseTitleBar::for_page(page).unwrap();
            assert_eq!(browse, source);
            let mut expected = vec!["global-search", "global-refresh", "global-incognito"];
            if page == Page::Section(Destination::Live) {
                expected.insert(0, "live-room-entry-trigger");
            }
            let mut spec = spec(TitleBarCenter::Plain, vec![]);
            spec.center = browse.configure(
                &mut spec.actions,
                vec![ToolbarTab::new("标签", true, |_, _, _| {})],
                || test_button("live-room-entry-trigger"),
            );
            assert!(matches!(&spec.center, TitleBarCenter::Tabs(tabs) if tabs[0].selected));
            assert_eq!(actions(&mut spec, TitleBarMode::Page), expected);
        }
    }

    #[test]
    fn search_settings_replace_global_search_only_for_the_search_page() {
        let mut search = spec(TitleBarCenter::SearchInput(search_input()), vec![]);
        assert!(search.center.is_search());
        assert_eq!(
            actions(&mut search, TitleBarMode::Page),
            ["search-settings", "global-refresh", "global-incognito"],
        );
        let mut topics = spec(TitleBarCenter::dynamics(None, Some(search_input()), Vec::new), vec![]);
        assert!(matches!(topics.center, TitleBarCenter::TopicSearch(_)));
        assert!(topics.center.is_search());
        assert_eq!(
            actions(&mut topics, TitleBarMode::Page),
            ["global-search", "global-refresh", "global-incognito"],
        );
    }

    #[test]
    fn dynamics_feed_and_editor_have_distinct_centers() {
        let feed = TitleBarCenter::dynamics(None, None, || {
            vec![
                ToolbarTab::new("全部", true, |_, _, _| {}),
                ToolbarTab::new("投稿", false, |_, _, _| {}),
            ]
        });
        let mut feed = spec(feed, ["dynamic-topics", "dynamic-compose"].map(test_button).into());
        assert!(matches!(&feed.center, TitleBarCenter::Tabs(tabs) if tabs.len() == 2));
        assert_eq!(
            actions(&mut feed, TitleBarMode::Page),
            [
                "dynamic-topics",
                "dynamic-compose",
                "global-search",
                "global-refresh",
                "global-incognito"
            ],
        );
        let editor = TitleBarCenter::dynamics(Some("发布动态"), None, Vec::new);
        assert!(matches!(editor, TitleBarCenter::ComposerTitle("发布动态")));
    }

    #[test]
    fn theater_keeps_the_playback_title_and_replaces_page_actions_in_order() {
        for (title, live_chat, theater_actions) in [
            (
                PlaybackTitle::Video("视频".into()),
                None,
                vec!["global-incognito", "theater-pin"],
            ),
            (
                PlaybackTitle::Live("直播".into(), None),
                Some(test_button("theater-live-chat")),
                vec!["global-incognito", "theater-live-chat", "theater-pin"],
            ),
        ] {
            let mut spec = spec(TitleBarCenter::PlaybackTitle(title), vec![]);
            assert_eq!(
                actions(&mut spec, TitleBarMode::Page),
                ["global-search", "global-refresh", "global-incognito"],
            );
            assert_eq!(
                actions(
                    &mut spec,
                    TitleBarMode::Theater { live_chat, pin: test_button("theater-pin") }
                ),
                theater_actions,
            );
            assert!(matches!(spec.center, TitleBarCenter::PlaybackTitle(_)));
        }
    }

    #[test]
    fn only_double_clicking_the_current_home_tab_resets_its_scroll() {
        for active in HomeTab::ALL {
            let scroll = ScrollHandle::new();
            let below_top = point(px(0.), px(-400.));
            scroll.set_offset(below_top);
            let route = PageState::list(Page::Home(active), scroll.clone(), PageContent::Plain);
            assert!(!scroll_reselected_home_tab(&route, active, 1));
            for other in HomeTab::ALL.into_iter().filter(|&tab| tab != active) {
                assert!(!scroll_reselected_home_tab(&route, other, 2));
            }
            assert_eq!(scroll.offset(), below_top);
            assert!(scroll_reselected_home_tab(&route, active, 2));
            assert_eq!(scroll.offset(), Default::default());
        }
    }
}
