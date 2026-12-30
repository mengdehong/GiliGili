use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    time::Duration,
};

use app_core::{
    list::Progress,
    offline::{Entry, GroupKey, Key, Kind, MediaAvailability, Metadata, Query, State, UpdateKind},
};
use gpui_kit::{
    Anchor, AnyElement, Context, Div, ElementId, Entity, FontWeight, ObjectFit, ScrollHandle, ListState,
    ListAlignment, Subscription, Window,
    accesskit::Role,
    assets::IconName,
    base::input::{InputEvent, InputState},
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, relative, rgb,
};

use ui_kit::gallery::{CardMenu, CardRemoval};
use ui_downloads::{cache_cover, episode_display_title};

use crate::{
    MainView, PageContent, downloads,
    navigation::{Library, MineTab, Page, Subpage},
    ui::{
        self, ConfirmAction, Palette,
        page::{self, MediaLayout},
    },
};

pub(crate) type SeriesId = (GroupKey, Kind);

enum CacheItem {
    Episode { index: usize, playlist: Rc<[Key]> },
    Series(SeriesCard),
}

struct SeriesCard {
    first: usize,
    group: CacheGroup,
    subtitle: String,
}

struct SeriesSummary {
    subtitle: String,
    play: Option<(Key, &'static str)>,
}

impl SeriesSummary {
    fn new(
        entries: &[Entry],
        episodes: &[usize],
        available: &impl Fn(&Key) -> Option<MediaAvailability>,
    ) -> Self {
        let mut total = 0u64;
        let mut missing = 0;
        let mut checking = false;
        let mut watched = 0;
        let mut first = None;
        let mut next = None;
        let mut partial = None;
        for &index in episodes {
            let entry = &entries[index];
            let key = entry.key();
            match available(&key) {
                Some(MediaAvailability::Available { bytes }) => total = total.saturating_add(bytes),
                None => {
                    checking = true;
                    continue;
                }
                Some(_) => {
                    missing += 1;
                    continue;
                }
            }
            first.get_or_insert(index);
            match cache_progress(entry).1 {
                Some(Progress::Completed) => watched += 1,
                Some(Progress::Elapsed(elapsed)) if !elapsed.is_zero() => partial = Some(index),
                _ => {
                    next.get_or_insert(index);
                }
            }
        }
        let play = if let Some(i) = partial {
            Some((entries[i].key(), "继续播放"))
        } else if let Some(i) = next {
            Some((
                entries[i].key(),
                if watched == 0 {
                    "开始播放"
                } else {
                    "继续播放"
                },
            ))
        } else {
            first.map(|i| (entries[i].key(), "重新播放"))
        };
        let status = if missing > 0 {
            format!("{missing} 集不可用")
        } else if checking {
            "正在检查文件…".into()
        } else if let Some(i) = partial {
            let episode = &entries[i].episode;
            let number = episode
                .group
                .as_ref()
                .map_or(episode.part.get(), |group| group.order.saturating_add(1));
            format!("看到第 {number} 集")
        } else if watched == episodes.len() {
            "已看完".into()
        } else if watched > 0 {
            format!("已看完 {watched} 集")
        } else {
            "未观看".into()
        };
        let audio = (entries[episodes[0]].options.kind() == Kind::Audio).then_some("音频");
        let size = (!checking && missing == 0).then(|| cache_size(total));
        let subtitle = [audio, Some(&status), size.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        Self { subtitle, play }
    }
}

struct CacheGroup {
    keys: Rc<BTreeSet<Key>>,
    checked: RefCell<(std::rc::Weak<BTreeSet<Key>>, usize)>,
}

impl CacheGroup {
    fn new(keys: BTreeSet<Key>) -> Self {
        Self { keys: Rc::new(keys), checked: Default::default() }
    }

    fn selected_count(&self, selection: &Rc<BTreeSet<Key>>) -> usize {
        let mut cached = self.checked.borrow_mut();
        if !cached.0.upgrade().is_some_and(|old| Rc::ptr_eq(&old, selection)) {
            *cached = (Rc::downgrade(selection), self.keys.intersection(selection).count());
        }
        cached.1
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TaskSection {
    Queued,
    Paused,
    Failed,
}

impl TaskSection {
    fn label(self) -> &'static str {
        match self {
            Self::Queued => "等待下载",
            Self::Paused => "已暂停",
            Self::Failed => "下载失败",
        }
    }
}

#[derive(Default)]
struct TaskDisplay<'a> {
    priority: Option<&'a Key>,
    folded: &'a [TaskSection],
}

enum CacheRow {
    Tasks,
    Download(usize),
    Section {
        section: TaskSection,
        count: usize,
        next: Option<usize>,
    },
    Waiting {
        index: usize,
        position: usize,
    },
    Cached,
    Media(Vec<CacheItem>),
}

struct CacheIndex {
    tasks: CacheGroup,
    last_active_row: Option<usize>,
    can_pause: bool,
    can_resume: bool,
    columns: usize,
    cached: CacheGroup,
    detail: Option<SeriesDetail>,
    rows: Vec<CacheRow>,
}

struct SeriesDetail {
    first: usize,
    playlist: Rc<[Key]>,
    summary: SeriesSummary,
}

impl CacheIndex {
    fn build(
        entries: &[Entry],
        query: &str,
        columns: usize,
        series: Option<&SeriesId>,
        display: TaskDisplay<'_>,
        available: impl Fn(&Key) -> Option<MediaAvailability>,
    ) -> Self {
        let collapse = series.is_none() && query.is_empty();
        let query = Query::new(query);
        let mut tasks = BTreeSet::new();
        let mut last_active_row = None;
        let mut sections: BTreeMap<TaskSection, Vec<usize>> = BTreeMap::new();
        let mut groups: BTreeMap<SeriesId, Vec<usize>> = BTreeMap::new();
        let mut rows = Vec::new();
        let mut cached = BTreeSet::new();
        for (index, entry) in entries.iter().enumerate() {
            if entry.state == State::Complete {
                let id = (entry.group_key(), entry.options.kind());
                if series.is_none_or(|selected| selected == &id) {
                    groups.entry(id).or_default().push(index);
                }
            } else if series.is_none() && query.matches(entry) {
                if tasks.is_empty() {
                    rows.push(CacheRow::Tasks);
                }
                tasks.insert(entry.key());
                let section = match entry.state {
                    State::Queued => TaskSection::Queued,
                    State::Paused => TaskSection::Paused,
                    State::Failed(_) => TaskSection::Failed,
                    _ => {
                        if entry.state == State::Downloading {
                            last_active_row = Some(rows.len());
                        }
                        rows.push(CacheRow::Download(index));
                        continue;
                    }
                };
                sections.entry(section).or_default().push(index);
            }
        }
        let can_pause = last_active_row.is_some() || sections.contains_key(&TaskSection::Queued);
        let can_resume = sections.contains_key(&TaskSection::Paused);
        for (section, mut items) in sections {
            if section == TaskSection::Queued
                && let Some(key) = display.priority
                && let Some(position) = items.iter().position(|&i| entries[i].has_key(key))
            {
                items[..=position].rotate_right(1);
            }
            let folded = display.folded.contains(&section);
            let next = (section == TaskSection::Queued && folded).then(|| items[0]);
            rows.push(CacheRow::Section { section, count: items.len(), next });
            if !folded {
                rows.extend(items.into_iter().enumerate().map(|(position, index)| {
                    if section == TaskSection::Queued {
                        CacheRow::Waiting { index, position: position + 1 }
                    } else {
                        CacheRow::Download(index)
                    }
                }));
            }
        }
        let show_cached_heading = series.is_some() || !tasks.is_empty();
        let mut detail = None;
        let (singles, collections): (Vec<_>, Vec<_>) =
            groups.into_values().partition(|episodes| episodes.len() == 1);
        for mut episodes in singles.into_iter().chain(collections) {
            episodes.sort_by_key(|&index| entries[index].episode_order());
            let first = episodes[0];
            if collapse && episodes.len() > 1 {
                let summary = SeriesSummary::new(entries, &episodes, &available);
                let group = CacheGroup::new(episodes.iter().map(|&i| entries[i].key()).collect());
                cached.extend(group.keys.iter().cloned());
                Self::push(
                    &mut rows,
                    columns,
                    show_cached_heading,
                    CacheItem::Series(SeriesCard { first, group, subtitle: summary.subtitle }),
                );
                continue;
            }
            let mut shown = episodes
                .iter()
                .copied()
                .filter(|&i| query.matches(&entries[i]))
                .peekable();
            if series.is_none() && shown.peek().is_none() {
                continue;
            }
            let playlist: Rc<[Key]> = episodes.iter().map(|&i| entries[i].key()).collect();
            if series.is_some() {
                detail = Some(SeriesDetail {
                    first,
                    playlist: playlist.clone(),
                    summary: SeriesSummary::new(entries, &episodes, &available),
                });
            }
            for index in shown {
                cached.insert(entries[index].key());
                Self::push(
                    &mut rows,
                    columns,
                    show_cached_heading,
                    CacheItem::Episode { index, playlist: playlist.clone() },
                );
            }
        }
        Self {
            tasks: CacheGroup::new(tasks),
            last_active_row,
            can_pause,
            can_resume,
            columns,
            cached: CacheGroup::new(cached),
            detail,
            rows,
        }
    }

