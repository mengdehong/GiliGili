use gpui_kit::{
    AnyElement, BoxShadow, Context, Div, ElementId, MouseButton, MouseUpEvent, MouseMoveEvent, Pixels,
    Window,
    assets::IconName,
    base::motion::{transition, Transition},
    black,
    component::{
        Selectable, Sizable,
        button::{Button, ButtonVariants},
    },
    div, point,
    prelude::*,
    px, rgb,
};

use ui_comments::CommentsPresentation;
use ui_core::services::CurrentSettings;
use ui_core::preferences::media::{MediaChange, PlayerSidebarTab, PlayerSidebarWidth};
use ui_core::shortcuts::{Shortcut, SidebarCommand};
use ui_kit::ui::{
    self,
    player::{overlay::ExpandedSidebar, shell::TheaterDrawerMode},
    split::{HandleEdge, horizontal_split_handle, vertical_split_handle, resize_rail_available},
};

use super::{
    ContentAccess, DetailView,
    overlay::{ExpandedPlayerMode, SidebarLayout},
};

use PlayerSidebarTab::{Intro, Comments, Subtitles};
use Pane::{Tab, Episodes};

const INSET: f32 = 10.;
const SEPARATOR: f32 = 1.;
const SPLIT_MIN: f32 = 480.;
const PANE_MIN: f32 = 200.;
const SNAP_HEIGHT: f32 = 64.;
const DRAG_DISTANCE: f32 = 16.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pane {
    Tab(PlayerSidebarTab),
    Episodes,
}

impl Pane {
    fn tab(self) -> PlayerSidebarTab {
        match self {
            Tab(tab) => tab,
            Episodes => Intro,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tab(Intro) => "简介",
            Tab(Comments) => "评论",
            Tab(Subtitles) => "字幕",
            Episodes => "选集",
        }
    }
}

#[derive(Clone, Copy)]
struct Press {
    pane: Pane,
    returning: bool,
    y: Pixels,
    preview: bool,
}

impl Press {
    fn moved(self, y: Pixels, scale: f32) -> bool {
        let distance = if self.returning { self.y - y } else { y - self.y };
        distance >= px(DRAG_DISTANCE * scale)
    }
}

#[derive(Clone)]
pub(super) struct Sidebar {
    mode: TheaterDrawerMode,
    lower_tabs: smallvec::SmallVec<[Pane; 3]>,
    open: bool,
    pub(super) top: Pane,
    pub(super) lower: Option<Pane>,
    collapsed: bool,
    pub(super) episode_columns: usize,
    ratio: f32,
    press: Option<Press>,
    preview_width: Option<PlayerSidebarWidth>,
    pending_theater_restore: bool,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self {
            mode: TheaterDrawerMode::Overlay,
            lower_tabs: Default::default(),
            open: false,
            top: Tab(Intro),
            lower: None,
            collapsed: false,
            episode_columns: 1,
            ratio: 0.5,
            press: None,
            preview_width: None,
            pending_theater_restore: true,
        }
    }
}

impl Sidebar {
    pub(super) fn from_tab(tab: PlayerSidebarTab) -> Self {
        Self { top: Tab(tab), ..Self::default() }
    }

    fn visible(&self, pane: Pane) -> bool {
        self.open && (self.top == pane || self.lower == Some(pane) && !self.collapsed)
    }

    pub(super) fn episodes_detached(&self) -> bool {
        self.lower_tabs.contains(&Episodes)
    }

    fn owner(&self, pane: Pane) -> Pane {
        if pane == Episodes && !self.episodes_detached() {
            Tab(Intro)
        } else {
            pane
        }
    }

    fn select(&mut self, pane: Pane) {
        if self.lower_tabs.contains(&self.owner(pane)) {
            self.lower = Some(pane);
            self.collapsed = false;
        } else {
            self.top = pane;
        }
    }

    fn merge(&mut self) {
        self.lower_tabs.clear();
        self.lower = None;
        self.collapsed = false;
        self.press = None;
    }

    fn can_move(&self, pane: Pane, tabs: &[PlayerSidebarTab]) -> bool {
        if self.lower_tabs.contains(&pane) {
            return true;
        }
        match pane {
            Episodes => self.top == Tab(Intro),
            Tab(tab) => {
                tabs.contains(&tab)
                    && tabs
                        .iter()
                        .any(|&other| other != tab && !self.lower_tabs.contains(&Tab(other)))
            }
        }
    }

