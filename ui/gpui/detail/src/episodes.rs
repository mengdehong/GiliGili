use ui_core::network::{Priority, ReadExecutor};
use ui_core::{
    accounts::AccountChanges,
    playback::{ListOrigin, PlaylistPages},
};
use ui_core::playlist::{AUDIO_POLICIES, ORDERS, playback_positions};
pub(super) use ui_core::playlist::playback_position;
use app_core::list::{EpisodeHistory, EpisodeKey, ListAction, PlaylistStart, Progress};
use media_core::playlist::{EndBehavior, Order, Playlist};
use std::{
    cell::Cell,
    sync::Arc,
    collections::HashSet,
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use ui_core::time::Instant;

use gpui_kit::{
    Anchor, Context, Div, ElementId, FontWeight, Global, ScrollHandle, ScrollStrategy, Stateful, Task,
    Window,
    component::{
        Disableable, Icon, Selectable,
        button::{Button, ButtonVariants},
        Sizable,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb, uniform_list,
};

use app_core::{
    Episode, VideoCard, VideoDetail,
    accounts::{Identity, Purpose},
    links::{Bvid, VideoId, VideoLink},
    pgc::SeasonKind,
};

use ui_core::snapshot::Load;
use ui_core::watch_sync;

use ui_core::services::LocalHistory;
use ui_core::incognito::Incognito;
use ui_core::preferences::media::MediaChange;
use ui_core::shortcuts::{SidebarCommand, SidebarSection};
use ui_kit::ui::theme::Palette;
use ui_kit::ui::{
    self,
    player::{SIDEBAR_COLUMN_GAP, SIDEBAR_ROW_HEIGHT, sidebar_tool_button},
    scroll_latch::ScrollFrame,
    split::vertical_split_handle,
};
use media_core::playback::Phase;

use super::{
    DetailView, MediaCommand, OpenRelated, PlaybackKind, PlaybackMode, PlaybackSession, RelatedAction,
    SeasonEvent, detail_preview,
    startup::{NextEpisode, EpisodeMedia},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowStyle {
    Text,
    PlayerText,
    Thumbnail,
}

impl RowStyle {
    fn height(self) -> f32 {
        match self {
            Self::Text => SIDEBAR_ROW_HEIGHT,
            Self::PlayerText => 40.,
            Self::Thumbnail => 48.,
        }
    }

    fn list_height(self, rows: usize) -> f32 {
        rows as f32 * self.height()
            + rows.saturating_sub(1) as f32 * EPISODE_ROW_GAP
            + EPISODE_LIST_END_INSET
    }
}

const MIN_SIDEBAR_LIST_HEIGHT: f32 = 96.;
const EPISODE_ROW_GAP: f32 = 2.;
const EPISODE_LIST_END_INSET: f32 = 4.;
const SEASON_VISIBLE_ROWS: usize = 5;
const PAGE_GRID_COLUMNS: usize = 3;
const GRID_ROW_GAP: f32 = 4.;
const PAGE_GRID_GAP: f32 = 8.;
const GRID_ROW_PITCH: f32 = SIDEBAR_ROW_HEIGHT + GRID_ROW_GAP;

#[derive(Clone, Copy, PartialEq, Eq)]
enum EpisodeDisplay {
    Horizontal,
    Grid,
}

pub(super) fn grid_height(len: usize, columns: usize) -> f32 {
    len.div_ceil(columns) as f32 * GRID_ROW_PITCH
}

pub(super) fn episode_scroll_row(index: usize, len: usize, order: Order, columns: usize) -> usize {
    playback_position(index, len, order) / columns
}

fn episode_toolbar(count: String, title: Option<&str>, actions: Div, palette: Palette) -> Div {
    div()
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .pl_2()
        .text_xs()
        .text_color(rgb(palette.muted))
        .child(
            div()
                .flex_none()
                .whitespace_nowrap()
                .font_features(ui::tabular_numbers())
                .child(count),
        )
        .children(title.map(|title| div().flex_1().min_w_0().truncate().child(title.to_owned())))
        .child(
            actions
                .flex_none()
                .max_w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(px(2.))
                .ml_auto(),
        )
}

#[derive(Clone, Copy, PartialEq)]
struct SidebarListHeight(Option<f32>);

impl Global for SidebarListHeight {}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum EpisodeList {
    Parts,
    Collection,
    Playlist,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SidebarTab {
    Episodes(EpisodeList),
    Season,
    Danmaku,
    Subtitles,
}

impl SidebarTab {
    pub(super) fn scroll_id(self) -> ElementId {
        match self {
            Self::Episodes(EpisodeList::Parts) => "episode-parts",
            Self::Episodes(EpisodeList::Collection) => "episode-collection",
            Self::Episodes(EpisodeList::Playlist) => "episode-playlist",
            Self::Season => "season-episodes",
            Self::Danmaku => "danmaku-list",
            Self::Subtitles => "subtitle-list",
        }
        .into()
    }
}

struct SidebarTabs {
    items: Vec<(SidebarTab, String)>,
    selected: Option<SidebarTab>,
    collapsible: bool,
}

impl SidebarTabs {
    fn new(
        items: Vec<(SidebarTab, String)>,
        requested: Option<SidebarTab>,
        preferred: Option<SidebarTab>,
    ) -> Self {
        let collapsible = !items.is_empty()
            && items
                .iter()
                .all(|(tab, _)| matches!(tab, SidebarTab::Danmaku | SidebarTab::Subtitles));
        let available = |tab| items.iter().any(|(candidate, _)| *candidate == tab);
        let selected = requested
            .filter(|&tab| available(tab))
            .or_else(|| preferred.filter(|&tab| available(tab)))
            .or_else(|| items.first().filter(|_| !collapsible).map(|(tab, _)| *tab));
        Self { items, selected, collapsible }
    }

    fn cycle(&self, in_column: bool, backwards: bool) -> Option<SidebarTab> {
        let len = self.items.len() + usize::from(in_column && self.collapsible);
        if len < 2 || (!in_column && self.selected.is_none()) {
            return self.selected;
        }
        let current = self
            .items
            .iter()
            .position(|(tab, _)| Some(*tab) == self.selected)
            .unwrap_or(self.items.len());
        let next = if backwards { current + len - 1 } else { current + 1 };
        self.items.get(next % len).map(|(tab, _)| *tab)
    }

    fn selection_after_click(&self, tab: SidebarTab) -> Option<SidebarTab> {
        (!self.collapsible || self.selected != Some(tab)).then_some(tab)
    }
}

#[derive(Clone, Copy)]
pub(super) enum EpisodeListLayout<'a> {
    Bounded {
        height: f32,
        frame: &'a ScrollFrame<ElementId>,
        tab: SidebarTab,
    },
    PlayerSidebar(usize),
    Popover(&'a gpui_kit::UniformListScrollHandle),
}

impl EpisodeListLayout<'_> {
    pub(super) fn palette(self, view: &DetailView) -> Palette {
        match self {
            Self::PlayerSidebar(_) => view.sidebar_palette(),
            Self::Popover(_) => view.palette.player(),
            _ => view.palette,
        }
    }

    pub(super) fn in_player_sidebar(self) -> bool {
        matches!(self, Self::PlayerSidebar(_) | Self::Popover(_))
    }

    pub(super) fn columns(self, view: &DetailView) -> usize {
        match self {
            Self::PlayerSidebar(columns) => columns,
            Self::Bounded { tab, .. } => view.page_episode_columns(tab),
            Self::Popover(_) => 1,
        }
    }

    pub(super) fn display_switch(self, view: &DetailView, cx: &Context<DetailView>) -> Option<Div> {
        let Self::Bounded { tab, .. } = self else {
            return None;
        };
        let display = view.episode_display(tab)?;
        let palette = view.palette;
        let choices = [
            (EpisodeDisplay::Horizontal, "list", "横版选集"),
            (EpisodeDisplay::Grid, "layout-dashboard", "网格选集"),
        ];
        Some(
            div()
                .flex()
                .flex_none()
                .gap(px(2.))
                .border_1()
                .border_color(palette.panel_border())
                .rounded(ui::rem(5.))
                .children(choices.map(|(mode, icon, label)| {
                    sidebar_tool_button(label, icon, label)
                        .selected(mode == display)
                        .when(mode == display, |button| {
                            button
                                .bg(palette.selection_fill())
                                .text_color(rgb(palette.selection_ink()))
                        })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if mode == display {
                                return;
                            }
                            view.episode_queue.page_display = Some(mode);
                            if let Some(season) = view.mode.season_mut() {
                                season.scroll = Default::default();
                            } else {
                                view.episode_scroll = Default::default();
                            }
                            view.episode_queue.reveal_current.set(true);
                            cx.notify();
                        }))
                })),
        )
    }

    pub(super) fn rows(
        self,
        rows: gpui_kit::UniformList,
        scroll: &gpui_kit::UniformListScrollHandle,
        content_height: f32,
    ) -> gpui_kit::AnyElement {
        let scroll = match self {
            Self::Popover(handle) => handle,
            _ => scroll,
        };
        let rows = rows.w_full().track_scroll(scroll);
        match self {
            Self::Bounded { height, frame, tab } => frame
                .chain_vertical_scroll(
                    tab.scroll_id(),
                    &scroll.0.borrow().base_handle,
                    rows.h(px(content_height.min(height))),
                )
                .into_any_element(),
            Self::PlayerSidebar(_) | Self::Popover(_) => rows
                .min_h_0()
                .flex_1()
                .on_scroll(ui::stop_vertical_scroll_propagation)
                .into_any_element(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum SidebarRow {
    Episode(EpisodeList, usize),
    Season { section: usize, index: usize },
    Related(Bvid),
}

struct SidebarRows {
    items: Vec<SidebarRow>,
    current: usize,
    preferred_playback: Option<usize>,
}

impl SidebarRows {
    fn new(
        mut items: Vec<SidebarRow>,
        related: impl Iterator<Item = Bvid>,
        in_column: bool,
        preferred: Option<&SidebarRow>,
        cursor: Option<&SidebarRow>,
    ) -> Self {
        if in_column {
            items.extend(related.map(SidebarRow::Related));
        }
        let position = |target: &SidebarRow| items.iter().position(|row| row == target);
        let preferred_playback = preferred.and_then(position);
        let current = cursor.and_then(position).or(preferred_playback).unwrap_or(0);
        Self { items, current, preferred_playback }
    }

    fn jump_target(self, section: SidebarSection) -> Option<SidebarRow> {
        let first_recommendation = self
            .items
            .iter()
            .position(|row| matches!(row, SidebarRow::Related(_)))?;
        if first_recommendation == 0 {
            return None;
        }
        let index = match section {
            SidebarSection::Playlist if self.current >= first_recommendation => {
                self.preferred_playback.unwrap_or(0)
            }
            SidebarSection::Recommendations if self.current < first_recommendation => {
                first_recommendation
            }
            _ => self.current,
        };
        self.items.into_iter().nth(index)
    }
}

impl EpisodeList {
    fn id(self) -> &'static str {
        match self {
            Self::Parts => "video-parts",
            Self::Collection => "video-collection",
            Self::Playlist => "video-playlist",
        }
    }
}

struct CollectionQueue {
    has_covers: bool,
    title: String,
    list: Playlist<Episode>,
    id: Option<NonZeroU64>,
    owner: Option<NonZeroU64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QueueSource {
    Online(EpisodeList),
    Offline,
}

#[derive(Clone, Copy)]
pub(super) struct QueueRows {
    source: QueueSource,
    len: usize,
    current: Option<usize>,
    order: Order,
}

impl QueueRows {
    fn online(source: EpisodeList, list: &Playlist<Episode>, current: bool) -> Self {
        Self {
            source: QueueSource::Online(source),
            len: list.entries().len(),
            current: current.then_some(list.current_index()),
            order: list.order(),
        }
    }

    pub(super) fn offline(cached: &super::offline::CachedPlayback) -> Self {
        Self {
            source: QueueSource::Offline,
            len: cached.completed.len(),
            current: Some(cached.playlist.current_index()),
            order: cached.playlist.order(),
        }
    }

    fn row(self, view: &DetailView, position: usize) -> Option<(usize, EpisodeRow)> {
        match self.source {
            QueueSource::Online(source) => view.episode_queue.episode_row(source, position),
            QueueSource::Offline => {
                let cached = view.mode.cached()?;
                let index = playback_position(position, self.len, self.order);
                let entry = cached.completed.get(index)?;
                Some((
                    entry.index,
                    EpisodeRow {
                        cover: None,
                        number: format!("{:02}", position + 1),
                        title: entry.title.clone(),
                        duration: entry.duration,
                        watch: RowWatch::default(),
                    },
                ))
            }
        }
    }

    fn choose(
        self,
        view: &mut DetailView,
        index: usize,
        window: &mut Window,
        cx: &mut Context<DetailView>,
    ) {
        match self.source {
            QueueSource::Online(source) => view.select_episode(source, index, window, cx),
            QueueSource::Offline => view.select_cached(index, window, cx),
        }
    }
}

struct EpisodeContext<'a> {
    title: &'a str,
    position: Option<usize>,
    len: usize,
    queue: Option<QueueRows>,
}

impl EpisodeContext<'_> {
    fn progress(&self) -> String {
        match self.position {
            Some(index) => format!("{}/{}", index + 1, self.len),
            None => format!("共 {} 集", self.len),
        }
    }

    fn visible_rows(&self) -> usize {
        self.len.min(SEASON_VISIBLE_ROWS)
    }
}

struct EpisodeRow {
    cover: Option<String>,
    number: String,
    title: String,
    duration: Option<Duration>,
    watch: RowWatch,
}

#[derive(Clone, Copy, Default)]
pub(super) struct RowWatch {
    progress: Option<Progress>,
    latest: bool,
}

impl RowWatch {
    pub(super) fn new(history: &EpisodeHistory, index: usize) -> Self {
        Self {
            progress: history.status(index),
            latest: history.latest() == Some(index),
        }
    }

    pub(super) fn with_playback(mut self, current: Option<Progress>) -> Self {
        if !self.latest
            && let Some(progress) = current
        {
            self.progress = Some(progress);
        }
        self
    }

    pub(super) fn label(self, thumbnail: bool) -> Option<String> {
        match self.progress? {
            Progress::Elapsed(time) if time.as_secs() > 0 && (self.latest || !thumbnail) => {
                let prefix = if self.latest { "上次看到 " } else { "看到 " };
                Some(format!("{prefix}{}", super::timestamp(time.as_secs_f64())))
            }
            Progress::Completed if self.latest => Some("上次看完".into()),
            _ if self.latest => Some("上次观看".into()),
            _ => None,
        }
    }

    fn sidebar_metadata(self, duration: Option<Duration>) -> Option<String> {
        super::join_metadata([
            duration.filter(|time| !time.is_zero()).map(ui::page::duration_label),
            self.label(false).or_else(|| ui::page::progress_label(self.progress)),
        ])
    }

    pub(super) fn completed(self) -> bool {
        self.progress == Some(Progress::Completed)
    }

    pub(super) fn bar(self, duration: Option<Duration>, palette: Palette) -> Option<Div> {
        ui::page::cover_progress(duration, self.progress.filter(|_| !self.completed()), palette)
    }
}

fn has_independent_covers(list: &Playlist<Episode>) -> bool {
    let mut covers = list
        .entries()
        .iter()
        .filter_map(|entry| entry.cover.as_deref())
        .filter(|url| !url.is_empty());
    covers.next().is_some_and(|first| covers.any(|url| url != first))
}

#[derive(Default)]
struct QueueHistory {
    parts: EpisodeHistory,
    collection: EpisodeHistory,
    playlist: EpisodeHistory,
    season: Arc<EpisodeHistory>,
    remote: Option<Arc<app_core::watch_sync::RecentWatches>>,
    cloud_scope: Option<watch_sync::Scope>,
    cloud_loaded_at: Option<Instant>,
    identity: Option<Identity>,
    request: Option<Task<()>>,
}

pub(super) struct EpisodeQueue {
    history: QueueHistory,
    page_display: Option<EpisodeDisplay>,
    pub(super) reveal_current: Cell<bool>,
    playlist_has_covers: bool,
    list_origin: Option<ListOrigin>,
    page_request: Option<Task<()>>,
    parts: Option<Playlist<Episode>>,
    collection: Option<CollectionQueue>,
    playlist: Option<Playlist<Episode>>,
    source: Option<EpisodeList>,
    autoplay: bool,
    restored_order: Option<GeneratedQueueOrder>,
    related_seen: HashSet<Bvid>,
    related_request: Option<Task<()>>,
    related_notice: Option<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct EpisodeQueueVisit {
    playlist: Option<SavedPlaylist>,
    #[serde(default)]
    list_origin: Option<ListOrigin>,
    source: Option<EpisodeList>,
    autoplay: bool,
    order: GeneratedQueueOrder,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedPlaylist {
    entries: Vec<Episode>,
    current: usize,
    order: Order,
}

pub(super) struct EpisodeQueueSnapshot {
    pub(super) playlist: Option<Playlist<Episode>>,
    pub(super) related_seen: HashSet<Bvid>,
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct GeneratedQueueOrder {
    parts: Order,
    collection: Order,
}

impl EpisodeQueue {
    pub(super) fn visit(&self) -> EpisodeQueueVisit {
        EpisodeQueueVisit {
            playlist: None,
            list_origin: self.list_origin,
            source: self.source,
            autoplay: self.autoplay,
            order: self.restored_order.unwrap_or_else(|| GeneratedQueueOrder {
                parts: self.parts.as_ref().map_or(Order::Forward, Playlist::order),
                collection: self
                    .collection
                    .as_ref()
                    .map_or(Order::Forward, |collection| collection.list.order()),
            }),
        }
    }

    pub(super) fn save_playlist(&self, visit: &mut EpisodeQueueVisit) {
        if let Some(list) = &self.playlist
            && list.entries().len() <= 500
        {
            visit.playlist = Some(SavedPlaylist {
                entries: list.entries().to_vec(),
                current: list.current_index(),
                order: list.order(),
            });
        }
    }

    pub(super) fn snapshot(&self) -> EpisodeQueueSnapshot {
        EpisodeQueueSnapshot {
            playlist: self.playlist.clone(),
            related_seen: self.related_seen.clone(),
        }
    }

    pub(super) fn restore(visit: &EpisodeQueueVisit, snapshot: Option<&EpisodeQueueSnapshot>) -> Self {
        Self {
            reveal_current: Cell::new(false),
            source: visit.source,
            list_origin: visit.list_origin,
            autoplay: visit.autoplay,
            restored_order: Some(visit.order),
            related_seen: snapshot.map_or_else(HashSet::new, |snapshot| snapshot.related_seen.clone()),
            ..Self::new(
                snapshot.and_then(|snapshot| snapshot.playlist.clone()).or_else(|| {
                    let list = visit.playlist.as_ref()?;
                    Playlist::new(list.entries.clone(), list.current, list.order)
                }),
                false,
            )
        }
    }

    pub(super) fn new(playlist: Option<Playlist<Episode>>, play_now: bool) -> Self {
        let source = playlist.is_some().then_some(EpisodeList::Playlist);
        Self {
            history: QueueHistory::default(),
            page_display: None,
            parts: None,
            collection: None,
            reveal_current: Cell::new(true),
            list_origin: None,
            page_request: None,
            playlist_has_covers: playlist.as_ref().is_some_and(has_independent_covers),
            playlist,
            source,
            autoplay: play_now && source.is_some(),
            restored_order: None,
            related_seen: HashSet::new(),
            related_request: None,
            related_notice: None,
        }
    }

    pub(super) fn cancel_related(&mut self) {
        self.related_request.take();
        self.related_notice = None;
    }

    fn playlist_label(&self) -> &'static str {
        self.list_origin.map_or("播放列表", ListOrigin::label)
    }

    fn has_covers(&self, source: EpisodeList) -> bool {
        match source {
            EpisodeList::Parts => false,
            EpisodeList::Collection => self.collection.as_ref().is_some_and(|list| list.has_covers),
            EpisodeList::Playlist => self.playlist_has_covers,
        }
    }

    fn list(&self, source: EpisodeList) -> Option<&Playlist<Episode>> {
        match source {
            EpisodeList::Parts => self.parts.as_ref(),
            EpisodeList::Collection => self.collection.as_ref().map(|collection| &collection.list),
            EpisodeList::Playlist => self.playlist.as_ref(),
        }
    }

    fn selection_source(&self, source: EpisodeList) -> EpisodeList {
        if source == EpisodeList::Parts
            && let Some(active) = self.source
            && let Some(list) = self.list(active)
            && list.current().is_whole_video()
            && let Some(parts) = &self.parts
            && let Some(id) = parts.current().link.id.bvid()
            && list.current().link.id.bvid() == Some(id)
        {
            return active;
        }
        source
    }

    fn history(&self, source: EpisodeList) -> &EpisodeHistory {
        match source {
            EpisodeList::Parts => &self.history.parts,
            EpisodeList::Collection => &self.history.collection,
            EpisodeList::Playlist => &self.history.playlist,
        }
    }

    pub(super) fn season_history(&self) -> &Arc<EpisodeHistory> {
        &self.history.season
    }

    pub(super) fn remote_history(&self) -> Option<Arc<app_core::watch_sync::RecentWatches>> {
        self.history.remote.clone()
    }

    pub(super) fn has_history_rows(&self) -> bool {
        self.collection.is_some()
            || self.playlist.is_some()
            || self.parts.as_ref().is_some_and(|list| list.entries().len() > 1)
    }

    fn next_row(&self, source: EpisodeList) -> Option<EpisodeRow> {
        let list = self.list(source)?;
        let position = playback_position(list.next_index()?, list.entries().len(), list.order());
        Some(self.episode_row(source, position)?.1)
    }

    fn episode_row(&self, source: EpisodeList, position: usize) -> Option<(usize, EpisodeRow)> {
        let list = self.list(source)?;
        let len = list.entries().len();
        if position >= len {
            return None;
        }
        let index = playback_position(position, len, list.order());
        let episode = &list.entries()[index];
        let number = match source {
            EpisodeList::Parts => {
                let part = episode.link.part.map_or(index + 1, |part| part.get() as usize);
                format!("P{part}")
            }
            _ => format!("{:02}", position + 1),
        };
        let watch = RowWatch::new(self.history(source), index);
        Some((
            index,
            EpisodeRow {
                cover: episode.cover.clone(),
                number,
                title: episode.title.clone(),
                duration: episode.duration,
                watch,
            },
        ))
    }

    fn list_mut(&mut self, source: EpisodeList) -> Option<&mut Playlist<Episode>> {
        match source {
            EpisodeList::Parts => self.parts.as_mut(),
            EpisodeList::Collection => self.collection.as_mut().map(|collection| &mut collection.list),
            EpisodeList::Playlist => self.playlist.as_mut(),
        }
    }
}

impl DetailView {
    pub(super) fn open_playlist(
        &mut self,
        origin: ListOrigin,
        pages: Option<PlaylistPages>,
        cx: &mut Context<Self>,
    ) {
        self.episode_queue.list_origin = Some(origin);
        let Some(pages) = pages else { return };
        let revision = AccountChanges::revision(cx, Purpose::Main);
        let api = self.api.clone();
        self.episode_queue.page_request = Some(cx.spawn(async move |view, cx| {
            let mut read = pages.reader();
            loop {
                let api = api.clone();
                let (next, result) = cx
                    .background_executor()
                    .spawn_read(Priority::Background, async move {
                        let result = read(&api);
                        (read, result)
                    })
                    .await;
                read = next;
                let more = view.update(cx, |view, cx| {
                    if revision != AccountChanges::revision(cx, Purpose::Main) {
                        return false;
                    }
                    let state = &mut view.episode_queue;
                    let Some(list) = state.playlist.as_mut() else {
                        return false;
                    };
                    let Ok(page) = result else {
                        state.related_notice =
                            Some(format!("{}加载失败，仅播放已加载的视频。", origin.label()));
                        view.refresh_episode_history(cx);
                        cx.notify();
                        return false;
                    };
                    if !page.entries.is_empty() {
                        list.extend(page.entries);
                        state.playlist_has_covers = has_independent_covers(list);
                        view.sync_media_episode_neighbors();
                        cx.notify();
                    }
                    if !page.has_more {
                        view.refresh_episode_history(cx);
                    }
                    page.has_more
                });
                if !matches!(more, Ok(true)) {
                    break;
                }
            }
        }));
    }

    pub(super) fn resume_target(&self) -> bool {
        self.episode_queue.source.is_some()
            || self
                .mode
                .season()
                .is_some_and(|season| season.work.viewing.start.is_some())
    }

    pub(super) fn reviewing(&self) -> bool {
        let queue = &self.episode_queue;
        if let Some(season) = self.mode.season() {
            let history = queue.season_history();
            let latest = history.latest().or_else(|| season.work.viewing.history.latest());
            return season.work.viewing.earlier_season
                || season.section == 0
                    && latest.is_some_and(|index| {
                        index < season.work.sections[0].episodes.len() && *season.queue.current() < index
                    });
        }
        [EpisodeList::Parts, EpisodeList::Collection, EpisodeList::Playlist]
            .into_iter()
            .any(|source| {
                queue.list(source).is_some_and(|list| {
                    self.is_current_episode(&list.current().link)
                        && queue.history(source).reviewing(list.current_index())
                })
            })
    }

    pub(super) fn selected_part(&self) -> Option<NonZeroU32> {
        if let Load::Ready(video) = &self.detail
            && let Ok(start) = video.start
        {
            return Some(start.part);
        }
        self.mode.video_link().and_then(|link| link.part)
    }

    pub(super) fn update_lists(&mut self, cx: &mut Context<Self>) {
        let number = self.selected_part().unwrap_or(NonZeroU32::MIN);
        let Load::Ready(video) = &mut self.detail else {
            return;
        };
        let detail = &video.detail;
        let queue = &mut self.episode_queue;
        let order = queue.restored_order.take();
        if let Some(list) = &mut queue.parts
            && detail.matches_id(&list.current().link.id)
        {
            sync_playlist(list, detail, number);
        } else {
            queue.history.parts = EpisodeHistory::default();
            let parts = &detail.parts;
            let index = parts.iter().position(|part| part.number == number).unwrap_or(0);
            let entries = parts
                .iter()
                .map(|part| Episode {
                    cover: None,
                    cid: Some(part.cid),
                    link: VideoLink {
                        id: VideoId::Bv(detail.bvid.clone()),
                        part: Some(part.number),
                        start: None,
                    },
                    title: if part.title.is_empty() {
                        format!("第 {} 部分", part.number)
                    } else {
                        part.title.clone()
                    },
                    duration: part.duration,
                })
                .collect();
            queue.parts =
                Playlist::new(entries, index, order.map_or(Order::Forward, |order| order.parts));
        }
        if let Some(list) = &mut queue.playlist {
            sync_playlist(list, detail, number);
        }
        if let Some(collection) = &mut queue.collection
            && sync_playlist(&mut collection.list, detail, number)
        {
            self.refresh_episode_history(cx);
            return;
        }
        queue.history.collection = EpisodeHistory::default();
        queue.collection = detail.collection.as_ref().and_then(|collection| {
            let index = episode_index(&collection.episodes, detail, number)?;
            let order = order.map_or(Order::Forward, |order| order.collection);
            Playlist::new(collection.episodes.clone(), index, order).map(|list| CollectionQueue {
                title: collection.title.clone(),
                has_covers: has_independent_covers(&list),
                list,
                id: collection.id,
                owner: collection.owner.or(detail.owner_id),
            })
        });
        self.refresh_episode_history(cx);
        self.request_episode_history(cx);
    }

    pub(super) fn episode_progress(&self, cx: &gpui_kit::App) -> Option<Progress> {
        if self.watch.is_private()
            || cx.global::<Incognito>().is_enabled()
            || self.media.access().is_limited()
        {
            return None;
        }
        let active = self.playback.active()?;
        active.checkpoint.latest.map(Progress::from)
    }

    pub(super) fn request_episode_history(&self, cx: &mut Context<Self>) {
        if (self.mode.season().is_some() || self.episode_queue.has_history_rows())
            && watch_sync::scope(cx).is_some()
            && let Identity::Saved(uid) = LocalHistory::playback_identity(&self.api)
        {
            watch_sync::refresh_recent_watch_history(uid, cx);
        }
    }

    pub(super) fn episode_sync_changed(&mut self, cx: &mut Context<Self>) {
        let history = &self.episode_queue.history;
        let scope_changed = history.cloud_scope != watch_sync::scope(cx);
        let loaded_at = watch_sync::recent_watch_history(cx).map(|history| history.loaded_at);
        let cache_invalidated = history.cloud_loaded_at.is_some() && loaded_at.is_none();
        if scope_changed || history.cloud_loaded_at != loaded_at {
            self.refresh_episode_history(cx);
        }
        if scope_changed || cache_invalidated {
            self.request_episode_history(cx);
        }
    }

    pub(super) fn refresh_episode_history(&mut self, cx: &mut Context<Self>) {
        let season = self.mode.season().map(|season| season.work.clone());
        let queue = &mut self.episode_queue;
        queue.history.request.take();
        if season.is_none() && !queue.has_history_rows() {
            return;
        }
        let identity =
            (!cx.global::<Incognito>().is_enabled()).then(|| LocalHistory::playback_identity(&self.api));
        let scope = watch_sync::scope(cx);
        let cloud = watch_sync::recent_watch_history(cx)
            .filter(|snapshot| identity == Some(Identity::Saved(snapshot.uid)));
        let loaded_at = cloud.map(|snapshot| snapshot.loaded_at);
        let cloud = cloud.map(|snapshot| snapshot.entries.clone());
        if queue.history.identity != identity
            || queue.history.cloud_scope != scope
            || (queue.history.cloud_loaded_at.is_some() && loaded_at.is_none())
        {
            queue.history = QueueHistory::default();
            cx.notify();
        }
        queue.history.identity = identity;
        queue.history.cloud_scope = scope;
        queue.history.cloud_loaded_at = loaded_at;
        queue.history.remote = cloud.clone();
        let Some(identity) = identity else { return };
        let keys = |source| {
            queue
                .list(source)
                .map(|list| list.entries().iter().map(EpisodeKey::from).collect::<Vec<_>>())
                .unwrap_or_default()
        };
        let parts = keys(EpisodeList::Parts);
        let playlist = keys(EpisodeList::Playlist);
        let collection = keys(EpisodeList::Collection);
        let api = self.api.clone();
        let history_flush = LocalHistory::pending_flush(cx);
        let read = cx.background_executor().spawn_read(Priority::Background, async move {
            history_flush.await;
            let store = api.playback_reader()?;
            let remote = cloud.as_ref().map_or(&[][..], |snapshot| snapshot.videos.as_slice());
            let load = |keys: &[EpisodeKey]| {
                if keys.is_empty() {
                    return Ok(EpisodeHistory::default());
                }
                EpisodeHistory::load_keys(keys, identity, store.as_ref(), remote)
                    .map_err(|error| error.to_string())
            };
            let season = season
                .map(|work| {
                    EpisodeHistory::for_season(
                        &work,
                        identity,
                        store.as_ref(),
                        cloud.as_deref(),
                        scope.is_some(),
                    )
                })
                .transpose()
                .map_err(|error| error.to_string())?
                .unwrap_or_default();
            Ok::<_, String>((load(&parts)?, load(&playlist)?, load(&collection)?, season))
        });
        queue.history.request = Some(cx.spawn(async move |view, cx| {
            let result = read.await;
            let _ = view.update(cx, |view, cx| {
                let (parts, playlist, history, season) = match result {
                    Ok(rows) => rows,
                    Err(error) => {
                        ui_core::services::local_data(cx).record_error("无法读取分集观看记录", &error);
                        return;
                    }
                };
                let queue = &mut view.episode_queue;
                queue.history.parts = parts;
                queue.history.playlist = playlist;
                queue.history.season = Arc::new(season);
                queue.history.collection = history;
                cx.notify();
            });
        }));
    }

    pub(super) fn collection_id(&self) -> Option<NonZeroU64> {
        self.episode_queue.collection.as_ref()?.id
    }

    fn same_video(&self, link: &VideoLink) -> bool {
        self.mode.video_link().is_some_and(|current| current.id == link.id)
            || matches!(&self.detail, Load::Ready(video) if video.detail.matches_id(&link.id))
    }

    fn is_current_episode(&self, link: &VideoLink) -> bool {
        self.same_video(link) && link.part.is_none_or(|part| Some(part) == self.selected_part())
    }

    pub(super) fn open_episode(&mut self, link: VideoLink, window: &mut Window, cx: &mut Context<Self>) {
        if !self.playback_kind().is_online() {
            return;
        }
        self.episode_queue.reveal_current.set(true);
        self.playback.clear_deferred_start();
        let same_video = self.same_video(&link);
        let changing_episode = !self.is_current_episode(&link);
        let start = match &self.detail {
            Load::Ready(video) if same_video && changing_episode && !self.watch.is_private() => {
                Some(video.start_for(&link))
            }
            _ => None,
        };
        if changing_episode {
            self.narrow_content_tab = super::NarrowContentTab::Comments;
            self.tools.close_panel();
            self.timer.update(cx, |timer, cx| timer.cancel_waiting(cx));
            if same_video {
                self.reset_session_controls();
            }
        }
        let episode = self
            .episode_queue
            .source
            .and_then(|source| self.episode_queue.list(source))
            .map(|list| list.current());
        let (card, hint) = detail_preview(&link, episode, None);
        let card = card.or_else(|| {
            let VideoId::Bv(bvid) = &link.id else { return None };
            self.related_cards().iter().find(|card| &card.bvid == bvid).cloned()
        });
        self.stop_for_episode_switch(!changing_episode, window, cx);
        let Some(selected) = self.mode.video_link_mut() else {
            return;
        };
        *selected = link.clone();
        if same_video && let Load::Ready(video) = &mut self.detail {
            video.start = start.unwrap_or_else(|| video.start_for(&link));
            self.update_lists(cx);
            self.opening_cover = self.player_cover().and_then(|url| ui::decoded_poster(url, cx));
            self.play(window, cx);
        } else {
            self.card = card;
            self.opening_cover = self
                .card
                .as_ref()
                .and_then(|card| ui::decoded_poster(card.cover.as_deref()?, cx));
            self.player_related_scroll.set_offset(Default::default());
            self.playback = PlaybackSession::PendingAutoplay;
            self.fetch_detail_with_hint(hint, window, cx);
        }
    }

    fn select_episode(
        &mut self,
        source: EpisodeList,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(episode) = self.episode_queue.list_mut(source).and_then(|list| list.select(index))
        else {
            return;
        };
        let mut link = episode.link.clone();
        if link.start.is_none()
            && let Some(Progress::Elapsed(position)) = self.episode_queue.history(source).status(index)
        {
            link.start = Some(position);
        }
        let queue = &mut self.episode_queue;
        let source = queue.selection_source(source);
        queue.autoplay &= queue.source == Some(source);
        queue.source = Some(source);
        queue.related_seen.clear();
        queue.cancel_related();
        if !self.is_current_episode(&link) {
            self.open_episode(link, window, cx);
        }
        cx.notify();
    }

    fn start_episode_list(
        &mut self,
        source: EpisodeList,
        action: ListAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(list) = self.episode_queue.list(source) else {
            return;
        };
        let resume =
            (action == ListAction::Continue).then(|| self.episode_queue.history(source).continuation());
        let (index, order, from_beginning) = if let Some(target) = resume {
            (
                target.index(),
                Order::Forward,
                target.position().is_none_or(|position| position.is_zero()),
            )
        } else {
            let Some(PlaylistStart { index, order, from_beginning }) =
                action.start(list.entries(), |_| Default::default())
            else {
                return;
            };
            (index, order, from_beginning)
        };
        let queue = &mut self.episode_queue;
        let Some(list) = queue.list_mut(source) else {
            return;
        };
        list.set_order(order);
        let Some(episode) = list.select(index) else {
            return;
        };
        let link =
            resume.map_or_else(|| episode.playback_link(from_beginning), |target| target.link(episode));
        queue.source = Some(source);
        queue.autoplay = true;
        queue.related_seen.clear();
        queue.cancel_related();
        if !from_beginning && self.is_current_episode(&link) {
            self.sync_media_episode_neighbors();
            match &self.playback {
                PlaybackSession::Resolving { .. } => {}
                PlaybackSession::Active { active, .. } => {
                    if matches!(active.status.phase, Phase::Paused | Phase::Ended) {
                        self.toggle(window, cx);
                    }
                }
                PlaybackSession::Idle
                | PlaybackSession::PendingAutoplay
                | PlaybackSession::PendingRestart(_)
                | PlaybackSession::HistoryDeferred { .. }
                | PlaybackSession::SuspendedHot { .. }
                | PlaybackSession::Failed { .. } => self.open_episode(link, window, cx),
            }
        } else {
            self.open_episode(link, window, cx);
        }
        cx.notify();
    }

    fn current_episode_list(&self) -> Option<EpisodeList> {
        let queue = &self.episode_queue;
        let is_current = |source| {
            queue
                .list(source)
                .is_some_and(|list| self.is_current_episode(&list.current().link))
        };
        if let Some(source) = queue.source.filter(|&source| is_current(source)) {
            return Some(source);
        }
        let sources = [EpisodeList::Parts, EpisodeList::Collection, EpisodeList::Playlist];
        sources
            .into_iter()
            .find(|&source| {
                is_current(source) && queue.list(source).is_some_and(|list| list.entries().len() > 1)
            })
            .or_else(|| sources.into_iter().find(|&source| is_current(source)))
    }

    pub(super) fn next_episode_preview(&self) -> Option<String> {
        let row = match &self.mode {
            PlaybackMode::Vod { .. } => self.episode_queue.next_row(self.current_episode_list()?)?,
            PlaybackMode::Season { playback, .. } => {
                let index = playback.queue.entries()[playback.queue.next_index()?];
                let episode = &playback.work.sections[playback.section].episodes[index];
                return Some(episode.title.clone());
            }
            PlaybackMode::Offline { playback, .. } => {
                let index = playback.playlist.next_index()?;
                let row = playback
                    .completed
                    .binary_search_by_key(&index, |entry| entry.index)
                    .ok()?;
                let rows = QueueRows::offline(playback);
                rows.row(self, playback_position(row, rows.len, rows.order))?.1
            }
            PlaybackMode::LocalFile { .. } => return None,
        };
        Some(format!("{} {}", row.number, row.title))
    }

    pub(super) fn step_episode(
        &mut self,
        direction: super::input::Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &self.mode {
            PlaybackMode::Offline { playback, .. } => {
                if let Some(index) = episode_index_in_direction(&playback.playlist, direction) {
                    self.select_cached(index, window, cx);
                }
            }
            PlaybackMode::Season { .. } => self.step_season_episode(direction, window, cx),
            PlaybackMode::Vod { .. } => {
                if let Some(source) = self.current_episode_list()
                    && let Some(list) = self.episode_queue.list(source)
                    && let Some(index) = episode_index_in_direction(list, direction)
                {
                    self.select_episode(source, index, window, cx);
                }
            }
            PlaybackMode::LocalFile { .. } => {}
        }
    }

    fn queue_behavior(&self, behavior: Option<EndBehavior>) -> EndBehavior {
        EndBehavior::resolve(behavior, self.episode_queue.autoplay)
    }

    fn next_queued_part(&self, source: EpisodeList, behavior: EndBehavior) -> Option<&Episode> {
        let list = self.episode_queue.list(source)?;
        let Load::Ready(video) = &self.detail else {
            return None;
        };
        let number = list.current().next_part(
            &video.detail,
            self.selected_part()?,
            behavior,
            list.entries().len(),
        )?;
        self.episode_queue
            .parts
            .as_ref()?
            .entries()
            .iter()
            .find(|entry| entry.link.part == Some(number))
    }

    fn next_target(&self) -> Option<(VideoLink, Option<EpisodeMedia>, Option<&str>)> {
        let behavior = self.queue_behavior(self.end_behavior());
        match &self.mode {
            PlaybackMode::Season { playback, .. } => {
                let queue = &playback.queue;
                let index = queue.finished_index(behavior)?;
                if index == queue.current_index() {
                    return None;
                }
                let episode = &playback.work.sections[playback.section].episodes[queue.entries()[index]];
                let target = EpisodeMedia {
                    bvid: episode.bvid.clone()?,
                    cid: episode.cid?,
                    episode: Some(episode.playback(playback.work.kind)?),
                    restriction: episode.restriction,
                };
                Some((
                    episode.video_link()?,
                    Some(target),
                    episode.cover.as_deref().or(playback.work.cover.as_deref()),
                ))
            }
            PlaybackMode::Vod { .. } => {
                let source = self.current_episode_list()?;
                let list = self.episode_queue.list(source)?;
                let episode = if let Some(part) = self.next_queued_part(source, behavior) {
                    part
                } else if let Some(index) = list.finished_index(behavior) {
                    if index == list.current_index() {
                        return None;
                    }
                    &list.entries()[index]
                } else {
                    if behavior != EndBehavior::Related {
                        return None;
                    }
                    let Load::Ready(video) = &self.detail else {
                        return None;
                    };
                    let card = self.related_cards().iter().find(|card| {
                        card.bvid != video.detail.bvid
                            && !self.episode_queue.related_seen.contains(&card.bvid)
                    })?;
                    let link = VideoLink {
                        id: VideoId::Bv(card.bvid.clone()),
                        part: None,
                        start: Some(Duration::ZERO),
                    };
                    return Some((link, None, card.cover.as_deref()));
                };
                let media = if self.same_video(&episode.link) {
                    let Load::Ready(video) = &self.detail else {
                        return None;
                    };
                    Some(EpisodeMedia {
                        bvid: video.detail.bvid.clone(),
                        cid: video.detail.part(episode.link.part).ok()?.cid,
                        episode: None,
                        restriction: None,
                    })
                } else {
                    None
                };
                Some((episode.link.clone(), media, episode.cover.as_deref()))
            }
            _ => None,
        }
    }

    pub(super) fn prepare_next_episode(&mut self, cx: &mut Context<Self>) {
        let Some(active) = self
            .playback
            .active()
            .filter(|active| matches!(active.progress, super::Progress::Following))
        else {
            return;
        };
        let status = &active.status;
        if status.phase != Phase::Playing || status.confirmed_position.is_none() {
            return;
        }
        let remaining = status.duration - status.position;
        if !(0. ..=15.).contains(&remaining)
            || status.duration <= 0.
            || self.watch.is_private()
            || cx.global::<Incognito>().is_enabled()
            || ui_core::services::CachePolicy::constrained(cx)
            || self.timer.read(cx).waiting_for_end()
            || self.media.access().is_limited()
            || self.interaction.active_cid().is_some()
        {
            self.next_episode = None;
            return;
        }
        let Some((link, media, cover)) = self.next_target() else {
            self.next_episode = None;
            return;
        };
        if self.next_episode.as_ref().is_some_and(|next| next.matches(&link)) {
            return;
        }
        if let Some(cover) = cover {
            ui::warm_finished_recommendation_cover(cover, cx);
        }
        self.next_episode =
            Some(NextEpisode::spawn(link, media, self.api.clone(), cx.background_executor()));
    }

    pub(super) fn finish_episode(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        let behavior = self.end_behavior();
        if behavior == Some(EndBehavior::RepeatCurrent) {
            if self.playback_kind().is_offline() && self.cached_entry(cx).is_none() {
                return false;
            }
            return self.replay(window, cx);
        }
        let Some(window) = window else {
            return false;
        };
        if self.playback_kind().is_offline() {
            return self.finish_cached_episode(behavior, window, cx);
        }
        let behavior = self.queue_behavior(behavior);
        if matches!(self.playback_kind(), PlaybackKind::Season(_)) {
            return self.finish_season_episode(behavior, window, cx);
        }
        if behavior == EndBehavior::Stop {
            return false;
        }
        if behavior == EndBehavior::Related
            && let Load::Ready(video) = &self.detail
        {
            self.episode_queue.related_seen.insert(video.detail.bvid.clone());
        }
        let source = self.current_episode_list();
        if let Some(part) = source.and_then(|source| self.next_queued_part(source, behavior)) {
            self.open_episode(part.playback_link(true), window, cx);
            return true;
        }
        if let Some(source) = source
            && let Some(list) = self.episode_queue.list_mut(source)
        {
            let previous = list.current_index();
            if let Some(episode) = list.on_finished(behavior) {
                let link = episode.playback_link(true);
                let same_entry = previous == list.current_index();
                self.episode_queue.source = Some(source);
                if same_entry
                    && link.part.unwrap_or(NonZeroU32::MIN)
                        == self.selected_part().unwrap_or(NonZeroU32::MIN)
                {
                    self.toggle(window, cx);
                } else {
                    self.open_episode(link, window, cx);
                }
                return true;
            }
        }
        behavior == EndBehavior::Related && self.play_related(window, cx)
    }

    fn play_related(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Load::Ready(video) = &self.detail else {
            return false;
        };
        let bvid = video.detail.bvid.clone();
        let api = self.api.clone();
        let identity = ui_core::feed::BrowseIdentity::recommendations(cx);
        let playback = ui_core::feed::BrowseIdentity::playback(cx);
        let filters = self.related_filters.clone();
        let local = ui_core::feed::LocalBlocks::current(cx).result();
        let seen = self.episode_queue.related_seen.clone();
        let cached = (!self.related_cards().is_empty()).then(|| self.related_cards().to_vec());
        let mut next = self.next_episode.take();
        let client = api.clone();
        self.episode_queue.related_notice = None;
        self.episode_queue.related_request = Some(cx.spawn_in(window, async move |view, cx| {
            let executor = cx.background_executor();
            let entries = executor
                .spawn_read(Priority::Playback, async move {
                    let local = local?;
                    if let Some(mut cards) = cached {
                        cards.retain(|card| card.owner_id.is_none_or(|id| !local.contains(&id)));
                        return Ok(cards);
                    }
                    super::video::related_videos(&client, &bvid, identity, &filters, local.as_ref())
                })
                .await;
            let result = match entries {
                Ok(entries) => {
                    let mut found = None;
                    for bvid in entries
                        .into_iter()
                        .map(|card| card.bvid)
                        .filter(|bvid| !seen.contains(bvid))
                    {
                        let link = VideoLink {
                            id: VideoId::Bv(bvid),
                            part: None,
                            start: Some(Duration::ZERO),
                        };
                        if let Some(prepared) = next.take().filter(|next| next.matches(&link))
                            && let Some(prepared) = prepared.validated().await
                        {
                            found = Some((link, Some(prepared)));
                            break;
                        }
                        let client = api.clone();
                        let candidate = link.id.clone();
                        let detail = executor
                            .spawn_read(Priority::Playback, async move {
                                playback.detail(&client, &candidate)
                            })
                            .await;
                        if detail.is_ok_and(|detail| detail.part(None).is_ok()) {
                            found = Some((link, None));
                            break;
                        }
                    }
                    Ok(found)
                }
                Err(error) => Err(error),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                let queue = &mut view.episode_queue;
                queue.related_request.take();
                if let Ok(Some((link, next))) = result {
                    view.next_episode = next;
                    queue.source = None;
                    queue.autoplay = false;
                    queue.playlist = None;
                    queue.list_origin = None;
                    queue.page_request = None;
                    queue.collection = None;
                    view.open_episode(link, window, cx);
                    return;
                }
                view.exit_fullscreen_on_completion(window, cx);
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    pub(super) fn player_sidebar_episode_tab(&self) -> Option<(SidebarTab, &'static str)> {
        if let Some(cached) = self.mode.cached() {
            return (cached.completed.len() > 1)
                .then_some((SidebarTab::Episodes(EpisodeList::Playlist), "选集"));
        }
        if let Some(season) = self.mode.season() {
            let episodes = season
                .work
                .sections
                .iter()
                .flat_map(|section| &section.episodes)
                .filter(|episode| episode.bvid.is_some())
                .take(2)
                .count();
            return (episodes > 1
                || season.work.seasons.len() > 1
                || season.work.kind != app_core::pgc::SeasonKind::Film)
                .then_some((SidebarTab::Season, "选集"));
        }
        self.current_episode_list()
            .into_iter()
            .chain([EpisodeList::Collection, EpisodeList::Parts, EpisodeList::Playlist])
            .find(|&source| {
                self.episode_queue
                    .list(source)
                    .is_some_and(|list| source == EpisodeList::Collection || list.entries().len() > 1)
            })
            .map(|source| {
                let label = if source == EpisodeList::Collection {
                    "合集"
                } else {
                    "选集"
                };
                (SidebarTab::Episodes(source), label)
            })
    }

    fn episode_context(&self) -> Option<EpisodeContext<'_>> {
        let (tab, label) = self.player_sidebar_episode_tab()?;
        if let Some(season) = self.mode.season() {
            let section = &season.work.sections[season.section];
            let len = section.episodes.len();
            let title = if section.title.is_empty() {
                &season.work.title
            } else {
                &section.title
            };
            return Some(EpisodeContext {
                title,
                position: Some(playback_position(*season.queue.current(), len, season.queue.order())),
                len,
                queue: None,
            });
        }
        let SidebarTab::Episodes(source) = tab else {
            return None;
        };
        let (queue, index) = if let Some(cached) = self.mode.cached() {
            (QueueRows::offline(cached), cached.current_row())
        } else {
            let list = self.episode_queue.list(source)?;
            let queue = QueueRows::online(source, list, self.is_current_episode(&list.current().link));
            (queue, queue.current)
        };
        let title = match source {
            EpisodeList::Collection => self
                .episode_queue
                .collection
                .as_ref()
                .map(|collection| collection.title.as_str()),
            EpisodeList::Parts => Some("分 P 选集"),
            EpisodeList::Playlist => Some(self.episode_queue.playlist_label()),
        }
        .filter(|title| !title.is_empty())
        .unwrap_or(label);
        Some(EpisodeContext {
            title,
            position: index.map(|index| playback_position(index, queue.len, queue.order)),
            len: queue.len,
            queue: Some(queue),
        })
    }

    pub(super) fn episode_summary(&self) -> Option<String> {
        let context = self.episode_context()?;
        Some(format!("{} · {}", context.progress(), context.title))
    }

    pub(super) fn episode_card(
        &self,
        frame: &ScrollFrame<ElementId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let context = self.episode_context()?;
        let palette = self.sidebar_palette();
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .pl_2()
            .min_w_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .child(context.title.to_owned()),
            )
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(rgb(palette.muted))
                    .child(context.progress()),
            )
            .child(
                ui::page::icon_button(
                    "expand-episodes",
                    gpui_kit::assets::IconName::Maximize,
                    "展开全部",
                )
                .flex_none()
                .on_click(cx.listener(|view, _, window, cx| view.open_player_episodes(window, cx))),
            );
        let position = context.position;
        let scroll =
            window.use_keyed_state(("compact-episodes", position.unwrap_or_default()), cx, |_, _| {
                let handle = gpui_kit::UniformListScrollHandle::new();
                handle.scroll_to_item_strict(position.unwrap_or_default(), ScrollStrategy::Center);
                handle
            });
        let scroll = scroll.read(cx).clone();
        let weak = cx.weak_entity();
        let rows = uniform_list("compact-episodes-list", context.len, move |range, window, cx| {
            let Some(owner) = weak.upgrade() else {
                return Vec::new();
            };
            let view = owner.read(cx);
            let Some(context) = view.episode_context() else {
                return Vec::new();
            };
            range
                .filter_map(|position| {
                    let selected = context.position == Some(position);
                    let button = |row| {
                        Self::episode_button_styled(
                            palette,
                            ("compact-episode", position),
                            row,
                            selected,
                            RowStyle::Text,
                            false,
                            window,
                        )
                    };
                    let owner = weak.clone();
                    let choice = if let Some(queue) = context.queue {
                        let (index, row) = queue.row(view, position)?;
                        button(row).on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |view, cx| queue.choose(view, index, window, cx));
                        })
                    } else {
                        let season = view.mode.season()?;
                        let group = season.section;
                        let index = playback_position(position, context.len, season.queue.order());
                        let item = season.work.sections[group].episodes.get(index)?;
                        button(EpisodeRow {
                            cover: None,
                            number: format!("{:02}", position + 1),
                            title: item.title.clone(),
                            duration: (item.duration_ms > 0)
                                .then(|| Duration::from_millis(item.duration_ms)),
                            watch: RowWatch::default(),
                        })
                        .disabled(item.bvid.is_none())
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                view.pick_season_episode(group, index, window, cx)
                            });
                        })
                    };
                    Some(div().w_full().child(choice))
                })
                .collect()
        })
        .w_full()
        .h(ui::rem(context.visible_rows() as f32 * RowStyle::Text.height()))
        .track_scroll(&scroll);
        let rows =
            frame.chain_vertical_scroll("compact-episodes".into(), &scroll.0.borrow().base_handle, rows);
        Some(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .min_w_0()
                .p_1()
                .rounded_md()
                .bg(rgb(palette.ink).opacity(0.045))
                .child(self.split_source(super::player_sidebar::Pane::Episodes, header, cx))
                .child(rows),
        )
    }

    pub(super) fn audio_episode_label(&self) -> Option<&'static str> {
        let (tab, label) = self.player_sidebar_episode_tab()?;
        Some(match tab {
            SidebarTab::Episodes(EpisodeList::Playlist) => self.episode_queue.playlist_label(),
            SidebarTab::Episodes(EpisodeList::Parts) => "分 P",
            SidebarTab::Season => "分集",
            _ => label,
        })
    }

    pub(super) fn reveal_playing_episode(&self, popup: Option<&gpui_kit::UniformListScrollHandle>) {
        let (scroll, position) = match &self.mode {
            PlaybackMode::Season { playback, .. } => {
                if playback.shown_section != playback.section {
                    return;
                }
                (
                    &playback.scroll,
                    playback_position(
                        *playback.queue.current(),
                        playback.work.sections[playback.section].episodes.len(),
                        playback.queue.order(),
                    ),
                )
            }
            PlaybackMode::Offline { playback, .. } => {
                let Some(row) = playback.current_row() else { return };
                (
                    &self.episode_scroll,
                    playback_position(row, playback.completed.len(), playback.playlist.order()),
                )
            }
            PlaybackMode::Vod { .. } => {
                let Some(list) = self
                    .current_episode_list()
                    .and_then(|source| self.episode_queue.list(source))
                else {
                    return;
                };
                (
                    &self.episode_scroll,
                    playback_position(list.current_index(), list.entries().len(), list.order()),
                )
            }
            PlaybackMode::LocalFile { .. } => return,
        };
        let columns = if popup.is_none() && self.player_episodes_visible() {
            self.player_sidebar.episode_columns
        } else {
            1
        };
        popup
            .unwrap_or(scroll)
            .scroll_to_item(position / columns, ScrollStrategy::Nearest);
    }

    pub(super) fn player_episode_list(
        &self,
        tab: SidebarTab,
        layout: EpisodeListLayout<'_>,
        cx: &Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        if let Some(cached) = self.mode.cached() {
            return Some(self.episode_choices(QueueRows::offline(cached), layout, None, cx));
        }
        match tab {
            SidebarTab::Episodes(source) => self
                .episode_queue
                .list(source)
                .map(|list| self.episode_list(source, list, layout, None, cx).into_any_element()),
            SidebarTab::Season => self.season_episodes(layout, None, cx),
            _ => None,
        }
    }

    fn sidebar_tabs(&self) -> SidebarTabs {
        let mut tabs = Vec::new();
        let parts = self.episode_queue.parts.as_ref();
        if let Some(parts) = parts.filter(|list| list.entries().len() > 1) {
            tabs.push((
                SidebarTab::Episodes(EpisodeList::Parts),
                format!("分 P ({})", parts.entries().len()),
            ));
        }
        let kind = self.playback_kind();
        if let PlaybackKind::Season(season) = kind {
            let label = if season == SeasonKind::Course {
                "课程目录"
            } else {
                "分集"
            };
            tabs.push((SidebarTab::Season, label.into()));
        }
        if self.episode_queue.collection.is_some() {
            tabs.push((SidebarTab::Episodes(EpisodeList::Collection), "合集".into()));
        }
        if self
            .episode_queue
            .playlist
            .as_ref()
            .is_some_and(|list| self.episode_queue.list_origin.is_some() || list.entries().len() > 1)
        {
            tabs.push((
                SidebarTab::Episodes(EpisodeList::Playlist),
                self.episode_queue.playlist_label().into(),
            ));
        }
        if self.online_danmaku_list_available() {
            tabs.push((SidebarTab::Danmaku, "弹幕列表".into()));
        }
        if self.captions_available() {
            tabs.push((SidebarTab::Subtitles, "字幕列表".into()));
        }
        let preferred = if matches!(kind, PlaybackKind::Season(_)) {
            Some(SidebarTab::Season)
        } else {
            self.current_episode_list().map(SidebarTab::Episodes)
        };
        SidebarTabs::new(tabs, self.sidebar_tab, preferred)
    }

    pub(super) fn sync_media_episode_neighbors(&self) {
        if let Some(active) = self.playback.active() {
            active.media_track.update_neighbors(self.media_episode_neighbors());
        }
    }

    pub(super) fn media_episode_neighbors(&self) -> Option<app_core::system_media::EpisodeNeighbors> {
        match &self.mode {
            PlaybackMode::Offline { playback, .. } => neighbors(&playback.playlist),
            PlaybackMode::Season { playback, .. } => neighbors(&playback.queue),
            PlaybackMode::Vod { .. } => {
                neighbors(self.episode_queue.list(self.current_episode_list()?)?)
            }
            PlaybackMode::LocalFile { .. } => None,
        }
    }

    pub(super) fn episode_step_available(&self) -> bool {
        matches!(self.playback_kind(), PlaybackKind::Season(_))
            || self
                .mode
                .cached()
                .is_some_and(|cached| cached.playlist.entries().len() > 1)
            || self
                .current_episode_list()
                .and_then(|source| self.episode_queue.list(source))
                .is_some_and(|list| list.entries().len() > 1)
    }

    pub(super) fn keyboard_sidebar_available(&self, in_column: bool) -> bool {
        let tabs = self.sidebar_tabs();
        tabs.items
            .iter()
            .any(|(tab, _)| matches!(tab, SidebarTab::Danmaku | SidebarTab::Subtitles))
            || in_column && !self.related_cards().is_empty()
            || match tabs.selected {
                Some(SidebarTab::Episodes(source)) => self.episode_queue.list(source).is_some(),
                Some(SidebarTab::Season) => self.mode.season().is_some_and(|season| {
                    season.work.sections[season.shown_section]
                        .episodes
                        .iter()
                        .any(|episode| episode.bvid.is_some())
                }),
                _ => false,
            }
    }

    fn sidebar_rows(&self, tab: Option<SidebarTab>, in_column: bool) -> SidebarRows {
        let mut items = Vec::new();
        let mut preferred = None;
        match tab {
            Some(SidebarTab::Episodes(source)) => {
                if let Some(list) = self.episode_queue.list(source) {
                    items.extend(
                        playback_positions(list.entries().len(), list.order())
                            .map(|index| SidebarRow::Episode(source, index)),
                    );
                    if self.is_current_episode(&list.current().link) {
                        preferred = Some(SidebarRow::Episode(source, list.current_index()));
                    }
                }
            }
            Some(SidebarTab::Season) => {
                if let Some(season) = self.mode.season() {
                    let section = season.shown_section;
                    let episodes = &season.work.sections[section].episodes;
                    items.extend(
                        playback_positions(episodes.len(), season.queue.order())
                            .filter(|&index| episodes[index].bvid.is_some())
                            .map(|index| SidebarRow::Season { section, index }),
                    );
                    if season.section == section {
                        preferred = Some(SidebarRow::Season { section, index: *season.queue.current() });
                    }
                }
            }
            Some(SidebarTab::Danmaku | SidebarTab::Subtitles) => {
                return SidebarRows { items, current: 0, preferred_playback: None };
            }
            None => {}
        }
        SidebarRows::new(
            items,
            self.related_cards().iter().map(|card| card.bvid.clone()),
            in_column,
            preferred.as_ref(),
            self.sidebar_cursor.as_ref(),
        )
    }

    pub(super) fn sidebar_open_label(&self, cx: &gpui_kit::App) -> &'static str {
        if self.player_subtitles_visible() {
            return "定位字幕";
        }
        let tabs = self.sidebar_tabs();
        match tabs.selected {
            Some(SidebarTab::Danmaku) => "定位弹幕",
            Some(SidebarTab::Subtitles) => "定位字幕",
            None if tabs.collapsible && !self.has_sidebar_column(cx) => "展开列表",
            _ => "播放",
        }
    }

    pub(super) fn sidebar_command_available(
        &self,
        command: SidebarCommand,
        window: &Window,
        cx: &gpui_kit::App,
    ) -> bool {
        if self.player_subtitles_visible() {
            return self.player_sidebar_focus.is_focused(window)
                && matches!(
                    command,
                    SidebarCommand::Previous | SidebarCommand::Next | SidebarCommand::Open
                )
                && self.has_subtitle_rows();
        }
        if let SidebarCommand::JumpTo(section) = command {
            return self.can_jump_sidebar_section(section, window, cx);
        }
        if !self.episodes_focus.is_focused(window) || ui::player::input::editing_input(window) {
            return false;
        }
        let in_column = self.has_sidebar_column(cx);
        let tabs = self.sidebar_tabs();
        if matches!(command, SidebarCommand::PreviousTab | SidebarCommand::NextTab) {
            return tabs.cycle(in_column, command == SidebarCommand::PreviousTab) != tabs.selected;
        }
        if tabs.selected == Some(SidebarTab::Danmaku) {
            return command != SidebarCommand::Enqueue && self.has_keyboard_danmaku();
        }
        if tabs.selected == Some(SidebarTab::Subtitles) {
            return command != SidebarCommand::Enqueue && self.has_subtitle_rows();
        }
        if !in_column && tabs.collapsible && tabs.selected.is_none() {
            return command == SidebarCommand::Open;
        }
        let row = self.keyboard_sidebar_row(in_column, window);
        if command == SidebarCommand::Enqueue {
            return matches!(row, Some(SidebarRow::Related(_))) && self.current_episode_list().is_some();
        }
        row.is_some()
    }

    fn can_jump_sidebar_section(
        &self,
        section: SidebarSection,
        window: &Window,
        cx: &gpui_kit::App,
    ) -> bool {
        let Some(target) = self.sidebar_section_target(section, window, cx) else {
            return false;
        };
        self.keyboard_sidebar_row(self.has_sidebar_column(cx), window).as_ref() != Some(&target)
    }

    fn sidebar_section_target(
        &self,
        section: SidebarSection,
        window: &Window,
        cx: &gpui_kit::App,
    ) -> Option<SidebarRow> {
        if !self.sidebar_available(window)
            || !self.episodes_focus.contains_focused(window, cx)
            || ui::player::input::editing_input(window)
        {
            return None;
        }
        let in_column = self.has_sidebar_column(cx);
        self.sidebar_rows(self.sidebar_tabs().selected, in_column)
            .jump_target(section)
    }

    pub(crate) fn keyboard_sidebar_row(&self, in_column: bool, window: &Window) -> Option<SidebarRow> {
        if !self.episodes_focus.is_focused(window) {
            return None;
        }
        let tab = self.sidebar_tabs().selected;
        if let Some(row) = &self.sidebar_cursor {
            let visible = match row {
                SidebarRow::Episode(source, index) => {
                    tab == Some(SidebarTab::Episodes(*source))
                        && self
                            .episode_queue
                            .list(*source)
                            .is_some_and(|list| *index < list.entries().len())
                }
                SidebarRow::Season { section, index } => {
                    tab == Some(SidebarTab::Season)
                        && self.mode.season().is_some_and(|season| {
                            *section == season.shown_section
                                && season.work.sections[*section]
                                    .episodes
                                    .get(*index)
                                    .is_some_and(|item| item.bvid.is_some())
                        })
                }
                SidebarRow::Related(id) => {
                    in_column
                        && !matches!(tab, Some(SidebarTab::Danmaku | SidebarTab::Subtitles))
                        && self.related_cards().iter().any(|card| card.bvid == *id)
                }
            };
            if visible {
                return Some(row.clone());
            }
        }
        let rows = self.sidebar_rows(tab, in_column);
        rows.items.into_iter().nth(rows.current)
    }

    pub(super) fn prepare_keyboard_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let in_column = self.has_sidebar_column(cx);
        let tabs = self.sidebar_tabs();
        if tabs.selected == Some(SidebarTab::Danmaku) {
            self.prepare_sidebar_danmaku(cx);
            self.rail_scroll(cx).1.clone().scroll_to(window, cx);
        } else {
            let rows = self.sidebar_rows(tabs.selected, in_column);
            self.sidebar_cursor = rows.items.into_iter().nth(rows.current);
            self.reveal_keyboard_sidebar_row(window, cx);
        }
        cx.notify();
    }

    pub(super) fn episode_scroll_handle(&self) -> ScrollHandle {
        self.episode_scroll.0.borrow().base_handle.clone()
    }

    fn reveal_keyboard_sidebar_row(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal_related_row.set(false);
        match &self.sidebar_cursor {
            Some(SidebarRow::Related(_)) => {
                self.reveal_related_row.set(true);
                return;
            }
            Some(SidebarRow::Episode(source, index)) => {
                if let Some(list) = self.episode_queue.list(*source) {
                    self.episode_scroll.scroll_to_item(
                        episode_scroll_row(
                            *index,
                            list.entries().len(),
                            list.order(),
                            self.page_episode_columns(SidebarTab::Episodes(*source)),
                        ),
                        ScrollStrategy::Nearest,
                    );
                }
            }
            Some(SidebarRow::Season { section, index }) => {
                if let Some(season) = self.mode.season() {
                    season.scroll.scroll_to_item(
                        episode_scroll_row(
                            *index,
                            season.work.sections[*section].episodes.len(),
                            season.queue.order(),
                            self.page_episode_columns(SidebarTab::Season),
                        ),
                        ScrollStrategy::Nearest,
                    );
                }
            }
            None => {}
        }
        self.rail_scroll(cx).1.clone().scroll_to(window, cx);
    }

    pub(super) fn keyboard_sidebar(&self, rail: Div, cx: &Context<Self>) -> Stateful<Div> {
        let rail = rail.id("player-right-sidebar");
        if !self.keyboard_sidebar_available(self.has_sidebar_column(cx)) {
            return rail;
        }
        rail.key_context("RightSidebar PlayerLists")
            .track_focus(&self.episodes_focus)
            .when(!self.player_window.in_pip(), |rail| {
                rail.on_any_mouse_down(ui_kit::ui::player::input::keep_player_focus_on_pointer(
                    self.focus.clone(),
                ))
            })
            .anchor_scroll(Some(self.rail_scroll(cx).1.clone()))
            .on_action(cx.listener(|view, command: &SidebarCommand, window, cx| {
                view.keyboard_sidebar_action(*command, window, cx);
            }))
    }

    pub(super) fn focus_sidebar_row(
        &mut self,
        row: SidebarRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(row, SidebarRow::Related(_))
            && matches!(self.sidebar_tab, Some(SidebarTab::Danmaku | SidebarTab::Subtitles))
        {
            self.select_sidebar_tab(None, cx);
        }
        self.sidebar_cursor = Some(row);
        window.focus(&self.episodes_focus, cx);
        self.reveal_keyboard_sidebar_row(window, cx);
        cx.notify();
    }

    fn keyboard_sidebar_action(
        &mut self,
        command: SidebarCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let SidebarCommand::JumpTo(section) = command {
            let Some(row) = self.sidebar_section_target(section, window, cx) else {
                cx.propagate();
                return;
            };
            self.focus_sidebar_row(row, window, cx);
            return;
        }
        if !self.episodes_focus.is_focused(window) || ui::player::input::editing_input(window) {
            cx.propagate();
            return;
        }
        let in_column = self.has_sidebar_column(cx);
        let tabs = self.sidebar_tabs();
        let active = tabs.selected;
        if matches!(command, SidebarCommand::PreviousTab | SidebarCommand::NextTab) {
            let next = tabs.cycle(in_column, command == SidebarCommand::PreviousTab);
            if next != active {
                self.select_sidebar_tab(next, cx);
                self.prepare_keyboard_sidebar(window, cx);
            }
            return;
        }
        if active == Some(SidebarTab::Danmaku) {
            self.keyboard_danmaku_action(command, window, cx);
            return;
        }
        if active == Some(SidebarTab::Subtitles) {
            self.keyboard_subtitle_action(command, window, cx);
            return;
        }
        if !in_column && tabs.collapsible && active.is_none() && command == SidebarCommand::Open {
            self.select_sidebar_tab(Some(tabs.items[0].0), cx);
            self.prepare_keyboard_sidebar(window, cx);
            return;
        }
        let rows = self.sidebar_rows(active, in_column);
        let current = match command {
            SidebarCommand::Previous => rows.current.saturating_sub(1),
            SidebarCommand::Next => (rows.current + 1).min(rows.items.len().saturating_sub(1)),
            _ => rows.current,
        };
        let Some(row) = rows.items.into_iter().nth(current) else {
            return;
        };
        self.sidebar_cursor = Some(row.clone());
        match command {
            SidebarCommand::Open => self.open_sidebar_row(row, window, cx),
            SidebarCommand::Enqueue => {
                if let SidebarRow::Related(id) = row
                    && let Some(card) = self.related_cards().iter().find(|card| card.bvid == id)
                {
                    self.enqueue_related(card.clone());
                    self.refresh_episode_history(cx);
                }
            }
            _ => {}
        }
        self.reveal_keyboard_sidebar_row(window, cx);
        cx.notify();
    }

    fn open_sidebar_row(&mut self, row: SidebarRow, window: &mut Window, cx: &mut Context<Self>) {
        match row {
            SidebarRow::Episode(source, index) => {
                self.select_episode(source, index, window, cx);
            }
            SidebarRow::Season { section, index } => {
                self.pick_season_episode(section, index, window, cx);
            }
            SidebarRow::Related(id) => {
                if let Some(card) = self.related_cards().iter().find(|card| card.bvid == id) {
                    cx.emit(OpenRelated { card: card.clone(), action: RelatedAction::Play });
                }
                return;
            }
        }
        match self.playback {
            PlaybackSession::Idle
            | PlaybackSession::PendingAutoplay
            | PlaybackSession::PendingRestart(_)
            | PlaybackSession::HistoryDeferred { .. }
            | PlaybackSession::Failed { .. } => self.toggle(window, cx),
            PlaybackSession::Active { .. } => {
                self.media_command(super::TrackCommand::System(MediaCommand::Play), window, cx)
            }
            PlaybackSession::Resolving { .. } | PlaybackSession::SuspendedHot { .. } => {}
        }
    }

    fn enqueue_related(&mut self, card: VideoCard) {
        let Some(source) = self.current_episode_list() else {
            return;
        };
        let queue = &mut self.episode_queue;
        let Some(list) = queue.list(source) else {
            return;
        };
        if list
            .entries()
            .iter()
            .any(|entry| entry.link.id.bvid().as_deref() == Some(&card.bvid))
        {
            queue.related_notice = Some("此视频已在播放列表中。".into());
            return;
        }
        let episode = Episode {
            cover: card.cover,
            cid: None,
            link: VideoLink {
                id: VideoId::Bv(card.bvid),
                part: None,
                start: None,
            },
            title: card.title,
            duration: card.duration,
        };
        if source != EpisodeList::Playlist {
            queue.playlist = Some(list.clone());
            queue.list_origin = None;
            queue.page_request = None;
            queue.history.playlist = EpisodeHistory::default();
        }
        if let Some(playlist) = &mut queue.playlist {
            playlist.append(episode);
            queue.playlist_has_covers = has_independent_covers(playlist);
            queue.source = Some(EpisodeList::Playlist);
            queue.autoplay = true;
            queue.related_seen.clear();
            queue.cancel_related();
            queue.related_notice = Some("已添加到播放列表。".into());
        }
    }

    fn select_sidebar_tab(&mut self, tab: Option<SidebarTab>, cx: &mut Context<Self>) {
        if let Some(SidebarTab::Episodes(source)) = tab
            && self
                .episode_queue
                .list(source)
                .is_some_and(|list| self.is_current_episode(&list.current().link))
        {
            self.episode_queue.source = Some(self.episode_queue.selection_source(source));
            self.sync_media_episode_neighbors();
        }
        self.sidebar_tab = tab;
        self.sidebar_cursor = None;
        self.reveal_related_row.set(false);
        if tab == Some(SidebarTab::Danmaku) {
            self.prepare_sidebar_danmaku(cx);
        } else {
            self.episode_scroll = Default::default();
            self.episode_queue.reveal_current.set(true);
            if matches!(tab, Some(SidebarTab::Episodes(_) | SidebarTab::Season)) {
                self.request_episode_history(cx);
            }
        }
        cx.notify();
    }

    fn episode_display(&self, tab: SidebarTab) -> Option<EpisodeDisplay> {
        let default = match tab {
            SidebarTab::Season if self.mode.season().is_some_and(|season| !season.is_course()) => {
                EpisodeDisplay::Grid
            }
            SidebarTab::Episodes(EpisodeList::Collection) => EpisodeDisplay::Horizontal,
            _ => return None,
        };
        Some(self.episode_queue.page_display.unwrap_or(default))
    }

    fn page_episode_columns(&self, tab: SidebarTab) -> usize {
        if self.episode_display(tab) == Some(EpisodeDisplay::Grid) {
            PAGE_GRID_COLUMNS
        } else {
            1
        }
    }

    fn row_style(&self, source: QueueSource, in_player: bool) -> RowStyle {
        if self.media_prefs.playlist_covers
            && let QueueSource::Online(source) = source
            && self.episode_queue.has_covers(source)
        {
            RowStyle::Thumbnail
        } else if in_player {
            RowStyle::PlayerText
        } else {
            RowStyle::Text
        }
    }

    pub(super) fn episode_lists(
        &mut self,
        in_column: bool,
        frame: &ScrollFrame<ElementId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let tabs = self.sidebar_tabs();
        if tabs.selected == Some(SidebarTab::Subtitles) {
            self.prepare_subtitle_list(window, cx);
        }
        let related_status = if self.episode_queue.related_request.is_some() {
            Some("正在查找相关推荐…")
        } else {
            self.episode_queue.related_notice.as_deref()
        };
        if tabs.items.is_empty() && related_status.is_none() {
            return None;
        }
        let selected = tabs.selected;
        let scale = ui::scale(window);
        let maximum = (self.content_height * 0.72).max(MIN_SIDEBAR_LIST_HEIGHT);
        let season_with_recommendations = self.mode.season().filter(|season| !season.is_course());
        let style = match selected {
            Some(SidebarTab::Episodes(source)) => self.row_style(QueueSource::Online(source), false),
            _ => RowStyle::Text,
        };
        let columns = selected.map_or(1, |tab| self.page_episode_columns(tab));
        let default_height = match selected {
            _ if columns > 1 => grid_height(SEASON_VISIBLE_ROWS * columns, columns) * scale,
            Some(SidebarTab::Season) => season_with_recommendations.map_or(maximum, |season| {
                season.episode_list_height(Some(SEASON_VISIBLE_ROWS)) * scale
            }),
            Some(SidebarTab::Danmaku) => 5. * SIDEBAR_ROW_HEIGHT * scale,
            Some(SidebarTab::Subtitles) => 280. * scale,
            _ => style.list_height(4) * scale,
        }
        .clamp(MIN_SIDEBAR_LIST_HEIGHT, maximum);
        let list_maximum = match selected {
            Some(tab) if columns > 1 => {
                let len = match tab {
                    SidebarTab::Season => season_with_recommendations
                        .map_or(0, |season| season.work.sections[season.shown_section].episodes.len()),
                    SidebarTab::Episodes(source) => {
                        self.episode_queue.list(source).map_or(0, |list| list.entries().len())
                    }
                    _ => 0,
                };
                (grid_height(len, columns) * scale).min(maximum)
            }
            Some(SidebarTab::Episodes(source)) => {
                self.episode_queue.list(source).map_or(default_height, |list| {
                    (style.list_height(list.entries().len()) * scale).min(maximum)
                })
            }
            Some(SidebarTab::Season) => season_with_recommendations.map_or(maximum, |season| {
                (season.episode_list_height(None) * scale).clamp(MIN_SIDEBAR_LIST_HEIGHT, maximum)
            }),
            _ => maximum,
        };
        let resizable = in_column
            && match selected {
                Some(SidebarTab::Episodes(_)) => list_maximum > default_height,
                Some(SidebarTab::Season) => {
                    season_with_recommendations.is_none() || list_maximum > default_height
                }
                Some(SidebarTab::Danmaku | SidebarTab::Subtitles) => true,
                _ => false,
            };
        let height = cx
            .try_global::<SidebarListHeight>()
            .and_then(|height| height.0)
            .map(|height| height.clamp(MIN_SIDEBAR_LIST_HEIGHT, maximum))
            .filter(|height| resizable && *height <= list_maximum)
            .unwrap_or(default_height);
        let splitter = resizable.then(|| {
            div().relative().h(px(8.)).child(vertical_split_handle(
                "episode-list-height",
                px(height),
                self.palette,
                window,
                cx,
                move |_: &mut Self, height, _, cx| {
                    let next =
                        SidebarListHeight(height.map(|height| {
                            f32::from(height).clamp(MIN_SIDEBAR_LIST_HEIGHT, list_maximum)
                        }));
                    if cx.try_global::<SidebarListHeight>() != Some(&next) {
                        cx.set_global(next);
                        cx.notify();
                    }
                },
            ))
        });
        let keyboard_focus = self.episodes_focus.is_focused(window);
        let keyboard_row = self.keyboard_sidebar_row(in_column, window);
        let collapsible = tabs.collapsible;
        let bounded = |tab| EpisodeListLayout::Bounded { height, frame, tab };
        let lists = div()
            .id("player-episodes-region")
            .flex()
            .flex_col()
            .gap_2()
            .when(!tabs.items.is_empty(), |panel| {
                panel.child(
                    ui::player::sidebar_tabs(self.palette)
                        .relative()
                        .children(self.sidebar_heading_hint(cx))
                        .when(!in_column && collapsible && selected.is_none(), |tabs| {
                            tabs.children(crate::guide::sidebar_open_cap(&self.list_hints, cx))
                        })
                        .children(tabs.items.into_iter().enumerate().map(|(index, (tab, title))| {
                            ui::chip(
                                ("player-sidebar-tab", index),
                                title,
                                Some(tab) == selected,
                                self.palette,
                            )
                            .when(keyboard_focus && Some(tab) == selected, |chip| {
                                chip.bg(self.palette.accent_fill(0.22))
                            })
                            .when(collapsible, |chip| chip.aria_expanded(Some(tab) == selected))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let tabs = view.sidebar_tabs();
                                view.select_sidebar_tab(tabs.selection_after_click(tab), cx);
                            }))
                        })),
                )
            })
            .children(match selected {
                Some(SidebarTab::Episodes(source)) => self.episode_queue.list(source).map(|list| {
                    self.episode_list(
                        source,
                        list,
                        bounded(SidebarTab::Episodes(source)),
                        keyboard_row.as_ref(),
                        cx,
                    )
                    .into_any_element()
                }),
                Some(SidebarTab::Season) => {
                    self.season_episodes(bounded(SidebarTab::Season), keyboard_row.as_ref(), cx)
                }
                Some(SidebarTab::Danmaku) => self
                    .sidebar_danmaku_list(
                        (in_column || collapsible).then_some(height),
                        keyboard_focus,
                        frame,
                        cx,
                    )
                    .map(IntoElement::into_any_element),
                Some(SidebarTab::Subtitles) => {
                    Some(self.subtitle_list(Some(height), Some(frame), cx).into_any_element())
                }
                None => None,
            })
            .children(splitter);
        Some(lists.children(related_status.map(|status| {
            div()
                .text_sm()
                .text_color(rgb(self.palette.muted))
                .child(status.to_string())
        })))
    }

    fn queue_order(&self) -> Option<Order> {
        Some(match &self.mode {
            PlaybackMode::Season { playback, .. } => playback.queue.order(),
            PlaybackMode::Offline { playback, .. } => playback.playlist.order(),
            PlaybackMode::Vod { .. } => self.episode_queue.list(self.current_episode_list()?)?.order(),
            PlaybackMode::LocalFile { .. } => return None,
        })
    }

    pub(super) fn set_queue_order(&mut self, order: Order, cx: &mut Context<Self>) {
        if let Some(season) = self.mode.season_mut() {
            season.queue.set_order(order);
            season.scroll = gpui_kit::UniformListScrollHandle::new();
        } else if let Some(cached) = self.mode.cached_mut() {
            cached.playlist.set_order(order);
        } else if let Some(source) = self.current_episode_list()
            && let Some(list) = self.episode_queue.list_mut(source)
        {
            list.set_order(order);
        }
        self.episode_queue.reveal_current.set(true);
        self.sync_media_episode_neighbors();
        cx.notify();
    }

    fn select_policy(&mut self, behavior: EndBehavior, cx: &mut Context<Self>) {
        self.repeat_current = None;
        self.edit_options(cx, |options| options.end_behavior = Some(behavior));
    }

    fn queue_label(order: Option<Order>, behavior: EndBehavior) -> String {
        let policy = AUDIO_POLICIES
            .iter()
            .find(|(value, _)| *value == behavior)
            .map_or("连播推荐", |item| item.1);
        match ORDERS.iter().find(|(value, _)| Some(*value) == order) {
            Some((_, label)) => format!("{label} · {policy}"),
            None => policy.into(),
        }
    }

    pub(super) fn queue_summary(&self) -> String {
        Self::queue_label(
            self.queue_order().filter(|_| self.episode_step_available()),
            self.queue_behavior(self.end_behavior()),
        )
    }

    pub(super) fn audio_queue_controls(&self, cx: &Context<Self>) -> Option<Div> {
        if !self.media.audio_only {
            return None;
        }
        self.player_sidebar_episode_tab()?;
        let order = self.queue_order()?;
        let behavior = self.queue_behavior(self.end_behavior());
        let owner = cx.weak_entity();
        let button = Button::new("queue-settings")
            .ghost()
            .small()
            .label(Self::queue_label(Some(order), behavior))
            .tooltip("播放顺序与循环")
            .dropdown_caret(true);
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_end()
                .when_some(self.mode.cached(), |row, cache| {
                    let count = cache.completed.len();
                    row.children(cache.current_row().map(|index| {
                        let position = playback_position(index, count, order) + 1;
                        div()
                            .flex_1()
                            .pl_2()
                            .text_xs()
                            .font_features(ui::tabular_numbers())
                            .child(format!("播放列表  {position}/{count}"))
                    }))
                })
                .child(button.dropdown_menu_with_anchor(Anchor::BottomCenter, move |mut menu, _, _| {
                    for (value, label) in ORDERS {
                        let owner = owner.clone();
                        menu = menu.item(PopupMenuItem::new(label).checked(order == value).on_click(
                            move |_, _, cx| {
                                let _ = owner.update(cx, |view, cx| view.set_queue_order(value, cx));
                            },
                        ));
                    }
                    menu = menu.separator();
                    for (value, label) in AUDIO_POLICIES {
                        let owner = owner.clone();
                        menu = menu.item(PopupMenuItem::new(label).checked(behavior == value).on_click(
                            move |_, _, cx| {
                                let _ = owner.update(cx, |view, cx| view.select_policy(value, cx));
                            },
                        ));
                    }
                    menu
                })),
        )
    }

    pub(super) fn queue_options(&self, cx: &Context<Self>) -> Div {
        let palette = self.palette.player();
        let selected = self.queue_behavior(self.end_behavior());
        let order = self.queue_order().filter(|_| self.episode_step_available());
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(ui::player::menu_heading("播完后", palette))
            .children(AUDIO_POLICIES.map(|(behavior, label)| {
                let icon = match behavior {
                    EndBehavior::Advance | EndBehavior::Related => "skip-next",
                    EndBehavior::RepeatCurrent => "repeat",
                    EndBehavior::RepeatList => "list-video",
                    EndBehavior::Stop => "pause",
                };
                ui::player::menu_choice(label, selected == behavior, palette, div().child(label))
                    .icon(Icon::empty().path(format!("iconoir/{icon}.svg")).size(ui::rem(16.)))
                    .accessibility_label(label)
                    .on_click(cx.listener(move |view, _, _, cx| view.select_policy(behavior, cx)))
            }))
            .when_some(order, |panel, order| {
                panel.child(
                    self.option_row("播放顺序")
                        .mt_1()
                        .pt_2()
                        .border_t_1()
                        .border_color(rgb(palette.border))
                        .justify_between()
                        .child(ui::settings::segmented_control(
                            "queue-order",
                            ORDERS.map(|(_, label)| label),
                            ORDERS.iter().position(|(value, _)| *value == order),
                            false,
                            cx.listener(move |view, &index: &usize, _, cx| {
                                let next = ORDERS[index].0;
                                if next != order {
                                    view.set_queue_order(next, cx);
                                }
                            }),
                            cx,
                        )),
                )
            })
    }

    fn episode_list(
        &self,
        source: EpisodeList,
        list: &Playlist<Episode>,
        layout: EpisodeListLayout<'_>,
        keyboard_row: Option<&SidebarRow>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let palette = layout.palette(self);
        let current = self.is_current_episode(&list.current().link);
        let previous = list.previous_index();
        let next = list.next_index();
        let reverse = list.order() == Order::Reverse;
        let shuffle = list.order() == Order::Shuffle;
        let weak = cx.weak_entity();
        let collection = self
            .episode_queue
            .collection
            .as_ref()
            .filter(|_| source == EpisodeList::Collection);
        let title = collection
            .map(|collection| collection.title.as_str())
            .filter(|title| !title.is_empty());
        let heading = title.filter(|_| layout.in_player_sidebar());
        let title = title.filter(|_| !layout.in_player_sidebar());
        let len = list.entries().len();
        let columns = layout.columns(self);
        if matches!(layout, EpisodeListLayout::Bounded { .. })
            && current
            && self.episode_queue.reveal_current.replace(false)
        {
            self.episode_scroll.scroll_to_item(
                episode_scroll_row(list.current_index(), len, list.order(), columns),
                ScrollStrategy::Nearest,
            );
        }
        let history = self.episode_queue.history(source);
        let last_watched = history.latest().map(|index| {
            let label = match history.status(index) {
                Some(Progress::Elapsed(time)) => format!(
                    "定位到上次观看 · 第 {} 集 {}",
                    index + 1,
                    super::timestamp(time.as_secs_f64())
                ),
                _ => format!("定位到上次观看 · 第 {} 集", index + 1),
            };
            let handle = match layout {
                EpisodeListLayout::Popover(handle) => handle,
                _ => &self.episode_scroll,
            };
            (handle.clone(), episode_scroll_row(index, len, list.order(), columns), label)
        });
        let count = if current {
            format!("{}/{len}", playback_position(list.current_index(), len, list.order()) + 1)
        } else if source == EpisodeList::Parts {
            format!("共 {len} P")
        } else {
            format!("共 {len} 集")
        };
        let collection_link = collection
            .and_then(|collection| Some((collection.id?, collection.owner, collection.title.clone())));
        div()
            .id(source.id())
            .flex()
            .flex_col()
            .gap_1()
            .when(layout.in_player_sidebar(), |list| list.min_h_0().flex_1())
            .children(heading.map(|title| {
                div()
                    .px_2()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(palette.ink))
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(title.to_owned())
            }))
            .child(episode_toolbar(
                count,
                title,
                div()
                    .children(
                        [
                            ("previous", "skip-prev", "上一集", previous),
                            ("next", "skip-next", "下一集", next),
                        ]
                        .map(|(id, icon, label, target)| {
                            let shortcut = if id == "previous" {
                                ui_core::shortcuts::Shortcut::PreviousEpisode
                            } else {
                                ui_core::shortcuts::Shortcut::NextEpisode
                            };
                            let button = match target.and_then(|_| self.shortcut_hints.get(shortcut)) {
                                Some(key) => ui_kit::ui::player::sidebar_tool_control(
                                    id,
                                    ui_kit::ui::keycaps::hint_cap(key, 1., cx),
                                    label,
                                ),
                                None => sidebar_tool_button(id, icon, label),
                            }
                            .when_some(self.shortcut_label(shortcut, cx), |button, key| {
                                button.tooltip(format!("{label}  [{key}]"))
                            });
                            match target {
                                Some(target) => {
                                    button.on_click(cx.listener(move |view, _, window, cx| {
                                        view.select_episode(source, target, window, cx);
                                    }))
                                }
                                None => button.disabled(true),
                            }
                        }),
                    )
                    .child(
                        sidebar_tool_button(
                            "episode-order",
                            if reverse { "sort-descending" } else { "repeat" },
                            "播放顺序",
                        )
                        .when(reverse, |button| {
                            button
                                .bg(palette.selection_fill())
                                .text_color(rgb(palette.selection_ink()))
                        })
                        .dropdown_menu_with_anchor(
                            Anchor::BottomCenter,
                            move |mut menu, _, _| {
                                for (action, label) in [
                                    (ListAction::All, "播放全部"),
                                    (ListAction::Continue, "继续播放"),
                                    (ListAction::Reverse, "倒序播放"),
                                ] {
                                    let weak = weak.clone();
                                    menu = menu.item(
                                        PopupMenuItem::new(label)
                                            .checked(reverse && action == ListAction::Reverse)
                                            .on_click(move |_, window, cx| {
                                                let _ = weak.update(cx, |view, cx| {
                                                    view.start_episode_list(source, action, window, cx);
                                                });
                                            }),
                                    );
                                }
                                let weak = weak.clone();
                                menu.item(PopupMenuItem::new("随机播放").checked(shuffle).on_click(
                                    move |_, _, cx| {
                                        let _ = weak.update(cx, |view, cx| {
                                            view.episode_queue.source = Some(source);
                                            view.episode_queue.autoplay = true;
                                            view.set_queue_order(Order::Shuffle, cx);
                                        });
                                    },
                                ))
                            },
                        ),
                    )
                    .children(last_watched.map(|(scroll, row, label)| {
                        sidebar_tool_button("last-watched", "clock", "定位到上次观看")
                            .tooltip(label)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                scroll.scroll_to_item(row, ScrollStrategy::Nearest);
                                cx.notify();
                            }))
                    }))
                    .children(collection_link.map(|(id, owner, title)| {
                        sidebar_tool_button("open-collection", "external-link", "查看合集").on_click(
                            cx.listener(move |_, _, _, cx| {
                                cx.emit(SeasonEvent::Collection { id, owner, title: title.clone() });
                            }),
                        )
                    }))
                    .children(layout.display_switch(self, cx))
                    .when(columns == 1 && self.episode_queue.has_covers(source), |actions| {
                        let show = self.media_prefs.playlist_covers;
                        let (icon, label) = if show {
                            ("menu", "切换为纯文字列表")
                        } else {
                            ("image", "切换为缩略图列表")
                        };
                        let scroll = match layout {
                            EpisodeListLayout::Popover(handle) => handle,
                            _ => &self.episode_scroll,
                        }
                        .0
                        .borrow()
                        .base_handle
                        .clone();
                        let in_player = layout.in_player_sidebar();
                        actions.child(sidebar_tool_button("playlist-view", icon, label).on_click(
                            cx.listener(move |view, _, _, cx| {
                                let source = QueueSource::Online(source);
                                let before = view.row_style(source, in_player).height();
                                view.media_prefs.playlist_covers = !show;
                                let after = view.row_style(source, in_player).height();
                                let mut offset = scroll.offset();
                                offset.y *= (after + EPISODE_ROW_GAP) / (before + EPISODE_ROW_GAP);
                                scroll.set_offset(offset);
                                cx.emit(MediaChange::PlaylistCovers(!show));
                                cx.notify();
                            }),
                        ))
                    }),
                palette,
            ))
            .child(self.episode_choices(
                QueueRows::online(source, list, current),
                layout,
                keyboard_row,
                cx,
            ))
    }

    pub(super) fn episode_grid(
        &self,
        layout: EpisodeListLayout<'_>,
        len: usize,
        queue: Option<QueueRows>,
        keyboard_row: Option<&SidebarRow>,
        cx: &Context<Self>,
    ) -> gpui_kit::UniformList {
        let palette = layout.palette(self);
        let columns = layout.columns(self);
        let focused = keyboard_row.cloned();
        let page = matches!(layout, EpisodeListLayout::Bounded { .. });
        let gap = if page { PAGE_GRID_GAP } else { GRID_ROW_GAP };
        let owner = cx.weak_entity();
        uniform_list("episode-grid", len.div_ceil(columns), move |range, _, cx| {
            let Some(view) = owner.upgrade() else {
                return Vec::new();
            };
            let view = view.read(cx);
            let cell = |position: usize| {
                let owner = owner.clone();
                if let Some(queue) = queue {
                    let (index, row) = queue.row(view, position)?;
                    let focus = match queue.source {
                        QueueSource::Online(source) => {
                            focused == Some(SidebarRow::Episode(source, index))
                        }
                        QueueSource::Offline => false,
                    };
                    return Some(
                        ui::chip(
                            ("grid-episode", position),
                            if page {
                                format!("第 {} 集", index + 1)
                            } else {
                                row.number
                            },
                            queue.current == Some(index),
                            palette,
                        )
                        .when(page && queue.current != Some(index), |button| {
                            button.border_1().border_color(palette.panel_border())
                        })
                        .when(focus, |button| button.border_1().border_color(rgb(palette.accent)))
                        .tooltip(row.title)
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |view, cx| queue.choose(view, index, window, cx));
                        }),
                    );
                }
                let season = view.mode.season()?;
                let group = season.shown_section;
                let index = playback_position(position, len, season.queue.order());
                let item = season.work.sections[group].episodes.get(index)?;
                let selected = group == season.section && *season.queue.current() == index;
                Some(
                    ui::chip(
                        ("grid-episode", position),
                        if page {
                            format!("第 {} 话", index + 1)
                        } else {
                            format!("{:02}", position + 1)
                        },
                        selected,
                        palette,
                    )
                    .when(page && !selected, |button| {
                        button.border_1().border_color(palette.panel_border())
                    })
                    .when(focused == Some(SidebarRow::Season { section: group, index }), |button| {
                        button.border_1().border_color(rgb(palette.accent))
                    })
                    .tooltip(item.title.clone())
                    .disabled(item.bvid.is_none())
                    .on_click(move |_, window, cx| {
                        let _ = owner
                            .update(cx, |view, cx| view.pick_season_episode(group, index, window, cx));
                    }),
                )
            };
            range
                .map(|row| {
                    div()
                        .flex()
                        .w_full()
                        .gap(ui::rem(gap))
                        .pb(ui::rem(gap))
                        .children((0..columns).map(|col| {
                            let position = row * columns + col;
                            div().flex_1().min_w_0().children(
                                (position < len).then(|| cell(position)).flatten().map(|button| {
                                    button.w_full().px_0().h(ui::rem(GRID_ROW_PITCH - gap))
                                }),
                            )
                        }))
                })
                .collect()
        })
    }

    pub(super) fn episode_choices(
        &self,
        queue: QueueRows,
        layout: EpisodeListLayout<'_>,
        keyboard_row: Option<&SidebarRow>,
        cx: &Context<Self>,
    ) -> gpui_kit::AnyElement {
        let palette = layout.palette(self);
        let columns = layout.columns(self);
        if columns > 1 {
            let rows = self.episode_grid(layout, queue.len, Some(queue), keyboard_row, cx);
            let height = grid_height(queue.len, columns)
                * cx.global::<ui_core::services::CurrentSettings>().0.scale();
            return layout.rows(rows, &self.episode_scroll, height);
        }
        let style = self.row_style(queue.source, layout.in_player_sidebar());
        let popup = matches!(layout, EpisodeListLayout::Popover(_));
        let stacked = style == RowStyle::Thumbnail
            && match layout {
                EpisodeListLayout::Bounded { .. } => self.has_sidebar_column(cx),
                EpisodeListLayout::PlayerSidebar(_) => true,
                EpisodeListLayout::Popover(_) => false,
            };
        let selected = queue.current;
        let focused = match keyboard_row {
            Some(SidebarRow::Episode(tab, index)) if QueueSource::Online(*tab) == queue.source => {
                Some(*index)
            }
            _ => None,
        };
        let weak = cx.weak_entity();
        let len = queue.len;
        let rows = uniform_list("choices", len, move |range, window, cx| {
            let Some(view) = weak.upgrade() else {
                return Vec::new();
            };
            let view = view.read(cx);
            range
                .filter_map(|position| {
                    let (index, mut row) = queue.row(view, position)?;
                    if selected == Some(index) && matches!(queue.source, QueueSource::Online(_)) {
                        row.watch = row.watch.with_playback(view.episode_progress(cx));
                    }
                    let weak = weak.clone();
                    let button = Self::episode_button_styled(
                        palette,
                        ("episode", index),
                        row,
                        selected == Some(index),
                        style,
                        stacked,
                        window,
                    )
                    .when(focused == Some(index), |button| {
                        button.border_1().border_color(rgb(palette.accent))
                    })
                    .on_click(move |_, window, cx| {
                        let _ = weak.update(cx, |view, cx| {
                            if popup {
                                view.dismiss_episode_picker(window, cx);
                            }
                            queue.choose(view, index, window, cx);
                        });
                    });
                    Some(
                        div()
                            .relative()
                            .w_full()
                            .pb(ui::rem(EPISODE_ROW_GAP))
                            .child(button)
                            .when(focused == Some(index), |row| {
                                row.children(crate::guide::sidebar_open_cap(&view.list_hints, cx))
                            })
                            .children((selected == Some(index)).then(|| {
                                div()
                                    .absolute()
                                    .left_0()
                                    .top_1()
                                    .bottom(ui::rem(4. + EPISODE_ROW_GAP))
                                    .w(px(3.))
                                    .rounded_full()
                                    .bg(rgb(palette.primary_fill()))
                            })),
                    )
                })
                .collect()
        })
        .pb(ui::rem(EPISODE_LIST_END_INSET - EPISODE_ROW_GAP));
        let scale = cx.global::<ui_core::services::CurrentSettings>().0.scale();
        layout.rows(rows, &self.episode_scroll, style.list_height(len) * scale)
    }

    fn episode_button_styled(
        palette: Palette,
        id: impl Into<ElementId>,
        row: EpisodeRow,
        selected: bool,
        style: RowStyle,
        stacked: bool,
        window: &Window,
    ) -> Button {
        let EpisodeRow { cover, number, title, duration, watch } = row;
        let thumbnail = style == RowStyle::Thumbnail && cover.is_some();
        let (watch_label, metadata) = if stacked {
            (None, watch.sidebar_metadata(duration))
        } else {
            let label = watch.label(thumbnail && duration.is_some_and(|time| !time.is_zero()));
            let time = duration
                .filter(|_| thumbnail || label.is_none() || watch.completed())
                .map(ui::page::duration_label);
            (label, time)
        };
        let title_color = if selected {
            palette.accent
        } else if watch.completed() {
            palette.muted
        } else {
            palette.ink
        };
        let description = if stacked {
            metadata.clone()
        } else {
            ui::page::progress_label(watch.progress).or_else(|| watch_label.clone())
        };
        let label = description.map_or_else(|| title.clone(), |text| format!("{title} · {text}"));
        ui::chip(id, "", selected, palette)
            .h(ui::rem(style.height()))
            .flex_none()
            .w_full()
            .justify_start()
            .px_2()
            .accessibility_label(label.clone())
            .tooltip(label)
            .when(selected, |row| row.bg(palette.accent_fill(0.10)))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(SIDEBAR_COLUMN_GAP)
                    .when_else(
                        thumbnail,
                        |content| {
                            content.child(
                                ui::sidebar_cover(
                                    cover.as_ref(),
                                    ui::rem(60.).to_pixels(window.rem_size()),
                                    ui::rem(34.).to_pixels(window.rem_size()),
                                    window,
                                )
                                .relative()
                                .children(watch.bar(duration, palette)),
                            )
                        },
                        |content| {
                            content.child(
                                div()
                                    .min_w(ui::rem(if style == RowStyle::Thumbnail { 60. } else { 22. }))
                                    .flex_none()
                                    .text_xs()
                                    .font_features(ui::tabular_numbers())
                                    .when_else(
                                        selected,
                                        |number| {
                                            number.child(
                                                Icon::empty()
                                                    .path("iconoir/play.svg")
                                                    .size(px(12.))
                                                    .text_color(rgb(palette.accent)),
                                            )
                                        },
                                        |column| column.text_color(rgb(palette.muted)).child(number),
                                    ),
                            )
                        },
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .when_else(
                                stacked,
                                |content| content.flex_col().gap(ui::rem(2.)),
                                |content| content.items_center().gap_1(),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .debug_selector(|| "episode-title".into())
                                    .when(!stacked, |title| title.flex_1())
                                    .when_else(
                                        style == RowStyle::PlayerText,
                                        |title| {
                                            title.line_height(ui::rem(17.)).line_clamp(2).text_ellipsis()
                                        },
                                        |title| title.truncate(),
                                    )
                                    .text_color(rgb(title_color))
                                    .child(title),
                            )
                            .children(watch_label.map(|label| {
                                div().flex_none().text_xs().text_color(rgb(palette.muted)).child(label)
                            }))
                            .children(metadata.map(|line| {
                                div()
                                    .debug_selector(|| "episode-metadata".into())
                                    .when_else(stacked, |text| text.truncate(), |text| text.flex_none())
                                    .text_xs()
                                    .font_features(ui::tabular_numbers())
                                    .text_color(rgb(palette.meta))
                                    .when(palette.has_wallpaper(), |text| {
                                        text.font_weight(FontWeight::MEDIUM)
                                    })
                                    .child(line)
                            })),
                    ),
            )
    }
}

