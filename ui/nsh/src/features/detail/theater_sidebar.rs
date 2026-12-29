use std::time::Instant;

use super::*;
use actions::Button;
use nsh_core::{TouchEvent, TouchPhase};
use ui_model::player_sidebar::{
    DRAG_DISTANCE, ExpandedSidebar, FULLSCREEN_SURFACE, PANE_MIN, Pane, PlayerSidebar,
    PlayerSidebarTab, SPLIT_MIN,
};

const INSET: f32 = 10.;
const DOUBLE_TAP_MS: u128 = 360;

#[derive(Clone, Copy, PartialEq)]
struct TabDrag {
    id: u32,
    pane: Pane,
    returning: bool,
    start_x: f32,
    start_y: f32,
    preview: bool,
}

impl TabDrag {
    fn moved(self, y: f32) -> bool {
        let distance = if self.returning {
            self.start_y - y
        } else {
            y - self.start_y
        };
        distance >= DRAG_DISTANCE
    }
}

#[derive(Clone, Copy)]
pub(super) struct TheaterLayout {
    pub(super) y: f32,
    pub(super) viewport_w: f32,
    pub(super) full_height: f32,
    pub(super) bottom_inset: f32,
    pub(super) geometry: ExpandedSidebar,
}

impl TheaterLayout {
    pub(super) fn height(self) -> f32 {
        (self.full_height - self.bottom_inset).max(1.)
    }

    pub(super) fn content_height(self) -> f32 {
        (self.height() - 2. * INSET).max(1.)
    }
}

#[derive(Clone, Copy)]
struct Palette {
    overlay: bool,
}

impl Palette {
    fn bg(self) -> Rgba {
        if self.overlay {
            rgba(FULLSCREEN_SURFACE)
        } else {
            tokens::BG.rgba()
        }
    }

    fn ink(self) -> Rgba {
        if self.overlay {
            rgb(tokens::player::INK)
        } else {
            tokens::INK.rgba()
        }
    }

    fn muted(self) -> Rgba {
        if self.overlay {
            rgb(0x9ca3af)
        } else {
            tokens::MUTED.rgba()
        }
    }

    fn border(self) -> Rgba {
        if self.overlay {
            rgb(0xffffff).opacity(0.14)
        } else {
            tokens::hairline()
        }
    }

    fn surface(self) -> Rgba {
        if self.overlay {
            rgb(0xffffff).opacity(0.07)
        } else {
            tokens::SURFACE.rgba()
        }
    }

    fn card(self) -> Rgba {
        if self.overlay {
            rgb(0xffffff).opacity(0.07)
        } else {
            tokens::INK.rgba().opacity(0.045)
        }
    }

    fn hover(self) -> Rgba {
        if self.overlay {
            rgb(0xffffff).opacity(0.12)
        } else {
            tokens::HOVER.rgba()
        }
    }

    fn accent(self) -> Rgba {
        if self.overlay {
            tokens::PLAYER_ACCENT.rgba()
        } else {
            tokens::ACCENT.rgba()
        }
    }

