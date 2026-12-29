//! Device and account libraries share the grid, but keep different query,
//! permission and mutation paths.
mod cloud_history;
pub(super) mod favorites;
mod large_screen;
mod watch_later;
use super::*;
use crate::{
    picker::{Choice, Picker},
    tokens,
};
use app_core::favorites::SubscriptionId;
pub(super) use cloud_history::CloudHistory;
pub(super) use large_screen::{history_slide, large_bar, swipe_history, swipe_target};
use mobile_client::library::{self, Collection, HistoryFilter, Query, Sort};
pub(super) use watch_later::{CleanupMode, WatchLaterBatch};

const LABELS: [&str; 4] = ["本机历史", "稍后再看", "收藏夹", "云端历史"];
const PHONE_LABELS: [&str; 3] = ["观看记录", "稍后再看", "收藏夹"];
const SHORT: [&str; 3] = ["记录", "稍后", "收藏"];

pub(super) fn selection_overlay(
    b: Browser,
    prefix: &'static str,
    index: impl Fn() -> usize + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    checked: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    ui_nsh_widgets::library_list::selection_overlay(
        move || format!("{prefix}-select-{}", index()),
        move || {
            b.revision.get();
            b.rows.with(|r| {
                r.items
                    .get(index())
                    .map_or_else(String::new, |c| format!("选择 {}", c.title))
            })
        },
        enabled,
        checked,
        move || {
            b.shell.note_touch_input();
            press();
        },
    )
}

impl Browser {
    pub(super) fn observe_platform_blocks(self) {
        let shell = self.shell;
        if !shell.secure_storage {
            return;
        }
        effect(move || {
            let epoch = shell.identity_epoch.get();
            shell.platform_blocks.with(|uids| uids.clear());
            self.reload_platform(epoch);
        })
    }

    fn reload_platform(self, epoch: u64) {
        let shell = self.shell;
        shell.load(
            shell.block_load,
            Priority::Background,
            mobile_client::blocks::platform,
            move |result| {
                if shell.identity_epoch.get_untracked() != epoch {
                    return;
                }
                let Ok(blocked) = result else { return };
                if shell.platform_blocks.with(|uids| *uids == blocked) {
                    return;
                }
                self.invalidate_creators(Browse::filters_creators);
                if self.route.with_untracked(Browse::filters_creators) {
                    self.remove_cards(|card| {
                        card.owner_id.is_some_and(|uid| blocked.contains(&uid))
                    });
                }
                shell.platform_blocks.replace(blocked);
            },
        );
    }

    fn invalidate_creators(self, affected: impl Fn(&Browse) -> bool) {
        self.tabs.with(|tabs| tabs.retain(|r| !affected(r)));
        for pages in [self.previous, self.forward] {
            pages.with(|origins| {
                for entry in origins {
                    if affected(&entry.grid.route) {
                        entry.grid.rows = Rows::default();
                    }
                }
            });
        }
    }

    fn follow_affected(route: &Browse) -> bool {
        matches!(
            route,
            Browse::Channel(Channel::Following(_))
                | Browse::Library(
                    mobile_client::library::Query::Category(
                        app_core::favorites::FavoriteCategory::Pgc(..),
                    ),
                    _,
                )
        )
    }

    pub(in crate::features) fn follows_changed_quiet(self) {
        self.invalidate_creators(Self::follow_affected);
        self.anime.invalidate(self);
        self.continue_watching.invalidate(self);
    }

    pub(in crate::features) fn follows_changed(self) {
        self.follows_changed_quiet();
        if self.route.with_untracked(Self::follow_affected) {
            self.reset_grid();
            self.fetch(Load::Open);
        }
    }

    pub(super) fn creator_changed(self, change: crate::library::CreatorChange) {
        use mobile_client::blocks::Scope;
        if matches!(change.scope, Scope::Platform(_)) {
            self.shell.platform_blocks.with(|uids| {
                if change.hidden {
                    uids.insert(change.uid);
                } else {
                    uids.remove(&change.uid);
                }
            });
            self.reload_platform(self.shell.identity_epoch.get_untracked());
        }
        let posts = |route: &Browse| {
            matches!(route, Browse::Social(_))
                || matches!(route,Browse::Creator(q) if q.at.shelf.posts())
        };
        let affected = |route: &Browse| match change.scope {
            Scope::Search => matches!(route, Browse::Search(_)),
            Scope::Local => route.filters_creators() || posts(route),
            Scope::Platform(_) => route.filters_creators(),
        };
        self.invalidate_creators(affected);
        if !self.route.with_untracked(affected) {
            return;
        }
        if !change.hidden
            || self.load.with_untracked(FeedLoad::is_loading)
            || self.route.with_untracked(posts)
        {
            self.reset_grid();
            self.fetch(Load::Open);
            return;
        }
        self.request.cancel();
        self.load.set(FeedLoad::Idle);
        self.remove_cards(|card| card.owner_id == Some(change.uid));
    }

    pub(super) fn feed_filter_added(self, titles: Vec<String>, categories: Vec<String>) {
        self.invalidate_creators(Browse::filters_creators);
        if !self.route.with_untracked(Browse::filters_creators) {
            return;
        }
        if self.load.with_untracked(FeedLoad::is_loading) {
            self.reset_grid();
            self.fetch(Load::Open);
            return;
        }
        self.request.cancel();
        self.load.set(FeedLoad::Idle);
        self.remove_cards(|card| {
            (!titles.is_empty()
                && app_core::feed::preferences::contains_keyword(&titles, &card.title))
                || (!categories.is_empty()
                    && mobile_client::catalog::feed::card_feedback(card)
                        .categories
                        .iter()
                        .any(|name| {
                            app_core::feed::preferences::contains_keyword(&categories, name)
                        }))
        });
    }

    pub(super) fn remove_favorite_cards(
        self,
        keys: &HashSet<String>,
        rewind_forward: bool,
    ) -> usize {
        if keys.is_empty() {
            return 0;
        }
        if self.load.with_untracked(FeedLoad::is_loading) {
            self.request.cancel();
            self.load.set(FeedLoad::Idle);
        }
        self.remove_cards_inner(|card| keys.contains(&card.target.key()), rewind_forward)
    }

    pub(in crate::features) fn watch_later_changed(self) {
        self.later.invalidate();
        self.invalidate_creators(watch_later);
    }

    pub(super) fn watch_later_removed(self, key: &str) {
        self.remove_watch_later_where(|card| card.target.key() == key);
    }

    pub(in crate::features) fn watch_later_removed_video(self, bvid: &app_core::links::Bvid) {
        self.remove_watch_later_where(|card| {
            matches!(&card.target, Target::Online(link) if link.id.bvid().as_deref() == Some(bvid))
        });
    }

    pub(in crate::features) fn has_watch_later_video(self, bvid: &app_core::links::Bvid) -> bool {
        let matches_bvid = |card: &Card| matches!(&card.target, Target::Online(link) if link.id.bvid().as_deref() == Some(bvid));
        if self.route.with_untracked(watch_later)
            && self
                .rows
                .with(|rows| rows.items.iter().any(|c| matches_bvid(c)))
        {
            return true;
        }
        self.mine_state.has_later(matches_bvid)
    }

    fn remove_watch_later_where(self, remove: impl Fn(&Card) -> bool) {
        self.later.invalidate();
        self.invalidate_creators(watch_later);
        self.mine_state.remove_later(&remove);
        if !self.route.with_untracked(watch_later) {
            return;
        }
        if self.load.with_untracked(FeedLoad::is_loading) {
            self.request.cancel();
            self.load.set(FeedLoad::Idle);
        }
        self.remove_cards_inner(remove, false);
    }

    pub(super) fn toggle_watch_later_auto_remove(self) {
        if !self.shell.tv || !self.shell.secure_storage {
            return;
        }
        let expected = self.shell.preferences.get_untracked();
        let mut next = expected.clone();
        next.watch_later_auto_remove = !expected.watch_later_auto_remove;
        let enabled = next.watch_later_auto_remove;
        let client = self.shell.client.get();
        self.watch_later_pref.start(async move {
            match client.update_preferences(expected, next.clone()).await {
                Ok(()) => {
                    self.shell.preferences.set(next.normalized());
                    self.notify(if enabled {
                        "已开启播完自动移出"
                    } else {
                        "已关闭播完自动移出"
                    });
                }
                Err(_) => {
                    self.shell.preferences.set(client.preferences());
                    self.notify("设置保存失败，请重试");
                }
            }
        });
    }

