//! Device and account libraries share the grid, but keep different query,
//! permission and mutation paths.
pub(super) mod favorites;
mod large_screen;
use super::*;
use crate::{
    picker::{Choice, Picker},
    tokens,
};
pub(super) use large_screen::{large_bar, swipe_target};
use mobile_client::library::{self, Query, Sort};

const LABELS: [&str; 5] = ["本机历史", "本机片单", "稍后再看", "收藏夹", "云端历史"];
const SHORT: [&str; 5] = ["本机", "片单", "稍后", "收藏", "云端"];

impl Browser {
    pub(super) fn saved_changed(
        self,
        id: app_core::links::Bvid,
        state: mobile_client::saved::State,
    ) {
        for pages in [self.previous, self.forward] {
            pages.with(|origins| {
                for entry in origins {
                    if matches!(entry.grid.route, Browse::Saved(_)) {
                        entry.grid.rows = Rows::default();
                    }
                }
            });
        }
        if !matches!(self.route.get_untracked(), Browse::Saved(_))
            || self.history.identity.get() != Some(state.identity)
        {
            return;
        }
        if state.present || self.loading.get_untracked() {
            self.fetch(Load::Refresh);
            return;
        }
        self.remove_cards(|item| {
            matches!(&item.target, Target::Online(link) if link.id.bvid().as_deref() == Some(&id))
        });
    }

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
        if !change.hidden || self.loading.get_untracked() || self.route.with_untracked(posts) {
            self.reset_grid();
            self.fetch(Load::Open);
            return;
        }
        self.request.cancel();
        self.loading.set(false);
        self.refreshing.set(false);
        self.remove_cards(|card| card.owner_id == Some(change.uid));
    }

    fn remove_cards(self, remove: impl Fn(&Card) -> bool) {
        let (removed, count, more, related) = self.rows.with(|rows| {
            let related = rows.related.as_ref().is_some_and(|item| remove(item));
            if related && let Some(card) = rows.related.take() {
                rows.keys.remove(&card.target.key());
            }
            let mut removed = Vec::new();
            let mut index = 0;
            rows.items.retain(|card| {
                let drop = remove(card);
                if drop {
                    rows.keys.remove(&card.target.key());
                    removed.push(index);
                }
                index += 1;
                !drop
            });
            (removed, rows.items.len(), rows.next.is_some(), related)
        });
        if related && matches!(self.focus.get_untracked(), Focus::Related(_)) {
            self.focus.set(Focus::Card(0));
        }
        if removed.is_empty() && !related {
            return;
        }
        let restore = |i: usize| {
            i.saturating_sub(removed.partition_point(|&at| at < i))
                .min(count.saturating_sub(1))
        };
        if let Focus::Card(i) = self.focus.get_untracked() {
            let next = restore(i);
            self.focus.set(Focus::Card(next));
            if count > 0 && self.shell.keys.get_untracked() {
                self.restore.start(async move {
                    next_frame().await;
                    self.list
                        .scroll_to_index(next as u32, Percentage(0.4), px(0.), false);
                });
            }
        }
        self.anchor.replace(restore(self.anchor.get()));
        self.revision.update(|n| *n += 1);
        self.count.set(count);
        if count == 0 && more {
            self.fetch(Load::More);
        }
    }
}

pub(super) fn history(route: &Browse) -> bool {
    matches!(
        route,
        Browse::History(_) | Browse::Library(Query::History { .. }, _)
    )
}

pub(super) fn keyword(route: &Browse) -> Option<&str> {
    match route {
        Browse::Saved(q) | Browse::History(q) => Some(q),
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
        Browse::Saved(_) => Browse::Saved(value),
        Browse::History(_) => Browse::History(value),
        Browse::Library(q, name) => Browse::Library(q.with_keyword(&value), name),
        route => route,
    }
}

pub(super) fn reset_account(route: &Browse) -> Option<Browse> {
    match route {
        Browse::Saved(_) => Some(Browse::Saved(String::new())),
        Browse::History(_) => Some(Browse::History(String::new())),
        Browse::Library(query, _) => Some(section(active(query))),
        _ => None,
    }
}

fn active(q: &Query) -> usize {
    match q {
        Query::WatchLater { .. } => 2,
        Query::Favorites { .. } | Query::Collection(_) | Query::Category(_) => 3,
        Query::History { .. } => 4,
    }
}