    fn selection(self) -> Rgba {
        if self.overlay {
            tokens::PLAYER_ACCENT.rgba().opacity(0.22)
        } else {
            tokens::SELECTION.rgba()
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct TheaterSidebar {
    pub(super) state: Signal<PlayerSidebar>,
    drag: Signal<Option<TabDrag>>,
    episode_source: Signal<Option<Tab>>,
    upper_intro_scroll: ElementRef,
    lower_intro_scroll: ElementRef,
    upper_episodes_scroll: ElementRef,
    lower_episodes_scroll: ElementRef,
    comments_panel: ElementRef,
}

impl TheaterSidebar {
    pub(super) fn new(saved_tab: PlayerSidebarTab, resumed: Option<PlayerSidebar>) -> Self {
        let initial = resumed
            .map(|sidebar| sidebar.continuation())
            .unwrap_or_else(|| PlayerSidebar::from_tab(saved_tab));
        Self {
            state: signal(initial),
            drag: signal(None),
            episode_source: signal(None),
            upper_intro_scroll: element_ref(),
            lower_intro_scroll: element_ref(),
            upper_episodes_scroll: element_ref(),
            lower_episodes_scroll: element_ref(),
            comments_panel: element_ref(),
        }
    }

    pub(super) fn is_open(self) -> bool {
        self.state.with(|s| s.open)
    }

    pub(super) fn is_open_untracked(self) -> bool {
        self.state.with_untracked(|s| s.open)
    }

    pub(super) fn snapshot(self) -> PlayerSidebar {
        self.state.get_untracked()
    }
}

struct EpisodeContext {
    tab: Tab,
    title: String,
    current: Option<usize>,
    total: usize,
}

impl EpisodeContext {
    fn progress(&self) -> String {
        match self.current {
            Some(index) => format!("{}/{}", index + 1, self.total),
            None => format!("共 {} 集", self.total),
        }
    }

    fn summary(&self) -> String {
        format!("{} · {}", self.progress(), self.title)
    }
}

impl Details {
    pub(super) fn can_toggle_theater(self) -> bool {
        self.player.theater_toggle.get().is_some() && !self.player.audio_only()
    }

    pub(super) fn theater_active(self) -> bool {
        self.shell.policy().is_tablet()
            && !self.player.audio_only()
            && self.player.is_theater()
            && !self.player.is_fullscreen()
            && !self.shell.in_pip.get()
            && !self.floating_player_only()
            && !self.player.showing_story()
            && self.player.drawer_tab().is_none()
    }

    pub(super) fn theater_sidebar_visible(self) -> bool {
        self.theater_active() && self.theater.is_open()
    }

    pub(super) fn theater_layout(self) -> TheaterLayout {
        let policy = self.shell.policy();
        let pad = policy.overscan_padding();
        let y = pad.top + policy.top_bar_height() + 1.;
        let viewport_w = (policy.viewport.width.0 - pad.horizontal()).max(1.);
        let ime = !self
            .workspace
            .actions()
            .is_some_and(|panel| panel.composing.get())
            && keyboard_height().0 > policy.safe_area.bottom;
        let kb = if ime {
            keyboard_height().0 - policy.safe_area.bottom
        } else {
            0.
        };
        let full_height = (policy.viewport.height.0 - y - pad.bottom - kb).max(1.);
        let open = self.theater_sidebar_visible();
        let geometry = ExpandedSidebar::new(
            viewport_w,
            policy.sidebars.fullscreen,
            if open { 1. } else { 0. },
            true,
        );
        let bottom_inset = if !geometry.pushes_stage() {
            let strip = self.player.controls_height();
            if strip > 0. { strip } else { 88. }
        } else {
            0.
        };
        TheaterLayout {
            y,
            viewport_w,
            full_height,
            bottom_inset,
            geometry,
        }
    }

    pub(super) fn theater_sidebar_tabs(self) -> Vec<PlayerSidebarTab> {
        let mut tabs = vec![PlayerSidebarTab::Intro];
        if self.comments_enabled() {
            tabs.push(PlayerSidebarTab::Comments);
        }
        if self.player.captions_available() {
            tabs.push(PlayerSidebarTab::Subtitles);
        }
        tabs
    }

    fn theater_episode_sources(self) -> Vec<Tab> {
        let data = self.data.get();
        let mut sources = Vec::new();
        if self.nav.playlist.queued()
            && self
                .nav
                .playlist
                .queue_position()
                .is_some_and(|(_, total)| total > 1)
        {
            sources.push(Tab::Queue);
        }
        if let Some(series) = data.series() {
            if series.len() > 1
                || series.info.seasons.len() > 1
                || series.info.kind != app_core::pgc::SeasonKind::Film
            {
                sources.push(Tab::Parts);
            }
            if series
                .info
                .seasons
                .iter()
                .any(|item| item.id != series.info.id)
            {
                sources.push(Tab::Seasons);
            }
        } else {
            if data
                .video
                .collection
                .as_ref()
                .is_some_and(|c| c.episodes.len() > 1)
            {
                sources.push(Tab::Collection);
            }
            if !data.video.interactive && data.video.parts.len() > 1 {
                sources.push(Tab::Parts);
            }
        }
        sources
    }

    fn theater_primary_episode_tab(self) -> Option<Tab> {
        let sources = self.theater_episode_sources();
        if let Some(selected) = self.theater.episode_source.get()
            && sources.contains(&selected)
        {
            return Some(selected);
        }
        sources
            .iter()
            .copied()
            .find(|t| *t != Tab::Seasons)
            .or_else(|| sources.first().copied())
    }

    fn theater_episode_context(self) -> Option<EpisodeContext> {
        self.player.order_changed.get();
        let tab = self.theater_primary_episode_tab()?;
        let data = self.data.get();
        match tab {
            Tab::Queue => {
                let (cur, total) = self.nav.playlist.queue_position()?;
                if total <= 1 {
                    return None;
                }
                Some(EpisodeContext {
                    tab,
                    title: if self.watch_later {
                        "稍后再看"
                    } else {
                        "播放列表"
                    }
                    .to_owned(),
                    current: Some(cur),
                    total,
                })
            }
            Tab::Collection => {
                let collection = data.video.collection.as_ref()?;
                let total = collection.episodes.len();
                if total <= 1 {
                    return None;
                }
                let title = if collection.title.trim().is_empty() {
                    "合集".to_owned()
                } else {
                    collection.title.clone()
                };
                Some(EpisodeContext {
                    tab,
                    title,
                    current: data.collection_index(self.player.part.get()),
                    total,
                })
            }
            Tab::Parts => {
                if let Some(series) = data.series() {
                    let total = series.len();
                    if total == 0 {
                        return None;
                    }
                    Some(EpisodeContext {
                        tab,
                        title: series.info.title.clone(),
                        current: Some(series.active_index()),
                        total,
                    })
                } else {
                    let total = data.video.parts.len();
                    if total <= 1 {
                        return None;
                    }
                    let current = data
                        .video
                        .parts
                        .iter()
                        .position(|p| p.number == self.player.part.get());
                    Some(EpisodeContext {
                        tab,
                        title: "分 P 选集".to_owned(),
                        current,
                        total,
                    })
                }
            }
            Tab::Seasons => {
                let series = data.series()?;
                let total = series.info.seasons.len();
                if total <= 1 {
                    return None;
                }
                Some(EpisodeContext {
                    tab,
                    title: "系列".to_owned(),
                    current: series.active_season(),
                    total,
                })
            }
            _ => None,
        }
    }

    pub(super) fn observe_theater_sidebar(self) {
        effect(move || {
            let active = self.theater_active();
            let layout = self.theater_layout();
            let tabs = self.theater_sidebar_tabs();
            let has_episodes = self.theater_primary_episode_tab().is_some();
            let subtitles_pending = self.player.captions_loading() || self.player.is_resolving();
            untracked(|| {
                let current = self.theater.state.get_untracked();
                if !active {
                    if self.theater.drag.get_untracked().is_some() {
                        self.theater.drag.set(None);
                    }
                    if current.open {
                        let mut next = current;
                        next.open = false;
                        if self.player.is_theater_untracked() {
                            next.request_theater_restore();
                        }
                        self.theater.state.set(next);
                    }
                    if self.player.sidebar_open.get_untracked() {
                        self.player.sidebar_open.set(false);
                    }
                    return;
                }

                let mut next = current.clone();
                if next.pending_theater_restore && layout.viewport_w > 0. {
                    let saved_open = self.shell.sidebars.theater_sidebar_open(self.shell);
                    let saved_tab = self.shell.sidebars.theater_sidebar_tab(self.shell);
                    let can_push = ExpandedSidebar::can_push_theater(layout.viewport_w);
                    next.apply_theater_restore(saved_open, saved_tab, can_push);
                }

                if next.open {
                    let height = layout.content_height();
                    let columns = PlayerSidebar::grid_columns(layout.geometry.width);
                    next.fit_height(height);
                    next.reconcile(|pane| match pane {
                        Pane::Tab(PlayerSidebarTab::Subtitles) if subtitles_pending => true,
                        Pane::Tab(tab) => tabs.contains(&tab),
                        Pane::Episodes => has_episodes,
                    });
                    if next.episode_columns > 1 && next.episode_columns != columns {
                        next.episode_columns = columns;
                    }
                }

                if next != current {
                    self.theater.state.set(next.clone());
                }
                if self.player.sidebar_open.get_untracked() != next.open {
                    self.player.sidebar_open.set(next.open);
                }
                if !next.open {
                    return;
                }

                if next.visible(Pane::Tab(PlayerSidebarTab::Comments)) {
                    self.discussion.show();
                } else if self.discussion.in_replies() {
                    self.discussion.close_replies();
                }
                if next.has_pane(Pane::Tab(PlayerSidebarTab::Subtitles)) {
                    self.player.ensure_sidebar_transcript();
                }
                if next.visible(Pane::Tab(PlayerSidebarTab::Intro))
                    && self.data.get().local().is_none()
                    && !self.data.get().is_course()
                    && self.related_state.get_untracked() == RelatedState::Idle
                {
                    self.load_related();
                }
            });
        });
    }

    pub(super) fn open_theater_sidebar(self) {
        if !untracked(|| self.theater_active()) {
            return;
        }
        self.theater.state.update(|s| {
            s.open = true;
            s.pending_theater_restore = false;
        });
        self.player.sidebar_open.set(true);
        self.shell.sidebars.commit_theater_sidebar(self.shell, true);
    }

    pub(super) fn close_theater_sidebar(self) -> bool {
        let was_open = self.theater.state.with_untracked(|s| s.open);
        if !was_open {
            return false;
        }
        self.theater.drag.set(None);
        if self.discussion.in_replies() {
            self.discussion.close_replies();
        }
        self.theater.state.update(|s| {
            s.close();
        });
        self.player.sidebar_open.set(false);
        self.shell
            .sidebars
            .commit_theater_sidebar(self.shell, false);
        true
    }

    pub(super) fn toggle_theater_sidebar(self) {
        if !self.close_theater_sidebar() {
            self.open_theater_sidebar();
        }
    }

    pub(super) fn open_theater_subtitles(self) -> bool {
        if !untracked(|| self.theater_active()) {
            return false;
        }
        self.theater.state.update(|s| {
            s.select(Pane::Tab(PlayerSidebarTab::Subtitles));
            s.open = true;
            s.pending_theater_restore = false;
        });
        self.player.sidebar_open.set(true);
        self.shell.sidebars.commit_theater_sidebar(self.shell, true);
        if self.theater.state.with_untracked(|s| s.top) == Pane::Tab(PlayerSidebarTab::Subtitles) {
            self.shell
                .sidebars
                .commit_theater_sidebar_tab(self.shell, PlayerSidebarTab::Subtitles);
        }
        true
    }

    fn open_theater_episodes(self) {
        self.theater.state.update(|s| s.show_episodes());
        self.player.sidebar_open.set(true);
        self.shell.sidebars.commit_theater_sidebar(self.shell, true);
        if self.theater.state.with_untracked(|s| s.top) == Pane::Episodes {
            self.shell
                .sidebars
                .commit_theater_sidebar_tab(self.shell, PlayerSidebarTab::Intro);
        }
        self.reveal_theater_episode();
    }

    pub(super) fn open_theater_intro(self) {
        let tab_changed =
            self.theater.state.with_untracked(|s| s.top) != Pane::Tab(PlayerSidebarTab::Intro);
        self.theater.state.update(|s| s.show_intro());
        self.player.sidebar_open.set(true);
        if tab_changed
            && self.theater.state.with_untracked(|s| s.top) == Pane::Tab(PlayerSidebarTab::Intro)
        {
            self.shell
                .sidebars
                .commit_theater_sidebar_tab(self.shell, PlayerSidebarTab::Intro);
        }
    }

    fn reveal_theater_episode(self) {
        let Some(ctx) = untracked(|| self.theater_episode_context()) else {
            return;
        };
        let Some(index) = ctx.current else {
            return;
        };
        let state = self.theater.state.get_untracked();
        let target = if state.lower == Some(Pane::Episodes) && !state.collapsed {
            self.theater.lower_episodes_scroll
        } else {
            self.theater.upper_episodes_scroll
        };
        spawn(async move {
            next_frame().await;
            target.scroll_to_index(index as u32, Percentage(0.4), px(0.), false);
        });
    }

    fn lower_preview(self, pane: Pane) -> String {
        match pane {
            Pane::Tab(PlayerSidebarTab::Intro) => self.player.display_title(),
            Pane::Tab(PlayerSidebarTab::Comments) => self
                .discussion
                .total
                .get()
                .map(|n| format!("共 {} 条评论", number(n)))
                .unwrap_or_default(),
            Pane::Tab(PlayerSidebarTab::Subtitles) => self
                .player
                .subtitle_preview()
                .unwrap_or_else(|| "暂无台词".to_owned()),
            Pane::Episodes => self
                .theater_episode_context()
                .map(|ctx| ctx.summary())
                .unwrap_or_default(),
        }
    }

    fn handle_tab_drag(self, pane: Pane, returning: bool, event: &TouchEvent) {
        let [p] = event.points.as_slice() else {
            self.theater.drag.set(None);
            return;
        };
        let height = untracked(|| self.theater_layout().content_height());
        if height < SPLIT_MIN {
            self.theater.drag.set(None);
            return;
        }
        let tabs = untracked(|| self.theater_sidebar_tabs());
        let (x, y) = (p.page.x.0, p.page.y.0);
        match event.phase {
            TouchPhase::Start => {
                if self
                    .theater
                    .state
                    .with_untracked(|s| s.can_move(pane, &tabs))
                {
                    self.theater.drag.set(Some(TabDrag {
                        id: p.id,
                        pane,
                        returning,
                        start_x: x,
                        start_y: y,
                        preview: false,
                    }));
                }
            }
            TouchPhase::Cancel => self.theater.drag.set(None),
            TouchPhase::Move => {
                let Some(mut drag) = self.theater.drag.get_untracked() else {
                    return;
                };
                if drag.id != p.id {
                    self.theater.drag.set(None);
                    return;
                }
                let dx = (x - drag.start_x).abs();
                let dy = (y - drag.start_y).abs();
                if !drag.preview && dx > 12. && dx > dy {
                    self.theater.drag.set(None);
                    return;
                }
                let preview = drag.moved(y)
                    && self
                        .theater
                        .state
                        .with_untracked(|s| s.can_move(drag.pane, &tabs));
                if drag.preview != preview {
                    drag.preview = preview;
                    self.theater.drag.set(Some(drag));
                }
            }
            TouchPhase::End => {
                let Some(drag) = self.theater.drag.get_untracked() else {
                    return;
                };
                self.theater.drag.set(None);
                if drag.id == p.id && drag.preview && drag.moved(y) {
                    self.theater.state.update(|s| s.move_tab(drag.pane, &tabs));
                    let next = self.theater.state.get_untracked();
                    self.shell
                        .sidebars
                        .commit_theater_sidebar_tab(self.shell, next.top.tab());
                    if drag.pane == Pane::Episodes && !drag.returning {
                        self.reveal_theater_episode();
                    }
                }
            }
        }
    }

    fn chip(
        self,
        pane: Pane,
        lower: bool,
        selected: bool,
        palette: Palette,
        count: Option<u64>,
    ) -> View {
        let id = match (lower, pane) {
            (false, Pane::Tab(PlayerSidebarTab::Intro)) => "theater-tab-intro",
            (false, Pane::Tab(PlayerSidebarTab::Comments)) => "theater-tab-comments",
            (false, Pane::Tab(PlayerSidebarTab::Subtitles)) => "theater-tab-subtitles",
            (true, Pane::Tab(PlayerSidebarTab::Intro)) => "theater-lower-tab-intro",
            (true, Pane::Tab(PlayerSidebarTab::Comments)) => "theater-lower-tab-comments",
            (true, Pane::Tab(PlayerSidebarTab::Subtitles)) => "theater-lower-tab-subtitles",
            (_, Pane::Episodes) => "theater-lower-tab-episodes",
        };
        let mut chip = view()
            .test_id(id)
            .flex_none()
            .h(px(30.))
            .px(px(12.))
            .rounded(px(tokens::radius::SM))
            .items_center()
            .justify_center()
            .bg(if selected {
                palette.selection()
            } else {
                transparent()
            })
            .hover(move |s| {
                s.bg(if selected {
                    palette.selection()
                } else {
                    palette.hover()
                })
            })
            .role(AccessibilityRole::Tab)
            .label(pane.label())
            .accessibility_state(move || selection(selected))
            .on_touch(move |e: &TouchEvent| self.handle_tab_drag(pane, lower, e))
            .on_press(move || {
                self.shell.note_touch_input();
                self.theater.state.update(|s| s.select(pane));
                if !lower {
                    self.shell
                        .sidebars
                        .commit_theater_sidebar_tab(self.shell, pane.tab());
                }
            })
            .child(
                text(pane.label())
                    .text_size(px(13.5))
                    .font_weight(if selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if selected {
                        palette.accent()
                    } else {
                        palette.muted()
                    })
                    .number_of_lines(1),
            );
        if let Some(count) = count {
            let tip = format!("评论 · {} 条", ui_model::format::grouped_count(count));
            chip = chip.tooltip(kit::controls::icon_hint(tip));
        }
        chip
    }

    fn tool_button(
        self,
        glyph: &'static str,
        title: &'static str,
        id: &'static str,
        palette: Palette,
        active: bool,
        press: impl Fn() + 'static,
    ) -> View {
        view()
            .test_id(id)
            .flex_none()
            .size(px(30.))
            .rounded(px(tokens::radius::SM))
            .items_center()
            .justify_center()
            .bg(if active {
                palette.selection()
            } else {
                transparent()
            })
            .hover(move |s| s.bg(palette.hover()))
            .active(|s| s.opacity(0.75))
            .role(AccessibilityRole::Button)
            .label(title)
            .tooltip(kit::controls::icon_hint(title))
            .on_press(move || {
                self.shell.note_touch_input();
                press();
            })
            .child(icon(glyph, 16., move || {
                if active {
                    palette.accent()
                } else {
                    palette.muted()
                }
            }))
    }

    fn tabs_row(self, lower: bool, selected: Pane, palette: Palette) -> impl IntoElement {
        let state = self.theater.state.get_untracked();
        let count = self.discussion.total.get();
        let tabs = if lower {
            state.lower_tabs.clone()
        } else {
            let available = self.theater_sidebar_tabs();
            state.upper_tabs(&available)
        };
        let comments = Pane::Tab(PlayerSidebarTab::Comments);
        let strip = scroll().horizontal().scrollbar(false).w_full().child(
            view()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .children(tabs.into_iter().map(move |pane| {
                    let badge = (pane == comments).then_some(count).flatten();
                    self.chip(pane, lower, state.owner(selected) == pane, palette, badge)
                })),
        );
        Self::tab_row(view().flex_1().child(strip)).child((selected == comments).then(|| {
            self.discussion.tab_tools(
                || None,
                move |tool| {
                    self.discussion.activate(tool, self.theater.comments_panel);
                },
            )
        }))
    }

    fn episode_navigation(self, columns: usize, palette: Palette) -> View {
        let detached = self.theater.state.with_untracked(|s| s.episodes_detached());
        let grid = self.theater.state.with_untracked(|s| s.episode_columns > 1);
        let summary = self
            .theater_episode_context()
            .map(|ctx| ctx.summary())
            .unwrap_or_default();
        let sources = self.theater_episode_sources();
        let current_source = self.theater_primary_episode_tab();
        view()
            .test_id("theater-episode-nav")
            .flex_none()
            .flex_col()
            .gap(px(4.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .children((!detached).then(|| {
                        self.tool_button(
                            BACK,
                            "返回简介",
                            "theater-back-to-intro",
                            palette,
                            false,
                            move || self.open_theater_intro(),
                        )
                    }))
                    .child(
                        text(summary)
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(palette.ink())
                            .number_of_lines(1),
                    )
                    .child(self.tool_button(
                        LIST,
                        "定位当前集",
                        "theater-reveal-current",
                        palette,
                        false,
                        move || self.reveal_theater_episode(),
                    ))
                    .child(self.tool_button(
                        if grid { MENU } else { VIEW_GRID },
                        if grid { "列表视图" } else { "网格视图" },
                        "theater-episode-layout",
                        palette,
                        grid,
                        move || {
                            self.theater.state.update(|s| {
                                s.episode_columns = if s.episode_columns > 1 { 1 } else { columns };
                            });
                            self.reveal_theater_episode();
                        },
                    )),
            )
            .children((sources.len() > 1).then(|| {
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .children(sources.into_iter().map(move |source| {
                        let active = current_source == Some(source);
                        view()
                            .flex_none()
                            .h(px(26.))
                            .px(px(10.))
                            .rounded(px(tokens::radius::SM))
                            .items_center()
                            .justify_center()
                            .bg(if active {
                                palette.selection()
                            } else {
                                palette.surface()
                            })
                            .role(AccessibilityRole::Tab)
                            .label(source.label())
                            .accessibility_state(move || selection(active))
                            .on_press(move || {
                                self.shell.note_touch_input();
                                self.theater.episode_source.set(Some(source));
                            })
                            .child(
                                text(source.label())
                                    .text_size(px(12.))
                                    .text_color(if active {
                                        palette.accent()
                                    } else {
                                        palette.muted()
                                    })
                                    .number_of_lines(1),
                            )
                    }))
            }))
    }

    fn theater_episode_card(self, palette: Palette) -> Option<View> {
        if self.theater.state.with_untracked(|s| s.episodes_detached()) {
            return None;
        }
        let ctx = self.theater_episode_context()?;
        let tab = ctx.tab;
        let total = ctx.total;
        let header = view()
            .test_id("theater-episode-card-header")
            .flex_row()
            .items_center()
            .gap(px(6.))
            .pl(px(8.))
            .pr(px(2.))
            .py(px(2.))
            .pan_activation(
                PanActivation::default()
                    .active_offset_y(px(8.))
                    .fail_offset_x(px(16.)),
            )
            .on_pan_start(move |e: &PanEvent| {
                let height = untracked(|| self.theater_layout().content_height());
                let tabs = untracked(|| self.theater_sidebar_tabs());
                if height >= SPLIT_MIN
                    && e.translation.y.0 > 0.
                    && self
                        .theater
                        .state
                        .with_untracked(|s| s.can_move(Pane::Episodes, &tabs))
                {
                    self.theater.drag.set(Some(TabDrag {
                        id: 0,
                        pane: Pane::Episodes,
                        returning: false,
                        start_x: 0.,
                        start_y: 0.,
                        preview: true,
                    }));
                }
            })
            .on_pan_end(move |e: &PanEvent| {
                let had_drag = self
                    .theater
                    .drag
                    .get_untracked()
                    .is_some_and(|d| d.pane == Pane::Episodes);
                if had_drag {
                    self.theater.drag.set(None);
                }
                if e.cancelled || e.translation.y.0 < DRAG_DISTANCE {
                    return;
                }
                let height = untracked(|| self.theater_layout().content_height());
                if height < SPLIT_MIN {
                    return;
                }
                let tabs = untracked(|| self.theater_sidebar_tabs());
                if self
                    .theater
                    .state
                    .with_untracked(|s| s.can_move(Pane::Episodes, &tabs))
                {
                    self.theater
                        .state
                        .update(|s| s.move_tab(Pane::Episodes, &tabs));
                    let next = self.theater.state.get_untracked();
                    self.shell
                        .sidebars
                        .commit_theater_sidebar_tab(self.shell, next.top.tab());
                    self.reveal_theater_episode();
                }
            })
            .child(
                text(ctx.title.clone())
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(palette.ink())
                    .number_of_lines(1),
            )
            .child(
                text(ctx.progress())
                    .flex_none()
                    .font_family("monospace")
                    .text_size(px(12.))
                    .text_color(palette.muted())
                    .number_of_lines(1),
            )
            .child(self.tool_button(
                MAXIMIZE,
                "展开全部",
                "theater-expand-episodes",
                palette,
                false,
                move || self.open_theater_episodes(),
            ));
        let rows = self.compact_episodes(tab, total, ctx.current, true);
        Some(
            view()
                .test_id("theater-episode-card")
                .w_full()
                .flex_none()
                .flex_col()
                .p(px(4.))
                .gap(px(2.))
                .rounded(px(8.))
                .bg(palette.card())
                .child(header)
                .child(rows),
        )
    }

    fn theater_episodes_pane(self, lower: bool, palette: Palette) -> View {
        let Some(ctx) = self.theater_episode_context() else {
            return Notice::Empty.panel(self.shell.ui_ctx, "暂无选集", None);
        };
        let tab = ctx.tab;
        let total = ctx.total;
        let start = ctx.current.unwrap_or(0);
        let columns = self
            .theater
            .state
            .with_untracked(|s| s.episode_columns.max(1));
        let scroll_ref = if lower {
            self.theater.lower_episodes_scroll
        } else {
            self.theater.upper_episodes_scroll
        };
        if columns > 1 {
            return view().flex_1().min_h_0().child(
                list(total, move |at| {
                    let entry = move || self.sidebar_episode(tab, at.index());
                    let active = move || self.active_episode(tab) == Some(at.index());
                    view()
                        .bind_test_id(move || format!("theater-episode-grid-{}", at.index()))
                        .w_full()
                        .h(px(36.))
                        .rounded(px(tokens::radius::SM))
                        .items_center()
                        .justify_center()
                        .bg(move || {
                            if active() {
                                palette.selection()
                            } else {
                                palette.surface()
                            }
                        })
                        .hover(move |s| s.bg(palette.hover()))
                        .role(AccessibilityRole::Button)
                        .label(move || {
                            entry().map_or_else(String::new, |ep| {
                                format!("{} {}", ep.number, ep.title)
                            })
                        })
                        .accessibility_state(move || selection(active()))
                        .on_press(move || {
                            self.shell.note_touch_input();
                            self.choose_preview(tab, at.index());
                        })
                        .child(dynamic(move || {
                            let selected = active();
                            Some(
                                text(entry()?.number)
                                    .font_family("monospace")
                                    .text_size(px(13.))
                                    .font_weight(if selected {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if selected {
                                        palette.accent()
                                    } else {
                                        palette.ink()
                                    })
                                    .number_of_lines(1),
                            )
                        }))
                })
                .element_ref(&scroll_ref)
                .flex_1()
                .columns(columns as u32)
                .column_gap(px(6.))
                .row_gap(px(6.))
                .content_padding(px(4.))
                .estimated_item_size(px(42.))
                .initial_scroll_index(start),
            );
        }
        view().flex_1().min_h_0().child(
            list(total, move |at| {
                let entry = move || self.sidebar_episode(tab, at.index());
                let active = move || self.active_episode(tab) == Some(at.index());
                view()
                    .bind_test_id(move || format!("theater-episode-row-{}", at.index()))
                    .w_full()
                    .min_h(px(40.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(tokens::radius::SM))
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .bg(move || {
                        if active() {
                            palette.selection()
                        } else {
                            transparent()
                        }
                    })
                    .hover(move |s| s.bg(palette.hover()))
                    .role(AccessibilityRole::Button)
                    .label(move || {
                        entry().map_or_else(String::new, |ep| format!("{} {}", ep.number, ep.title))
                    })
                    .accessibility_state(move || selection(active()))
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.choose_preview(tab, at.index());
                    })
                    .child(
                        text(move || entry().map_or_else(String::new, |ep| ep.number))
                            .flex_none()
                            .min_w(px(26.))
                            .font_family("monospace")
                            .text_size(px(12.5))
                            .text_color(move || {
                                if active() {
                                    palette.accent()
                                } else {
                                    palette.muted()
                                }
                            })
                            .number_of_lines(1),
                    )
                    .child(
                        text(move || entry().map_or_else(String::new, |ep| ep.title))
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.5))
                            .text_color(move || {
                                if active() {
                                    palette.accent()
                                } else {
                                    palette.ink()
                                }
                            })
                            .number_of_lines(1),
                    )
                    .child(dynamic(move || {
                        let caption = entry()?.duration?;
                        Some(
                            text(caption)
                                .flex_none()
                                .font_family("monospace")
                                .text_size(px(12.))
                                .text_color(palette.muted())
                                .number_of_lines(1),
                        )
                    }))
            })
            .element_ref(&scroll_ref)
            .flex_1()
            .row_gap(px(2.))
            .content_padding(px(4.))
            .estimated_item_size(px(42.))
            .initial_scroll_index(start),
        )
    }

    fn theater_intro_header(self, palette: Palette) -> View {
        let data = self.data.get();
        if data.local().is_some() {
            return view()
                .w_full()
                .flex_col()
                .gap(px(8.))
                .px(px(6.))
                .py(px(6.))
                .child(
                    text(move || self.player.display_title())
                        .text_size(px(15.))
                        .line_height(px(22.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.ink()),
                )
                .child(widgets::offline_badge("离线播放", 1.))
                .children(self.theater_episode_card(palette));
        }

        let Some(panel) = self.workspace.actions() else {
            return view()
                .w_full()
                .flex_col()
                .gap(px(8.))
                .px(px(6.))
                .child(self.about_detail())
                .children(self.theater_episode_card(palette));
        };

        let v = &data.video;
        let has_owner = self.author().is_some();
        let has_creator_row = data.series().is_none() && (has_owner || !v.owner.trim().is_empty());
        let stats_parts = if let Some(series) = data.series() {
            [
                series
                    .info
                    .stats
                    .views
                    .map(|n| format!("{} 播放", number(n))),
                series
                    .info
                    .stats
                    .danmakus
                    .map(|n| format!("{} 弹幕", number(n))),
                series.info.update.clone().filter(|s| !s.trim().is_empty()),
            ]
        } else {
            [
                v.stats
                    .as_ref()
                    .and_then(|s| s.views)
                    .map(|n| format!("{} 播放", number(n))),
                v.stats
                    .as_ref()
                    .and_then(|s| s.danmaku)
                    .map(|n| format!("{} 弹幕", number(n))),
                v.published_at
                    .map(mobile_client::rich::posted)
                    .filter(|s| !s.is_empty()),
            ]
        };
        let stats_base = stats_parts
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");

        let more_button = move || {
            self.tool_button(
                MORE_HORIZ,
                "更多操作",
                "detail-more",
                palette,
                false,
                move || panel.tap(self, Button::More),
            )
        };

        let creator_or_season = if let Some(series) = data.series().filter(|_| !data.is_course()) {
            let verb = actions::season_verb(&data);
            let has_reviews = series.info.media_id.is_some();
            let rating_label = series.info.rating.map_or_else(
                || "作品评价".to_owned(),
                |rating| format!("{:.1} 评价", rating.score),
            );
            Some(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(dynamic(move || {
                        let status = panel.follow_status();
                        let subscribed =
                            status.is_some_and(|s| s != app_core::pgc::FollowStatus::Unfollowed);
                        let caption = match status {
                            Some(s) if s != app_core::pgc::FollowStatus::Unfollowed => {
                                format!("已{verb} · {}", s.label())
                            }
                            _ => verb.to_owned(),
                        };
                        view()
                            .test_id("detail-subscribe")
                            .h(px(32.))
                            .px(px(12.))
                            .rounded(px(tokens::radius::SM))
                            .border_1()
                            .border_color(if subscribed {
                                palette.border()
                            } else {
                                palette.accent().opacity(0.4)
                            })
                            .bg(if subscribed {
                                palette.surface()
                            } else {
                                palette.selection()
                            })
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .role(AccessibilityRole::Button)
                            .label(caption.clone())
                            .accessibility_state(move || selection(subscribed))
                            .on_press(move || {
                                self.shell.note_touch_input();
                                panel.tap(self, Button::Subscribe);
                            })
                            .child(
                                text(caption)
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if subscribed {
                                        palette.ink()
                                    } else {
                                        palette.accent()
                                    })
                                    .number_of_lines(1),
                            )
                    }))
                    .children(has_reviews.then(move || {
                        view()
                            .test_id("detail-reviews")
                            .h(px(32.))
                            .px(px(10.))
                            .rounded(px(tokens::radius::SM))
                            .border_1()
                            .border_color(palette.border())
                            .bg(palette.surface())
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .role(AccessibilityRole::Button)
                            .label(rating_label.clone())
                            .on_press(move || {
                                self.shell.note_touch_input();
                                panel.tap(self, Button::Reviews);
                            })
                            .child(icon(STAR, 14., move || palette.accent()))
                            .child(
                                text(rating_label)
                                    .text_size(px(13.))
                                    .text_color(palette.ink())
                                    .number_of_lines(1),
                            )
                    })),
            )
        } else if has_creator_row {
            Some(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        view()
                            .test_id("detail-creator")
                            .flex_1()
                            .min_w_0()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .h(px(36.))
                            .when(has_owner, |v| {
                                v.role(AccessibilityRole::Button)
                                    .label("UP 主空间")
                                    .on_press(move || {
                                        self.shell.note_touch_input();
                                        self.open_author();
                                    })
                            })
                            .child(rich::avatar(v.owner_avatar.as_deref(), 32.))
                            .child(
                                view()
                                    .flex_1()
                                    .min_w_0()
                                    .flex_col()
                                    .child(
                                        text(v.owner.clone())
                                            .text_size(px(14.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(palette.ink())
                                            .number_of_lines(1),
                                    )
                                    .child(dynamic(move || {
                                        panel.followers.get().map(|n| {
                                            text(format!("{} 粉丝", number(n)))
                                                .text_size(px(11.5))
                                                .text_color(palette.muted())
                                                .number_of_lines(1)
                                        })
                                    })),
                            ),
                    )
                    .children(has_owner.then(|| {
                        dynamic(move || {
                            let following = panel.following()?;
                            Some(widgets::sidebar_follow(following, move || {
                                self.shell.note_touch_input();
                                panel.tap(self, Button::Follow);
                            }))
                        })
                    }))
                    .children(data.is_upload().then(more_button)),
            )
        } else {
            None
        };

        let actions_list: Vec<Button> = if data.is_course() {
            vec![Button::Share]
        } else {
            [
                Button::Like,
                Button::Coin,
                Button::Favorite,
                Button::Download,
                Button::Share,
            ]
            .into_iter()
            .filter(|b| {
                data.video.target().is_some() || matches!(b, Button::Download | Button::Share)
            })
            .collect()
        };

        let action_row = view()
            .test_id("detail-action-bar")
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .children(actions_list.into_iter().map(move |button| {
                let selected = move || panel.active(button);
                let caption = move || {
                    panel.adjusted_count(button, self.data.get().video.stats.as_ref(), true)
                };
                let tint = move || {
                    if selected() {
                        palette.accent()
                    } else {
                        palette.muted()
                    }
                };
                let content = view()
                    .child(dynamic(move || icon(button.glyph(selected()), 19., tint)))
                    .child(
                        text(caption)
                            .text_size(px(11.5))
                            .text_color(tint)
                            .number_of_lines(1),
                    );
                widgets::reaction_target(
                    self.shell.ui_ctx,
                    button,
                    || false,
                    selected,
                    true,
                    content,
                )
                .when(button == Button::Coin, |v| {
                    v.element_ref(&panel.theater_coin_anchor())
                })
                .on_press(move || {
                    self.shell.note_touch_input();
                    if button == Button::Share {
                        panel.share(self);
                    } else if button == Button::Coin {
                        panel.tap_theater_coin(self);
                    } else {
                        panel.tap(self, button);
                    }
                })
                .when(button == Button::Like, |v| {
                    let pending = stored(None);
                    widgets::hold_to_triple(
                        v,
                        move || palette.accent(),
                        move || {
                            self.shell.note_touch_input();
                            let next = panel.prepare_triple(self);
                            let ok = next.is_some();
                            pending.replace(next);
                            ok
                        },
                        move || {
                            if let Some(status) = pending.replace(None) {
                                panel.submit_triple(self, status);
                            }
                        },
                    )
                })
                .when(button == Button::Favorite, |v| {
                    v.on_long_press(move || panel.manage_folders(self))
                })
            }));

        let expanded_details = dynamic(move || {
            let current = self.data.get();
            let v = &current.video;
            view()
                .test_id("detail-inline-description")
                .w_full()
                .flex_col()
                .gap(px(6.))
                .p(px(10.))
                .rounded(px(tokens::radius::SM))
                .bg(palette.card())
                .border_1()
                .border_color(palette.border())
                .children(v.stats.as_ref().and_then(|s| s.shares).map(|n| {
                    text(format!("分享 {}", number(n)))
                        .text_size(px(12.))
                        .text_color(palette.muted())
                }))
                .child(self.bvid(v.bvid.to_string(), 12.))
                .children(
                    (!v.description.trim().is_empty())
                        .then(|| self.description_body(&current.description, 13.5)),
                )
                .child(self.credits(&current, 13.5))
        });

        let has_related = !data.is_course();
        view()
            .w_full()
            .flex_col()
            .gap(px(8.))
            .px(px(6.))
            .pt(px(2.))
            .children(creator_or_season)
            .child(
                self.intro_header(move || palette.ink(), move || palette.muted())
                    .child(
                        view().w_full().flex_row().child(
                            widgets::sidebar_metadata(
                                Some(
                                    text(move || {
                                        let online = self
                                            .online_viewers
                                            .get()
                                            .map(|count| format!("{count} 人正在看"));
                                        match (stats_base.is_empty(), online) {
                                            (false, Some(o)) => format!("{stats_base} · {o}"),
                                            (true, Some(o)) => o,
                                            _ => stats_base.clone(),
                                        }
                                    })
                                    .text_color(palette.muted()),
                                ),
                                v.warning.clone(),
                            )
                            .child(self.supporter_badge())
                            .test_id("detail-stats-line"),
                        ),
                    ),
            )
            .child(
                nsh_base::collapsible()
                    .open(self.about_expanded)
                    .reveal(true)
                    .content(expanded_details),
            )
            .child(action_row)
            .children(self.theater_episode_card(palette))
            .children(has_related.then(|| {
                view()
                    .w_full()
                    .pt(px(8.))
                    .pb(px(4.))
                    .border_t_1()
                    .border_color(palette.border())
                    .child(
                        text("相关推荐")
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(palette.muted()),
                    )
            }))
    }

    fn theater_intro_pane(self, lower: bool, palette: Palette) -> View {
        let scroll_ref = if lower {
            self.theater.lower_intro_scroll
        } else {
            self.theater.upper_intro_scroll
        };
        let has_related = self.data.get().local().is_none() && !self.data.get().is_course();
        view()
            .flex_1()
            .min_h_0()
            .test_id(if lower {
                "theater-lower-intro"
            } else {
                "theater-sidebar-intro"
            })
            .child(
                list(
                    move || {
                        if has_related {
                            self.related.with(Vec::len)
                        } else {
                            0
                        }
                    },
                    move |at| {
                        let idx = at.index();
                        let card = if palette.overlay {
                            let cover = self.related_cover(move || idx, 320);
                            view()
                                .w_full()
                                .flex_row()
                                .items_center()
                                .gap(px(10.))
                                .px(px(6.))
                                .py(px(6.))
                                .rounded(px(tokens::radius::SM))
                                .hover(move |s| s.bg(palette.hover()))
                                .role(AccessibilityRole::Button)
                                .label(move || {
                                    self.related.with(|rows| {
                                        rows.get(idx)
                                            .map_or_else(String::new, |item| item.title.clone())
                                    })
                                })
                                .on_press(move || {
                                    self.shell.note_touch_input();
                                    self.choose_in(Tab::Related, idx);
                                })
                                .child(cover.thumbnail().w(px(96.)).flex_none())
                                .child(
                                    view()
                                        .flex_1()
                                        .min_w_0()
                                        .gap(px(4.))
                                        .child(
                                            text(move || {
                                                self.related.with(|rows| {
                                                    rows.get(idx).map_or_else(String::new, |item| {
                                                        item.title.clone()
                                                    })
                                                })
                                            })
                                            .text_size(px(13.))
                                            .line_height(px(18.))
                                            .text_color(palette.ink())
                                            .number_of_lines(2),
                                        )
                                        .child(
                                            text(move || {
                                                self.related.with(|rows| {
                                                    rows.get(idx).map_or_else(String::new, |item| {
                                                        item.owner.clone()
                                                    })
                                                })
                                            })
                                            .text_size(px(11.5))
                                            .text_color(palette.muted())
                                            .number_of_lines(1),
                                        ),
                                )
                        } else {
                            self.related_card(move || idx, false, false, false)
                        };
                        card.bind_test_id(move || format!("detail-related-{idx}"))
                    },
                )
                .test_id("detail-overview-feed")
                .element_ref(&scroll_ref)
                .flex_1()
                .estimated_item_size(px(86.))
                .header(self.theater_intro_header(palette))
                .footer(when(
                    move || has_related && self.related.with(Vec::is_empty),
                    move || view().h(px(88.)).child(self.related_status()),
                )),
            )
    }

    fn theater_comments_pane(self) -> View {
        self.discussion.phone_view(
            self.theater.comments_panel,
            |_| false,
            move |i| self.discussion.open(i),
            move || self.action_login(),
        )
    }

    fn theater_pane_body(self, pane: Pane, lower: bool, palette: Palette) -> View {
        match pane {
            Pane::Tab(PlayerSidebarTab::Intro) => {
                self.theater_intro_pane(lower, palette).key("theater-intro")
            }
            Pane::Tab(PlayerSidebarTab::Comments) => {
                self.theater_comments_pane().key("theater-comments")
            }
            Pane::Tab(PlayerSidebarTab::Subtitles) => {
                self.player.ensure_sidebar_transcript();
                self.player
                    .sidebar_reader_view(palette.overlay)
                    .key("theater-subtitles")
            }
            Pane::Episodes => {
                let source = self.theater_primary_episode_tab();
                let columns = self
                    .theater
                    .state
                    .with_untracked(|s| s.episode_columns.max(1));
                self.theater_episodes_pane(lower, palette)
                    .key(format!("theater-episodes-{source:?}-{columns}"))
            }
        }
    }

    fn vertical_resize_handle(self, palette: Palette) -> View {
        let start = stored(None::<(u32, f32, f32)>);
        let last_tap = stored(None::<Instant>);
        let active = signal(false);
        let hover = signal(false);
        view()
            .test_id("theater-split-divider")
            .w_full()
            .h(px(14.))
            .flex_none()
            .items_center()
            .justify_center()
            .on_mouse_enter(move |_: &MouseEvent| hover.set(true))
            .on_mouse_leave(move |_: &MouseEvent| hover.set(false))
            .on_touch(move |event: &TouchEvent| {
                let [p] = event.points.as_slice() else {
                    start.replace(None);
                    active.set(false);
                    return;
                };
                let y = p.page.y.0;
                let total_height = untracked(|| self.theater_layout().content_height());
                match event.phase {
                    TouchPhase::Start => {
                        self.shell.note_touch_input();
                        let top_height = self
                            .theater
                            .state
                            .with_untracked(|s| s.top_height(total_height));
                        start.replace(Some((p.id, y, top_height)));
                        active.set(true);
                    }
                    TouchPhase::Cancel => {
                        start.replace(None);
                        active.set(false);
                    }
                    TouchPhase::Move => {
                        let Some((id, origin, initial)) = start.get() else {
                            return;
                        };
                        if p.id != id {
                            return;
                        }
                        let next_top = initial + (y - origin);
                        self.theater.state.update(|s| {
                            s.ratio = next_top
                                .clamp(PANE_MIN, (total_height - PANE_MIN).max(PANE_MIN))
                                / total_height.max(1.);
                        });
                    }
                    TouchPhase::End => {
                        let Some((id, origin, initial)) = start.replace(None) else {
                            active.set(false);
                            return;
                        };
                        active.set(false);
                        if p.id != id {
                            return;
                        }
                        if (y - origin).abs() <= 4. {
                            let now = Instant::now();
                            if last_tap.replace(Some(now)).is_some_and(|prev| {
                                now.duration_since(prev).as_millis() <= DOUBLE_TAP_MS
                            }) {
                                last_tap.replace(None);
                                self.theater.state.update(PlayerSidebar::reset_ratio);
                            }
                        } else {
                            let next_top = initial + (y - origin);
                            self.theater
                                .state
                                .update(|s| s.resize(next_top, total_height));
                        }
                    }
                }
            })
            .child(
                view()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(6.))
                    .h(move || px(1. / pixel_ratio().max(1.)))
                    .bg(palette.border()),
            )
            .child(view().w(px(32.)).h(px(3.)).rounded_full().bg(move || {
                palette.muted().opacity(if hover.get() || active.get() {
                    0.95
                } else {
                    0.5
                })
            }))
    }

    pub(super) fn render_theater_sidebar(self) -> View {
        let enter_motion = || {
            if untracked(reduce_motion) {
                return view();
            }
            let spec = MotionSpec::new(KeyframeTiming::new(180.).easing(Easing::EaseOut))
                .values(MotionChannel::Opacity, [0.85, 1.])
                .values(MotionChannel::TranslateX, [24., 0.]);
            view().bind_motion(&motion().entering(spec))
        };
        let theater_open = computed(move || self.theater_sidebar_visible());
        let theater_overlay = computed(move || {
            let policy = self.shell.policy();
            let pad = policy.overscan_padding();
            let viewport_w = (policy.viewport.width.0 - pad.horizontal()).max(1.);
            !ExpandedSidebar::can_push_theater(viewport_w)
        });
        let structure = computed(move || {
            self.theater.state.with(|s| {
                (
                    s.top,
                    s.lower,
                    s.collapsed,
                    s.lower_tabs.clone(),
                    s.episode_columns,
                )
            })
        });
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::BoxNone)
            .child(when(
                move || theater_open.get(),
                move || {
                    dynamic(move || {
                        let overlay = theater_overlay.get();
                        if overlay {
                            tokens::provide_palette(computed(|| tokens::UiPalette {
                                background: rgba(FULLSCREEN_SURFACE),
                                chrome: rgba(FULLSCREEN_SURFACE),
                                ..tokens::UiPalette::default()
                            }));
                        }
                        let palette = Palette { overlay };
                        enter_motion()
                            .test_id("player-sidebar")
                            .absolute()
                            .top(move || px(self.theater_layout().y))
                            .right(move || {
                                let policy = self.shell.policy();
                                px(policy.overscan_padding().right
                                    - self.theater_layout().geometry.right_offset())
                            })
                            .w(move || px(self.theater_layout().geometry.width))
                            .h(move || px(self.theater_layout().height()))
                            .bg(palette.bg())
                            .when(overlay, |v| {
                                v.border_l_1()
                                    .border_color(palette.border())
                                    .rounded_tl(px(tokens::radius::MD))
                                    .rounded_bl(px(tokens::radius::MD))
                            })
                            .when(!overlay, |v| {
                                v.border_l(move || px(1. / pixel_ratio().max(1.)))
                                    .border_color(palette.border())
                            })
                            .overflow_hidden()
                            .flex_col()
                            .py(px(INSET))
                            .px(px(INSET))
                            .gap(px(6.))
                            .child(dynamic(move || {
                                let (selected, split, collapsed, _, _) = structure.get();
                                let columns = PlayerSidebar::grid_columns(untracked(|| {
                                    self.theater_layout().geometry.width
                                }));

                                let tabs_bar = view()
                                    .test_id("player-sidebar-tabs")
                                    .flex_none()
                                    .w_full()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.))
                                    .pb(px(4.))
                                    .border_b(move || px(1. / pixel_ratio().max(1.)))
                                    .border_color(palette.border())
                                    .child(self.tabs_row(false, selected, palette))
                                    .child(self.tool_button(
                                        CLOSE,
                                        "收起侧栏",
                                        "player-sidebar-close",
                                        palette,
                                        false,
                                        move || {
                                            self.close_theater_sidebar();
                                        },
                                    ));

                                let upper_core = view()
                                    .w_full()
                                    .min_h_0()
                                    .flex_col()
                                    .gap(px(6.))
                                    .overflow_hidden()
                                    .child(tabs_bar)
                                    .children(
                                        (selected == Pane::Episodes)
                                            .then(|| self.episode_navigation(columns, palette)),
                                    )
                                    .child(self.theater_pane_body(selected, false, palette));

                                let upper = if split.is_some() && !collapsed {
                                    upper_core
                                        .h(move || {
                                            let content_h = self.theater_layout().content_height();
                                            px(self.theater.state.with(|s| s.top_height(content_h)))
                                        })
                                        .flex_none()
                                } else {
                                    upper_core.flex_1()
                                };

                                let divider = (split.is_some() && !collapsed)
                                    .then(|| self.vertical_resize_handle(palette));

                                let lower = split.map(|lower_pane| {
                                    let toggle_collapse = move || {
                                        self.theater.state.update(PlayerSidebar::toggle_collapsed);
                                    };
                                    let close_lower = move || {
                                        self.theater.state.update(PlayerSidebar::merge);
                                    };
                                    if collapsed {
                                        return view()
                                            .test_id("theater-lower-collapsed")
                                            .w_full()
                                            .flex_none()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.))
                                            .pt(px(6.))
                                            .border_t(move || px(1. / pixel_ratio().max(1.)))
                                            .border_color(palette.border())
                                            .child(
                                                view()
                                                    .test_id("theater-lower-title")
                                                    .flex_1()
                                                    .min_w_0()
                                                    .h(px(30.))
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.))
                                                    .role(AccessibilityRole::Button)
                                                    .label("展开下区")
                                                    .on_press(move || {
                                                        self.shell.note_touch_input();
                                                        toggle_collapse();
                                                    })
                                                    .child(
                                                        text(lower_pane.label())
                                                            .flex_none()
                                                            .text_size(px(13.))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(palette.ink())
                                                            .number_of_lines(1),
                                                    )
                                                    .child(
                                                        text(move || {
                                                            self.lower_preview(lower_pane)
                                                        })
                                                        .test_id("theater-lower-preview")
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_size(px(12.))
                                                        .text_color(palette.muted())
                                                        .number_of_lines(1),
                                                    ),
                                            )
                                            .child(self.tool_button(
                                                CHEVRON_UP,
                                                "展开下区",
                                                "theater-lower-toggle",
                                                palette,
                                                false,
                                                toggle_collapse,
                                            ))
                                            .child(self.tool_button(
                                                CLOSE,
                                                "关闭下区",
                                                "theater-lower-close",
                                                palette,
                                                false,
                                                close_lower,
                                            ));
                                    }

                                    view()
                                        .test_id("theater-lower-pane")
                                        .flex_1()
                                        .min_h_0()
                                        .w_full()
                                        .flex_col()
                                        .gap(px(6.))
                                        .overflow_hidden()
                                        .child(
                                            view()
                                                .flex_none()
                                                .w_full()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(4.))
                                                .child(self.tabs_row(true, lower_pane, palette))
                                                .child(self.tool_button(
                                                    CHEVRON_DOWN,
                                                    "折叠下区",
                                                    "theater-lower-toggle",
                                                    palette,
                                                    false,
                                                    toggle_collapse,
                                                ))
                                                .child(self.tool_button(
                                                    CLOSE,
                                                    "关闭下区",
                                                    "theater-lower-close",
                                                    palette,
                                                    false,
                                                    close_lower,
                                                )),
                                        )
                                        .children(
                                            (lower_pane == Pane::Episodes)
                                                .then(|| self.episode_navigation(columns, palette)),
                                        )
                                        .child(self.theater_pane_body(lower_pane, true, palette))
                                });

                                view()
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .flex_col()
                                    .child(upper)
                                    .children(divider)
                                    .children(lower)
                            }))
                            .child(dynamic(move || {
                                let drag = self.theater.drag.get().filter(|d| d.preview)?;
                                let state = self.theater.state.get();
                                let layout = self.theater_layout();
                                let content_h = layout.content_height();
                                let top_h = state.top_height(content_h);
                                let box_h = if state.lower.is_none() || state.collapsed {
                                    content_h * 0.5
                                } else if drag.returning {
                                    top_h
                                } else {
                                    (content_h - top_h).max(PANE_MIN)
                                };
                                let preview = view()
                                    .test_id("theater-split-preview")
                                    .pointer_events(PointerEvents::None)
                                    .absolute()
                                    .left(px(8.))
                                    .right(px(8.))
                                    .h(px(box_h))
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(palette.accent().opacity(0.6))
                                    .bg(palette.accent().opacity(0.12))
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        text(if drag.returning {
                                            "移回上区"
                                        } else {
                                            "停靠到下区"
                                        })
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.accent()),
                                    );
                                Some(if drag.returning {
                                    preview.top(px(8.))
                                } else {
                                    preview.bottom(px(8.))
                                })
                            }))
                            .child(
                                self.discussion
                                    .phone_replies(self.theater.comments_panel, move || {
                                        self.action_login()
                                    }),
                            )
                    })
                },
            ))
            .child(when(
                move || theater_open.get(),
                move || {
                    self.shell.sidebars.theater_divider(self.shell, move || {
                        let layout = self.theater_layout();
                        crate::sidebar::TheaterDividerLayout {
                            viewport: layout.viewport_w,
                            top: layout.y,
                            height: layout.height(),
                            right_edge: self.shell.policy().overscan_padding().right
                                + layout.geometry.visible_width,
                            width: layout.geometry.width,
                            mode: layout.geometry.mode,
                        }
                    })
                },
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::{
        VideoDetail, VideoPart,
        links::Bvid,
        pgc::{
            EpisodeSection, Rating, Season, SeasonEpisode, SeasonKind, SeasonStats, SeasonViewing,
        },
        video::VideoStats,
    };
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{DragOptions, Headless, windowed_root};
    use serde_json::json;
    use std::{
        num::{NonZeroU32, NonZeroU64},
        rc::Rc,
        time::Duration,
    };

    fn sample_upload_detail() -> Arc<Detail> {
        let bvid = Bvid::from_aid(NonZeroU64::new(42).unwrap()).unwrap();
        let part = |n: u32, title: &str| VideoPart {
            number: NonZeroU32::new(n).unwrap(),
            cid: NonZeroU64::new(100 + u64::from(n)).unwrap(),
            title: title.into(),
            duration: Some(Duration::from_secs(180 + u64::from(n) * 30)),
        };
        let video = VideoDetail {
            bvid: bvid.clone(),
            aid: NonZeroU64::new(42),
            title: "平板影院侧栏多 P 测试视频".into(),
            owner: "测试 UP 主".into(),
            owner_id: NonZeroU64::new(10086),
            owner_avatar: None,
            cover: None,
            published_at: Some(1_735_000_000),
            description: "这是视频简介正文内容，用于验证展开与收起。".into(),
            supporter: Default::default(),
            warning: None,
            stats: Some(VideoStats {
                views: Some(25_600),
                likes: Some(1_200),
                coins: Some(300),
                favorites: Some(450),
                danmaku: Some(88),
                replies: Some(64),
                shares: Some(12),
            }),
            parts: vec![
                part(1, "第一集 导论"),
                part(2, "第二集 核心设计"),
                part(3, "第三集 性能调优"),
                part(4, "第四集 总结"),
                part(5, "第五集 番外"),
            ],
            collection: None,
            staff: Vec::new(),
            interactive: false,
            redirected_episode: None,
            playback: Ok(()),
        };
        Arc::new(Detail::upload_fixture(video))
    }

    fn sample_bangumi_detail() -> Arc<Detail> {
        let ep_id = NonZeroU64::new(1001).unwrap();
        let bvid = Bvid::from_aid(NonZeroU64::new(42).unwrap()).unwrap();
        let episode = |idx: u64, title: &str| SeasonEpisode {
            id: NonZeroU64::new(1000 + idx).unwrap(),
            title: title.into(),
            cover: None,
            badge: None,
            restriction: None,
            preview: None,
            aid: NonZeroU64::new(41 + idx),
            bvid: Some(bvid.clone()),
            cid: NonZeroU64::new(76 + idx),
            duration_ms: 1_440_000,
        };
        let season = Season {
            id: NonZeroU64::new(2001).unwrap(),
            kind: SeasonKind::Anime,
            category: None,
            media_id: NonZeroU64::new(3001),
            title: "星海物语".into(),
            subtitle: None,
            description: "番剧简介内容".into(),
            cover: None,
            areas: vec!["日本".into()],
            styles: vec!["科幻".into()],
            rating: Some(Rating {
                score: 9.6,
                count: Some(12_000),
            }),
            stats: SeasonStats {
                views: Some(520_000),
                danmakus: Some(18_000),
                follow_text: None,
            },
            update: Some("全4话".into()),
            published: None,
            seasons: Vec::new(),
            sections: vec![EpisodeSection {
                title: "正片".into(),
                episodes: vec![
                    episode(1, "第1话 启程"),
                    episode(2, "第2话 远航"),
                    episode(3, "第3话 轨道站"),
                    episode(4, "第4话 信号"),
                ],
            }],
            selected: Some((0, 0)),
            resume: None,
            viewing: SeasonViewing::default(),
            owner: None,
        };
        let ep = &season.sections[0].episodes[0];
        let video = ep.detail(&season).unwrap();
        let requested = ep.video_link().unwrap();
        Arc::new(Detail::for_series_test(season, ep_id, video, requested))
    }

    fn theater_fixture(shell: Shell, detail: Arc<Detail>) -> View {
        shell
            .preferences
            .update(|prefs| prefs.apply_layout(Default::default()));
        let nav = Navigation::new();
        let grid_link: GridLink = stored(Rc::new(|_, _| {}));
        Details::new(
            shell,
            detail,
            nav,
            grid_link,
            None,
            None,
            LaunchMode::Fresh {
                start_audio: false,
                follow: None,
                watch_later: false,
            },
        )
        .render()
    }

    #[component]
    fn UploadTheaterFixture() -> impl IntoElement {
        crate::with_shell(|shell| theater_fixture(shell, sample_upload_detail()))
    }

    #[component]
    fn BangumiTheaterFixture() -> impl IntoElement {
        crate::with_shell(|shell| theater_fixture(shell, sample_bangumi_detail()))
    }

    #[component]
    fn OfflineFilmFixture() -> impl IntoElement {
        use media_core::source::{LocalMedia, LocalTracks};
        crate::with_shell(|shell| {
            let video = sample_bangumi_detail().video.clone();
            let key = app_core::offline::Key {
                bvid: video.bvid.clone(),
                cid: video.parts[0].cid,
                kind: app_core::offline::Kind::Video,
            };
            let offline = mobile_client::downloads::OfflinePlayback {
                cover: None,
                season_kind: Some(SeasonKind::Film),
                detail: video,
                media: LocalMedia {
                    tracks: LocalTracks::Video {
                        parts: vec![("/private/film.mp4".into(), 0)],
                        audio: None,
                    },
                    volume: None,
                },
                metadata: Default::default(),
                position_ms: 0,
            };
            theater_fixture(
                shell,
                Arc::new(Detail::offline_fixture(key, offline).unwrap()),
            )
        })
    }

    fn start_tablet<C: Component + 'static>(
        w: f32,
        h: f32,
    ) -> Result<(tempfile::TempDir, Headless), String>
    where
        C::Props: Default,
    {
        let private = tempfile::tempdir().map_err(|e| e.to_string())?;
        let root = windowed_root::<C>()
            .app_id("io.github.giligili.tablet.theater")
            .capabilities_json(
                r#"{"clipboard":true,"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.keyUp","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.canBack"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(w),
            height: px(h),
        };
        cfg.support_dir = Some(private.path().join("runtime"));
        cfg.data_dir = Some(private.path().join("state"));
        cfg.host
            .send(
                "giligili.environment",
                json!({
                    "tv": false,
                    "smallest_width_dp": 800,
                    "secure_storage": true,
                    "offline": true,
                    "clipboard": true,
                    "shortcuts": true,
                    "files": crate::fixture_storage().join("files"),
                    "cache": crate::fixture_storage().join("cache")
                }),
            )
            .map_err(|e| e.to_string())?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        for name in ["giligili.fullscreen", "giligili.canBack"] {
            cfg.host.handle(name, |call| call.resolve(Value::Null));
        }
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        Ok((private, ui))
    }

    fn bounds(ui: &Headless, id: &str) -> Result<Bounds<Points>, String> {
        ui.screen()
            .layout(id)?
            .map(|node| node.bounds)
            .ok_or_else(|| format!("missing layout for {id}"))
    }

    #[test]
    fn tablet_offline_film_returns_from_fullscreen_to_theater() -> Result<(), String> {
        let (_tmp, mut ui) = start_tablet::<OfflineFilmFixture>(1280., 800.)?;
        ui.wait_for("id:player-collapse")?;
        ui.press("id:player-collapse")?;
        ui.wait_for("id:detail-sidebar-toggle")?;
        assert!(ui.screen().id("id:detail-theater").is_err());
        ui.press("id:detail-sidebar-toggle")?;
        ui.wait_for("text:离线播放")?;
        Ok(())
    }

    #[test]
    fn tablet_bangumi_stays_in_theater_with_push_and_overlay_sidebar() -> Result<(), String> {
        let (_tmp, mut ui) = start_tablet::<BangumiTheaterFixture>(1280., 800.)?;
        ui.wait_for("id:detail-sidebar-toggle")?;
        assert!(ui.screen().id("id:detail-theater").is_err());
        ui.send_host_event("giligili.shortcut", json!("t"))?;
        ui.wait_for("id:detail-sidebar-toggle")?;
        assert!(ui.screen().id("id:player-sidebar").is_err());
        assert!((bounds(&ui, "id:detail-player-surface")?.size.width.0 - 1280.).abs() < 2.);

        ui.press("id:detail-sidebar-toggle")?;
        ui.wait_for("id:player-sidebar")?;
        ui.wait_for("id:theater-tab-intro")?;
        ui.wait_for("id:theater-episode-card")?;

        let stage = bounds(&ui, "id:detail-player-surface")?;
        let sidebar = bounds(&ui, "id:player-sidebar")?;
        assert!(
            (stage.size.width.0 + sidebar.size.width.0 - 1280.).abs() < 2.,
            "wide tablet theater sidebar pushes stage: stage={stage:?} sidebar={sidebar:?}"
        );
        assert!((sidebar.origin.x.0 - stage.size.width.0).abs() < 2.);

        ui.set_viewport(Size {
            width: px(800.),
            height: px(1200.),
        })?;
        ui.wait_for("id:player-sidebar")?;
        let overlay_stage = bounds(&ui, "id:detail-player-surface")?;
        let overlay_sidebar = bounds(&ui, "id:player-sidebar")?;
        assert!(
            (overlay_stage.size.width.0 - 800.).abs() < 2.,
            "narrow tablet theater sidebar overlays stage without shrinking it: {overlay_stage:?}"
        );
        assert!(
            overlay_sidebar.size.height.0 < overlay_stage.size.height.0 - 40.,
            "overlay sidebar leaves bottom inset above player controls: stage={overlay_stage:?} sidebar={overlay_sidebar:?}"
        );

        ui.set_viewport(Size {
            width: px(1280.),
            height: px(800.),
        })?;
        let restored_stage = bounds(&ui, "id:detail-player-surface")?;
        let restored_sidebar = bounds(&ui, "id:player-sidebar")?;
        assert!((restored_stage.size.width.0 + restored_sidebar.size.width.0 - 1280.).abs() < 2.);
        ui.send_host_event("giligili.shortcut", json!("f"))?;
        assert!(ui.screen().id("id:detail-sidebar-toggle").is_err());
        ui.back()?;
        ui.wait_for("id:player-sidebar")?;
        assert!(ui.screen().id("id:detail-theater").is_err());
        Ok(())
    }

    #[test]
    fn tablet_theater_sidebar_replicates_episode_drilldown_grid_split_collapse_and_resize()
    -> Result<(), String> {
        let (_tmp, mut ui) = start_tablet::<UploadTheaterFixture>(1280., 800.)?;
        ui.wait_for("id:detail-theater")?;
        ui.send_host_event("giligili.shortcut", json!("t"))?;
        ui.wait_for("id:detail-sidebar-toggle")?;
        ui.send_host_event("giligili.shortcut", json!("b"))?;
        ui.wait_for("id:player-sidebar")?;
        ui.wait_for("id:theater-episode-card")?;
        ui.wait_for("id:theater-compact-episode-0")?;

        ui.press("id:theater-expand-episodes")?;
        ui.wait_for("id:theater-episode-nav")?;
        ui.wait_for("id:theater-back-to-intro")?;
        ui.wait_for("id:theater-episode-row-0")?;
        ui.press("id:theater-episode-layout")?;
        ui.wait_for("id:theater-episode-grid-0")?;
        ui.press("id:theater-episode-layout")?;
        ui.wait_for("id:theater-episode-row-0")?;
        ui.press("id:theater-back-to-intro")?;
        ui.wait_for("id:theater-episode-card")?;

        let initial_sidebar = bounds(&ui, "id:player-sidebar")?;
        ui.drag(
            "id:theater-sidebar-divider",
            point(px(-80.), px(0.)),
            DragOptions::default(),
        )?;
        let wider_sidebar = bounds(&ui, "id:player-sidebar")?;
        assert!(
            wider_sidebar.size.width.0 >= initial_sidebar.size.width.0 + 70.,
            "horizontal drag widens theater sidebar: before={initial_sidebar:?} after={wider_sidebar:?}"
        );

        ui.drag(
            "id:theater-tab-comments",
            point(px(0.), px(48.)),
            DragOptions::default(),
        )?;
        ui.wait_for("id:theater-split-divider")?;
        ui.wait_for("id:theater-lower-pane")?;
        ui.wait_for("id:theater-lower-tab-comments")?;
        let tab = bounds(&ui, "id:theater-lower-tab-comments")?;
        let sort = bounds(&ui, "id:comment-sort-hot")?;
        assert!(sort.origin.x.0 >= tab.origin.x.0 + tab.size.width.0);
        assert!((sort.origin.y.0 - tab.origin.y.0).abs() <= 4.);
        assert!(ui.screen().id("id:theater-tab-comments").is_err());

        ui.press("id:theater-lower-toggle")?;
        ui.wait_for("id:theater-lower-collapsed")
            .map_err(|e| format!("toggle collapse: {e}"))?;
        ui.wait_for("id:theater-lower-preview")?;
        assert!(ui.screen().id("id:theater-split-divider").is_err());

        ui.press("id:theater-lower-title")?;
        ui.wait_for("id:theater-lower-pane")?;
        ui.wait_for("id:theater-split-divider")?;

        let before_div = bounds(&ui, "id:theater-split-divider")?;
        ui.drag(
            "id:theater-split-divider",
            point(px(0.), px(330.)),
            DragOptions::default(),
        )?;
        assert!(before_div.origin.y.0 > 0.);
        ui.wait_for("id:theater-lower-collapsed")?;
        ui.press("id:theater-lower-title")?;
        ui.wait_for("id:theater-lower-pane")?;

        ui.drag(
            "id:theater-lower-tab-comments",
            point(px(0.), px(-48.)),
            DragOptions::default(),
        )?;
        assert!(ui.screen().id("id:theater-lower-pane").is_err());
        ui.wait_for("id:theater-tab-comments")?;
        ui.press("id:theater-tab-intro")?;
        ui.wait_for("id:theater-episode-card")?;

        ui.drag(
            "id:theater-episode-card-header",
            point(px(0.), px(48.)),
            DragOptions::default(),
        )?;
        ui.wait_for("id:theater-lower-tab-episodes")?;
        assert!(ui.screen().id("id:theater-episode-card").is_err());
        assert!(ui.screen().id("id:theater-back-to-intro").is_err());

        ui.drag(
            "id:theater-lower-tab-episodes",
            point(px(0.), px(-48.)),
            DragOptions::default(),
        )?;
        assert!(ui.screen().id("id:theater-lower-pane").is_err());
        ui.wait_for("id:theater-episode-card")?;

        ui.drag(
            "id:theater-tab-comments",
            point(px(0.), px(48.)),
            DragOptions::default(),
        )?;
        ui.wait_for("id:theater-lower-pane")?;

        ui.set_viewport(Size {
            width: px(1280.),
            height: px(460.),
        })?;
        assert!(ui.screen().id("id:theater-lower-pane").is_err());
        assert!(ui.screen().id("id:theater-tab-comments").is_ok());

        ui.set_viewport(Size {
            width: px(1280.),
            height: px(800.),
        })?;
        ui.drag(
            "id:theater-tab-comments",
            point(px(0.), px(48.)),
            DragOptions::default(),
        )?;
        ui.wait_for("id:theater-lower-pane")?;
        ui.press("id:theater-lower-close")?;
        assert!(ui.screen().id("id:theater-lower-pane").is_err());
        ui.wait_for("id:theater-tab-comments")?;

        ui.press("id:detail-intro-toggle")?;
        ui.wait_for("id:detail-inline-description")?;
        ui.back()?;
        assert!(ui.screen().id("id:detail-inline-description").is_err());
        assert!(ui.screen().id("id:player-sidebar").is_ok());

        ui.send_host_event("giligili.shortcut", json!("f"))?;
        assert!(ui.screen().id("id:player-sidebar").is_err());
        ui.back()?;
        ui.wait_for("id:player-sidebar")?;

        ui.back()?;
        assert!(ui.screen().id("id:player-sidebar").is_err());
        ui.wait_for("id:detail-sidebar-toggle")?;
        ui.back()?;
        assert!(ui.screen().id("id:detail-sidebar-toggle").is_err());
        Ok(())
    }
}
