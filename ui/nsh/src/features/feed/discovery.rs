use super::*;
use crate::{
    picker::{Choice, Picker},
    theme::icons,
};
use futures_util::{
    FutureExt, StreamExt,
    future::{LocalBoxFuture, WeakShared},
    stream::{self, FuturesUnordered},
};
use nsh_client::live::{
    self, Browse as Section, LiveArea, LiveRoomCard, LiveSort,
    discovery::{self as model, Area, Layout, Source},
};
use nsh_core::time::{Instant, now};
use std::{
    num::{NonZeroU32, NonZeroU64},
    ops::Range,
    time::Duration,
};

type Directory = LocalBoxFuture<'static, Result<Rc<Vec<LiveArea>>, String>>;

#[derive(Clone, Copy)]
pub(super) struct Home {
    pub areas: Signal<Rc<Vec<LiveArea>>>,
    directory: Stored<Option<WeakShared<Directory>>>,
    hidden: Stored<HashSet<NonZeroU64>>,
    write: Task,
    saving: Signal<bool>,
    wake: modular::DemandWake,
}

#[derive(Clone, Default)]
pub(super) struct Snapshot {
    blocks: Vec<Block>,
    areas: HashMap<NonZeroU64, Area>,
    balanced: bool,
    balanced_order: Vec<Rc<Card>>,
    window: Range<usize>,
    lookahead: Option<Source>,
    popular_at: Option<Instant>,
    next: Option<NonZeroU32>,
    ranking: bool,
}

#[derive(Clone)]
struct Block {
    source: Source,
    limit: usize,
    pool: Vec<Rc<Card>>,
    offset: usize,
    range: Range<usize>,
    status: Status,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Pending,
    Ready,
    Failed,
}

impl Snapshot {
    pub fn pending(&self) -> bool {
        self.demand().next().is_some()
    }

    #[cfg(test)]
    pub(super) fn window(&self) -> Range<usize> {
        self.window.clone()
    }

    pub(super) fn demand(&self) -> impl Iterator<Item = Source> + '_ {
        self.blocks
            .iter()
            .take(self.window.end)
            .skip(self.window.start)
            .filter(|g| g.status == Status::Pending)
            .map(|g| g.source)
    }

    fn viewport(&mut self, lines: &[Line], first: usize, last: usize, forward: bool) -> bool {
        if self.ranking {
            return false;
        }
        let blocks = &self.blocks;
        let update = modular::viewport_window(
            self.window.clone(),
            blocks.len(),
            lines,
            (first, last),
            forward,
            |line| {
                blocks.iter().position(|block| match line {
                    Line::Heading(s) | Line::Notice(Some(s), _) => *s == block.source,
                    Line::Cards(i, _) => block.range.contains(i),
                    _ => false,
                })
            },
            |line, idx| {
                blocks
                    .get(idx)
                    .is_some_and(|b| *line == Line::Heading(b.source))
            },
        );
        self.lookahead = update
            .lookahead
            .and_then(|idx| blocks.get(idx))
            .map(|b| b.source);
        self.window = update.window;
        update.jumped
    }

    fn reuse_popular(&mut self, home: &Self) -> bool {
        let Some(loaded) = home
            .popular_at
            .filter(|t| now().saturating_duration_since(*t) < Duration::from_secs(60))
        else {
            return false;
        };
        let Some(popular) = home
            .blocks
            .iter()
            .find(|g| g.source == Source::Popular && !g.pool.is_empty())
        else {
            return false;
        };
        self.popular_at = Some(loaded);
        self.balanced_order.clone_from(&popular.pool);
        for card in &popular.pool {
            if let Some(id) = card.active_live_room()
                && let Some(area) = home.areas.get(&id)
            {
                self.areas.insert(id, *area);
            }
        }
        self.blocks[0].pool.clone_from(&popular.pool);
        self.blocks[0].status = Status::Ready;
        self.order(self.balanced);
        true
    }

    pub fn badge(&self, b: Browser, id: NonZeroU64, index: usize) -> Option<String> {
        let area = *self.areas.get(&id)?;
        let matching = self
            .blocks
            .iter()
            .any(|block| block.source == Source::Area(area) && block.range.contains(&index));
        (!matching).then(|| b.live_home.label(area))
    }

    pub(super) fn new(layout: &Layout, ranking: bool) -> Self {
        let sources = if ranking {
            vec![(Source::Popular, MAX_CARDS)]
        } else {
            layout.visible().collect()
        };
        let blocks: Vec<Block> = sources
            .into_iter()
            .map(|(source, limit)| Block {
                source,
                limit: if source == Source::Platform {
                    MAX_CARDS
                } else {
                    limit
                },
                pool: vec![],
                offset: 0,
                range: 0..0,
                status: Status::Pending,
            })
            .collect();
        let initial_window = if ranking { 1 } else { modular::INITIAL_BLOCKS }.min(blocks.len());
        Self {
            ranking,
            balanced: !ranking,
            window: 0..initial_window,
            blocks,
            ..Default::default()
        }
    }

    pub(super) fn set(
        &mut self,
        source: Source,
        rooms: impl Iterator<Item = LiveRoomCard>,
        areas: &[LiveArea],
        append: bool,
    ) {
        let Some(block) = self.blocks.iter_mut().find(|b| b.source == source) else {
            return;
        };
        if !append {
            block.pool.clear();
            block.offset = 0
        }
        let mut seen: HashSet<_> = block
            .pool
            .iter()
            .filter_map(|c| c.active_live_room())
            .collect();
        for room in rooms.filter(|r| r.live && seen.insert(r.room)) {
            if block.pool.len() >= MAX_CARDS {
                self.next = None;
                break;
            }
            if let Some(area) =
                room.area
                    .as_deref()
                    .and_then(|n| model::find(areas, n))
                    .or(match source {
                        Source::Area(a) => Some(a),
                        _ => None,
                    })
            {
                self.areas.insert(room.room, area);
            }
            block.pool.push(Rc::new(Card::live(room)));
        }
        block.status = Status::Ready;
    }

    fn project(&mut self, mut seen: HashSet<NonZeroU64>) -> Vec<Rc<Card>> {
        let mut result = vec![];
        for block in &mut self.blocks {
            let start = result.len();
            let count = block.pool.len();
            for card in block.pool.iter().cycle().skip(block.offset).take(count) {
                if result.len() - start >= block.limit || result.len() >= MAX_CARDS {
                    break;
                }
                if card.active_live_room().is_some_and(|id| seen.insert(id)) {
                    result.push(card.clone());
                }
            }
            block.range = start..result.len();
        }
        result
    }
}

