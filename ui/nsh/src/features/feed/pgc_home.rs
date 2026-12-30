pub(super) mod editor;
use super::*;
use crate::theme::icons;
use app_core::pgc_browse::{BrowseKind, FilmCategory, IndexCategory, IndexFilters};
use futures_util::stream::FuturesUnordered;
use nsh_client::series;
use std::{ops::Range, sync::Arc};
use ui_model::pgc_home::{ContinueStyle, PgcHomeLayout, PgcPin, PgcSource, PgcView};

fn slot(kind: BrowseKind) -> usize {
    usize::from(kind == BrowseKind::Film)
}

pub(super) fn root_category(kind: BrowseKind) -> IndexCategory {
    match kind {
        BrowseKind::Anime => IndexCategory::Anime,
        BrowseKind::Film => IndexCategory::Film(FilmCategory::All),
    }
}

pub(super) fn home_route(kind: BrowseKind) -> Browse {
    match kind {
        BrowseKind::Anime => Browse::Home(catalog::Home::Anime),
        BrowseKind::Film => Browse::Home(catalog::Home::Film),
    }
}

pub(super) fn route_kind(route: &Browse) -> Option<BrowseKind> {
    match route {
        Browse::Home(catalog::Home::Anime)
        | Browse::Channel(Channel::View(BrowseKind::Anime, _)) => Some(BrowseKind::Anime),
        Browse::Home(catalog::Home::Film) | Browse::Channel(Channel::View(BrowseKind::Film, _)) => {
            Some(BrowseKind::Film)
        }
        _ => None,
    }
}

pub(super) fn active(route: &Browse) -> bool {
    route_kind(route).is_some()
}

#[derive(Clone, Copy)]
pub(super) struct Home {
    filters: [Signal<HashMap<IndexCategory, IndexFilters>>; 2],
    write: Task,
    saving: Signal<bool>,
    wake: modular::DemandWake,
}

#[derive(Clone)]
pub(super) struct Snapshot {
    kind: BrowseKind,
    blocks: Vec<Block>,
    fallback_view: PgcView,
    window: Range<usize>,
    lookahead: Option<usize>,
    next: Option<Cursor>,
    columns: usize,
}

#[derive(Clone)]
struct Block {
    source: PgcSource,
    rows: u8,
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
    fn new(kind: BrowseKind, layout: &PgcHomeLayout, columns: usize) -> Self {
        let blocks: Vec<Block> = layout
            .visible()
            .map(|(source, rows)| Block {
                source: source.clone(),
                rows,
                pool: Vec::new(),
                offset: 0,
                range: 0..0,
                status: Status::Pending,
            })
            .collect();
        let initial_window = modular::INITIAL_BLOCKS.min(blocks.len());
        Self {
            kind,
            blocks,
            fallback_view: layout.fallback_view(kind),
            window: 0..initial_window,
            lookahead: None,
            next: None,
            columns: columns.max(1),
        }
    }

    pub(super) fn pending(&self) -> bool {
        self.demand().next().is_some()
    }

    fn demand(&self) -> impl Iterator<Item = usize> + '_ {
        let end = self.window.end.min(self.blocks.len());
        let start = self.window.start.min(end);
        (start..end).filter(|&i| self.blocks[i].status == Status::Pending)
    }

    fn block_view(&self, index: usize) -> Option<PgcView> {
        match &self.blocks.get(index)?.source {
            PgcSource::View(view) => Some(view.clone()),
            PgcSource::Fallback => Some(self.fallback_view.clone()),
        }
    }

    fn limit(block: &Block, columns: usize) -> usize {
        match block.source {
            PgcSource::Fallback => MAX_CARDS,
            PgcSource::View(_) => usize::from(block.rows) * columns.max(1),
        }
    }

    fn viewport(&mut self, lines: &[Line], first: usize, last: usize, forward: bool) -> bool {
        let blocks = &self.blocks;
        let update = modular::viewport_window(
            self.window.clone(),
            blocks.len(),
            lines,
            (first, last),
            forward,
            |line| match line {
                Line::Heading(i) | Line::Notice(Some(i), _) => Some(*i),
                Line::Cards(card, _) => blocks.iter().position(|block| block.range.contains(card)),
                _ => None,
            },
            |line, idx| *line == Line::Heading(idx),
        );
        self.lookahead = update.lookahead;
        self.window = update.window;
        update.jumped
    }

    fn set(&mut self, index: usize, cards: Vec<Card>, append: bool) {
        let Some(block) = self.blocks.get_mut(index) else {
            return;
        };
        if !append {
            block.pool.clear();
            block.offset = 0;
        }
        let mut seen: HashSet<String> = block.pool.iter().map(|c| c.target.key()).collect();
        for card in cards {
            if block.pool.len() >= MAX_CARDS {
                if block.source == PgcSource::Fallback {
                    self.next = None;
                }
                break;
            }
            if seen.insert(card.target.key()) {
                block.pool.push(Rc::new(card));
            }
        }
        block.status = Status::Ready;
    }

    fn project(&mut self, columns: usize) -> Vec<Rc<Card>> {
        let columns = columns.max(1);
        self.columns = columns;
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        for block in &mut self.blocks {
            let start = result.len();
            let limit = Self::limit(block, columns);
            let count = block.pool.len();
            if count > 0 {
                let offset = block.offset % count;
                for card in block.pool.iter().cycle().skip(offset).take(count) {
                    if result.len() - start >= limit || result.len() >= MAX_CARDS {
                        break;
                    }
                    if seen.insert(card.target.key()) {
                        result.push(card.clone());
                    }
                }
            }
            block.range = start..result.len();
        }
        result
    }

    fn swap(&mut self, index: usize, columns: usize) -> bool {
        let Some(block) = self.blocks.get_mut(index) else {
            return false;
        };
        let step = Self::limit(block, columns);
        if block.pool.len() <= step || step == 0 {
            return false;
        }
        block.offset = (block.offset + step) % block.pool.len();
        true
    }
}