    fn push(rows: &mut Vec<CacheRow>, columns: usize, show_heading: bool, item: CacheItem) {
        if let Some(CacheRow::Media(row)) = rows.last_mut() {
            if row.len() < columns {
                row.push(item);
                return;
            }
        } else if show_heading {
            rows.push(CacheRow::Cached);
        }
        rows.push(CacheRow::Media(vec![item]));
    }
}

struct CacheLocation {
    series: Option<SeriesId>,
    rows: ListState,
    query: Entity<InputState>,
    layout: MediaLayout,
    _changed: Subscription,
}

impl CacheLocation {
    fn new(series: Option<SeriesId>, window: &mut Window, cx: &mut Context<MainView>) -> Self {
        let placeholder = if series.is_some() {
            "搜索分集"
        } else {
            "搜索离线缓存"
        };
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let changed = cx.subscribe(&query, |view, query, event, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(page) = view.current_page()
                    && let PageContent::Offline(cache) = &page.content
                    && cache.borrow().current.query == query
                {
                    let mut cache = cache.borrow_mut();
                    cache.index = None;
                    if let Some(selection) = &mut cache.selection {
                        Rc::make_mut(selection).clear();
                    }
                    cache.current.rows.scroll_to(Default::default());
                    page.scroll.set_offset(Default::default());
                }
                cx.notify();
            }
        });
        Self {
            series,
            rows: ListState::new(0, ListAlignment::Top, px(320.)),
            query,
            layout: MediaLayout::default(),
            _changed: changed,
        }
    }
}

pub struct CachePage {
    index: Option<CacheIndex>,
    current: CacheLocation,
    previous: Option<CacheLocation>,
    folded: Vec<TaskSection>,
    selection: Option<Rc<BTreeSet<Key>>>,
    inspect: Option<Key>,
    _events: [Subscription; 2],
}

impl CachePage {
    fn tasks_in_view(&self) -> bool {
        self.index.as_ref().is_some_and(|index| {
            index
                .last_active_row
                .is_some_and(|last| self.current.rows.logical_scroll_top().item_ix <= last)
        })
    }

    pub fn new(window: &mut Window, cx: &mut Context<MainView>) -> Rc<RefCell<Self>> {
        Rc::new_cyclic(|page: &std::rc::Weak<RefCell<Self>>| {
            let downloads = downloads::global(cx);
            let owner = page.clone();
            let progress =
                cx.subscribe(&downloads, move |view, _, _: &downloads::ProgressChanged, cx| {
                    if let Some(active) = view.offline()
                        && owner.upgrade().is_some_and(|page| Rc::ptr_eq(&page, active))
                        && active.borrow().tasks_in_view()
                    {
                        cx.notify();
                    }
                });
            let page = page.clone();
            let queue = cx.observe(&downloads, move |view, queue, cx| {
                let Some(cache) = page.upgrade() else { return };
                let mut page = cache.borrow_mut();
                let previous = page.index.take();
                let queue = queue.read(cx);
                if let Some(selection) = &mut page.selection {
                    Rc::make_mut(selection).retain(|key| {
                        queue.get(key).is_some_and(|entry| {
                            entry.state != State::Complete
                                || !previous.as_ref().is_some_and(|index| index.tasks.keys.contains(key))
                        })
                    });
                }
                if page
                    .inspect
                    .as_ref()
                    .is_some_and(|key| queue.get(key).is_none_or(|entry| entry.state != State::Complete))
                {
                    page.inspect = None;
                }
                if view.offline().is_some_and(|active| Rc::ptr_eq(active, &cache)) {
                    cx.notify();
                }
            });
            RefCell::new(Self {
                index: None,
                current: CacheLocation::new(None, window, cx),
                previous: None,
                folded: vec![TaskSection::Queued, TaskSection::Paused],
                selection: None,
                inspect: None,
                _events: [queue, progress],
            })
        })
    }
}

#[derive(Default)]
pub(super) struct OfflinePreview {
    scroll: ScrollHandle,
    indices: RefCell<Option<Rc<[usize]>>>,
}

impl OfflinePreview {
    pub(super) fn invalidate(&self) {
        self.indices.borrow_mut().take();
    }

    fn items(&self, entries: &[Entry]) -> Rc<[usize]> {
        self.indices
            .borrow_mut()
            .get_or_insert_with(|| {
                entries
                    .iter()
                    .enumerate()
                    .filter_map(|(index, entry)| (entry.state == State::Complete).then_some(index))
                    .collect()
            })
            .clone()
    }
}

impl MainView {
    pub(super) fn dismiss_cache_management(&self, cx: &mut Context<Self>) -> bool {
        let Some(page) = self.offline() else { return false };
        let mut cache = page.borrow_mut();
        if cache.selection.take().is_none() {
            return false;
        }
        cache.index = None;
        cx.notify();
        true
    }