pub(super) fn section(index: usize) -> Browse {
    match index {
        1 => Browse::Saved(String::new()),
        2 => Browse::Library(Query::default(), String::new()),
        3 => Browse::Library(
            Query::Favorites {
                folder: None,
                order: Sort::Added,
                keyword: String::new(),
            },
            String::new(),
        ),
        4 => Browse::Library(
            Query::History {
                keyword: String::new(),
            },
            String::new(),
        ),
        _ => Browse::History(String::new()),
    }
}

pub(super) fn heading(route: &Browse) -> String {
    let title = match route {
        Browse::Saved(_) => LABELS[1].to_owned(),
        Browse::History(_) => LABELS[0].to_owned(),
        Browse::Library(q, folder) => {
            let mut title = if folder.is_empty() {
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
        Browse::Library(Query::WatchLater { .. } | Query::Favorites { .. }, _)
    )
}

pub(super) fn sections(secure: bool) -> usize {
    if secure { LABELS.len() } else { 2 }
}

pub(super) fn controls(route: &Browse, secure: bool) -> Option<(usize, usize)> {
    let current = match route {
        Browse::History(_) => 0,
        Browse::Saved(_) => 1,
        Browse::Library(q, _) => active(q),
        _ => return None,
    };
    Some((current, sections(secure) + usize::from(configurable(route))))
}

pub(super) fn focus_range(b: Browser, route: &Browse) -> Option<(usize, usize)> {
    if favorites::active(b.shell.policy_untracked(), route) {
        return Some(b.favorites.range(b, route));
    }
    let (current, end) = controls(route, b.shell.secure_storage)?;
    let queue = b.count.get_untracked() > 0 && !b.history.editing.get_untracked();
    if b.shell.family == UiFamily::LargeScreen {
        return Some(large_screen::range(b, route, queue));
    }
    Some((current, end - usize::from(!queue)))
}

pub(super) fn select(b: Browser, index: usize) {
    if b.route
        .with_untracked(|r| favorites::active(b.shell.policy_untracked(), r))
    {
        return b.favorites.activate(b, index);
    }
    if b.shell.family == UiFamily::LargeScreen {
        return large_screen::activate(b, index);
    }
    let route = b.route.get_untracked();
    let Some((current, last)) = controls(&route, b.shell.secure_storage) else {
        return;
    };
    if index == last && b.count.get_untracked() > 0 && !b.history.editing.get_untracked() {
        b.offer_queue(None);
    } else if index >= sections(b.shell.secure_storage) || index == current && configurable(&route)
    {
        b.sheet.set(Some(Sheet::Library));
    } else {
        b.go(section(index));
    }
}

pub(super) fn bar(b: Browser, inline: bool) -> View {
    let ctx = b.shell.ui_ctx;
    let secure = b.shell.secure_storage;
    let count = sections(secure);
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
        .h(move || {
            px(if inline {
                ctx.get().top_bar_height() - 2.
            } else if ctx.get().is_tv() {
                56.
            } else {
                46.
            })
        })
        .bg(tokens::CHROME)
        .when(!inline, |v| v.border_b_1())
        .border_color(tokens::hairline)
        .pl(move || px(b.left_inset() + if compact() { 4. } else { 14. }))
        .pr(move || px(ctx.get().overscan_padding().right + if compact() { 4. } else { 14. }))
        .gap(move || px(if compact() { 2. } else { 6. }))
        .child((0..count).map(move |i| {
            let focused = move || b.focused(Focus::Filter(i));
            let is_active = move || active() == i;
            crate::kit::tabs::section_tab(
                b.shell,
                move || {
                    if compact() && secure {
                        SHORT[i]
                    } else {
                        LABELS[i]
                    }
                },
                is_active,
                focused,
                move || select(b, i),
            )
            .label(LABELS[i])
            .test_id(&format!("library-section-{i}"))
        }))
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
            let last = b.route.with(|r| controls(r, secure).map_or(count, |f| f.1));
            (b.count.get() > 0 && !b.history.editing.get()).then(|| playlist::button(b, last))
        }))
}

#[derive(Clone)]
enum Action {
    Go(Query, String),
    ChooseFolder,
}

#[derive(Clone, Copy)]
struct SheetState {
    b: Browser,
    picker: Picker,
    task: Task,
    rows: Stored<Vec<Action>>,
    folder: Signal<bool>,
    loading: Signal<bool>,
    error: Signal<Option<String>>,
}