    fn move_tab(&mut self, pane: Pane, tabs: &[PlayerSidebarTab]) {
        if !self.can_move(pane, tabs) {
            return;
        }
        if self.lower_tabs.contains(&pane) {
            let target = Tab(pane.tab());
            self.lower_tabs.retain(|item| *item != pane && *item != target);
            if self
                .lower
                .is_some_and(|active| !self.lower_tabs.contains(&self.owner(active)))
            {
                self.lower = self.lower_tabs.first().copied();
            }
            self.top = target;
            if self.lower_tabs.is_empty() {
                self.merge();
            }
        } else {
            if self.owner(self.top) == pane {
                let Some(next) = tabs
                    .iter()
                    .copied()
                    .map(Tab)
                    .find(|other| *other != pane && !self.lower_tabs.contains(other))
                else {
                    return;
                };
                self.top = next;
            }
            self.lower_tabs.push(pane);
            self.select(pane);
        }
    }

    fn fit_height(&mut self, height: f32) {
        if height < SPLIT_MIN {
            self.merge();
        }
    }

    fn reconcile(&mut self, available: impl Fn(Pane) -> bool) {
        self.lower_tabs.retain(|pane| available(*pane));
        if self
            .lower
            .is_some_and(|pane| !available(pane) || !self.lower_tabs.contains(&self.owner(pane)))
        {
            self.lower = self.lower_tabs.first().copied();
        }
        if !available(self.top) || self.lower_tabs.contains(&self.owner(self.top)) {
            if let Some(top) = [Intro, Comments, Subtitles]
                .into_iter()
                .map(Tab)
                .find(|pane| available(*pane) && !self.lower_tabs.contains(pane))
            {
                self.top = top;
            } else {
                self.move_tab(Tab(Intro), &[]);
            }
        }
        if self.lower_tabs.is_empty() {
            self.collapsed = false;
        }
        if self.press.is_some_and(|press| !available(press.pane)) {
            self.press = None;
        }
    }

    fn resize(&mut self, top: f32, height: f32) {
        self.collapsed = height - top <= SNAP_HEIGHT;
        if !self.collapsed {
            self.ratio = top.clamp(PANE_MIN, height - PANE_MIN) / height;
        }
    }

    pub(super) fn request_theater_restore(&mut self) {
        self.pending_theater_restore = true;
    }

    pub(super) fn show_episodes(&mut self) {
        self.select(Episodes);
        self.open = true;
        self.pending_theater_restore = false;
    }

    pub(super) fn show_intro(&mut self) {
        self.select(Tab(Intro));
        self.open = true;
        self.pending_theater_restore = false;
    }

    pub(super) fn cancel_drag(&mut self) -> bool {
        let preview = self.press.take().is_some_and(|press| press.preview);
        self.preview_width.take().is_some() || preview
    }

    pub(super) fn close(&mut self) -> bool {
        self.cancel_drag();
        self.pending_theater_restore = false;
        std::mem::take(&mut self.open)
    }

    pub(super) fn continuation(&self) -> Self {
        Self {
            press: None,
            preview_width: None,
            pending_theater_restore: false,
            ..self.clone()
        }
    }

    fn apply_theater_restore(&mut self, saved_open: bool, saved_tab: PlayerSidebarTab, can_push: bool) {
        if !self.pending_theater_restore {
            return;
        }
        self.pending_theater_restore = false;
        self.select(Tab(saved_tab));
        self.open = saved_open && can_push;
    }
}

impl DetailView {
    pub(super) fn sidebar_palette(&self) -> ui::Palette {
        self.player_sidebar.mode.palette(self.palette)
    }

    pub(super) fn player_sidebar_width(&self, cx: &Context<Self>) -> PlayerSidebarWidth {
        self.player_sidebar
            .preview_width
            .unwrap_or_else(|| cx.global::<CurrentSettings>().0.media.player_sidebar_width)
    }

    fn preview_player_sidebar_width(
        &mut self,
        width: &Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved = cx.global::<CurrentSettings>().0.media.player_sidebar_width;
        let scale = ui::scale(window);
        let viewport = self.player_sidebar_viewport_width(window) / scale;
        if let Some(width) = width {
            let width = PlayerSidebarWidth::dragged(f32::from(*width) / scale, viewport);
            let preview = (f32::from(u16::from(width)) != saved.fits(viewport).floor()).then_some(width);
            if std::mem::replace(&mut self.player_sidebar.preview_width, preview) != preview {
                cx.notify();
            }
        } else {
            let default = PlayerSidebarWidth::default();
            if default != saved {
                cx.emit(MediaChange::PlayerSidebarWidth(default));
            }
        }
    }