    pub(in crate::features) fn auto_remove_watch_later(
        self,
        id: app_core::links::VideoId,
        bvid: app_core::links::Bvid,
        on_removed: impl FnOnce() + 'static,
    ) {
        if !self.shell.tv || !self.shell.secure_storage {
            return;
        }
        let key = bvid.as_str().to_owned();
        let mut inserted = false;
        self.watch_later_removing.update(|keys| {
            inserted = keys.insert(key.clone());
        });
        if !inserted {
            return;
        }
        let epoch = self.shell.identity_epoch.get_untracked();
        let client = self.shell.client.get();
        let removing = self.watch_later_removing;
        self.shell.owner.run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| {
                        let uid = mobile_client::catalog::engagement::interaction_account(app)?;
                        mobile_client::catalog::engagement::remove_watch_later(app, &id, uid)
                    })
                    .await;
                removing.update(|keys| {
                    keys.remove(&key);
                });
                if self.shell.identity_epoch.get_untracked() != epoch {
                    return;
                }
                match result {
                    Ok(()) => {
                        self.watch_later_removed_video(&bvid);
                        on_removed();
                    }
                    Err(RequestError::SignIn(_)) => {}
                    Err(error) => {
                        log::warn!("watch later auto-remove: {}", error.diagnostic());
                    }
                }
            });
        });
    }

    pub(super) fn remove_watch_later(self, index: usize) {
        if !self.shell.secure_storage || !self.route.with_untracked(watch_later) {
            return;
        }
        let Some(card) = self.rows.with(|rows| rows.items.get(index).cloned()) else {
            return;
        };
        let Target::Online(link) = card.target.clone() else {
            return;
        };
        let key = card.target.key();
        let mut inserted = false;
        self.watch_later_removing.update(|keys| {
            inserted = keys.insert(key.clone());
        });
        if !inserted {
            return;
        }
        let epoch = self.shell.identity_epoch.get_untracked();
        let client = self.shell.client.get();
        let removing = self.watch_later_removing;
        self.shell.owner.run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| {
                        let uid = mobile_client::catalog::engagement::interaction_account(app)?;
                        mobile_client::catalog::engagement::remove_watch_later(app, &link.id, uid)
                    })
                    .await;
                removing.update(|keys| {
                    keys.remove(&key);
                });
                if self.shell.identity_epoch.get_untracked() != epoch {
                    return;
                }
                match result {
                    Ok(()) => {
                        self.watch_later_removed(&key);
                        self.notify("已移出稍后再看");
                    }
                    Err(RequestError::SignIn(_)) => self.sheet.set(Some(Sheet::Account)),
                    Err(error) => self.notify(describe(&error)),
                }
            });
        });
    }

    pub(super) fn remove_cards(self, remove: impl Fn(&Card) -> bool) {
        self.remove_cards_inner(remove, false);
    }

    fn remove_cards_inner(self, remove: impl Fn(&Card) -> bool, rewind_forward: bool) -> usize {
        let (removed, count, more, related) = self.rows.with(|rows| {
            let related = rows.related.as_ref().is_some_and(|item| remove(item));
            if related && let Some(card) = rows.related.take() {
                let key = card.target.key();
                rows.keys.remove(&key);
                rows.favorite_ids.remove(&key);
                rows.watch_later_aids.remove(&key);
            }
            let mut removed = Vec::new();
            let mut index = 0;
            rows.items.retain(|card| {
                let drop = remove(card);
                if drop {
                    let key = card.target.key();
                    rows.keys.remove(&key);
                    rows.favorite_ids.remove(&key);
                    rows.watch_later_aids.remove(&key);
                    removed.push(index);
                }
                index += 1;
                !drop
            });
            if rewind_forward
                && !removed.is_empty()
                && let Some(Cursor::Library(cursor)) = rows.tail.cursor_mut()
                && let Some(previous) = cursor.rewind_favorite_page(rows.items.len())
            {
                rows.favorite_overlap_until = Some(
                    rows.favorite_overlap_until
                        .map_or(previous, |existing| existing.max(previous)),
                );
            }
            (removed, rows.items.len(), rows.tail.has_more(), related)
        });
        if related && matches!(self.focus.get_untracked(), Focus::Related(_)) {
            self.focus.set(Focus::Card(0));
        }
        if removed.is_empty() && !related {
            return 0;
        }
        let restore = |i: usize| {
            i.saturating_sub(removed.partition_point(|&at| at < i))
                .min(count.saturating_sub(1))
        };
        if let Focus::Card(i) = self.focus.get_untracked() {
            if count == 0 {
                let filter = self
                    .route
                    .with_untracked(|route| focus_range(self, route).map_or(0, |r| r.0));
                self.focus.set(Focus::Filter(filter));
            } else {
                let next = restore(i);
                self.focus.set(Focus::Card(next));
                if self.shell.keys.get_untracked() {
                    self.restore.start(async move {
                        next_frame().await;
                        self.list
                            .scroll_to_index(next as u32, Percentage(0.4), px(0.), false);
                    });
                }
            }
        }
        self.anchor.replace(restore(self.anchor.get()));
        self.revision.update(|n| *n += 1);
        self.count.set(count);
        if count == 0 && more {
            self.fetch(Load::More);
        }
        removed.len()
    }
}

pub(super) fn watch_later(route: &Browse) -> bool {
    matches!(route, Browse::Library(Query::WatchLater { .. }, _))
}

pub(super) fn cloud_history(route: &Browse) -> bool {
    matches!(route, Browse::Library(Query::History { .. }, _))
}

pub(super) fn history(route: &Browse) -> bool {
    discovery::is_history(route)
        || matches!(
            route,
            Browse::History(_) | Browse::Library(Query::History { .. }, _)
        )
}

pub(super) fn uses_rows(ctx: UiContext, route: &Browse) -> bool {
    (!ctx.is_tv() && history(route)) || (ctx.is_phone() && watch_later(route))
}

pub(super) fn keyword(route: &Browse) -> Option<&str> {
    match route {
        Browse::History(q) => Some(q),
        Browse::Library(Query::Category(_), _) => None,
        Browse::Library(q, _) => Some(q.keyword()),
        _ => None,
    }
}

pub(super) fn with_keyword(route: Browse, value: &str) -> Browse {
    let value = value
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect::<String>();
    match route {
        Browse::History(_) => Browse::History(value),
        Browse::Library(q, name) => Browse::Library(q.with_keyword(&value), name),
        route => route,
    }
}

pub(super) fn reset_account(route: &Browse) -> Option<Browse> {
    match route {
        Browse::History(_) => Some(Browse::History(String::new())),
        Browse::Library(query, _) => Some(section(active(query))),
        _ => None,
    }
}

fn active(q: &Query) -> usize {
    match q {
        Query::WatchLater { .. } => 1,
        Query::Favorites { .. } | Query::Collection(_) | Query::Category(_) => 2,
        Query::History { .. } => 3,
    }
}

pub(super) fn section(index: usize) -> Browse {
    match index {
        1 => Browse::Library(Query::default(), String::new()),
        2 => Browse::Library(
            Query::Favorites {
                folder: None,
                order: Sort::Added,
                keyword: String::new(),
            },
            String::new(),
        ),
        3 => Browse::Library(
            Query::History {
                merged: false,
                category: HistoryFilter::All,
                keyword: String::new(),
            },
            String::new(),
        ),
        _ => Browse::History(String::new()),
    }
}

