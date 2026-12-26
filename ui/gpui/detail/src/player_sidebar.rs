use gpui_kit::{
    AnyElement, BoxShadow, Context, MouseButton, MouseUpEvent, Pixels, Window,
    assets::IconName,
    black,
    component::{Selectable, button::Button},
    div, point,
    prelude::*,
    px, rgb, rgba,
};

use ui_core::snapshot::Load;
use ui_core::services::CurrentSettings;
use ui_comments::CommentsPresentation;
use ui_core::preferences::media::{MediaChange, PlayerSidebarTab, PlayerSidebarWidth};
use ui_core::shortcuts::{Shortcut, SidebarCommand};
use ui_kit::ui::{
    self,
    player::overlay::ExpandedSidebar,
    split::{HandleEdge, horizontal_split_handle, resize_rail_available},
    theme::PlayerTheme,
};

use super::{
    ContentAccess, DetailView,
    overlay::{ExpandedPlayerMode, FULLSCREEN_SURFACE, SidebarLayout},
};

const INSET: f32 = 10.;
const SEPARATOR: f32 = 1.;

fn tab_id(tab: PlayerSidebarTab) -> &'static str {
    match tab {
        PlayerSidebarTab::Intro => "player-sidebar-intro",
        PlayerSidebarTab::Comments => "player-sidebar-comments",
        PlayerSidebarTab::Episodes => "player-sidebar-episodes",
        PlayerSidebarTab::Subtitles => "player-sidebar-subtitles",
    }
}

#[derive(Clone, Copy)]
pub(super) struct Sidebar {
    open: bool,
    tab: PlayerSidebarTab,
    preview_width: Option<PlayerSidebarWidth>,
    pending_theater_restore: bool,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self {
            open: false,
            tab: PlayerSidebarTab::Intro,
            preview_width: None,
            pending_theater_restore: true,
        }
    }
}

impl Sidebar {
    pub(super) fn from_tab(tab: PlayerSidebarTab) -> Self {
        Self { tab, ..Self::default() }
    }

    pub(super) fn request_theater_restore(&mut self) {
        self.pending_theater_restore = true;
    }

    pub(super) fn show_episodes(&mut self) {
        self.tab = PlayerSidebarTab::Episodes;
        self.open = true;
        self.pending_theater_restore = false;
    }

    pub(super) fn show_intro(&mut self) {
        self.tab = PlayerSidebarTab::Intro;
        self.open = true;
        self.pending_theater_restore = false;
    }

    pub(super) fn close(&mut self) -> bool {
        self.preview_width = None;
        self.pending_theater_restore = false;
        std::mem::take(&mut self.open)
    }

    pub(super) fn continuation(self) -> Self {
        Self {
            preview_width: None,
            pending_theater_restore: false,
            ..self
        }
    }

    fn apply_theater_restore(&mut self, saved_open: bool, saved_tab: PlayerSidebarTab, can_push: bool) {
        if !self.pending_theater_restore {
            return;
        }
        self.pending_theater_restore = false;
        self.tab = saved_tab;
        self.open = saved_open && can_push;
    }
}

impl DetailView {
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

    pub(super) fn player_sidebar_shows_comments(&self) -> bool {
        self.player_sidebar.tab == PlayerSidebarTab::Comments
    }

    pub(super) fn player_sidebar_comments_visible(&self) -> bool {
        self.player_sidebar_open() && self.player_sidebar_shows_comments()
    }

    pub(super) fn player_sidebar_intro_visible(&self) -> bool {
        self.player_sidebar_open() && self.player_sidebar.tab == PlayerSidebarTab::Intro
    }

    pub(super) fn player_subtitles_visible(&self) -> bool {
        self.player_sidebar_open() && self.player_sidebar.tab == PlayerSidebarTab::Subtitles
    }

    fn player_sidebar_tabs(&self) -> [(PlayerSidebarTab, bool); 4] {
        let comments = self.video_comment_target().is_some()
            || matches!(self.detail, Load::Loading) && self.comments_enabled();
        [
            (PlayerSidebarTab::Intro, true),
            (PlayerSidebarTab::Comments, comments),
            (PlayerSidebarTab::Episodes, self.player_sidebar_episode_tab().is_some()),
            (PlayerSidebarTab::Subtitles, self.captions_available()),
        ]
    }