    fn commit_player_sidebar_width(
        &mut self,
        event: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button == MouseButton::Left
            && let Some(width) = self.player_sidebar.preview_width.take()
        {
            cx.emit(MediaChange::PlayerSidebarWidth(width));
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(super) fn player_sidebar_open(&self) -> bool {
        self.player_sidebar.open
    }

    pub(super) fn player_sidebar_comments_visible(&self) -> bool {
        self.player_sidebar.visible(Tab(Comments))
    }

    pub(super) fn player_sidebar_intro_visible(&self) -> bool {
        self.player_sidebar.visible(Tab(Intro))
    }

    pub(super) fn player_subtitles_visible(&self) -> bool {
        self.player_sidebar.visible(Tab(Subtitles))
    }

    pub(super) fn player_sidebar_has_subtitles(&self) -> bool {
        self.player_subtitles_visible()
            || self.player_sidebar.open && self.player_sidebar.lower == Some(Tab(Subtitles))
    }

    fn player_sidebar_tabs(&self) -> smallvec::SmallVec<[PlayerSidebarTab; 3]> {
        let comments =
            self.video_comment_target().is_some() || self.detail_loading() && self.comments_enabled();
        [
            Some(Intro),
            comments.then_some(Comments),
            self.captions_available().then_some(Subtitles),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    pub(super) fn player_sidebar_available(&self) -> bool {
        !self.media.audio_only
    }

    pub(super) fn player_sidebar_toggle_available(&self, window: &Window) -> bool {
        self.expanded_player_mode(window).is_some()
            && !window.is_fullscreen_transitioning()
            && !self.controls_locked(window)
            && self.player_sidebar_available()
    }

    pub(super) fn player_sidebar_button(&self, window: &Window, cx: &Context<Self>) -> Option<Button> {
        if !self.player_sidebar_toggle_available(window) {
            return None;
        }
        let open = self.player_sidebar_open();
        Some(
            self.control_icon(
                "player-sidebar-toggle",
                "panel-right",
                if open { "收起侧栏" } else { "显示侧栏" },
                Some(Shortcut::PlayerSidebar),
                cx,
            )
            .selected(open)
            .aria_expanded(open)
            .on_click(cx.listener(|view, _, window, cx| view.toggle_player_sidebar(window, cx))),
        )
    }

    pub(super) fn toggle_player_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.player_sidebar_toggle_available(window) && !self.close_player_sidebar(window, cx) {
            self.open_player_sidebar(window, cx);
        }
    }

    pub(super) fn player_episodes_visible(&self) -> bool {
        self.player_sidebar.visible(Episodes)
    }

    fn reveal_sidebar_episode(&mut self) {
        if let Some(season) = self.mode.season_mut() {
            season.shown_section = season.section;
        }
        self.reveal_playing_episode(None);
    }

    pub(super) fn open_player_episodes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.player_sidebar.show_episodes();
        self.reveal_sidebar_episode();
        self.open_player_sidebar(window, cx);
        if self.player_sidebar.top == Episodes && self.is_theater(window) {
            cx.emit(MediaChange::TheaterSidebarTab(Intro));
        }
    }

    pub(super) fn open_player_sidebar_intro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_open = self.player_sidebar_open();
        let tab_changed = self.player_sidebar.top != Tab(Intro);
        self.player_sidebar.show_intro();
        if !was_open {
            self.cancel_player_input(cx);
            self.close_control_panel();
            self.sync_player_sidebar(self.expanded_player_mode(window), window, cx);
            self.show_controls(window, cx);
            if self.is_theater(window) {
                cx.emit(MediaChange::TheaterSidebarOpen(true));
            }
        }
        if tab_changed && self.player_sidebar.top == Tab(Intro) && self.is_theater(window) {
            cx.emit(MediaChange::TheaterSidebarTab(PlayerSidebarTab::Intro));
        }
        cx.notify();
    }

    fn open_player_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_player_input(cx);
        self.close_control_panel();
        if self.tools.panel_open() {
            self.dismiss_video_panel(window, cx);
        }
        self.player_sidebar.open = true;
        self.player_sidebar.pending_theater_restore = false;
        self.sync_player_sidebar(self.expanded_player_mode(window), window, cx);
        self.focus_player_sidebar(window, cx);
        self.show_controls(window, cx);
        if self.is_theater(window) {
            cx.emit(MediaChange::TheaterSidebarOpen(true));
        }
        cx.notify();
    }