impl Home {
    pub fn new() -> Self {
        Self {
            areas: signal(Rc::default()),
            directory: stored(None),
            hidden: stored(HashSet::new()),
            write: Task::new(),
            saving: signal(false),
            wake: modular::DemandWake::new(),
        }
    }

    pub fn clear(self) {
        self.directory.replace(None);
        self.areas.set(Rc::default());
        self.hidden.with(HashSet::clear);
    }

    pub async fn directory(
        self,
        b: Browser,
        priority: Priority,
        refresh: bool,
    ) -> Result<Rc<Vec<LiveArea>>, String> {
        if !refresh {
            let areas = self.areas.get_untracked();
            if !areas.is_empty() {
                return Ok(areas);
            }
            if let Some(request) = self.directory.get().and_then(|weak| weak.upgrade()) {
                return request.await;
            }
        }
        let client = b.shell.client.get();
        let mode = if refresh {
            SnapshotLoad::Refresh
        } else {
            SnapshotLoad::Open
        };
        let request = async move {
            let result = client
                .read(priority, move |app| live::areas_with_mode(app, mode))
                .await;
            let (areas, _) = result.map_err(|error| {
                log::warn!("live directory: {}", error.diagnostic());
                describe(&error)
            })?;
            Ok(Rc::new(areas))
        }
        .boxed_local()
        .shared();
        self.directory.replace(request.downgrade());
        request.await
    }

    pub fn save(self, b: Browser, layout: Layout, close: bool) {
        if self.saving.get_untracked() {
            return;
        }
        let expected = b.shell.preferences.get_untracked();
        let mut next = expected.clone();
        next.live_home = layout;
        let client = b.shell.client.get();
        self.saving.set(true);
        self.write.start(async move {
            let saved = client.update_preferences(expected, next.clone()).await;
            self.saving.set(false);
            if saved.is_err() {
                b.shell.preferences.set(client.preferences());
                b.notify("首页布局保存失败，请重试");
                return;
            }
            b.shell.preferences.set(next.normalized());
            if close && b.sheet.get_untracked() == Some(Sheet::Index(index::Page::Live)) {
                b.sheet.set(None)
            }
            let home = Tab::Live.root();
            b.tabs.with(|tabs| tabs.retain(|r| r != &home));
            for stack in [b.previous, b.forward] {
                stack.with(|s| {
                    for origin in s {
                        if origin.grid.route == home {
                            origin.grid.rows = Rows::default()
                        }
                    }
                })
            }
            if b.route.get_untracked() == home {
                b.reset_grid();
                b.fetch(Load::Open);
            }
        })
    }

    fn toggle(self, b: Browser, a: Area) {
        let mut layout = b.shell.preferences.with_untracked(|p| p.live_home.clone());
        if layout.pins.contains(&a) {
            layout.remove(a)
        } else if layout.pins.len() == Layout::MAX_PINS {
            return b.notify("常用分区已满");
        } else {
            layout.add(a, 0)
        }
        self.save(b, layout, false)
    }

    pub fn apply(self, b: Browser) {
        let mut seen = self.hidden.get();
        let following = b
            .shell
            .preferences
            .with_untracked(|p| p.live_home.following);
        if following
            && !b
                .rows
                .with(|r| r.discovery.as_ref().is_some_and(|s| s.ranking))
        {
            b.live_following.exclude(&mut seen);
        }
        let count = b.rows.with(|r| {
            let s = r.discovery.as_mut()?;
            r.items = s.project(seen);
            r.tail.finish_append(s.next.map(Cursor::Page), false);
            Some(r.items.len())
        });
        if let Some(count) = count {
            b.count.set(count);
            b.revision.update(|n| *n += 1);
        }
    }

