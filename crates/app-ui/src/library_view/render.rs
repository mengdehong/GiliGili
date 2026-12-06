use app_core::list::{
    AddedOrder, ListItem, ListKey, Progress, WatchLaterCleanup, WatchLaterFilter,
    WatchLaterTransfer,
};
use chrono::Local;
use gpui_kit::{
    Context, Div, FontWeight, ObjectFit, WeakEntity, Window,
    accesskit::Role,
    assets::IconName,
    component::{
        Disableable, Selectable, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        menu::{ContextMenuExt, DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};

use crate::{
    gallery::{VideoCardMenu, VideoCreator},
    ui::{self, AuthGateEmptyState, Read, browse::FilterBar, page::*, settings::settings_switch},
    watch_sync::{self, Status},
};

use super::{Append, Contents, LibraryEvent, LibraryList, LibraryView, actions::Change};

impl LibraryView {
    fn filters(&self, cx: &Context<Self>) -> FilterBar {
        let row = FilterBar::wrapping();
        match self.list {
            LibraryList::History => row.filter(self.history_filter(cx)),
            LibraryList::WatchLater => {
                let filters = [WatchLaterFilter::All, WatchLaterFilter::Unfinished];
                let filter = segmented_filter("watch-later-filter")
                    .children(["全部", "未看完"])
                    .selected_index(usize::from(
                        self.watch_later.filter == WatchLaterFilter::Unfinished,
                    ))
                    .on_click(cx.listener(move |view, &index, _, cx| {
                        if !view.actions.working() && view.watch_later.filter != filters[index] {
                            view.watch_later.filter = filters[index];
                            view.submit(cx);
                        }
                    }));
                let current = self.watch_later.order;
                let label = match current {
                    AddedOrder::Newest => "最近添加",
                    AddedOrder::Oldest => "最早添加",
                };
                let view = cx.weak_entity();
                row.filter(filter).filter(
                    Button::new("watch-later-order")
                        .ghost()
                        .small()
                        .label(label)
                        .dropdown_caret(true)
                        .disabled(self.actions.working())
                        .dropdown_menu(move |menu, _, _| {
                            [
                                (AddedOrder::Newest, "最近添加"),
                                (AddedOrder::Oldest, "最早添加"),
                            ]
                            .into_iter()
                            .fold(menu, |menu, (order, label)| {
                                menu.item(
                                    menu_item(&view, label, false, move |view, _, cx| {
                                        if !view.actions.working()
                                            && view.watch_later.order != order
                                        {
                                            view.watch_later.order = order;
                                            view.submit(cx);
                                        }
                                    })
                                    .checked(current == order),
                                )
                            })
                        }),
                )
            }
        }
    }

    fn history_filter(&self, cx: &Context<Self>) -> gpui_kit::AnyElement {
        let categories = std::iter::once(None)
            .chain(self.history_categories.iter().cloned().map(Some))
            .collect::<Vec<_>>();
        let labels = categories
            .iter()
            .map(|category| {
                category
                    .as_ref()
                    .map_or_else(|| "全部".to_owned(), |category| category.name.clone())
            })
            .collect::<Vec<_>>();
        let selected = categories
            .iter()
            .position(|category| *category == self.history_category)
            .unwrap_or(0);
        if categories.len() <= 4 {
            segmented_filter("history-filter")
                .children(labels)
                .selected_index(selected)
                .on_click(cx.listener(move |view, &index: &usize, _, cx| {
                    if !view.actions.working() && view.history_category != categories[index] {
                        view.history_category = categories[index].clone();
                        view.submit(cx);
                    }
                }))
                .into_any_element()
        } else {
            let view = cx.weak_entity();
            Button::new("history-filter")
                .ghost()
                .small()
                .label(labels[selected].clone())
                .dropdown_caret(true)
                .disabled(self.actions.working())
                .dropdown_menu(move |menu, _, _| {
                    categories.iter().zip(&labels).enumerate().fold(
                        menu,
                        |menu, (index, (category, label))| {
                            let category = category.clone();
                            menu.item(
                                menu_item(&view, label.clone(), false, move |view, _, cx| {
                                    if !view.actions.working() && view.history_category != category
                                    {
                                        view.history_category = category.clone();
                                        view.submit(cx);
                                    }
                                })
                                .checked(selected == index),
                            )
                        },
                    )
                })
                .into_any_element()
        }
    }

    fn menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let list = self.list;
        let has_completed = self.completed_history().next().is_some();
        let recording = self
            .account
            .as_ref()
            .and_then(|account| watch_sync::history_paused(account.uid, cx));
        let (recording, retry_status) = match recording {
            Some(Ok(paused)) => (Ok(paused), false),
            Some(Err(_)) => (Err("重试查询记录状态"), true),
            None => (Err("正在查询记录状态…"), false),
        };
        more_button("library-more")
            .disabled(self.actions.working() || self.entries().is_none())
            .dropdown_menu(move |menu, _, _| match list {
                LibraryList::History => {
                    let recording = match recording {
                        Ok(paused) => menu_item(
                            &view,
                            if paused {
                                "恢复观看记录"
                            } else {
                                "暂停观看记录"
                            },
                            false,
                            move |view, window, cx| {
                                view.change(Change::PauseHistory(!paused), window, cx)
                            },
                        ),
                        Err(label) => menu_item(&view, label, !retry_status, |view, _, cx| {
                            view.refresh_history_status(cx)
                        }),
                    };
                    menu.item(recording)
                        .separator()
                        .item(menu_item(
                            &view,
                            "删除已加载的已看完记录",
                            !has_completed,
                            |view, window, cx| view.delete_completed(window, cx),
                        ))
                        .item(
                            menu_item(&view, "清空全部记录", false, |view, window, cx| {
                                view.change(Change::ClearHistory, window, cx)
                            })
                            .danger(),
                        )
                }
                LibraryList::WatchLater => [
                    (WatchLaterCleanup::Invalid, "清空失效视频"),
                    (WatchLaterCleanup::Completed, "清空已看完视频"),
                    (WatchLaterCleanup::All, "清空全部"),
                ]
                .into_iter()
                .fold(menu, |menu, (cleanup, label)| {
                    menu.item(
                        menu_item(&view, label, false, move |view, window, cx| {
                            view.change(Change::ClearLater(cleanup), window, cx)
                        })
                        .when(
                            matches!(cleanup, WatchLaterCleanup::All),
                            PopupMenuItem::danger,
                        ),
                    )
                }),
            })
    }

    fn watch_sync_control(&self, cx: &Context<Self>) -> Div {
        let status = watch_sync::status(cx);
        let disabled = matches!(status, Status::Incognito);
        let label = match status {
            Status::Incognito => "无痕模式 · 不同步进度".into(),
            Status::Off => "进度同步已关闭".into(),
            Status::Checking => "正在查询云端记录状态…".into(),
            Status::SignIn => "进度同步需要登录观看记录账号".into(),
            Status::Paused => "云端观看记录已暂停".into(),
            Status::On => "进度同步已开启".into(),
            Status::ShadowFailed(error) => format!("无法查询云端记录状态。{error}"),
            Status::ReportFailed(error) => format!("未能确认进度同步。{error}"),
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                settings_switch(
                    "library-watch-sync",
                    "同步观看进度",
                    cx.global::<crate::CurrentSettings>().0.watch_sync_enabled(),
                    cx,
                )
                .disabled(disabled)
                .on_change(cx.listener(|_, enabled, _, cx| {
                    cx.emit(LibraryEvent::WatchSync(*enabled));
                })),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(self.palette.muted))
                    .child(label),
            )
    }

    fn selection_bar(&self, cx: &Context<Self>) -> Option<Div> {
        let selection = self.selection.as_ref()?;
        let has_entries = self.loaded_keys().next().is_some();
        let all = has_entries && self.loaded_keys().all(|key| selection.contains(key));
        let busy = self.actions.working() || self.entries().is_none();
        let empty = selection.is_empty();
        Some(
            div()
                .flex_none()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .border_t_1()
                .border_color(rgb(self.palette.border))
                .py_2()
                .child(
                    SelectionMark::from_selection(all, !empty)
                        .checkbox("select-loaded-library", "全选已加载")
                        .disabled(busy || !has_entries)
                        .on_click(cx.listener(|view, _, _, cx| view.select_loaded(cx))),
                )
                .child(selection_count(selection.len()))
                .child(
                    Button::new("delete-selected-library")
                        .ghost()
                        .label("删除所选")
                        .disabled(busy || empty)
                        .on_click(
                            cx.listener(|view, _, window, cx| view.delete_selected(window, cx)),
                        ),
                )
                .when(matches!(self.list, LibraryList::WatchLater), |bar| {
                    bar.children(
                        [
                            (
                                "copy-later-to-favorites",
                                "复制到收藏夹",
                                WatchLaterTransfer::Copy,
                            ),
                            (
                                "move-later-to-favorites",
                                "移动到收藏夹",
                                WatchLaterTransfer::Move,
                            ),
                        ]
                        .map(|(id, label, operation)| {
                            Button::new(id)
                                .ghost()
                                .label(label)
                                .disabled(busy || empty)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.choose_transfer(operation, window, cx)
                                }))
                        }),
                    )
                    .children(self.transfer_menu(cx))
                }),
        )
    }

    fn transfer_menu(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let transfer = self.actions.transfer.as_ref()?;
        let operation = transfer.operation;
        let folders = transfer.folders.clone();
        let view = cx.weak_entity();
        Some(
            Button::new("watch-later-transfer-folder")
                .label(match operation {
                    WatchLaterTransfer::Copy => "选择收藏夹以复制",
                    WatchLaterTransfer::Move => "选择收藏夹以移动",
                })
                .disabled(self.actions.working() || self.entries().is_none())
                .dropdown_menu(move |mut menu, _, _| {
                    for folder in &folders {
                        let view = view.clone();
                        let folder = folder.clone();
                        menu = menu.item(PopupMenuItem::new(folder.title.clone()).on_click(
                            move |_, window, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    view.transfer_to(folder.clone(), operation, window, cx)
                                });
                            },
                        ));
                    }
                    menu
                }),
        )
    }

    fn body(&self, metrics: ui::MediaRow, cx: &Context<Self>) -> Div {
        let icon = match self.list {
            LibraryList::History => IconName::ListVideo,
            LibraryList::WatchLater => IconName::Clock,
        };
        match &self.contents {
            Read::Idle | Read::Loading { .. } => ui::append_loading(cx),
            Read::Failed(error) if error.needs_sign_in() => ui::status(
                self.palette,
                ui::Notice::SignIn,
                "需要登录",
                Some(&error.to_string()),
            )
            .child(crate::account_view::login_button(
                "login-library",
                self.list.purpose(),
                cx,
                |view, _, cx| view.refresh_account(cx),
            )),
            Read::Failed(error) => ui::status(
                self.palette,
                ui::Notice::Error,
                "无法加载列表",
                Some(&error.to_string()),
            )
            .child(
                Button::new("retry-library")
                    .label("重试")
                    .disabled(self.actions.working())
                    .on_click(cx.listener(|view, _, _, cx| view.first_page(&[], cx))),
            ),
            Read::Ready(Contents::Guest) => match self.list {
                LibraryList::History => AuthGateEmptyState::History,
                LibraryList::WatchLater => AuthGateEmptyState::WatchLater,
            }
            .render(self.palette, cx),
            Read::Ready(Contents::Entries(entries)) if entries.items.is_empty() => empty_state(
                icon,
                if self.keyword.is_empty() {
                    match self.list {
                        LibraryList::History => "暂无观看记录",
                        LibraryList::WatchLater => "暂无稍后再看",
                    }
                } else {
                    "没有匹配的内容"
                },
                (!self.keyword.is_empty()).then_some("试试其他关键词。"),
                self.palette,
            ),
            Read::Ready(Contents::Entries(entries)) => {
                let rows = div().flex().flex_col();
                if matches!(self.list, LibraryList::WatchLater) {
                    return rows.children(entries.items.iter().enumerate().map(|(index, item)| {
                        self.entry(index, item, metrics, index + 1 < entries.items.len(), cx)
                    }));
                }
                let today = Local::now().date_naive();
                let yesterday = today.pred_opt();
                let mut groups = [
                    ("今天", Vec::new()),
                    ("昨天", Vec::new()),
                    ("更早", Vec::new()),
                    ("未注明日期", Vec::new()),
                ];
                for (index, item) in entries.items.iter().enumerate() {
                    let group = match item
                        .viewed_at
                        .map(|date| date.with_timezone(&Local).date_naive())
                    {
                        Some(date) if date == today => 0,
                        Some(date) if Some(date) == yesterday => 1,
                        Some(date) if date < today => 2,
                        _ => 3,
                    };
                    groups[group].1.push((index, item));
                }
                rows.gap_3().children(
                    groups
                        .into_iter()
                        .filter(|(_, group)| !group.is_empty())
                        .map(|(label, group)| {
                            let count = group.len();
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .px_2()
                                        .py_1()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(self.palette.muted))
                                        .child(label),
                                )
                                .children(group.into_iter().enumerate().map(
                                    |(position, (index, item))| {
                                        self.entry(index, item, metrics, position + 1 < count, cx)
                                    },
                                ))
                        }),
                )
            }
        }
    }

    fn entry(
        &self,
        index: usize,
        item: &ListItem,
        metrics: ui::MediaRow,
        divider: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let mut summary = item.subtitle.clone();
        let progress = match item.progress {
            Some(Progress::Completed) => Some("已看完".to_owned()),
            Some(Progress::Elapsed(elapsed)) if !elapsed.is_zero() => {
                Some(format!("已观看 {}", duration_label(elapsed)))
            }
            _ => None,
        };
        if let Some(progress) = progress {
            if !summary.is_empty() {
                summary.push_str(" · ");
            }
            summary.push_str(&progress);
        }
        let accent = rgb(self.palette.accent);
        let action = item.target.clone().map(|target| LibraryEvent::Open {
            target,
            progress: item.progress,
            play_now: false,
        });
        let play = action.clone();
        let busy = self.actions.working();
        let video = item.target.as_ref().and_then(|target| {
            VideoCardMenu::from_link(
                target,
                &item.title,
                item.cover.as_deref(),
                VideoCreator::known(item.owner_id, &item.subtitle),
            )
        });
        let content = div()
            .id(("library-entry-content", index))
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_3()
            .when_some(action.filter(|_| !busy), |content, action| {
                content
                    .role(Role::Link)
                    .aria_label(item.title.clone())
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .hover(move |content| content.text_color(accent))
                    .focus(move |content| content.text_color(accent))
                    .on_click(cx.listener(move |view, _, _, cx| view.open_item(action.clone(), cx)))
            })
            .when(item.cover.is_some() || item.duration.is_some(), |content| {
                content.child(metrics.thumbnail(thumbnail(
                    ui::cover(item.cover.as_ref(), ObjectFit::Cover),
                    item.duration,
                    item.progress,
                    self.palette,
                )))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_sm()
                            .line_clamp(2)
                            .child(item.title.clone()),
                    )
                    .when(!summary.is_empty(), |text| {
                        text.child(
                            div()
                                .text_xs()
                                .truncate()
                                .text_color(rgb(self.palette.muted))
                                .child(summary),
                        )
                    }),
            );
        let content = match (video, self.list) {
            (Some(video), list) => {
                let video = video.on_play(cx.listener(move |view, _, _, cx| {
                    if let Some(LibraryEvent::Open {
                        target, progress, ..
                    }) = &play
                        && !view.actions.working()
                    {
                        view.open_item(
                            LibraryEvent::Open {
                                target: target.clone(),
                                progress: *progress,
                                play_now: true,
                            },
                            cx,
                        );
                    }
                }));
                let video = match list {
                    LibraryList::WatchLater => {
                        let remove = self.remove_later_item(item, cx);
                        video.watch_later_item(remove)
                    }
                    LibraryList::History => video,
                };
                VideoCardMenu::bind(content, Some(video))
            }
            (None, LibraryList::WatchLater) if matches!(item.key, Some(ListKey::WatchLater(_))) => {
                let remove = self.remove_later_item(item, cx);
                content
                    .focusable()
                    .tab_stop(true)
                    .context_menu(move |menu, _, _| menu.item(remove()))
                    .into_any_element()
            }
            (None, _) => content.into_any_element(),
        };
        interactive_row(("library-entry", index), self.palette)
            .flex()
            .items_center()
            .gap_3()
            .min_h(metrics.height)
            .p_2()
            .when(divider, |row| {
                row.border_b_1().border_color(rgb(self.palette.border))
            })
            .when_some(self.selection.as_ref(), |row, selection| {
                row.child(
                    div()
                        .w_6()
                        .flex_none()
                        .children(item.key.clone().map(|key| {
                            Checkbox::new(("select-library-entry", index))
                                .accessibility_label(format!("选择 {}", item.title))
                                .checked(selection.contains(&key))
                                .disabled(busy)
                                .on_click(
                                    cx.listener(move |view, _, _, cx| {
                                        view.toggle_selected(&key, cx)
                                    }),
                                )
                        })),
                )
            })
            .child(content)
            .when_some(item.key.clone(), |row, key| {
                row.child(
                    RowActions::default().child(
                        icon_button(("delete-library-entry", index), IconName::Trash, "删除")
                            .disabled(busy)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                let change = match &key {
                                    ListKey::WatchLater(aid) => Change::RemoveLater(vec![*aid]),
                                    ListKey::History(key) => {
                                        Change::RemoveHistory(vec![key.clone()])
                                    }
                                };
                                view.change(change, window, cx);
                            })),
                    ),
                )
            })
    }

    fn remove_later_item(
        &self,
        item: &ListItem,
        cx: &Context<Self>,
    ) -> impl Fn() -> PopupMenuItem + use<> {
        let aid = match item.key {
            Some(ListKey::WatchLater(aid)) => Some(aid),
            _ => None,
        };
        let disabled = self.actions.working() || aid.is_none();
        let view = cx.weak_entity();
        move || {
            menu_item(
                &view,
                "从稍后再看移除",
                disabled,
                move |view, window, cx| {
                    if let Some(aid) = aid {
                        view.change(Change::RemoveLater(vec![aid]), window, cx);
                    }
                },
            )
            .danger()
        }
    }

    fn append_status(&self, cx: &Context<Self>) -> Option<Div> {
        match &self.entries()?.next {
            Append::Loading { .. } => Some(ui::append_loading(cx)),
            Append::Failed { error, .. } => Some(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .items_center()
                    .gap_2()
                    .py_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(self.palette.muted))
                            .child(format!("无法加载更多内容。{error}")),
                    )
                    .child(
                        Button::new("retry-append-library")
                            .small()
                            .ghost()
                            .label("重试")
                            .disabled(self.actions.working())
                            .on_click(cx.listener(|view, _, _, cx| view.retry_append(cx))),
                    ),
            ),
            _ => None,
        }
    }
}

