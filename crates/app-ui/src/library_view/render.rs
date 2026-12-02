use app_core::list::{
    AddedOrder, HistoryCategory, ListItem, ListKey, Progress, WatchLaterCleanup, WatchLaterFilter,
    WatchLaterTransfer,
};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::{
    Context, Div, FontWeight, Stateful, Window,
    component::{
        Disableable, Selectable, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rems, rgb,
};

use crate::{
    gallery::{VideoCardMenu, VideoCreator},
    ui::{self, Load, Read},
};

use super::{
    Contents, LibraryEvent, LibraryList, LibraryView,
    actions::{Change, time_label},
};

impl LibraryView {
    fn filters(&self, cx: &Context<Self>) -> Div {
        let row = div().flex().flex_wrap().items_center().gap_2().px_3();
        let busy = self.actions.working();
        match self.list {
            LibraryList::WatchLater => {
                let filters = [
                    (WatchLaterFilter::All, "全部"),
                    (WatchLaterFilter::Unfinished, "未看完"),
                ];
                let orders = [
                    (AddedOrder::Newest, "最近添加"),
                    (AddedOrder::Oldest, "最早添加"),
                ];
                let view = cx.weak_entity();
                row.children(
                    filters
                        .into_iter()
                        .enumerate()
                        .map(|(index, (filter, label))| {
                            Button::new(("watch-later-filter", index))
                                .label(label)
                                .selected(self.watch_later.filter == filter)
                                .disabled(busy)
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    if !view.actions.working() && view.watch_later.filter != filter
                                    {
                                        view.watch_later.filter = filter;
                                        view.submit(cx);
                                    }
                                }))
                        }),
                )
                .child(
                    Button::new("watch-later-order")
                        .label(match self.watch_later.order {
                            AddedOrder::Newest => "最近添加",
                            AddedOrder::Oldest => "最早添加",
                        })
                        .disabled(busy)
                        .dropdown_menu(move |mut menu, _, _| {
                            for (order, label) in orders {
                                let view = view.clone();
                                menu = menu.item(PopupMenuItem::new(label).on_click(
                                    move |_, _, cx| {
                                        let _ = view.update(cx, |view, cx| {
                                            if !view.actions.working()
                                                && view.watch_later.order != order
                                            {
                                                view.watch_later.order = order;
                                                view.submit(cx);
                                            }
                                        });
                                    },
                                ));
                            }
                            menu
                        }),
                )
            }
            LibraryList::History => row.children(
                std::iter::once(None)
                    .chain(self.history_categories.iter().map(Some))
                    .enumerate()
                    .map(|(index, category)| self.history_filter(index, category, cx)),
            ),
        }
    }

    fn history_filter(
        &self,
        index: usize,
        category: Option<&HistoryCategory>,
        cx: &Context<Self>,
    ) -> Button {
        let selected = category == self.history_category.as_ref();
        let label = category.map_or("全部".to_owned(), |category| category.name.clone());
        let category = category.cloned();
        Button::new(("history-category", index))
            .label(label)
            .selected(selected)
            .disabled(self.actions.working())
            .on_click(cx.listener(move |view, _, _, cx| {
                if !view.actions.working() && view.history_category != category {
                    view.history_category = category.clone();
                    view.submit(cx);
                }
            }))
    }

    fn operations(&self, cx: &Context<Self>) -> Div {
        let row = div().flex().flex_wrap().items_center().gap_2().px_3();
        let busy = self.actions.working();
        let row = match self.list {
            LibraryList::WatchLater => row
                .child(
                    Button::new("play-all-watch-later")
                        .primary()
                        .label("播放全部")
                        .disabled(busy || self.entries().is_none())
                        .on_click(cx.listener(|view, _, _, cx| view.play_all(cx))),
                )
                .child(self.watch_later_cleanup(cx)),
            LibraryList::History => row
                .child(
                    Button::new("delete-completed-history")
                        .label("删除已看完")
                        .tooltip("删除当前筛选中已加载的已看完记录")
                        .disabled(busy || self.completed.is_empty() || self.entries().is_none())
                        .on_click(
                            cx.listener(|view, _, window, cx| view.delete_completed(window, cx)),
                        ),
                )
                .child(
                    Button::new("clear-history")
                        .label("清空全部记录")
                        .disabled(busy)
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.change(Change::ClearHistory, window, cx)
                        })),
                )
                .children(self.history_status(cx)),
        };
        row.when(!self.selected.is_empty(), |row| {
            row.child(
                div()
                    .text_sm()
                    .child(format!("已选 {} 项", self.selected.len())),
            )
            .child(
                Button::new("delete-selected-library")
                    .danger()
                    .label("删除所选")
                    .disabled(busy || self.entries().is_none())
                    .on_click(cx.listener(|view, _, window, cx| view.delete_selected(window, cx))),
            )
            .when(matches!(self.list, LibraryList::WatchLater), |row| {
                row.child(
                    Button::new("copy-later-to-favorites")
                        .label("复制到收藏夹")
                        .disabled(busy || self.entries().is_none())
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.choose_transfer(WatchLaterTransfer::Copy, cx)
                        })),
                )
                .child(
                    Button::new("move-later-to-favorites")
                        .label("移动到收藏夹")
                        .disabled(busy || self.entries().is_none())
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.choose_transfer(WatchLaterTransfer::Move, cx)
                        })),
                )
                .children(self.transfer_menu(cx))
            })
        })
    }

    fn watch_later_cleanup(&self, cx: &Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        Button::new("watch-later-cleanup")
            .label("清空")
            .disabled(self.actions.working())
            .dropdown_menu(move |mut menu, _, _| {
                for (cleanup, label) in [
                    (WatchLaterCleanup::Invalid, "清空失效视频"),
                    (WatchLaterCleanup::Completed, "清空已看完视频"),
                    (WatchLaterCleanup::All, "清空全部"),
                ] {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.change(Change::ClearLater(cleanup), window, cx)
                        });
                    }));
                }
                menu
            })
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

    fn history_status(&self, cx: &Context<Self>) -> Option<Div> {
        let row = div()
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .text_color(rgb(self.palette.muted));
        let busy = self.actions.working();
        Some(match self.actions.history_status.as_ref()? {
            Load::Loading => row.child("正在查询记录状态…"),
            Load::Failed(error) => row.child(format!("无法查询记录状态。{error}")).child(
                Button::new("retry-history-status")
                    .label("重试状态")
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, _, cx| view.refresh_history_status(cx))),
            ),
            Load::Ready(paused) => {
                let paused = *paused;
                row.child(
                    Button::new("history-recording")
                        .label(if paused {
                            "恢复观看记录"
                        } else {
                            "暂停观看记录"
                        })
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.change(Change::PauseHistory(!paused), window, cx);
                        })),
                )
            }
        })
    }

    fn body(&self, cx: &Context<Self>) -> Div {
        match &self.contents {
            Read::Idle | Read::Loading { .. } => ui::notice(self.palette, "正在加载…", None),
            Read::Failed(error) if error.needs_sign_in() => {
                ui::notice(self.palette, "需要登录", Some(&error.to_string())).child(
                    crate::account_view::login_button(
                        "login-library",
                        self.list.purpose(),
                        cx,
                        |view, _, cx| {
                            view.refresh_account(cx);
                        },
                    ),
                )
            }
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
                    .on_click(cx.listener(|view, _, _, cx| view.load(&[], cx))),
            ),
            Read::Ready(Contents::SignIn) => ui::status(
                self.palette,
                ui::Notice::SignIn,
                if matches!(self.list, LibraryList::History) {
                    "登录后查看观看记录"
                } else {
                    "登录后查看稍后再看"
                },
                Some(match self.list {
                    LibraryList::History => "请在「账号与登录」选择用于观看记录的账号。",
                    _ => "请在「账号与登录」选择主账号。",
                }),
            )
            .child(
                Button::new("sign-in-library")
                    .primary()
                    .label("账号与登录")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(LibraryEvent::SignIn))),
            ),
            Read::Ready(Contents::Entries(entries)) if entries.items.is_empty() => ui::notice(
                self.palette,
                if self.keyword.is_empty() {
                    match self.list {
                        LibraryList::History => "暂无观看记录",
                        LibraryList::WatchLater => "暂无稍后再看",
                    }
                } else {
                    "没有匹配的内容"
                },
                Some(if self.keyword.is_empty() {
                    "观看或收藏视频后，可在这里继续播放。"
                } else {
                    "试试其他关键词。"
                }),
            ),
            Read::Ready(Contents::Entries(entries)) => {
                div()
                    .flex()
                    .flex_col()
                    .children(entries.items.iter().enumerate().map(|(index, item)| {
                        self.entry(index, item, index + 1 < entries.items.len(), cx)
                    }))
            }
        }
    }

    fn entry_content(
        &self,
        index: usize,
        title: String,
        summary: String,
        cover: Option<&String>,
        progress: Option<f32>,
        metrics: ui::MediaRow,
        action: Option<LibraryEvent>,
        creator: Option<VideoCreator>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let accent = self.palette.accent;
        let video = match &action {
            Some(LibraryEvent::Open { target, .. }) => {
                VideoCardMenu::from_link(target, &title, cover.map(String::as_str), creator)
            }
            _ => None,
        };
        let play = action.clone();
        let element = div()
            .id(("library-entry-content", index))
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_3()
            .when_some(
                action.filter(|_| !self.actions.working()),
                |content, action| {
                    content
                        .cursor_pointer()
                        .focusable()
                        .tab_stop(true)
                        .hover(move |content| content.text_color(rgb(accent)))
                        .focus(move |content| content.text_color(rgb(accent)))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.open_item(action.clone(), cx);
                        }))
                },
            )
            .children(cover.map(|cover| metrics.thumbnail(cover, progress, self.palette)))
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
                            .text_size(px(14.))
                            .line_height(px(22.))
                            .line_clamp(2)
                            .child(title),
                    )
                    .when(!summary.is_empty(), |text| {
                        text.child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .truncate()
                                .text_color(rgb(self.palette.muted))
                                .child(summary),
                        )
                    }),
            );
        VideoCardMenu::bind(
            element,
            video.map(|video| {
                video.on_play(cx.listener(move |view, _, _, cx| {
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
                }))
            }),
        )
    }

    fn entry_row(&self, index: usize, metrics: ui::MediaRow, divider: bool) -> Stateful<Div> {
        div()
            .id(("library-entry", index))
            .flex()
            .items_center()
            .gap(px(12.))
            .min_h(metrics.height)
            .py(px(8.))
            .when(divider, |row| {
                row.border_b_1().border_color(rgb(self.palette.border))
            })
    }

    fn entry(
        &self,
        index: usize,
        item: &ListItem,
        divider: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let mut summary = item.subtitle.clone();
        let duration = item.duration.filter(|time| !time.is_zero());
        let progress = item.progress.filter(|progress| {
            !matches!(progress, Progress::Elapsed(elapsed) if elapsed.is_zero() && duration.is_none())
        });
        if let Some(progress) = progress {
            if !summary.is_empty() {
                summary.push_str(" · ");
            }
            match progress {
                Progress::Completed => summary.push_str("已看完"),
                Progress::Elapsed(elapsed) => {
                    summary.push_str(&format!("已观看 {}", time_label(elapsed)));
                    if let Some(duration) = duration {
                        summary.push_str(&format!(" / {}", time_label(duration)));
                    }
                }
            }
        }
        let action = item.target.clone().map(|target| LibraryEvent::Open {
            target,
            progress: item.progress,
            play_now: false,
        });
        let scale = cx.global::<crate::CurrentSettings>().0.scale();
        let metrics = ui::MediaRow::new(
            crate::navigation::chrome::content_width(self.width, scale),
            scale,
        );
        let fraction = progress.and_then(|progress| match progress {
            Progress::Elapsed(elapsed) => {
                duration.map(|duration| (elapsed.as_secs_f64() / duration.as_secs_f64()) as f32)
            }
            Progress::Completed => Some(1.),
        });
        let content = self.entry_content(
            index,
            item.title.clone(),
            summary,
            item.cover.as_ref(),
            fraction,
            metrics,
            action,
            VideoCreator::known(item.owner_id, &item.subtitle),
            cx,
        );
        let busy = self.actions.working();
        self.entry_row(index, metrics, divider)
            .when_some(item.key.clone(), |row, key| {
                let selected = self.selected.contains(&key);
                row.child(
                    Checkbox::new(("select-library-entry", index))
                        .checked(selected)
                        .disabled(busy)
                        .on_click(
                            cx.listener(move |view, _: &bool, _, cx| {
                                view.toggle_selected(&key, cx)
                            }),
                        ),
                )
            })
            .child(content)
            .when_some(item.key.clone(), |row, key| {
                row.child(
                    Button::new(("delete-library-entry", index))
                        .ghost()
                        .small()
                        .label("删除")
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            let change = match &key {
                                ListKey::WatchLater(aid) => Change::RemoveLater(vec![*aid]),
                                ListKey::History(key) => Change::RemoveHistory(vec![key.clone()]),
                            };
                            view.change(change, window, cx);
                        })),
                )
            })
    }
}

