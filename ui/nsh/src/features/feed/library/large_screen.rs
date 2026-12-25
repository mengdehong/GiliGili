use super::*;
enum Item {
    Visit(String, &'static str, bool, Browse),
    Folder(String),
    Queue,
    Layout,
    Account,
    Clear,
}

const SECTIONS: [usize; 4] = [0, 1, 2, 4];

pub(in crate::features::feed) fn swipe_target(
    swipe: Swipe,
    current: usize,
    secure: bool,
) -> Option<usize> {
    swipe.index(&SECTIONS[..if secure { 4 } else { 2 }], current)
}

fn items(b: Browser, route: &Browse, queue: bool) -> Vec<Item> {
    let mut rows = vec![];
    match route {
        Browse::Library(
            query @ Query::Favorites {
                folder,
                order,
                keyword,
            },
            name,
        ) => {
            rows.push(Item::Folder(if name.is_empty() {
                query.label().into()
            } else {
                name.clone()
            }));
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
        _ => {
            for i in SECTIONS {
                if i >= sections(b.shell.secure_storage) {
                    continue;
                }
                let active =
                    controls(route, b.shell.secure_storage).is_some_and(|(active, _)| active == i);
                rows.push(Item::Visit(
                    format!("library-section-{i}"),
                    LABELS[i],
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
            }
        }
    }
    if b.shell.policy_untracked().is_tablet() && history(route) {
        if queue {
            rows.push(Item::Layout);
        }
        if b.shell.secure_storage {
            rows.push(Item::Account);
        }
        if matches!(route,Browse::History(s) if s.is_empty()) && queue {
            rows.push(Item::Clear);
        }
    }
    if queue {
        rows.push(Item::Queue);
    }
    rows
}

pub(super) fn range(b: Browser, route: &Browse, queue: bool) -> (usize, usize) {
    let entries = items(b, route, queue);
    (
        entries
            .iter()
            .position(|i| matches!(i, Item::Visit(_, _, true, _)))
            .unwrap_or(0),
        entries.len() - 1,
    )
}

pub(super) fn activate(b: Browser, index: usize) {
    let route = b.route.get_untracked();
    let queue = b.count.get_untracked() > 0 && !b.history.editing.get_untracked();
    if let Some(item) = items(b, &route, queue).into_iter().nth(index) {
        match item {
            Item::Visit(id, _, selected, next) if !selected || id == "watch-later-0" => b.go(next),
            Item::Folder(_) => b.sheet.set(Some(Sheet::Library)),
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
                        b.list
                            .scroll_to_index(first as u32, Percentage(0.), px(0.), false);
                    }
                });
            }
            _ => {}
        }
    }
}

pub(in crate::features::feed) fn large_bar(b: Browser) -> View {
    let bar = crate::kit::navigation::SectionBar::new(b.shell);
    bar.view(
        move || {
            if b.shell.policy().is_tablet() && b.route.with(history) {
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
            for (i, item) in entries.into_iter().enumerate() {
                let focused = move || b.focused(Focus::Filter(i));
                match item {
                    Item::Queue => line = line.child(playlist::button(b, i)),
                    Item::Layout => {
                        let list = b.history.list_mode.get();
                        line = line.child(view().flex_1()).child(
                            crate::kit::controls::sized_icon_button(
                                b.shell.ui_ctx,
                                if list { MEDIA_IMAGE } else { LIST },
                                if list { "网格视图" } else { "列表视图" },
                                36.,
                                focused,
                                || false,
                                move || {
                                    b.shell.note_touch_input();
                                    select(b, i);
                                },
                            )
                            .test_id("history-layout"),
                        );
                    }
                    Item::Account => {
                        line = line.child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                "切换同步账号",
                                focused,
                                || false,
                                move || {
                                    b.shell.note_touch_input();
                                    select(b, i);
                                },
                            )
                            .test_id("history-account"),
                        );
                    }
                    Item::Clear => {
                        line = line.child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                "清空",
                                focused,
                                || false,
                                move || {
                                    b.shell.note_touch_input();
                                    select(b, i);
                                },
                            )
                            .test_id("history-clear-all"),
                        );
                    }
                    Item::Folder(title) => {
                        line = line.child(
                            crate::kit::controls::pill_button(
                                b.shell.ui_ctx,
                                None,
                                title,
                                focused,
                                || false,
                                move || {
                                    b.shell.note_touch_input();
                                    select(b, i);
                                },
                            )
                            .child(icon(CHEVRON_DOWN, 13., || tokens::MUTED.rgba()))
                            .test_id("library-filters"),
                        )
                    }
                    Item::Visit(id, title, active, _) => {
                        if id == "watch-later-0" || id == "favorite-order-0" {
                            line = line.child(bar.divider());
                        }
                        line =
                            line.child(bar.tab(&id, title, active, focused, move || select(b, i)));
                    }
                }
            }
            line
        }),
    )
    .test_id("library-sections")
}