impl Home {
    pub(super) fn new() -> Self {
        Self {
            filters: [signal(HashMap::new()), signal(HashMap::new())],
            write: Task::new(),
            saving: signal(false),
            wake: modular::DemandWake::new(),
        }
    }

    pub(super) fn clear(self) {
        for map in self.filters {
            map.set(HashMap::new());
        }
    }

    pub(super) fn remember_filters(self, category: IndexCategory, filters: IndexFilters) {
        let kind = match category {
            IndexCategory::Anime => BrowseKind::Anime,
            IndexCategory::Film(_) => BrowseKind::Film,
        };
        self.filters[slot(kind)].update(|map| {
            map.insert(category, filters);
        });
    }

    pub(super) fn template(self, category: IndexCategory) -> Option<IndexFilters> {
        let kind = match category {
            IndexCategory::Anime => BrowseKind::Anime,
            IndexCategory::Film(_) => BrowseKind::Film,
        };
        self.filters[slot(kind)].with(|map| map.get(&category).cloned())
    }

    pub(super) fn template_untracked(self, category: IndexCategory) -> Option<IndexFilters> {
        let kind = match category {
            IndexCategory::Anime => BrowseKind::Anime,
            IndexCategory::Film(_) => BrowseKind::Film,
        };
        self.filters[slot(kind)].with_untracked(|map| map.get(&category).cloned())
    }

    pub(super) async fn load_filters(
        self,
        client: &Client,
        category: IndexCategory,
        priority: Priority,
        refresh: bool,
    ) -> Option<IndexFilters> {
        if !refresh && let Some(cached) = self.template_untracked(category) {
            return Some(cached);
        }
        let mode = if refresh {
            SnapshotLoad::Refresh
        } else {
            SnapshotLoad::Open
        };
        match client
            .read(priority, move |app| {
                series::index_filters_with_mode(app, category, mode)
            })
            .await
        {
            Ok((filters, _)) => {
                self.remember_filters(category, filters.clone());
                Some(filters)
            }
            Err(error) => {
                log::warn!("pgc filters {category:?}: {}", error.diagnostic());
                None
            }
        }
    }

    pub(super) fn label(self, b: Browser, kind: BrowseKind, view: &PgcView) -> String {
        if let Some(label) = b
            .shell
            .preferences
            .with(|p| p.pgc_home(kind).label_for(view).map(str::to_owned))
        {
            return label;
        }
        if let Some(template) = self.template(view.category) {
            return view.auto_label(&template);
        }
        fallback_view_label(view)
    }

