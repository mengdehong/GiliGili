use super::*;
enum Item {
    Visit(String, &'static str, bool, Browse),
    AutoRemoveWatchLater,
    Folder(String, bool),
    Subscriptions(String, bool),
    WatchLaterManage,
    WatchLaterCleanup,
    WatchLaterAll,
    WatchLaterBatch,
    WatchLaterDone,
    CloudHistoryTogglePause,
    CloudHistoryManage,
    CloudHistoryClear,
    HistoryMenu(Mode, String),
    HistoryMore,
    Queue,
    Layout,
    Account,
    Clear,
}

const SECTIONS: [usize; 3] = [0, 1, 3];

pub(in crate::features::feed) fn swipe_target(
    swipe: Swipe,
    current: usize,
    secure: bool,
    tv: bool,
) -> Option<usize> {
    let len = if !secure {
        1
    } else if tv {
        3
    } else {
        2
    };
    swipe.index(&SECTIONS[..len], current)
}

fn history_categories_inline(ctx: UiContext, categories: &[HistoryFilter]) -> bool {
    if categories.len() <= 1 {
        return false;
    }
    let width = ctx.workspace_width() - 2. * ctx.grid_margin();
    let needed = categories
        .iter()
        .map(|filter| 24. + 14. * filter.label().chars().count() as f32)
        .sum::<f32>();
    let reserved = if ctx.is_tablet() { 640. } else { 280. };
    width >= needed + reserved
}

pub(in crate::features::feed) fn swipe_history(b: Browser, route: &Browse, swipe: Swipe) {
    if b.shell.tv || b.history.editing.get_untracked() || b.cloud_history.selecting.get_untracked()
    {
        return;
    }
    let Browse::Library(
        Query::History {
            merged,
            category,
            keyword,
        },
        _,
    ) = route
    else {
        return;
    };
    let categories = untracked(|| history_categories(b, *category));
    if !history_categories_inline(b.shell.policy_untracked(), &categories) {
        return;
    }
    if let Some(index) = swipe.index(&categories, *category) {
        b.go(Browse::Library(
            Query::History {
                merged: *merged,
                category: categories[index],
                keyword: keyword.clone(),
            },
            String::new(),
        ));
    }
}

pub(in crate::features::feed) fn history_slide(old: &Browse, new: &Browse) -> Option<f32> {
    let (
        Browse::Library(
            Query::History {
                merged: ma,
                category: ca,
                keyword: ka,
            },
            _,
        ),
        Browse::Library(
            Query::History {
                merged: mb,
                category: cb,
                keyword: kb,
            },
            _,
        ),
    ) = (old, new)
    else {
        return None;
    };
    if ma != mb || ka != kb || ca == cb {
        return None;
    }
    let old_index = HistoryFilter::ALL.iter().position(|item| item == ca)?;
    let new_index = HistoryFilter::ALL.iter().position(|item| item == cb)?;
    let delta = crate::kit::transition::ordered(&old_index, &new_index);
    (delta != 0.).then_some(delta)
}

fn history_items(b: Browser, route: &Browse, has_items: bool) -> Vec<Item> {
    let mut rows = Vec::new();
    let ctx = b.shell.policy();
    let source = HistorySource::current(route);
    if b.history_account() || source != HistorySource::Local {
        rows.push(Item::HistoryMenu(
            Mode::HistorySource,
            format!("来源 · {}", source.label()),
        ));
    }
    let width = ctx.workspace_width() - 2. * ctx.grid_margin();
    if let Browse::Library(
        Query::History {
            merged,
            category,
            keyword,
        },
        _,
    ) = route
    {
        let categories = history_categories(b, *category);
        if categories.len() > 1 {
            if !history_categories_inline(ctx, &categories) {
                rows.push(Item::HistoryMenu(
                    Mode::HistoryCategory,
                    format!("分类 · {}", category.label()),
                ));
            } else {
                for (i, filter) in categories.into_iter().enumerate() {
                    rows.push(Item::Visit(
                        format!("cloud-history-cat-{i}"),
                        filter.label(),
                        *category == filter,
                        Browse::Library(
                            Query::History {
                                merged: *merged,
                                category: filter,
                                keyword: keyword.clone(),
                            },
                            String::new(),
                        ),
                    ));
                }
            }
        }
    }
    if ctx.is_tablet() && has_items {
        rows.push(Item::Layout);
    }
    if b.shell.caps.secure_storage {
        if cloud_history(route) {
            let compact = ctx.is_phone() || width < 680.;
            if ctx.is_tablet() && has_items && b.cloud_history.can_manage(b) {
                rows.push(Item::CloudHistoryManage);
            }
            if compact {
                rows.push(Item::HistoryMore);
            } else {
                rows.push(Item::CloudHistoryTogglePause);
                if source == HistorySource::Cloud && has_items && b.cloud_history.can_manage(b) {
                    rows.push(Item::CloudHistoryClear);
                }
            }
        }
        rows.push(Item::Account);
    }
    if ctx.is_tablet() && matches!(route, Browse::History(s) if s.is_empty()) && has_items {
        rows.push(Item::Clear);
    }
    rows
}

fn items(b: Browser, route: &Browse, queue: bool) -> Vec<Item> {
    if watch_later(route) && b.watch_later_batch.selecting.get() {
        return vec![
            Item::WatchLaterAll,
            Item::WatchLaterBatch,
            Item::WatchLaterDone,
        ];
    }
    if !b.shell.tv && history(route) {
        return history_items(b, route, queue);
    }
    let mut rows = vec![];
    let tv = b.shell.policy_untracked().is_tv();
    match route {
        Browse::Library(
            query @ Query::Favorites {
                folder,
                order,
                keyword,
            },
            name,
        ) => {
            rows.push(Item::Folder(
                if name.is_empty() {
                    query.label().into()
                } else {
                    name.clone()
                },
                true,
            ));
            if tv {
                rows.push(Item::Subscriptions("订阅合集".into(), false));
            }
            for (i, sort) in Sort::ALL.iter().copied().enumerate() {
                rows.push(Item::Visit(
                    format!("favorite-order-{i}"),
                    sort.label(),
                    sort == *order,
                    Browse::Library(
                        Query::Favorites {
                            folder: *folder,
                            order: sort,
                            keyword: keyword.clone(),
                        },
                        name.clone(),
                    ),
                ));
            }
        }
        Browse::Library(Query::Collection(c), name) => {
            rows.push(Item::Folder("我的收藏夹".into(), false));
            if tv {
                rows.push(Item::Subscriptions(
                    if name.is_empty() {
                        "订阅合集".into()
                    } else {
                        name.clone()
                    },
                    true,
                ));
            }
            if c.season() {
                for (i, (reverse, label)) in
                    [(false, "正序"), (true, "倒序")].into_iter().enumerate()
                {
                    rows.push(Item::Visit(
                        format!("favorite-order-{i}"),
                        label,
                        c.reverse == reverse,
                        Browse::Library(
                            Query::Collection(library::Collection {
                                reverse,
                                ..c.clone()
                            }),
                            name.clone(),
                        ),
                    ));
                }
            } else {
                for (i, sort) in Sort::ALL.iter().copied().enumerate() {
                    rows.push(Item::Visit(
                        format!("favorite-order-{i}"),
                        sort.label(),
                        sort == c.order,
                        Browse::Library(
                            Query::Collection(library::Collection {
                                order: sort,
                                ..c.clone()
                            }),
                            name.clone(),
                        ),
                    ));
                }
            }
        }
        _ => {
            for i in SECTIONS {
                if i >= sections(b.shell.caps.secure_storage) || (!tv && i == 3) {
                    continue;
                }
                let active = controls(route, b.shell.caps.secure_storage)
                    .is_some_and(|(active, _)| active == i);
                rows.push(Item::Visit(
                    format!("library-section-{i}"),
                    if tv { LABELS[i] } else { PHONE_LABELS[i] },
                    active,
                    section(i),
                ));
            }
            if let Browse::Library(
                Query::WatchLater {
                    unfinished,
                    oldest,
                    keyword,
                },
                _,
            ) = route
            {
                for (i, (title, active, remaining, reverse)) in [
                    ("未看完", *unfinished, !*unfinished, *oldest),
                    ("最近添加", !*oldest, *unfinished, false),
                    ("最早添加", *oldest, *unfinished, true),
                ]
                .into_iter()
                .enumerate()
                {
                    rows.push(Item::Visit(
                        format!("watch-later-{i}"),
                        title,
                        active,
                        Browse::Library(
                            Query::WatchLater {
                                unfinished: remaining,
                                oldest: reverse,
                                keyword: keyword.clone(),
                            },
                            String::new(),
                        ),
                    ));
                }
                if b.shell.tv && b.shell.caps.secure_storage {
                    rows.push(Item::AutoRemoveWatchLater);
                }
                if b.shell.policy_untracked().is_tablet() && b.shell.caps.secure_storage {
                    if queue {
                        rows.push(Item::WatchLaterManage);
                    }
                    rows.push(Item::WatchLaterCleanup);
                }
            } else if let Browse::Library(
                Query::History {
                    category,
                    keyword,
                    merged,
                },
                _,
            ) = route
            {
                for (i, filter) in HistoryFilter::ALL.into_iter().enumerate() {
                    rows.push(Item::Visit(
                        format!("cloud-history-cat-{i}"),
                        filter.label(),
                        *category == filter,
                        Browse::Library(
                            Query::History {
                                merged: *merged,
                                category: filter,
                                keyword: keyword.clone(),
                            },
                            String::new(),
                        ),
                    ));
                }
            }
        }
    }
    if queue {
        rows.push(Item::Queue);
    }
    rows
}

pub(super) fn range(b: Browser, route: &Browse, queue: bool) -> Option<(usize, usize)> {
    let entries = untracked(|| items(b, route, queue));
    Some((
        entries
            .iter()
            .position(|i| {
                matches!(
                    i,
                    Item::Folder(_, true)
                        | Item::Subscriptions(_, true)
                        | Item::Visit(_, _, true, _)
                )
            })
            .unwrap_or(0),
        entries.len().checked_sub(1)?,
    ))
}

pub(super) fn activate(b: Browser, index: usize) {
    let route = b.route.get_untracked();
    let queue = b.count.get_untracked() > 0 && !b.history.editing.get_untracked();
    if let Some(item) = untracked(|| items(b, &route, queue)).into_iter().nth(index) {
        match item {
            Item::Visit(_, _, _, Browse::History(_)) if !b.shell.tv => b.history_page(),
            Item::Visit(id, _, selected, next) if !selected || id == "watch-later-0" => b.go(next),
            Item::AutoRemoveWatchLater => b.toggle_watch_later_auto_remove(),
            Item::Folder(_, _) => b.sheet.set(Some(Sheet::Library(Mode::Folders))),
            Item::Subscriptions(_, _) => b.sheet.set(Some(Sheet::Library(Mode::Subscriptions))),
            Item::WatchLaterManage => {
                b.watch_later_batch.enter(b);
                b.focus.set(Focus::Filter(0));
            }
            Item::WatchLaterCleanup => b.sheet.set(Some(Sheet::WatchLaterCleanup(None))),
            Item::WatchLaterAll => b.watch_later_batch.select_all(b),
            Item::WatchLaterBatch => {
                if b.watch_later_batch
                    .selected
                    .with_untracked(|s| !s.is_empty())
                {
                    b.sheet.set(Some(Sheet::WatchLaterBatch));
                }
            }
            Item::WatchLaterDone => {
                b.watch_later_batch.finish();
                b.focus.set(Focus::Filter(0));
            }
            Item::CloudHistoryTogglePause => b.cloud_history.toggle_paused(b),
            Item::CloudHistoryManage => {
                b.cloud_history.enter(b);
                b.focus.set(Focus::Card(0));
            }
            Item::CloudHistoryClear => b.sheet.set(Some(Sheet::CloudHistoryConfirm(true))),
            Item::HistoryMenu(mode, _) => b.sheet.set(Some(Sheet::Library(mode))),
            Item::HistoryMore => b.sheet.set(Some(Sheet::Library(Mode::Auto))),
            Item::Queue => b.offer_queue(None),
            Item::Account => b.sheet.set(Some(Sheet::AccountFor(
                app_core::accounts::Purpose::History,
            ))),
            Item::Clear => b.history.ask(None),
            Item::Layout => {
                let first = b.visible.get().map_or(0, |(first, _)| first);
                b.history.list_mode.update(|list| *list = !*list);
                b.restore.start(async move {
                    next_frame().await;
                    if first < b.count.get_untracked() {
                        b.scroll_to_card(first, 0., 0.);
                    }
                });
            }
            _ => {}
        }
    }
}

pub(in crate::features::feed) fn large_bar(b: Browser) -> View {
    view().flex_none().child(
        when(
            move || b.shell.policy().is_tablet() && b.route.with(history),
            move || {
                when(b.history.editing, move || b.history.batch(b))
                    .otherwise(move || b.cloud_history.phone_strip(b))
            },
        )
        .otherwise(move || filters_bar(b)),
    )
}

pub(super) fn filters_bar(b: Browser) -> View {
    let bar = crate::kit::navigation::SectionBar::new(b.shell);
    bar.view(
        move || {
            if b.shell.policy().is_phone() {
                b.left_inset() + 4.
            } else if b.shell.policy().is_tablet() && b.route.with(history) {
                b.shell.policy().grid_margin()
            } else {
                b.geometry.get().margin + TileMetrics::INSET
            }
        },
        dynamic(move || {
            let entries = items(
                b,
                &b.route.get(),
                b.count.get() > 0 && !b.history.editing.get(),
            );
            let mut line = bar.line();
            if !b.shell.tv
                && b.route.with(history)
                && !b.history_account()
                && !b.route.with(cloud_history)
            {
                line = line.child(
                    text("仅本机保存")
                        .test_id("history-local-only")
                        .number_of_lines(1)
                        .text_size(px(13.))
                        .text_color(tokens::MUTED),
                );
            }
            let mut pushed_spacer = false;
            for (i, item) in entries.into_iter().enumerate() {
                let focused = move || b.focused(Focus::Filter(i));
                let press = move || {
                    b.shell.note_touch_input();
                    select(b, i);
                };
                match item {
                    Item::Queue => line = line.child(playlist::button(b, i)),
                    Item::WatchLaterManage => {
                        if !pushed_spacer {
                            pushed_spacer = true;
                            line = line.child(view().flex_1());
                        }
                        line = line.child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                "批量管理",
                                focused,
                                || false,
                                press,
                            )
                            .test_id("watch-later-manage"),
                        );
                    }
                    Item::WatchLaterCleanup => {
                        if !pushed_spacer {
                            pushed_spacer = true;
                            line = line.child(view().flex_1());
                        }
                        line = line.child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                "清理",
                                focused,
                                || false,
                                press,
                            )
                            .test_id("watch-later-cleanup"),
                        );
                    }
                    Item::WatchLaterAll => {
                        line = line.child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                if b.watch_later_batch.all_selected(b) {
                                    "取消全选"
                                } else {
                                    "全选已加载"
                                },
                                focused,
                                || false,
                                press,
                            )
                            .test_id("watch-later-select-all"),
                        );
                    }
                    Item::WatchLaterBatch => {
                        let count = b.watch_later_batch.selected.with(HashSet::len);
                        line = line.child(view().flex_1()).child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                format!("管理所选 ({count})"),
                                focused,
                                || false,
                                press,
                            )
                            .disabled(move || count == 0)
                            .opacity(if count == 0 { 0.45_f32 } else { 1.0_f32 })
                            .test_id("watch-later-batch-actions"),
                        );
                    }
                    Item::WatchLaterDone => {
                        line = line.child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                "完成",
                                focused,
                                || false,
                                press,
                            )
                            .test_id("watch-later-done"),
                        );
                    }
                    Item::CloudHistoryTogglePause => {
                        if !pushed_spacer {
                            pushed_spacer = true;
                            line = line.child(view().flex_1());
                        }
                        let paused = b.cloud_history.paused.get() == Some(true);
                        let toggling = b.cloud_history.toggling.get();
                        line = line.child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                if paused {
                                    "恢复平台观看记录"
                                } else {
                                    "暂停平台观看记录"
                                },
                                focused,
                                move || paused,
                                press,
                            )
                            .disabled(move || toggling)
                            .test_id("cloud-history-toggle-pause"),
                        );
                    }
                    Item::CloudHistoryManage => {
                        if !pushed_spacer {
                            pushed_spacer = true;
                            line = line.child(view().flex_1());
                        }
                        line = line.child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                "批量管理",
                                focused,
                                || false,
                                press,
                            )
                            .test_id("cloud-history-manage"),
                        );
                    }
                    Item::CloudHistoryClear => {
                        line = line.child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                "清空",
                                focused,
                                || false,
                                press,
                            )
                            .test_id("cloud-history-clear-all"),
                        );
                    }
                    Item::HistoryMenu(mode, title) => {
                        let id = if mode == Mode::HistorySource {
                            "history-source"
                        } else {
                            "history-category"
                        };
                        line = line.child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                title,
                                focused,
                                || false,
                                press,
                            )
                            .child(icon(CHEVRON_DOWN, 13., || tokens::MUTED.rgba()))
                            .test_id(id),
                        );
                    }
                    Item::HistoryMore => {
                        if !pushed_spacer {
                            pushed_spacer = true;
                            line = line.child(view().flex_1());
                        }
                        line = line.child(
                            crate::kit::controls::sized_icon_button(
                                b.shell.ui_ctx,
                                MORE_HORIZ,
                                "记录选项",
                                36.,
                                focused,
                                || false,
                                press,
                            )
                            .test_id("library-filters"),
                        );
                    }
                    Item::Layout => {
                        let list = b.history.list_mode.get();
                        if !pushed_spacer {
                            pushed_spacer = true;
                            line = line.child(view().flex_1());
                        }
                        line = line.child(
                            crate::kit::controls::sized_icon_button(
                                b.shell.ui_ctx,
                                if list { MEDIA_IMAGE } else { LIST },
                                if list { "网格视图" } else { "列表视图" },
                                36.,
                                focused,
                                || false,
                                press,
                            )
                            .test_id("history-layout"),
                        );
                    }
                    Item::Account => {
                        if !pushed_spacer {
                            pushed_spacer = true;
                            line = line.child(view().flex_1());
                        }
                        let account = if b.shell.policy().is_phone() && b.history_account() {
                            crate::kit::controls::sized_icon_button(
                                b.shell.ui_ctx,
                                PROFILE,
                                "切换同步账号",
                                36.,
                                focused,
                                || false,
                                press,
                            )
                        } else {
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                "切换同步账号",
                                focused,
                                || false,
                                press,
                            )
                        };
                        line = line.child(account.test_id("history-account"));
                    }
                    Item::Clear => {
                        line = line.child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                "清空",
                                focused,
                                || false,
                                press,
                            )
                            .test_id("history-clear-all"),
                        );
                    }
                    Item::Folder(title, active) => {
                        line = line.child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                title,
                                focused,
                                move || active,
                                move || {
                                    b.shell.note_touch_input();
                                    select(b, i);
                                },
                            )
                            .child(icon(CHEVRON_DOWN, 13., move || {
                                if active {
                                    tokens::ACCENT.rgba()
                                } else {
                                    tokens::MUTED.rgba()
                                }
                            }))
                            .test_id("library-filters"),
                        )
                    }
                    Item::AutoRemoveWatchLater => {
                        let enabled = b.shell.preferences.with(|p| p.watch_later_auto_remove);
                        line = line.child(bar.divider()).child(bar.tab(
                            "watch-later-auto-remove",
                            "播完自动移出",
                            enabled,
                            focused,
                            move || select(b, i),
                        ));
                    }
                    Item::Subscriptions(title, active) => {
                        line = line.child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                title,
                                focused,
                                move || active,
                                move || {
                                    b.shell.note_touch_input();
                                    select(b, i);
                                },
                            )
                            .child(icon(CHEVRON_DOWN, 13., move || {
                                if active {
                                    tokens::ACCENT.rgba()
                                } else {
                                    tokens::MUTED.rgba()
                                }
                            }))
                            .test_id("library-subscriptions"),
                        )
                    }
                    Item::Visit(id, title, active, _) => {
                        if id == "watch-later-0"
                            || id == "favorite-order-0"
                            || id == "cloud-history-cat-0"
                        {
                            line = line.child(bar.divider());
                        }
                        line =
                            line.child(bar.tab(&id, title, active, focused, move || select(b, i)));
                    }
                }
            }
            if !b.shell.tv
                && b.route.with(cloud_history)
                && b.cloud_history.paused.get() == Some(true)
            {
                line = line.child(b.cloud_history.paused_badge());
            }
            line
        }),
    )
    .bind_test_id(move || {
        if !b.shell.tv && b.route.with(history) {
            "history-filters".to_owned()
        } else {
            "library-sections".to_owned()
        }
    })
}