    pub(super) fn player_sidebar_available(&self) -> bool {
        !self.media.audio_only && self.player_sidebar_tabs().into_iter().any(|(_, available)| available)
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
        self.player_sidebar.open && self.player_sidebar.tab == PlayerSidebarTab::Episodes
    }

    pub(super) fn open_player_episodes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal_playing_episode(None);
        self.player_sidebar.show_episodes();
        self.open_player_sidebar(window, cx);
        if self.is_theater(window) {
            cx.emit(MediaChange::TheaterSidebarTab(PlayerSidebarTab::Episodes));
        }
    }

    pub(super) fn open_player_sidebar_intro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_open = self.player_sidebar_open();
        let tab_changed = self.player_sidebar.tab != PlayerSidebarTab::Intro;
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
        if tab_changed && self.is_theater(window) {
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
        if self.player_sidebar_comments_visible()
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
            self.player_sidebar.preview_width = None;
            if std::mem::take(&mut self.player_sidebar.open) {
                window.focus(&self.focus, cx);
            }
            return;
        }
        if !window.is_window_active() {
            self.player_sidebar.preview_width = None;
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
        if !self.player_sidebar_open() || matches!(self.detail, Load::Loading) {
            return;
        }
        let tabs = self.player_sidebar_tabs();
        if !tabs
            .into_iter()
            .any(|(tab, available)| available && tab == self.player_sidebar.tab)
            && let Some((tab, _)) = tabs.into_iter().find(|(_, available)| *available)
        {
            self.player_sidebar.tab = tab;
            window.focus(&self.player_sidebar_focus, cx);
        }
    }

    pub(super) fn player_sidebar_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let content = match self.player_sidebar.tab {
            PlayerSidebarTab::Intro => Some(self.player_sidebar_intro(window, cx).into_any_element()),
            PlayerSidebarTab::Episodes => self.player_sidebar_episode_tab().and_then(|(tab, _)| {
                self.player_episode_list(tab, super::episodes::EpisodeListLayout::PlayerSidebar, cx)
            }),
            PlayerSidebarTab::Subtitles => {
                self.prepare_subtitle_list(window, cx);
                Some(self.subtitle_list(None, None, cx).into_any_element())
            }
            PlayerSidebarTab::Comments => None,
        };
        div().size_full().min_h_0().flex().flex_col().child(
            content.unwrap_or_else(|| {
                ui::notice(self.palette.player(), "加载中…", None).into_any_element()
            }),
        )
    }

    pub(super) fn render_player_sidebar(
        &mut self,
        layout: SidebarLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self.player_sidebar.tab;
        let palette = self.palette.player();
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
        let content_width = (layout.width - 2. * INSET - SEPARATOR).max(1.);
        let comments = if self.player_sidebar_shows_comments() {
            self.video_comments(ContentAccess::Requested, window, cx)
        } else {
            None
        };
        if let Some(comments) = &comments {
            comments.update(cx, |comments, cx| {
                comments.set_presentation(CommentsPresentation::PlayerSidebar, cx);
                comments.set_layout(content_width, palette, &self.comment_prefs, self.interactions, cx);
            });
        }
        let count = self.video_comment_count(cx);
        let episode_tab = self.player_sidebar_episode_tab();
        let tabs = ui::player::sidebar_tabs(palette)
            .flex_nowrap()
            .child(
                div()
                    .id("player-sidebar-tabs")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_1()
                    .overflow_x_scroll()
                    .children(self.player_sidebar_tabs().into_iter().filter_map(|(tab, available)| {
                        if !available && tab != selected {
                            return None;
                        }
                        let label = match tab {
                            PlayerSidebarTab::Intro => "简介",
                            PlayerSidebarTab::Comments => "评论",
                            PlayerSidebarTab::Subtitles => "字幕",
                            PlayerSidebarTab::Episodes => {
                                episode_tab.map_or("选集", |(_, label)| label)
                            }
                        };
                        let tooltip = (tab == PlayerSidebarTab::Comments)
                            .then_some(count)
                            .flatten()
                            .map(|count| format!("评论 · {} 条", ui::grouped_count(count)));
                        Some(
                            ui::chip(tab_id(tab), label, tab == selected, palette)
                                .flex_none()
                                .when_some(tooltip, |chip, tip| chip.tooltip(tip))
                                .on_click(cx.listener(
                                    move |view, event: &gpui_kit::ClickEvent, window, cx| {
                                        view.player_sidebar.tab = tab;
                                        if tab == PlayerSidebarTab::Subtitles
                                            && (!matches!(event, gpui_kit::ClickEvent::Mouse(_))
                                                || view
                                                    .player_sidebar_focus
                                                    .contains_focused(window, cx))
                                        {
                                            window.focus(&view.player_sidebar_focus, cx);
                                        }
                                        if view.is_theater(window) {
                                            cx.emit(MediaChange::TheaterSidebarTab(tab));
                                        }
                                        cx.notify();
                                    },
                                )),
                        )
                    })),
            )
            .child(
                ui::page::icon_button("player-sidebar-close", IconName::X, "收起侧栏")
                    .flex_none()
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.close_player_sidebar(window, cx);
                    })),
            );
        let body = match selected {
            PlayerSidebarTab::Comments => comments
                .map(|comments| {
                    comments
                        .cached(gpui_kit::StyleRefinement::default().min_h_0().flex_1().w_full())
                        .into_any_element()
                })
                .unwrap_or_else(|| ui::notice(palette, "加载中…", None).into_any_element()),
            PlayerSidebarTab::Intro | PlayerSidebarTab::Episodes | PlayerSidebarTab::Subtitles => div()
                .flex_1()
                .min_h_0()
                .child(self.player_sidebar_panel.element())
                .into_any_element(),
        };
        PlayerTheme::sidebar_scope(
            div()
                .id("player-sidebar")
                .track_focus(&self.player_sidebar_focus)
                .when(!self.player_window.in_pip(), |sidebar| {
                    sidebar.on_any_mouse_down(ui_kit::ui::player::input::keep_player_focus_on_pointer(
                        self.focus.clone(),
                    ))
                })
                .when(selected == PlayerSidebarTab::Subtitles, |sidebar| {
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
                .p(px(INSET))
                .pl(px(INSET + SEPARATOR))
                .bg(rgba(FULLSCREEN_SURFACE))
                .shadow(vec![BoxShadow {
                    color: black().opacity(0.25),
                    offset: point(px(-3.), px(0.)),
                    blur_radius: px(8.),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .text_color(rgb(palette.ink))
                .overflow_hidden()
                .occlude()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .capture_any_mouse_up(cx.listener(Self::commit_player_sidebar_width))
                .on_mouse_up_out(MouseButton::Left, cx.listener(Self::commit_player_sidebar_width))
                .child(tabs)
                .child(body)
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
    fn theater_restore_opens_saved_tab_only_when_viewport_can_push() {
        let mut narrow = Sidebar::from_tab(PlayerSidebarTab::Intro);
        narrow.apply_theater_restore(true, PlayerSidebarTab::Comments, false);
        assert!(!narrow.open);
        assert_eq!(narrow.tab, PlayerSidebarTab::Comments);
        assert!(!narrow.pending_theater_restore);

        let mut wide = Sidebar::from_tab(PlayerSidebarTab::Intro);
        wide.apply_theater_restore(true, PlayerSidebarTab::Comments, true);
        assert!(wide.open);
        assert_eq!(wide.tab, PlayerSidebarTab::Comments);

        let mut closed_pref = Sidebar::from_tab(PlayerSidebarTab::Intro);
        closed_pref.apply_theater_restore(false, PlayerSidebarTab::Comments, true);
        assert!(!closed_pref.open);
        assert_eq!(closed_pref.tab, PlayerSidebarTab::Comments);
    }

    #[test]
    fn continuation_preserves_open_state_without_reapplying_theater_restore() {
        let mut sidebar = Sidebar::from_tab(PlayerSidebarTab::Intro);
        sidebar.show_episodes();
        let continued = sidebar.continuation();
        assert!(continued.open);
        assert_eq!(continued.tab, PlayerSidebarTab::Episodes);
        assert!(!continued.pending_theater_restore);
    }

    #[test]
    fn fullscreen_close_and_theater_return_rearms_restore() {
        let mut sidebar = Sidebar::from_tab(PlayerSidebarTab::Comments);
        sidebar.apply_theater_restore(true, PlayerSidebarTab::Comments, true);
        assert!(sidebar.open);
        assert!(sidebar.close());
        assert!(!sidebar.open);
        sidebar.request_theater_restore();
        sidebar.apply_theater_restore(true, PlayerSidebarTab::Comments, true);
        assert!(sidebar.open);
        assert_eq!(sidebar.tab, PlayerSidebarTab::Comments);
    }
}