    pub(super) fn save(self, b: Browser, kind: BrowseKind, mut layout: PgcHomeLayout, close: bool) {
        if self.saving.get_untracked() {
            return;
        }
        layout.normalize(kind);
        let expected = b.shell.preferences.get_untracked();
        let mut next = expected.clone();
        *next.pgc_home_mut(kind) = layout;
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
            let normalized = next.normalized();
            b.shell.preferences.set(normalized);
            if close
                && matches!(
                    b.sheet.get_untracked(),
                    Some(Sheet::Index(index::Page::Series(_)))
                )
            {
                b.sheet.set(None);
            }
            let home = home_route(kind);
            b.tabs.with(|tabs| tabs.retain(|r| r != &home));
            for stack in [b.previous, b.forward] {
                stack.with(|s| {
                    for origin in s {
                        if origin.grid.route == home {
                            origin.grid.rows = Rows::default();
                        }
                    }
                });
            }
            if b.route.get_untracked() == home {
                b.reset_grid();
                b.fetch(Load::Open);
            }
        });
    }

    pub(super) fn toggle_continue_style(self, b: Browser, kind: BrowseKind) {
        if self.saving.get_untracked() {
            return;
        }
        let expected = b.shell.preferences.get_untracked();
        let mut next = expected.clone();
        let layout = next.pgc_home_mut(kind);
        layout.continue_style = match layout.continue_style {
            ContinueStyle::Compact => ContinueStyle::Poster,
            ContinueStyle::Poster => ContinueStyle::Compact,
        };
        let normalized = next.clone().normalized();
        b.shell.preferences.set(normalized);
        let client = b.shell.client.get();
        self.saving.set(true);
        self.write.start(async move {
            let saved = client.update_preferences(expected, next).await;
            self.saving.set(false);
            if saved.is_err() {
                b.shell.preferences.set(client.preferences());
                b.notify("显示模式保存失败，请重试");
            }
        });
    }

    pub(super) fn toggle_pin(self, b: Browser, kind: BrowseKind, pin: PgcPin) {
        let mut layout = b
            .shell
            .preferences
            .with_untracked(|p| p.pgc_home(kind).clone());
        if layout.contains(&pin.view) {
            layout.remove(&pin.view);
        } else if layout.pins.len() >= PgcHomeLayout::MAX_PINS {
            b.notify("常用视图已满");
            return;
        } else {
            layout.add(pin, 0);
        }
        self.save(b, kind, layout, false);
    }

    pub(super) fn apply(self, b: Browser) {
        let columns = b.geometry.get_untracked().columns.max(1);
        let count = b.rows.with(|r| {
            let snapshot = r.pgc_discovery.as_mut()?;
            r.items = snapshot.project(columns);
            r.tail.finish_append(snapshot.next.clone(), false);
            Some(r.items.len())
        });
        if let Some(count) = count {
            b.count.set(count);
            b.revision.update(|n| *n += 1);
        }
    }

    pub(super) fn load(self, b: Browser, kind: BrowseKind, mode: Load) {
        if mode != Load::More {
            let layout = b
                .shell
                .preferences
                .with_untracked(|p| p.pgc_home(kind).clone());
            let columns = b.geometry.get_untracked().columns.max(1);
            let snapshot = Snapshot::new(kind, &layout, columns);
            b.rows.replace(Rows {
                pgc_discovery: Some(snapshot),
                ..Default::default()
            });
            b.history.identity.replace(None);
            b.grid_reveal.reset_viewport();
            b.grid_reveal.set_grid_layout(columns, 5);
            b.list.scroll_to_offset(px(0.), false);
            b.scrolled(0.);
            b.visible.replace(None);
            modular::reset_viewable_to_top(b.viewable_lines);
            b.load.set(FeedLoad::Loading {
                mode,
                refreshing: mode == Load::Refresh,
            });
            if let Some((first, last)) = b.viewable_lines.get() {
                let current = untracked(|| lines(b));
                b.rows.with(|r| {
                    if let Some(snapshot) = r.pgc_discovery.as_mut() {
                        snapshot.viewport(&current, first, last, true);
                        modular::keep_top_floor(&mut snapshot.window, first, snapshot.blocks.len());
                    }
                });
            }
            self.apply(b);
        }
        self.resume(b, kind, mode);
    }

    pub(super) fn sync(self, b: Browser, lines: &[Line], first: usize, last: usize) {
        let Some((kind, pending)) = b.rows.with(|r| {
            let snapshot = r.pgc_discovery.as_mut()?;
            snapshot.viewport(lines, first, last, true);
            modular::keep_top_floor(&mut snapshot.window, first, snapshot.blocks.len());
            Some((snapshot.kind, snapshot.pending()))
        }) else {
            return;
        };
        self.wake
            .schedule(b, pending, false, || self.resume(b, kind, Load::Open));
    }

    pub(super) fn visible(
        self,
        b: Browser,
        lines: &[Line],
        first: usize,
        last: usize,
        forward: bool,
    ) {
        let Some((kind, pending, jumped)) = b.rows.with(|r| {
            let snapshot = r.pgc_discovery.as_mut()?;
            let jumped = snapshot.viewport(lines, first, last, forward);
            Some((snapshot.kind, snapshot.pending(), jumped))
        }) else {
            return;
        };
        self.wake
            .schedule(b, pending, jumped, || self.resume(b, kind, Load::Open));
    }

    pub(super) fn resume(self, b: Browser, kind: BrowseKind, mode: Load) {
        let client = b.shell.client.get();
        b.load.set(FeedLoad::Loading {
            mode,
            refreshing: mode == Load::Refresh,
        });
        b.request.start(async move {
            if mode == Load::More && !self.append(b, kind, &client).await {
                return;
            }
            let root = root_category(kind);
            if mode != Load::More
                && (self.template_untracked(root).is_none() || mode == Load::Refresh)
            {
                let _ = self
                    .load_filters(&client, root, Priority::Background, mode == Load::Refresh)
                    .await;
            }
            let mut active = HashSet::new();
            let mut requests = FuturesUnordered::new();
            loop {
                let seen = self.wake.version();
                while requests.len() < 2 {
                    let job = b.rows.with(|r| {
                        let snapshot = r.pgc_discovery.as_ref()?;
                        let index = snapshot.demand().find(|i| !active.contains(i))?;
                        let view = snapshot.block_view(index)?;
                        let priority = Priority::page(snapshot.lookahead == Some(index));
                        Some((index, view, priority))
                    });
                    let Some((index, view, priority)) = job else {
                        break;
                    };
                    active.insert(index);
                    let refresh = mode == Load::Refresh;
                    let client = client.clone();
                    requests.push(async move {
                        let result = catalog::load_with_priority(
                            &client,
                            Browse::Channel(Channel::View(kind, view)),
                            None,
                            FeedPrefs::default(),
                            refresh,
                            priority,
                        )
                        .await;
                        (index, result)
                    });
                }
                if requests.is_empty() {
                    break;
                }
                let Some((index, result)) = self.wake.next(&mut requests, seen, 2).await else {
                    continue;
                };
                active.remove(&index);
                b.rows.with(|r| {
                    let Some(snapshot) = r.pgc_discovery.as_mut() else {
                        return;
                    };
                    match result {
                        Ok(loaded) => {
                            if snapshot
                                .blocks
                                .get(index)
                                .is_some_and(|block| block.source == PgcSource::Fallback)
                            {
                                snapshot.next = loaded.page.next;
                            }
                            snapshot.set(index, loaded.page.items, false);
                        }
                        Err(error) => {
                            log::warn!("pgc block {kind:?}#{index}: {}", error.diagnostic());
                            if let Some(block) = snapshot.blocks.get_mut(index) {
                                block.status = Status::Failed;
                            }
                        }
                    }
                });
                self.apply(b);
            }
            b.load.set(FeedLoad::Idle);
        });
    }

    async fn append(self, b: Browser, kind: BrowseKind, client: &Client) -> bool {
        let Some((index, view, cursor)) = b.rows.with(|r| {
            let snapshot = r.pgc_discovery.as_ref()?;
            let cursor = snapshot.next.clone()?;
            let index = snapshot
                .blocks
                .iter()
                .position(|block| block.source == PgcSource::Fallback)?;
            Some((index, snapshot.fallback_view.clone(), cursor))
        }) else {
            return true;
        };
        let result = catalog::load_with_priority(
            client,
            Browse::Channel(Channel::View(kind, view)),
            Some(cursor),
            FeedPrefs::default(),
            false,
            Priority::Interactive,
        )
        .await;
        let loaded = match result {
            Ok(loaded) => loaded,
            Err(error) => {
                log::warn!("pgc fallback {kind:?}: {}", error.diagnostic());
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
            let snapshot = r.pgc_discovery.as_mut()?;
            snapshot.next = loaded.page.next;
            snapshot.set(index, loaded.page.items, true);
            snapshot.next.clone()
        });
        self.apply(b);
        if before == b.count.get_untracked() {
            b.rows.with(|r| r.tail.finish_append(next, true));
        }
        true
    }

    pub(super) fn open_view(self, b: Browser, kind: BrowseKind, view: PgcView) {
        let route = Browse::Channel(Channel::View(kind, view));
        if b.route.get_untracked() != route {
            b.go(route);
        }
    }

    pub(super) fn open_detail(self, b: Browser, view: PgcView) {
        if let Some(template) = self.template_untracked(view.category) {
            let resolved = view.apply_to(&template);
            b.open_grid(
                Browse::Channel(Channel::Index(view.category, Arc::new(resolved))),
                None,
            );
            return;
        }
        let client = b.shell.client.get();
        let epoch = b.shell.identity_epoch.get_untracked();
        let category = view.category;
        spawn(async move {
            let resolved = self
                .load_filters(&client, category, Priority::Interactive, false)
                .await
                .map(|template| view.apply_to(&template))
                .unwrap_or_default();
            if b.shell.identity_epoch.get_untracked() == epoch {
                b.open_grid(
                    Browse::Channel(Channel::Index(category, Arc::new(resolved))),
                    None,
                );
            }
        });
    }
}

