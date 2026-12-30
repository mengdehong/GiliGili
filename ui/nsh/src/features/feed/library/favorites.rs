mod batch;
mod editor;
mod manage;
mod reorder;
use super::*;
use crate::kit::paging::{LoadPhase, TailState};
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

const NOTE_KINDS: [NoteKind; 2] = [NoteKind::Private, NoteKind::Published];

pub(in crate::features::feed) fn category_slide(old: Category, new: Category) -> Option<f32> {
    let (old_index, new_index) = match (old, new) {
        (Category::Pgc(a, old_status), Category::Pgc(b, new_status))
            if a == b && old_status != new_status =>
        {
            (
                FollowStatus::FOLLOWING
                    .iter()
                    .position(|status| *status == old_status)?,
                FollowStatus::FOLLOWING
                    .iter()
                    .position(|status| *status == new_status)?,
            )
        }
        (Category::Notes(old_kind), Category::Notes(new_kind)) if old_kind != new_kind => (
            NOTE_KINDS.iter().position(|kind| *kind == old_kind)?,
            NOTE_KINDS.iter().position(|kind| *kind == new_kind)?,
        ),
        _ => return None,
    };
    let delta = crate::kit::transition::ordered(&old_index, &new_index);
    (delta != 0.).then_some(delta)
}

pub(in crate::features::feed) fn active(ctx: UiContext, route: &Browse) -> bool {
    !ctx.is_tv() && matches!(route, Browse::Library(q, _) if q.favorites())
}

pub(in crate::features::feed) fn width(ctx: UiContext) -> f32 {
    let available = ctx.content_width() - ctx.rail_width();
    ui_nsh_widgets::favorites::sidebar_width(available)
}