    pub fn popular_areas(self, b: Browser) -> Vec<Area> {
        b.rows.with(|r| {
            let Some(s) = &r.discovery else { return vec![] };
            let Some(hot) = s.blocks.iter().find(|g| g.source == Source::Popular) else {
                return vec![];
            };
            let mut seen = HashSet::new();
            hot.pool
                .iter()
                .filter_map(|c| s.areas.get(&c.active_live_room()?).copied())
                .filter(|a| seen.insert(*a))
                .take(6 + Layout::MAX_PINS)
                .collect()
        })
    }

    pub fn load(self, b: Browser, mode: Load, ranking: bool) {
        if mode != Load::More {
            let layout = b.shell.preferences.with_untracked(|p| p.live_home.clone());
            let mut snapshot = Snapshot::new(&layout, ranking);
            if ranking
                && let Some(previous) = b.rows.with(|r| r.discovery.as_ref().map(|s| s.balanced))
            {
                snapshot.balanced = previous;
            }
            let reused = ranking
                && mode == Load::Open
                && b.previous.with(|stack| {
                    stack
                        .front()
                        .and_then(|origin| origin.grid.rows.discovery.as_ref())
                        .is_some_and(|home| snapshot.reuse_popular(home))
                });
            b.rows.replace(Rows {
                discovery: Some(snapshot),
                ..Default::default()
            });
            b.history.identity.replace(None);
            b.grid_reveal.reset_viewport();
            b.grid_reveal
                .set_grid_layout(b.geometry.get_untracked().columns.max(1), 5);
            b.list.scroll_to_offset(px(0.), false);
            b.scrolled(0.);
            b.visible.replace(None);
            modular::reset_viewable_to_top(b.viewable_lines);
            if !reused {
                b.load.set(FeedLoad::Loading {
                    mode,
                    refreshing: mode == Load::Refresh,
                });
                if let Some((first, last)) = b.viewable_lines.get() {
                    let current = untracked(|| lines(b));
                    b.rows.with(|r| {
                        if let Some(snapshot) = r.discovery.as_mut() {
                            snapshot.viewport(&current, first, last, true);
                            modular::keep_top_floor(
                                &mut snapshot.window,
                                first,
                                snapshot.blocks.len(),
                            );
                        }
                    });
                }
            }
            self.apply(b);
            if reused {
                return;
            }
        }
        self.resume(b, mode)
    }

    pub fn sync(self, b: Browser, lines: &[Line], first: usize, last: usize) {
        let Some(pending) = b.rows.with(|r| {
            let snapshot = r.discovery.as_mut()?;
            snapshot.viewport(lines, first, last, true);
            modular::keep_top_floor(&mut snapshot.window, first, snapshot.blocks.len());
            Some(snapshot.pending())
        }) else {
            return;
        };
        self.wake
            .schedule(b, pending, false, || self.resume(b, Load::Open));
    }

    pub fn visible(self, b: Browser, lines: &[Line], first: usize, last: usize, forward: bool) {
        let Some((pending, jumped)) = b.rows.with(|r| {
            let snapshot = r.discovery.as_mut()?;
            let jumped = snapshot.viewport(lines, first, last, forward);
            Some((snapshot.pending(), jumped))
        }) else {
            return;
        };
        self.wake
            .schedule(b, pending, jumped, || self.resume(b, Load::Open));
    }

    pub fn resume(self, b: Browser, mode: Load) {
        let client = b.shell.client.get();
        b.load.set(FeedLoad::Loading {
            mode,
            refreshing: mode == Load::Refresh,
        });
        b.request.start(async move {
            if mode == Load::More && !self.append(b, &client).await {
                return;
            }
            if mode != Load::More
                && (self.areas.with_untracked(|a| a.is_empty()) || mode == Load::Refresh)
                && let Ok(areas) = self
                    .directory(b, Priority::Interactive, mode == Load::Refresh)
                    .await
            {
                self.areas.set(areas);
            }
            let areas = self.areas.get_untracked();
            let mut active = HashSet::new();
            let mut requests = FuturesUnordered::new();
            loop {
                let seen = self.wake.version();
                while requests.len() < 2 {
                    let job = b.rows.with(|r| {
                        let snapshot = r.discovery.as_ref()?;
                        let source = snapshot.demand().find(|s| !active.contains(s))?;
                        Some((source, Priority::page(snapshot.lookahead == Some(source))))
                    });
                    let Some((source, priority)) = job else { break };
                    active.insert(source);
                    requests.push(load_block(
                        &client,
                        &areas,
                        source,
                        priority,
                        mode == Load::Refresh,
                    ));
                }
                if requests.is_empty() {
                    break;
                }
                let Some((source, result)) = self.wake.next(&mut requests, seen, 2).await else {
                    continue;
                };
                active.remove(&source);
                b.rows.with(|r| {
                    let Some(s) = r.discovery.as_mut() else {
                        return;
                    };
                    if let Some(data) = result {
                        if source == Source::Platform {
                            s.next = data.next;
                        }
                        s.set(source, data.rooms.into_iter(), &areas, false);
                        if source == Source::Popular {
                            s.popular_at = Some(now());
                            if s.ranking {
                                s.balanced_order = s.blocks[0].pool.clone();
                                s.order(s.balanced);
                            }
                        }
                    } else if let Some(g) = s.blocks.iter_mut().find(|g| g.source == source) {
                        g.status = Status::Failed;
                    }
                });
                self.apply(b);
            }
            b.load.set(FeedLoad::Idle)
        });
    }