    pub(crate) fn activate_offline(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cache) = self.offline() else { return };
        let series = match self.history.subpage() {
            Some(Subpage::Offline(series)) => series,
            _ => None,
        };
        let mut cache = cache.borrow_mut();
        if cache.current.series == series || cache.index.is_none() {
            downloads::global(cx).update(cx, |queue, cx| queue.check_media(cx));
        }
        if cache.current.series == series {
            return;
        }
        let next = cache
            .previous
            .take()
            .filter(|saved| saved.series == series)
            .unwrap_or_else(|| CacheLocation::new(series, window, cx));
        cache.previous = Some(std::mem::replace(&mut cache.current, next));
        cache.selection = None;
        cache.inspect = None;
        cache.index = None;
    }

    pub(crate) fn open_offline_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_page(self.library_page(Library::Offline), window, cx);
        if matches!(self.history.subpage(), Some(Subpage::Offline(Some(_)))) {
            self.open_subpage(Subpage::Offline(None), window, cx);
        }
        if let Some(cache) = self.offline() {
            let query = cache.borrow().current.query.clone();
            if !query.read(cx).value().is_empty() {
                query.update(cx, |input, cx| input.replace_all("", window, cx));
            }
            cache.borrow().current.rows.scroll_to(Default::default());
            cx.notify();
        }
    }

    pub(crate) fn offline(&self) -> Option<&Rc<RefCell<CachePage>>> {
        match &self.current_page()?.content {
            PageContent::Offline(page) => Some(page),
            _ => None,
        }
    }

    pub(super) fn offline_preview(
        &self,
        preview: &OfflinePreview,
        width: f32,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let downloads = downloads::global(cx);
        let queue = downloads.read(cx);
        let entries = queue.entries();
        let items = preview.items(entries.unwrap_or_default());
        let rail = page::MediaRail::new(width, &self.settings, &preview.scroll, items.len());
        let more = Button::new("manage-downloads").label("下载管理").on_click(cx.listener(
            |view, _, window, cx| {
                view.open_page(Page::Mine(MineTab::Library(Library::Offline)), window, cx)
            },
        ));
        let section = div()
            .id("offline-preview")
            .flex()
            .flex_col()
            .gap_1()
            .child(rail.heading("离线缓存", div(), more));
        if items.is_empty() {
            let (title, hint) = match entries {
                Ok(_) => ("暂无已缓存媒体", Some("在详情页选择「下载视频」，即可在这里离线观看。")),
                Err(_) if queue.opening() => ("正在读取离线缓存…", None),
                Err(_) => ("无法读取离线缓存", Some("请在下载管理中查看详情。")),
            };
            return section.child(
                page::empty_state(IconName::HardDrive, title, hint, palette)
                    .mt_1()
                    .rounded_lg()
                    .border_1()
                    .border_color(palette.panel_border())
                    .bg(palette.surface_fill().opacity(0.5)),
            );
        }
        let app = crate::application(cx);
        let scale = self.settings.scale();
        let compact = items.len() <= 2 && width / scale >= 640.;
        let card_width = (width - rail.gap()) / 2.;
        let count = items.len();
        let render = move |view: &Self, index: usize, width: f32, cx: &Context<Self>| {
            let queue = downloads.read(cx);
            let entry = queue.entries().ok()?.get(*items.get(index)?)?;
            let key = entry.key();
            let (duration, progress) = cache_progress(entry);
            let cover = page::thumbnail(
                cache_cover(app.offline().cover(entry), ObjectFit::Cover),
                Some(duration),
                progress,
                palette,
            );
            let media = queue.media_availability(&key);
            let available = matches!(media, Some(MediaAvailability::Available { .. }));
            let subtitle = if available {
                page::progress_label(progress).unwrap_or_else(|| "已缓存".into())
            } else if queue.checking_media() {
                "正在检查文件…".into()
            } else {
                "文件不可用".into()
            };
            let title = episode_display_title(&entry.episode);
            let card = if compact {
                let metrics = ui::MediaRow::new(card_width / scale, scale);
                div()
                    .id(("offline", index))
                    .w(px(card_width))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded_md()
                    .bg(palette.surface_fill())
                    .p_2()
                    .child(metrics.thumbnail(cover))
                    .pr(ui::rem(72.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(palette.title_weight())
                                    .line_clamp(2)
                                    .child(title.to_owned()),
                            )
                            .child(ui::caption(palette).text_xs().truncate().child(subtitle)),
                    )
            } else {
                page::media_card(("offline", index), title, subtitle, cover, width, palette)
            };
            let layout = if compact {
                MediaLayout::List
            } else {
                MediaLayout::Grid
            };
            let (menu, actions) =
                view.cached_controls(entry, layout, media, None, queue.refreshing(), cx);
            let card = actions.attach(card, palette);
            Some(menu.attach(card.when(available, |card| {
                card.role(Role::Link)
                    .aria_label(title.to_owned())
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .hover(move |card| card.text_color(rgb(palette.accent)))
                    .focus_visible(move |card| card.bg(palette.hover_fill()))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        let queue = downloads::global(cx);
                        let queue = queue.read(cx);
                        let Some(entry) = queue.get(&key) else { return };
                        let group = entry.group_key();
                        let mut episodes = queue
                            .entries()
                            .unwrap_or_default()
                            .iter()
                            .filter(|item| {
                                item.state == State::Complete
                                    && item.options.kind() == key.kind
                                    && item.group_key() == group
                            })
                            .collect::<Vec<_>>();
                        episodes.sort_by_key(|entry| entry.episode_order());
                        let playlist = episodes.into_iter().map(Entry::key).collect();
                        view.open_cached(key.clone(), playlist, window, cx);
                    }))
            })))
        };
        if compact {
            section.child(rail.row((0..count).filter_map(|index| render(self, index, card_width, cx))))
        } else {
            section.child(rail.items(cx, render))
        }
    }

    pub fn offline_page(
        &self,
        scroll: &ScrollHandle,
        width: f32,
        content_width: Option<gpui_kit::Pixels>,
        palette: Palette,
        cx: &Context<Self>,
    ) -> (AnyElement, ui::grid::CardGrid) {
        let fallback_grid = ui::grid::CardGrid::library(width, &self.settings);
        let Some(cache) = self.offline() else {
            return (div().into_any_element(), fallback_grid);
        };
        let mut cache = cache.borrow_mut();
        let mut toolbar = page::LibraryToolbar::default();
        let content = div().id("offline-items").flex().flex_col().gap_3();
        let entity = downloads::global(cx);
        let queue = entity.read(cx);
        let entries = match queue.entries() {
            Ok(entries) => entries,
            Err(error) => {
                let notice = if queue.opening() {
                    ui::notice(palette, error, None)
                } else {
                    page::empty_state(IconName::TriangleAlert, "无法打开离线缓存", Some(error), palette)
                };
                return (
                    page::PageLayout::library(
                        scroll,
                        toolbar.with_title(Library::Offline.label(), palette, None),
                        content.child(notice),
                    )
                    .content_width(content_width)
                    .render()
                    .into_any_element(),
                    fallback_grid,
                );
            }
        };
        let query = cache.current.query.read(cx).value();
        let query = query.trim();
        let filtering = !query.is_empty();
        let reveal = filtering || cache.selection.is_some();
        let grid = cache.current.layout.row_grid(width, &self.settings);
        let columns = usize::from(grid.columns);
        let cache = &mut *cache;
        let index = match &mut cache.index {
            Some(index) if index.columns == columns => &*index,
            slot => {
                let display = TaskDisplay {
                    priority: queue.priority(),
                    folded: if reveal { &[] } else { &cache.folded },
                };
                let index = CacheIndex::build(
                    entries,
                    query,
                    columns,
                    cache.current.series.as_ref(),
                    display,
                    |key| queue.media_availability(key),
                );
                if let Some(selection) = &mut cache.selection {
                    Rc::make_mut(selection)
                        .retain(|key| index.cached.keys.contains(key) || index.tasks.keys.contains(key));
                }
                let top = cache.current.rows.logical_scroll_top();
                cache.current.rows.reset(index.rows.len());
                cache.current.rows.scroll_to(top);
                slot.insert(index)
            }
        };
        let cached = index.cached.keys.len();
        let tasks = index.tasks.keys.len();
        let show_bulk = !reveal && (tasks > 1 || index.can_resume);
        if tasks == 0 && cached > 0 && cache.current.series.is_none() {
            toolbar.filters = Some(ui::caption(palette).child(cached.to_string()).into_any_element());
        }
        let empty = !filtering && index.rows.is_empty();
        if empty {
            cache.selection = None;
        } else {
            toolbar.search = Some(page::library_search(&cache.current.query, cx));
        }
        if cached > 0 && cache.selection.is_none() {
            toolbar.view = Some(
                cache
                    .current
                    .layout
                    .switch("cache-view", palette, cx, |view, layout, cx| {
                        let Some(page) = view.current_page() else { return };
                        let PageContent::Offline(cache) = &page.content else {
                            return;
                        };
                        let mut cache = cache.borrow_mut();
                        if cache.current.layout != layout {
                            cache.current.layout = layout;
                            cache.current.rows.scroll_to(Default::default());
                            page.reset_scroll();
                            cx.notify();
                        }
                    })
                    .into_any_element(),
            );
        }
        if !index.rows.is_empty() && cache.selection.is_none() {
            toolbar.batch = Some(page::manage_button("toggle-cache-selection").on_click(cx.listener(
                |view, _, _, cx| {
                    let Some(page) = view.offline() else {
                        return;
                    };
                    let mut page = page.borrow_mut();
                    page.index = None;
                    page.selection = Some(Rc::default());
                    cx.notify();
                },
            )));
        }
        let batch = cache.selection.as_ref().map(|selection| {
            Self::cache_batch_actions(index, selection, queue.refreshing(), palette, cx)
        });
        let header = toolbar.with_title(Library::Offline.label(), palette, batch);

        let notices = [queue.notice.as_deref(), queue.cache_refresh_notice()];
        let header = div().flex().flex_none().flex_col().gap_2().child(header).children(
            notices
                .into_iter()
                .flatten()
                .map(|notice| div().text_sm().text_color(rgb(palette.muted)).child(notice.to_owned())),
        );
        if index.rows.is_empty() {
            let (icon, title) = if cache.current.series.is_some() {
                if index.detail.is_none() {
                    (IconName::HardDrive, "该合集已无缓存分集")
                } else {
                    (IconName::Search, "没有匹配的分集")
                }
            } else if empty {
                (IconName::Download, "暂无离线缓存")
            } else {
                (IconName::Search, "没有匹配的缓存或下载任务")
            };
            let body = page::empty_state(icon, title, None, palette).flex_1();
            return (
                page::PageLayout::library_list(header, body, content_width).into_any_element(),
                grid,
            );
        }
        let scale = self.settings.scale();
        let narrow = width / scale < 640.;
        let metrics = ui::MediaRow::new(grid.width / scale, scale);
        let list =
            ui::virtual_list("offline-items", &cache.current.rows, cx, move |view, position, cx| {
                let cache = view.offline()?.borrow();
                let index = cache.index.as_ref()?;
                let rows = &index.rows;
                let queue = downloads::global(cx).read(cx);
                let entries = queue.entries().ok()?;
                let row = page::PageLayout::library_row_width(content_width)
                    .when(position + 1 == rows.len(), |row| row.pb_4());
                let heading = |title: String| div().font_weight(FontWeight::SEMIBOLD).child(title);
                let row = match rows.get(position)? {
                    CacheRow::Tasks => {
                        let mut header = ui::settings::action_flow()
                            .min_h_8()
                            .px_1()
                            .child(heading(format!("下载任务 · {tasks}")))
                            .child(div().flex_1());
                        if show_bulk {
                            for (label, paused, enabled) in [
                                ("全部暂停", true, index.can_pause),
                                ("全部继续", false, index.can_resume),
                            ] {
                                if enabled {
                                    header = header.child(
                                        Button::new(label).small().ghost().label(label).on_click(
                                            move |_, _, cx| {
                                                downloads::global(cx).update(cx, |queue, cx| {
                                                    queue.set_paused(paused, cx)
                                                });
                                            },
                                        ),
                                    );
                                }
                            }
                        }
                        row.child(header)
                    }
                    CacheRow::Section { section, count, next } => {
                        let section = *section;
                        let label = format!("{} · {count}", section.label());
                        let mut line = div().flex().items_center().min_h(ui::rem(34.)).px_1().gap_2();
                        if reveal {
                            line = line.child(ui::caption(palette).child(label));
                        } else {
                            let folded = cache.folded.contains(&section);
                            line = line.child(
                                Button::new(section.label())
                                    .small()
                                    .ghost()
                                    .flex_none()
                                    .icon(if folded {
                                        IconName::ChevronRight
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .label(label)
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        let Some(page) = view.offline() else { return };
                                        let mut page = page.borrow_mut();
                                        if folded {
                                            page.folded.retain(|&item| item != section);
                                        } else {
                                            page.folded.push(section);
                                        }
                                        page.index = None;
                                        cx.notify();
                                    })),
                            );
                        }
                        if let Some(next) = next {
                            let title = task_title(entries.get(*next)?);
                            line = line.child(
                                ui::caption(palette)
                                    .min_w_0()
                                    .truncate()
                                    .child(format!("下一项：{title}")),
                            );
                        }
                        row.child(line)
                    }
                    CacheRow::Waiting { index, position } => row.child(view.waiting_row(
                        &cache,
                        entries.get(*index)?,
                        *position,
                        queue.refreshing(),
                        palette,
                        cx,
                    )),
                    CacheRow::Cached => {
                        let mut header = div().flex().items_center().px_1().gap_2().min_w_0();
                        if let Some(detail) = &index.detail {
                            let title = entries.get(detail.first)?.group_title();
                            header =
                                header.child(heading(title.to_owned()).min_w_0().text_ellipsis()).child(
                                    ui::caption(palette)
                                        .flex_none()
                                        .child(format!("{} 集", detail.playlist.len())),
                                );
                            if cache.selection.is_none()
                                && !filtering
                                && let Some((key, label)) = &detail.summary.play
                            {
                                let playlist = detail.playlist.clone();
                                let key = key.clone();
                                header = header.child(
                                    Button::new("play-cached-series")
                                        .small()
                                        .ghost()
                                        .icon(IconName::Play)
                                        .label(*label)
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.open_cached(key.clone(), playlist.to_vec(), window, cx);
                                        })),
                                );
                            }
                        } else {
                            header = header.child(heading(format!("已缓存 · {cached}")));
                        }
                        row.when(tasks > 0, |row| row.pt_3()).pb_1().child(header)
                    }
                    CacheRow::Download(index) => row.child(view.download_row(
                        &cache,
                        entries.get(*index)?,
                        narrow,
                        queue.refreshing(),
                        palette,
                        cx,
                    )),
                    CacheRow::Media(items) => {
                        let cards = items.iter().filter_map(|item| match item {
                            CacheItem::Episode { index, playlist } => Some(
                                view.cached_row(
                                    &cache,
                                    entries.get(*index)?,
                                    playlist,
                                    metrics,
                                    palette,
                                    cx,
                                )
                                .into_any_element(),
                            ),
                            CacheItem::Series(series) => Some(
                                view.series_card(
                                    &cache,
                                    entries.get(series.first)?,
                                    series,
                                    metrics,
                                    palette,
                                    cx,
                                )
                                .into_any_element(),
                            ),
                        });
                        row.child(grid.container().pb(px(grid.gap)).children(cards))
                    }
                };
                Some(row.into_any_element())
            });
        (
            page::PageLayout::library_list(header, list, content_width).into_any_element(),
            grid,
        )
    }

    fn cache_batch_actions(
        index: &CacheIndex,
        selection: &Rc<BTreeSet<Key>>,
        busy: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> page::BatchBar {
        let disabled = selection.is_empty() || busy;
        let selected = selection.clone();
        let has_cache = !index.cached.keys.is_empty();
        let mixed = has_cache && !index.tasks.keys.is_empty();
        let select_all = Self::cache_group_checkbox(
            "select-all-cache",
            if mixed { "全选缓存" } else { "全选" },
            if has_cache { &index.cached } else { &index.tasks },
            selection,
            cx,
        );
        let done = page::batch_done("finish-cache-selection").on_click(cx.listener(|view, _, _, cx| {
            view.dismiss_cache_management(cx);
        }));
        let bar = page::BatchBar::new(palette, select_all, selection.len(), done)
            .when(mixed, |bar| {
                bar.choice(Self::cache_group_checkbox(
                    "select-all-tasks",
                    "全选任务",
                    &index.tasks,
                    selection,
                    cx,
                ))
            })
            .when(has_cache, |bar| {
                let keys = selected.clone();
                bar.action(
                    page::batch_action("batch-cache-update", IconName::RefreshCw, "更新资料")
                        .dropdown_caret(true)
                        .disabled(disabled || index.tasks.selected_count(selection) > 0)
                        .dropdown_menu_with_anchor(Anchor::TopCenter, move |menu, _, _| {
                            refresh_items(menu, &keys.iter().cloned().collect::<Vec<_>>())
                        }),
                )
            });
        bar.remove(
            page::batch_remove("batch-cache-delete", "删除", palette, cx)
                .disabled(disabled)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.confirm_cache_removal(selected.iter().cloned().collect(), window, cx);
                })),
        )
    }

    fn cache_group_checkbox(
        id: impl Into<ElementId>,
        label: &'static str,
        group: &CacheGroup,
        selection: &Rc<BTreeSet<Key>>,
        cx: &Context<Self>,
    ) -> Checkbox {
        let keys = group.keys.clone();
        let selected = group.selected_count(selection);
        page::SelectionMark::from_selection(selected > 0 && selected == keys.len(), selected > 0)
            .checkbox(id, label)
            .small()
            .disabled(keys.is_empty())
            .on_click(cx.listener(move |view, checked: &bool, _, cx| {
                view.select_cache(keys.iter().cloned(), *checked, cx);
            }))
    }

    fn select_cache(
        &mut self,
        keys: impl IntoIterator<Item = Key>,
        checked: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.offline() else {
            return;
        };
        let mut page = page.borrow_mut();
        let Some(selection) = &mut page.selection else {
            return;
        };
        let selection = Rc::make_mut(selection);
        if checked {
            selection.extend(keys);
        } else {
            for key in keys {
                selection.remove(&key);
            }
        }
        cx.notify();
    }

    fn series_card(
        &self,
        cache: &CachePage,
        entry: &Entry,
        card: &SeriesCard,
        metrics: ui::MediaRow,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let SeriesCard { group, subtitle, .. } = card;
        let title = entry.group_title();
        let key = entry.key();
        let series = (entry.group_key(), key.kind);
        let cover = page::thumbnail(
            cache_cover(crate::application(cx).offline().cover(entry), ObjectFit::Cover),
            None,
            None,
            palette,
        )
        .child(page::cover_badge(format!("{} 集", group.keys.len())));
        let row = page::VideoRow::new(
            format!("series-{}-{}-{:?}", key.bvid, key.cid, key.kind),
            cache.current.layout,
            metrics,
            palette,
        )
        .compact(true);
        let selection = cache.selection.as_ref().map(|selection| {
            let keys = group.keys.clone();
            let count = group.selected_count(selection);
            let checked = count == keys.len();
            page::RowSelection::new(
                format!("选择 {title} 全部 {} 集", keys.len()),
                checked,
                false,
                cx.listener(move |view, &checked: &bool, _, cx| {
                    view.select_cache(keys.iter().cloned(), checked, cx);
                }),
            )
            .indeterminate(count > 0 && !checked)
        });
        let content = row
            .content(title, subtitle, Some(cover))
            .when(selection.is_none(), |card| {
                card.role(Role::Link)
                    .aria_label(format!("{title}，共 {} 集", group.keys.len()))
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .focus_visible(move |row| {
                        row.bg(palette.hover_fill()).text_color(rgb(palette.accent))
                    })
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_subpage(Subpage::Offline(Some(series.clone())), window, cx);
                    }))
            });
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .child(row.selection(selection).render(content))
    }

    fn cached_row(
        &self,
        cache: &CachePage,
        entry: &Entry,
        playlist: &Rc<[Key]>,
        metrics: ui::MediaRow,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let key = entry.key();
        let layout = cache.current.layout;
        let queue = downloads::global(cx).read(cx);
        let media = queue.media_availability(&key);
        let busy = queue.refreshing();
        let inspect = cache.inspect.as_ref() == Some(&key);
        let title = episode_display_title(&entry.episode);
        let app = crate::application(cx);
        let (duration, progress) = cache_progress(entry);
        let (subtitle, metadata) = cache_labels(layout, key.kind, progress, media);
        let cover = page::thumbnail(
            cache_cover(app.offline().cover(entry), ObjectFit::Cover),
            Some(duration),
            progress,
            palette,
        );
        let row = page::VideoRow::new(
            format!("{}-{}-{:?}", key.bvid, key.cid, key.kind),
            layout,
            metrics,
            palette,
        )
        .compact(true)
        .metadata(metadata);
        let selecting = cache.selection.is_some();
        let mut row = row;
        if !selecting {
            let (menu, actions) = self.cached_controls(entry, layout, media, Some(inspect), busy, cx);
            row = row.actions(Some(actions)).menu(Some(menu));
        }
        let content = row.content(title, &subtitle, Some(cover));
        let selection = cache.selection.as_ref().map(|selection| {
            let checked = selection.contains(&key);
            let key = key.clone();
            page::RowSelection::new(
                format!("选择 {title}"),
                checked,
                false,
                cx.listener(move |view, &checked: &bool, _, cx| {
                    view.select_cache([key.clone()], checked, cx);
                }),
            )
        });
        let available = matches!(media, Some(MediaAvailability::Available { .. }));
        let content = content.when(available && !selecting, |row| {
            let playlist = playlist.clone();
            row.role(Role::Link)
                .aria_label(title.to_owned())
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .focus_visible(move |row| row.bg(palette.hover_fill()).text_color(rgb(palette.accent)))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.open_cached(key.clone(), playlist.to_vec(), window, cx)
                }))
        });
        let row = row.selection(selection).render(content);
        div().min_w_0().flex().flex_col().child(row).when(inspect, |row| {
            row.child(metadata_details(app.offline().metadata(entry), palette))
        })
    }

    fn cache_entry_checkbox(
        cache: &CachePage,
        entry: &Entry,
        cx: &Context<Self>,
    ) -> Option<(Checkbox, bool)> {
        let selection = cache.selection.as_ref()?;
        let key = entry.key();
        let checked = selection.contains(&key);
        Some((
            Checkbox::new("select")
                .small()
                .accessibility_label(format!("选择 {}", episode_display_title(&entry.episode)))
                .checked(checked)
                .on_click(cx.listener(move |view, checked: &bool, _, cx| {
                    view.select_cache([key.clone()], *checked, cx);
                })),
            checked,
        ))
    }

    fn waiting_row(
        &self,
        cache: &CachePage,
        entry: &Entry,
        position: usize,
        busy: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let key = entry.key();
        let selection = Self::cache_entry_checkbox(cache, entry, cx);
        let checked = selection.as_ref().is_some_and(|(_, checked)| *checked);
        let row =
            page::interactive_row(format!("waiting-{}-{}-{:?}", key.bvid, key.cid, key.kind), palette)
                .flex()
                .items_center()
                .gap_2()
                .px_1()
                .min_h(ui::rem(34.))
                .when(checked, |row| row.bg(palette.selection_fill()))
                .children(selection.map(|(checkbox, _)| checkbox))
                .child(
                    ui::caption(palette)
                        .min_w(ui::rem(26.))
                        .font_features(ui::tabular_numbers())
                        .child(format!("{position:02}")),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_ellipsis()
                        .child(task_title(entry)),
                );
        if cache.selection.is_some() {
            return row.into_any_element();
        }
        let remove = self.cache_removal(entry, busy, cx);
        let menu = self.cache_row_menu(entry, None, busy, remove, cx);
        let more = menu.more();
        if position == 1 && cache.current.query.read(cx).value().trim().is_empty() {
            return menu.bind(row.child(ui::caption(palette).child("下一项")).child(more));
        }
        let button =
            Button::new("prioritize")
                .small()
                .ghost()
                .label("优先下载")
                .on_click(move |_, _, cx| {
                    downloads::global(cx).update(cx, |queue, cx| queue.activate(&key, cx))
                });
        menu.bind(row.child(button).child(more))
    }

    fn download_row(
        &self,
        cache: &CachePage,
        entry: &Entry,
        narrow: bool,
        busy: bool,
        palette: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let key = entry.key();
        let selection = Self::cache_entry_checkbox(cache, entry, cx);
        let checked = selection.as_ref().is_some_and(|(_, checked)| *checked);
        let action = if selection.is_some() {
            None
        } else {
            match entry.state {
                State::Downloading => Some("暂停"),
                State::Queued => None,
                State::Paused => Some("继续"),
                State::Failed(_) => Some("重试"),
                State::Complete | State::Removing | State::DeleteFailed(_) => None,
            }
        };
        let activate = || {
            let key = key.clone();
            cx.listener(move |_, _, _, cx| {
                downloads::global(cx).update(cx, |queue, cx| queue.activate(&key, cx));
            })
        };
        let fraction = entry
            .progress
            .total
            .filter(|&total| total > 0)
            .map(|total| (entry.progress.bytes as f32 / total as f32).clamp(0., 1.));
        let title = task_title(entry);
        let (phase, error) = match &entry.state {
            State::Complete => ("已完成", None),
            State::Queued => ("排队", None),
            State::Downloading => ("下载中", None),
            State::Paused => ("已暂停", None),
            State::Failed(error) => ("失败", Some(error)),
            State::Removing => ("正在取消", None),
            State::DeleteFailed(error) => ("删除失败", Some(error)),
        };
        let active = entry.state == State::Downloading;
        let muted = rgb(palette.muted);
        let label = div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .when(!narrow, |line| line.flex_1())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::MEDIUM)
                    .text_ellipsis()
                    .child(title),
            )
            .child(
                div()
                    .flex_none()
                    .text_sm()
                    .text_color(if active { rgb(palette.accent) } else { muted })
                    .child(phase),
            );
        let progress = div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .when(!narrow, |line| line.flex_1().min_w(ui::rem(280.)))
            .text_sm()
            .text_color(muted)
            .font_features(ui::tabular_numbers())
            .child(
                div()
                    .w(ui::rem(134.))
                    .child(download_size(entry.progress.bytes, entry.progress.total)),
            )
            .when_some(fraction, |line, fraction| {
                line.child(
                    div()
                        .h(ui::rem(4.))
                        .flex_1()
                        .bg(palette.panel_border())
                        .rounded_full()
                        .child(
                            div()
                                .h_full()
                                .w(relative(fraction))
                                .bg(if active {
                                    rgb(palette.primary_fill())
                                } else {
                                    muted
                                })
                                .rounded_full(),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .w(ui::rem(48.))
                        .text_right()
                        .child(format!("{:.1}%", fraction * 100.)),
                )
            });
        let row = page::interactive_row(format!("{}-{}-{:?}", key.bvid, key.cid, key.kind), palette)
            .flex()
            .items_center()
            .gap_2()
            .min_h(ui::rem(44.))
            .px_1()
            .py_2()
            .border_b_1()
            .border_color(palette.panel_border())
            .when(checked, |row| row.bg(palette.selection_fill()))
            .children(selection.map(|(checkbox, _)| checkbox))
            .child(
                div()
                    .id("entry")
                    .flex()
                    .flex_col()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .when(action.is_some(), |body| body.cursor_pointer().on_click(activate()))
                    .child(
                        div()
                            .flex()
                            .gap_4()
                            .items_center()
                            .when(narrow, |body| body.flex_col().items_stretch().gap_1())
                            .child(label)
                            .child(progress),
                    )
                    .children(error.map(|error| div().text_sm().text_color(muted).child(error.clone()))),
            )
            .when(cache.selection.is_none(), |row| {
                row.child(div().w(ui::rem(72.)).flex().justify_end().children(action.map(|label| {
                    Button::new("cache-action")
                        .small()
                        .secondary()
                        .outline()
                        .label(label)
                        .on_click(activate())
                })))
            });
        if cache.selection.is_some() {
            row.into_any_element()
        } else {
            let remove = self.cache_removal(entry, busy, cx);
            let menu = self.cache_row_menu(entry, None, busy, remove, cx);
            let more = menu.more();
            menu.bind(row.child(more))
        }
    }

    fn cached_controls(
        &self,
        entry: &Entry,
        layout: MediaLayout,
        media: Option<MediaAvailability>,
        inspect: Option<bool>,
        busy: bool,
        cx: &Context<Self>,
    ) -> (CardMenu, page::RowActions) {
        let quick = if media == Some(MediaAvailability::Incomplete) {
            let retry = entry.key();
            layout
                .action_button("retry-cache", IconName::Download, "重新下载")
                .disabled(busy)
                .on_click(move |_, _, cx| {
                    downloads::global(cx).update(cx, |queue, cx| queue.retry_cached(&retry, cx))
                })
        } else {
            let directory = entry.directory();
            layout
                .action_button("cache-folder", IconName::FolderOpen, cache_folder_label())
                .on_click(move |_, _, cx| cx.open_with_system(&directory))
        };
        let remove = self.cache_removal(entry, busy, cx);
        let actions = page::RowActions::default().child(quick).child(remove.button(layout));
        (self.cache_row_menu(entry, inspect, busy, remove, cx), actions)
    }

    fn cache_removal(&self, entry: &Entry, busy: bool, cx: &Context<Self>) -> CardRemoval {
        let key = entry.key();
        let label = match entry.state {
            State::Complete => "删除离线缓存",
            State::DeleteFailed(_) => "删除",
            _ => "取消任务",
        };
        CardRemoval::new(
            label,
            busy || entry.state == State::Removing,
            cx.listener(move |view, _, window, cx| {
                view.confirm_cache_removal(vec![key.clone()], window, cx);
            }),
        )
    }

    fn cache_row_menu(
        &self,
        entry: &Entry,
        inspect: Option<bool>,
        busy: bool,
        remove: CardRemoval,
        cx: &Context<Self>,
    ) -> CardMenu {
        let key = entry.key();
        let directory = entry.directory();
        let cached = entry.state == State::Complete;
        let view = cx.weak_entity();
        CardMenu::new(None, move |mut menu, window, cx| {
            if cached {
                let directory = directory.clone();
                menu = menu.item(
                    PopupMenuItem::new(cache_folder_label())
                        .on_click(move |_, _, cx| cx.open_with_system(&directory)),
                );
            }
            if let Some(inspect) = inspect {
                let view = view.clone();
                let target = key.clone();
                menu = menu.item(
                    PopupMenuItem::new(if inspect {
                        "收起空降片段"
                    } else {
                        "空降片段"
                    })
                    .on_click(move |_, _, cx| {
                        let _ = view.update(cx, |view, cx| {
                            let Some(cache) = view.offline() else {
                                return;
                            };
                            let mut cache = cache.borrow_mut();
                            cache.inspect =
                                (cache.inspect.as_ref() != Some(&target)).then(|| target.clone());
                            cx.notify();
                        });
                    }),
                );
                menu = if busy {
                    menu.item(PopupMenuItem::new("更新缓存资料").disabled(true))
                } else {
                    let key = key.clone();
                    menu.submenu("更新缓存资料", window, cx, move |menu, _, _| {
                        refresh_items(menu, std::slice::from_ref(&key))
                    })
                };
            }
            menu.item(ui::feedback::copy_text_item(
                "复制链接",
                format!("https://www.bilibili.com/video/{}", key.bvid),
            ))
            .item(ui::feedback::copy_text_item("复制 BV 号", key.bvid.to_string()))
            .separator()
            .item(remove.item())
        })
    }

    fn confirm_cache_removal(&mut self, keys: Vec<Key>, window: &mut Window, cx: &mut Context<Self>) {
        let answer = ui::confirm(
            window,
            cx,
            format!("删除 {} 项离线缓存？", keys.len()),
            Some("下载任务和本地文件将一并删除。".into()),
            ConfirmAction::Danger("删除"),
        );
        cx.spawn(async move |_, cx| {
            if answer.recv().await == Ok(true) {
                cx.update(|cx| downloads::global(cx).update(cx, |queue, cx| queue.remove(keys, cx)));
            }
        })
        .detach();
    }
}

