use app_core::list::{
    AddedOrder, ListItem, ListKey, WatchLaterCleanup, WatchLaterFilter, WatchLaterTransfer,
};
use chrono::Local;
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, ObjectFit, Stateful, WeakEntity, Window,
    accesskit::Role,
    assets::IconName,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
        tab::Tab,
        tooltip::{ManagedTooltipExt, Tooltip},
    },
    div,
    prelude::*,
    px, rgb,
};

use ui_core::services::CurrentSettings;
use ui_core::watch_sync;

use ui_kit::{
    gallery::{CardMenu, CardRemoval, VideoCardMenu, VideoCreator},
    ui::{
        self, AuthGateEmptyState,
        browse::{CONTROL_HEIGHT, FilterBar},
        page::*,
    },
};

use super::{
    Append, Contents, HistorySource, LibraryEvent, LibraryList, LibraryView, SelectionPreset,
    actions::Change,
};

#[derive(Default)]
pub(super) struct HistoryGroups {
    day: Option<chrono::NaiveDate>,
    indexed: usize,
    groups: [Vec<usize>; 4],
    rows: [ui::grid::VideoRows; 4],
}

fn entry_title(item: &ListItem) -> std::borrow::Cow<'_, str> {
    if matches!(item.key, Some(ListKey::History(_)))
        && let Some(app_core::links::LinkTarget::Video(link)) = &item.target
    {
        ui_core::playlist::history_title(&item.title, link.part)
    } else {
        std::borrow::Cow::Borrowed(&item.title)
    }
}

impl HistoryGroups {
    fn update(&mut self, items: &[ListItem], today: chrono::NaiveDate) {
        self.update_in(items, today, &Local);
    }

    fn update_in<Tz: chrono::TimeZone>(
        &mut self,
        items: &[ListItem],
        today: chrono::NaiveDate,
        tz: &Tz,
    ) {
        if self.day != Some(today) {
            *self = Self { day: Some(today), ..Default::default() };
        }
        let yesterday = today.pred_opt();
        for (index, item) in items.iter().enumerate().skip(self.indexed) {
            let group = match item.viewed_at.map(|date| date.with_timezone(tz).date_naive()) {
                Some(date) if date == today => 0,
                Some(date) if Some(date) == yesterday => 1,
                Some(date) if date < today => 2,
                _ => 3,
            };
            self.groups[group].push(index);
        }
        self.indexed = items.len();
    }
}