    async fn append(self, b: Browser, client: &Client) -> bool {
        let Some(page) = b.rows.with(|r| r.discovery.as_ref()?.next) else {
            return true;
        };
        let result = client
            .read(Priority::Interactive, move |app| {
                live::page(app, Section::Hot, page)
            })
            .await;
        let data = match result {
            Ok(data) => data,
            Err(error) => {
                log::warn!("live platform: {}", error.diagnostic());
                b.load.set(FeedLoad::Failed {
                    mode: Load::More,
                    message: describe(&error),
                    needs_sign_in: false,
                });
                return false;
            }
        };
        let before = b.count.get_untracked();
        let next = b.rows.with(|r| {
            let s = r.discovery.as_mut()?;
            s.next = data.next;
            s.set(
                Source::Platform,
                data.rooms.into_iter(),
                &self.areas.get_untracked(),
                true,
            );
            s.next
        });
        self.apply(b);
        if before == b.count.get_untracked() {
            b.rows
                .with(|r| r.tail.finish_append(next.map(Cursor::Page), true));
        }
        true
    }

    pub fn label(self, a: Area) -> String {
        self.areas
            .with_untracked(|areas| model::name(areas, a).map(str::to_owned))
            .unwrap_or_else(|| format!("分区 {}", a.child.unwrap_or(a.parent)))
    }

    fn enter(self, b: Browser, a: Area, detail: bool, sort: LiveSort) {
        let route = Browse::Live(
            Section::Channel {
                area: a,
                sort,
                detail,
            },
            self.label(a),
        );
        if detail
            && !b.route.with_untracked(|r| {
                matches!(r, Browse::Live(Section::Channel { detail: true, .. }, _))
            })
        {
            b.open_grid(route, None)
        } else {
            b.go(route)
        }
    }
}

async fn load_block(
    client: &Client,
    areas: &[LiveArea],
    source: Source,
    priority: Priority,
    refresh: bool,
) -> (Source, Option<live::Page>) {
    let mode = if refresh {
        SnapshotLoad::Refresh
    } else {
        SnapshotLoad::Open
    };
    let read = |section| async move {
        client
            .read(priority, move |app| {
                live::page_with_mode(app, section, NonZeroU32::MIN, mode)
            })
            .await
            .map_err(|e| log::warn!("live block {source:?}: {}", e.diagnostic()))
            .ok()
    };
    let data = match source {
        Source::Popular => {
            let mut groups = stream::iter(model::samples(areas))
                .map(|Area { parent, child }| read(Section::Area { parent, child }))
                .enumerate()
                .map(|(i, request)| async move { request.await.map(|page| (i, page.rooms)) })
                .buffer_unordered(2)
                .filter_map(std::future::ready)
                .collect::<Vec<_>>()
                .await;
            groups.sort_unstable_by_key(|(index, _)| *index);
            (!groups.is_empty()).then(|| live::Page {
                rooms: model::ranked(groups.into_iter().map(|(_, rooms)| rooms), true),
                next: None,
            })
        }
        Source::Area(Area { parent, child }) => read(Section::Area { parent, child }).await,
        Source::Platform => read(Section::Hot).await,
    };
    (source, data)
}