pub(super) fn history_heading(route: &Browse) -> String {
    match keyword(route) {
        Some(term) if !term.is_empty() => format!("观看记录  ·  {term}"),
        _ => "观看记录".to_owned(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HistorySource {
    All,
    Local,
    Cloud,
}

impl HistorySource {
    fn current(route: &Browse) -> Self {
        match route {
            Browse::Library(Query::History { merged: true, .. }, _) => Self::All,
            Browse::Library(Query::History { merged: false, .. }, _) => Self::Cloud,
            _ => Self::Local,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Local => "本机",
            Self::Cloud => "云端",
        }
    }

    fn route(self, current: &Browse) -> Browse {
        let keyword = keyword(current).unwrap_or_default().to_owned();
        if self == Self::Local {
            return Browse::History(keyword);
        }
        let category = match current {
            Browse::Library(Query::History { category, .. }, _) => *category,
            _ => HistoryFilter::All,
        };
        Browse::Library(
            Query::History {
                merged: self == Self::All,
                category,
                keyword,
            },
            String::new(),
        )
    }
}

fn history_categories(b: Browser, selected: HistoryFilter) -> Vec<HistoryFilter> {
    b.revision.get();
    let mut categories = b
        .cloud_history
        .categories
        .with(|saved| {
            let (uid, options) = saved.as_ref()?;
            (b.history.identity.get() == Some(app_core::accounts::Identity::Saved(*uid)))
                .then(|| options.clone())
        })
        .or_else(|| {
            b.rows
                .with(|rows| rows.history.as_ref().map(|page| page.categories.clone()))
        })
        .unwrap_or_else(|| vec![HistoryFilter::All]);
    if !categories.contains(&selected) {
        categories.push(selected);
    }
    categories
}

pub(super) fn heading(route: &Browse, secure: bool) -> String {
    let title = match route {
        Browse::History(_) => {
            if secure {
                "媒体库".to_owned()
            } else {
                LABELS[0].to_owned()
            }
        }
        Browse::Library(q, folder) => {
            let mut title =
                if secure && matches!(q, Query::WatchLater { .. } | Query::History { .. }) {
                    "媒体库".to_owned()
                } else if folder.is_empty() {
                    q.label().to_owned()
                } else {
                    folder.clone()
                };
            match q {
                Query::WatchLater {
                    unfinished, oldest, ..
                } => {
                    if *unfinished {
                        title.push_str(" · 未看完");
                    }
                    if *oldest {
                        title.push_str(" · 最早添加");
                    }
                }
                Query::History { category, .. } if *category != HistoryFilter::All => {
                    title.push_str(" · ");
                    title.push_str(category.label());
                }
                Query::Favorites { order, .. } if *order != Sort::Added => {
                    title.push_str(" · ");
                    title.push_str(order.label());
                }
                _ => {}
            }
            title
        }
        _ => return String::new(),
    };
    match keyword(route) {
        Some(term) if !term.is_empty() => format!("{title}  ·  {term}"),
        _ => title,
    }
}

fn configurable(route: &Browse) -> bool {
    matches!(
        route,
        Browse::Library(
            Query::WatchLater { .. }
                | Query::Favorites { .. }
                | Query::Collection(_)
                | Query::History { .. },
            _
        )
    )
}

pub(super) fn sections(secure: bool) -> usize {
    if secure { LABELS.len() } else { 1 }
}

pub(super) fn phone_sections(secure: bool) -> usize {
    if secure { PHONE_LABELS.len() } else { 1 }
}

pub(super) fn controls(route: &Browse, secure: bool) -> Option<(usize, usize)> {
    let current = match route {
        Browse::History(_) => 0,
        Browse::Library(q, _) => active(q),
        _ => return None,
    };
    Some((current, sections(secure) + usize::from(configurable(route))))
}

pub(super) fn focus_range(b: Browser, route: &Browse) -> Option<(usize, usize)> {
    if favorites::active(b.shell.policy_untracked(), route) {
        return b.favorites.range(b, route);
    }
    let (current, _) = controls(route, b.shell.secure_storage)?;
    let queue = b.count.get_untracked() > 0 && !b.history.editing.get_untracked();
    if b.shell.family == UiFamily::LargeScreen || history(route) {
        if !b.shell.tv
            && history(route)
            && (b.history.editing.get_untracked() || b.cloud_history.selecting.get_untracked())
        {
            return None;
        }
        return large_screen::range(b, route, queue);
    }
    let end = phone_sections(b.shell.secure_storage) + usize::from(configurable(route));
    Some((current, end - usize::from(!queue)))
}

pub(super) fn select(b: Browser, index: usize) {
    if b.route
        .with_untracked(|r| favorites::active(b.shell.policy_untracked(), r))
    {
        return b.favorites.activate(b, index);
    }
    if b.shell.family == UiFamily::LargeScreen || b.route.with_untracked(history) {
        return large_screen::activate(b, index);
    }
    let route = b.route.get_untracked();
    let Some((current, _)) = controls(&route, b.shell.secure_storage) else {
        return;
    };
    let count = phone_sections(b.shell.secure_storage);
    let last = count + usize::from(configurable(&route));
    if index == 0 {
        b.history_page();
    } else if index == last && b.count.get_untracked() > 0 && !b.history.editing.get_untracked() {
        b.offer_queue(None);
    } else if index >= count || index == current && configurable(&route) {
        b.sheet.set(Some(Sheet::Library(Mode::Auto)));
    } else {
        b.go(section(index));
    }
}

pub(super) fn bar(b: Browser) -> View {
    view().flex_none().child(
        when(
            move || b.route.with(history),
            move || b.cloud_history.phone_strip(b),
        )
        .otherwise(move || sections_bar(b)),
    )
}

fn sections_bar(b: Browser) -> View {
    let ctx = b.shell.ui_ctx;
    let secure = b.shell.secure_storage;
    let count = phone_sections(secure);
    let compact = move || b.geometry.get().compact;
    let active = move || b.route.with(|r| controls(r, secure).map_or(0, |f| f.0));
    let press = move |i| {
        b.shell.note_touch_input();
        select(b, i);
    };
    view()
        .test_id("library-sections")
        .flex_row()
        .items_center()
        .justify_center()
        .flex_none()
        .h(px(46.))
        .border_b_1()
        .border_color(tokens::hairline)
        .pl(move || px(b.left_inset() + if compact() { 4. } else { 14. }))
        .pr(move || px(ctx.get().overscan_padding().right + if compact() { 4. } else { 14. }))
        .gap(move || px(if compact() { 2. } else { 6. }))
        .child(ui_nsh_widgets::library_list::sections(
            ctx,
            &PHONE_LABELS[..count],
            &SHORT,
            move || compact() && secure,
            active,
            move |i| b.focused(Focus::Filter(i)),
            press,
        ))
        .child(when(
            move || b.route.with(configurable),
            move || {
                crate::kit::navigation::toolbar_button(
                    b.shell.ui_ctx,
                    FILTER,
                    "筛选与排序",
                    move || b.focused(Focus::Filter(count)),
                    || false,
                    move || press(count),
                )
                .test_id("library-filters")
            },
        ))
        .child(dynamic(move || {
            let last = count + usize::from(b.route.with(configurable));
            (b.count.get() > 0 && !b.history.editing.get()).then(|| playlist::button(b, last))
        }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Auto,
    HistorySource,
    HistoryCategory,
    Folders,
    Subscriptions,
}

#[derive(Clone)]
enum Action {
    Go(Query, String),
    HistorySource(HistorySource),
    ChooseFolder,
    ChooseSubscriptions,
    NewFolder,
    FolderActions(SubscriptionId),
    ToggleSubscribe(SubscriptionId, String),
    WatchLaterSelect,
    WatchLaterCleanup(CleanupMode),
    CloudHistoryTogglePause,
    CloudHistoryClearAll,
    LoadMoreSubscriptions,
    Disabled,
}

#[derive(Clone)]
struct SubscriptionEntry {
    id: app_core::favorites::SubscriptionId,
    title: String,
    count: u64,
    available: bool,
}

#[derive(Default)]
struct SubscriptionState {
    uid: Option<std::num::NonZeroU64>,
    items: Vec<SubscriptionEntry>,
    next: Option<std::num::NonZeroU32>,
    loading_more: bool,
    more_failed: bool,
}

#[derive(Clone, Copy)]
struct SheetState {
    b: Browser,
    mode: Mode,
    picker: Picker,
    task: Task,
    rows: Stored<Vec<Action>>,
    subs: Stored<SubscriptionState>,
    folder: Signal<bool>,
    loading: Signal<bool>,
    error: Signal<Option<String>>,
}

pub(super) fn page(b: Browser, mode: Mode) -> View {
    let p = SheetState {
        b,
        mode,
        picker: Picker::for_shell(b.shell),
        task: Task::new(),
        rows: stored(vec![]),
        subs: stored(SubscriptionState::default()),
        folder: signal(false),
        loading: signal(false),
        error: signal(None),
    };
    match mode {
        Mode::Subscriptions => p.subscriptions(),
        Mode::Folders => p.folders(),
        Mode::HistorySource => {
            let current = b.route.with_untracked(HistorySource::current);
            let options = [
                HistorySource::All,
                HistorySource::Local,
                HistorySource::Cloud,
            ];
            p.show(
                "记录来源",
                options
                    .into_iter()
                    .map(|source| {
                        (
                            Choice::new(source.label(), "", source == current),
                            Action::HistorySource(source),
                        )
                    })
                    .collect(),
                options.iter().position(|source| *source == current),
            );
        }
        Mode::HistoryCategory => p.root(),
        Mode::Auto if b.route.with_untracked(history) => p.root(),
        Mode::Auto => {
            if b.shell.family == UiFamily::LargeScreen
                && let Browse::Library(Query::Collection(c), name) = b.route.get_untracked()
            {
                p.order(c, name)
            } else if b.shell.family == UiFamily::LargeScreen {
                p.folders()
            } else {
                p.root()
            }
        }
    }
    let back = move || p.back();
    let choose = move |index| p.choose(index);
    on_back_press(move || {
        back();
        true
    });
    b.shell.on_key(move |key| {
        if p.loading.get_untracked() || p.error.get_untracked().is_some() {
            if matches!(key, "left" | "back") {
                back();
            } else if key == "ok" && !p.loading.get_untracked() {
                p.retry();
            }
        } else {
            p.picker.key(key, back, choose);
        }
    });
    let (title, loading_text) = if mode == Mode::Subscriptions {
        ("订阅合集", "正在读取订阅合集…")
    } else {
        ("收藏夹", "正在读取收藏夹…")
    };
    view().absolute().inset_0().child(
        when(
            move || !p.loading.get() && p.error.get().is_none(),
            move || p.picker.view(back, choose),
        )
        .otherwise(move || {
            crate::kit::status::pending_choices(
                b.shell,
                title,
                loading_text,
                move || p.error.get(),
                back,
                ("重试", move || p.retry()),
            )
        }),
    )
}

impl SheetState {
    fn show(self, title: &str, rows: Vec<(Choice, Action)>, focus: Option<usize>) {
        let (choices, actions) = rows.into_iter().unzip();
        self.rows.replace(actions);
        self.picker.set(title, choices, focus);
    }

    fn retry(self) {
        if self.mode == Mode::Subscriptions {
            self.subscriptions();
        } else {
            self.folders();
        }
    }

    fn root(self) {
        self.task.cancel();
        let folder = self.folder.get_untracked();
        self.folder.set(false);
        self.error.set(None);
        self.loading.set(false);
        let Browse::Library(query, name) = self.b.route.get_untracked() else {
            return;
        };
        let label = query.label();
        match query {
            Query::WatchLater {
                unfinished,
                oldest,
                keyword,
            } => {
                let go = |unfinished, oldest| {
                    Action::Go(
                        Query::WatchLater {
                            unfinished,
                            oldest,
                            keyword: keyword.clone(),
                        },
                        String::new(),
                    )
                };
                let mut rows = vec![
                    (
                        Choice::toggle("仅显示未看完", unfinished),
                        go(!unfinished, oldest),
                    ),
                    (Choice::new("最近添加", "", !oldest), go(unfinished, false)),
                    (Choice::new("最早添加", "", oldest), go(unfinished, true)),
                ];
                if self.b.shell.secure_storage {
                    if self.b.count.get_untracked() > 0 {
                        rows.push((
                            Choice::new("批量整理待看", "批量删除或复制/移动到收藏夹", false),
                            Action::WatchLaterSelect,
                        ));
                    }
                    rows.push((
                        Choice::new("清理已看完", "移除已看完的视频", false),
                        Action::WatchLaterCleanup(CleanupMode::Completed),
                    ));
                    rows.push((
                        Choice::new("清理失效", "移除失效视频", false),
                        Action::WatchLaterCleanup(CleanupMode::Invalid),
                    ));
                    rows.push((
                        Choice::new("清空稍后再看", "移除全部待看视频", false),
                        Action::WatchLaterCleanup(CleanupMode::All),
                    ));
                }
                self.show("稍后再看", rows, Some(0));
            }
            Query::History {
                merged,
                category,
                keyword,
            } => {
                let mut rows = Vec::new();
                if self.mode == Mode::HistoryCategory {
                    let categories = history_categories(self.b, category);
                    let focus = categories.iter().position(|filter| *filter == category);
                    for filter in categories {
                        rows.push((
                            Choice::new(filter.label(), "", filter == category),
                            Action::Go(
                                Query::History {
                                    merged,
                                    category: filter,
                                    keyword: keyword.clone(),
                                },
                                String::new(),
                            ),
                        ));
                    }
                    self.show("记录分类", rows, focus);
                    return;
                }
                if self.b.shell.secure_storage {
                    let paused = self.b.cloud_history.paused.get_untracked().unwrap_or(false);
                    rows.push((
                        Choice::new(
                            if paused {
                                "恢复平台观看记录"
                            } else {
                                "暂停平台观看记录"
                            },
                            "",
                            false,
                        ),
                        Action::CloudHistoryTogglePause,
                    ));
                    if self.b.cloud_history.can_manage(self.b) && !merged {
                        rows.push((
                            Choice::new("清空全部云端历史", "清空账号在平台的观看记录", false),
                            Action::CloudHistoryClearAll,
                        ));
                    }
                }
                self.show("观看记录", rows, Some(0));
            }
            Query::Favorites {
                folder: key,
                order,
                keyword,
            } => {
                let mut rows = vec![
                    (
                        Choice::new(
                            "选择收藏夹",
                            if name.is_empty() {
                                label
                            } else {
                                name.as_str()
                            },
                            false,
                        ),
                        Action::ChooseFolder,
                    ),
                    (
                        Choice::new("订阅合集", "查看已订阅的公开收藏夹与合集", false),
                        Action::ChooseSubscriptions,
                    ),
                    (Choice::new("新建收藏夹", "", false), Action::NewFolder),
                ];
                let current_folder = key
                    .map(|k| k.id)
                    .or_else(|| self.b.favorites.default_folder_id());
                if let Some(folder_id) = current_folder {
                    rows.push((
                        Choice::new("收藏夹操作", "编辑、清理失效、分享或删除", false),
                        Action::FolderActions(SubscriptionId::Folder(folder_id)),
                    ));
                }
                rows.extend(Sort::ALL.into_iter().map(|kind| {
                    (
                        Choice::new(kind.label(), "", kind == order),
                        Action::Go(
                            Query::Favorites {
                                folder: key,
                                order: kind,
                                keyword: keyword.clone(),
                            },
                            name.clone(),
                        ),
                    )
                }));
                self.show("收藏夹和排序", rows, folder.then_some(0));
            }
            Query::Collection(c) => {
                let mut rows = vec![
                    (
                        Choice::new("选择我的收藏夹", "", false),
                        Action::ChooseFolder,
                    ),
                    (
                        Choice::new("订阅合集", "", false),
                        Action::ChooseSubscriptions,
                    ),
                ];
                let subscribed = untracked(|| self.b.favorites.is_subscribed(c.id));
                rows.push((
                    Choice::new(if subscribed { "取消订阅" } else { "订阅" }, "", false),
                    Action::ToggleSubscribe(c.id, name.clone()),
                ));
                rows.push((
                    Choice::new("更多操作", "分享或复制链接", false),
                    Action::FolderActions(c.id),
                ));
                if !c.season() || c.search_all.is_some() {
                    for order in Sort::ALL {
                        rows.push((
                            Choice::new(order.label(), "", c.order == order),
                            Action::Go(
                                Query::Collection(Collection { order, ..c.clone() }),
                                name.clone(),
                            ),
                        ));
                    }
                }
                if !c.season() || c.search_all.is_none() {
                    for (reverse, caption) in [(false, "正序"), (true, "倒序")] {
                        rows.push((
                            Choice::new(caption, "", reverse == c.reverse),
                            Action::Go(
                                Query::Collection(Collection {
                                    reverse,
                                    ..c.clone()
                                }),
                                name.clone(),
                            ),
                        ));
                    }
                }
                self.show(
                    if name.is_empty() {
                        label
                    } else {
                        name.as_str()
                    },
                    rows,
                    Some(0),
                );
            }
            _ => {}
        }
    }

    fn folders(self) {
        if self.b.load.with_untracked(FeedLoad::needs_sign_in) {
            self.b.sheet.set(Some(Sheet::Account));
            return;
        }
        let (folder, order, keyword, from_collection) = match self.b.route.get_untracked() {
            Browse::Library(
                Query::Favorites {
                    folder,
                    order,
                    keyword,
                },
                _,
            ) => (folder, order, keyword, false),
            Browse::Library(Query::Collection(c), _) => (None, c.order, c.keyword, true),
            _ => return,
        };
        self.folder.set(true);
        self.loading.set(true);
        self.error.set(None);
        let epoch = self.b.shell.identity_epoch.get_untracked();
        self.b.shell.load(
            self.task,
            Priority::Interactive,
            library::directory,
            move |result| {
                if epoch != self.b.shell.identity_epoch.get_untracked() {
                    return;
                }
                self.loading.set(false);
                match result {
                    Ok((uid, items)) => {
                        self.b.favorites.sync_folders(uid, items.clone());
                        let query = |key| Query::Favorites {
                            folder: key,
                            order,
                            keyword: keyword.clone(),
                        };
                        let mut rows = Vec::new();
                        if !keyword.is_empty() {
                            let all = query(None);
                            rows.push((
                                Choice::new(all.label(), "", !from_collection && folder.is_none()),
                                Action::Go(all, String::new()),
                            ));
                        }
                        rows.extend(items.into_iter().take(1024).map(|item| {
                            let key = library::FolderKey {
                                account: uid,
                                id: item.id,
                            };
                            (
                                Choice::new(
                                    item.title.clone(),
                                    format!("{} 条", item.media_count),
                                    !from_collection
                                        && folder.map_or(
                                            keyword.is_empty() && item.default_folder,
                                            |current| current == key,
                                        ),
                                ),
                                Action::Go(query(Some(key)), item.title),
                            )
                        }));
                        if rows.is_empty() {
                            rows.push((Choice::disabled("暂无收藏夹", ""), Action::Disabled));
                        }
                        self.show("选择收藏夹", rows, None);
                    }
                    Err(e) if e.needs_sign_in() => self.b.sheet.set(Some(Sheet::Account)),
                    Err(e) => self.error.set(Some(describe(&e))),
                }
            },
        );
    }

    fn subscriptions(self) {
        if self.b.load.with_untracked(FeedLoad::needs_sign_in) {
            self.b.sheet.set(Some(Sheet::Account));
            return;
        }
        let known_uid = self
            .b
            .main_uid()
            .or_else(|| match self.b.route.get_untracked() {
                Browse::Library(Query::Collection(c), _) => Some(c.account),
                Browse::Library(
                    Query::Favorites {
                        folder: Some(f), ..
                    },
                    _,
                ) => Some(f.account),
                _ => None,
            });
        self.loading.set(true);
        self.error.set(None);
        let epoch = self.b.shell.identity_epoch.get_untracked();
        self.b.shell.load(
            self.task,
            Priority::Interactive,
            move |app| {
                let uid = match known_uid {
                    Some(uid) => uid,
                    None => mobile_client::mine::main_account(app, false)?
                        .map(|acc| acc.mid)
                        .ok_or_else(|| RequestError::SignIn("请先登录主账号。".into()))?,
                };
                library::subscriptions(app, uid, std::num::NonZeroU32::MIN).map(|page| (uid, page))
            },
            move |result| {
                if epoch != self.b.shell.identity_epoch.get_untracked() {
                    return;
                }
                self.loading.set(false);
                match result {
                    Ok((uid, data)) => {
                        let mut items = Vec::new();
                        for item in data.items {
                            if !items
                                .iter()
                                .any(|existing: &SubscriptionEntry| existing.id == item.id)
                            {
                                items.push(SubscriptionEntry {
                                    id: item.id,
                                    title: item.folder.title,
                                    count: item.folder.media_count,
                                    available: item.available,
                                });
                            }
                        }
                        let next = std::num::NonZeroU32::MIN
                            .checked_add(1)
                            .filter(|_| data.has_more && !items.is_empty());
                        self.subs.replace(SubscriptionState {
                            uid: Some(uid),
                            items,
                            next,
                            loading_more: false,
                            more_failed: false,
                        });
                        self.render_subscriptions(None);
                    }
                    Err(e) if e.needs_sign_in() => self.b.sheet.set(Some(Sheet::Account)),
                    Err(e) => self.error.set(Some(describe(&e))),
                }
            },
        );
    }

    fn more_subscriptions(self) {
        let Some((uid, page, before)) = self.subs.with(|s| {
            if s.loading_more {
                return None;
            }
            let uid = s.uid?;
            let page = s.next?;
            s.loading_more = true;
            s.more_failed = false;
            Some((uid, page, s.items.len()))
        }) else {
            return;
        };
        self.render_subscriptions(Some(before));
        let epoch = self.b.shell.identity_epoch.get_untracked();
        self.b.shell.load(
            self.task,
            Priority::Interactive,
            move |app| library::subscriptions(app, uid, page),
            move |result| {
                if epoch != self.b.shell.identity_epoch.get_untracked() {
                    return;
                }
                match result {
                    Ok(data) => {
                        let added = self.subs.with(|s| {
                            s.loading_more = false;
                            s.more_failed = false;
                            let start = s.items.len();
                            for item in data.items {
                                if !s.items.iter().any(|existing| existing.id == item.id) {
                                    s.items.push(SubscriptionEntry {
                                        id: item.id,
                                        title: item.folder.title,
                                        count: item.folder.media_count,
                                        available: item.available,
                                    });
                                }
                            }
                            let added = s.items.len() > start;
                            s.next = page
                                .checked_add(1)
                                .filter(|_| data.has_more && added && s.items.len() < MAX_CARDS);
                            added
                        });
                        self.render_subscriptions(Some(if added {
                            before
                        } else {
                            before.saturating_sub(1)
                        }));
                    }
                    Err(e) if e.needs_sign_in() => self.b.sheet.set(Some(Sheet::Account)),
                    Err(_) => {
                        self.subs.with(|s| {
                            s.loading_more = false;
                            s.more_failed = true;
                        });
                        self.render_subscriptions(Some(before));
                    }
                }
            },
        );
    }

    fn render_subscriptions(self, focus: Option<usize>) {
        let active = match self.b.route.get_untracked() {
            Browse::Library(Query::Collection(c), _) => Some(c.id),
            _ => None,
        };
        let rows = self.subs.with(|s| {
            let mut rows = Vec::new();
            if let Some(uid) = s.uid {
                for item in &s.items {
                    if item.available {
                        rows.push((
                            Choice::new(
                                item.title.clone(),
                                format!("{} 条", item.count),
                                active == Some(item.id),
                            ),
                            Action::Go(
                                Query::Collection(library::Collection::new(uid, item.id)),
                                item.title.clone(),
                            ),
                        ));
                    } else {
                        rows.push((Choice::disabled("已失效", ""), Action::Disabled));
                    }
                }
            }
            if s.loading_more {
                rows.push((Choice::disabled("正在加载…", ""), Action::Disabled));
            } else if s.more_failed {
                rows.push((
                    Choice::new("加载失败，重试", "", false),
                    Action::LoadMoreSubscriptions,
                ));
            } else if s.next.is_some() {
                rows.push((
                    Choice::new("加载更多", "", false),
                    Action::LoadMoreSubscriptions,
                ));
            } else if rows.is_empty() {
                rows.push((Choice::disabled("暂无订阅", ""), Action::Disabled));
            }
            rows
        });
        self.show("订阅合集", rows, focus);
    }

    fn back(self) {
        if self.folder.get_untracked() && self.b.shell.family == UiFamily::Phone {
            self.root();
        } else {
            self.b.sheet.set(None);
            if self.b.shell.policy_untracked().is_tv()
                && matches!(self.mode, Mode::Folders | Mode::Subscriptions)
            {
                self.b
                    .focus
                    .set(Focus::Filter(usize::from(self.mode == Mode::Subscriptions)));
            }
        }
    }

    fn choose(self, index: usize) {
        match self.rows.with(|v| v.get(index).cloned()) {
            Some(Action::HistorySource(source)) => {
                self.b.sheet.set(None);
                let current = self.b.route.get_untracked();
                if HistorySource::current(&current) != source {
                    self.b.go(source.route(&current));
                }
            }
            Some(Action::Go(q, name)) => {
                self.b.sheet.set(None);
                let next = Browse::Library(q, name);
                if self.mode == Mode::HistoryCategory && self.b.route.get_untracked() == next {
                    return;
                }
                self.b.go(next);
                if self.b.shell.policy_untracked().is_tv() {
                    self.b.focus.set(Focus::Card(0));
                }
            }
            Some(Action::ChooseFolder) => self.folders(),
            Some(Action::ChooseSubscriptions) => self.subscriptions(),
            Some(Action::NewFolder) => {
                self.b.favorites.load(self.b, false);
                self.b.sheet.set(Some(Sheet::FavoriteFolder(None)));
            }
            Some(Action::FolderActions(id)) => {
                self.b.sheet.set(Some(Sheet::FavoriteFolderActions(id)));
            }
            Some(Action::ToggleSubscribe(id, title)) => {
                self.b.sheet.set(None);
                self.b.favorites.toggle_subscription(self.b, id, title);
            }
            Some(Action::WatchLaterSelect) => {
                self.b.sheet.set(None);
                self.b.watch_later_batch.enter(self.b);
            }
            Some(Action::WatchLaterCleanup(mode)) => {
                self.b.sheet.set(Some(Sheet::WatchLaterCleanup(Some(mode))));
            }
            Some(Action::CloudHistoryTogglePause) => {
                self.b.sheet.set(None);
                self.b.cloud_history.toggle_paused(self.b);
            }
            Some(Action::CloudHistoryClearAll) => {
                self.b.sheet.set(Some(Sheet::CloudHistoryConfirm(true)));
            }
            Some(Action::LoadMoreSubscriptions) => self.more_subscriptions(),
            Some(Action::Disabled) | None => {}
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use app_core::pgc_browse::BrowseKind;
    use mobile_client::catalog::channels::FollowQuery;
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use serde_json::json;
    use std::num::NonZeroU64;

    #[test]
    fn local_only_hosts_offer_local_sections_and_online_filters_do_not_change_scope() {
        assert_eq!(controls(&section(0), false), Some((0, 1)));
        assert_eq!(controls(&section(1), true), Some((1, 5)));
        assert_eq!(heading(&section(2), true), "默认收藏夹");
        let searched = with_keyword(section(2), "  test ");
        assert_eq!(keyword(&searched), Some("test"));
        assert_eq!(heading(&searched, true), "全部收藏  ·  test");
        assert_eq!(
            heading(&with_keyword(searched.clone(), ""), true),
            "默认收藏夹"
        );
        assert!(reset_account(&searched) == Some(section(2)));
        assert_eq!(controls(&section(3), true), Some((3, 5)));
        assert_eq!(
            heading(
                &Browse::Library(
                    Query::History {
                        merged: false,
                        category: HistoryFilter::Live,
                        keyword: String::new()
                    },
                    String::new()
                ),
                false
            ),
            "云端历史 · 直播"
        );
        assert!(keyword(&Browse::default()).is_none());
    }

    #[component]
    fn FollowsInvalidationFixture() -> impl IntoElement {
        crate::with_shell(|shell| {
            let b = browser(shell);
            let follow_anime = Browse::Channel(Channel::Following(FollowQuery::new(
                BrowseKind::Anime,
                Some(app_core::pgc::FollowStatus::Watching),
            )));
            let follow_film =
                Browse::Channel(Channel::Following(FollowQuery::new(BrowseKind::Film, None)));
            let home_anime = Browse::Home(Home::Anime);
            let make_rows = |id: &str| {
                let mut rows = Rows::default();
                rows.items.push(std::rc::Rc::new(Card {
                    target: Target::Series(app_core::pgc::SeasonLink::Season(
                        std::num::NonZeroU64::MIN,
                    )),
                    title: id.to_owned(),
                    owner: String::new(),
                    owner_id: None,
                    cover: None,
                    danmaku: None,
                    views: None,
                    badge: None,
                    document: None,
                    post: None,
                    published: None,
                    viewed_at: None,
                    history_key: None,
                    duration: None,
                    progress: None,
                }));
                rows
            };
            let geo = b.geometry.get_untracked();
            let make_saved = |route: Browse, name: &str| SavedTab {
                identity: None,
                route,
                rows: make_rows(name),
                geometry: geo,
                first: 0,
                offset: 0.,
                anchor: 0,
            };
            b.tabs.with(|tabs| {
                tabs.stash(make_saved(follow_anime.clone(), "saved-follow"));
                tabs.stash(make_saved(home_anime.clone(), "saved-home"));
                tabs.workspaces[1] = Some(make_saved(follow_anime.clone(), "ws-anime"));
                tabs.workspaces[2] = Some(make_saved(follow_film.clone(), "ws-film"));
            });
            b.previous.with(|prev| {
                prev.push_back(Origin {
                    grid: make_saved(follow_anime.clone(), "prev-follow"),
                    video: None,
                });
                prev.push_back(Origin {
                    grid: make_saved(home_anime.clone(), "prev-home"),
                    video: None,
                });
            });
            b.forward.with(|fwd| {
                fwd.push_back(Origin {
                    grid: make_saved(follow_film.clone(), "fwd-follow"),
                    video: None,
                });
            });
            b.route.set(follow_anime.clone());
            b.rows.replace(make_rows("active-follow"));
            b.count.set(1);

            let checked = signal(false);
            on_host_event("test.invalidate", move |_| {
                b.follows_changed();
                let tabs_clean = b.tabs.with(|tabs| {
                    tabs.saved
                        .iter()
                        .all(|t| !matches!(t.route, Browse::Channel(Channel::Following(_))))
                        && tabs.saved.iter().any(|t| t.route == home_anime)
                        && tabs.workspaces[1].is_none()
                        && tabs.workspaces[2].is_none()
                });
                let prev_clean = b.previous.with(|prev| {
                    prev[0].grid.rows.items.is_empty() && prev[1].grid.rows.items.len() == 1
                });
                let fwd_clean = b.forward.with(|fwd| fwd[0].grid.rows.items.is_empty());
                let active_reset = b.count.get_untracked() == 0;
                checked.set(tabs_clean && prev_clean && fwd_clean && active_reset);
            });
            view().size_full().child(when(checked, || {
                text("invalidated").test_id("follows-invalidated")
            }))
        })
    }

    #[test]
    fn follows_changed_purges_cached_following_tabs_and_reloads_active_route() -> Result<(), String>
    {
        let private = tempfile::tempdir().map_err(|e| e.to_string())?;
        let root = windowed_root::<FollowsInvalidationFixture>()
            .app_id("io.github.giligili.follows")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.codecs","test.invalidate"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(360.),
            height: px(740.),
        };
        cfg.support_dir = Some(private.path().join("runtime"));
        cfg.data_dir = Some(private.path().join("state"));
        cfg.host
            .send(
                "giligili.environment",
                json!({
                    "tv": false,
                    "smallest_width_dp": 360,
                    "secure_storage": true,
                    "files": crate::fixture_storage().join("files"),
                    "cache": crate::fixture_storage().join("cache")
                }),
            )
            .map_err(|e| e.to_string())?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.send_host_event("test.invalidate", json!(null))?;
        ui.wait_for("id:follows-invalidated")?;
        Ok(())
    }

    #[component]
    fn TvSubSheetFixture() -> impl IntoElement {
        use app_core::favorites::SubscriptionId;
        use std::num::{NonZeroU32, NonZeroU64};

        crate::with_shell(|shell| {
            let b = browser(shell);
            let uid = NonZeroU64::MIN;
            let active_id = SubscriptionId::Season(NonZeroU64::new(42).unwrap());
            b.route.set(Browse::Library(
                Query::Collection(library::Collection::new(uid, active_id)),
                "合集二".into(),
            ));
            let p = SheetState {
                b,
                mode: Mode::Subscriptions,
                picker: Picker::for_shell(b.shell),
                task: Task::new(),
                rows: stored(vec![]),
                subs: stored(SubscriptionState {
                    uid: Some(uid),
                    items: vec![
                        SubscriptionEntry {
                            id: SubscriptionId::Season(NonZeroU64::new(41).unwrap()),
                            title: "合集一".into(),
                            count: 3,
                            available: true,
                        },
                        SubscriptionEntry {
                            id: active_id,
                            title: "合集二".into(),
                            count: 9,
                            available: true,
                        },
                        SubscriptionEntry {
                            id: SubscriptionId::Folder(NonZeroU64::new(43).unwrap()),
                            title: "失效项".into(),
                            count: 0,
                            available: false,
                        },
                    ],
                    next: NonZeroU32::new(2),
                    loading_more: false,
                    more_failed: false,
                }),
                folder: signal(false),
                loading: signal(false),
                error: signal(None),
            };
            p.render_subscriptions(None);
            on_host_event("giligili.key", move |e| {
                let key = e.as_str().unwrap();
                match key {
                    "mode-folders-back" => {
                        let folders = SheetState {
                            mode: Mode::Folders,
                            ..p
                        };
                        folders.back();
                    }
                    "state-more-failed" => {
                        p.subs.with(|s| {
                            s.more_failed = true;
                        });
                        p.render_subscriptions(None);
                    }
                    "state-empty" => {
                        p.subs.replace(SubscriptionState {
                            uid: Some(uid),
                            items: vec![],
                            next: None,
                            loading_more: false,
                            more_failed: false,
                        });
                        p.render_subscriptions(None);
                    }
                    other => p.picker.key(other, move || p.back(), move |i| p.choose(i)),
                }
            });
            view()
                .size_full()
                .child(p.picker.view(move || p.back(), move |i| p.choose(i)))
                .child(text(move || format!("focus={:?}", b.focus.get())).test_id("tv-focus"))
                .child(
                    text(move || format!("route={}", heading(&b.route.get(), true)))
                        .test_id("tv-route"),
                )
        })
    }

    #[test]
    fn tv_subscription_sheet_handles_active_focus_disabled_tail_and_back_restore()
    -> Result<(), String> {
        use nsh_core::platform::Os;
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};
        use serde_json::json;

        let private = tempfile::tempdir().unwrap();
        let root = windowed_root::<TvSubSheetFixture>()
            .app_id("io.github.giligili.tv.subsheet")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(960.),
            height: px(540.),
        };
        cfg.support_dir = Some(private.path().join("runtime"));
        cfg.data_dir = Some(private.path().join("state"));
        cfg.host
            .send(
                "giligili.environment",
                json!({
                    "tv": true,
                    "smallest_width_dp": 540,
                    "secure_storage": true,
                    "files": crate::fixture_storage().join("files"),
                    "cache": crate::fixture_storage().join("cache")
                }),
            )
            .unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render()?;

        ui.wait_for("text:合集二")?;
        assert!(ui.shows("合集一") && ui.shows("已失效") && ui.shows("加载更多"));
        assert!(
            ui.screen()
                .accessibility_state("label:合集二 9 条")?
                .selected
        );
        assert!(ui.screen().accessibility_state("label:已失效")?.disabled);

        ui.send_host_event("giligili.key", json!("down"))?;
        ui.send_host_event("giligili.key", json!("ok"))?;
        assert!(ui.shows("route=合集二"));

        ui.send_host_event("giligili.key", json!("back"))?;
        ui.wait_for("text:focus=Filter(1)")?;

        ui.send_host_event("giligili.key", json!("mode-folders-back"))?;
        ui.wait_for("text:focus=Filter(0)")?;

        ui.send_host_event("giligili.key", json!("up"))?;
        ui.send_host_event("giligili.key", json!("up"))?;
        ui.send_host_event("giligili.key", json!("ok"))?;
        ui.wait_for("text:route=合集一")?;
        ui.wait_for("text:focus=Card(0)")?;

        ui.send_host_event("giligili.key", json!("state-more-failed"))?;
        ui.wait_for("text:加载失败，重试")?;

        ui.send_host_event("giligili.key", json!("state-empty"))?;
        ui.wait_for("text:暂无订阅")?;
        assert!(ui.screen().accessibility_state("label:暂无订阅")?.disabled);
        Ok(())
    }

    #[test]
    fn history_source_changes_preserve_keyword_and_reset_local_category() {
        let cloud = Browse::Library(
            Query::History {
                merged: false,
                category: HistoryFilter::Pgc,
                keyword: "电影".into(),
            },
            String::new(),
        );
        let merged = HistorySource::All.route(&cloud);
        assert!(matches!(
            merged,
            Browse::Library(
                Query::History {
                    merged: true,
                    category: HistoryFilter::Pgc,
                    ..
                },
                _
            )
        ));
        assert!(HistorySource::Cloud.route(&merged) == cloud);
        let local = HistorySource::Local.route(&merged);
        assert!(local == Browse::History("电影".into()));
        assert_eq!(history_heading(&local), "观看记录  ·  电影");
        assert!(HistorySource::Cloud.route(&local) == with_keyword(section(3), "电影"));
    }

    #[test]
    fn library_heading_matches_scope_and_secure_storage() {
        assert_eq!(heading(&Browse::History(String::new()), true), "媒体库");
        assert_eq!(
            heading(&Browse::History("rust".into()), true),
            "媒体库  ·  rust"
        );
        assert_eq!(heading(&Browse::History(String::new()), false), "本机历史");
        assert_eq!(
            heading(
                &Browse::Library(
                    Query::WatchLater {
                        unfinished: true,
                        oldest: false,
                        keyword: String::new(),
                    },
                    String::new(),
                ),
                true,
            ),
            "媒体库 · 未看完"
        );
        assert_eq!(
            heading(
                &Browse::Library(
                    Query::History {
                        merged: false,
                        category: HistoryFilter::All,
                        keyword: String::new(),
                    },
                    String::new(),
                ),
                true,
            ),
            "媒体库"
        );
        assert_eq!(
            heading(
                &Browse::Library(
                    Query::Favorites {
                        folder: None,
                        order: Sort::Added,
                        keyword: String::new(),
                    },
                    "学习".into(),
                ),
                true,
            ),
            "学习"
        );
    }

    #[component]
    fn LibraryParityPage() -> impl IntoElement {
        crate::with_shell(|shell| {
            let b = browser(shell);
            if shell.tv {
                shell.on_key(move |key| b.key(key));
            }
            b.route.set(section(1));
            b.cloud_history.paused.set(Some(true));
            let items: Vec<Card> = (1..=3)
                .map(|n| {
                    let aid = NonZeroU64::new(100 + n).unwrap();
                    Card {
                        target: Target::Online(app_core::links::VideoLink {
                            id: app_core::links::VideoId::Av(aid),
                            part: None,
                            start: None,
                        }),
                        title: format!("内容库视频 {n}"),
                        owner: "作者".into(),
                        owner_id: None,
                        duration: (n == 2).then(|| std::time::Duration::from_secs(600)),
                        cover: None,
                        views: None,
                        document: None,
                        post: None,
                        published: None,
                        viewed_at: Some(
                            (chrono::Local::now() - chrono::Days::new(n - 1)).timestamp(),
                        ),
                        history_key: Some(app_core::list::HistoryKey {
                            business: "archive".into(),
                            kid: aid,
                        }),
                        danmaku: None,
                        progress: Some(if n == 1 {
                            app_core::list::Progress::Completed
                        } else {
                            app_core::list::Progress::Elapsed(std::time::Duration::from_secs(65))
                        }),
                        badge: None,
                    }
                })
                .collect();
            let watch_later_aids: mobile_client::library::WatchLaterIds = items
                .iter()
                .enumerate()
                .map(|(i, card)| (card.target.key(), NonZeroU64::new(101 + i as u64).unwrap()))
                .collect();
            b.display(
                catalog::Loaded {
                    watch_later_aids,
                    ..catalog::Page { items, next: None }.into()
                },
                Load::Open,
            );
            on_host_event("giligili.testRoute", move |value| {
                if value.as_str() == Some("cloud_history") {
                    b.history
                        .identity
                        .replace(Some(app_core::accounts::Identity::Saved(NonZeroU64::MIN)));
                    b.cloud_history.categories.replace(Some((
                        NonZeroU64::MIN,
                        vec![
                            HistoryFilter::All,
                            HistoryFilter::Pgc,
                            HistoryFilter::Cheese,
                        ],
                    )));
                    b.route.set(section(3));
                } else if value.as_str() == Some("local_history") {
                    b.history
                        .identity
                        .replace(Some(app_core::accounts::Identity::Guest));
                    b.route.set(section(0));
                } else {
                    b.route.set(section(1));
                }
            });
            view()
                .size_full()
                .child(if shell.family == UiFamily::LargeScreen {
                    b.large_workspace()
                } else {
                    b.phone_workspace()
                })
                .child(b.history.dialog(b))
                .child(dynamic(move || b.banner.get().map(text)))
                .child(dynamic(move || match b.sheet.get()? {
                    Sheet::Library(mode) => Some(untracked(|| page(b, mode))),
                    Sheet::WatchLaterBatch => {
                        Some(untracked(|| b.watch_later_batch.batch_sheet(b)))
                    }
                    Sheet::WatchLaterCleanup(mode) => {
                        Some(untracked(|| b.watch_later_batch.cleanup_sheet(b, mode)))
                    }
                    Sheet::CloudHistoryConfirm(clear_all) => {
                        Some(untracked(|| b.cloud_history.confirm_sheet(b, clear_all)))
                    }
                    _ => None,
                }))
        })
    }

    fn library_ui(width: u16, tv: bool) -> Result<(tempfile::TempDir, Headless), String> {
        let private = tempfile::tempdir().unwrap();
        let root = windowed_root::<LibraryParityPage>()
            .app_id("io.github.giligili.library.parity")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs","giligili.testRoute"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(f32::from(width)),
            height: px(780.),
        };
        cfg.support_dir = Some(private.path().join("runtime"));
        cfg.data_dir = Some(private.path().join("state"));
        cfg.host
            .send(
                "giligili.environment",
                json!({"tv":tv,"smallest_width_dp":width,"secure_storage":true,
                    "files":crate::fixture_storage().join("files"),
                    "cache":crate::fixture_storage().join("cache")}),
            )
            .unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render()?;

        Ok((private, ui))
    }

    #[test]
    fn tv_remote_toggles_and_persists_watch_later_auto_remove() -> Result<(), String> {
        use mobile_client::preferences::Preferences;

        let (_private, mut ui) = library_ui(960, true)?;
        let toggle = "id:watch-later-auto-remove";
        ui.wait_for(toggle)?;
        assert!(!ui.screen().accessibility_state(toggle)?.selected);
        ui.send_host_event("giligili.key", json!("up"))?;
        for _ in 0..5 {
            ui.send_host_event("giligili.key", json!("right"))?;
        }
        for (enabled, message) in [(true, "已开启播完自动移出"), (false, "已关闭播完自动移出")]
        {
            ui.send_host_event("giligili.key", json!("ok"))?;
            ui.wait_for(&format!("text:{message}"))?;
            assert_eq!(
                Preferences::load()
                    .map_err(|_| "load preferences")?
                    .watch_later_auto_remove,
                enabled
            );
            assert_eq!(ui.screen().accessibility_state(toggle)?.selected, enabled);
        }
        Ok(())
    }

    #[test]
    fn watch_later_batch_and_cloud_history_controls_work_on_phone_and_tablet() -> Result<(), String>
    {
        for (width, is_tablet) in [(1200u16, true), (390u16, false)] {
            let (_private, mut ui) = library_ui(width, false)?;
            if is_tablet {
                ui.wait_for("id:watch-later-manage")?;
                ui.press("id:watch-later-cleanup")?;
                ui.wait_for("text:清理已看完")?;
                assert!(ui.shows("清理失效") && ui.shows("清空稍后再看"));
                ui.press("text:清理已看完")?;
                ui.wait_for("text:清理已看完的视频？")?;
                ui.send_host_event("giligili.key", json!("back"))?;
                ui.send_host_event("giligili.key", json!("back"))?;
                ui.press("id:watch-later-manage")?;
            } else {
                ui.wait_for("id:library-filters")?;
                ui.press("id:library-filters")?;
                ui.wait_for("text:批量整理待看")?;
                assert!(ui.shows("清理已看完") && ui.shows("清理失效") && ui.shows("清空稍后再看"));
                ui.press("text:批量整理待看")?;
            }

            ui.wait_for("id:watch-later-select-all")?;
            ui.press("id:watch-later-select-all")?;
            ui.wait_for(if is_tablet {
                "text:管理所选 (3)"
            } else {
                "text:已选 3 · 管理"
            })?;
            ui.press("id:watch-later-batch-actions")?;
            ui.wait_for("text:批量删除")?;
            assert!(ui.shows("复制到收藏夹") && ui.shows("移动到收藏夹"));
            ui.send_host_event("giligili.key", json!("back"))?;
            ui.press("id:watch-later-done")?;

            ui.send_host_event("giligili.testRoute", json!("cloud_history"))?;
            ui.wait_for("id:history-source")?;
            assert!(ui.screen().id("id:library-section-0").is_err());
            assert!(ui.screen().id("id:play-list").is_err());
            ui.press("id:history-source")?;
            ui.wait_for("text:记录来源")?;
            assert!(ui.shows("全部") && ui.shows("本机") && ui.shows("云端"));
            ui.back()?;
            ui.wait_for_gone("text:记录来源", std::time::Duration::from_secs(2))?;
            ui.wait_for("id:cloud-history-paused-badge")?;
            assert!(ui.shows("平台记录已暂停"));

            if is_tablet {
                ui.wait_for("id:cloud-history-cat-1")?;
                assert!(ui.shows("番剧") && ui.shows("课堂"));
                ui.wait_for("id:cloud-history-toggle-pause")?;
            } else {
                ui.press("id:history-category")?;
                ui.wait_for("text:记录分类")?;
                assert!(ui.shows("番剧") && ui.shows("课堂"));
                ui.back()?;
                ui.wait_for_gone("text:记录分类", std::time::Duration::from_secs(2))?;
                ui.press("id:library-filters")?;
                ui.wait_for("text:恢复平台观看记录")?;
                assert!(ui.shows("清空全部云端历史"));
                ui.back()?;
                ui.wait_for_gone("text:恢复平台观看记录", std::time::Duration::from_secs(2))?;
            }

            ui.press("id:cloud-history-manage")?;
            ui.wait_for("id:cloud-history-select-all")?;
            ui.press("id:cloud-history-select-completed")?;
            ui.wait_for("text:已选 1 · 删除")?;
            ui.press("id:cloud-history-select-all")?;
            ui.wait_for("text:已选 3 · 删除")?;
            ui.press("id:cloud-history-delete-selected")?;
            ui.wait_for("text:删除所选 3 条云端观看记录？")?;
            ui.send_host_event("giligili.key", json!("back"))?;
            ui.press("id:cloud-history-done")?;
            ui.send_host_event("giligili.testRoute", json!("local_history"))?;
            ui.wait_for("text:仅本机保存")?;
            assert!(ui.screen().id("id:history-source").is_err());
            assert!(ui.screen().id("id:history-category").is_err());
            ui.wait_for("text:今天")?;
            ui.wait_for("text:昨天")?;
            ui.wait_for("text:已看完")?;
            ui.wait_for("text:01:05/10:00")?;
            assert!(ui.screen().id("id:history-select-0").is_err());
            ui.press("id:history-layout")?;
            ui.wait_for("text:更早")?;
            ui.wait_for("text:已看 01:05")?;
            ui.press("id:history-edit")?;
            ui.press("id:history-select-completed")?;
            ui.wait_for("text:已选 1")?;
            ui.press("id:history-select-all")?;
            ui.wait_for("text:已选 3")?;
            ui.press("id:history-delete-selected")?;
            ui.wait_for("text:移除所选观看记录？")?;
            ui.press("id:history-cancel")?;
            ui.wait_for("text:已选 3")?;
            ui.press("id:history-done")?;
            assert!(ui.screen().id("id:history-select-1").is_err());
        }
        Ok(())
    }
}
