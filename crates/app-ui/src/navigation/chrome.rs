use std::{
    ops::RangeInclusive,
    rc::Rc,
    time::{Duration, Instant},
};

use app_core::{
    accounts::{Identity, Purpose},
    space::account::ProfileSummary,
};
use gpui_kit::{
    Action, Anchor, AnyElement, App, Axis, BoxShadow, ClickEvent, Context, CursorStyle, Div,
    ElementId, Empty, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, Stateful, StyleRefinement, Window, WindowButton, WindowButtonLayout,
    assets::IconName,
    base::{
        LayoutDirection, LogicalStyledExt, ResizeHandleState, Tab, Tabs, animation::ease_out_cubic,
    },
    canvas,
    component::{
        ActiveTheme, Disableable, Icon, Selectable, Sizable, Size, TITLE_BAR_HEIGHT, TitleBar,
        WindowExt,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
        popover::{Popover, PopoverState},
    },
    div, point,
    prelude::*,
    px, rgb,
};

mod theater;

pub(crate) use theater::TheaterView;

use super::{Destination, HomeTab, Page, PrimaryNavigationPosition, Route, SidebarSlot};
use crate::{
    Back, Forward, MainView, NavigatePrimary, Search,
    account_view::{self, AccountChanges, AccountView},
    application,
    incognito::Incognito,
    messages_view,
    preferences::NavigationLayout,
    settings_view::{OpenSettings, Section},
    ui::{
        self, Palette,
        player::PlaybackTitlePlacement,
        split::{HandleEdge, rail_handle, resize_rail},
    },
};

pub(crate) const INSET: f32 = 24.;
pub(crate) const CARD_GAP: f32 = 16.;
pub(crate) const TOP_HEIGHT: f32 = 48.;
const TOOLBAR_INSET: f32 = 8.;
pub(crate) const TOOLBAR_BUTTON: f32 = 32.;
const TOOLBAR_GAP: f32 = 4.;
const HISTORY_BUTTONS_WIDTH: f32 = 2. * TOOLBAR_BUTTON + TOOLBAR_GAP;
const GLOBAL_ACTION_COUNT: usize = 3;
const GLOBAL_ACTIONS_WIDTH: f32 =
    GLOBAL_ACTION_COUNT as f32 * TOOLBAR_BUTTON + (GLOBAL_ACTION_COUNT - 1) as f32 * TOOLBAR_GAP;
const COMPOSER_TITLE_MIN_WIDTH: f32 = 72.;
const TITLEBAR_START_INSET: f32 = if cfg!(target_os = "macos") { 80. } else { 12. };
const SEGMENT_INSET: f32 = 3.;
const COLLAPSED_TABS: f32 = 96.;
const SEARCH_MIN_WIDTH: f32 = 168.;
const SEARCH_MAX_WIDTH: f32 = 560.;
pub(crate) const BOTTOM_HEIGHT: f32 = 56.;
const SIDEBAR: f32 = 144.;
const MIN_SIDEBAR: f32 = 128.;
const RAIL: f32 = 65.;
const MIN_SIDEBAR_VIEWPORT: f32 = 10. * MIN_SIDEBAR;
const MAX_SIDEBAR_SHARE: f32 = 1. / 15.;
const SIDEBAR_BUTTON_SIZE: f32 = 45.;
const SIDEBAR_ICON: f32 = 20.;
const SIDEBAR_VERTICAL_INSET: f32 = 12.;
const SIDEBAR_BUTTON_INSET: f32 = 10.;
const SIDEBAR_DRAG_THRESHOLD: f64 = 2.;
const SIDEBAR_SNAP_DURATION: Duration = Duration::from_millis(120);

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