fn neighbors<T>(list: &Playlist<T>) -> Option<app_core::system_media::EpisodeNeighbors> {
    (list.entries().len() > 1).then(|| app_core::system_media::EpisodeNeighbors {
        previous: list.previous_index().is_some(),
        next: list.next_index().is_some(),
    })
}

pub(super) fn episode_index_in_direction<T>(
    list: &Playlist<T>,
    direction: super::input::Direction,
) -> Option<usize> {
    match direction {
        super::input::Direction::Backward => list.previous_index(),
        super::input::Direction::Forward => list.next_index(),
    }
}

fn sync_playlist(list: &mut Playlist<Episode>, detail: &VideoDetail, number: NonZeroU32) -> bool {
    let current = &list.current().link;
    if detail.matches_id(&current.id) && current.part.is_none_or(|part| part == number) {
        return true;
    }
    if let Some(index) = episode_index(list.entries(), detail, number) {
        list.select(index);
        return true;
    }
    false
}

fn episode_index(episodes: &[Episode], detail: &VideoDetail, number: NonZeroU32) -> Option<usize> {
    let same_video = |episode: &Episode| detail.matches_id(&episode.link.id);
    episodes
        .iter()
        .position(|episode| {
            same_video(episode) && episode.link.part.unwrap_or(NonZeroU32::MIN) == number
        })
        .or_else(|| episodes.iter().position(same_video))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_episode_layout_keeps_the_same_item_in_view_after_reordering() {
        let len = 19;
        let active = 7;
        for (order, row) in [(Order::Forward, 2), (Order::Reverse, 3), (Order::Shuffle, 2)] {
            let position = episode_scroll_row(active, len, order, 1);
            assert_eq!(episode_scroll_row(active, len, order, PAGE_GRID_COLUMNS), row);
            assert_eq!(playback_position(position, len, order), active);
        }
        let last_row = episode_scroll_row(0, len, Order::Reverse, PAGE_GRID_COLUMNS);
        assert_eq!(last_row, 6);
        assert_eq!(
            grid_height(len, PAGE_GRID_COLUMNS),
            (last_row + 1) as f32 * (SIDEBAR_ROW_HEIGHT + GRID_ROW_GAP)
        );
    }

    #[test]
    fn compact_episode_height_caps_at_five_without_truncating_progress() {
        let context = |index, len| EpisodeContext { title: "", position: Some(index), len, queue: None };
        assert_eq!(context(1, 3).visible_rows(), 3);
        assert_eq!(context(7, 8).visible_rows(), 5);
        assert_eq!(context(7, 8).progress(), "8/8");
    }

    #[test]
    fn episode_rows_distinguish_resume_time_from_duration_and_completion() {
        let mut watch = RowWatch {
            progress: Some(Progress::Elapsed(Duration::from_secs(756))),
            latest: false,
        };
        assert_eq!(watch.label(false).as_deref(), Some("看到 12:36"));
        assert_eq!(watch.label(true), None);
        let playing = Some(Progress::Elapsed(Duration::from_secs(5)));
        assert_eq!(watch.with_playback(playing).progress, playing);
        watch.latest = true;
        assert_eq!(watch.with_playback(playing).label(true).as_deref(), Some("上次看到 12:36"));
        watch.progress = Some(Progress::Completed);
        assert!(watch.completed());
        watch.latest = false;
        assert_eq!(watch.label(false), None);
        watch.progress = Some(Progress::Elapsed(Duration::from_millis(800)));
        assert_eq!(watch.label(false), None);
        watch.latest = true;
        assert_eq!(watch.label(false).as_deref(), Some("上次观看"));
        assert_eq!(watch.label(true).as_deref(), Some("上次观看"));
        assert_eq!(RowWatch::default().label(true), None);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn sidebar_thumbnail_gives_the_title_the_full_line_above_metadata() {
        use gpui_kit::{TestAppContext, TestDispatcher};

        struct Row(f32, f32);

        impl Render for Row {
            fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                window.set_rem_size(ui::BASE_REM_SIZE * self.1);
                let episode = EpisodeRow {
                    cover: None,
                    number: "02".into(),
                    title: "你需要多少钱，才能实现财务自由？".repeat(3),
                    duration: Some(Duration::from_secs(81004)),
                    watch: RowWatch {
                        progress: Some(Progress::Elapsed(Duration::from_secs(3620))),
                        latest: true,
                    },
                };
                div().child(div().w(ui::rem(self.0)).child(DetailView::episode_button_styled(
                    Palette::DARK,
                    "episode",
                    episode,
                    false,
                    RowStyle::Thumbnail,
                    true,
                    window,
                )))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(Palette::DARK);
        });
        for (width, scale) in [(220., 1.), (304., 1.1), (360., 1.5)] {
            let (_, cx) = app.add_window_view(|_, _| Row(width, scale));
            cx.run_until_parked();
            let title = cx.debug_bounds("episode-title").unwrap();
            let metadata = cx.debug_bounds("episode-metadata").unwrap();
            assert_eq!(title.left(), metadata.left());
            assert_eq!(title.right(), metadata.right());
            assert!(title.bottom() < metadata.top());
            assert!(title.size.width >= px((width - 100.) * scale));
            assert!(metadata.bottom() <= px(RowStyle::Thumbnail.height() * scale));
        }
    }

    #[test]
    fn sidebar_metadata_keeps_duration_and_watch_status_together() {
        let duration = Some(Duration::from_secs(721));
        let mut watch = RowWatch::default();
        assert_eq!(watch.sidebar_metadata(None), None);
        assert_eq!(watch.sidebar_metadata(duration).as_deref(), Some("12:01"));
        watch.progress = Some(Progress::Elapsed(Duration::from_secs(13)));
        assert_eq!(watch.sidebar_metadata(duration).as_deref(), Some("12:01 · 看到 00:13"));
        watch.latest = true;
        assert_eq!(watch.sidebar_metadata(duration).as_deref(), Some("12:01 · 上次看到 00:13"));
        watch.progress = Some(Progress::Completed);
        assert_eq!(watch.sidebar_metadata(Some(Duration::ZERO)).as_deref(), Some("上次看完"));
        watch.latest = false;
        assert_eq!(watch.sidebar_metadata(duration).as_deref(), Some("12:01 · 已看完"));
    }

    #[test]
    fn only_independent_covers_enable_thumbnails_and_follow_reverse_order() {
        let episode = |aid, cover: Option<&str>| Episode {
            cover: cover.map(str::to_owned),
            link: VideoLink {
                id: VideoId::Av(NonZeroU64::new(aid).unwrap()),
                part: None,
                start: None,
            },
            cid: None,
            title: aid.to_string(),
            duration: None,
        };
        let mut entries = vec![episode(1, None), episode(2, Some("shared")), episode(3, Some("shared"))];
        let queue = |entries| EpisodeQueue::new(Playlist::new(entries, 0, Order::Reverse), true);
        assert!(!queue(entries.clone()).has_covers(EpisodeList::Playlist));
        entries.push(episode(4, Some("other")));
        let queue = queue(entries);
        assert!(queue.has_covers(EpisodeList::Playlist));
        assert!(!queue.has_covers(EpisodeList::Parts));
        let (_, row) = queue.episode_row(EpisodeList::Playlist, 0).unwrap();
        assert_eq!(row.title, "4");
        assert_eq!(row.cover.as_deref(), Some("other"));
    }

    #[test]
    fn virtual_rows_map_display_positions_to_the_original_episodes() {
        let entries = (1..=940)
            .map(|part| Episode {
                cover: None,
                link: VideoLink {
                    id: VideoId::Av(NonZeroU64::MIN),
                    part: NonZeroU32::new(part),
                    start: None,
                },
                cid: None,
                title: format!("第 {part} 集"),
                duration: None,
            })
            .collect();
        let mut queue = EpisodeQueue::new(Playlist::new(entries, 0, Order::Forward), false);
        let source = EpisodeList::Playlist;
        assert_eq!(queue.next_row(source).unwrap().title, "第 2 集");
        let (index, row) = queue.episode_row(source, 939).unwrap();
        assert_eq!((index, row.number.as_str(), row.title.as_str()), (939, "940", "第 940 集"));

        queue.list_mut(source).unwrap().set_order(Order::Reverse);
        assert!(queue.next_row(source).is_none());
        queue.list_mut(source).unwrap().select(939);
        let next = queue.next_row(source).unwrap();
        assert_eq!((next.number.as_str(), next.title.as_str()), ("02", "第 939 集"));
        for position in [0, 1, 521, 939] {
            let (index, row) = queue.episode_row(source, position).unwrap();
            assert_eq!(index, 939 - position);
            assert_eq!(row.number, format!("{:02}", position + 1));
            assert_eq!(row.title, format!("第 {} 集", index + 1));
            assert_eq!(playback_position(index, 940, Order::Reverse), position);
        }
        assert!(queue.episode_row(source, 940).is_none());

        queue.parts = queue.playlist.take();
        assert!(queue.episode_row(source, 0).is_none());
        assert_eq!(queue.next_row(EpisodeList::Parts).unwrap().number, "P939");
        let (index, row) = queue.episode_row(EpisodeList::Parts, 1).unwrap();
        assert_eq!((index, row.number.as_str()), (938, "P939"));
    }

    #[test]
    fn sidebar_tabs_toggle_only_when_collapsible() {
        use SidebarTab::{Danmaku, Episodes, Subtitles};

        let single = |requested| SidebarTabs::new(vec![(Danmaku, "弹幕列表".into())], requested, None);
        let closed = single(None);
        assert!(closed.items.iter().map(|(tab, _)| *tab).eq([Danmaku]));
        assert!(closed.selected.is_none());
        assert!(closed.cycle(true, false) == Some(Danmaku));
        let opened = single(closed.selection_after_click(Danmaku));
        assert!(opened.selected == Some(Danmaku));
        assert!(opened.selection_after_click(Danmaku).is_none());
        assert!(opened.cycle(true, false).is_none());

        let collapsible = |selected| {
            SidebarTabs::new(
                vec![(Danmaku, "弹幕列表".into()), (Subtitles, "字幕列表".into())],
                selected,
                None,
            )
        };
        assert!(collapsible(None).selected.is_none());
        assert!(collapsible(None).cycle(true, true) == Some(Subtitles));
        let open = collapsible(Some(Subtitles));
        assert!(open.selection_after_click(Danmaku) == Some(Danmaku));
        assert!(open.selection_after_click(Subtitles).is_none());
        assert!(open.cycle(false, false) == Some(Danmaku));
        assert!(open.cycle(true, false).is_none());

        let parts = Episodes(EpisodeList::Parts);
        let collection = Episodes(EpisodeList::Collection);
        let fixed = |requested| {
            SidebarTabs::new(
                vec![
                    (parts, "分 P".into()),
                    (collection, "合集".into()),
                    (Danmaku, "弹幕列表".into()),
                ],
                requested,
                Some(collection),
            )
        };
        assert!(fixed(None).selected == Some(collection));
        assert!(fixed(Some(Danmaku)).selection_after_click(Danmaku) == Some(Danmaku));
    }

    #[test]
    fn narrow_sidebar_navigation_ignores_related_cards_and_a_stale_related_cursor() {
        let first = SidebarRow::Episode(EpisodeList::Parts, 0);
        let playing = SidebarRow::Episode(EpisodeList::Parts, 1);
        let bvid = Bvid::parse("BV1xx411c7mD").unwrap();
        let related = SidebarRow::Related(bvid.clone());
        let rows = |in_column| {
            SidebarRows::new(
                vec![first.clone(), playing.clone()],
                std::iter::once(bvid.clone()),
                in_column,
                Some(&playing),
                Some(&related),
            )
        };
        let narrow = rows(false);
        assert!(narrow.items.as_slice() == [first.clone(), playing.clone()]);
        assert_eq!(narrow.current, 1);
        assert!(narrow.jump_target(SidebarSection::Recommendations).is_none());

        let wide = rows(true);
        assert_eq!(wide.current, 2);
        assert!(wide.jump_target(SidebarSection::Recommendations) == Some(related));
    }

    #[test]
    fn choosing_a_part_keeps_the_outer_playlist_unless_it_targets_specific_clips() {
        let episode = |part| Episode {
            cover: None,
            link: VideoLink {
                id: VideoId::Av(NonZeroU64::new(170001).unwrap()),
                part,
                start: None,
            },
            cid: None,
            title: String::new(),
            duration: None,
        };
        let mut queue = EpisodeQueue::new(Some(Playlist::single(episode(None), Order::Forward)), true);
        queue.parts = Playlist::new(
            vec![episode(NonZeroU32::new(1)), episode(NonZeroU32::new(2))],
            1,
            Order::Forward,
        );
        assert!(queue.selection_source(EpisodeList::Parts) == EpisodeList::Playlist);
        queue.playlist = Some(Playlist::single(episode(NonZeroU32::new(1)), Order::Forward));
        assert!(queue.selection_source(EpisodeList::Parts) == EpisodeList::Parts);
    }

    #[test]
    fn session_restores_the_current_video_and_playlist_order_without_a_history_snapshot() {
        let entries = (1..=3)
            .map(|index| Episode {
                cover: None,
                link: VideoLink {
                    id: VideoId::Av(NonZeroU64::new(index).unwrap()),
                    part: None,
                    start: None,
                },
                cid: None,
                title: index.to_string(),
                duration: None,
            })
            .collect();
        let mut queue = EpisodeQueue::new(Playlist::new(entries, 1, Order::Reverse), true);
        assert_eq!(queue.playlist_label(), "播放列表");
        queue.list_origin = Some(ListOrigin::WatchLater);
        let mut visit = queue.visit();
        queue.save_playlist(&mut visit);
        let queue = EpisodeQueue::restore(&visit, None);
        assert_eq!(queue.playlist_label(), "稍后再看");
        assert!(queue.autoplay);
        let restored = queue.playlist.unwrap();
        assert_eq!(restored.current().title, "2");
        assert_eq!(restored.order(), Order::Reverse);
        assert_eq!(restored.entries().len(), 3);
    }

    #[test]
    fn reopening_then_leaving_before_metadata_keeps_queue_orientation() {
        let mut visit = EpisodeQueue::new(None, false).visit();
        visit.source = Some(EpisodeList::Collection);
        visit.autoplay = true;
        visit.order.collection = Order::Reverse;

        let archived_again = EpisodeQueue::restore(&visit, None).visit();

        assert!(archived_again.source == Some(EpisodeList::Collection));
        assert!(archived_again.autoplay);
        assert_eq!(archived_again.order.collection, Order::Reverse);
        assert_eq!(archived_again.order.parts, Order::Forward);
    }
}