impl LibraryView {
    fn filters(&self, cx: &Context<Self>) -> FilterBar {
        let row = FilterBar::wrapping();
        match self.list {
            LibraryList::History => {
                let row = row.filter(self.history_source(cx));
                if self.history_filter.source == HistorySource::Local
                    || (self.history_categories.is_empty() && self.history_filter.category.is_none())
                {
                    row
                } else {
                    row.filter(self.history_filter(cx))
                }
            }
            LibraryList::WatchLater => {
                let filters = [WatchLaterFilter::All, WatchLaterFilter::Unfinished];
                let filter = segmented_filter("watch-later-filter")
                    .h(CONTROL_HEIGHT)
                    .children(["全部", "未看完"])
                    .selected_index(usize::from(self.watch_later.filter == WatchLaterFilter::Unfinished))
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
                        .h(CONTROL_HEIGHT)
                        .label(label)
                        .dropdown_caret(true)
                        .disabled(self.actions.working())
                        .dropdown_menu_with_anchor(gpui_kit::Anchor::TopCenter, move |menu, _, _| {
                            [(AddedOrder::Newest, "最近添加"), (AddedOrder::Oldest, "最早添加")]
                                .into_iter()
                                .fold(menu, |menu, (order, label)| {
                                    menu.item(
                                        menu_item(&view, label, false, move |view, _, cx| {
                                            if !view.actions.working() && view.watch_later.order != order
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

    fn history_source(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        let current = self.history_filter.source;
        let options = [
            (HistorySource::All, "全部"),
            (HistorySource::Local, "本机"),
            (HistorySource::Cloud, "云端"),
        ];
        let title = match current {
            HistorySource::All => "观看记录",
            HistorySource::Local => "观看记录 · 本机",
            HistorySource::Cloud => "观看记录 · 云端",
        };
        Button::new("history-source")
            .ghost()
            .compact()
            .h(CONTROL_HEIGHT)
            .accessibility_label(title)
            .tooltip("切换记录来源")
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(title))
            .dropdown_caret(true)
            .disabled(self.actions.working())
            .dropdown_menu_with_anchor(gpui_kit::Anchor::TopLeft, move |menu, _, _| {
                options.into_iter().fold(menu, |menu, (source, label)| {
                    menu.item(
                        menu_item(&view, label, false, move |view, _, cx| {
                            if !view.actions.working() && view.history_filter.source != source {
                                view.history_filter.source = source;
                                if source == HistorySource::Local {
                                    view.history_filter.category = None;
                                }
                                view.submit(cx);
                            }
                        })
                        .checked(current == source),
                    )
                })
            })
    }

    fn history_filter(&self, cx: &Context<Self>) -> gpui_kit::AnyElement {
        let mut categories = std::iter::once(None)
            .chain(self.history_categories.iter().cloned().map(Some))
            .collect::<Vec<_>>();
        let selected = categories
            .iter()
            .position(|category| category == &self.history_filter.category)
            .unwrap_or_else(|| {
                categories.push(self.history_filter.category.clone());
                categories.len() - 1
            });
        let labels = categories
            .iter()
            .map(|category| {
                category
                    .as_ref()
                    .map_or_else(|| "全部".to_owned(), |category| category.name.clone())
            })
            .collect::<Vec<_>>();
        let available =
            self.content_width.unwrap_or(self.width) / cx.global::<CurrentSettings>().0.scale();
        let filter_width: f32 = labels
            .iter()
            .map(|label| 24. + 14. * label.chars().count() as f32)
            .sum();
        if available >= 420. + filter_width {
            segmented_filter("history-filter")
                .h(CONTROL_HEIGHT)
                .children(labels)
                .selected_index(selected)
                .on_click(cx.listener(move |view, &index: &usize, _, cx| {
                    if !view.actions.working() && view.history_filter.category != categories[index] {
                        view.history_filter.category = categories[index].clone();
                        view.submit(cx);
                    }
                }))
                .into_any_element()
        } else {
            let view = cx.weak_entity();
            Button::new("history-filter")
                .ghost()
                .small()
                .h(CONTROL_HEIGHT)
                .label(labels[selected].clone())
                .dropdown_caret(true)
                .disabled(self.actions.working())
                .dropdown_menu_with_anchor(gpui_kit::Anchor::TopCenter, move |menu, _, _| {
                    categories.iter().zip(&labels).enumerate().fold(
                        menu,
                        |menu, (index, (category, label))| {
                            let category = category.clone();
                            menu.item(
                                menu_item(&view, label.clone(), false, move |view, _, cx| {
                                    if !view.actions.working()
                                        && view.history_filter.category != category
                                    {
                                        view.history_filter.category = category.clone();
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

    fn recording_notice(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let uid = self.account.as_ref()?.uid;
        match watch_sync::history_paused(uid, cx)? {
            Ok(true) => Some(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(ui::caption(self.palette).child("B 站观看记录已暂停"))
                    .child(
                        Button::new("resume-history")
                            .small()
                            .ghost()
                            .label("恢复记录")
                            .disabled(
                                self.actions.working() || watch_sync::global(cx).read(cx).mutating(),
                            )
                            .on_click(
                                cx.listener(|view, _, window, cx| view.resume_recording(window, cx)),
                            ),
                    )
                    .into_any_element(),
            ),
            Err(error) => Some(
                Button::new("retry-history")
                    .small()
                    .ghost()
                    .label("查询记录状态失败，重试")
                    .tooltip(error.to_string())
                    .on_click(|_, _, cx| watch_sync::refresh(true, cx))
                    .into_any_element(),
            ),
            Ok(false) => watch_sync::report_error(cx).map(|error| {
                let message = error.to_string();
                ui::caption(self.palette)
                    .child("进度同步失败")
                    .id("history-sync-error")
                    .managed_tooltip(move |window, cx| Tooltip::new(message.clone()).build(window, cx))
                    .into_any_element()
            }),
        }
    }

    fn selection_bar(&self, cx: &Context<Self>) -> Option<BatchBar> {
        let selection = self.selection.as_ref()?;
        let entries = self.entries();
        let count = selection.keys.len();
        let selectable = entries.map_or(0, |entries| entries.keys.len());
        let busy = self.actions.working() || entries.is_none();
        let disabled = busy || count == 0;
        let selector = match self.list {
            LibraryList::History => {
                let presets = [(SelectionPreset::All, "全部"), (SelectionPreset::Completed, "已看完")];
                let active = entries.and_then(|entries| selection.active(entries));
                let selected = presets.iter().position(|(preset, _)| Some(*preset) == active);
                let segments = segmented_filter("history-selection")
                    .h(CONTROL_HEIGHT)
                    .children(presets.map(|(preset, label)| {
                        let len = entries.map_or(0, |entries| preset.keys(entries).len());
                        let hint = match preset {
                            SelectionPreset::All => format!("全选已加载的 {len} 条记录"),
                            SelectionPreset::Completed => format!("选择已加载的 {len} 条已看完记录"),
                        };
                        Tab::new().label(label).aria_label(hint).disabled(busy || len == 0)
                    }))
                    .when_some(selected, |tabs, index| tabs.selected_index(index))
                    .on_click(cx.listener(move |view, &index: &usize, _, cx| {
                        view.toggle_selection(presets[index].0, cx)
                    }));
                div()
                    .id("history-selection-controls")
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().text_sm().text_color(rgb(self.palette.muted)).child("选择"))
                    .child(segments)
                    .managed_tooltip(|window, cx| {
                        Tooltip::new("仅选择已加载的记录，再次点击可取消选择").build(window, cx)
                    })
                    .into_any_element()
            }
            LibraryList::WatchLater => {
                SelectionMark::from_selection(count > 0 && count == selectable, count > 0)
                    .select_loaded("select-loaded-library", selectable)
                    .disabled(busy || selectable == 0)
                    .on_click(
                        cx.listener(|view, _, _, cx| view.toggle_selection(SelectionPreset::All, cx)),
                    )
                    .into_any_element()
            }
        };
        let done = batch_done("finish-library-selection")
            .disabled(self.actions.working())
            .on_click(cx.listener(|view, _, _, cx| {
                view.dismiss_management(cx);
            }));
        let mut bar = BatchBar::new(self.palette, selector, count, done);
        if count > 0 {
            bar = bar.remove(
                batch_remove("delete-selected-library", "删除", self.palette, cx)
                    .disabled(disabled)
                    .on_click(cx.listener(|view, _, window, cx| view.delete_selected(window, cx))),
            );
        }
        let bar = match self.list {
            LibraryList::WatchLater if count == 0 => [
                ("clean-invalid", "清除失效", WatchLaterCleanup::Invalid),
                ("clean-completed", "清除已看完", WatchLaterCleanup::Completed),
                ("clear-later", "清空列表", WatchLaterCleanup::All),
            ]
            .into_iter()
            .fold(bar, |bar, (id, label, cleanup)| {
                let button = if matches!(cleanup, WatchLaterCleanup::All) {
                    batch_remove(id, label, self.palette, cx)
                } else {
                    Button::new(id).small().ghost().label(label)
                };
                bar.action(button.disabled(busy).on_click(cx.listener(move |view, _, window, cx| {
                    view.change(Change::ClearLater(cleanup), window, cx)
                })))
            }),
            LibraryList::WatchLater => bar
                .action(self.transfer_action(WatchLaterTransfer::Copy, disabled, cx))
                .action(self.transfer_action(WatchLaterTransfer::Move, disabled, cx)),
            LibraryList::History => {
                if count == 0 && !self.combined_history() && entries.is_some() {
                    let label = if self.local_history().is_some() {
                        "清空本机记录"
                    } else {
                        "清空云端记录"
                    };
                    bar.remove(
                        batch_remove("clear-history", label, self.palette, cx)
                            .disabled(busy)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.change(Change::ClearHistory, window, cx)
                            })),
                    )
                } else {
                    bar
                }
            }
        };
        Some(bar)
    }

    fn transfer_action(
        &self,
        operation: WatchLaterTransfer,
        disabled: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (id, icon, label) = match operation {
            WatchLaterTransfer::Copy => ("copy-later-to-favorites", IconName::Copy, "复制到"),
            WatchLaterTransfer::Move => ("move-later-to-favorites", IconName::ArrowRight, "移动到"),
        };
        let button = batch_action(id, icon, label).dropdown_caret(true).disabled(disabled);
        let Some(transfer) = self.actions.transfer.as_ref().filter(|transfer| {
            matches!(
                (transfer.operation, operation),
                (WatchLaterTransfer::Copy, WatchLaterTransfer::Copy)
                    | (WatchLaterTransfer::Move, WatchLaterTransfer::Move)
            )
        }) else {
            return button
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.choose_transfer(operation, window, cx);
                }))
                .into_any_element();
        };
        let folders = transfer.folders.clone();
        let view = cx.weak_entity();
        button
            .dropdown_menu_with_anchor(gpui_kit::Anchor::TopCenter, move |mut menu, _, _| {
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
            })
            .into_any_element()
    }

    fn preview_section(&self, cx: &Context<Self>) -> Div {
        let history = matches!(self.list, LibraryList::History);
        let title = if self.local_history().is_some() {
            "观看记录（本机）"
        } else if history {
            "继续观看"
        } else {
            self.list.label()
        };
        let entries = self.entries();
        let items = entries.map_or(&[][..], |entries| &entries.items[..]);
        let settings = &cx.global::<CurrentSettings>().0;
        let rail = MediaRail::preview(self.width, settings, &self.scroll, items.len());
        let can_load = !self.contents.is_revalidating() && !self.actions.working();
        let prefetch = entries.is_some_and(|entries| entries.prefetch());
        let next = entries.map(|entries| &entries.next);
        let load_label = match next {
            Some(Append::Failed { .. }) => Some("加载失败，重试"),
            Some(Append::Ready(_)) if !prefetch => Some("继续加载"),
            _ => None,
        };
        let actions = div()
            .children(
                entries
                    .and_then(|entries| entries.unavailable)
                    .map(|message| ui::caption(self.palette).child(message)),
            )
            .when_some(load_label, |row, label| {
                row.child(
                    Button::new("more-preview")
                        .small()
                        .ghost()
                        .disabled(!can_load)
                        .label(label)
                        .on_click(cx.listener(|view, _, _, cx| view.retry_append(cx))),
                )
            });
        let more = Button::new("view-all")
            .label("查看全部")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(LibraryEvent::ViewAll)));
        let section = div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .when(can_load && prefetch, |section| rail.on_near_end(section, cx, Self::append))
            .child(rail.heading(
                title,
                actions.when(self.contents.preview_failed(), |row| {
                    row.child(ui::caption(self.palette).child("刷新失败，显示上次结果"))
                }),
                more,
            ));
        if items.is_empty() {
            if prefetch || matches!(next, Some(Append::Loading { .. })) {
                return section.child(rail.placeholder(cx));
            }
            let message = match &self.contents {
                super::ContentsState::Idle | super::ContentsState::Loading { .. } => {
                    return section.child(rail.placeholder(cx));
                }
                super::ContentsState::Failed(error) if error.needs_sign_in() => "登录后查看",
                super::ContentsState::Failed(_) => "暂时无法加载",
                super::ContentsState::Ready { contents: Contents::Guest, .. } => "登录后查看",
                super::ContentsState::Ready { .. } if matches!(next, Some(Append::Failed { .. })) => {
                    "暂时无法加载更多内容"
                }
                super::ContentsState::Ready { .. } if matches!(next, Some(Append::Ready(_))) => {
                    "最近的记录中没有符合条件的视频"
                }
                super::ContentsState::Ready { .. } if history => "暂无未看完的视频",
                super::ContentsState::Ready { .. } => "暂无稍后再看",
            };
            return section.child(ui::caption(self.palette).text_sm().py_2().child(message).when(
                matches!(self.contents, super::ContentsState::Failed(_)),
                |row| {
                    row.child(
                        Button::new("retry")
                            .small()
                            .ghost()
                            .label("重试")
                            .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
                    )
                },
            ));
        }
        section.child(rail.items(cx, move |view, index, width, cx| {
            let item = view.entries()?.items.get(index)?;
            let cover = thumbnail(
                ui::cover(item.cover.as_ref(), ObjectFit::Cover),
                item.duration,
                item.progress,
                view.palette,
            );
            let subtitle = [
                Some(item.subtitle.clone()).filter(|s| !s.is_empty()),
                progress_label(item.progress),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let (cover, menu, actions) = view.entry_controls(item, cover, MediaLayout::Grid, cx);
            let content = ui::page::media_card(
                ("preview", index),
                &entry_title(item),
                subtitle,
                cover,
                width,
                view.palette,
            );
            let content = view.entry_link(content, item, cx);
            let content = content.when_some(actions, |card, actions| actions.attach(card, view.palette));
            Some(match menu {
                Some(menu) => menu.attach(content),
                None => content.into_any_element(),
            })
        }))
    }

    fn body(&self, width: f32, window: &Window, cx: &Context<Self>) -> Div {
        let icon = match self.list {
            LibraryList::History => IconName::ListVideo,
            LibraryList::WatchLater => IconName::Clock,
        };
        match &self.contents {
            super::ContentsState::Idle | super::ContentsState::Loading { .. } => ui::append_loading(cx),
            super::ContentsState::Failed(error) if error.needs_sign_in() => {
                ui::status(self.palette, ui::Notice::SignIn, "需要登录", Some(&error.to_string())).child(
                    ui_account::login_button("login-library", self.list.purpose(), cx, |view, _, cx| {
                        view.refresh_account(cx)
                    }),
                )
            }
            super::ContentsState::Failed(error) => {
                ui::status(self.palette, ui::Notice::Error, "无法加载列表", Some(&error.to_string()))
                    .child(
                        Button::new("retry-library")
                            .label("重试")
                            .disabled(self.actions.working())
                            .on_click(cx.listener(|view, _, _, cx| view.first_page(&[], cx))),
                    )
            }
            super::ContentsState::Ready { contents: Contents::Guest, .. } => {
                AuthGateEmptyState::WatchLater.render(self.palette, cx, ui_account::open_guest_login)
            }
            super::ContentsState::Ready { contents: Contents::Entries(entries), .. }
                if entries.items.is_empty() =>
            {
                empty_state(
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
                )
            }
            super::ContentsState::Ready { contents: Contents::Entries(entries), .. } => {
                let settings = &cx.global::<CurrentSettings>().0;
                let later = matches!(self.list, LibraryList::WatchLater);
                let grid = ui::grid::VideoGrid::new(
                    self.layout.row_grid(width, settings),
                    self.layout,
                    self.palette,
                    window,
                );
                if later {
                    return div().child(entries.later_rows.items(
                        grid,
                        entries.items.len(),
                        |index| entry_title(&entries.items[index]),
                        window,
                        cx,
                        move |view, index, cx| {
                            let item = view.entries()?.items.get(index)?;
                            Some(view.entry(index, item, grid, None, cx).into_any_element())
                        },
                    ));
                }
                let history = &entries.history;
                let labels = ["今天", "昨天", "更早", "未注明日期"];
                div().flex().flex_col().gap_5().children(
                    history
                        .groups
                        .iter()
                        .enumerate()
                        .filter(|(_, indices)| !indices.is_empty())
                        .map(|(group, indices)| {
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .px_2()
                                        .pt_2()
                                        .pb_1()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(self.palette.muted))
                                        .child(labels[group]),
                                )
                                .child(history.rows[group].items(
                                    grid,
                                    indices.len(),
                                    |position| entry_title(&entries.items[indices[position]]),
                                    window,
                                    cx,
                                    move |view, position, cx| {
                                        let entries = view.entries()?;
                                        let index = *entries.history.groups[group].get(position)?;
                                        let item = entries.items.get(index)?;
                                        Some(
                                            view.entry(index, item, grid, Some(group), cx)
                                                .into_any_element(),
                                        )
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
        video: ui::grid::VideoGrid,
        group: Option<usize>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let progress = progress_label(item.progress);
        let grid = self.layout == MediaLayout::Grid;
        let history = group.is_some();
        let viewed = item.viewed_at.map(|date| {
            ui_core::format::history_viewed(date.with_timezone(&Local), Local::now().date_naive(), grid)
        });
        let image = ui::cover(item.cover.as_ref(), ObjectFit::Cover);
        let cover = if history && grid {
            history_thumbnail(image, item.duration, item.progress, self.palette, viewed.clone())
        } else {
            thumbnail(image, item.duration, item.progress, self.palette)
        };
        let (cover, menu, actions) = self.entry_controls(item, cover, self.layout, cx);
        let row = video
            .row(("library-entry", index))
            .compact(true)
            .metadata(if history && grid { None } else { viewed })
            .menu(menu)
            .actions(actions.map(|actions| {
                if grid {
                    actions
                } else {
                    actions.fade_on_hover(self.hovered == Some(index))
                }
            }));
        let mut subtitle = item.subtitle.clone();
        if (!grid || !history)
            && let Some(progress) = &progress
        {
            if !subtitle.is_empty() {
                subtitle.push_str(" · ");
            }
            subtitle.push_str(progress);
        }
        let title = entry_title(item);
        let content = row.content(&title, &subtitle, Some(cover));
        let content = if self.selection.is_some() {
            content
        } else {
            self.entry_link(content, item, cx)
        };
        let selection = self.selection.as_ref().zip(item.key.clone()).map(|(selection, key)| {
            RowSelection::new(
                format!("选择 {title}"),
                selection.keys.contains(&key),
                self.actions.working(),
                cx.listener(move |view, &checked: &bool, _, cx| view.set_selected(&key, checked, cx)),
            )
        });
        row.selection(selection).render(content).when(!grid, |row| {
            row.on_hover(cx.listener(move |view, &hovered, _, cx| {
                if hovered || view.hovered == Some(index) {
                    view.hovered = hovered.then_some(index);
                    cx.notify();
                }
            }))
        })
    }

    fn entry_controls(
        &self,
        item: &ListItem,
        cover: Div,
        layout: MediaLayout,
        cx: &Context<Self>,
    ) -> (Div, Option<CardMenu>, Option<RowActions>) {
        if self.selection.is_some() {
            return (cover, None, None);
        }
        let video = self.entry_video(item, cx);
        let remove = self.entry_removal(item, cx);
        let (cover, quick) = match self.list {
            LibraryList::History => crate::watch_later(layout, cover, video.as_ref(), cx),
            LibraryList::WatchLater => (
                cover,
                video.as_ref().map(|video| {
                    let prefs = &cx.global::<CurrentSettings>().0.video;
                    let quick_folder = self
                        .account
                        .as_ref()
                        .filter(|_| prefs.quick_favorite)
                        .and_then(|account| prefs.default_folders.get(&account.uid).copied());
                    video.favorite_button(layout, quick_folder, self.actions.working(), cx)
                }),
            ),
        };
        let actions = (quick.is_some() || remove.is_some()).then(|| {
            RowActions::default()
                .children(quick)
                .children(remove.as_ref().map(|remove| remove.button(layout)))
        });
        (cover, CardMenu::managed(video, item.target.as_ref(), remove), actions)
    }

    fn entry_link(&self, content: Stateful<Div>, item: &ListItem, cx: &Context<Self>) -> Stateful<Div> {
        let accent = rgb(self.palette.accent);
        let hover = self.palette.hover_fill();
        let progress = item.progress;
        let target = item.target.as_ref().filter(|_| !self.actions.working());
        content.when_some(target.cloned(), |content, target| {
            content
                .role(Role::Link)
                .aria_label(entry_title(item).into_owned())
                .cursor_pointer()
                .focusable()
                .tab_stop(true)
                .hover(move |content| content.text_color(accent))
                .focus_visible(move |content| content.bg(hover).text_color(accent))
                .on_click(cx.listener(move |view, event, window, cx| {
                    if view.selection.is_none()
                        && ui_kit::gallery::WindowOpener::click_target(&target, event, window, cx)
                    {
                        return;
                    }
                    view.open_item(&target, progress, false, cx)
                }))
        })
    }

    fn entry_video(&self, item: &ListItem, cx: &Context<Self>) -> Option<VideoCardMenu> {
        let target = item.target.as_ref()?;
        let video = VideoCardMenu::from_link(
            target,
            &item.title,
            item.cover.as_deref(),
            VideoCreator::known(item.owner_id, &item.subtitle),
        )?;
        let target = target.clone();
        let progress = item.progress;
        let video = video
            .metrics(item.duration, None, None)
            .on_play(cx.listener(move |view, _, _, cx| view.open_item(&target, progress, true, cx)));
        Some(match self.list {
            LibraryList::WatchLater => video.in_watch_later(),
            LibraryList::History => video,
        })
    }

    fn entry_removal(&self, item: &ListItem, cx: &Context<Self>) -> Option<CardRemoval> {
        let (label, change) = match item.key.clone()? {
            ListKey::WatchLater(aid) => ("从稍后再看移除", Change::RemoveLater(vec![aid])),
            ListKey::History(key) => ("删除此条观看记录", Change::RemoveHistory(vec![key])),
        };
        let revision = self.account_revision;
        let source = self.history_filter.clone();
        Some(CardRemoval::new(
            label,
            self.actions.working(),
            cx.listener(move |view, _, window, cx| {
                if view.selection.is_none()
                    && view.account_revision == revision
                    && view.history_filter == source
                {
                    view.change(change.clone(), window, cx);
                }
            }),
        ))
    }

    fn append_status(&self, cx: &Context<Self>) -> Option<Div> {
        let entries = self.entries()?;
        match &entries.next {
            Append::Ready(_) if !entries.prefetch() => Some(
                div().flex().justify_center().child(
                    Button::new("more-library")
                        .small()
                        .ghost()
                        .label("继续加载")
                        .disabled(self.actions.working())
                        .on_click(cx.listener(|view, _, _, cx| view.retry_append(cx))),
                ),
            ),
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
        if self.preview {
            return self.preview_section(cx);
        }
        let busy = self.actions.working();
        self.apply_pending();
        if matches!(self.list, LibraryList::History)
            && let super::ContentsState::Ready { contents: Contents::Entries(entries), .. } =
                &mut self.contents
        {
            entries.history.update(&entries.items, Local::now().date_naive());
        }
        let has_items = self.entries().is_some_and(|entries| !entries.items.is_empty());
        let body_width = self
            .content_width
            .unwrap_or_else(|| library_body_width(self.width, window));
        let body = self.body(body_width, window, cx);
        let history = matches!(self.list, LibraryList::History);
        if !history
            && matches!(self.contents, super::ContentsState::Ready { contents: Contents::Guest, .. })
        {
            let header = LibraryToolbar::default().with_title(self.list.label(), self.palette, None);
            return PageLayout::library(&self.scroll, header, div().id("library-items").child(body))
                .content_width(self.content_width.map(px))
                .render();
        }
        let mut toolbar = LibraryToolbar {
            search: (has_items || !self.keyword.is_empty() || !self.search.read(cx).value().is_empty())
                .then(|| library_search(&self.search, cx).disabled(busy)),
            ..LibraryToolbar::default()
        };
        if self.account.is_some() {
            toolbar.filters = Some(self.filters(cx).into_any_element());
        } else if self.local_history().is_some() {
            toolbar.filters = Some(ui::caption(self.palette).child("仅本机保存").into_any_element());
            if self.selection.is_none() {
                toolbar.primary.push(
                    Button::new("history-accounts")
                        .small()
                        .ghost()
                        .label("账号设置")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(LibraryEvent::ManageAccounts)))
                        .into_any_element(),
                );
            }
        }
        if history && self.selection.is_none() {
            toolbar.primary.extend(self.recording_notice(cx));
        }
        if has_items && self.selection.is_none() {
            toolbar.view = Some(
                self.layout
                    .switch("library-view", self.palette, cx, |view, layout, cx| {
                        if view.layout != layout {
                            view.layout = layout;
                            view.hovered = None;
                            view.scroll.set_offset(Default::default());
                            cx.notify();
                        }
                    })
                    .into_any_element(),
            );
            if matches!(self.list, LibraryList::WatchLater) {
                toolbar.primary.push(
                    list_playback_button(
                        "watch-later-playback",
                        !busy,
                        "播放当前稍后再看列表",
                        self.palette,
                        cx,
                        Self::play_list,
                    )
                    .into_any_element(),
                );
            }
            toolbar.batch = Some(
                manage_button("library-selection-mode")
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, _, cx| view.set_selection_mode(true, cx))),
            );
        }
        let header = if history && self.account.is_some() {
            toolbar.without_title(self.palette, self.selection_bar(cx))
        } else {
            toolbar.with_title(self.list.label(), self.palette, self.selection_bar(cx))
        };
        let notice = self.entries().and_then(|entries| entries.unavailable).or_else(|| {
            (self.combined_history() && self.contents.preview_failed())
                .then_some("刷新失败，显示上次的记录")
        });
        let header = header.children(notice.map(|message| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(ui::caption(self.palette).child(message))
                .child(
                    Button::new("retry-history-source")
                        .small()
                        .ghost()
                        .label("重试")
                        .disabled(busy || self.refreshing())
                        .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
                )
        }));
        let can_append = !busy && self.entries().is_some_and(|entries| entries.prefetch());
        let on_bottom = cx.weak_entity();
        let threshold = window.rem_size() * 3.;
        let list = div()
            .when(can_append, |list| {
                ui::page::on_list_near_bottom(
                    list,
                    ui::page::PaginationTrigger::AtBottom,
                    threshold,
                    move |cx| {
                        let _ = on_bottom.update(cx, |view, cx| view.append(cx));
                    },
                )
            })
            .id("library-items")
            .child(body)
            .children(self.append_status(cx));
        PageLayout::library(&self.scroll, header, list)
            .content_width(self.content_width.map(px))
            .render()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn continue_watching_requires_a_target_and_unfinished_progress() {
        use app_core::{links::LinkTarget, list::Progress};
        use std::time::Duration;
        let mut item = ListItem {
            title: String::new(),
            subtitle: String::new(),
            owner_id: None,
            cover: None,
            target: LinkTarget::parse("https://www.bilibili.com/video/av123"),
            key: None,
            progress: None,
            duration: Some(Duration::from_secs(90)),
            viewed_at: None,
            is_live: None,
            queueable: true,
        };
        assert!(!LibraryList::History.preview_item(&item));
        assert!(LibraryList::WatchLater.preview_item(&item));
        item.progress = Some(Progress::Completed);
        assert!(!LibraryList::History.preview_item(&item));
        for seconds in [0, 1, 89, 90, 100] {
            item.progress = Some(Progress::Elapsed(Duration::from_secs(seconds)));
            assert_eq!(LibraryList::History.preview_item(&item), (1..90).contains(&seconds));
        }
        item.target = None;
        assert!(!LibraryList::WatchLater.preview_item(&item));
    }

    #[test]
    fn history_groups_append_once_and_update_at_midnight() -> Result<(), &'static str> {
        let tz = chrono::FixedOffset::east_opt(8 * 3600).ok_or("invalid offset")?;
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 13).ok_or("invalid date")?;
        let item = |day: Option<chrono::NaiveDate>| ListItem {
            title: String::new(),
            subtitle: String::new(),
            owner_id: None,
            cover: None,
            target: None,
            key: None,
            progress: None,
            duration: None,
            viewed_at: day
                .and_then(|date| date.and_hms_opt(12, 0, 0)?.and_local_timezone(tz).single())
                .map(|date| date.with_timezone(&Utc)),
            is_live: None,
            queueable: false,
        };
        let items = [item(Some(today)), item(None), item(today.pred_opt()), item(Some(today))];
        let mut history = HistoryGroups::default();
        history.update_in(&items[..2], today, &tz);
        history.update_in(&items, today, &tz);
        history.update_in(&items, today, &tz);
        assert_eq!(history.groups, [vec![0, 3], vec![2], vec![], vec![1]]);
        history.update_in(&items, today.succ_opt().ok_or("missing next day")?, &tz);
        assert_eq!(history.groups, [vec![], vec![0, 3], vec![2], vec![1]]);
        Ok(())
    }
}