fn metadata_details(info: std::io::Result<Metadata>, palette: Palette) -> Div {
    let info = match info {
        Ok(info) => info,
        Err(error) => return ui::notice(palette, "无法读取缓存资料", Some(&error.to_string())),
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .border_t_1()
        .border_color(palette.panel_border())
        .pt_2()
        .text_sm()
        .when(info.clips.is_empty(), |body| {
            body.child(div().text_color(rgb(palette.muted)).child("暂无空降片段"))
        })
        .children(info.clips.iter().map(|clip| {
            div().child(format!(
                "{} · {} 至 {}",
                clip.title,
                time((clip.start * 1000.) as u64),
                time((clip.end * 1000.) as u64)
            ))
        }))
        .children(
            info.warnings
                .into_iter()
                .map(|warning| div().text_color(rgb(palette.muted)).child(warning)),
        )
}

fn refresh_items(menu: PopupMenu, keys: &[Key]) -> PopupMenu {
    let all = keys.to_vec();
    let menu = menu.item(PopupMenuItem::new("更新全部资料").on_click(move |_, _, cx| {
        downloads::global(cx).update(cx, |queue, cx| {
            queue.refresh(
                downloads::RefreshRequest::CachePage { keys: &all, kinds: &UpdateKind::ALL },
                cx,
            )
        });
    }));
    UpdateKind::ALL.into_iter().fold(menu, |menu, kind| {
        let keys = keys.to_vec();
        menu.item(PopupMenuItem::new(format!("更新{}", kind.label())).on_click(move |_, _, cx| {
            downloads::global(cx).update(cx, |queue, cx| {
                queue.refresh(downloads::RefreshRequest::CachePage { keys: &keys, kinds: &[kind] }, cx)
            });
        }))
    })
}

fn task_title(entry: &Entry) -> String {
    let title = episode_display_title(&entry.episode);
    match entry.options.kind() {
        Kind::Audio => format!("{title} · 音频"),
        Kind::Video => title.to_owned(),
    }
}

fn cache_size(bytes: u64) -> String {
    ui::format_bytes(bytes).replace(".00 ", " ").replace(".0 ", " ")
}

fn download_size(bytes: u64, total: Option<u64>) -> String {
    let done = cache_size(bytes);
    let Some(total) = total.filter(|&total| total > 0) else {
        return format!("{done} / 待获取");
    };
    let total = cache_size(total);
    let done = match (done.split_once(' '), total.split_once(' ')) {
        (Some((value, unit)), Some((_, target))) if unit == target => value,
        _ => &done,
    };
    format!("{done} / {total}")
}

fn cache_labels(
    layout: MediaLayout,
    kind: Kind,
    progress: Option<Progress>,
    media: Option<MediaAvailability>,
) -> (String, Option<String>) {
    let (status, size) = match media {
        Some(MediaAvailability::Available { bytes }) => (None, Some(cache_size(bytes))),
        Some(MediaAvailability::Incomplete) => (Some("文件缺失或不完整"), None),
        Some(MediaAvailability::ReadError(_)) => (Some("无法读取缓存文件"), None),
        None => (Some("正在检查文件…"), None),
    };
    let audio = (kind == Kind::Audio).then_some("音频");
    let (labels, metadata) = match layout {
        MediaLayout::Grid => {
            let label = match (status, progress) {
                (Some(message), _) => message.to_owned(),
                (_, Some(Progress::Elapsed(elapsed))) if !elapsed.is_zero() => {
                    format!("看到 {}", page::duration_label(elapsed))
                }
                _ => page::progress_label(progress).unwrap_or_else(|| "未观看".into()),
            };
            ([audio.map(str::to_owned), Some(label), size], None)
        }
        MediaLayout::List => (
            [
                audio.map(str::to_owned),
                status.map(str::to_owned),
                page::progress_label(progress),
            ],
            size,
        ),
    };
    (labels.into_iter().flatten().collect::<Vec<_>>().join(" · "), metadata)
}

fn cache_progress(entry: &Entry) -> (Duration, Option<Progress>) {
    let duration = Duration::from_millis(entry.episode.duration_ms);
    let position = Duration::from_millis(entry.position_ms);
    let progress = if !duration.is_zero() && position >= duration {
        Some(Progress::Completed)
    } else {
        Some(Progress::Elapsed(position))
    };
    (duration, progress)
}

fn cache_folder_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "在访达中打开"
    } else if cfg!(target_os = "windows") {
        "在文件资源管理器中打开"
    } else {
        "在文件管理器中打开"
    }
}