fn fallback_view_label(view: &PgcView) -> String {
    if let IndexCategory::Film(cat) = view.category
        && cat != FilmCategory::All
        && view.selections.is_empty()
    {
        return cat.label().to_owned();
    }
    if view.is_sort_only()
        && let Some(keyword) = view.selections[0].order_keyword()
    {
        let label = match (view.kind(), keyword) {
            (BrowseKind::Anime, "8") => Some("综合排序"),
            (BrowseKind::Anime, "3") => Some("最多追番"),
            (BrowseKind::Anime, "2") => Some("最多播放"),
            (BrowseKind::Anime, "0") => Some("最近更新"),
            (BrowseKind::Anime, "4") => Some("最高评分"),
            (BrowseKind::Film, "2") => Some("最多播放"),
            (BrowseKind::Film, "0") => Some("最近更新"),
            (BrowseKind::Film, "6") => Some("最新上映"),
            _ => None,
        };
        if let Some(label) = label {
            return label.to_owned();
        }
    }
    match view.category {
        IndexCategory::Anime => "全部番剧".into(),
        IndexCategory::Film(FilmCategory::All) => "全部影视".into(),
        IndexCategory::Film(cat) => cat.label().into(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Line {
    Shortcuts,
    Continue,
    Heading(usize),
    Cards(usize, usize),
    Notice(Option<usize>, usize),
}

pub(super) fn lines(b: Browser) -> Vec<Line> {
    let columns = b.geometry.get().columns.max(1);
    let count = b.count.get();
    b.revision.get();
    let Some(kind) = b.route.with(route_kind) else {
        return Vec::new();
    };
    let mut out = vec![Line::Shortcuts];
    let is_home = b.route.with(|r| matches!(r, Browse::Home(_)));
    if is_home
        && b.shell
            .preferences
            .with(|p| p.pgc_home(kind).continue_watching)
        && b.anime.has_items(kind)
    {
        out.push(Line::Continue);
    }
    b.rows.with(|r| {
        let mut section = |index: Option<usize>, range: Range<usize>, pending: usize| {
            if let Some(i) = index {
                out.push(Line::Heading(i));
            }
            if range.is_empty() {
                out.extend((0..pending.max(1).div_ceil(columns)).map(|n| Line::Notice(index, n)));
            }
            for i in range.clone().step_by(columns) {
                out.push(Line::Cards(i, columns.min(range.end - i)));
            }
        };
        if let Some(snapshot) = &r.pgc_discovery {
            for (i, block) in snapshot.blocks.iter().enumerate() {
                let pending = if block.status == Status::Pending {
                    match block.source {
                        PgcSource::Fallback => columns * 2,
                        PgcSource::View(_) => usize::from(block.rows) * columns,
                    }
                } else {
                    0
                };
                section(Some(i), block.range.clone(), pending);
            }
            if snapshot.blocks.is_empty() {
                out.push(Line::Notice(None, 0));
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
        .position(|line| matches!(line, Line::Cards(i, n) if (*i..*i + *n).contains(&index)))
        .unwrap_or_default()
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
    crate::kit::controls::icon_button(b.shell.ui_ctx, glyph, name, || false, || false, press)
        .opacity(0.7)
}

fn shortcuts(b: Browser) -> View {
    let home = b.pgc_home;
    view().bg(tokens::BG).child(dynamic(move || {
        let route = b.route.get();
        let Some(kind) = route_kind(&route) else {
            return view();
        };
        let current = match &route {
            Browse::Channel(Channel::View(_, view)) => Some(view.clone()),
            _ => None,
        };
        let pins = b.shell.preferences.with(|p| p.pgc_home(kind).pins.clone());
        let mut entries: Vec<PgcPin> = pins.clone();
        if let Some(active) = &current
            && !entries.iter().any(|p| p.view == *active)
        {
            entries.insert(
                0,
                PgcPin {
                    label: home.label(b, kind, active),
                    view: active.clone(),
                },
            );
        }
        let strip_ref = element_ref();
        let viewport = signal(0.);
        let content = signal(0.);
        let overflows = computed(move || {
            let vp = viewport.get();
            vp > 0. && content.get() > vp + 1.
        });
        effect(move || {
            if !overflows.get() {
                strip_ref.scroll_to_offset(px(0.), false);
            }
        });
        let strip = scroll()
            .horizontal()
            .element_ref(&strip_ref)
            .test_id("pgc-quick-strip")
            .flex_1()
            .min_w_0()
            .scrollbar(false)
            .scrollable(overflows)
            .on_layout(move |bounds: &Bounds<Points>| {
                if bounds.size.width.0 > 0. {
                    viewport.set(bounds.size.width.0);
                }
            })
            .child(
                view()
                    .test_id("pgc-quick-content")
                    .flex_row()
                    .items_center()
                    .gap(px(3.))
                    .on_layout(move |bounds: &Bounds<Points>| {
                        if bounds.size.width.0 > 0. {
                            content.set(bounds.size.width.0);
                        }
                    })
                    .child(
                        chip("精选".into(), current.is_none(), move || {
                            b.go(home_route(kind));
                        })
                        .test_id("pgc-featured"),
                    )
                    .children(entries.into_iter().enumerate().map(|(i, pin)| {
                        let selected = current.as_ref() == Some(&pin.view);
                        let target = pin.view.clone();
                        chip(pin.label, selected, move || {
                            home.open_view(b, kind, target.clone());
                        })
                        .when(selected, |v| {
                            let target = element_ref();
                            effect(move || {
                                if overflows.get() {
                                    target.reveal(
                                        RevealOptions::default()
                                            .horizontal(ScrollAlignment::Nearest)
                                            .animated(false),
                                    );
                                }
                            });
                            v.element_ref(&target)
                        })
                        .test_id(&format!("pgc-quick-{i}"))
                    })),
            );
        let (tab, index_label, index_id) = match kind {
            BrowseKind::Anime => (
                Tab::Feed(catalog::Home::Anime),
                "番剧索引",
                "anime-index-open",
            ),
            BrowseKind::Film => (
                Tab::Feed(catalog::Home::Film),
                "影视索引",
                "film-index-open",
            ),
        };
        let row = view()
            .flex_row()
            .gap(px(4.))
            .items_center()
            .min_h(px(48.))
            .border_b_1()
            .border_color(tokens::hairline)
            .child(strip)
            .child(view().w(px(1.)).h(px(18.)).bg(tokens::hairline))
            .child(
                icon_action(b, icons::VIEW_GRID, index_label, move || {
                    channels::open_index(b, tab);
                })
                .test_id(index_id),
            );
        let mut result = view().child(row);
        if let Some(active) = current {
            let name = home.label(b, kind, &active);
            let pinned = pins.iter().any(|p| p.view == active);
            let pin = PgcPin {
                view: active.clone(),
                label: name.clone(),
            };
            result = result.child(
                view()
                    .flex_row()
                    .items_center()
                    .min_h(px(44.))
                    .child(
                        label(name, 15., tokens::INK)
                            .font_weight(tokens::TITLE_WEIGHT)
                            .min_w_0()
                            .flex_1(),
                    )
                    .child(
                        crate::kit::controls::icon_button(
                            b.shell.ui_ctx,
                            if pinned {
                                icons::STAR_SOLID
                            } else {
                                icons::STAR
                            },
                            if pinned {
                                "移出常用"
                            } else {
                                "加入常用"
                            },
                            || false,
                            move || pinned,
                            move || home.toggle_pin(b, kind, pin.clone()),
                        )
                        .when(!pinned, |v| v.opacity(0.7))
                        .test_id("pgc-view-pin"),
                    )
                    .child(
                        icon_action(b, icons::FILTER, "筛选", move || {
                            b.sheet
                                .set(Some(Sheet::Index(index::Page::Series(active.category))));
                        })
                        .test_id("pgc-view-filter"),
                    ),
            );
        }
        result
    }))
}

fn heading(b: Browser, index: usize) -> View {
    let home = b.pgc_home;
    view().child(dynamic(move || {
        b.revision.get();
        let (kind, source, can_swap) = b.rows.with(|r| {
            let snapshot = r.pgc_discovery.as_ref()?;
            let block = snapshot.blocks.get(index)?;
            let limit = Snapshot::limit(block, b.geometry.get_untracked().columns);
            Some((
                snapshot.kind,
                block.source.clone(),
                block.pool.len() > limit,
            ))
        })?;
        let row = match source {
            PgcSource::View(view_spec) => {
                let title = home.label(b, kind, &view_spec);
                let target = view_spec.clone();
                view()
                    .flex_row()
                    .items_center()
                    .child(
                        discovery::section_title(
                            title,
                            Some(move || home.open_detail(b, target.clone())),
                        )
                        .test_id(&format!("pgc-section-{index}")),
                    )
                    .child(view().flex_1())
                    .children(can_swap.then(|| {
                        icon_action(b, icons::REFRESH, "换一批", move || {
                            let columns = b.geometry.get_untracked().columns.max(1);
                            let changed = b.rows.with(|r| {
                                r.pgc_discovery
                                    .as_mut()
                                    .is_some_and(|s| s.swap(index, columns))
                            });
                            if changed {
                                home.apply(b);
                            }
                        })
                        .test_id(&format!("pgc-swap-{index}"))
                    }))
            }
            PgcSource::Fallback => {
                let title = match kind {
                    BrowseKind::Anime => "全部番剧",
                    BrowseKind::Film => "全部影视",
                };
                let template = home.template(root_category(kind));
                let sort_label = b
                    .shell
                    .preferences
                    .with(|p| p.pgc_home(kind).fallback_label(kind, template.as_ref()));
                view()
                    .flex_row()
                    .items_center()
                    .child(
                        discovery::section_title(title.into(), None::<fn()>)
                            .test_id(&format!("pgc-section-{index}")),
                    )
                    .child(view().flex_1())
                    .child(label(sort_label, 13., tokens::MUTED).pr(px(4.)))
            }
        };
        Some(row)
    }))
}

fn notice(b: Browser, index: Option<usize>) -> View {
    view().child(dynamic(move || {
        b.revision.get();
        let status = b.rows.with(|r| {
            let snapshot = r.pgc_discovery.as_ref()?;
            let i = index?;
            snapshot.blocks.get(i).map(|block| block.status)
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
        if status.is_none() && b.rows.with(|r| r.pgc_discovery.is_none()) {
            let error = b.load.with(|l| l.error().map(str::to_owned));
            let text = error.clone().unwrap_or_else(|| "暂无符合条件的内容".into());
            return view()
                .test_id("grid-empty")
                .min_h(px(120.))
                .items_center()
                .justify_center()
                .child(label(text, 14., tokens::MUTED))
                .children(error.map(|_| {
                    discovery::action("重试", "pgc-retry", move || b.fetch(Load::Refresh))
                }));
        }
        let failed = status == Some(Status::Failed);
        let caption = if failed {
            "暂时无法加载内容"
        } else if b.rows.with(|r| {
            r.pgc_discovery
                .as_ref()
                .is_some_and(|s| s.blocks.is_empty())
        }) {
            "从索引页「首页布局」添加首页区块"
        } else {
            "暂无其他内容"
        };
        view()
            .h(px(88.))
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .child(label(caption, 14., tokens::MUTED))
            .children(failed.then(|| {
                discovery::action("重试", "pgc-block-retry", move || {
                    let kind = b.rows.with(|r| {
                        let s = r.pgc_discovery.as_mut()?;
                        if let Some(i) = index
                            && let Some(block) = s.blocks.get_mut(i)
                        {
                            block.status = Status::Pending;
                        }
                        Some(s.kind)
                    });
                    if let Some(kind) = kind {
                        b.revision.update(|v| *v += 1);
                        b.pgc_home
                            .wake
                            .schedule(b, true, false, || b.pgc_home.resume(b, kind, Load::Open));
                    } else {
                        b.fetch(Load::Refresh);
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
            Line::Continue => {
                let kind = b.route.with(route_kind)?;
                b.anime.phone_continue(b, kind)
            }
            Line::Heading(i) => heading(b, i),
            Line::Notice(i, _) => notice(b, i),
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

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::pgc::SeasonLink;
    use std::num::{NonZeroU32, NonZeroU64};

    fn cards(ids: std::ops::RangeInclusive<u64>) -> Vec<Card> {
        ids.map(|id| Card {
            target: Target::Series(SeasonLink::Season(NonZeroU64::new(id).unwrap())),
            title: format!("作品 {id}"),
            owner: String::new(),
            badge: None,
            cover: None,
            duration: None,
            views: None,
            document: None,
            post: None,
            published: None,
            owner_id: None,
            danmaku: None,
            viewed_at: None,
            history_key: None,
            progress: None,
        })
        .collect()
    }

    #[test]
    fn snapshot_projects_by_row_count_deduplicates_and_swaps_blocks() {
        let layout = PgcHomeLayout::default_for(BrowseKind::Anime);
        let mut snapshot = Snapshot::new(BrowseKind::Anime, &layout, 3);
        snapshot.set(0, cards(1..=9), false);
        snapshot.set(1, cards(2..=10), false);
        snapshot.set(2, cards(1..=12), false);

        let projected = snapshot.project(3);
        assert_eq!(snapshot.blocks[0].range, 0..3);
        assert_eq!(snapshot.blocks[1].range, 3..6);
        assert_eq!(
            projected[0..6]
                .iter()
                .map(|c| c.title.as_str())
                .collect::<Vec<_>>(),
            ["作品 1", "作品 2", "作品 3", "作品 4", "作品 5", "作品 6"]
        );

        assert!(snapshot.swap(0, 3));
        let swapped = snapshot.project(3);
        assert_eq!(
            swapped[0..3]
                .iter()
                .map(|c| c.title.as_str())
                .collect::<Vec<_>>(),
            ["作品 4", "作品 5", "作品 6"]
        );

        let wide = snapshot.project(5);
        assert_eq!(snapshot.blocks[0].range, 0..5);
        assert!(wide.len() >= 10);
    }

    #[test]
    fn viewport_tracks_visible_blocks_and_lookahead() {
        let layout = PgcHomeLayout::default_for(BrowseKind::Anime);
        let mut snapshot = Snapshot::new(BrowseKind::Anime, &layout, 3);
        let lines = [
            Line::Shortcuts,
            Line::Continue,
            Line::Heading(0),
            Line::Notice(Some(0), 0),
            Line::Heading(1),
            Line::Notice(Some(1), 0),
            Line::Heading(2),
            Line::Notice(Some(2), 0),
        ];
        snapshot.viewport(&lines, 0, 3, false);
        assert_eq!(snapshot.demand().collect::<Vec<_>>(), [0]);
        assert!(!snapshot.viewport(&lines, 1, 3, true));
        assert_eq!(snapshot.lookahead, Some(1));
        assert_eq!(snapshot.demand().collect::<Vec<_>>(), [0, 1]);
        assert!(snapshot.viewport(&lines, 6, 7, true));
        assert_eq!(snapshot.demand().collect::<Vec<_>>(), [2]);
    }

    #[component]
    fn PhonePgcHarness() -> impl IntoElement {
        crate::with_shell(|shell| {
            use app_core::pgc_browse::{
                FollowPosition, FollowResume, IndexField, IndexGroup, IndexOption,
            };
            use nsh_client::series::RecentAnime;

            let b = browser(shell);
            let group = |name: &str, field: IndexField, items: &[(&str, &str)]| {
                let is_order = field == IndexField::Order;
                IndexGroup::new(
                    name.into(),
                    field,
                    items
                        .iter()
                        .map(|&(k, n)| IndexOption {
                            keyword: k.into(),
                            name: n.into(),
                            sort: is_order.then(|| "0".into()),
                        })
                        .collect(),
                )
                .unwrap()
            };
            let anime_filters = IndexFilters(vec![
                group(
                    "排序",
                    IndexField::Order,
                    &[
                        ("8", "综合排序"),
                        ("3", "最多追番"),
                        ("2", "最多播放"),
                        ("0", "最近更新"),
                        ("4", "最高评分"),
                    ],
                ),
                group(
                    "地区",
                    IndexField::Region,
                    &[("-1", "全部地区"), ("2", "日本")],
                ),
            ]);
            b.pgc_home
                .remember_filters(IndexCategory::Anime, anime_filters.clone());
            b.route.set(Browse::Home(catalog::Home::Anime));
            let layout = shell
                .preferences
                .with_untracked(|p| p.pgc_home(BrowseKind::Anime).clone());
            let mut snapshot = Snapshot::new(BrowseKind::Anime, &layout, 3);
            snapshot.set(0, cards(1..=9), false);
            snapshot.set(1, cards(11..=19), false);
            snapshot.set(2, cards(21..=29), false);
            b.rows.replace(Rows {
                pgc_discovery: Some(snapshot),
                ..Default::default()
            });
            b.pgc_home.apply(b);
            b.load.set(FeedLoad::Idle);

            on_host_event("test.pgc", move |event| match event.as_str() {
                Some("set_continue") => {
                    b.anime.set_test_items(
                        BrowseKind::Anime,
                        vec![
                            RecentAnime {
                                id: NonZeroU64::new(501).unwrap(),
                                title: "前进吧！登山少女".into(),
                                cover: None,
                                badge: Some("有更新".into()),
                                progress: "第7话 / 共12话".into(),
                                has_update: true,
                                completion_pct: Some(58),
                                resume: FollowResume {
                                    account: NonZeroU64::MIN,
                                    position: Some(FollowPosition {
                                        episode: NonZeroU32::new(7),
                                        elapsed: None,
                                    }),
                                    watch: None,
                                },
                            },
                            RecentAnime {
                                id: NonZeroU64::new(502).unwrap(),
                                title: "三坪房间的侵略者！".into(),
                                cover: None,
                                badge: None,
                                progress: "第9话 / 共12话".into(),
                                has_update: false,
                                completion_pct: Some(75),
                                resume: FollowResume {
                                    account: NonZeroU64::MIN,
                                    position: Some(FollowPosition {
                                        episode: NonZeroU32::new(9),
                                        elapsed: None,
                                    }),
                                    watch: None,
                                },
                            },
                        ],
                    );
                }
                Some("clear_continue") => {
                    b.anime.set_test_items(BrowseKind::Anime, Vec::new());
                }
                Some("reload") => {
                    b.pgc_home.load(b, BrowseKind::Anime, Load::Refresh);
                }
                _ => {}
            });

            view()
                .size_full()
                .bg(tokens::BG)
                .child(dynamic(move || {
                    b.revision.get();
                    let window = b.rows.with(|r| {
                        r.pgc_discovery
                            .as_ref()
                            .map(|s| format!("{}..{}", s.window.start, s.window.end))
                            .unwrap_or_default()
                    });
                    view()
                        .absolute()
                        .top(px(0.))
                        .left(px(0.))
                        .pointer_events(PointerEvents::None)
                        .test_id("pgc-window")
                        .child(text(format!("pgc-window:{window}")))
                }))
                .child(b.phone_workspace())
                .child(dynamic(move || {
                    b.sheet.get().map(|sheet| match sheet {
                        Sheet::Index(index::Page::Series(category)) => view()
                            .absolute()
                            .inset_0()
                            .bg(tokens::BG)
                            .child(index::form(b, signal(category), anime_filters.clone()))
                            .into_element(),
                        _ => view().into_element(),
                    })
                }))
                .child(dynamic(move || {
                    let Some(Target::Series(SeasonLink::Season(id))) =
                        b.detail.route.with(|r| r.target().cloned())
                    else {
                        return None;
                    };
                    Some(text(format!("resume-ss{id}")))
                }))
        })
    }

    #[test]
    fn phone_pgc_home_hides_empty_continue_swaps_blocks_and_stages_layout_edits()
    -> Result<(), String> {
        use nsh_core::platform::Os;
        use nsh_engine::EngineConfig;
        use nsh_testing::{DragOptions, Headless, windowed_root};
        use serde_json::json;

        let private = crate::fixture_root();
        let root = windowed_root::<PhonePgcHarness>()
            .app_id("io.github.giligili.pgchome")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(390.),
            height: px(844.),
        };
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        let launch = json!({
            "tv": false,
            "smallest_width_dp": 390,
            "secure_storage": true,
            "offline_replay": true,
            "files": private.files(),
            "cache": private.cache()
        });
        cfg.host.send("giligili.environment", launch).unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render()?;

        ui.wait_for("id:pgc-featured")?;
        ui.wait_for("id:anime-index-open")?;
        let strip_w = ui
            .screen()
            .layout("id:pgc-quick-strip")?
            .unwrap()
            .bounds
            .size
            .width
            .0;
        let content_w = ui
            .screen()
            .layout("id:pgc-quick-content")?
            .unwrap()
            .bounds
            .size
            .width
            .0;
        assert!(content_w <= strip_w + 1., "{content_w} > {strip_w}");
        assert!(ui.screen().id("id:anime-follows").is_err());
        assert!(ui.shows("最近更新") && ui.shows("最高评分") && ui.shows("全部番剧"));
        assert!(!ui.shows("继续追番"));
        assert!(ui.screen().id("id:continue-anime").is_err());
        assert!(ui.shows("作品 1") && !ui.shows("作品 4"));

        ui.press("id:pgc-swap-0")?;
        ui.wait_for("text:作品 4")?;
        assert!(!ui.shows("作品 1"));

        ui.send_host_event("test.pgc", json!("set_continue"))?;
        ui.wait_for("id:continue-anime-0")?;
        ui.wait_for("id:continue-style-toggle")?;
        ui.wait_for("id:anime-follows")?;
        assert!(ui.shows("继续追番") && ui.shows("1 部有更新") && ui.shows("前进吧！登山少女"));
        let card0 = ui.screen().layout("id:continue-anime-0")?.unwrap().bounds;
        let card1 = ui.screen().layout("id:continue-anime-1")?.unwrap().bounds;
        assert!(card0.size.height.0 < 100. && card1.origin.x.0 > card0.origin.x.0);

        ui.press("id:continue-style-toggle")?;
        ui.wait_until(
            "poster mode active",
            std::time::Duration::from_secs(2),
            |s| {
                s.layout("id:continue-anime-0")
                    .ok()
                    .flatten()
                    .is_some_and(|n| n.bounds.size.height.0 > 130. && n.bounds.size.width.0 < 140.)
            },
        )?;
        ui.press("id:continue-style-toggle")?;
        ui.wait_until(
            "compact mode restored",
            std::time::Duration::from_secs(2),
            |s| {
                s.layout("id:continue-anime-0")
                    .ok()
                    .flatten()
                    .is_some_and(|n| n.bounds.size.height.0 < 100.)
            },
        )?;

        ui.press("id:continue-anime-0")?;
        ui.wait_for("text:resume-ss501")?;

        ui.send_host_event("test.pgc", json!("clear_continue"))?;
        ui.wait_until(
            "continue hidden when empty",
            std::time::Duration::from_secs(2),
            |s| s.id("id:continue-anime").is_err(),
        )?;
        assert!(!ui.shows("继续追番"));

        ui.press("id:pgc-quick-0")?;
        ui.wait_for("id:pgc-view-pin")?;
        ui.wait_for("id:pgc-view-filter")?;
        ui.wait_for("text:沿海旅行手记 · 第 1 季")?;
        assert!(!ui.shows("移出常用") && !ui.shows("筛选"));
        ui.press("id:pgc-featured")?;
        ui.wait_for("id:pgc-section-0")?;

        ui.press("id:anime-index-open")?;
        ui.wait_for("id:pgc-layout")?;
        ui.press("id:pgc-layout")?;
        ui.wait_for("id:pgc-layout-editor")?;
        ui.drag(
            "id:pgc-drag-1",
            point(px(0.), px(-56.)),
            DragOptions::default(),
        )?;
        assert!(
            ui.screen()
                .match_texts("id:pgc-layout-row-0")?
                .iter()
                .any(|s| s.contains("最高评分"))
        );
        ui.press("id:pgc-layout-row-0")?;
        ui.wait_for("text:仅快捷入口")?;
        ui.back()?;
        ui.wait_for("id:pgc-layout-editor")?;
        ui.press("id:pgc-fallback-sort")?;
        ui.wait_for("text:最高评分")?;
        ui.back()?;
        ui.wait_for("id:pgc-layout-editor")?;
        ui.press("id:index-back")?;
        ui.wait_for("id:pgc-layout")?;
        ui.press("id:pgc-layout")?;
        ui.wait_for("id:pgc-layout-editor")?;
        assert!(
            ui.screen()
                .match_texts("id:pgc-layout-row-0")?
                .iter()
                .any(|s| s.contains("最近更新"))
        );

        ui.press("id:pgc-edit-pins")?;
        ui.wait_for("id:pgc-pins-editor")?;
        assert!(ui.shows("排序视角") && ui.shows("综合排序"));
        ui.press("text:综合排序")?;
        ui.press("id:pgc-edit-done")?;
        ui.wait_for("id:pgc-layout-editor")?;
        assert!(ui.shows("综合排序"));
        ui.press("id:pgc-edit-done")?;
        ui.wait_until(
            "layout sheet closed",
            std::time::Duration::from_secs(2),
            |s| s.id("id:pgc-layout-editor").is_err(),
        )?;
        ui.wait_for("id:pgc-featured")?;
        assert!(ui.shows("综合排序"));
        ui.set_viewport(Size {
            width: px(280.),
            height: px(740.),
        })?;
        ui.wait_for("id:pgc-quick-strip")?;
        let strip_w_after = ui
            .screen()
            .layout("id:pgc-quick-strip")?
            .unwrap()
            .bounds
            .size
            .width
            .0;
        let content_w_after = ui
            .screen()
            .layout("id:pgc-quick-content")?
            .unwrap()
            .bounds
            .size
            .width
            .0;
        assert!(
            content_w_after > strip_w_after + 1.,
            "{content_w_after} <= {strip_w_after}"
        );
        ui.set_viewport(Size {
            width: px(390.),
            height: px(844.),
        })?;
        ui.send_host_event("test.pgc", json!("reload"))?;
        ui.wait_until(
            "pgc reload keeps all visible blocks in window",
            std::time::Duration::from_secs(2),
            |s| {
                s.match_texts("id:pgc-window")
                    .ok()
                    .and_then(|v| v.into_iter().next())
                    .is_some_and(|w| w == "pgc-window:0..3")
            },
        )?;
        Ok(())
    }
}
