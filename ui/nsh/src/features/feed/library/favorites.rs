mod batch;
mod editor;
use super::*;
use app_core::{
    favorites::{FavoriteCategory as Category, Folder, NoteKind, SubscriptionId, default_folder},
    pgc::FollowStatus,
    pgc_browse::BrowseKind,
};
pub(in crate::features::feed) use editor::note;
use library::Collection;
use std::num::{NonZeroU32, NonZeroU64};

const CATEGORIES: [Category; 6] = [
    Category::Pgc(BrowseKind::Anime, FollowStatus::Watching),
    Category::Pgc(BrowseKind::Film, FollowStatus::Watching),
    Category::Articles,
    Category::Notes(NoteKind::Private),
    Category::Topics,
    Category::Courses,
];

pub(in crate::features::feed) fn active(ctx: UiContext, route: &Browse) -> bool {
    ctx.is_tablet() && matches!(route, Browse::Library(q, _) if q.favorites())
}

pub(in crate::features::feed) fn width(ctx: UiContext) -> f32 {
    let available = ctx.content_width() - ctx.rail_width();
    if available < 640. {
        0.
    } else {
        (available * 0.2).clamp(168., 228.)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Group(usize),
    Collection(SubscriptionId),
    Other(Category),
    Retry,
    More,
    Status,
}

#[derive(Clone, PartialEq, Eq)]
struct Entry {
    row: Row,
    name: String,
    count: Option<u64>,
}

impl Entry {
    fn new(row: Row, name: impl Into<String>) -> Self {
        Self {
            row,
            name: name.into(),
            count: None,
        }
    }

    fn selected(&self, route: &Browse) -> bool {
        match (self.row, route) {
            (Row::Collection(id), Browse::Library(Query::Collection(c), _)) => id == c.id,
            (Row::Other(tab), Browse::Library(Query::Category(category), _)) => {
                match (tab, category) {
                    (Category::Pgc(a, _), Category::Pgc(b, _)) => a == *b,
                    (Category::Notes(_), Category::Notes(_)) => true,
                    _ => tab == *category,
                }
            }
            _ => false,
        }
    }
}

#[derive(Default)]
struct Data {
    account: Option<NonZeroU64>,
    default: Option<NonZeroU64>,
    folders: Vec<Folder>,
    subscriptions: Vec<Entry>,
    next: Option<NonZeroU32>,
    failed: bool,
    loading: bool,
    more_failed: bool,
}

#[derive(Clone, Copy)]
pub(in crate::features::feed) struct Directory {
    data: Stored<Data>,
    revision: Signal<u64>,
    open: Signal<[bool; 3]>,
    rows: Memo<Rc<Vec<Entry>>>,
    list: ElementRef,
    folders: Task,
    subscriptions: Task,
    pub(in crate::features::feed) expanded: Signal<bool>,
    pub(in crate::features::feed) list_mode: Signal<bool>,
    pub(in crate::features::feed) selecting: Signal<bool>,
    selected: Signal<HashSet<app_core::favorites::ResourceId>>,
}

impl Directory {
    pub(in crate::features::feed) fn new() -> Self {
        let open = signal([true, false, true]);
        let data = stored(Data::default());
        let revision = signal(0);
        let rows = computed(move || {
            revision.get();
            let groups = open.get();
            data.with(|d| {
                let mut rows = vec![Entry::new(Row::Group(0), "我的收藏夹")];
                if groups[0] {
                    rows.extend(d.folders.iter().map(|f| Entry {
                        row: Row::Collection(SubscriptionId::Folder(f.id)),
                        name: f.title.clone(),
                        count: Some(f.media_count),
                    }));
                    if d.failed {
                        rows.push(Entry::new(Row::Retry, "加载失败，重试"));
                    } else if d.folders.is_empty() {
                        rows.push(Entry::new(
                            Row::Status,
                            if d.account.is_some() {
                                "暂无收藏夹"
                            } else {
                                "正在加载…"
                            },
                        ));
                    }
                }
                let mut heading = Entry::new(Row::Group(1), "订阅合集");
                if d.account.is_some() && d.next.is_none() {
                    heading.count = Some(d.subscriptions.len() as u64);
                }
                rows.push(heading);
                if groups[1] {
                    rows.extend_from_slice(&d.subscriptions);
                    if d.loading {
                        rows.push(Entry::new(Row::Status, "正在加载…"));
                    } else if d.next.is_some() {
                        rows.push(Entry::new(
                            Row::More,
                            if d.more_failed {
                                "加载失败，重试"
                            } else {
                                "加载更多"
                            },
                        ));
                    } else if d.subscriptions.is_empty() {
                        rows.push(Entry::new(Row::Status, "暂无订阅"));
                    }
                }
                rows.push(Entry::new(Row::Group(2), "其他收藏"));
                if groups[2] {
                    rows.extend(
                        CATEGORIES
                            .map(|tab| Entry::new(Row::Other(tab), Query::Category(tab).label())),
                    );
                }
                Rc::new(rows)
            })
        });
        Self {
            data,
            revision,
            open,
            rows,
            list: element_ref(),
            folders: Task::new(),
            subscriptions: Task::new(),
            expanded: signal(false),
            list_mode: signal(false),
            selecting: signal(false),
            selected: signal(HashSet::new()),
        }
    }

    fn changed(self) {
        self.revision.update(|n| *n += 1);
    }

    pub(in crate::features::feed) fn clear(self) {
        self.folders.cancel();
        self.subscriptions.cancel();
        self.data.replace(Data::default());
        self.open.set([true, false, true]);
        self.expanded.set(false);
        self.changed();
    }

    pub(in crate::features::feed) fn load(self, b: Browser, refresh: bool) {
        let root = b.route.get_untracked() == section(3);
        if !root && !refresh && self.data.with(|d| d.account.is_some()) {
            return;
        }
        if root {
            b.request.cancel();
            b.loading.set(true);
            b.error.set(None);
            b.retry.replace(Load::Refresh);
        }
        let epoch = b.shell.identity_epoch.get_untracked();
        b.shell.load(
            self.folders,
            Priority::Interactive,
            library::directory,
            move |result| {
                if epoch != b.shell.identity_epoch.get_untracked() {
                    return;
                }
                let opening = b.route.get_untracked() == section(3);
                let (uid, folders) = match result {
                    Ok(data) => data,
                    Err(error) => {
                        log::warn!("favorite directory: {}", error.diagnostic());
                        if error.needs_sign_in() {
                            self.clear();
                        }
                        self.data.with(|d| d.failed = true);
                        self.changed();
                        if opening {
                            b.error.set(Some(describe(&error)));
                            b.locked.set(error.needs_sign_in());
                            b.loading.set(false);
                        }
                        return;
                    }
                };
                let default = default_folder(&folders).map(|f| (f.id, f.title.clone()));
                self.data.with(|d| {
                    d.account = Some(uid);
                    d.default = default.as_ref().map(|(id, _)| *id);
                    d.failed = false;
                    d.folders = folders;
                    if refresh || d.subscriptions.is_empty() {
                        d.next = Some(NonZeroU32::MIN);
                        d.loading = false;
                    }
                });
                self.changed();
                if self.data.with(|d| d.next == Some(NonZeroU32::MIN)) {
                    self.more(b);
                }
                if opening {
                    b.loading.set(false);
                    b.locked.set(false);
                    if let Some((id, name)) = default {
                        b.route.set(Browse::Library(
                            Query::Collection(Collection::new(uid, SubscriptionId::Folder(id))),
                            name,
                        ));
                        b.fetch(Load::Open);
                    }
                }
            },
        );
    }

    fn more(self, b: Browser) {
        let Some((uid, page)) = self.data.with(|d| {
            if d.loading {
                return None;
            }
            let request = (d.account?, d.next?);
            d.loading = true;
            Some(request)
        }) else {
            return;
        };
        self.changed();
        b.shell.load(
            self.subscriptions,
            Priority::Background,
            move |app| library::subscriptions(app, uid, page),
            move |result| {
                self.data.with(|d| {
                    if d.account != Some(uid) {
                        return;
                    }
                    d.loading = false;
                    d.more_failed = result.is_err();
                    match result {
                        Ok(data) => {
                            if page == NonZeroU32::MIN {
                                d.subscriptions.clear();
                            }
                            let before = d.subscriptions.len();
                            for item in data.items {
                                let row = Row::Collection(item.id);
                                if !d.subscriptions.iter().any(|e| e.row == row) {
                                    d.subscriptions.push(Entry {
                                        row: if item.available { row } else { Row::Status },
                                        name: if item.available {
                                            item.folder.title
                                        } else {
                                            "已失效".into()
                                        },
                                        count: item.available.then_some(item.folder.media_count),
                                    });
                                }
                            }
                            d.next = page.checked_add(1).filter(|_| {
                                data.has_more
                                    && d.subscriptions.len() > before
                                    && d.subscriptions.len() < MAX_CARDS
                            });
                        }
                        Err(error) => log::warn!("favorite subscriptions: {}", error.diagnostic()),
                    }
                });
                self.changed();
            },
        );
    }

    fn choose(self, b: Browser, index: usize) {
        let Some(entry) = self.rows.with_untracked(|v| v.get(index).cloned()) else {
            return;
        };
        let query = match entry.row {
            Row::Group(i) => return self.open.update(|g| g[i] = !g[i]),
            Row::More => return self.more(b),
            Row::Retry => return self.load(b, true),
            Row::Status => return,
            Row::Collection(id) => {
                let Some(uid) = self.data.with(|d| d.account) else {
                    return;
                };
                Query::Collection(Collection::new(uid, id))
            }
            Row::Other(tab) => Query::Category(tab),
        };
        self.expanded.set(false);
        if !entry.selected(&b.route.get_untracked()) {
            b.go(Browse::Library(query, entry.name));
        }
        if matches!(b.focus.get_untracked(), Focus::Directory(_)) {
            b.focus.set(Focus::Filter(0));
        }
    }

    fn focus(self, b: Browser, index: usize) {
        b.focus.set(Focus::Directory(index));
        self.list
            .scroll_to_index(index as u32, Percentage(0.4), px(0.), false);
    }

    pub(in crate::features::feed) fn key(
        self,
        b: Browser,
        current: Focus,
        key: &str,
        columns: usize,
    ) -> bool {
        let wide = width(b.shell.policy_untracked()) > 0.;
        if !wide && !self.expanded.get_untracked() {
            return false;
        }
        let rows = self.rows.get_untracked();
        match (current, key) {
            (Focus::Directory(0), "right") if self.data.with(|d| d.account.is_some()) => {
                b.focus.set(Focus::NewFolder);
            }
            (Focus::NewFolder, "ok") => b.sheet.set(Some(Sheet::FavoriteFolder(None))),
            (Focus::NewFolder, "left" | "up") => self.focus(b, 0),
            (Focus::NewFolder, "down") => self.focus(b, 1),
            (Focus::Directory(i), "ok") => self.choose(b, i),
            (Focus::Directory(i), "down" | "up") => {
                let next = if key == "down" {
                    (i + 1..rows.len()).find(|j| rows[*j].row != Row::Status)
                } else {
                    (0..i.min(rows.len()))
                        .rev()
                        .find(|j| rows[*j].row != Row::Status)
                };
                if let Some(j) = next {
                    self.focus(b, j)
                } else if key == "up" {
                    b.focus.set(Focus::Tool(MEDIA_TOOL + 1));
                }
            }
            (Focus::Directory(_), "left") if wide => b.focus.set(Focus::Rail(Primary::Mine)),
            (Focus::Directory(_) | Focus::NewFolder, "right" | "left" | "tab" | "shiftTab") => {
                self.expanded.set(false);
                b.focus.set(Focus::Filter(0));
            }
            (Focus::Filter(0), "left") | (Focus::Rail(_), "right") | (Focus::Card(_), "left")
                if !matches!(current, Focus::Card(i) if !i.is_multiple_of(columns)) =>
            {
                let route = b.route.get_untracked();
                self.focus(b, rows.iter().position(|r| r.selected(&route)).unwrap_or(0));
            }
            _ => return false,
        }
        true
    }

    pub(in crate::features::feed) fn view(self, b: Browser) -> View {
        let ctx = b.shell.ui_ctx;
        let narrow = move || width(ctx.get()) == 0.;
        if !untracked(narrow) {
            self.expanded.set(false);
        }
        let pane = view()
            .test_id("favorites-directory")
            .flex_none()
            .border_r_1()
            .border_color(tokens::hairline)
            .bg(tokens::BG)
            .child(when(narrow, move || {
                crate::kit::controls::pill_button(
                    ctx,
                    Some(BACK),
                    "返回内容",
                    || false,
                    || false,
                    move || {
                        self.expanded.set(false);
                        b.focus.set(Focus::Filter(0));
                    },
                )
                .test_id("favorites-close")
            }))
            .child(
                list(
                    move || self.rows.with(|v| v.len()),
                    move |at| {
                        view().w_full().child(dynamic(move || {
                            let index = at.index();
                            let entry = self.rows.with(|v| v.get(index).cloned())?;
                            let group = if let Row::Group(i) = entry.row {
                                Some(self.open.get()[i])
                            } else {
                                None
                            };
                            let active = b.route.with(|r| entry.selected(r));
                            let focused = move || b.focused(Focus::Directory(index));
                            let ink = if active {
                                tokens::ACCENT
                            } else if group.is_some() || entry.row == Row::Status {
                                tokens::MUTED
                            } else {
                                tokens::INK
                            };
                            let row = view()
                                .bind_test_id(move || format!("favorites-entry-{index}"))
                                .h(px(38.))
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .pl(px(if group.is_some() { 4. } else { 22. }))
                                .pr(px(7.))
                                .role(AccessibilityRole::Button)
                                .label(entry.name.clone())
                                .tooltip(crate::kit::controls::icon_hint(entry.name.clone()))
                                .accessibility_state(move || selection(active))
                                .on_press(move || {
                                    b.shell.note_touch_input();
                                    self.choose(b, index);
                                })
                                .child(group.map(|open| {
                                    icon(
                                        if open { CHEVRON_DOWN } else { CHEVRON_RIGHT },
                                        13.,
                                        || tokens::MUTED.rgba(),
                                    )
                                }))
                                .child(
                                    label(entry.name, if group.is_some() { 12. } else { 14. }, ink)
                                        .font_weight(if group.is_some() {
                                            FontWeight::MEDIUM
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .flex_1()
                                        .min_w_0(),
                                )
                                .child(
                                    entry
                                        .count
                                        .map(|n| label(n.to_string(), 12., tokens::MUTED)),
                                );
                            let row = crate::kit::focus::focus_chrome(
                                row,
                                ctx,
                                focused,
                                move || active,
                                tokens::radius::SM,
                            );
                            if entry.row == Row::Group(0) && self.data.with(|d| d.account.is_some())
                            {
                                Some(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .child(row.min_w_0().flex_1())
                                        .child(
                                            crate::kit::controls::sized_icon_button(
                                                ctx,
                                                PLUS,
                                                "新建收藏夹",
                                                34.,
                                                move || b.focused(Focus::NewFolder),
                                                || false,
                                                move || {
                                                    b.shell.note_touch_input();
                                                    b.sheet.set(Some(Sheet::FavoriteFolder(None)));
                                                },
                                            )
                                            .test_id("new-folder"),
                                        ),
                                )
                            } else {
                                Some(row)
                            }
                        }))
                    },
                )
                .element_ref(&self.list)
                .flex_1()
                .content_padding_x(px(8.))
                .content_padding_y(px(10.))
                .estimated_item_size(px(38.)),
            );
        if narrow() {
            pane.absolute().inset_0()
        } else {
            pane.w(move || px(width(ctx.get())))
        }
    }
}

#[derive(Clone, Copy)]
enum Control {
    Directory,
    Search,
    Scope,
    Order,
    Play,
    Layout,
    Manage,
    All,
    Batch,
    Done,
    Edit(NonZeroU64),
    Category(Category, &'static str),
}

impl Directory {
    fn controls(self, b: Browser, route: &Browse) -> Vec<Control> {
        let mut controls = vec![];
        if width(b.shell.policy()) == 0. {
            controls.push(Control::Directory);
        }
        if self.selecting.get() {
            controls.extend([Control::All, Control::Batch, Control::Done]);
            return controls;
        }
        match route {
            Browse::Library(Query::Collection(c), _) => {
                controls.push(Control::Search);
                self.revision.get();
                if !c.keyword.is_empty() && self.data.with(|d| d.default.is_some()) {
                    controls.push(Control::Scope);
                }
                controls.push(Control::Order);
                if b.count.get() > 0 {
                    controls.push(Control::Play);
                }
                b.revision.get();
                if !b.refreshing.get()
                    && c.search_all.is_none()
                    && !c.season()
                    && b.rows.with(|r| !r.favorite_ids.is_empty())
                {
                    controls.push(Control::Manage);
                }
                if let SubscriptionId::Folder(id) = c.id
                    && c.search_all.is_none()
                    && self.data.with(|d| d.folders.iter().any(|f| f.id == id))
                {
                    controls.push(Control::Edit(id));
                }
            }
            Browse::Library(Query::Category(Category::Pgc(kind, _)), _) => {
                controls.extend(FollowStatus::FOLLOWING.map(|status| {
                    Control::Category(
                        Category::Pgc(*kind, status),
                        if status == FollowStatus::Finished {
                            "看过"
                        } else {
                            status.label()
                        },
                    )
                }));
            }
            Browse::Library(Query::Category(Category::Notes(_)), _) => {
                controls.extend([
                    Control::Category(Category::Notes(NoteKind::Private), "未发布笔记"),
                    Control::Category(Category::Notes(NoteKind::Published), "公开笔记"),
                ]);
            }
            _ => {}
        }
        controls.push(Control::Layout);
        controls
    }

    pub(super) fn range(self, b: Browser, route: &Browse) -> (usize, usize) {
        let controls = untracked(|| self.controls(b, route));
        let selected = controls.iter().position(|ctrl| {
            matches!((ctrl, route), (Control::Category(a, _), Browse::Library(Query::Category(b), _)) if a == b)
        });
        (selected.unwrap_or(0), controls.len() - 1)
    }

    pub(super) fn activate(self, b: Browser, index: usize) {
        let route = b.route.get_untracked();
        let Some(action) = untracked(|| self.controls(b, &route)).get(index).copied() else {
            return;
        };
        let Browse::Library(query, name) = route else {
            return;
        };
        match action {
            Control::Directory => {
                self.expanded.set(true);
                self.focus(b, 0);
            }
            Control::Search => b.sheet.set(Some(Sheet::Find)),
            Control::Scope => {
                if let Query::Collection(mut c) = query {
                    c.search_all = if c.search_all.is_some() {
                        None
                    } else {
                        self.data.with(|d| d.default)
                    };
                    b.go(Browse::Library(Query::Collection(c), name));
                }
            }
            Control::Order => b.sheet.set(Some(Sheet::Library)),
            Control::Manage => {
                self.selecting.set(true);
                b.focus.set(Focus::Filter(0));
            }
            Control::All => self.select_all(b),
            Control::Batch => {
                if self.selected.with_untracked(|s| !s.is_empty()) {
                    b.sheet.set(Some(Sheet::FavoriteBatch))
                }
            }
            Control::Done => {
                self.finish_batch();
                b.focus.set(Focus::Filter(0));
            }
            Control::Edit(id) => b.sheet.set(Some(Sheet::FavoriteFolder(Some(id)))),
            Control::Play => b.offer_queue(None),
            Control::Layout => self.list_mode.update(|value| *value = !*value),
            Control::Category(tab, _) => {
                if query != Query::Category(tab) {
                    b.go(Browse::Library(Query::Category(tab), name));
                }
            }
        }
    }

    pub(in crate::features::feed) fn bar(self, b: Browser) -> View {
        let bar = crate::kit::navigation::SectionBar::new(b.shell);
        let ctx = b.shell.ui_ctx;
        bar.view(
            move || b.geometry.get().margin + TileMetrics::INSET,
            dynamic(move || {
                let route = b.route.get();
                let Browse::Library(ref query, ref name) = route else {
                    return None;
                };
                let controls = self.controls(b, &route);
                let mut title = if name.is_empty() {
                    query.label().to_owned()
                } else {
                    name.clone()
                };
                let mut count = None;
                let mut order = String::new();
                let mut all = false;
                if let Query::Collection(c) = query {
                    all = c.search_all.is_some();
                    if all {
                        title = "全部收藏".into();
                    } else {
                        self.data.with(|d| {
                            if let Some(folder) = d
                                .folders
                                .iter()
                                .find(|f| SubscriptionId::Folder(f.id) == c.id)
                            {
                                title.clone_from(&folder.title);
                                count = Some(folder.media_count);
                            } else if let Some(item) = d
                                .subscriptions
                                .iter()
                                .find(|item| item.row == Row::Collection(c.id))
                            {
                                title.clone_from(&item.name);
                                count = item.count;
                            }
                        });
                    }
                    order = if c.season() && !all {
                        if c.reverse {
                            "倒序".into()
                        } else {
                            "正序".into()
                        }
                    } else if c.reversed() {
                        format!("{} · 倒序", c.order.label())
                    } else {
                        c.order.label().into()
                    };
                }
                let available = ctx.get().content_width()
                    - ctx.get().rail_width()
                    - width(ctx.get())
                    - 2. * (b.geometry.get().margin + TileMetrics::INSET);
                let mut line = bar.line().gap(px(4.));
                for (index, action) in controls.into_iter().enumerate() {
                    let focused = move || b.focused(Focus::Filter(index));
                    let press = move || {
                        b.shell.note_touch_input();
                        self.activate(b, index);
                    };
                    let button = |title: &str, id: &str| {
                        crate::kit::controls::pill_button(
                            ctx,
                            None,
                            title.to_owned(),
                            focused,
                            || false,
                            press,
                        )
                        .test_id(id)
                        .px(px(7.))
                    };
                    if index == 0 {
                        if matches!(action, Control::Directory) {
                            line = line.child(button("收藏目录", "favorites-toggle").child(icon(
                                CHEVRON_DOWN,
                                13.,
                                || tokens::MUTED.rgba(),
                            )));
                        }
                        line = line
                            .child(
                                label(title.clone(), 16., tokens::INK)
                                    .font_weight(FontWeight::MEDIUM)
                                    .test_id("favorites-heading")
                                    .max_w(px(((available - 530.) * 0.7).clamp(104., 300.)))
                                    .min_w_0(),
                            )
                            .child(
                                count
                                    .filter(|_| available >= 640.)
                                    .map(|n| label(format!("{n} 个视频"), 12., tokens::MUTED)),
                            )
                            .child(view().flex_1());
                    }
                    line = match action {
                        Control::Directory => line,
                        Control::Search => {
                            let term = query.keyword().to_owned();
                            let caption = if term.is_empty() {
                                if matches!(query, Query::Collection(c) if c.season()) {
                                    "搜索合集"
                                } else {
                                    "搜索收藏夹"
                                }
                            } else {
                                &term
                            };
                            line.child(view().w(px((available * 0.20).clamp(132., 240.))).child(
                                crate::kit::search::query_field(
                                    ctx,
                                    caption.into(),
                                    "favorites-search",
                                    focused,
                                    press,
                                ),
                            ))
                            .child((!term.is_empty()).then(|| {
                                crate::kit::controls::sized_icon_button(
                                    ctx,
                                    CLOSE,
                                    "清空搜索",
                                    30.,
                                    || false,
                                    || false,
                                    move || {
                                        b.shell.note_touch_input();
                                        b.go(with_keyword(b.route.get_untracked(), ""));
                                    },
                                )
                                .test_id("favorites-clear")
                            }))
                        }
                        Control::Scope => line.child(
                            button(
                                if all {
                                    "全部收藏夹"
                                } else if matches!(query, Query::Collection(c) if c.season()) {
                                    "此合集"
                                } else {
                                    "此收藏夹"
                                },
                                "favorites-scope",
                            )
                            .tooltip(crate::kit::controls::icon_hint("切换当前范围与全部收藏夹")),
                        ),
                        Control::Order => line.child(button(&order, "favorite-order").child(icon(
                            CHEVRON_DOWN,
                            13.,
                            || tokens::MUTED.rgba(),
                        ))),
                        Control::Play => line.child(playlist::button(b, index)),
                        Control::Manage => line.child(button("批量管理", "favorite-manage")),
                        Control::All => line.child(button(
                            if self.all_selected(b) {
                                "取消全选"
                            } else {
                                "全选已加载"
                            },
                            "favorite-select-all",
                        )),
                        Control::Batch => line.child(
                            button(
                                &format!("管理所选 ({})", self.selected.with(|s| s.len())),
                                "favorite-batch",
                            )
                            .disabled(move || self.selected.with(|s| s.is_empty()))
                            .opacity(move || {
                                if self.selected.with(|s| s.is_empty()) {
                                    0.45_f32
                                } else {
                                    1.
                                }
                            }),
                        ),
                        Control::Done => line.child(button("完成", "favorite-done")),
                        Control::Edit(_) => line.child(
                            crate::kit::controls::sized_icon_button(
                                ctx,
                                EDIT,
                                "编辑收藏夹",
                                36.,
                                focused,
                                || false,
                                press,
                            )
                            .test_id("edit-folder"),
                        ),
                        Control::Layout => {
                            let list = self.list_mode.get();
                            line.child(
                                crate::kit::controls::sized_icon_button(
                                    ctx,
                                    if list { MEDIA_IMAGE } else { LIST },
                                    if list { "网格视图" } else { "列表视图" },
                                    36.,
                                    focused,
                                    || false,
                                    press,
                                )
                                .test_id("favorites-layout"),
                            )
                        }
                        Control::Category(value, label) => line.child(bar.tab(
                            &format!("favorites-filter-{index}"),
                            label,
                            *query == Query::Category(value),
                            focused,
                            press,
                        )),
                    }
                }
                Some(line)
            }),
        )
        .test_id("favorites-toolbar")
    }
}

impl SheetState {
    pub(super) fn order(self, c: Collection, name: String) {
        let mut rows = Vec::new();
        let choice = |value| Action::Go(Query::Collection(value), name.clone());
        if !c.season() || c.search_all.is_some() {
            for order in Sort::ALL {
                rows.push((
                    Choice::new(order.label(), "", c.order == order),
                    choice(Collection { order, ..c.clone() }),
                ));
            }
        }
        if !c.season() || c.search_all.is_none() {
            for (reverse, label) in [(false, "正序"), (true, "倒序")] {
                rows.push((
                    Choice::new(label, "", reverse == c.reverse),
                    choice(Collection {
                        reverse,
                        ..c.clone()
                    }),
                ));
            }
        }
        self.show("排序", rows, None);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use serde_json::json;

    #[component]
    fn FavoritesPage() -> impl IntoElement {
        crate::with_shell(|shell| {
            let b = browser(shell);
            let uid = NonZeroU64::MIN;
            let id = SubscriptionId::Folder(uid);
            let title = "默认收藏夹".repeat(15);
            b.favorites.data.with(|data| {
                data.account = Some(uid);
                data.default = Some(uid);
                data.folders.push(Folder {
                    id: uid,
                    owner: Some(uid),
                    title: title.clone(),
                    media_count: 1234,
                    intro: String::new(),
                    cover: None,
                    contains_video: false,
                    subscribed: None,
                    default_folder: true,
                    public: true,
                });
                data.folders.push(Folder {
                    id: NonZeroU64::new(2).unwrap(),
                    title: "目标收藏夹".into(),
                    default_folder: false,
                    ..data.folders[0].clone()
                });
                data.subscriptions.push(Entry {
                    row: Row::Collection(SubscriptionId::Season(uid)),
                    name: "测试合集".into(),
                    count: Some(5),
                });
            });
            b.favorites.changed();
            b.route.set(Browse::Library(
                Query::Collection(Collection::new(uid, id)),
                title,
            ));
            b.display(
                catalog::Page {
                    items: (1..=9)
                        .map(|n| Card {
                            target: Target::Online(app_core::links::VideoLink {
                                id: app_core::links::VideoId::Av(NonZeroU64::new(n).unwrap()),
                                part: None,
                                start: None,
                            }),
                            title: format!("收藏视频 {n}"),
                            owner: "测试作者".into(),
                            owner_id: None,
                            duration: None,
                            cover: None,
                            views: Some(100),
                            document: None,
                            post: None,
                            published: None,
                            history_key: None,
                            danmaku: None,
                            progress: None,
                            badge: None,
                        })
                        .collect(),
                    next: None,
                }
                .into(),
                Load::Open,
            );
            b.rows.with(|rows| {
                for (index, item) in rows.items.iter().enumerate() {
                    rows.favorite_ids.insert(
                        item.target.key(),
                        app_core::favorites::ResourceId::video(
                            NonZeroU64::new(index as u64 + 1).unwrap(),
                        ),
                    );
                }
            });
            on_host_event("giligili.key", move |e| {
                if b.sheet.get_untracked().is_none() {
                    b.key(e.as_str().unwrap())
                }
            });
            view()
                .size_full()
                .child(b.large_workspace())
                .child(dynamic(move || match b.sheet.get()? {
                    Sheet::FavoriteFolder(id) => Some(untracked(|| b.favorites.editor(b, id))),
                    Sheet::Library => Some(untracked(|| super::super::page(b))),
                    Sheet::FavoriteBatch => Some(untracked(|| b.favorites.batch(b))),
                    _ => None,
                }))
        })
    }

    #[test]
    fn tablet_directory_reflows_and_keeps_selection_and_content() -> Result<(), String> {
        let private = tempfile::tempdir().unwrap();
        let root = windowed_root::<FavoritesPage>()
            .app_id("io.github.giligili.favorites")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(1280.),
            height: px(800.),
        };
        cfg.support_dir = Some(private.path().join("runtime"));
        cfg.data_dir = Some(private.path().join("state"));
        cfg.host.send("giligili.environment",json!({"tv":false,"smallest_width_dp":800,"secure_storage":false,
            "files":crate::fixture_storage().join("files"), "cache":crate::fixture_storage().join("cache")
        })).unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render()?;
        ui.wait_for("id:favorites-entry-1")?;
        assert!(ui.shows("我的收藏夹") && ui.shows("订阅合集") && ui.shows("其他收藏"));
        assert!(ui.shows("1234 个视频") && !ui.shows("测试合集"));
        assert!(
            ui.screen()
                .accessibility_state("id:favorites-entry-1")?
                .selected
        );
        let bounds = |id: &str| ui.screen().layout(id).unwrap().unwrap().bounds;
        let pane = bounds("id:favorites-directory");
        let card = bounds("id:video-card-0");
        assert!(card.origin.x.0 >= pane.origin.x.0 + pane.size.width.0);
        assert!(bounds("id:video-card-1").origin.x.0 > card.origin.x.0);
        for id in [
            "id:favorites-search",
            "id:favorite-order",
            "id:play-list",
            "id:favorites-layout",
        ] {
            let cell = ui.screen().layout(id)?.ok_or(id)?;
            assert!(!cell.hidden && !cell.clipped, "{id}");
        }
        ui.press("id:favorite-manage")?;
        ui.press("id:favorite-select-all")?;
        ui.wait_for("text:管理所选 (9)")?;
        ui.press("id:favorite-select-1")?;
        ui.wait_for("text:管理所选 (8)")?;
        ui.press("id:favorite-batch")?;
        ui.wait_for("text:移出收藏夹")?;
        for (operation, steps) in [("复制", 0), ("移动", 1)] {
            for _ in 0..steps {
                ui.send_host_event("giligili.key", json!("down"))?;
            }
            ui.send_host_event("giligili.key", json!("ok"))?;
            ui.send_host_event("giligili.key", json!("ok"))?;
            ui.wait_for(&format!("text:将 8 项{operation}到「目标收藏夹」？"))?;
            ui.send_host_event("giligili.key", json!("back"))?;
        }
        for key in ["down", "down", "ok"] {
            ui.send_host_event("giligili.key", json!(key))?;
        }
        ui.wait_for("text:取消")?;
        ui.send_host_event("giligili.key", json!("back"))?;
        ui.send_host_event("giligili.key", json!("back"))?;
        ui.press("id:favorite-done")?;
        ui.press("id:new-folder")?;
        ui.wait_for("id:folder-title")?;
        assert!(ui.screen().accessibility_state("id:save-folder")?.disabled);
        ui.type_text("id:folder-title", "测试收藏夹")?;
        assert!(!ui.screen().accessibility_state("id:save-folder")?.disabled);
        ui.send_host_event("giligili.key", json!("back"))?;
        ui.press("id:edit-folder")?;
        ui.wait_for("id:folder-public")?;
        assert!(ui.screen().accessibility_state("id:folder-title")?.disabled);
        ui.send_host_event("giligili.key", json!("back"))?;
        ui.press("id:favorite-order")?;
        ui.wait_for("text:最近投稿")?;
        assert!(ui.shows("最多播放") && ui.shows("倒序"));
        ui.send_host_event("giligili.key", json!("back"))?;
        ui.press("id:favorites-entry-3")?;
        ui.wait_for("text:测试合集")?;
        assert!(
            !ui.screen()
                .accessibility_state("id:favorites-entry-4")?
                .selected
        );
        ui.press("id:favorites-layout")?;
        assert!(ui.shows("收藏视频 1"));
        ui.set_viewport(Size {
            width: px(420.),
            height: px(740.),
        })?;
        ui.wait_for("id:favorites-toggle")?;
        assert!(ui.screen().id("id:favorites-directory").is_err());
        ui.press("id:favorites-toggle")?;
        ui.wait_for("id:favorites-close")?;
        assert!(ui.shows("测试合集"));
        ui.send_host_event("giligili.key", json!("back"))?;
        assert!(ui.screen().id("id:favorites-directory").is_err());
        ui.press("id:favorites-toggle")?;
        ui.press("id:favorites-entry-1")?;
        assert!(ui.screen().id("id:favorites-directory").is_err());
        ui.set_viewport(Size {
            width: px(980.),
            height: px(720.),
        })?;
        ui.wait_for("id:favorites-directory")?;
        assert!(
            ui.screen()
                .accessibility_state("id:favorites-entry-1")?
                .selected
        );
        ui.press("id:favorites-entry-4")?;
        ui.wait_for("text:倒序")?;
        assert!(
            ui.screen()
                .accessibility_state("id:favorites-entry-4")?
                .selected
        );
        ui.press("id:favorites-entry-6")?;
        ui.wait_for("text:在看")?;
        assert!(ui.shows("想看") && ui.shows("看过"));
        assert!(ui.screen().id("id:favorites-search").is_err());
        Ok(())
    }
}