pub(super) fn page(b: Browser) -> View {
    let p = SheetState {
        b,
        picker: Picker::for_shell(b.shell),
        task: Task::new(),
        rows: stored(vec![]),
        folder: signal(false),
        loading: signal(false),
        error: signal(None),
    };
    if let Browse::Library(Query::Collection(c), name) = b.route.get_untracked() {
        p.order(c, name)
    } else if b.shell.family == UiFamily::LargeScreen {
        p.folders()
    } else {
        p.root()
    }
    let back = move || p.back();
    let choose = move |index| p.choose(index);
    on_back_press(move || {
        back();
        true
    });
    on_host_event("giligili.key", move |e| {
        if let Some(key) = e.as_str() {
            if p.loading.get_untracked() || p.error.get_untracked().is_some() {
                if matches!(key, "left" | "back") {
                    back();
                } else if key == "ok" && !p.loading.get_untracked() {
                    p.folders();
                }
            } else {
                p.picker.key(key, back, choose);
            }
        }
    });
    view().absolute().inset_0().child(
        when(
            move || !p.loading.get() && p.error.get().is_none(),
            move || p.picker.view(back, choose),
        )
        .otherwise(move || {
            crate::kit::status::pending_choices(
                b.shell,
                "收藏夹",
                "正在读取收藏夹…",
                move || p.error.get(),
                back,
                ("重试", move || p.folders()),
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
                let rows = vec![
                    (
                        Choice::toggle("仅显示未看完", unfinished),
                        go(!unfinished, oldest),
                    ),
                    (Choice::new("最近添加", "", !oldest), go(unfinished, false)),
                    (Choice::new("最早添加", "", oldest), go(unfinished, true)),
                ];
                self.show("稍后再看", rows, Some(0));
            }
            Query::Favorites {
                folder: key,
                order,
                keyword,
            } => {
                let mut rows = vec![(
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
                )];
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
            _ => {}
        }
    }
    fn folders(self) {
        if self.b.locked.get_untracked() {
            self.b.sheet.set(Some(Sheet::Account));
            return;
        }
        let Browse::Library(
            Query::Favorites {
                folder,
                order,
                keyword,
            },
            _,
        ) = self.b.route.get_untracked()
        else {
            return;
        };
        self.folder.set(true);
        self.loading.set(true);
        self.error.set(None);
        self.b.shell.load(
            self.task,
            Priority::Interactive,
            library::folders,
            move |result| {
                self.loading.set(false);
                match result {
                    Ok(items) => {
                        let query = |key| Query::Favorites {
                            folder: key,
                            order,
                            keyword: keyword.clone(),
                        };
                        let mut rows = Vec::new();
                        if !keyword.is_empty() {
                            let all = query(None);
                            rows.push((
                                Choice::new(all.label(), "", folder.is_none()),
                                Action::Go(all, String::new()),
                            ));
                        }
                        rows.extend(items.into_iter().take(1024).map(|item| {
                            (
                                Choice::new(
                                    item.title.clone(),
                                    format!("{} 条", item.count),
                                    folder.map_or(keyword.is_empty() && item.is_default, |key| {
                                        key == item.key
                                    }),
                                ),
                                Action::Go(query(Some(item.key)), item.title),
                            )
                        }));
                        self.show("选择收藏夹", rows, None);
                    }
                    Err(e) if e.needs_sign_in() => self.b.sheet.set(Some(Sheet::Account)),
                    Err(e) => self.error.set(Some(describe(&e))),
                }
            },
        );
    }
    fn back(self) {
        if self.folder.get_untracked() && self.b.shell.family == UiFamily::Phone {
            self.root();
        } else {
            self.b.sheet.set(None);
        }
    }
    fn choose(self, index: usize) {
        match self.rows.with(|v| v.get(index).cloned()) {
            Some(Action::Go(q, name)) => {
                self.b.sheet.set(None);
                self.b.go(Browse::Library(q, name));
            }
            Some(Action::ChooseFolder) => self.folders(),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_only_hosts_offer_local_sections_and_online_filters_do_not_change_scope() {
        assert_eq!(controls(&section(0), false), Some((0, 2)));
        assert_eq!(controls(&section(1), true), Some((1, 5)));
        assert_eq!(controls(&section(2), true), Some((2, 6)));
        assert_eq!(heading(&section(3)), "默认收藏夹");
        let searched = with_keyword(section(3), "  test ");
        assert_eq!(keyword(&searched), Some("test"));
        assert_eq!(heading(&searched), "全部收藏  ·  test");
        assert_eq!(heading(&with_keyword(searched.clone(), "")), "默认收藏夹");
        assert!(reset_account(&searched) == Some(section(3)));
        assert_eq!(controls(&section(4), true), Some((4, 5)));
        assert!(keyword(&Browse::default()).is_none());
    }
}