fn time(millis: u64) -> String {
    page::duration_label(Duration::from_millis(millis))
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::{accounts::Identity, download::Episode, links::Bvid, offline::Options};
    use std::num::{NonZeroU32, NonZeroU64};

    #[test]
    fn download_sizes_only_share_matching_units_and_handle_unknown_totals() {
        assert_eq!(download_size(96 << 20, Some(512 << 20)), "96 / 512 MiB");
        assert_eq!(download_size(512 << 20, Some(1 << 30)), "512 MiB / 1 GiB");
        assert_eq!(download_size(1536, None), "1.5 KiB / 待获取");
        assert_eq!(download_size(0, Some(0)), "0 B / 待获取");
    }

    #[test]
    fn cached_grid_combines_progress_and_size_and_prioritizes_file_errors() {
        let available = Some(MediaAvailability::Available { bytes: 512 << 20 });
        let start = Some(Progress::Elapsed(Duration::ZERO));
        let elapsed = Some(Progress::Elapsed(Duration::from_secs(112)));
        let grid = |kind, progress, media| cache_labels(MediaLayout::Grid, kind, progress, media);
        assert_eq!(grid(Kind::Video, start, available), ("未观看 · 512 MiB".into(), None));
        assert_eq!(grid(Kind::Video, elapsed, available), ("看到 01:52 · 512 MiB".into(), None));
        assert_eq!(
            grid(Kind::Audio, Some(Progress::Completed), available),
            ("音频 · 已看完 · 512 MiB".into(), None)
        );
        assert_eq!(
            grid(Kind::Video, elapsed, Some(MediaAvailability::Incomplete)),
            ("文件缺失或不完整".into(), None)
        );
        assert_eq!(grid(Kind::Video, start, None), ("正在检查文件…".into(), None));
        assert_eq!(
            cache_labels(MediaLayout::List, Kind::Video, start, available),
            (String::new(), Some("512 MiB".into()))
        );
    }

    fn series_entries() -> Vec<Entry> {
        let mut entries = (1..=6)
            .rev()
            .map(|part| {
                let mut entry = Entry::new(
                    Episode {
                        bvid: Bvid::from_aid(NonZeroU64::MIN).unwrap(),
                        aid: None,
                        cid: NonZeroU64::new(u64::from(part)).unwrap(),
                        part: NonZeroU32::new(part).unwrap(),
                        episode_id: None,
                        video_title: "系列".into(),
                        title: format!("第{part}集"),
                        cover: None,
                        duration_ms: 1000,
                        group: None,
                    },
                    Options::Audio { audio_quality: 30280 },
                    Identity::Guest,
                    Default::default(),
                );
                entry.state = State::Complete;
                entry
            })
            .collect::<Vec<_>>();
        entries[0].state = State::Downloading;
        entries
    }

    fn available(_: &Key) -> Option<MediaAvailability> {
        Some(MediaAvailability::Available { bytes: 512 << 20 })
    }

    #[test]
    fn queue_summary_and_expanded_positions_follow_priority_and_retain_selection_scope() {
        let mut entries = series_entries();
        entries[1].state = State::Queued;
        entries[2].state = State::Downloading;
        entries[3].state = State::Paused;
        entries[4].state = State::Queued;
        let priority = entries[4].key();
        let build = |folded: &[TaskSection]| {
            let display = TaskDisplay { priority: Some(&priority), folded };
            CacheIndex::build(&entries, "", 3, None, display, available)
        };
        let collapsed = build(&[TaskSection::Queued, TaskSection::Paused]);
        assert!(matches!(
            collapsed.rows.as_slice(),
            [
                CacheRow::Tasks,
                CacheRow::Download(0),
                CacheRow::Download(2),
                CacheRow::Section {
                    section: TaskSection::Queued,
                    count: 2,
                    next: Some(4)
                },
                CacheRow::Section { section: TaskSection::Paused, count: 1, next: None },
                CacheRow::Cached,
                CacheRow::Media(_),
            ]
        ));
        assert_eq!(collapsed.last_active_row, Some(2));
        let expanded = build(&[]);
        assert_eq!(collapsed.tasks.keys, expanded.tasks.keys);
        assert_eq!(expanded.tasks.keys.len(), 5);
        assert!(matches!(
            &expanded.rows[4..8],
            [
                CacheRow::Waiting { index: 4, position: 1 },
                CacheRow::Waiting { index: 1, position: 2 },
                CacheRow::Section { section: TaskSection::Paused, .. },
                CacheRow::Download(3),
            ]
        ));
    }

    #[test]
    fn last_task_completing_leaves_only_cached_cards_and_empty_queue_has_no_rows() {
        let mut entries = series_entries();
        entries[0].state = State::Complete;
        let cached = CacheIndex::build(&entries, "", 3, None, TaskDisplay::default(), available);
        assert!(matches!(cached.rows.as_slice(), [CacheRow::Media(_)]));
        assert_eq!(cached.cached.keys.len(), 6);
        let empty = CacheIndex::build(&[], "", 3, None, TaskDisplay::default(), available);
        assert!(empty.rows.is_empty());
    }

    #[test]
    fn collections_share_a_row_with_singles_and_select_only_complete_episodes() {
        let mut entries = series_entries();
        let mut video = entries[1].clone();
        video.options = Options::Video { video: 80, audio: None, play_info: false };
        entries.push(video);
        let all = CacheIndex::build(&entries, "", 3, None, TaskDisplay::default(), available);
        let [
            CacheRow::Tasks,
            CacheRow::Download(0),
            CacheRow::Cached,
            CacheRow::Media(row),
        ] = all.rows.as_slice()
        else {
            panic!()
        };
        let [
            CacheItem::Episode { index: 6, .. },
            CacheItem::Series(SeriesCard { first, group, subtitle }),
        ] = row.as_slice()
        else {
            panic!()
        };
        assert_eq!(*first, 5);
        assert_eq!(subtitle, "音频 · 未观看 · 2.50 GiB");
        assert_eq!(group.keys.len(), 5);
        assert_eq!(all.cached.keys.len(), 6);
        assert!(all.tasks.keys.is_disjoint(&group.keys));
        assert!(!group.keys.contains(&entries[6].key()));
        assert_eq!(group.selected_count(&all.cached.keys), 5);
        assert!(all.can_pause && !all.can_resume);
        entries[0].state = State::Paused;
        let paused = CacheIndex::build(&entries, "", 1, None, TaskDisplay::default(), available);
        assert!(!paused.can_pause && paused.can_resume);
        assert_eq!(paused.rows.len(), 6);
    }

    #[test]
    fn filtered_cache_rows_keep_the_complete_ordered_playlist_and_limit_selection() {
        let entries = series_entries();
        let id = (entries[1].group_key(), Kind::Audio);
        for series in [None, Some(&id)] {
            let filtered =
                CacheIndex::build(&entries, "第3集", 3, series, TaskDisplay::default(), available);
            let Some(CacheRow::Media(row)) = filtered.rows.last() else {
                panic!()
            };
            let [CacheItem::Episode { index: 3, playlist }] = row.as_slice() else {
                panic!()
            };
            assert_eq!(*filtered.cached.keys, BTreeSet::from([entries[3].key()]));
            assert_eq!(playlist.iter().map(|key| key.cid.get()).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
        }
        let detail = CacheIndex::build(&entries, "", 3, Some(&id), TaskDisplay::default(), available);
        assert!(matches!(
            detail.rows.as_slice(),
            [CacheRow::Cached, CacheRow::Media(_), CacheRow::Media(_)]
        ));
        assert!(detail.tasks.keys.is_empty());
        let tasks = CacheIndex::build(&entries, "第6集", 1, None, TaskDisplay::default(), available);
        assert!(matches!(tasks.rows.as_slice(), [CacheRow::Tasks, CacheRow::Download(0)]));
        assert!(
            CacheIndex::build(&entries, "第7集", 1, None, TaskDisplay::default(), available)
                .rows
                .is_empty()
        );
        let one = CacheIndex::build(&entries[1..2], "", 3, Some(&id), TaskDisplay::default(), available);
        assert_eq!(one.detail.unwrap().playlist.len(), 1);
        assert!(
            CacheIndex::build(&[], "", 3, Some(&id), TaskDisplay::default(), available)
                .rows
                .is_empty()
        );
    }

    #[test]
    fn series_continuation_follows_episode_order_and_skips_unavailable_files() {
        let mut entries = series_entries();
        let id = (entries[1].group_key(), Kind::Audio);
        let summary = |entries: &[Entry], missing: Option<Key>| {
            CacheIndex::build(entries, "", 3, Some(&id), TaskDisplay::default(), |key| {
                if missing.as_ref() == Some(key) {
                    Some(MediaAvailability::Incomplete)
                } else {
                    available(key)
                }
            })
            .detail
            .unwrap()
            .summary
        };
        entries[5].position_ms = 1000;
        assert_eq!(summary(&entries, None).play, Some((entries[4].key(), "继续播放")));
        entries[4].position_ms = 100;
        entries[2].position_ms = 600;
        let current = summary(&entries, None);
        assert_eq!(current.play, Some((entries[2].key(), "继续播放")));
        assert_eq!(current.subtitle, "音频 · 看到第 4 集 · 2.50 GiB");
        let missing = summary(&entries, Some(entries[2].key()));
        assert_eq!(missing.play, Some((entries[4].key(), "继续播放")));
        assert_eq!(missing.subtitle, "音频 · 1 集不可用");
    }
}