pub(in crate::features::feed) fn pane_width(ctx: UiContext) -> f32 {
    if ctx.is_tablet() { width(ctx) } else { 0. }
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
    folder_load: LoadPhase,
    subscriptions_tail: TailState<NonZeroU32>,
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
    unsubscribed: Signal<HashSet<SubscriptionId>>,
    resubscribed: Signal<HashSet<SubscriptionId>>,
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
                    if d.folder_load.is_failed() {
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
                if d.account.is_some() && !d.subscriptions_tail.has_more() {
                    heading.count = Some(d.subscriptions.len() as u64);
                }
                rows.push(heading);
                if groups[1] {
                    rows.extend_from_slice(&d.subscriptions);
                    match &d.subscriptions_tail {
                        TailState::LoadingMore(_) => {
                            rows.push(Entry::new(Row::Status, "正在加载…"));
                        }
                        TailState::LoadMoreFailed { .. } => {
                            rows.push(Entry::new(Row::More, "加载失败，重试"));
                        }
                        TailState::Ready(_) | TailState::Paused(_) => {
                            rows.push(Entry::new(Row::More, "加载更多"));
                        }
                        TailState::Exhausted => {
                            if d.subscriptions.is_empty() {
                                rows.push(Entry::new(Row::Status, "暂无订阅"));
                            }
                        }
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
            unsubscribed: signal(HashSet::new()),
            resubscribed: signal(HashSet::new()),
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
        self.unsubscribed.set(HashSet::new());
        self.resubscribed.set(HashSet::new());
        self.changed();
    }

    pub(in crate::features::feed) fn load(self, b: Browser, refresh: bool) {
        let root = b.route.get_untracked() == section(2);
        if !root && !refresh && self.data.with(|d| d.account.is_some()) {
            return;
        }
        if root {
            b.request.cancel();
            b.load.set(FeedLoad::Loading {
                mode: Load::Refresh,
                refreshing: false,
            });
        }
        self.data.with(|d| d.folder_load = LoadPhase::Loading);
        let epoch = b.shell.identity_epoch.get_untracked();
        let mode = if refresh {
            app_core::snapshots::SnapshotLoad::Refresh
        } else {
            app_core::snapshots::SnapshotLoad::Open
        };
        let client = b.shell.client.get();
        let apply = move |uid: NonZeroU64, folders: Vec<Folder>, open_default: bool| {
            let default = default_folder(&folders).map(|f| (f.id, f.title.clone()));
            self.data.with(|d| {
                d.account = Some(uid);
                d.default = default.as_ref().map(|(id, _)| *id);
                d.folder_load = LoadPhase::Idle;
                d.folders = folders;
                if refresh || d.subscriptions.is_empty() {
                    d.subscriptions_tail = TailState::Ready(NonZeroU32::MIN);
                }
            });
            self.changed();
            if self
                .data
                .with(|d| d.subscriptions_tail == TailState::Ready(NonZeroU32::MIN))
            {
                self.more(b);
            }
            if open_default {
                b.load.set(FeedLoad::Idle);
                if let Some((id, name)) = default {
                    b.route.set(Browse::Library(
                        Query::Collection(Collection::new(uid, SubscriptionId::Folder(id))),
                        name,
                    ));
                    b.fetch(Load::Open);
                }
            }
        };
        self.folders.start(async move {
            let result = library::open_directory(&client, mode).await;
            if epoch != b.shell.identity_epoch.get_untracked() {
                return;
            }
            let opening = b.route.get_untracked() == section(2);
            let (uid, folders, stale) = match result {
                Ok(data) => data,
                Err(error) => {
                    log::warn!("favorite directory: {}", error.diagnostic());
                    if error.needs_sign_in() {
                        self.clear();
                    }
                    self.data.with(|d| d.folder_load = LoadPhase::Failed);
                    self.changed();
                    if opening {
                        b.load.set(FeedLoad::Failed {
                            mode: Load::Refresh,
                            message: describe(&error),
                            needs_sign_in: error.needs_sign_in(),
                        });
                    }
                    return;
                }
            };
            apply(uid, folders, opening);
            if stale
                && let Ok((fresh_uid, fresh_folders, _)) = client
                    .read(Priority::Background, |app| {
                        library::directory_with_mode(
                            app,
                            app_core::snapshots::SnapshotLoad::Refresh,
                        )
                    })
                    .await
                && epoch == b.shell.identity_epoch.get_untracked()
                && fresh_uid == uid
            {
                apply(fresh_uid, fresh_folders, false);
            }
        });
    }

    fn more(self, b: Browser) {
        let Some((uid, page)) = self.data.with(|d| {
            let uid = d.account?;
            let page = d.subscriptions_tail.begin_append()?;
            Some((uid, page))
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
                            let next = page.checked_add(1).filter(|_| {
                                data.has_more
                                    && d.subscriptions.len() > before
                                    && d.subscriptions.len() < MAX_CARDS
                            });
                            d.subscriptions_tail.finish_append(next, false);
                        }
                        Err(error) => {
                            log::warn!("favorite subscriptions: {}", error.diagnostic());
                            d.subscriptions_tail.fail_append(describe(&error));
                        }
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
        if b.sheet.get_untracked() == Some(Sheet::FavoriteDirectory) {
            b.sheet.set(None);
        }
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
        if b.shell.policy_untracked().is_phone() {
            if self.selecting.get_untracked() {
                return matches!((current, key), (Focus::Filter(_), "up"));
            }
            let searching = b
                .route
                .with_untracked(|r| keyword(r).is_some_and(|q| !q.is_empty()));
            let focus = match (current, key) {
                (Focus::Tool(DIRECTORY_TOOL), "right") => Focus::Filter(0),
                (Focus::Tool(BACK_TOOL), "right") if searching => Focus::Filter(0),
                (Focus::Filter(0), "left" | "up") if !searching => Focus::Tool(DIRECTORY_TOOL),
                (Focus::Filter(0), "left" | "up") if !b.phone_library_root_untracked() => {
                    Focus::Tool(BACK_TOOL)
                }
                _ => return false,
            };
            b.focus.set(focus);
            return true;
        }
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
                            let row = ui_nsh_widgets::favorites::DirectoryRow {
                                title: entry.name,
                                count: entry.count,
                                expanded: group,
                                selected: active,
                                enabled: entry.row != Row::Status,
                            }
                            .render(ctx, 38., focused, move || {
                                b.shell.note_touch_input();
                                self.choose(b, index);
                            })
                            .bind_test_id(move || format!("favorites-entry-{index}"));
                            if entry.row == Row::Group(0) && self.data.with(|d| d.account.is_some())
                            {
                                Some(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .child(row.min_w_0().flex_1())
                                        .child(when(
                                            move || self.can_sort_folders(),
                                            move || {
                                                crate::kit::controls::sized_icon_button(
                                                    ctx,
                                                    MOVE_UP,
                                                    "排序收藏夹",
                                                    34.,
                                                    || false,
                                                    || false,
                                                    move || {
                                                        b.shell.note_touch_input();
                                                        b.sheet
                                                            .set(Some(Sheet::FavoriteFolderOrder));
                                                    },
                                                )
                                                .test_id("sort-folders")
                                            },
                                        ))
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
                .scrollable(move || !b.covered())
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

    pub(in crate::features::feed) fn phone_title(self, b: Browser) -> String {
        self.revision.get();
        let route = b.route.get();
        let Browse::Library(ref query, ref name) = route else {
            return "收藏与订阅".into();
        };
        match query {
            Query::Collection(c) => {
                if c.search_all.is_some() {
                    return "全部收藏".into();
                }
                self.data.with(|d| {
                    if let Some(folder) = d
                        .folders
                        .iter()
                        .find(|f| SubscriptionId::Folder(f.id) == c.id)
                    {
                        return folder.title.clone();
                    }
                    if let Some(item) = d
                        .subscriptions
                        .iter()
                        .find(|item| item.row == Row::Collection(c.id))
                    {
                        return item.name.clone();
                    }
                    if name.is_empty() {
                        query.label().to_owned()
                    } else {
                        name.clone()
                    }
                })
            }
            Query::Category(_) => query.label().to_owned(),
            Query::Favorites { .. } => {
                if name.is_empty() {
                    "收藏与订阅".into()
                } else {
                    name.clone()
                }
            }
            _ => query.label().to_owned(),
        }
    }

    pub(in crate::features::feed) fn sheet(self, b: Browser) -> View {
        use crate::kit::sheet::{SheetConfig, adaptive_sheet};
        let ctx = b.shell.ui_ctx;
        let close = move || b.sheet.set(None);
        let initial = self.rows.with_untracked(|rows| {
            let route = b.route.get_untracked();
            rows.iter().position(|r| r.selected(&route)).unwrap_or(0)
        });
        let focus = signal(initial);
        let sheet_list = element_ref();
        let reveal = Task::new();
        reveal.start(async move {
            next_frame().await;
            sheet_list.scroll_to_index(
                focus.get_untracked() as u32,
                Percentage(0.4),
                px(0.),
                false,
            );
        });
        on_back_press(move || {
            close();
            true
        });
        b.shell.on_key(move |key| {
            b.shell.note_key_event(key);
            let rows = self.rows.get_untracked();
            let current = focus.get_untracked();
            match key {
                "back" | "left" => close(),
                "ok" => self.choose(b, current),
                "down" | "tab" => {
                    if let Some(next) =
                        (current + 1..rows.len()).find(|&j| rows[j].row != Row::Status)
                    {
                        focus.set(next);
                        sheet_list.scroll_to_index(next as u32, Percentage(0.4), px(0.), false);
                    }
                }
                "up" | "shiftTab" => {
                    if let Some(prev) = (0..current.min(rows.len()))
                        .rev()
                        .find(|&j| rows[j].row != Row::Status)
                    {
                        focus.set(prev);
                        sheet_list.scroll_to_index(prev as u32, Percentage(0.4), px(0.), false);
                    }
                }
                _ => {}
            }
        });
        let body = list(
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
                    let focused = move || b.shell.keys.get() && focus.get() == index;
                    let height = ctx.get().sheet_row_height();
                    let row = ui_nsh_widgets::favorites::DirectoryRow {
                        title: entry.name,
                        count: entry.count,
                        expanded: group,
                        selected: active,
                        enabled: entry.row != Row::Status,
                    }
                    .render(ctx, height, focused, move || {
                        b.shell.note_touch_input();
                        self.choose(b, index);
                    })
                    .bind_test_id(move || format!("favorites-entry-{index}"));
                    if entry.row == Row::Group(0) && self.data.with(|d| d.account.is_some()) {
                        Some(
                            view()
                                .flex_row()
                                .items_center()
                                .child(row.min_w_0().flex_1())
                                .child(when(
                                    move || self.can_sort_folders(),
                                    move || {
                                        crate::kit::controls::sized_icon_button(
                                            ctx,
                                            MOVE_UP,
                                            "排序收藏夹",
                                            36.,
                                            || false,
                                            || false,
                                            move || {
                                                b.shell.note_touch_input();
                                                b.sheet.set(Some(Sheet::FavoriteFolderOrder));
                                            },
                                        )
                                        .test_id("sort-folders")
                                    },
                                ))
                                .child(
                                    crate::kit::controls::sized_icon_button(
                                        ctx,
                                        PLUS,
                                        "新建收藏夹",
                                        36.,
                                        || false,
                                        || false,
                                        move || {
                                            b.shell.note_touch_input();
                                            b.sheet.set(Some(Sheet::FavoriteFolder(None)));
                                        },
                                    )
                                    .test_id("new-folder"),
                                ),
                        )
                    } else if let Row::Collection(id) = entry.row {
                        Some(
                            view()
                                .flex_row()
                                .items_center()
                                .child(row.min_w_0().flex_1())
                                .child(
                                    crate::kit::navigation::toolbar_button(
                                        ctx,
                                        MORE,
                                        "收藏夹操作",
                                        || false,
                                        || false,
                                        move || {
                                            b.shell.note_touch_input();
                                            b.sheet.set(Some(Sheet::FavoriteFolderActions(id)));
                                        },
                                    )
                                    .bind_test_id(move || format!("favorite-actions-{index}")),
                                ),
                        )
                    } else {
                        Some(row)
                    }
                }))
            },
        )
        .element_ref(&sheet_list)
        .flex_1()
        .content_padding_x(px(8.))
        .content_padding_y(px(8.))
        .estimated_item_size(move || px(ctx.get().sheet_row_height()));
        adaptive_sheet(
            ctx,
            SheetConfig::new("favorites-directory", "收藏与订阅"),
            close,
            body,
        )
    }
}

#[derive(Clone, Copy)]
enum Control {
    Directory,
    Search,
    Clear,
    Scope,
    Order,
    Play,
    Layout,
    Manage,
    Reorder(NonZeroU64),
    All,
    Batch,
    Done,
    Edit(NonZeroU64),
    Subscribe(SubscriptionId),
    FolderActions(SubscriptionId),
    Category(Category, &'static str),
}

const PHONE_BATCH: [Control; 3] = [Control::Done, Control::All, Control::Batch];

impl Directory {
    fn can_sort_resources(self, b: Browser, id: NonZeroU64) -> bool {
        !b.load.with(FeedLoad::is_refreshing)
            && (b.count.get() >= 2
                || self.data.with(|d| {
                    d.folders
                        .iter()
                        .find(|f| f.id == id)
                        .is_some_and(|f| f.media_count >= 2)
                }))
    }

    fn owned_folder(self, c: &Collection) -> Option<NonZeroU64> {
        self.revision.get();
        match c.id {
            SubscriptionId::Folder(id)
                if c.search_all.is_none()
                    && self.data.with(|d| d.folders.iter().any(|f| f.id == id)) =>
            {
                Some(id)
            }
            _ => None,
        }
    }

    fn can_manage(self, b: Browser, c: &Collection) -> bool {
        b.revision.get();
        !b.load.with(FeedLoad::is_refreshing)
            && c.search_all.is_none()
            && !c.season()
            && b.rows.with(|r| !r.favorite_ids.is_empty())
    }

    fn phone_controls(self, b: Browser, route: &Browse) -> Vec<Control> {
        if b.load.with(FeedLoad::needs_sign_in) {
            return vec![];
        }
        if self.selecting.get() {
            return PHONE_BATCH.to_vec();
        }
        let mut controls = vec![];
        match route {
            Browse::Library(Query::Collection(c), _) => {
                if c.keyword.is_empty() {
                    let ctx = b.shell.policy();
                    let available = ctx.content_width()
                        - if b.geometry.get().bottom {
                            0.
                        } else {
                            ctx.rail_width()
                        }
                        - if b.phone_library_root() {
                            0.
                        } else {
                            ctx.top_bar_height()
                        };
                    if available >= 320.
                        && let Some(id) = self.owned_folder(c)
                    {
                        controls.push(Control::Edit(id));
                    }
                    controls.push(Control::Search);
                } else {
                    controls.extend([Control::Search, Control::Clear]);
                    self.revision.get();
                    if self.data.with(|d| d.default.is_some()) {
                        controls.push(Control::Scope);
                    }
                }
                controls.push(Control::Order);
                if self.can_manage(b, c) {
                    controls.push(Control::Manage);
                }
                controls.push(Control::Layout);
            }
            Browse::Library(Query::Favorites { keyword, .. }, _) => {
                controls.push(Control::Search);
                if !keyword.is_empty() {
                    controls.push(Control::Clear);
                }
            }
            Browse::Library(Query::Category(Category::Pgc(kind, _)), _) => {
                controls.extend(
                    FollowStatus::FOLLOWING.map(|status| {
                        Control::Category(Category::Pgc(*kind, status), status.label())
                    }),
                );
                controls.push(Control::Layout);
            }
            Browse::Library(Query::Category(Category::Notes(_)), _) => {
                controls.extend([
                    Control::Category(Category::Notes(NoteKind::Private), "未发布笔记"),
                    Control::Category(Category::Notes(NoteKind::Published), "公开笔记"),
                ]);
                controls.push(Control::Layout);
            }
            Browse::Library(Query::Category(_), _) => {
                controls.push(Control::Layout);
            }
            _ => {}
        }
        controls
    }

    fn controls(self, b: Browser, route: &Browse) -> Vec<Control> {
        if b.shell.policy().is_phone() {
            return self.phone_controls(b, route);
        }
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
                if self.can_manage(b, c) {
                    controls.push(Control::Manage);
                }
                if let Some(id) = self.owned_folder(c) {
                    if self.can_sort_resources(b, id) {
                        controls.push(Control::Reorder(id));
                    }
                    controls.push(Control::Edit(id));
                    controls.push(Control::FolderActions(SubscriptionId::Folder(id)));
                } else if c.search_all.is_none() && self.data.with(|d| d.account.is_some()) {
                    controls.push(Control::Subscribe(c.id));
                    controls.push(Control::FolderActions(c.id));
                }
            }
            Browse::Library(Query::Category(Category::Pgc(kind, _)), _) => {
                controls.extend(
                    FollowStatus::FOLLOWING.map(|status| {
                        Control::Category(Category::Pgc(*kind, status), status.label())
                    }),
                );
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

    pub(in crate::features::feed) fn swipe(self, b: Browser, route: &Browse, swipe: Swipe) {
        if self.selecting.get_untracked() {
            return;
        }
        let Browse::Library(Query::Category(category), name) = route else {
            return;
        };
        let next = match *category {
            Category::Pgc(kind, status) => swipe
                .index(&FollowStatus::FOLLOWING, status)
                .map(|index| Category::Pgc(kind, FollowStatus::FOLLOWING[index])),
            Category::Notes(kind) => swipe
                .index(&NOTE_KINDS, kind)
                .map(|index| Category::Notes(NOTE_KINDS[index])),
            _ => None,
        };
        if let Some(tab) = next {
            b.go(Browse::Library(Query::Category(tab), name.clone()));
        }
    }

    pub(super) fn range(self, b: Browser, route: &Browse) -> Option<(usize, usize)> {
        let controls = untracked(|| self.controls(b, route));
        if controls.is_empty() {
            return None;
        }
        let selected = controls.iter().position(|ctrl| {
            matches!((ctrl, route), (Control::Category(a, _), Browse::Library(Query::Category(b), _)) if a == b)
        });
        Some((selected.unwrap_or(0), controls.len() - 1))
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
            Control::Clear => b.go(with_keyword(Browse::Library(query, name), "")),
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
            Control::Order => b.sheet.set(Some(Sheet::Library(Mode::Auto))),
            Control::Manage => {
                self.selecting.set(true);
                b.focus.set(Focus::Filter(0));
            }
            Control::Reorder(id) => b.sheet.set(Some(Sheet::FavoriteResourceOrder(id))),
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
            Control::Subscribe(id) => self.toggle_subscription(b, id, name),
            Control::FolderActions(id) => b.sheet.set(Some(Sheet::FavoriteFolderActions(id))),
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
                                ui_nsh_widgets::favorites::heading(
                                    title.clone(),
                                    count.filter(|_| available >= 640.),
                                )
                                .max_w(px(((available - 530.) * 0.7).clamp(104., 300.))),
                            )
                            .child(view().flex_1());
                    }
                    line = match action {
                        Control::Directory | Control::Clear => line,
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
                            crate::kit::controls::button(
                                ctx,
                                None,
                                if all {
                                    "全部收藏夹"
                                } else if matches!(query, Query::Collection(c) if c.season()) {
                                    "此合集"
                                } else {
                                    "此收藏夹"
                                },
                                crate::kit::controls::ButtonVariant::Quiet,
                                focused,
                                move || all,
                                || true,
                                press,
                            )
                            .test_id("favorites-scope")
                            .px(px(8.))
                            .gap(px(4.))
                            .child(icon(CHEVRON_DOWN, 13., move || {
                                if all {
                                    tokens::ACCENT.rgba()
                                } else {
                                    tokens::MUTED.rgba()
                                }
                            }))
                            .tooltip(crate::kit::controls::icon_hint("切换当前范围与全部收藏夹")),
                        ),
                        Control::Order => line.child(button(&order, "favorite-order").child(icon(
                            CHEVRON_DOWN,
                            13.,
                            || tokens::MUTED.rgba(),
                        ))),
                        Control::Play => line.child(playlist::button(b, index)),
                        Control::Manage => line.child(button("批量管理", "favorite-manage")),
                        Control::Reorder(_) => line.child(button("手动排序", "favorite-reorder")),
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
                        Control::Subscribe(id) => {
                            let subscribed = self.is_subscribed(id);
                            line.child(
                                button(
                                    if subscribed { "已订阅" } else { "订阅" },
                                    "favorite-subscribe",
                                )
                                .tooltip(
                                    crate::kit::controls::icon_hint(if subscribed {
                                        "取消订阅"
                                    } else {
                                        "订阅此收藏夹或合集"
                                    }),
                                ),
                            )
                        }
                        Control::FolderActions(_) => line.child(
                            crate::kit::controls::sized_icon_button(
                                ctx,
                                MORE,
                                "收藏夹操作",
                                36.,
                                focused,
                                || false,
                                press,
                            )
                            .test_id("favorite-folder-actions"),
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
                        Control::Category(value, label) => {
                            let active = *query == Query::Category(value);
                            line.child(crate::kit::controls::FilterStrip::chip(
                                ctx,
                                crate::kit::controls::FilterItem::new(label)
                                    .with_test_id(format!("favorites-filter-{index}")),
                                AccessibilityRole::Tab,
                                move || active,
                                focused,
                                press,
                            ))
                        }
                    }
                }
                Some(line)
            }),
        )
        .test_id("favorites-toolbar")
    }

    pub(in crate::features::feed) fn phone_actions(self, b: Browser) -> impl IntoElement {
        let ctx = b.shell.ui_ctx;
        dynamic(move || {
            let route = b.route.get();
            let Browse::Library(ref query, _) = route else {
                return None;
            };
            let controls = self.phone_controls(b, &route);
            let keyword = query.keyword();
            let mut line = view().flex_row().items_center().flex_grow(1.).min_w_0();
            if keyword.is_empty() && !self.selecting.get() {
                line = line.flex_shrink(0.);
            }
            for (index, action) in controls.into_iter().enumerate() {
                let focused = move || b.focused(Focus::Filter(index));
                let press = move || {
                    b.shell.note_touch_input();
                    self.activate(b, index);
                };
                let button = |glyph, label, id: &'static str| {
                    crate::kit::navigation::toolbar_button(
                        ctx,
                        glyph,
                        label,
                        focused,
                        || false,
                        press,
                    )
                    .test_id(id)
                };
                line = match action {
                    Control::Edit(_) => line.child(button(EDIT, "编辑收藏夹", "edit-folder")),
                    Control::Search if keyword.is_empty() => line
                        .child(view().flex_1())
                        .child(button(SEARCH, "搜索收藏夹", "favorites-search")),
                    Control::Search => line.child(
                        crate::kit::controls::pill_button(
                            ctx,
                            Some(SEARCH),
                            keyword.to_owned(),
                            focused,
                            || false,
                            press,
                        )
                        .px(px(4.))
                        .flex_1()
                        .min_w_0()
                        .test_id("favorites-search"),
                    ),
                    Control::Clear => line.child(button(CLOSE, "清除搜索", "favorites-clear")),
                    Control::Scope => {
                        let all = matches!(query, Query::Collection(c) if c.search_all.is_some());
                        let label = if all {
                            "全部收藏夹"
                        } else if matches!(query, Query::Collection(c) if c.season()) {
                            "此合集"
                        } else {
                            "此收藏夹"
                        };
                        line.child(
                            crate::kit::controls::button(
                                ctx,
                                None,
                                label,
                                crate::kit::controls::ButtonVariant::Quiet,
                                focused,
                                move || all,
                                || true,
                                press,
                            )
                            .test_id("favorites-scope")
                            .px(px(6.))
                            .gap(px(2.))
                            .child(icon(
                                CHEVRON_DOWN,
                                13.,
                                move || {
                                    if all {
                                        tokens::ACCENT.rgba()
                                    } else {
                                        tokens::MUTED.rgba()
                                    }
                                },
                            )),
                        )
                    }
                    Control::Order => line.child(button(REVERSE, "排序", "favorite-order")),
                    Control::Manage => line.child(button(CHECKBOX, "批量管理", "favorite-manage")),
                    Control::Layout => {
                        if matches!(query, Query::Category(_)) {
                            line = line.child(view().flex_1());
                        }
                        let (glyph, label) = if self.list_mode.get() {
                            (VIEW_GRID, "网格视图")
                        } else {
                            (LIST, "列表视图")
                        };
                        line.child(button(glyph, label, "favorites-layout"))
                    }
                    Control::Done => line
                        .child(
                            crate::kit::controls::pill_button(
                                ctx,
                                None,
                                "取消",
                                focused,
                                || false,
                                press,
                            )
                            .test_id("favorite-done"),
                        )
                        .child(
                            view().flex_1().items_center().child(
                                text(move || format!("已选 {}", self.selected.with(|s| s.len())))
                                    .text_color(tokens::INK)
                                    .font_weight(tokens::TITLE_WEIGHT),
                            ),
                        ),
                    Control::All => line.child(
                        crate::kit::controls::pill_button(
                            ctx,
                            None,
                            move || {
                                if self.all_selected(b) {
                                    "取消全选"
                                } else {
                                    "全选已加载"
                                }
                            },
                            focused,
                            || false,
                            press,
                        )
                        .test_id("favorite-select-all"),
                    ),
                    _ => line,
                };
            }
            Some(line)
        })
    }

    pub(in crate::features::feed) fn phone_batch(self, b: Browser) -> View {
        let selected = move || self.selected.with(|s| !s.is_empty());
        let index = PHONE_BATCH.len() - 1;
        view().flex_none().items_center().py(px(4.)).child(
            crate::kit::controls::pill_button(
                b.shell.ui_ctx,
                None,
                "管理所选",
                move || b.focused(Focus::Filter(index)),
                || false,
                move || {
                    b.shell.note_touch_input();
                    self.activate(b, index);
                },
            )
            .disabled(move || !selected())
            .opacity(move || if selected() { 1. } else { 0.45_f32 })
            .test_id("favorite-batch"),
        )
    }

    pub(in crate::features::feed) fn phone_categories(self, b: Browser) -> impl IntoElement {
        let bar = crate::kit::navigation::SectionBar::new(b.shell);
        let ctx = b.shell.ui_ctx;
        dynamic(move || {
            let route = b.route.get();
            let Browse::Library(Query::Category(category), _) = &route else {
                return None;
            };
            let controls = self.phone_controls(b, &route);
            let mut line = bar.line().gap(px(4.));
            if !matches!(controls.first(), Some(Control::Category(..))) {
                return None;
            }
            for (index, action) in controls.into_iter().enumerate() {
                if let Control::Category(value, label) = action {
                    let active = *category == value;
                    line = line.child(crate::kit::controls::FilterStrip::chip(
                        ctx,
                        crate::kit::controls::FilterItem::new(label)
                            .with_test_id(format!("favorites-filter-{index}")),
                        AccessibilityRole::Tab,
                        move || active,
                        move || b.focused(Focus::Filter(index)),
                        move || {
                            b.shell.note_touch_input();
                            self.activate(b, index);
                        },
                    ));
                }
            }
            Some(
                view()
                    .flex_none()
                    .pl(move || px(b.left_inset()))
                    .child(bar.view(|| 8., line)),
            )
        })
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
        let directory = self.b.favorites;
        if self.b.shell.family == UiFamily::Phone
            && let Some(id) = directory.owned_folder(&c)
            && directory.can_sort_resources(self.b, id)
        {
            rows.push((
                Choice::new("手动排序", "调整收藏夹内的顺序", false).icon(MOVE_UP),
                Action::Reorder(id),
            ));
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
                data.folders.push(Folder {
                    id: NonZeroU64::new(3).unwrap(),
                    title: "音乐收藏夹".into(),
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
                            viewed_at: None,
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
            crate::host::on_event(crate::host::KEY, move |e| {
                if b.sheet.get_untracked().is_none() {
                    b.key(e.as_str().unwrap())
                }
            });
            view()
                .size_full()
                .child(match shell.family {
                    UiFamily::Phone => b.phone_workspace(),
                    UiFamily::LargeScreen => b.large_workspace(),
                })
                .child(dynamic(move || match b.sheet.get()? {
                    Sheet::FavoriteDirectory => Some(untracked(|| b.favorites.sheet(b))),
                    Sheet::FavoriteFolder(id) => Some(untracked(|| b.favorites.editor(b, id))),
                    Sheet::Library(mode) => Some(untracked(|| super::super::page(b, mode))),
                    Sheet::FavoriteFolderActions(id) => {
                        Some(untracked(|| b.favorites.folder_actions(b, id)))
                    }
                    Sheet::FavoriteShare(id) => Some(untracked(|| b.favorites.share_sheet(b, id))),
                    Sheet::FavoriteDeleteConfirm(id) => {
                        Some(untracked(|| b.favorites.delete_confirm(b, id)))
                    }
                    Sheet::FavoriteFolderOrder => {
                        Some(untracked(|| b.favorites.folder_order_sheet(b)))
                    }
                    Sheet::FavoriteResourceOrder(id) => {
                        Some(untracked(|| b.favorites.resource_order_sheet(b, id)))
                    }
                    Sheet::FavoriteBatch => Some(untracked(|| b.favorites.batch(b))),
                    _ => None,
                }))
        })
    }

    #[test]
    fn tablet_directory_reflows_and_keeps_selection_and_content() -> Result<(), String> {
        let private = crate::fixture_root();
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
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        cfg.host.send("giligili.environment",json!({"tv":false,"smallest_width_dp":800,"secure_storage":false,"offline_replay":true,
            "files":private.files(), "cache":private.cache()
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
        for (title, steps) in [("复制到", 0), ("移动到", 1)] {
            for _ in 0..steps {
                ui.send_host_event("giligili.key", json!("down"))?;
            }
            ui.send_host_event("giligili.key", json!("ok"))?;
            ui.wait_for(&format!("text:{title}"))?;
            assert!(ui.shows("目标收藏夹"));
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
        ui.press("id:favorites-entry-4")?;
        ui.wait_for("text:测试合集")?;
        assert!(
            !ui.screen()
                .accessibility_state("id:favorites-entry-5")?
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
        ui.press("id:favorites-entry-5")?;
        ui.wait_for("text:倒序")?;
        assert!(
            ui.screen()
                .accessibility_state("id:favorites-entry-5")?
                .selected
        );
        ui.press("id:favorites-entry-7")?;
        ui.wait_for("text:在看")?;
        assert!(ui.shows("想看") && ui.shows("看过"));
        assert!(ui.screen().id("id:favorites-search").is_err());
        Ok(())
    }

    #[component]
    fn PhoneFavoritesPage() -> impl IntoElement {
        crate::with_shell(|shell| {
            let b = browser(shell);
            let uid = NonZeroU64::MIN;
            let default_id = SubscriptionId::Folder(uid);
            b.favorites.data.with(|data| {
                data.account = Some(uid);
                data.default = Some(uid);
                data.folders.push(Folder {
                    id: uid,
                    owner: Some(uid),
                    title: "默认收藏夹".into(),
                    media_count: 12,
                    intro: "我的默认简介".into(),
                    cover: None,
                    contains_video: false,
                    subscribed: None,
                    default_folder: true,
                    public: true,
                });
                data.folders.push(Folder {
                    id: NonZeroU64::new(2).unwrap(),
                    title: "稍后精看".into(),
                    default_folder: false,
                    ..data.folders[0].clone()
                });
                data.subscriptions.push(Entry {
                    row: Row::Collection(SubscriptionId::Season(NonZeroU64::new(77).unwrap())),
                    name: "订阅合集A".into(),
                    count: Some(8),
                });
                data.subscriptions.push(Entry {
                    row: Row::Status,
                    name: "已失效".into(),
                    count: None,
                });
                data.subscriptions_tail = TailState::Exhausted;
            });
            b.favorites.changed();
            b.route.set(Browse::Library(
                Query::Collection(Collection::new(uid, default_id)),
                "默认收藏夹".into(),
            ));
            let load_cards = move |route: &Browse| match route {
                Browse::Library(Query::Collection(c), _) if c.keyword == "empty" => {
                    b.display(
                        catalog::Page {
                            items: vec![],
                            next: None,
                        }
                        .into(),
                        Load::Open,
                    );
                }
                Browse::Library(Query::Category(Category::Notes(NoteKind::Private)), _) => {
                    b.display(
                        catalog::Page {
                            items: vec![Card {
                                target: Target::Note(NonZeroU64::new(501).unwrap()),
                                title: "我的私密笔记".into(),
                                owner: "这是笔记的正文摘要内容".into(),
                                owner_id: None,
                                duration: None,
                                cover: None,
                                views: None,
                                document: None,
                                post: None,
                                published: None,
                                viewed_at: None,
                                history_key: None,
                                danmaku: None,
                                progress: None,
                                badge: None,
                            }],
                            next: None,
                        }
                        .into(),
                        Load::Open,
                    );
                }
                _ => {
                    b.display(
                        catalog::Page {
                            items: (1..=4)
                                .map(|n| Card {
                                    target: Target::Online(app_core::links::VideoLink {
                                        id: app_core::links::VideoId::Av(
                                            NonZeroU64::new(n).unwrap(),
                                        ),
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
                                    viewed_at: None,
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
                }
            };
            effect(move || {
                let route = b.route.get();
                b.request.cancel();
                b.load.set(FeedLoad::Idle);
                load_cards(&route);
            });
            crate::host::on_event(crate::host::KEY, move |e| {
                if b.sheet.get_untracked().is_none() {
                    b.key(e.as_str().unwrap())
                }
            });
            on_host_event("test.cmd", move |value| match value.as_str() {
                Some("check-queue") => {
                    let detail::DetailRoute::Open { target, queue, .. } =
                        b.detail.route.get_untracked()
                    else {
                        unreachable!()
                    };
                    let queue = queue.borrow();
                    let queue = queue.as_ref().unwrap();
                    assert_eq!(target.key(), "av2/1");
                    assert_eq!(queue.target(), target);
                    assert_eq!(queue.list().entries().len(), 4);
                    assert!(queue.advance_by_default());
                }
                Some("assert-covered") => {
                    assert!(b.covered(), "expected favorites grid to be scroll-locked");
                }
                Some("assert-uncovered") => {
                    assert!(
                        !b.covered(),
                        "expected favorites grid to be scrollable when no sheet is open"
                    );
                }
                _ => {}
            });
            view()
                .size_full()
                .child(b.phone_workspace())
                .child(dynamic(move || match b.sheet.get()? {
                    Sheet::FavoriteDirectory => Some(untracked(|| b.favorites.sheet(b))),
                    Sheet::FavoriteFolder(id) => Some(untracked(|| b.favorites.editor(b, id))),
                    Sheet::FavoriteNote(index) => Some(untracked(|| note(b, index))),
                    Sheet::FavoriteBatch => Some(untracked(|| b.favorites.batch(b))),
                    Sheet::Library(mode) => Some(untracked(|| super::super::page(b, mode))),
                    Sheet::Find => Some(untracked(|| b.find())),
                    _ => None,
                }))
        })
    }

    #[test]
    fn phone_favorites_supports_directory_search_categories_editor_ime_and_rotation()
    -> Result<(), String> {
        let private = crate::fixture_root();
        let root = windowed_root::<PhoneFavoritesPage>()
            .app_id("io.github.giligili.phone.favorites")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs","test.cmd"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(390.),
            height: px(760.),
        };
        cfg.environment.safe_area = Edges {
            top: px(24.),
            right: px(0.),
            bottom: px(16.),
            left: px(0.),
        };
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        cfg.host
            .send(
                "giligili.environment",
                json!({
                    "tv": false,
                    "smallest_width_dp": 390,
                    "secure_storage": true,
                    "offline_replay": true,
                    "files": private.files(),
                    "cache": private.cache()
                }),
            )
            .unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render()?;

        ui.wait_for("id:favorites-toggle")?;
        assert!(ui.screen().id("id:library-sections").is_err());
        assert!(ui.shows("默认收藏夹"));
        assert!(ui.screen().id("id:play-list").is_err());
        let toolbar = ui
            .screen()
            .layout("id:favorites-toolbar")?
            .ok_or("toolbar")?
            .bounds;
        let mut right = toolbar.origin.x.0;
        for id in [
            "id:browse-back",
            "id:favorites-toggle",
            "id:edit-folder",
            "id:favorites-search",
            "id:favorite-order",
            "id:favorite-manage",
            "id:favorites-layout",
        ] {
            let cell = ui.screen().layout(id)?.ok_or(id)?;
            assert!(
                cell.bounds.origin.x.0 >= right && cell.bounds.size.width.0 > 0.,
                "{id}"
            );
            right = cell.bounds.origin.x.0 + cell.bounds.size.width.0;
            assert!(
                cell.bounds.origin.y.0 >= toolbar.origin.y.0
                    && cell.bounds.origin.y.0 + cell.bounds.size.height.0
                        <= toolbar.origin.y.0 + toolbar.size.height.0,
                "{id}"
            );
            assert!(!cell.hidden && !cell.clipped, "{id}");
        }

        ui.press("id:favorite-manage")?;
        ui.wait_for("id:favorite-select-0")?;
        ui.press("id:favorite-select-0")?;
        ui.wait_for("text:已选 1")?;
        assert!(ui.screen().id("id:favorites-toggle").is_err());
        ui.press("id:favorite-batch")?;
        ui.back()?;
        ui.press("id:favorite-done")?;

        ui.press("id:favorites-toggle")?;
        ui.wait_for("id:favorites-directory")?;
        assert!(ui.shows("收藏与订阅") && ui.shows("我的收藏夹") && ui.shows("订阅合集"));
        assert!(ui.screen().id("id:new-folder").is_ok());
        ui.press("id:favorites-entry-3")?;
        ui.wait_for("text:订阅合集A")?;
        assert!(ui.shows("已失效"));
        assert!(
            ui.screen()
                .accessibility_state("id:favorites-entry-5")?
                .disabled
        );

        ui.set_viewport(Size {
            width: px(820.),
            height: px(390.),
        })?;
        ui.wait_for("text:订阅合集A")?;
        ui.press("id:favorites-entry-4")?;
        ui.wait_for("id:favorite-order")?;
        ui.press("id:favorite-order")?;
        ui.wait_for("text:倒序")?;
        assert!(!ui.shows("手动排序"));
        ui.back()?;
        assert!(ui.screen().id("id:favorites-directory").is_err());
        assert!(ui.shows("订阅合集A"));
        assert!(ui.screen().id("id:edit-folder").is_err());
        assert!(ui.screen().id("id:favorite-manage").is_err());

        let toolbar_bottom = ui
            .screen()
            .layout("id:favorites-toolbar")?
            .ok_or("toolbar")?
            .bounds;
        assert!(toolbar_bottom.origin.y.0 + toolbar_bottom.size.height.0 <= 125.);

        ui.set_viewport(Size {
            width: px(390.),
            height: px(760.),
        })?;
        let toggle_box = ui
            .screen()
            .layout("id:favorites-toggle")?
            .ok_or("favorites-toggle")?
            .bounds;
        assert!(toggle_box.size.height.0 >= 44.);

        ui.press("id:favorites-search")?;
        ui.wait_for("id:search-input")?;
        ui.type_text("id:search-input", "rust")?;
        ui.press("id:search-submit")?;
        ui.wait_for("id:favorites-scope")?;
        let scope_chip = ui
            .screen()
            .layout("id:favorites-scope")?
            .ok_or("favorites-scope")?;
        assert!(!scope_chip.hidden && !scope_chip.clipped);
        assert!(scope_chip.bounds.size.width.0 > 60.);
        let clear_chip = ui
            .screen()
            .layout("id:favorites-clear")?
            .ok_or("favorites-clear")?;
        assert!(!clear_chip.hidden && !clear_chip.clipped);
        assert!(
            !ui.screen()
                .accessibility_state("id:favorites-scope")?
                .selected
        );
        let inactive_scope = ui
            .screen()
            .view_style("id:favorites-scope")?
            .ok_or("inactive favorites-scope style")?;
        assert_eq!(inactive_scope.background_color.unwrap_or(0) & 0xff, 0);
        assert!(ui.shows("rust") && ui.shows("此合集"));
        ui.press("id:favorites-scope")?;
        ui.wait_for("text:全部收藏夹")?;
        assert!(ui.screen().id("id:favorites-heading").is_err());
        assert!(
            ui.screen()
                .accessibility_state("id:favorites-scope")?
                .selected
        );
        let scope_style = ui
            .screen()
            .view_style("id:favorites-scope")?
            .ok_or("favorites-scope style")?;
        assert!((scope_style.corner_radii[0].0 - tokens::radius::SM).abs() < 0.5);
        assert_ne!(scope_style.background_color.unwrap_or(0) & 0xff, 0);
        assert!((scope_style.border_colors[0] & 0xff) < 0xff);

        ui.press("id:favorites-search")?;
        ui.wait_for("id:search-input")?;
        ui.type_text("id:search-input", "empty")?;
        ui.press("id:search-submit")?;
        ui.wait_for("text:没有符合条件的条目")?;
        assert!(ui.shows("查看全部"));
        ui.press("text:查看全部")?;
        ui.wait_for("id:video-card-0")?;
        assert!(ui.screen().id("id:favorites-scope").is_err());

        ui.press("id:favorites-toggle")?;
        ui.wait_for("id:favorites-directory")?;
        ui.press("id:favorites-entry-7")?;
        ui.wait_for("text:在看")?;
        assert!(ui.shows("想看") && ui.shows("看过"));
        let filter_chip = ui
            .screen()
            .layout("id:favorites-filter-0")?
            .ok_or("favorites-filter-0")?;
        assert!(filter_chip.bounds.size.height.0 >= 44.);
        assert!(ui.screen().id("id:favorites-search").is_err());

        ui.press("id:favorites-toggle")?;
        ui.wait_for("id:favorites-directory")?;
        ui.press("id:favorites-entry-10")?;
        ui.wait_for("text:未发布笔记")?;
        assert!(ui.shows("公开笔记"));
        assert!(ui.screen().id("id:favorites-search").is_err());
        ui.wait_for("text:我的私密笔记")?;
        ui.press("id:video-card-0")?;
        ui.wait_for("id:favorite-note")?;
        assert!(ui.shows("这是笔记的正文摘要内容"));
        ui.back()?;
        assert!(ui.screen().id("id:favorite-note").is_err());

        for (entry_idx, label) in [(9, "专栏"), (11, "话题"), (12, "课堂")] {
            ui.press("id:favorites-toggle")?;
            ui.wait_for("id:favorites-directory")?;
            ui.press(&format!("id:favorites-entry-{entry_idx}"))?;
            ui.wait_for(&format!("text:{label}"))?;
            assert!(ui.screen().id("id:favorites-search").is_err());
        }

        ui.send_host_event("test.cmd", json!("assert-uncovered"))?;
        ui.press("id:favorites-toggle")?;
        ui.wait_for("id:new-folder")?;
        ui.send_host_event("test.cmd", json!("assert-covered"))?;
        ui.press("id:new-folder")?;
        ui.wait_for("id:favorite-editor")?;
        ui.send_host_event("test.cmd", json!("assert-covered"))?;
        for input_id in ["id:folder-title", "id:folder-intro"] {
            let style = ui.screen().view_style(input_id)?.ok_or(input_id)?;
            assert!(
                (style.corner_radii[0].0 - tokens::radius::SM).abs() < 0.5,
                "{input_id} radius: {:?}",
                style.corner_radii
            );
        }
        let save_closed = ui
            .screen()
            .layout("id:save-folder")?
            .ok_or("save-folder closed")?
            .bounds;
        let closed_bottom_gap = (760. - 16.) - (save_closed.origin.y.0 + save_closed.size.height.0);
        assert!(
            (14. ..=28.).contains(&closed_bottom_gap),
            "closed_bottom_gap={closed_bottom_gap}"
        );
        assert!(ui.screen().accessibility_state("id:save-folder")?.disabled);
        ui.type_text("id:folder-title", "   ")?;
        assert!(ui.screen().accessibility_state("id:save-folder")?.disabled);
        ui.type_text("id:folder-title", "新建测试夹")?;
        assert!(!ui.screen().accessibility_state("id:save-folder")?.disabled);

        ui.set_environment("open ime", |env| env.keyboard_height = px(280.))?;
        let save = ui
            .screen()
            .layout("id:save-folder")?
            .ok_or("save-folder")?
            .bounds;
        assert!(save.origin.y.0 < save_closed.origin.y.0);
        assert!(save.origin.y.0 + save.size.height.0 <= 760. - 280. + 2.);

        ui.set_viewport(Size {
            width: px(820.),
            height: px(390.),
        })?;
        assert_eq!(
            ui.screen().input_text("id:folder-title")?,
            Some("   新建测试夹")
        );
        let save_landscape = ui
            .screen()
            .layout("id:save-folder")?
            .ok_or("save-folder landscape")?;
        assert!(!save_landscape.hidden);
        ui.set_environment("close ime", |env| env.keyboard_height = px(0.))?;
        ui.back()?;
        assert!(ui.screen().id("id:favorite-editor").is_err());
        ui.send_host_event("test.cmd", json!("assert-uncovered"))?;

        ui.press("id:favorites-toggle")?;
        ui.wait_for("id:favorites-entry-1")?;
        ui.send_host_event("test.cmd", json!("assert-covered"))?;
        ui.press("id:favorites-entry-1")?;
        ui.wait_for("id:edit-folder")?;
        ui.send_host_event("test.cmd", json!("assert-uncovered"))?;
        ui.press("id:edit-folder")?;
        ui.wait_for("id:folder-public")?;
        ui.send_host_event("test.cmd", json!("assert-covered"))?;
        assert!(ui.screen().accessibility_state("id:folder-title")?.disabled);
        assert!(!ui.screen().accessibility_state("id:save-folder")?.disabled);
        ui.back()?;
        ui.press("id:video-card-1")?;
        ui.send_host_event("test.cmd", json!("check-queue"))?;
        Ok(())
    }

    #[component]
    fn TvSubscriptionsPage() -> impl IntoElement {
        crate::with_shell(|shell| {
            let b = browser(shell);
            let uid = NonZeroU64::MIN;
            b.route.set(Browse::Library(
                Query::Favorites {
                    folder: None,
                    order: Sort::Added,
                    keyword: String::new(),
                },
                "默认收藏夹".into(),
            ));
            let load_cards = move || {
                b.display(
                    catalog::Page {
                        items: (1..=6)
                            .map(|n| Card {
                                target: Target::Online(app_core::links::VideoLink {
                                    id: app_core::links::VideoId::Av(NonZeroU64::new(n).unwrap()),
                                    part: None,
                                    start: None,
                                }),
                                title: format!("TV 视频 {n}"),
                                owner: "UP主".into(),
                                owner_id: None,
                                duration: None,
                                cover: None,
                                views: Some(50),
                                document: None,
                                post: None,
                                published: None,
                                viewed_at: None,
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
            };
            effect(move || {
                b.route.get();
                b.request.cancel();
                b.load.set(FeedLoad::Idle);
                load_cards();
            });
            b.focus.set(Focus::Filter(0));
            crate::host::on_event(crate::host::KEY, move |e| {
                let key = e.as_str().unwrap();
                if key == "open-season" {
                    b.go(Browse::Library(
                        Query::Collection(Collection::new(
                            uid,
                            SubscriptionId::Season(NonZeroU64::new(88).unwrap()),
                        )),
                        "Rust 合集".into(),
                    ));
                    return;
                }
                if key == "open-sub-folder" {
                    b.go(Browse::Library(
                        Query::Collection(Collection::new(
                            uid,
                            SubscriptionId::Folder(NonZeroU64::new(99).unwrap()),
                        )),
                        "订阅收藏夹".into(),
                    ));
                    return;
                }
                if b.sheet.get_untracked().is_none() {
                    b.key(key);
                }
            });
            view()
                .size_full()
                .child(b.large_workspace())
                .child(dynamic(move || match b.sheet.get()? {
                    Sheet::Library(mode) => Some(untracked(|| super::super::page(b, mode))),
                    Sheet::Account => Some(
                        view()
                            .test_id("account-sheet")
                            .child(text("登录主账号"))
                            .on_press(move || b.sheet.set(None)),
                    ),
                    _ => None,
                }))
        })
    }

    #[test]
    fn tv_library_exposes_folders_subscriptions_collection_sort_and_back_focus()
    -> Result<(), String> {
        let private = crate::fixture_root();
        let root = windowed_root::<TvSubscriptionsPage>()
            .app_id("io.github.giligili.tv.subscriptions")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(960.),
            height: px(540.),
        };
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        cfg.host
            .send(
                "giligili.environment",
                json!({
                    "tv": true,
                    "smallest_width_dp": 540,
                    "secure_storage": true,
                    "offline_replay": true,
                    "files": private.files(),
                    "cache": private.cache()
                }),
            )
            .unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render()?;

        ui.wait_for("id:library-filters")?;
        ui.wait_for("id:library-subscriptions")?;
        assert!(ui.shows("默认收藏夹") && ui.shows("订阅合集"));
        assert!(ui.shows("最近收藏") && ui.shows("最多播放") && ui.shows("最近投稿"));
        assert!(ui.screen().id("id:favorites-directory").is_err());
        assert!(ui.screen().id("id:edit-folder").is_err());
        assert!(ui.screen().id("id:favorite-manage").is_err());

        assert!(
            ui.screen()
                .accessibility_state("id:library-filters")?
                .selected
        );
        let filters_style = ui
            .screen()
            .view_style("id:library-filters")?
            .ok_or("library-filters style")?;
        assert!(filters_style.border_widths[0].0 >= 2.);
        assert!((filters_style.border_colors[0] & 0xff) > 0);
        ui.send_host_event("giligili.key", json!("down"))?;
        assert!(ui.screen().accessibility_state("id:video-card-0")?.selected);
        ui.send_host_event("giligili.key", json!("up"))?;
        assert!(
            ui.screen()
                .accessibility_state("id:library-filters")?
                .selected
        );
        ui.send_host_event("giligili.key", json!("ok"))?;
        ui.wait_for("id:account-sheet")?;
        ui.press("id:account-sheet")?;
        assert!(
            ui.screen()
                .accessibility_state("id:library-filters")?
                .selected
        );

        ui.send_host_event("giligili.key", json!("right"))?;
        ui.send_host_event("giligili.key", json!("ok"))?;
        ui.wait_for("id:account-sheet")?;
        ui.press("id:account-sheet")?;
        assert!(
            ui.screen()
                .accessibility_state("id:library-subscriptions")?
                .selected
        );

        ui.send_host_event("giligili.key", json!("open-season"))?;
        ui.wait_for("text:Rust 合集")?;
        assert!(ui.shows("我的收藏夹") && ui.shows("正序") && ui.shows("倒序"));
        assert!(ui.screen().id("id:library-section-0").is_err());
        assert!(
            ui.screen()
                .accessibility_state("id:favorite-order-1")?
                .selected
        );
        ui.press("id:favorite-order-0")?;
        assert!(
            ui.screen()
                .accessibility_state("id:favorite-order-0")?
                .selected
        );

        ui.send_host_event("giligili.key", json!("open-sub-folder"))?;
        ui.wait_for("text:订阅收藏夹")?;
        assert!(ui.shows("我的收藏夹") && ui.shows("最近收藏") && ui.shows("最多播放"));
        assert!(ui.screen().id("id:library-section-0").is_err());
        Ok(())
    }

    fn start_favorites_reorder(
        app_id: &'static str,
        width: f32,
        height: f32,
        smallest_width: u16,
    ) -> Result<(mobile_client::IsolatedProcessGuard, Headless), String> {
        let private = crate::fixture_root();
        let root = windowed_root::<FavoritesPage>()
            .app_id(app_id)
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(width),
            height: px(height),
        };
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        cfg.host
            .send(
                "giligili.environment",
                json!({"tv":false,"smallest_width_dp":smallest_width,"secure_storage":false,"offline_replay":true,
                    "files":private.files(),
                    "cache":private.cache()}),
            )
            .unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render()?;
        Ok((private, ui))
    }

    #[test]
    fn tablet_manual_folder_and_resource_reorder_sheets() -> Result<(), String> {
        let (_private, mut ui) =
            start_favorites_reorder("io.github.giligili.favorites.reorder", 1280., 800., 800)?;

        ui.wait_for("id:sort-folders")?;
        ui.press("id:sort-folders")?;
        ui.wait_for("id:favorite-folder-order")?;
        assert!(ui.shows("固定"));
        assert!(
            ui.screen()
                .accessibility_state("id:favorite-reorder-save")?
                .disabled
        );
        assert!(ui.screen().accessibility_state("id:reorder-up-1")?.disabled);
        assert!(
            !ui.screen()
                .accessibility_state("id:reorder-down-1")?
                .disabled
        );
        ui.press("id:reorder-down-1")?;
        assert!(
            !ui.screen()
                .accessibility_state("id:favorite-reorder-save")?
                .disabled
        );
        ui.press("id:reorder-top-2")?;
        assert!(
            ui.screen()
                .accessibility_state("id:favorite-reorder-save")?
                .disabled
        );
        ui.press("id:favorite-reorder-cancel")?;
        assert!(ui.screen().id("id:favorite-folder-order").is_err());

        ui.wait_for("id:favorite-reorder")?;
        ui.press("id:favorite-reorder")?;
        ui.wait_for("id:favorite-resource-order")?;
        assert!(
            ui.screen()
                .accessibility_state("id:favorite-reorder-save")?
                .disabled
        );
        ui.press("id:reorder-down-0")?;
        assert!(
            !ui.screen()
                .accessibility_state("id:favorite-reorder-save")?
                .disabled
        );
        ui.press("id:reorder-bottom-1")?;
        assert!(
            !ui.screen()
                .accessibility_state("id:favorite-reorder-save")?
                .disabled
        );
        ui.press("id:favorite-reorder-save")?;
        ui.wait_for("id:favorite-reorder-error")?;
        assert!(ui.screen().id("id:favorite-resource-order").is_ok());
        ui.press("id:favorite-reorder-cancel")?;
        assert!(ui.screen().id("id:favorite-resource-order").is_err());
        drop(ui);
        drop(_private);

        let (_private_phone, mut phone) = start_favorites_reorder(
            "io.github.giligili.favorites.phone.reorder",
            390.,
            760.,
            390,
        )?;
        phone.wait_for("id:favorites-toggle")?;
        for width in [390., 320.] {
            phone.set_viewport(Size {
                width: px(width),
                height: px(760.),
            })?;
            for id in [
                "id:favorites-toggle",
                "id:favorites-search",
                "id:favorite-order",
                "id:favorite-manage",
                "id:favorites-layout",
            ] {
                let cell = phone.screen().layout(id)?.ok_or(id)?;
                assert!(
                    !cell.hidden
                        && !cell.clipped
                        && cell.bounds.origin.x.0 + cell.bounds.size.width.0 <= width,
                    "{id}"
                );
            }
            assert_eq!(phone.screen().id("id:edit-folder").is_ok(), width == 390.);
        }
        phone.press("id:favorites-toggle")?;
        phone.wait_for("id:favorites-directory")?;
        phone.press("id:favorite-actions-1")?;
        phone.wait_for("text:编辑收藏夹")?;
        phone.press("text:编辑收藏夹")?;
        phone.wait_for("id:favorite-editor")?;
        phone.back()?;
        phone.press("id:favorites-toggle")?;
        phone.wait_for("id:sort-folders")?;
        let sort_btn = phone
            .screen()
            .layout("id:sort-folders")?
            .ok_or("sort-folders")?;
        assert!(!sort_btn.hidden && !sort_btn.clipped);

        phone.press("id:sort-folders")?;
        phone.wait_for("id:favorite-folder-order")?;
        assert!(phone.shows("固定"));
        for id in [
            "id:reorder-top-1",
            "id:reorder-up-1",
            "id:reorder-down-1",
            "id:reorder-bottom-1",
        ] {
            let cell = phone.screen().layout(id)?.ok_or(id)?;
            assert!(!cell.hidden && !cell.clipped, "{id}");
        }
        assert!(
            phone
                .screen()
                .accessibility_state("id:favorite-reorder-save")?
                .disabled
        );
        phone.press("id:reorder-down-1")?;
        assert!(
            !phone
                .screen()
                .accessibility_state("id:favorite-reorder-save")?
                .disabled
        );
        phone.press("id:favorite-reorder-cancel")?;
        assert!(phone.screen().id("id:favorite-folder-order").is_err());

        phone.wait_for("id:favorite-order")?;
        phone.press("id:favorite-order")?;
        phone.wait_for("text:手动排序")?;
        assert!(phone.shows("最近收藏") && phone.shows("最多播放") && phone.shows("最近投稿"));
        phone.press("text:手动排序")?;
        phone.wait_for("id:favorite-resource-order")?;
        for id in [
            "id:reorder-top-0",
            "id:reorder-up-0",
            "id:reorder-down-0",
            "id:reorder-bottom-0",
        ] {
            let cell = phone.screen().layout(id)?.ok_or(id)?;
            assert!(!cell.hidden && !cell.clipped, "{id}");
        }
        phone.press("id:reorder-down-0")?;
        assert!(
            !phone
                .screen()
                .accessibility_state("id:favorite-reorder-save")?
                .disabled
        );
        phone.press("id:favorite-reorder-cancel")?;
        assert!(phone.screen().id("id:favorite-resource-order").is_err());
        Ok(())
    }

    #[test]
    fn favorite_folder_actions_cover_clean_share_delete_and_subscriptions() -> Result<(), String> {
        let private = crate::fixture_root();
        let root = windowed_root::<FavoritesPage>()
            .app_id("io.github.giligili.favorites.manage")
            .capabilities_json(
                r#"{"clipboard":true,"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(1280.),
            height: px(800.),
        };
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        cfg.host
            .send(
                "giligili.environment",
                json!({"tv":false,"smallest_width_dp":800,"clipboard":true,"secure_storage":false,"offline_replay":true,
                    "files":private.files(),
                    "cache":private.cache()}),
            )
            .unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render()?;

        ui.wait_for("id:favorite-folder-actions")?;
        ui.press("id:favorite-folder-actions")?;
        ui.wait_for("text:清理失效内容")?;
        assert!(ui.shows("分享收藏夹"));
        assert!(ui.shows("复制收藏夹链接"));
        assert!(!ui.shows("删除收藏夹"));
        ui.press("text:分享收藏夹")?;
        ui.wait_for("id:favorite-share-sheet")?;
        assert!(ui.shows("分享到动态"));
        assert!(ui.shows("复制链接"));
        ui.send_host_event("giligili.key", json!("back"))?;

        ui.press("id:favorites-entry-2")?;
        ui.wait_for("id:favorite-folder-actions")?;
        ui.press("id:favorite-folder-actions")?;
        ui.wait_for("text:删除收藏夹")?;
        ui.press("text:删除收藏夹")?;
        ui.wait_for("text:删除收藏夹「目标收藏夹」？")?;
        ui.send_host_event("giligili.key", json!("back"))?;

        ui.press("id:favorites-entry-4")?;
        ui.wait_for("text:测试合集")?;
        ui.press("id:favorites-entry-5")?;
        ui.wait_for("id:favorite-subscribe")?;
        assert!(ui.shows("已订阅"));
        Ok(())
    }
}