impl Snapshot {
    fn order(&mut self, balanced: bool) {
        self.balanced = balanced;
        if let Some(block) = self.blocks.first_mut() {
            if balanced {
                block.pool.clone_from(&self.balanced_order);
            } else {
                block.pool.sort_by_key(|c| std::cmp::Reverse(c.views));
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Line {
    Shortcuts,
    Following,
    Heading(Source),
    Cards(usize, usize),
    Notice(Option<Source>, usize),
}

pub(super) fn lines(b: Browser) -> Vec<Line> {
    let columns = b.geometry.get().columns.max(1);
    let count = b.count.get();
    b.revision.get();
    let mut out = vec![Line::Shortcuts];
    if !b.route.with(subpage)
        && b.shell.preferences.with(|p| p.live_home.following)
        && b.live_following.visible()
    {
        out.push(Line::Following);
    }
    b.rows.with(|r| {
        let mut section = |source: Option<Source>, range: Range<usize>, pending: usize| {
            if let Some(s) = source {
                out.push(Line::Heading(s))
            }
            if range.is_empty() {
                out.extend((0..pending.max(1).div_ceil(columns)).map(|i| Line::Notice(source, i)))
            }
            for i in range.clone().step_by(columns) {
                out.push(Line::Cards(i, columns.min(range.end - i)));
            }
        };
        if let Some(snapshot) = &r.discovery {
            for block in &snapshot.blocks {
                section(
                    (!snapshot.ranking).then_some(block.source),
                    block.range.clone(),
                    if block.status == Status::Pending {
                        block.limit.min(6)
                    } else {
                        0
                    },
                );
            }
            if snapshot.blocks.is_empty() {
                out.push(Line::Notice(None, 0))
            }
        } else {
            section(None, 0..count, 0);
        }
    });
    out
}

pub(super) fn position(b: Browser, index: usize) -> usize {
    untracked(|| lines(b))
        .iter()
        .position(|line| matches!(line,Line::Cards(i,n) if (*i..*i+*n).contains(&index)))
        .unwrap_or_default()
}

pub(super) fn active(route: &Browse) -> bool {
    matches!(route, Browse::Live(..)) && !personal(route)
}

pub(super) fn subpage(route: &Browse) -> bool {
    matches!(
        route,
        Browse::Live(Section::Ranking | Section::Channel { detail: true, .. }, _)
    )
}

pub(super) fn action(name: impl Into<String>, id: &str, press: impl Fn() + 'static) -> View {
    let name = name.into();
    view()
        .role(AccessibilityRole::Button)
        .label(name.clone())
        .test_id(id)
        .min_h(px(44.))
        .px(px(6.))
        .justify_center()
        .active(|s| s.opacity(0.6))
        .on_press(press)
        .child(label(name, 14., tokens::ACCENT))
}

const PERSONAL: [(&str, Section); 2] = [
    ("关注直播", Section::Following),
    ("观看历史", Section::History),
];

pub(super) fn personal_index(route: &Browse) -> Option<usize> {
    let Browse::Live(section, _) = route else {
        return None;
    };
    PERSONAL.iter().position(|(_, item)| item == section)
}

pub(super) fn personal(route: &Browse) -> bool {
    personal_index(route).is_some()
}

pub(super) fn swipe_personal(b: Browser, index: usize, swipe: Swipe) {
    if let Some(next) = swipe.adjacent(index, PERSONAL.len()) {
        let (name, section) = PERSONAL[next];
        b.go(Browse::Live(section, name.into()));
    }
}

pub(super) fn is_history(route: &Browse) -> bool {
    matches!(route, Browse::Live(Section::History, _))
}

pub(super) fn history(b: Browser) {
    let route = Browse::Live(Section::History, "观看历史".into());
    if b.route.with_untracked(personal) {
        b.go(route)
    } else {
        b.open_grid(route, None)
    }
}

pub(super) fn personal_tabs(b: Browser) -> View {
    view()
        .h(px(44.))
        .flex_row()
        .items_center()
        .children(PERSONAL.map(move |(name, section)| {
            crate::kit::tabs::fixed_tab(
                b.shell,
                name,
                move || {
                    b.route
                        .with(|r| matches!(r,Browse::Live(s,_) if *s==section))
                },
                || false,
                move || b.go(Browse::Live(section, name.into())),
            )
        }))
}

fn chip(name: String, selected: bool, press: impl Fn() + 'static) -> View {
    view()
        .flex_none()
        .h(px(44.))
        .justify_center()
        .role(AccessibilityRole::Button)
        .accessibility_state(move || selection(selected))
        .label(name.clone())
        .on_press(press)
        .active(|v| v.opacity(0.6))
        .child(
            view()
                .rounded(px(tokens::radius::SM))
                .px(px(9.))
                .py(px(5.))
                .bg(move || {
                    if selected {
                        tokens::active_fill_rgba()
                    } else {
                        tokens::transparent()
                    }
                })
                .child(label(
                    name,
                    14.,
                    if selected {
                        tokens::ACCENT
                    } else {
                        tokens::MUTED
                    },
                )),
        )
}

fn icon_action(
    b: Browser,
    glyph: &'static str,
    name: &'static str,
    press: impl Fn() + 'static,
) -> View {
    kit::icon_button(b.shell.ui_ctx, glyph, name, || false, || false, press).opacity(0.7)
}

fn shortcuts(b: Browser) -> View {
    let home = b.live_home;
    view().bg(tokens::BG).child(dynamic(move || {
        let Browse::Live(section, name) = b.route.get() else {
            return view();
        };
        let mut row = view()
            .flex_row()
            .gap(px(4.))
            .items_center()
            .min_h(px(48.))
            .border_b_1()
            .border_color(tokens::hairline);
        if section == Section::Ranking {
            b.revision.get();
            let balanced = b
                .rows
                .with(|r| r.discovery.as_ref().is_some_and(|s| s.balanced));
            return row
                .justify_center()
                .children([false, true].map(move |mode| {
                    chip(
                        if mode { "分区均衡" } else { "人气优先" }.into(),
                        mode == balanced,
                        move || {
                            b.rows.with(|r| {
                                if let Some(s) = r.discovery.as_mut() {
                                    s.order(mode)
                                }
                            });
                            home.apply(b);
                            b.list.scroll_to_offset(px(0.), false);
                        },
                    )
                }));
        }
        let areas = home.areas.get();
        let current = model::selection(section);
        let detail = matches!(section, Section::Channel { detail: true, .. });
        let pins = b.shell.preferences.with(|p| p.live_home.pins.clone());
        let mut options = vec![];
        if let Some(area) = current
            && detail
            && let Some(parent) = areas.iter().find(|p| p.id == area.parent)
        {
            options.push(Area {
                parent: area.parent,
                child: None,
            });
            options.extend(parent.children.iter().map(|c| Area {
                parent: area.parent,
                child: Some(c.id),
            }));
        } else {
            options.extend(pins.iter().copied());
            if let Some(area) = current
                && !options.contains(&area)
            {
                options.insert(0, area)
            }
        }
        let strip = scroll()
            .horizontal()
            .flex_1()
            .min_w_0()
            .scrollbar(false)
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(3.))
                    .children((!detail).then(|| {
                        chip("精选".into(), current.is_none(), move || {
                            b.go(Tab::Live.root())
                        })
                        .test_id("live-featured")
                    }))
                    .children(options.into_iter().filter_map(|a| {
                        let label = model::name(&areas, a)
                            .map(str::to_owned)
                            .or_else(|| (current == Some(a)).then(|| name.clone()))?;
                        Some(
                            chip(label, current == Some(a), move || {
                                home.enter(b, a, detail, LiveSort::Popular)
                            })
                            .when(current == Some(a), |v| {
                                let target = element_ref();
                                effect(move || {
                                    target.reveal(
                                        RevealOptions::default()
                                            .horizontal(ScrollAlignment::Nearest)
                                            .animated(false),
                                    );
                                });
                                v.element_ref(&target)
                            })
                            .test_id(&format!(
                                "live-quick-{}-{}",
                                a.parent,
                                a.child.map_or(0, NonZeroU32::get)
                            )),
                        )
                    })),
            );
        row = row
            .child(strip)
            .child(view().w(px(1.)).h(px(18.)).bg(tokens::hairline))
            .child(
                icon_action(b, icons::VIEW_GRID, "直播分区", move || {
                    channels::open_index(b, Tab::Live)
                })
                .test_id("live-directory-open"),
            )
            .children((!detail).then(|| {
                icon_action(b, HISTORY, "观看历史", move || history(b)).test_id("live-history")
            }));
        let mut result = view().child(row);
        if let Some(a) = current {
            let newest = matches!(
                section,
                Section::Channel {
                    sort: LiveSort::Newest,
                    ..
                }
            );
            result = result.child(
                view()
                    .flex_row()
                    .items_center()
                    .child(
                        label(
                            if detail {
                                "本区直播".to_owned()
                            } else {
                                name
                            },
                            15.,
                            tokens::INK,
                        )
                        .font_weight(tokens::TITLE_WEIGHT)
                        .min_w_0()
                        .flex_1(),
                    )
                    .child(action(
                        if pins.contains(&a) {
                            "移出常用"
                        } else {
                            "+ 加入常用"
                        },
                        "area-pin",
                        move || home.toggle(b, a),
                    ))
                    .child(
                        action(
                            if newest {
                                "最新开播"
                            } else {
                                "人气优先"
                            },
                            "area-sort",
                            move || {
                                home.enter(
                                    b,
                                    a,
                                    detail,
                                    if newest {
                                        LiveSort::Popular
                                    } else {
                                        LiveSort::Newest
                                    },
                                )
                            },
                        )
                        .flex_row()
                        .items_center()
                        .child(icon(CHEVRON_DOWN, 14., || tokens::MUTED.rgba())),
                    ),
            );
        }
        result
    }))
}

pub(super) fn section_title(name: String, open: Option<impl Fn() + 'static>) -> View {
    view()
        .flex_row()
        .items_center()
        .min_h(px(44.))
        .min_w_0()
        .flex_shrink(1.)
        .gap(px(4.))
        .child(
            label(name.clone(), 16., tokens::INK)
                .font_weight(tokens::TITLE_WEIGHT)
                .flex_shrink(1.),
        )
        .when_some(open, |title, open| {
            title
                .role(AccessibilityRole::Button)
                .label(name)
                .active(|v| v.opacity(0.6))
                .on_press(open)
                .child(icon(CHEVRON_RIGHT, 14., || tokens::MUTED.rgba()))
        })
}

fn heading(b: Browser, source: Source) -> View {
    let home = b.live_home;
    let name = match source {
        Source::Popular => "此刻热门".to_owned(),
        Source::Platform => "平台推荐".to_owned(),
        Source::Area(a) => home.label(a),
    };
    let open = move || match source {
        Source::Popular => b.open_grid(Browse::Live(Section::Ranking, "此刻热门".into()), None),
        Source::Area(a) => home.enter(b, a, true, LiveSort::Popular),
        Source::Platform => {}
    };
    view()
        .flex_row()
        .items_center()
        .child(section_title(
            name,
            (source != Source::Platform).then_some(open),
        ))
        .child(view().flex_1())
        .child(when(
            move || {
                b.revision.get();
                b.rows.with(|r| {
                    r.discovery.as_ref().is_some_and(|s| {
                        s.blocks
                            .iter()
                            .any(|g| g.source == source && g.pool.len() > g.limit)
                    })
                })
            },
            move || {
                icon_action(b, REFRESH, "换一批", move || {
                    b.rows.with(|r| {
                        if let Some(g) = r
                            .discovery
                            .as_mut()
                            .and_then(|s| s.blocks.iter_mut().find(|g| g.source == source))
                            && !g.pool.is_empty()
                        {
                            g.offset = (g.offset + g.limit) % g.pool.len()
                        }
                    });
                    home.apply(b)
                })
                .test_id(&format!("live-swap-{source:?}"))
            },
        ))
}

fn notice(b: Browser, source: Option<Source>) -> View {
    view().child(dynamic(move || {
        b.revision.get();
        let status = b.rows.with(|r| {
            r.discovery.as_ref().and_then(|s| {
                s.blocks
                    .iter()
                    .find(|g| g.source == source.unwrap_or(Source::Popular))
                    .map(|g| g.status)
            })
        });
        if status == Some(Status::Pending) || status.is_none() && b.load.with(FeedLoad::is_loading)
        {
            let geo = b.geometry.get();
            let paged = b.in_home_pager();
            return view()
                .flex_row()
                .gap(px(geo.spacing))
                .pb(px(geo.spacing))
                .children((0..geo.columns).map(|_| {
                    view()
                        .w(px(geo.width))
                        .child(geo.metrics.skeleton(false, paged))
                }));
        }
        if status.is_none() && b.rows.with(|r| r.discovery.is_none()) {
            let error = b.load.with(|l| l.error().map(str::to_owned));
            let text = error.clone().unwrap_or_else(|| match b.route.get() {
                Browse::Live(section, _) => section.tab().empty_text().to_owned(),
                _ => "暂无直播".into(),
            });
            return view()
                .test_id("grid-empty")
                .min_h(px(100.))
                .items_center()
                .justify_center()
                .child(label(text, 14., tokens::MUTED))
                .children(
                    error.map(|_| action("重试", "live-retry", move || b.fetch(Load::Refresh))),
                );
        }
        let failed = status == Some(Status::Failed);
        let caption = if failed {
            "暂时无法加载直播"
        } else if b
            .rows
            .with(|r| r.discovery.as_ref().is_some_and(|s| s.blocks.is_empty()))
        {
            "从分区索引添加首页内容"
        } else {
            "暂无其他直播"
        };
        view()
            .h(px(88.))
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .child(label(caption, 14., tokens::MUTED))
            .children(failed.then(|| {
                action("重试", "live-block-retry", move || {
                    if b.rows.with(|r| {
                        if let Some(s) = r.discovery.as_mut() {
                            if let Some(block) = s
                                .blocks
                                .iter_mut()
                                .find(|g| g.source == source.unwrap_or(Source::Popular))
                            {
                                block.status = Status::Pending;
                            }
                            true
                        } else {
                            false
                        }
                    }) {
                        b.revision.update(|v| *v += 1);
                        b.live_home
                            .wake
                            .schedule(b, true, false, || b.live_home.resume(b, Load::Open));
                    } else {
                        b.fetch(Load::Refresh)
                    }
                })
            }))
    }))
}

pub(super) fn line(b: Browser, at: Position, lines: Memo<Vec<Line>>, preview: bool) -> View {
    view().w_full().child(dynamic(move || {
        let line = lines.with(|rows| rows.get(at.index()).copied())?;
        Some(match line {
            Line::Shortcuts => shortcuts(b),
            Line::Following => view().child(b.live_following.header(b, !preview)),
            Line::Heading(s) => heading(b, s),
            Line::Notice(s, _) => notice(b, s),
            Line::Cards(start, n) => {
                let geo = b.geometry.get();
                view()
                    .w_full()
                    .flex_row()
                    .gap(px(geo.spacing))
                    .pb(px(geo.spacing))
                    .children((start..start + n).map(|idx| {
                        view().w(px(geo.width)).child(b.video_card(
                            move || idx,
                            None,
                            false,
                            preview,
                        ))
                    }))
            }
        })
    }))
}

pub(super) fn menu(b: Browser, card: Rc<Card>) -> View {
    let home = b.live_home;
    let id = card.active_live_room();
    let area = b
        .rows
        .with(|r| r.discovery.as_ref()?.areas.get(&id?).copied())
        .or_else(|| match b.route.get_untracked() {
            Browse::Live(s, _) => model::selection(s),
            _ => None,
        });
    let mut choices = vec![];
    if let Some(a) = area {
        let pinned = b
            .shell
            .preferences
            .with_untracked(|p| p.live_home.pins.contains(&a));
        choices
            .push(Choice::new(format!("浏览{}", home.label(a)), "", false).icon(icons::VIEW_GRID));
        choices.push(
            Choice::new(
                if pinned {
                    "移出常用分区"
                } else {
                    "加入常用分区"
                },
                "",
                false,
            )
            .icon(if pinned { icons::REMOVE } else { icons::PLUS }),
        );
    }
    choices.push(Choice::new("本次浏览隐藏此房间", "", false));
    let picker = Picker::for_shell(b.shell);
    picker.set(card.title.clone(), choices, None);
    let close = move || b.sheet.set(None);
    let choose = move |i| {
        close();
        match (area, i) {
            (Some(a), 0) => home.enter(b, a, true, LiveSort::Popular),
            (Some(a), 1) => home.toggle(b, a),
            _ => {
                if let Some(id) = id {
                    home.hidden.with(|h| {
                        h.insert(id);
                    });
                    home.filter(b)
                }
            }
        }
    };
    on_back_press(move || {
        close();
        true
    });
    b.shell.on_key(move |key| picker.key(key, close, choose));
    view()
        .absolute()
        .inset_0()
        .child(picker.view(close, choose))
}

impl Home {
    pub fn filter(self, b: Browser) {
        if b.rows.with(|r| r.discovery.is_some()) {
            self.apply(b);
            return;
        }
        let count = b.rows.with(|r| {
            self.hidden.with(|hidden| {
                r.items
                    .retain(|c| !c.active_live_room().is_some_and(|id| hidden.contains(&id)));
                r.items.len()
            })
        });
        if count != b.count.get_untracked() {
            b.count.set(count);
            b.revision.update(|v| *v += 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rooms(ids: std::ops::RangeInclusive<u64>) -> impl Iterator<Item = LiveRoomCard> {
        ids.map(|id| LiveRoomCard {
            room: NonZeroU64::new(id).unwrap(),
            title: id.to_string(),
            live: true,
            streamer_id: None,
            streamer: None,
            cover: None,
            first_frame: None,
            online: Some(id),
            area: None,
        })
    }

    #[test]
    fn initial_window_covers_first_two_blocks_on_live_home() {
        let layout = Layout::default();
        let home = Snapshot::new(&layout, false);
        assert_eq!(
            home.demand().collect::<Vec<_>>(),
            vec![Source::Popular, Source::Area(layout.pins[0])]
        );
        let ranking = Snapshot::new(&layout, true);
        assert_eq!(ranking.demand().collect::<Vec<_>>(), vec![Source::Popular]);
    }

    #[test]
    fn viewport_skips_distant_blocks_and_anticipates_downward_scroll() {
        let layout = Layout::default();
        let mut page = Snapshot::new(&layout, false);
        let a = Source::Area(layout.pins[0]);
        let b = Source::Area(layout.pins[1]);
        let lines = [
            Line::Shortcuts,
            Line::Heading(Source::Popular),
            Line::Notice(Some(Source::Popular), 0),
            Line::Notice(Some(Source::Popular), 1),
            Line::Heading(a),
            Line::Notice(Some(a), 0),
            Line::Notice(Some(a), 1),
            Line::Heading(b),
            Line::Notice(Some(b), 0),
            Line::Heading(Source::Platform),
        ];
        page.viewport(&lines, 0, 3, false);
        assert_eq!(page.demand().collect::<Vec<_>>(), [Source::Popular]);
        assert!(!page.viewport(&lines, 1, 3, true));
        assert_eq!(page.lookahead, Some(a));
        assert_eq!(page.demand().collect::<Vec<_>>(), [Source::Popular, a]);
        assert!(page.viewport(&lines, 8, 9, true));
        assert_eq!(page.lookahead, None);
        assert_eq!(page.demand().collect::<Vec<_>>(), [b, Source::Platform]);
        page.viewport(&lines, 5, 6, false);
        assert_eq!(page.demand().collect::<Vec<_>>(), [a]);
    }

    #[test]
    fn ranking_reuses_fresh_candidates_without_mutating_the_home_order() {
        let layout = Layout::default();
        let mut home = Snapshot::new(&layout, false);
        home.set(Source::Popular, rooms(1..=8), &[], false);
        home.popular_at = Some(now());
        let mut ranking = Snapshot::new(&layout, true);
        assert!(ranking.reuse_popular(&home));
        assert!(!ranking.pending());
        assert!(Rc::ptr_eq(
            &ranking.blocks[0].pool[7],
            &home.blocks[0].pool[0]
        ));
        ranking.order(true);
        assert_eq!(ranking.project(HashSet::new()).len(), 8);
        assert_eq!(home.project(HashSet::new()).len(), 4);
        assert!(Rc::ptr_eq(
            &ranking.blocks[0].pool[0],
            &home.blocks[0].pool[0]
        ));
        home.popular_at = now().checked_sub(Duration::from_secs(61));
        assert!(!Snapshot::new(&layout, true).reuse_popular(&home));
    }

    #[test]
    fn live_home_projects_unique_rooms_in_display_order_and_supports_shortcut_only_layout() {
        let mut layout = Layout::default();
        let area = Source::Area(layout.pins[0]);
        let mut page = Snapshot::new(&layout, false);
        page.set(Source::Popular, rooms(1..=8), &[], false);
        page.set(area, rooms(4..=12), &[], false);
        page.set(Source::Platform, rooms(6..=13), &[], false);
        let cards = page.project(HashSet::from([NonZeroU64::MIN]));
        assert_eq!(
            cards
                .iter()
                .map(|c| c.active_live_room().unwrap().get())
                .collect::<Vec<_>>(),
            (2..=13).collect::<Vec<_>>()
        );
        assert_eq!(page.blocks[1].range, 4..8);
        assert!(!page.pending());
        for (_, count) in &mut layout.blocks {
            *count = 0
        }
        let empty = Snapshot::new(&layout, false);
        assert!(empty.blocks.is_empty());
        assert!(!empty.pending());
    }
}