    pub(super) fn focus_player_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.player_sidebar.top == Tab(Comments)
            && let Some(comments) = self.video_comments(ContentAccess::Requested, window, cx)
        {
            let focus = comments.read(cx).keyboard_focus().clone();
            window.focus(&focus, cx);
        } else {
            window.focus(&self.player_sidebar_focus, cx);
        }
    }

    pub(super) fn close_player_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.player_sidebar.close() {
            return false;
        }
        if self.tools.panel_open() {
            self.dismiss_video_panel(window, cx);
        }
        if self.is_theater(window) {
            cx.emit(MediaChange::TheaterSidebarOpen(false));
        }
        window.focus(&self.focus, cx);
        self.show_controls(window, cx);
        cx.notify();
        true
    }

    pub(super) fn sync_player_sidebar(
        &mut self,
        mode: Option<ExpandedPlayerMode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if mode.is_none() || self.controls_locked(window) || !self.player_sidebar_available() {
            self.player_sidebar.cancel_drag();
            if std::mem::take(&mut self.player_sidebar.open) {
                if self.layout.is_theater() {
                    self.player_sidebar.request_theater_restore();
                }
                window.focus(&self.focus, cx);
            }
            return;
        }
        if mode == Some(ExpandedPlayerMode::Theater)
            && self.player_sidebar.pending_theater_restore
            && self.content_width > 0.
        {
            let media = &cx.global::<CurrentSettings>().0.media;
            let can_push = ExpandedSidebar::can_push_theater(self.content_width, ui::scale(window));
            self.player_sidebar.apply_theater_restore(
                media.theater_sidebar_open,
                media.theater_sidebar_tab,
                can_push,
            );
        }
        if !self.player_sidebar_open() {
            return;
        }
        let loading = self.detail_loading();
        let subtitles_pending = self.captions_loading() || self.playback.is_resolving();
        let episodes = self.player_sidebar_episode_tab().is_some();
        let top = self.player_sidebar.top;
        let tabs = self.player_sidebar_tabs();
        self.player_sidebar.reconcile(|pane| {
            loading
                || match pane {
                    Tab(Subtitles) if subtitles_pending => true,
                    Tab(tab) => tabs.contains(&tab),
                    Episodes => episodes,
                }
        });
        if top != self.player_sidebar.top {
            window.focus(&self.player_sidebar_focus, cx);
        }
    }

    pub(super) fn player_sidebar_content(
        &mut self,
        pane: Pane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let content = match pane {
            Tab(Intro) => Some(self.player_sidebar_intro(window, cx).into_any_element()),
            Episodes => self.player_sidebar_episode_tab().and_then(|(tab, _)| {
                self.player_episode_list(
                    tab,
                    super::episodes::EpisodeListLayout::PlayerSidebar(
                        self.player_sidebar.episode_columns,
                    ),
                    cx,
                )
            }),
            Tab(Subtitles) => {
                self.prepare_subtitle_list(window, cx);
                Some(self.subtitle_list(None, None, cx).into_any_element())
            }
            Tab(Comments) => None,
        };
        div().size_full().min_h_0().flex().flex_col().child(
            content.unwrap_or_else(|| {
                ui::notice(self.sidebar_palette(), "加载中…", None).into_any_element()
            }),
        )
    }

    pub(super) fn split_source(&self, pane: Pane, header: Div, cx: &Context<Self>) -> Div {
        header.capture_any_mouse_down(cx.listener(
            move |view, event: &gpui_kit::MouseDownEvent, _, _| {
                if event.button == MouseButton::Left
                    && view.player_sidebar.can_move(pane, &view.player_sidebar_tabs())
                {
                    view.player_sidebar.press = Some(Press {
                        pane,
                        returning: view.player_sidebar.lower_tabs.contains(&pane),
                        y: event.position.y,
                        preview: false,
                    });
                }
            },
        ))
    }

    fn preview_split(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(press) = self.player_sidebar.press else {
            return;
        };
        let preview = event.pressed_button == Some(MouseButton::Left)
            && press.moved(event.position.y, ui::scale(window))
            && self.player_sidebar.can_move(press.pane, &self.player_sidebar_tabs());
        if press.preview != preview {
            self.player_sidebar.press = Some(Press { preview, ..press });
            cx.notify();
        }
    }

    fn finish_split(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some(press) = self.player_sidebar.press.take() else {
            return;
        };
        if press.preview {
            if press.moved(event.position.y, ui::scale(window)) {
                self.player_sidebar.move_tab(press.pane, &self.player_sidebar_tabs());
                if press.pane == Episodes && !press.returning {
                    self.reveal_sidebar_episode();
                }
                self.focus_player_sidebar(window, cx);
                cx.stop_propagation();
            }
            cx.notify();
        }
    }

    fn lower_preview(&self, pane: Pane, cx: &Context<Self>) -> String {
        match pane {
            Tab(Intro) => self.playback_title(),
            Tab(Comments) => self
                .video_comment_count(cx)
                .map(|n| format!("共 {} 条评论", ui::abbreviated_count(n)))
                .unwrap_or_default(),
            Tab(Subtitles) => self.subtitle_preview().unwrap_or("暂无台词").to_owned(),
            Episodes => self.episode_summary().unwrap_or_default(),
        }
    }

    fn sidebar_tabs_row(
        &self,
        lower: bool,
        selected: Pane,
        count: Option<u64>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = self.sidebar_palette();
        let tabs = if lower {
            self.player_sidebar.lower_tabs.clone()
        } else {
            let mut tabs = self.player_sidebar_tabs();
            if !tabs.contains(&selected.tab()) {
                tabs.push(selected.tab());
            }
            tabs.into_iter()
                .map(Tab)
                .filter(|pane| !self.player_sidebar.lower_tabs.contains(pane))
                .collect()
        };
        div()
            .id(if lower {
                "lower-sidebar-tabs"
            } else {
                "player-sidebar-tabs"
            })
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_1()
            .overflow_x_scroll()
            .children(tabs.into_iter().map(|pane| {
                let tip = (pane == Tab(Comments))
                    .then_some(count)
                    .flatten()
                    .map(|count| format!("评论 · {} 条", ui::grouped_count(count)));
                let id = match pane {
                    Tab(tab) => ElementId::from(("player-sidebar-tab", tab as usize)),
                    Episodes => "lower-episodes-tab".into(),
                };
                let chip =
                    ui::chip(id, pane.label(), self.player_sidebar.owner(selected) == pane, palette)
                        .flex_none()
                        .when_some(tip, |chip, tip| chip.tooltip(tip))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.player_sidebar.select(pane);
                            if pane == Tab(Subtitles) {
                                window.focus(&view.player_sidebar_focus, cx);
                            }
                            if !lower && view.is_theater(window) {
                                cx.emit(MediaChange::TheaterSidebarTab(pane.tab()));
                            }
                            cx.notify();
                        }));
                self.split_source(pane, div().flex_none().child(chip), cx)
            }))
    }

    fn episode_navigation(&self, columns: usize, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .when(!self.player_sidebar.episodes_detached(), |header| {
                header.child(
                    ui::page::icon_button("back-to-intro", IconName::ArrowLeft, "返回简介").on_click(
                        cx.listener(|view, _, window, cx| view.open_player_sidebar_intro(window, cx)),
                    ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .child(self.episode_summary().unwrap_or_default()),
            )
            .child(self.episode_tools(columns, cx))
    }

    fn episode_tools(&self, columns: usize, cx: &Context<Self>) -> Div {
        let grid = self.player_sidebar.episode_columns > 1;
        let (icon, label) = if grid {
            (IconName::Menu, "列表视图")
        } else {
            (IconName::LayoutDashboard, "网格视图")
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .flex_none()
            .child(
                ui::player::sidebar_tool_button("reveal-current", "list-video", "定位当前集").on_click(
                    cx.listener(|view, _, _, cx| {
                        view.reveal_sidebar_episode();
                        cx.notify();
                    }),
                ),
            )
            .child(ui::page::icon_button("episode-layout", icon, label).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.player_sidebar.episode_columns = if grid { 1 } else { columns };
                    view.reveal_playing_episode(None);
                    cx.notify();
                },
            )))
    }

    pub(super) fn render_player_sidebar(
        &mut self,
        layout: SidebarLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scale = ui::scale(window);
        let height = (layout.height - layout.bottom_inset() - 2. * INSET) / scale;
        self.player_sidebar.fit_height(height);
        self.player_sidebar.mode = layout.geometry.mode;
        let selected = self.player_sidebar.top;
        let palette = self.sidebar_palette();
        let resizable = self.player_sidebar_open()
            && PlayerSidebarWidth::can_resize(
                self.player_sidebar_viewport_width(window) / ui::scale(window),
            )
            && resize_rail_available(window, cx);
        let resize = resizable.then(|| {
            horizontal_split_handle(
                "player-sidebar-width",
                px(layout.width),
                HandleEdge::Leading,
                palette,
                window,
                cx,
                Self::preview_player_sidebar_width,
            )
        });
        let viewport_width = (layout.width - INSET - SEPARATOR).max(1.);
        let columns = (((viewport_width - INSET) / scale / 56.).floor() as usize).max(2);
        if self.player_sidebar.episode_columns > 1 && self.player_sidebar.episode_columns != columns {
            self.player_sidebar.episode_columns = columns;
            if self.player_episodes_visible() {
                self.reveal_playing_episode(None);
            }
        }
        let comments = if self.player_sidebar_comments_visible() {
            self.video_comments(ContentAccess::Requested, window, cx)
        } else {
            None
        };
        if let Some(comments) = &comments {
            comments.update(cx, |comments, cx| {
                comments.set_presentation(CommentsPresentation::PlayerSidebar, cx);
                comments.set_layout(viewport_width, palette, &self.comment_prefs, self.interactions, cx);
            });
        }
        let count = self.video_comment_count(cx);
        let split = self.player_sidebar.lower;
        let collapsed = self.player_sidebar.collapsed;
        let top_height = if split.is_some() {
            (height * self.player_sidebar.ratio).clamp(PANE_MIN, height - PANE_MIN)
        } else {
            height
        };
        let inset = |row: Div| row.ml(px(INSET + SEPARATOR)).mr(px(INSET));
        let tabs = inset(ui::player::sidebar_tabs(palette))
            .flex_nowrap()
            .child(self.sidebar_tabs_row(false, selected, count, cx))
            .child(
                ui::page::icon_button("player-sidebar-close", IconName::X, "收起侧栏")
                    .flex_none()
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.close_player_sidebar(window, cx);
                    })),
            );
        let body = |pane, panel: &ui_kit::ui::player::CachedPanel<Self>| {
            let content = if pane == Tab(Comments) {
                comments
                    .clone()
                    .map(|comments| {
                        comments
                            .cached(gpui_kit::StyleRefinement::default().size_full().min_h_0())
                            .into_any_element()
                    })
                    .unwrap_or_else(|| ui::notice(palette, "加载中…", None).into_any_element())
            } else {
                panel.element().into_any_element()
            };
            div()
                .min_h_0()
                .flex_1()
                .overflow_hidden()
                .ml(px(INSET + SEPARATOR))
                .when(pane == Episodes, |body| body.mr(px(INSET)))
                .child(content)
        };
        let upper = div()
            .relative()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(tabs)
            .when(selected == Episodes, |upper| {
                upper.child(inset(self.episode_navigation(columns, cx)))
            })
            .child(body(selected, &self.player_sidebar_panel));
        let upper = if split.is_some() && !collapsed {
            upper.h(px(top_height * scale)).flex_none().child(vertical_split_handle(
                "player-sidebar-split",
                px(top_height * scale),
                palette,
                window,
                cx,
                move |view, top, window, cx| {
                    let top = top.map_or(height / 2., |value| f32::from(value) / ui::scale(window));
                    view.player_sidebar.resize(top, height);
                    cx.notify();
                },
            ))
        } else {
            upper.flex_1()
        };
        if split == Some(Tab(Subtitles)) && collapsed {
            self.prepare_subtitle_list(window, cx);
        }
        let lower = split.map(|pane| {
            let label = if collapsed { "展开下区" } else { "折叠下区" };
            let toggle =
                |view: &mut Self, _: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                    view.player_sidebar.collapsed = !view.player_sidebar.collapsed;
                    cx.notify();
                };
            let header = div()
                .h(ui::rem(28.))
                .flex()
                .items_center()
                .gap_1()
                .flex_none()
                .when_else(
                    collapsed,
                    |header| {
                        header.child(
                            div()
                                .id("lower-title")
                                .h_full()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .cursor_pointer()
                                .on_click(cx.listener(toggle))
                                .child(div().flex_none().text_sm().child(pane.label()))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(palette.muted))
                                        .child(self.lower_preview(pane, cx)),
                                ),
                        )
                    },
                    |header| header.child(self.sidebar_tabs_row(true, pane, count, cx)),
                )
                .child(
                    Button::new("lower-toggle")
                        .ghost()
                        .small()
                        .w(ui::rem(28.))
                        .px_0()
                        .accessibility_label(label)
                        .tooltip(label)
                        .child(ui::icons::rotating_chevron("lower-toggle-chevron", collapsed, px(16.)))
                        .on_click(cx.listener(toggle)),
                )
                .child(ui::page::icon_button("lower-close", IconName::X, "关闭下区").on_click(
                    cx.listener(|view, _, window, cx| {
                        view.player_sidebar.merge();
                        view.focus_player_sidebar(window, cx);
                        cx.notify();
                    }),
                ));
            div()
                .flex()
                .flex_col()
                .min_h_0()
                .gap_1()
                .when(collapsed, |lower| {
                    lower.flex_none().border_t_1().border_color(palette.panel_border())
                })
                .child(inset(header))
                .when(!collapsed, |lower| {
                    lower
                        .flex_1()
                        .when(pane == Episodes, |lower| {
                            lower.child(inset(self.episode_navigation(columns, cx)))
                        })
                        .child(body(pane, &self.lower_sidebar_panel))
                })
        });
        let target = match self.player_sidebar.press.filter(|press| press.preview) {
            Some(press) if press.returning => -1_f32,
            Some(_) => 1.,
            None => 0.,
        };
        let preview = transition(
            (ElementId::View(cx.entity_id()), "split-preview"),
            target,
            Transition::new(ui::motion::MENU),
            window,
            cx,
        );
        layout.geometry.mode.scope(
            div()
                .id("player-sidebar")
                .track_focus(&self.player_sidebar_focus)
                .when(!self.player_window.in_pip(), |sidebar| {
                    sidebar.on_any_mouse_down(ui_kit::ui::player::input::keep_player_focus_on_pointer(
                        self.focus.clone(),
                    ))
                })
                .when(self.player_subtitles_visible(), |sidebar| {
                    sidebar.key_context("RightSidebar PlayerLists").on_action(cx.listener(
                        |view, command: &SidebarCommand, window, cx| {
                            if view.sidebar_command_available(*command, window, cx) {
                                view.keyboard_subtitle_action(*command, window, cx);
                            } else {
                                cx.propagate();
                            }
                        },
                    ))
                })
                .absolute()
                .top_0()
                .bottom(px(layout.bottom_inset()))
                .right(layout.right())
                .w(px(layout.width))
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .py(px(INSET))
                .bg(layout.geometry.mode.background(self.palette))
                .when(!layout.pushes_stage(), |drawer| {
                    drawer.shadow(vec![BoxShadow {
                        color: black().opacity(0.25),
                        offset: point(px(-3.), px(0.)),
                        blur_radius: px(8.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                })
                .text_color(rgb(palette.ink))
                .overflow_hidden()
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .capture_any_mouse_up(cx.listener(Self::commit_player_sidebar_width))
                .on_mouse_up_out(MouseButton::Left, cx.listener(Self::commit_player_sidebar_width))
                .when(height >= SPLIT_MIN, |sidebar| {
                    sidebar
                        .on_mouse_move(cx.listener(Self::preview_split))
                        .capture_any_mouse_up(cx.listener(Self::finish_split))
                })
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|view, _, _, cx| {
                        if view.player_sidebar.press.take().is_some_and(|press| press.preview) {
                            cx.notify();
                        }
                    }),
                )
                .child(upper)
                .children(lower)
                .when(preview != 0., |sidebar| {
                    sidebar.child(
                        div()
                            .absolute()
                            .left_2()
                            .right_2()
                            .when_else(
                                preview < 0.,
                                |preview| preview.top_2(),
                                |preview| preview.bottom_2(),
                            )
                            .h(px(scale
                                * if split.is_none() || collapsed {
                                    height * 0.5
                                } else if preview < 0. {
                                    top_height
                                } else {
                                    height - top_height
                                }))
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(palette.accent).opacity(0.6))
                            .bg(palette.accent_fill(0.12))
                            .opacity(preview.abs()),
                    )
                })
                .children(resize)
                .when(!resizable, |sidebar| {
                    sidebar.child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .w(px(SEPARATOR))
                            .bg(palette.panel_border()),
                    )
                }),
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_press_requires_downward_motion_at_the_current_scale() {
        let press = Press {
            pane: Tab(Comments),
            returning: false,
            y: px(40.),
            preview: false,
        };
        assert!(!press.moved(px(0.), 1.));
        assert!(!press.moved(px(43.), 1.));
        assert!(!press.moved(px(63.), 1.5));
        assert!(press.moved(px(64.), 1.5));
        let returning = Press { returning: true, ..press };
        assert!(!returning.moved(px(64.), 1.5));
        assert!(!returning.moved(px(17.), 1.5));
        assert!(returning.moved(px(16.), 1.5));
    }

    #[test]
    fn moving_tabs_preserves_one_upper_tab_and_returns_the_last_lower_tab() {
        let mut sidebar = Sidebar::default();
        let tabs = [Intro, Comments, Subtitles];
        sidebar.show_intro();
        sidebar.move_tab(Tab(Comments), &tabs);
        sidebar.move_tab(Tab(Subtitles), &tabs);
        assert_eq!(&sidebar.lower_tabs[..], &[Tab(Comments), Tab(Subtitles)]);
        sidebar.move_tab(Tab(Intro), &tabs);
        assert_eq!(sidebar.top, Tab(Intro));
        assert_eq!(sidebar.lower, Some(Tab(Subtitles)));
        sidebar.select(Tab(Comments));
        assert!(sidebar.visible(Tab(Comments)));
        assert!(!sidebar.visible(Tab(Subtitles)));
        sidebar.move_tab(Tab(Comments), &tabs);
        assert_eq!(sidebar.top, Tab(Comments));
        assert_eq!(sidebar.lower, Some(Tab(Subtitles)));
        sidebar.move_tab(Tab(Subtitles), &tabs);
        assert_eq!(sidebar.top, Tab(Subtitles));
        assert!(sidebar.lower.is_none() && sidebar.lower_tabs.is_empty());
    }

    #[test]
    fn detached_episodes_stay_out_of_intro_until_merged() {
        let mut sidebar = Sidebar::default();
        sidebar.show_intro();
        sidebar.move_tab(Episodes, &[Intro]);
        sidebar.move_tab(Tab(Comments), &[Intro, Comments]);
        assert!(sidebar.episodes_detached());
        sidebar.show_episodes();
        assert_eq!(sidebar.lower, Some(Episodes));
        assert_eq!(sidebar.top, Tab(Intro));
        sidebar.merge();
        assert!(!sidebar.episodes_detached());
        assert!(sidebar.lower_tabs.is_empty());
    }

    #[test]
    fn returning_episodes_brings_their_intro_card_back_to_the_top() {
        let mut sidebar = Sidebar::default();
        let tabs = [Intro, Comments, Subtitles];
        sidebar.move_tab(Episodes, &tabs);
        sidebar.move_tab(Tab(Intro), &tabs);
        sidebar.move_tab(Episodes, &tabs);
        assert_eq!(sidebar.top, Tab(Intro));
        assert!(sidebar.lower_tabs.is_empty());
        assert!(sidebar.lower.is_none());
    }

    #[test]
    fn unavailable_selection_falls_back_within_its_group() {
        let mut sidebar = Sidebar::default();
        let tabs = [Intro, Comments, Subtitles];
        sidebar.move_tab(Tab(Comments), &tabs);
        sidebar.move_tab(Tab(Subtitles), &tabs);
        sidebar.reconcile(|pane| pane != Tab(Subtitles));
        assert_eq!(sidebar.lower, Some(Tab(Comments)));
        assert_eq!(&sidebar.lower_tabs[..], &[Tab(Comments)]);
        sidebar.merge();
        sidebar.move_tab(Tab(Intro), &tabs);
        sidebar.reconcile(|pane| pane != Tab(Comments));
        assert_eq!(sidebar.top, Tab(Subtitles));
        assert_eq!(sidebar.lower, Some(Tab(Intro)));
    }

    #[test]
    fn resizing_snaps_to_a_preview_and_short_windows_merge() {
        let mut sidebar = Sidebar::default();
        sidebar.show_intro();
        sidebar.move_tab(Episodes, &[Intro]);
        sidebar.resize(350., 600.);
        let ratio = sidebar.ratio;
        sidebar.resize(536., 600.);
        assert!(sidebar.collapsed);
        assert!(!sidebar.visible(Episodes));
        assert_eq!(sidebar.ratio, ratio);
        sidebar.fit_height(480.);
        assert_eq!(sidebar.lower, Some(Episodes));
        sidebar.fit_height(479.);
        assert_eq!(sidebar.lower, None);
        assert!(sidebar.visible(Tab(Intro)));
    }

    #[test]
    fn continuation_preserves_open_state_and_removes_only_unavailable_modules() {
        let mut sidebar = Sidebar::from_tab(PlayerSidebarTab::Intro);
        sidebar.show_episodes();
        let continued = sidebar.continuation();
        assert!(continued.open);
        assert_eq!(continued.top, Episodes);
        assert!(!continued.pending_theater_restore);

        let mut sidebar = Sidebar::default();
        sidebar.show_episodes();
        sidebar.move_tab(Tab(Subtitles), &[Intro, Comments, Subtitles]);
        let mut next = sidebar.continuation();
        next.reconcile(|pane| pane != Tab(Subtitles));
        assert!(next.visible(Episodes));
        assert_eq!(next.lower, None);
        next.move_tab(Tab(Intro), &[Intro, Comments]);
        next.reconcile(|pane| pane == Tab(Intro));
        assert!(next.visible(Tab(Intro)));
        assert_eq!(next.lower, None);
    }

    #[test]
    fn theater_restore_opens_saved_tab_only_when_viewport_can_push() {
        let mut narrow = Sidebar::from_tab(PlayerSidebarTab::Intro);
        narrow.apply_theater_restore(true, PlayerSidebarTab::Comments, false);
        assert!(!narrow.open);
        assert_eq!(narrow.top, Tab(Comments));
        assert!(!narrow.pending_theater_restore);

        let mut wide = Sidebar::from_tab(PlayerSidebarTab::Intro);
        wide.apply_theater_restore(true, PlayerSidebarTab::Comments, true);
        assert!(wide.open);
        assert_eq!(wide.top, Tab(Comments));

        let mut closed_pref = Sidebar::from_tab(PlayerSidebarTab::Intro);
        closed_pref.apply_theater_restore(false, PlayerSidebarTab::Comments, true);
        assert!(!closed_pref.open);
        assert_eq!(closed_pref.top, Tab(Comments));
    }

    #[test]
    fn theater_restore_rearms_after_close_and_preserves_split_tabs() {
        let mut single = Sidebar::from_tab(PlayerSidebarTab::Comments);
        single.apply_theater_restore(true, PlayerSidebarTab::Comments, true);
        assert!(single.open);
        assert!(single.close());
        assert!(!single.open);
        single.request_theater_restore();
        single.apply_theater_restore(true, PlayerSidebarTab::Comments, true);
        assert!(single.open);
        assert_eq!(single.top, Tab(Comments));

        let mut sidebar = Sidebar::from_tab(PlayerSidebarTab::Intro);
        sidebar.apply_theater_restore(true, PlayerSidebarTab::Intro, true);
        sidebar.move_tab(Tab(Comments), &[Intro, Comments, Subtitles]);
        assert!(sidebar.open);
        assert_eq!(sidebar.top, Tab(Intro));
        assert_eq!(sidebar.lower, Some(Tab(Comments)));

        assert!(sidebar.close());
        assert!(!sidebar.open);

        sidebar.request_theater_restore();
        sidebar.apply_theater_restore(true, PlayerSidebarTab::Intro, true);
        assert!(sidebar.open);
        assert_eq!(sidebar.top, Tab(Intro));
        assert_eq!(sidebar.lower, Some(Tab(Comments)));
    }
}