fn menu_item(
    view: &WeakEntity<LibraryView>,
    label: impl Into<gpui_kit::SharedString>,
    disabled: bool,
    run: impl Fn(&mut LibraryView, &mut Window, &mut Context<LibraryView>) + 'static,
) -> PopupMenuItem {
    let view = view.clone();
    PopupMenuItem::new(label)
        .disabled(disabled)
        .on_click(move |_, window, cx| {
            let _ = view.update(cx, |view, cx| run(view, window, cx));
        })
}

impl Render for LibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.actions.working();
        let has_items = self
            .entries()
            .is_some_and(|entries| !entries.items.is_empty());
        let metrics = ui::MediaRow::new(
            self.width - 2. * f32::from(window.rem_size()),
            cx.global::<crate::CurrentSettings>().0.scale(),
        );
        let body = self.body(metrics, cx);
        let history = matches!(self.list, LibraryList::History);
        if !history && matches!(self.contents, Read::Ready(Contents::Guest)) {
            return body;
        }
        let mut header = PageHeader::new(self.list.label(), self.palette);
        if history {
            header = header.filter(self.watch_sync_control(cx));
        }
        if self.account.is_some() {
            header = header.tool(self.filters(cx));
        }
        header = header
            .tool(search_input(&self.search, cx).disabled(busy))
            .tool(
                icon_button("refresh-library", IconName::RefreshCw, "刷新")
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.actions.notice = None;
                        view.refresh_history_status(cx);
                        view.first_page(&[], cx);
                    })),
            );
        if self.account.is_some() {
            let selecting = self.selection.is_some();
            if matches!(self.list, LibraryList::WatchLater) && self.selection.is_none() {
                header = header.tool(
                    Button::new("play-all-watch-later")
                        .small()
                        .primary()
                        .label("播放全部")
                        .disabled(busy || !has_items)
                        .on_click(cx.listener(|view, _, window, cx| view.play_all(window, cx))),
                );
            }
            header = header
                .tool(
                    icon_button(
                        "library-selection-mode",
                        IconName::SquareCheckBig,
                        if selecting {
                            "结束批量选择"
                        } else {
                            "批量选择"
                        },
                    )
                    .selected(selecting)
                    .disabled(busy || (!has_items && !selecting))
                    .on_click(cx.listener(|view, _, _, cx| view.toggle_selection_mode(cx))),
                )
                .tool(self.menu(cx));
        }
        let can_append = !busy
            && self
                .entries()
                .is_some_and(|entries| matches!(entries.next, Append::Ready(_)));
        let on_bottom = cx.weak_entity();
        let threshold = window.rem_size() * 3.;
        let scroll = self.scroll.clone();
        let list = div()
            .when(can_append, |list| {
                list.on_children_prepainted(move |_, window, cx| {
                    if scroll.bounds().size.height > px(0.)
                        && scroll.max_offset().y + scroll.offset().y <= threshold
                    {
                        let view = on_bottom.clone();
                        window.defer(cx, move |_, cx| {
                            let _ = view.update(cx, |view, cx| view.append(cx));
                        });
                    }
                })
            })
            .id("library-items")
            .children(self.actions.notice.as_ref().map(|notice| {
                div()
                    .py_1()
                    .text_sm()
                    .text_color(rgb(self.palette.muted))
                    .child(notice.clone())
            }))
            .when(busy, |list| {
                list.child(
                    div()
                        .text_sm()
                        .text_color(rgb(self.palette.muted))
                        .child("正在处理…"),
                )
            })
            .child(body)
            .children(self.append_status(cx));
        PageLayout::new(&self.scroll, header, list)
            .footer(self.selection_bar(cx))
            .render()
    }
}