impl Render for LibraryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.actions.working();
        let inset =
            crate::navigation::chrome::INSET * cx.global::<crate::CurrentSettings>().0.scale();
        let previous = !self.previous.is_empty();
        let next = self.entries().is_some_and(|entries| entries.next.is_some());
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .px(px(inset))
                    .pt(px(inset))
                    .child(
                        ui::input(&self.search, self.palette)
                            .w(rems(19.))
                            .max_w_full(),
                    )
                    .child(
                        Button::new("search-library")
                            .primary()
                            .label("搜索")
                            .disabled(busy)
                            .on_click(cx.listener(|view, _, _, cx| view.submit(cx))),
                    )
                    .child(
                        Button::new("reset-library")
                            .ghost()
                            .label(if self.keyword.is_empty() {
                                "刷新"
                            } else {
                                "清除搜索"
                            })
                            .disabled(busy)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.refresh_history_status(cx);
                                view.search
                                    .update(cx, |input, cx| input.set_value("", window, cx));
                                view.actions.notice = None;
                                view.keyword.clear();
                                view.first_page(&[], cx);
                            })),
                    ),
            )
            .when(
                self.account.is_some()
                    && matches!(self.list, LibraryList::History | LibraryList::WatchLater),
                |page| page.child(self.filters(cx)).child(self.operations(cx)),
            )
            .children(self.actions.notice.as_ref().map(|notice| {
                div()
                    .px_3()
                    .text_sm()
                    .text_color(rgb(self.palette.muted))
                    .child(notice.clone())
            }))
            .when(busy, |view| {
                view.child(
                    div()
                        .px_3()
                        .text_sm()
                        .text_color(rgb(self.palette.muted))
                        .child("正在处理…"),
                )
            })
            .child(
                div()
                    .id("library-items")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(px(inset))
                    .pb(px(inset))
                    .child(self.body(cx))
                    .vertical_scrollbar(&self.scroll),
            )
            .when(previous || next, |list| {
                list.child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_center()
                        .items_center()
                        .gap_3()
                        .pb_2()
                        .when(previous, |row| {
                            row.child(
                                Button::new("previous-library-page")
                                    .label("上一页")
                                    .disabled(busy)
                                    .on_click(cx.listener(|view, _, _, cx| view.previous_page(cx))),
                            )
                        })
                        .child(format!("第 {} 页", self.previous.len() + 1))
                        .when(next, |row| {
                            row.child(
                                Button::new("next-library-page")
                                    .label("下一页")
                                    .disabled(busy)
                                    .on_click(cx.listener(|view, _, _, cx| view.next_page(cx))),
                            )
                        }),
                )
            })
    }
}