fn titlebar_insets(window: &Window, cx: &App) -> (f32, f32) {
    if cfg!(target_os = "macos") {
        return (TITLEBAR_START_INSET, 0.);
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

pub(crate) struct SidebarLayout {
    pub(crate) width: f32,
    label_reveal: f32,
    resizable: bool,
}

struct SidebarDrag {
    origin: Point<Pixels>,
    start_width: f32,
    width: Option<f32>,
}

enum SidebarMotion {
    Idle,
    Dragging(SidebarDrag),
    Snapping { from: f32, started_at: Instant },
}

pub(crate) struct Sidebar {
    requested_mode: SidebarMode,
    expanded_width: f32,
    motion: SidebarMotion,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self {
            requested_mode: SidebarMode::Rail,
            expanded_width: SIDEBAR,
            motion: SidebarMotion::Idle,
        }
    }
}

impl Sidebar {
    fn toggle(&mut self) {
        self.motion = SidebarMotion::Idle;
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

    fn rail_width(scale: f32) -> f32 {
        RAIL * Self::control_scale(scale)
    }

    fn expanded_width_range(viewport: f32, scale: f32) -> Option<RangeInclusive<f32>> {
        let scale = Self::control_scale(scale);
        let minimum = MIN_SIDEBAR * scale;
        let maximum = (viewport * MAX_SIDEBAR_SHARE).max(minimum);
        (viewport >= MIN_SIDEBAR_VIEWPORT * scale).then_some(minimum..=maximum)
    }

    fn layout(&mut self, viewport: f32, scale: f32, window: &Window, cx: &App) -> SidebarLayout {
        let rail = Self::rail_width(scale);
        let Some(expanded) = Self::expanded_width_range(viewport, scale) else {
            self.motion = SidebarMotion::Idle;
            return SidebarLayout {
                width: rail,
                label_reveal: 0.,
                resizable: false,
            };
        };
        let (minimum, maximum) = expanded.into_inner();
        let target = match self.requested_mode {
            SidebarMode::Rail => rail,
            SidebarMode::Expanded => (self.expanded_width * scale).clamp(minimum, maximum),
        };
        let width = match &self.motion {
            SidebarMotion::Dragging(drag) => {
                drag.width.unwrap_or(drag.start_width).clamp(rail, maximum)
            }
            SidebarMotion::Snapping { from, started_at }
                if started_at.elapsed() < SIDEBAR_SNAP_DURATION && !cx.reduce_motion() =>
            {
                let from = from.clamp(rail, maximum);
                let progress =
                    started_at.elapsed().as_secs_f32() / SIDEBAR_SNAP_DURATION.as_secs_f32();
                window.request_animation_frame();
                from + (target - from) * ease_out_cubic(progress)
            }
            _ => {
                self.motion = SidebarMotion::Idle;
                target
            }
        };
        SidebarLayout {
            width,
            label_reveal: ((width - rail) / (minimum - rail)).clamp(0., 1.),
            resizable: true,
        }
    }

    fn finish_drag(
        &mut self,
        event: &MouseUpEvent,
        viewport: f32,
        scale: f32,
        animate: bool,
    ) -> bool {
        let SidebarMotion::Dragging(drag) = &self.motion else {
            return false;
        };
        let SidebarDrag { origin, width, .. } = *drag;
        self.motion = SidebarMotion::Idle;
        let Some(width) = width else {
            if event.click_count == 2
                && (event.position - origin).magnitude() <= SIDEBAR_DRAG_THRESHOLD
            {
                *self = Self::default();
            }
            return true;
        };
        let Some(expanded) = Self::expanded_width_range(viewport, scale) else {
            return true;
        };
        let rail = Self::rail_width(scale);
        let (minimum, maximum) = expanded.into_inner();
        let width = width.clamp(rail, maximum);
        let target = if width < (rail + minimum) / 2. {
            self.requested_mode = SidebarMode::Rail;
            rail
        } else {
            self.requested_mode = SidebarMode::Expanded;
            let expanded_width = width.max(minimum);
            self.expanded_width = expanded_width / scale;
            expanded_width
        };
        if animate && width != target {
            self.motion = SidebarMotion::Snapping {
                from: width,
                started_at: Instant::now(),
            };
        }
        true
    }
}

impl MainView {
    pub(crate) fn sidebar_layout(
        &mut self,
        visible: bool,
        viewport: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<SidebarLayout> {
        if visible && self.settings.navigation.layout == NavigationLayout::Sidebar {
            Some(
                self.sidebar
                    .layout(viewport, self.settings.scale(), window, cx),
            )
        } else {
            self.sidebar.motion = SidebarMotion::Idle;
            None
        }
    }

    pub(crate) fn finish_sidebar_drag(
        &mut self,
        event: &MouseUpEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar.finish_drag(
            event,
            f32::from(window.viewport_size().width),
            self.settings.scale(),
            !cx.reduce_motion(),
        ) {
            cx.notify();
        }
    }

    pub(crate) fn cancel_sidebar_drag(&mut self, cx: &mut Context<Self>) {
        if matches!(self.sidebar.motion, SidebarMotion::Dragging(_)) {
            self.sidebar.motion = SidebarMotion::Idle;
            cx.notify();
        }
    }

    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        if self.settings.navigation.layout == NavigationLayout::Sidebar {
            self.sidebar.toggle();
            cx.notify();
        }
    }

    fn move_sidebar_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let SidebarMotion::Dragging(drag) = &mut self.sidebar.motion else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.cancel_sidebar_drag(cx);
            return;
        }
        let delta = event.position - drag.origin;
        if drag.width.is_none() && delta.magnitude() <= SIDEBAR_DRAG_THRESHOLD {
            return;
        }
        let width = Some(drag.start_width + f32::from(delta.x));
        if drag.width != width {
            drag.width = width;
            cx.notify();
        }
    }

    pub(crate) fn sidebar_bar(
        &self,
        active: Option<Destination>,
        layout: SidebarLayout,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let scale = self.settings.scale();
        let horizontal_inset = (Sidebar::rail_width(scale) - SIDEBAR_BUTTON_SIZE * scale) / 2.;
        let SidebarLayout {
            width,
            label_reveal,
            resizable,
        } = layout;
        let destinations = self
            .settings
            .navigation
            .destinations
            .iter()
            .filter(|entry| entry.visible)
            .map(|entry| entry.item);
        let main = self.settings.navigation.primary_destinations();
        let tools = destinations
            .clone()
            .filter(|destination| destination.sidebar_slot() == SidebarSlot::Utilities)
            .chain(
                destinations
                    .filter(|destination| destination.sidebar_slot() == SidebarSlot::Profile),
            );
        let sidebar = div()
            .flex()
            .flex_none()
            .flex_col()
            .min_h_0()
            .w(px(width))
            .relative()
            .bg(rgb(palette.chrome))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .py(px(SIDEBAR_VERTICAL_INSET * scale))
                    .px(px(horizontal_inset))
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
                                        Some(label_reveal),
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
                                self.navigation_item(
                                    destination,
                                    active,
                                    Some(label_reveal),
                                    palette,
                                    cx,
                                )
                            })),
                    ),
            );
        if !resizable {
            return sidebar.children(resize_rail(
                Axis::Horizontal,
                Some(HandleEdge::Trailing),
                palette,
                ResizeHandleState::Idle,
            ));
        }
        sidebar
            .child(
                rail_handle::<(), Empty>(
                    "sidebar-divider",
                    Axis::Horizontal,
                    HandleEdge::Trailing,
                    palette,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                        if !cx.has_active_drag() {
                            view.sidebar.motion = SidebarMotion::Dragging(SidebarDrag {
                                origin: event.position,
                                start_width: width,
                                width: None,
                            });
                            cx.notify();
                        }
                    }),
                ),
            )
            .child(
                canvas(|_, _, _| {}, {
                    let dragging = matches!(
                        self.sidebar.motion,
                        SidebarMotion::Dragging(SidebarDrag { width: Some(_), .. })
                    );
                    let move_drag =
                        cx.listener(|view, event, _, cx| view.move_sidebar_drag(event, cx));
                    move |_, (), window, _| {
                        if dragging {
                            window.set_window_cursor_style(CursorStyle::ResizeLeftRight);
                        }
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase.capture() {
                                move_drag(event, window, cx);
                            }
                        });
                    }
                })
                .absolute()
                .inset_0(),
            )
    }

    pub(crate) fn bottom_navigation_bar(
        &self,
        active: Option<Destination>,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let scale = self.settings.scale();
        let mut destinations: Vec<_> = self
            .settings
            .navigation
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
                                                        view.navigate_sidebar(
                                                            destination,
                                                            window,
                                                            cx,
                                                        )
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
        sidebar_label_reveal: Option<f32>,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let scale = self.settings.scale();
        let selected = active == Some(destination);
        let bottom = sidebar_label_reveal.is_none();
        let compact_badge = sidebar_label_reveal.is_some_and(|reveal| reveal < 1.);
        let unread = if destination == Destination::Messages {
            self.messages.read(cx).badge(self.settings.messages)
        } else {
            0
        };
        let me = destination == Destination::Me;
        let account = me.then(|| self.main_account(cx));
        let icon_size = px(if bottom { 16. } else { SIDEBAR_ICON } * scale);
        let avatar = account
            .as_ref()
            .and_then(|(_, summary)| summary.and_then(|summary| summary.avatar.as_ref()));
        let icon = match avatar {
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
        let label = if let Some((name, _)) = account {
            format!("{} · {name}", destination.label())
        } else {
            messages_view::count_label(destination.label(), unread)
        };
        let button = nav_button(
            ("navigate", destination as usize),
            icon,
            destination.label(),
            selected,
            sidebar_label_reveal,
            scale,
            palette,
        )
        .when_some(
            PrimaryNavigationPosition::of(destination, &self.settings.navigation),
            |button, position| {
                button.tooltip_with_action(
                    destination.label(),
                    &NavigatePrimary(position),
                    Some("Global"),
                )
            },
        )
        .when(me, |button| button.tooltip(label.clone()))
        .accessibility_label(label)
        .on_click(
            cx.listener(move |view, _, window, cx| view.navigate_sidebar(destination, window, cx)),
        );
        let button = if me {
            let anchor = if bottom {
                Anchor::BottomRight
            } else {
                Anchor::LeftCenter
            };
            self.account_popover(
                "navigation-accounts",
                button,
                anchor,
                MouseButton::Right,
                palette,
            )
            .into_any_element()
        } else {
            button.into_any_element()
        };
        div()
            .relative()
            .when(bottom, |item| item.flex_1().min_w_0().h_full())
            .when(!bottom, |item| item.w_full().flex_none())
            .child(button)
            .children((selected && bottom).then(|| bottom_marker(scale, palette)))
            .children((unread > 0).then(|| {
                Self::message_badge(
                    unread,
                    compact_badge,
                    if bottom { 1. } else { scale },
                    palette,
                )
            }))
    }

    pub(crate) fn main_account<'a>(&self, cx: &'a App) -> (String, Option<&'a ProfileSummary>) {
        let accounts = self.account_view.read(cx);
        match accounts.snapshot() {
            Ok(saved) => match saved.selected(Purpose::Main) {
                Identity::Guest => ("游客".into(), None),
                identity => (saved.label(identity), accounts.summary(identity)),
            },
            Err(_) => ("账号不可用".into(), None),
        }
    }

    pub(crate) fn account_popover(
        &self,
        id: &'static str,
        trigger: Button,
        anchor: Anchor,
        mouse_button: MouseButton,
        palette: Palette,
    ) -> Popover {
        let accounts = self.account_view.clone();
        let refresh = accounts.clone();
        let scale = self.settings.scale();
        Popover::new(id)
            .anchor(anchor)
            .offset(px(6. * scale))
            .mouse_button(mouse_button)
            .trigger_style(StyleRefinement::default().w_full())
            .trigger(trigger)
            .p_1()
            .on_open_change(move |open, _, cx| {
                if *open {
                    refresh.update(cx, AccountView::refresh_memberships);
                }
            })
            .content(move |_, window, cx| {
                account_menu(accounts.read(cx), scale, palette, window, cx)
            })
    }

    pub(crate) fn toolbar_tabs(&self, cx: &Context<Self>) -> Vec<ToolbarTab> {
        match self.history.current() {
            Route::List(Page::Home(tab), _) => self
                .settings
                .navigation
                .home_views
                .iter()
                .filter(|entry| entry.visible)
                .map(|entry| {
                    let item = entry.item;
                    ToolbarTab::new(
                        item.label(),
                        item == *tab,
                        cx.listener(move |view, event: &ClickEvent, window, cx| {
                            if scroll_reselected_home_tab(
                                view.history.current(),
                                item,
                                event.click_count(),
                            ) {
                                cx.stop_propagation();
                                cx.notify();
                            } else {
                                view.open_page(Page::Home(item), window, cx);
                            }
                        }),
                    )
                })
                .collect(),
            Route::List(Page::Section(Destination::Live), _) => self.live_toolbar_tabs(cx),
            Route::List(Page::Section(Destination::Anime), _) => self.anime_shortcut_tabs(cx),
            Route::List(Page::Section(Destination::Film), _) => self.film_shortcut_tabs(cx),
            Route::Dynamics { view, .. } => view.read(cx).toolbar_tabs(view),
            _ => Vec::new(),
        }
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
        window.defer(cx, move |window, cx| {
            select(&ClickEvent::default(), window, cx)
        });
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
        if window.is_fullscreen() || !crate::desktop::Desktop::draws_custom_titlebar(window, cx) {
            return None;
        }
        let (start, end) = titlebar_insets(window, cx);
        let viewport = f32::from(window.viewport_size().width);
        let scale = self.settings.scale();
        let (left, right) = toolbar_center_bounds(
            viewport - start - end,
            HISTORY_BUTTONS_WIDTH,
            GLOBAL_ACTIONS_WIDTH,
            scale,
        );
        theater::title_span(true, viewport / 2. - start, left, right)
            .filter(|&(_, width)| width >= COMPOSER_TITLE_MIN_WIDTH * scale)
    }

    pub(crate) fn toolbar(
        &self,
        sidebar: Option<f32>,
        titlebar: bool,
        palette: Palette,
        window: &Window,
        cx: &Context<Self>,
    ) -> (Stateful<Div>, PlaybackTitlePlacement) {
        let route = self.history.current();
        let search = self.current_search();
        let topic_search = match route {
            Route::Dynamics { view, .. } => view.read(cx).topic_query(),
            _ => None,
        };
        let title_search = search.is_some() || topic_search.is_some();
        let titlebar_controls = titlebar && cfg!(target_os = "windows");
        let tabs = self.toolbar_tabs(cx);
        let can_refresh = self.page_can_refresh(cx);
        let (refreshed, refreshing) = match route {
            Route::List(Page::Home(tab), state) => {
                (Self::home_refresh_unchanged(state, *tab, cx), false)
            }
            Route::Dynamics { view, .. } => view.read(cx).refresh_feedback(cx),
            _ => (false, false),
        };
        let refresh_label = if can_refresh {
            "刷新当前页面"
        } else {
            "当前页面无需刷新"
        };
        let incognito = *cx.global::<Incognito>();
        let enabled = incognito.is_enabled();
        let accent = rgb(palette.accent);
        let [search_button, refresh_button, incognito_button]: [ToolbarButton; GLOBAL_ACTION_COUNT] = [
            ToolbarButton::icon(if search.is_some() {
                Self::icon_button("search-settings", IconName::Settings, "搜索设置", TOOLBAR_BUTTON)
                    .custom(
                        ui::browse::ghost_colors(palette.muted, palette, cx)
                            .hover(ui::browse::filter_fill(palette).into()),
                    )
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.open_settings(OpenSettings::Section(Section::Search), window, cx);
                    }))
            } else {
                Self::icon_button("global-search", IconName::Search, "搜索", TOOLBAR_BUTTON)
                    .tooltip_with_action("搜索", &Search, Some("Global"))
                    .on_click(cx.listener(|view, _, window, cx| view.open_search(window, cx)))
            }),
            ToolbarButton::icon(
                Self::icon_button(
                    "global-refresh",
                    if refreshed { IconName::Check } else { IconName::RefreshCw },
                    refresh_label,
                    TOOLBAR_BUTTON,
                )
                .when(can_refresh, |button| {
                    button.tooltip_with_action(refresh_label, &crate::RefreshPage, Some("Global"))
                })
                .disabled(!can_refresh)
                .loading(refreshing)
                .on_click(cx.listener(|view, _, window, cx| view.refresh_page(window, cx))),
            ),
            ToolbarButton::icon(
                Self::icon_button(
                    "global-incognito",
                    if enabled { IconName::EyeOff } else { IconName::Eye },
                    if enabled { incognito.label() } else { "开启无痕模式" },
                    TOOLBAR_BUTTON,
                )
                .custom(ui::browse::ghost_colors(
                    if enabled { palette.accent } else { palette.muted },
                    palette,
                    cx,
                ))
                .when(enabled, |button| button.bg(accent.opacity(0.14)))
                .toggled(enabled)
                .on_click(cx.listener(move |view, _, window, cx| {
                    let mode = cx.global::<Incognito>().toggled();
                    view.set_incognito(mode, window, cx);
                })),
            ),
        ];

        let actions = if let Some(view) = &self.theater_view {
            let mut actions = vec![incognito_button];
            if let TheaterView::Live(live) = view {
                actions.push(theater::live_chat_button(live, palette, window, cx));
            }
            actions.push(theater::pin_button(view, palette, cx));
            actions
        } else {
            let mut actions = Vec::new();
            if matches!(route, Route::List(Page::Section(Destination::Live), _)) {
                actions.push(ToolbarButton::icon(
                    Self::icon_button(
                        "live-room-entry-trigger",
                        IconName::LogIn,
                        "打开直播间",
                        TOOLBAR_BUTTON,
                    )
                    .accessibility_id("live-room-entry-trigger")
                    .on_click(
                        cx.listener(|view, _, window, cx| view.open_live_room_dialog(window, cx)),
                    ),
                ));
            }
            if let Route::Dynamics { view, .. } = route
                && let Some(buttons) = view.read(cx).toolbar_actions(view)
            {
                actions.extend(buttons);
            }
            actions.extend([search_button, refresh_button, incognito_button]);
            actions
        };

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
                + if tabs.is_empty() { 0. } else { COLLAPSED_TABS };
            width / minimum
        };
        let scale = self.settings.scale().min(scale_limit);
        let inset = TOOLBAR_INSET * scale;
        let gap = TOOLBAR_GAP * scale;
        let (center_left, center_right) = toolbar_center_bounds(width, left, right, scale);
        let tabs_width = (tabs.iter().map(ToolbarTab::width).sum::<f32>()
            + SEGMENT_INSET * (tabs.len() + 1) as f32)
            * scale;
        let composer_title = match route {
            Route::Dynamics { view, .. } => view.read(cx).composer_title(cx),
            _ => None,
        };
        let composer_title = composer_title.and_then(|title| {
            let (start, width) = self.composer_title_span(window, cx)?;
            Some(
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
                    ),
            )
        });
        let center_title = theater::title_span(titlebar, window_center, center_left, center_right)
            .and_then(|span| {
                let title = match route {
                    Route::Detail { view, .. } => (view.read(cx).playback_title(), None),
                    Route::Live { view, .. } if theater::live_title_fits(span.1, scale) => {
                        view.read(cx).playback_title()
                    }
                    _ => return None,
                };
                let font_family = cx.global::<crate::InterfaceFonts>().resolve(&self.settings);
                Some(theater::title(
                    title,
                    span,
                    scale,
                    palette,
                    titlebar_controls,
                    font_family.to_owned().into(),
                    window,
                ))
            });
        let title_placement = if center_title.is_some() {
            PlaybackTitlePlacement::TitleBar
        } else {
            PlaybackTitlePlacement::Page
        };
        let search_input = search
            .map(|search| search.read(cx).toolbar_input(search, scale, window))
            .or_else(|| {
                topic_search.map(|input| {
                    crate::ui::page::titlebar_search_input(input, scale, palette)
                        .prefix(
                            Icon::new(IconName::Hash)
                                .size(px(16. * scale))
                                .text_color(rgb(palette.muted)),
                        )
                        .accessibility_id("dynamic-topic-query")
                })
            })
            .map(|search| {
                let available =
                    2. * (window_center - center_left).min(center_right - window_center);
                let input_width = available.clamp(0., SEARCH_MAX_WIDTH * scale);
                div()
                    .absolute()
                    .top_0()
                    .left(px(window_center - input_width / 2.))
                    .w(px(input_width))
                    .h_full()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .w_full()
                            .when(titlebar, |input| input.occlude())
                            .child(search),
                    )
            });
        let tab_switcher = (!tabs.is_empty()).then(|| {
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
                })
        });
        let can_back = self.history.route_at_offset(-1).is_some()
            || matches!(self.history.current(), Route::Dynamics { view, .. } if view.read(cx).has_overlay(cx));
        let history_button = |id, icon, label, direction, action: &dyn Action| {
            ToolbarButton::icon(
                Self::icon_button(id, icon, label, TOOLBAR_BUTTON)
                    .tooltip_with_action(label, action, Some("Global"))
                    .disabled(if direction < 0 {
                        !can_back
                    } else {
                        self.history.route_at_offset(direction).is_none()
                    })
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
            .h(px(TOP_HEIGHT * self.settings.scale()))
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
                    .child(history_button(
                        "history-back",
                        IconName::ChevronLeft,
                        "后退",
                        -1,
                        &Back,
                    ))
                    .child(history_button(
                        "history-forward",
                        IconName::ChevronRight,
                        "前进",
                        1,
                        &Forward,
                    )),
            )
            .children(search_input)
            .children(tab_switcher)
            .children(center_title)
            .children(composer_title)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(gap))
                    .when(titlebar_controls || (titlebar && title_search), |actions| {
                        actions.occlude()
                    })
                    .children(actions.into_iter().map(|action| action.render(scale))),
            );
        (toolbar, title_placement)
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

    fn message_badge(count: u64, compact: bool, scale: f32, palette: Palette) -> Div {
        let max_count = if compact { 9 } else { 99 };
        let height = if compact { 12. } else { 16. };
        div()
            .absolute()
            .top_0()
            .right_0()
            .min_w(px(height * scale))
            .px(px(if compact { 2. } else { 4. } * scale))
            .rounded(px(4.))
            .bg(rgb(palette.accent))
            .text_size(px(if compact { 9. } else { 11. } * scale))
            .line_height(px(height * scale))
            .text_center()
            .text_color(rgb(palette.on_accent()))
            .child(if count > max_count {
                format!("{max_count}+")
            } else {
                count.to_string()
            })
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
        Self {
            button,
            width,
            label: Some(label),
            menu: None,
        }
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
        Self {
            label,
            selected,
            select: Rc::new(select),
        }
    }

    fn width(&self) -> f32 {
        14. * self.label.chars().count() as f32 + 18.
    }

    fn segment(self, scale: f32, palette: Palette, cx: &App) -> Tab {
        let width = self.width();
        let Self {
            label,
            selected,
            select,
        } = self;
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
                    tab.text_color(rgb(palette.ink))
                        .font_weight(FontWeight::MEDIUM)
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

fn toolbar_tabs_menu(
    id: &'static str,
    tabs: Vec<ToolbarTab>,
    tooltip: &'static str,
) -> ToolbarButton {
    let label = tabs
        .iter()
        .find(|tab| tab.selected)
        .unwrap_or(&tabs[0])
        .label;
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

fn account_menu(
    accounts: &AccountView,
    scale: f32,
    palette: Palette,
    window: &Window,
    cx: &Context<PopoverState>,
) -> Div {
    let viewport = window.viewport_size();
    let title = |label: &'static str| {
        div()
            .px_2()
            .py_1()
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(palette.muted))
            .child(label)
    };
    let button = |id: ElementId| {
        Button::new(id)
            .ghost()
            .flex_none()
            .w_full()
            .min_h(px(34. * scale))
            .px_2()
    };
    let action = |id: &'static str, icon, label: &'static str| {
        button(id.into()).accessibility_label(label).child(
            div()
                .flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(Icon::new(icon).size(px(16. * scale)))
                .child(div().truncate().child(label)),
        )
    };
    let mut menu = div()
        .max_w(px(288. * scale).min((viewport.width - px(40.)).max(px(1.))))
        .flex()
        .flex_col()
        .child(title("切换当前账号（全部用途）"));
    if let Ok(saved) = accounts.snapshot() {
        let main = saved.selected(Purpose::Main);
        let mut split = saved
            .assignments
            .iter()
            .copied()
            .filter(|&(_, identity)| identity != main)
            .peekable();
        let is_split = split.peek().is_some();
        let choices = saved.accounts.iter().map(|account| {
            (
                Identity::Saved(account.mid),
                ("switch-account", account.mid.get()).into(),
                account.name.as_str(),
            )
        });
        let rows =
            choices
                .chain([(Identity::Guest, "switch-guest".into(), "匿名 / 游客模式")])
                .map(|(identity, id, name)| {
                    let selected = !is_split && identity == main;
                    let profile = accounts.summary(identity);
                    let avatar = profile.and_then(|profile| profile.avatar.as_ref());
                    let membership = matches!(identity, Identity::Saved(_)).then(|| {
                        account_view::membership_label(account_view::membership_status(profile))
                    });
                    button(id)
                        .accessibility_label(
                            if selected {
                                format!("{name}，当前全部用途")
                            } else {
                                name.to_owned()
                            } + &membership
                                .as_ref()
                                .map_or_else(String::new, |label| format!("，{label}")),
                        )
                        .on_click(cx.listener(move |state, _, window, cx| {
                            state.dismiss(window, cx);
                            let result = application(cx).accounts().and_then(|store| {
                                AccountChanges::switch(store.as_ref(), None, identity, cx)
                            });
                            if let Err(error) = result {
                                window.push_notification(format!("无法切换账号：{error}"), cx);
                            }
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .w_full()
                                .min_w_0()
                                .child(div().flex_none().w(px(14. * scale)).when(
                                    selected,
                                    |check| {
                                        check.child(
                                            Icon::new(IconName::Check)
                                                .size(px(14. * scale))
                                                .text_color(rgb(palette.accent)),
                                        )
                                    },
                                ))
                                .child(account_view::avatar(avatar, px(24. * scale), palette))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(div().truncate().child(name.to_owned()))
                                        .children(membership.map(|membership| {
                                            div()
                                                .truncate()
                                                .text_xs()
                                                .text_color(rgb(palette.muted))
                                                .child(membership)
                                        })),
                                ),
                        )
                });
        menu = menu
            .child(
                div()
                    .id("account-choices")
                    .max_h(viewport.height * 0.4)
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .when(is_split, |menu| {
                menu.child(
                    div()
                        .mt_1()
                        .pt_1()
                        .pb_1()
                        .border_t_1()
                        .border_color(rgb(palette.border))
                        .child(title("当前分流状态"))
                        .children(split.map(|(purpose, identity)| {
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .px_2()
                                .py_0p5()
                                .text_xs()
                                .child(
                                    div()
                                        .flex_none()
                                        .text_color(rgb(palette.muted))
                                        .child(purpose.label()),
                                )
                                .child(div().min_w_0().truncate().child(saved.label(identity)))
                        })),
                )
            });
    } else {
        menu = menu.child(title("无法读取已保存账号"));
    }
    menu.child(
        div()
            .mt_1()
            .pt_1()
            .border_t_1()
            .border_color(rgb(palette.border))
            .child(
                action("add-account", IconName::Plus, "添加新账号…").on_click(cx.listener(
                    |state, _, window, cx| {
                        state.dismiss(window, cx);
                        account_view::open_add_account(window, cx);
                    },
                )),
            )
            .child(
                action("manage-accounts", IconName::Settings, "管理账号与用途").on_click(
                    cx.listener(|state, _, window, cx| {
                        state.dismiss(window, cx);
                        window.dispatch_action(
                            Box::new(OpenSettings::Section(Section::Accounts)),
                            cx,
                        );
                    }),
                ),
            ),
    )
}

fn nav_button(
    id: impl Into<ElementId>,
    icon: impl IntoElement,
    label: &'static str,
    selected: bool,
    sidebar_label_reveal: Option<f32>,
    scale: f32,
    palette: Palette,
) -> Button {
    let bottom = sidebar_label_reveal.is_none();
    let height = if bottom {
        BOTTOM_HEIGHT
    } else {
        SIDEBAR_BUTTON_SIZE
    };
    let content = div()
        .flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap(px(if bottom { 2. } else { 8. } * scale))
        .when(bottom, |content| content.flex_col())
        .when(!bottom, |content| {
            let inset = (SIDEBAR_BUTTON_SIZE - SIDEBAR_ICON) / 2. - SIDEBAR_BUTTON_INSET;
            content.pl(px(inset * scale))
        })
        .child(icon)
        .when(sidebar_label_reveal != Some(0.), |content| {
            content.child(
                div()
                    .text_size(px(13. * scale))
                    .line_height(px(18. * scale))
                    .whitespace_nowrap()
                    .when_some(sidebar_label_reveal, |label, reveal| {
                        label.min_w_0().overflow_hidden().opacity(reveal)
                    })
                    .child(label),
            )
        });
    Button::new(id)
        .ghost()
        .selected(selected)
        .w_full()
        .h(px(height * scale))
        .px(px(if bottom { 0. } else { SIDEBAR_BUTTON_INSET } * scale))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PageContent, PageState};
    use gpui_kit::ScrollHandle;

    #[test]
    fn only_double_clicking_the_current_home_tab_resets_its_scroll() {
        for (index, active) in HomeTab::ALL.into_iter().enumerate() {
            let scroll = ScrollHandle::new();
            let below_top = point(px(0.), px(-400.));
            scroll.set_offset(below_top);
            let route = PageState::list(Page::Home(active), scroll.clone(), PageContent::Plain);
            let other = HomeTab::ALL[(index + 1) % HomeTab::ALL.len()];
            assert!(!scroll_reselected_home_tab(&route, active, 1));
            assert!(!scroll_reselected_home_tab(&route, other, 2));
            assert_eq!(scroll.offset(), below_top);
            assert!(scroll_reselected_home_tab(&route, active, 2));
            assert_eq!(scroll.offset(), Default::default());
        }
    }
}
