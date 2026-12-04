use app_core::{
    favorites::{
        FavoriteEntry, FavoriteEntryTarget, Folder, MANUAL_SORT_LIMIT, Subscription,
        SubscriptionId, Transfer,
    },
    links::LinkTarget,
    pgc::FollowStatus,
};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Div, ElementId, FontWeight, ObjectFit, Pixels, Stateful,
    Window,
    accesskit::Role,
    assets::IconName,
    base::{Tabs, input::InputState},
    component::{
        Disableable, Icon, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, Textarea},
        menu::{DropdownMenu, PopupMenuItem},
        tab::{Tab as Segment, TabBar},
    },
    div,
    prelude::*,
    px, rems, rgb,
};

use super::{
    Confirmation, DetailOrigin, Editor, Event, FavoriteOrder, FavoritesView, Location, NoteKind,
    Page, Panel, Resources, Tab,
    reorder::{Direction, OrderItem, OrderList, OrderRow},
};
use crate::{
    CurrentSettings,
    content::CardGrid,
    gallery::{VideoCardMenu, VideoCreator},
    navigation::Library,
    ui::{
        self, AuthGateEmptyState, Read,
        page::{
            PageHeader, PageLayout, RowActions, empty_state, icon_button, interactive_row,
            more_button, search_input, segmented_filter, selection_count, underline_tab,
            underline_tabs,
        },
    },
};

impl FavoritesView {
    fn caption(&self, text: impl Into<String>) -> Div {
        div()
            .text_sm()
            .text_color(rgb(self.palette.muted))
            .child(text.into())
    }

    fn tabs(&self, cx: &Context<Self>) -> Tabs {
        underline_tabs("favorite-tabs").children(Tab::ALL.map(|tab| {
            underline_tab(
                ("favorite-tab", tab as usize),
                tab.label(),
                self.tab == tab,
                self.palette,
            )
            .disabled(self.work.is_some())
            .on_click(cx.listener(move |view, _, _, cx| {
                if view.tab != tab {
                    view.tab = tab;
                    view.notice = None;
                    view.panel = None;
                    view.first(cx);
                }
            }))
        }))
    }

    fn category_controls(&self, cx: &Context<Self>) -> Option<TabBar> {
        let disabled = self.work.is_some();
        Some(match self.tab {
            Tab::Anime | Tab::Films => {
                let options = FollowStatus::FOLLOWING;
                segmented_filter("favorite-follow-filters", cx)
                    .children(options.map(|status| {
                        Segment::new()
                            .label(follow_label(status))
                            .disabled(disabled)
                    }))
                    .when_some(
                        options.iter().position(|&status| status == self.follow),
                        TabBar::selected_index,
                    )
                    .on_click(cx.listener(move |view, &index: &usize, _, cx| {
                        let status = options[index];
                        if view.follow != status {
                            view.follow = status;
                            view.first(cx);
                        }
                    }))
            }
            Tab::Notes => {
                let options = [
                    (NoteKind::Private, "未发布笔记"),
                    (NoteKind::Published, "公开笔记"),
                ];
                segmented_filter("favorite-note-filters", cx)
                    .children(
                        options.map(|(_, label)| Segment::new().label(label).disabled(disabled)),
                    )
                    .when_some(
                        options.iter().position(|&(kind, _)| kind == self.notes),
                        TabBar::selected_index,
                    )
                    .on_click(cx.listener(move |view, &index: &usize, _, cx| {
                        let (kind, _) = options[index];
                        if view.notes != kind {
                            view.notes = kind;
                            view.notice = None;
                            view.first(cx);
                        }
                    }))
            }
            _ => return None,
        })
    }

    fn root_header(&self, title: &'static str, cx: &Context<Self>) -> PageHeader {
        let header = PageHeader::new(title, self.palette);
        if let Some(panel) = self.panel(cx) {
            return header.filter(panel);
        }
        let header = if self.searchable() {
            header.tool(search_input(&self.input, cx).disabled(self.work.is_some()))
        } else {
            header
        };
        let busy = self.busy();
        let mut header = header.tool(
            icon_button("refresh-favorites", IconName::RefreshCw, "刷新")
                .disabled(busy)
                .on_click(cx.listener(|view, _, _, cx| {
                    view.notice = None;
                    view.first(cx);
                })),
        );
        if matches!(self.location, Location::Subscriptions) {
            return header;
        }

        header = header.filter(self.tabs(cx));
        if let Some(filters) = self.category_controls(cx) {
            header = header.filter(filters);
        }
        if self.tab == Tab::Videos && self.uid.is_some() {
            let results = match &self.data {
                Read::Ready(Page::Resources(resources)) if self.source().is_some() => {
                    Some(resources)
                }
                _ => None,
            };
            header = header.tool(self.favorite_menu(results, cx)).action(
                Button::new("new-favorite-folder")
                    .small()
                    .primary()
                    .icon(IconName::Plus)
                    .label("新建收藏夹")
                    .disabled(busy)
                    .on_click(
                        cx.listener(|view, _, window, cx| view.edit_folder(None, window, cx)),
                    ),
            );
            if results.is_some() {
                header = header.filter(
                    self.resource_order(
                        Button::new("favorite-order")
                            .secondary()
                            .outline()
                            .small()
                            .icon(IconName::ChevronDown),
                        cx,
                    ),
                );
            }
        }
        if !self.selected_notes.is_empty() {
            header = header.filter(self.note_selection(cx));
        }
        header
    }

    fn favorite_menu(&self, results: Option<&Resources>, cx: &Context<Self>) -> impl IntoElement {
        let sortable = self
            .folders
            .iter()
            .filter(|folder| !folder.is_default())
            .count()
            >= 2;
        let result_count = results.map(|results| results.items.len());
        let reverse = self.reverse;
        let view = cx.weak_entity();
        more_button("favorite-actions")
            .disabled(self.busy())
            .dropdown_menu(move |menu, _, _| {
                let sort_view = view.clone();
                let menu = menu.item(
                    PopupMenuItem::new("收藏夹排序")
                        .disabled(!sortable)
                        .on_click(move |_, _, cx| {
                            let _ = sort_view.update(cx, |view, cx| {
                                view.panel =
                                    Some(Panel::FolderOrder(OrderList::new(view.folders.clone())));
                                view.scroll.set_offset(Default::default());
                                cx.notify();
                            });
                        }),
                );
                let Some(result_count) = result_count else {
                    return menu;
                };
                let play_view = view.clone();
                let page_view = view.clone();
                menu.separator()
                    .item(
                        PopupMenuItem::new("播放全部")
                            .disabled(result_count == 0)
                            .on_click(move |_, window, cx| {
                                let _ = play_view.update(cx, |view, cx| view.play_all(window, cx));
                            }),
                    )
                    .item(PopupMenuItem::new("页码倒序").checked(reverse).on_click(
                        move |_, _, cx| {
                            let _ = page_view.update(cx, |view, cx| {
                                view.reverse = !view.reverse;
                                view.first(cx);
                            });
                        },
                    ))
            })
    }

    fn detail_controls(
        &self,
        title: &str,
        resources: Option<&Resources>,
        cx: &Context<Self>,
    ) -> Div {
        let busy = self.busy();
        let works = self.work.is_some();
        let info = resources.and_then(|resources| resources.info.as_ref());
        let title = info.map_or(title, |info| &info.title);
        let mut controls = bar().child(
            div()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .line_clamp(2)
                .child(title.to_owned()),
        );
        if let Some(info) = info {
            controls = controls.child(self.caption(format!("{} 个内容", info.media_count)));
            if self.folder_id().is_some() {
                controls = controls.child(self.caption(if info.is_public() {
                    "公开"
                } else {
                    "私密"
                }));
            }
        }
        if self.searchable() {
            controls = controls
                .child(
                    Input::new(&self.input)
                        .w(rems(16.))
                        .max_w_full()
                        .disabled(works),
                )
                .child(
                    Button::new("search-favorites")
                        .primary()
                        .label("搜索")
                        .disabled(works)
                        .on_click(cx.listener(|view, _, _, cx| view.search(cx))),
                )
                .when(!self.keyword.is_empty(), |bar| {
                    bar.child(
                        Button::new("clear-favorite-search")
                            .ghost()
                            .label("清除搜索")
                            .disabled(works)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.input
                                    .update(cx, |input, cx| input.set_value("", window, cx));
                                view.search(cx);
                            })),
                    )
                });
        }
        controls.child(
            Button::new("refresh-favorites")
                .ghost()
                .label("刷新")
                .disabled(busy)
                .on_click(cx.listener(|view, _, _, cx| {
                    view.notice = None;
                    view.first(cx);
                })),
        )
    }

    fn resource_order(&self, button: Button, cx: &Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let selected = self.order;
        button
            .label(selected.label())
            .disabled(self.busy())
            .dropdown_menu(move |mut menu, _, _| {
                for order in FavoriteOrder::ALL {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(order.label())
                            .checked(order == selected)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |view, cx| {
                                    view.order = order;
                                    view.first(cx);
                                });
                            }),
                    );
                }
                menu
            })
    }

    fn resources_controls(&self, resources: &Resources, cx: &Context<Self>) -> Div {
        let busy = self.busy();
        let mut tools = bar()
            .child(
                Button::new("favorite-play-all")
                    .primary()
                    .label("播放全部")
                    .disabled(busy || resources.items.is_empty())
                    .on_click(cx.listener(|view, _, window, cx| view.play_all(window, cx))),
            )
            .child(
                choice(
                    "favorite-page-direction",
                    if self.reverse {
                        "页码倒序"
                    } else {
                        "页码正序"
                    },
                    self.reverse,
                )
                .disabled(busy)
                .on_click(cx.listener(|view, _, _, cx| {
                    view.reverse = !view.reverse;
                    view.first(cx);
                })),
            );
        if self.searchable() {
            tools = tools.child(self.resource_order(Button::new("favorite-order"), cx));
        }
        if let Location::Detail { id, .. } = self.location
            && let Some(subscribed) = resources.subscribed
            && (self.folder_id().is_none()
                || resources.info.as_ref().is_some_and(Folder::is_public))
        {
            tools = tools.child(self.subscription_button(
                "favorite-detail-subscription",
                id,
                subscribed,
                cx,
            ));
        }
        if let Some(info) = resources.info.as_ref()
            && let Some(folder) = self.folder_id()
        {
            if info.is_public() {
                let link = info.link();
                tools = tools
                    .child(
                        Button::new("copy-favorite-folder-link")
                            .label("复制收藏夹链接")
                            .on_click(move |_, window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(link.to_string()));
                                window.push_notification("已复制收藏夹链接", cx);
                            }),
                    )
                    .child(
                        Button::new("share-favorite-folder")
                            .label("分享到动态")
                            .disabled(busy)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                if view.uid.is_none() {
                                    cx.emit(Event::SignIn);
                                    return;
                                }
                                let text = cx.new(|cx| {
                                    InputState::new(window, cx).placeholder("分享留言（可选）")
                                });
                                view.panel = Some(Panel::Share { folder, text });
                                cx.notify();
                            })),
                    );
            }
            if info.owner.is_some() && info.owner == self.uid {
                let info = info.clone();
                tools = tools
                    .child(
                        Button::new("edit-favorite-folder")
                            .label("编辑收藏夹")
                            .disabled(busy)
                            .on_click(cx.listener({
                                let info = info.clone();
                                move |view, _, window, cx| {
                                    view.edit_folder(Some(info.clone()), window, cx)
                                }
                            })),
                    )
                    .child(
                        Button::new("manual-favorite-sorting")
                            .label("手动排序")
                            .disabled(
                                busy || info.media_count < 2
                                    || info.media_count > MANUAL_SORT_LIMIT,
                            )
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.start_resource_order(folder, window, cx)
                            })),
                    )
                    .child(
                        Button::new("clean-favorite-folder")
                            .label("清除失效内容")
                            .disabled(busy)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.panel = Some(Panel::Confirm(Confirmation::Clean(folder)));
                                cx.notify();
                            })),
                    )
                    .when(!info.is_default(), |tools| {
                        tools.child(
                            Button::new("delete-favorite-folder")
                                .label("删除收藏夹")
                                .disabled(busy)
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.panel = Some(Panel::Confirm(Confirmation::Delete(folder)));
                                    cx.notify();
                                })),
                        )
                    });
            }
        }
        tools
    }

    fn subscription_button(
        &self,
        element: impl Into<gpui_kit::ElementId>,
        id: SubscriptionId,
        subscribed: bool,
        cx: &Context<Self>,
    ) -> Button {
        let label = match (id, subscribed) {
            (SubscriptionId::Folder(_), false) => "收藏此收藏夹",
            (SubscriptionId::Folder(_), true) => "取消收藏夹订阅",
            (SubscriptionId::Season(_), false) => "订阅合集",
            (SubscriptionId::Season(_), true) => "取消合集订阅",
        };
        Button::new(element)
            .label(label)
            .disabled(self.busy())
            .on_click(cx.listener(move |view, _, window, cx| {
                view.change(window, cx, None, move |api, account| {
                    api.favorites()
                        .set_favorite_subscription(account, id, !subscribed)
                });
            }))
    }

    fn selection(&self, resources: &Resources, cx: &Context<Self>) -> Option<Div> {
        let folder = self.folder_id()?;
        let info = resources.info.as_ref()?;
        let owner = info.owner?;
        if self.uid.is_none() {
            return None;
        }
        let owned = Some(owner) == self.uid;
        let busy = self.busy();
        let count = self.selected.len();
        let ids: Vec<_> = resources
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| item.id.map(|id| (index, id)))
            .collect();
        let mut row = bar()
            .child(selection_count(count).text_color(rgb(self.palette.muted)))
            .child(
                Button::new("select-favorite-page")
                    .small()
                    .label("全选本页")
                    .disabled(busy || ids.is_empty())
                    .on_click(cx.listener(move |view, _, _, cx| {
                        for (index, id) in &ids {
                            if !view.selected.iter().any(|selection| selection.id == *id) {
                                view.toggle_resource(*index, *id, cx);
                            }
                        }
                    })),
            )
            .child(
                Button::new("unselect-favorite-resources")
                    .small()
                    .label("清除选择")
                    .disabled(busy || count == 0)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.selected.clear();
                        cx.notify();
                    })),
            )
            .child(self.transfer_menu(
                "copy-favorite-resources",
                "复制到",
                folder,
                Transfer::Copy,
                cx,
            ));
        if owned {
            row = row
                .child(self.transfer_menu(
                    "move-favorite-resources",
                    "移动到",
                    folder,
                    Transfer::Move,
                    cx,
                ))
                .child(
                    Button::new("remove-favorite-resources")
                        .small()
                        .label("移除所选")
                        .disabled(busy || count == 0)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.panel = Some(Panel::Confirm(Confirmation::Remove {
                                folder,
                                resources: view.selected_resources(),
                            }));
                            cx.notify();
                        })),
                );
        }
        Some(row)
    }

    fn transfer_menu(
        &self,
        id: &'static str,
        title: &'static str,
        source: std::num::NonZeroU64,
        operation: Transfer,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let folders: Vec<_> = self
            .folders
            .iter()
            .filter(|folder| folder.id != source)
            .cloned()
            .collect();
        let view = cx.entity().downgrade();
        Button::new(id)
            .small()
            .label(title)
            .disabled(self.busy() || self.selected.is_empty() || folders.is_empty())
            .dropdown_menu(move |mut menu, _, _| {
                for folder in &folders {
                    let target = folder.clone();
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(folder.title.clone()).on_click(
                        move |_, window, cx| {
                            let _ = view.update(cx, |view, cx| {
                                view.transfer(source, &target, operation, window, cx)
                            });
                        },
                    ));
                }
                menu
            })
    }

    fn note_selection(&self, cx: &Context<Self>) -> Div {
        bar()
            .child(self.caption(format!("已选 {} 条笔记", self.selected_notes.len())))
            .child(
                Button::new("delete-selected-notes")
                    .small()
                    .label("删除所选笔记")
                    .disabled(self.busy())
                    .on_click(cx.listener(|view, _, _, cx| {
                        let ids = view.selected_notes.iter().copied().collect();
                        view.confirm_note_deletion(view.notes, ids, cx);
                    })),
            )
            .child(
                Button::new("clear-note-selection")
                    .small()
                    .ghost()
                    .label("清空选择")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.selected_notes.clear();
                        cx.notify();
                    })),
            )
    }

    fn card(
        &self,
        id: impl Into<ElementId>,
        title: &str,
        subtitle: &str,
        cover: Option<&String>,
        event: Option<Event>,
        creator: Option<VideoCreator>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let accent = self.palette.accent;
        let video = match &event {
            Some(Event::Video { link, card, .. }) => {
                let link = link.clone();
                let card = card.clone();
                Some(
                    VideoCardMenu::new(link.clone(), title, cover.map(String::as_str), creator)
                        .on_play(cx.listener(move |_, _, _, cx| {
                            cx.emit(Event::Video {
                                link: link.clone(),
                                card: card.clone(),
                                play_now: true,
                            });
                        })),
                )
            }
            Some(Event::Open(target)) => {
                VideoCardMenu::from_link(target, title, cover.map(String::as_str), creator)
            }
            _ => None,
        };
        let element = div()
            .id(id)
            .min_w_0()
            .flex_1()
            .flex()
            .items_center()
            .gap_3()
            .when_some(event, |item, event| {
                item.focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .hover(move |item| item.text_color(rgb(accent)))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
            })
            .children(cover.map(|cover| {
                let scale = cx.global::<crate::CurrentSettings>().0.scale();
                let metrics = ui::MediaRow::new(
                    crate::navigation::chrome::content_width(self.width, scale),
                    scale,
                );
                metrics.thumbnail(ui::cover(Some(cover), ObjectFit::Cover))
            }))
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
                            .child(title.to_owned()),
                    )
                    .when(!subtitle.is_empty(), |item| {
                        item.child(self.caption(subtitle).line_clamp(2))
                    }),
            );
        VideoCardMenu::bind(element, video)
    }

    fn item(&self, cx: &Context<Self>) -> Div {
        let scale = cx.global::<crate::CurrentSettings>().0.scale();
        let metrics = ui::MediaRow::new(
            crate::navigation::chrome::content_width(self.width, scale),
            scale,
        );
        bar()
            .flex_nowrap()
            .min_h(metrics.height)
            .gap(px(12.))
            .py(px(8.))
    }

    fn collection_grid(&self, window: &Window, cx: &Context<Self>) -> (Div, Pixels) {
        let settings = &cx.global::<CurrentSettings>().0;
        let width = (self.width - 2. * f32::from(window.rem_size())).max(1.);
        let grid = CardGrid::browse(width, settings);
        let height = px((grid.width * 9. / 16.).min(200. * settings.scale()));
        (grid.container().gap_y(px(grid.gap)), height)
    }

    fn collection_card(
        &self,
        id: impl Into<ElementId>,
        folder: &Folder,
        subtitle: String,
        cover_height: Pixels,
        detail: Option<Location>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let accent = rgb(self.palette.accent);
        let hover = rgb(self.palette.hover);
        let cover = match &folder.cover {
            Some(cover) => ui::cover(Some(cover), ObjectFit::Cover),
            None => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(self.palette.chrome))
                .child(
                    Icon::new(IconName::Bookmark)
                        .size(rems(2.))
                        .text_color(rgb(self.palette.muted)),
                ),
        };
        interactive_row(id, self.palette)
            .relative()
            .min_w_0()
            .overflow_hidden()
            .border_1()
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.surface))
            .child(
                div()
                    .id("open-collection")
                    .min_w_0()
                    .when_some(detail, |card, detail| {
                        card.role(Role::Link)
                            .aria_label(folder.title.clone())
                            .focusable()
                            .tab_stop(true)
                            .cursor_pointer()
                            .hover(move |card| card.text_color(accent))
                            .focus_visible(move |card| card.bg(hover).text_color(accent))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(Event::Show(detail.clone()));
                            }))
                    })
                    .child(div().w_full().h(cover_height).child(cover))
                    .child(
                        div()
                            .min_w_0()
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_clamp(2)
                                    .child(folder.title.clone()),
                            )
                            .child(self.caption(subtitle)),
                    ),
            )
    }

    fn folder_grid(&self, window: &Window, cx: &Context<Self>) -> Div {
        let (grid, cover_height) = self.collection_grid(window, cx);
        grid.children(self.folders.iter().enumerate().map(|(index, folder)| {
            self.collection_card(
                ("favorite-folder", index),
                folder,
                folder_summary(folder),
                cover_height,
                Some(Location::Detail {
                    id: SubscriptionId::Folder(folder.id),
                    title: folder.title.clone(),
                    origin: DetailOrigin::Folder,
                }),
                cx,
            )
        }))
    }

    fn resource_rows(&self, resources: &Resources, window: &Window, cx: &Context<Self>) -> Div {
        let selectable = self.folder_id().is_some()
            && self.uid.is_some()
            && resources
                .info
                .as_ref()
                .is_some_and(|info| info.owner.is_some());
        let rows = div().flex().flex_col().gap_2();
        if matches!(self.location, Location::Favorites)
            && self.keyword.is_empty()
            && self.page == 1
            && !self.folders.is_empty()
        {
            return self.folder_grid(window, cx);
        }
        if resources.items.is_empty() {
            return rows.child(self.empty());
        }
        rows.children(resources.items.iter().enumerate().map(|(index, item)| {
            let creator = VideoCreator::known(item.owner_id, &item.subtitle);
            let event = item.target.as_ref().map(|target| {
                if let LinkTarget::Video(link) = target
                    && let Some(card) = crate::video_card_preview(
                        link,
                        &item.title,
                        creator.as_ref().map_or("", |creator| creator.name.as_str()),
                        item.owner_id,
                        item.cover.as_deref(),
                    )
                {
                    Event::Video {
                        link: link.clone(),
                        card,
                        play_now: false,
                    }
                } else {
                    Event::Open(target.clone())
                }
            });
            self.item(cx)
                .when_some(item.id.filter(|_| selectable), |row, id| {
                    row.child(
                        Checkbox::new(("select-favorite-resource", index))
                            .checked(self.selected.iter().any(|selection| selection.id == id))
                            .disabled(self.busy())
                            .on_click(cx.listener(move |view, _: &bool, _, cx| {
                                view.toggle_resource(index, id, cx)
                            })),
                    )
                })
                .child(self.card(
                    ("open-favorite-resource", index),
                    &item.title,
                    &item.subtitle,
                    item.cover.as_ref(),
                    event,
                    creator,
                    cx,
                ))
        }))
    }

    fn category_entry(
        &self,
        index: usize,
        item: &FavoriteEntry,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let card = self.card(
            ("favorite-entry", index),
            &item.title,
            &item.subtitle,
            item.cover.as_ref(),
            item.link.clone().map(Event::Open),
            None,
            cx,
        );
        let row = self.item(cx).px_2();
        let row = if let Some(FavoriteEntryTarget::Note { kind, id }) = item.action {
            let busy = self.busy() || self.panel.is_some();
            row.child(
                Checkbox::new(("select-favorite-note", index))
                    .checked(self.selected_notes.contains(&id))
                    .disabled(busy)
                    .on_click(cx.listener(move |view, _: &bool, _, cx| view.toggle_note(id, cx))),
            )
            .child(card)
            .child(
                RowActions::default().child(
                    Button::new(("remove-favorite-note", index))
                        .small()
                        .label("删除笔记")
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.confirm_note_deletion(kind, vec![id], cx)
                        })),
                ),
            )
        } else {
            row.child(card).when_some(item.action, |row, action| {
                let actions = RowActions::default();
                let actions = if let FavoriteEntryTarget::Pgc { season, status } = action {
                    let view = cx.entity().downgrade();
                    actions.child(
                        Button::new(("favorite-follow-status", index))
                            .small()
                            .label(follow_label(status))
                            .disabled(self.busy())
                            .dropdown_menu(move |mut menu, _, _| {
                                for next in FollowStatus::FOLLOWING
                                    .into_iter()
                                    .filter(|next| *next != status)
                                {
                                    let view = view.clone();
                                    menu =
                                        menu.item(PopupMenuItem::new(follow_label(next)).on_click(
                                            move |_, window, cx| {
                                                let _ = view.update(cx, |this, cx| {
                                                    this.change(
                                                        window,
                                                        cx,
                                                        None,
                                                        move |api, account| {
                                                            api.seasons().set_season_follow(
                                                                season, status, next, account,
                                                            )
                                                        },
                                                    );
                                                });
                                            },
                                        ));
                                }
                                menu
                            }),
                    )
                } else {
                    actions
                };
                row.child(
                    actions.child(
                        Button::new(("remove-favorite-entry", index))
                            .small()
                            .label(match action {
                                FavoriteEntryTarget::Pgc { .. } => "取消追更",
                                _ => "取消收藏",
                            })
                            .disabled(self.busy())
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.change(window, cx, None, move |api, account| {
                                    api.favorite_categories()
                                        .remove_favorite_entry(account, action)
                                });
                            })),
                    ),
                )
            })
        };
        interactive_row(("favorite-entry-row", index), self.palette).child(row)
    }

    fn subscription_grid(
        &self,
        items: &[Subscription],
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let (grid, cover_height) = self.collection_grid(window, cx);
        grid.children(items.iter().enumerate().map(|(index, item)| {
            let kind = match item.id {
                SubscriptionId::Folder(_) => "收藏夹",
                SubscriptionId::Season(_) => "视频合集",
            };
            let subtitle = if item.available {
                format!("{kind} · {} 个内容", item.folder.media_count)
            } else {
                format!("{kind} · 已失效")
            };
            self.collection_card(
                ("favorite-subscription", index),
                &item.folder,
                subtitle,
                cover_height,
                item.available.then(|| Location::Detail {
                    id: item.id,
                    title: item.folder.title.clone(),
                    origin: DetailOrigin::Subscription,
                }),
                cx,
            )
            .child(
                div().absolute().right_2().top_2().child(
                    RowActions::default().child(
                        self.subscription_button(
                            ("remove-favorite-subscription", index),
                            item.id,
                            true,
                            cx,
                        )
                        .small()
                        .bg(rgb(self.palette.popover)),
                    ),
                ),
            )
        }))
    }

    fn empty(&self) -> Div {
        match self.location {
            Location::Favorites if self.tab == Tab::Videos && !self.keyword.is_empty() => {
                empty_state(IconName::Search, "没有匹配的内容", None, self.palette)
            }
            Location::Favorites if self.tab == Tab::Videos => {
                empty_state(IconName::Folder, "暂无收藏夹", None, self.palette)
            }
            Location::Favorites => empty_state(IconName::Star, "暂无收藏", None, self.palette),
            Location::Subscriptions => {
                empty_state(IconName::Bookmark, "暂无订阅", None, self.palette)
            }
            Location::Detail { .. } => ui::notice(
                self.palette,
                if self.keyword.is_empty() {
                    "暂无内容"
                } else {
                    "没有匹配的内容"
                },
                None,
            ),
        }
    }

    fn body(&self, window: &Window, cx: &Context<Self>) -> Div {
        match &self.data {
            Read::Idle | Read::Loading { .. } => ui::notice(self.palette, "正在加载…", None),
            Read::Failed(error) if error.needs_sign_in() => {
                ui::notice(self.palette, "需要登录", Some(&error.to_string())).child(
                    crate::account_view::login_button(
                        "login-favorites",
                        app_core::accounts::Purpose::Main,
                        cx,
                        |view, _, cx| {
                            view.refresh_account(cx);
                        },
                    ),
                )
            }
            Read::Failed(error) => {
                let title = if matches!(self.location, Location::Subscriptions) {
                    "无法加载订阅"
                } else {
                    "无法加载收藏"
                };
                ui::notice(self.palette, title, Some(&error.to_string())).child(
                    Button::new("retry-favorites")
                        .label("重试")
                        .on_click(cx.listener(|view, _, _, cx| view.load(cx))),
                )
            }
            Read::Ready(Page::Guest) => match self.location {
                Location::Subscriptions => AuthGateEmptyState::Subscriptions,
                _ => AuthGateEmptyState::Favorites,
            }
            .render(self.palette, cx),
            Read::Ready(Page::Resources(resources)) => self.resource_rows(resources, window, cx),
            Read::Ready(Page::Entries(page)) if !page.items.is_empty() => {
                div().flex().flex_col().gap_2().children(
                    page.items
                        .iter()
                        .enumerate()
                        .map(|(index, item)| self.category_entry(index, item, cx)),
                )
            }
            Read::Ready(Page::Subscriptions(page)) if !page.items.is_empty() => {
                self.subscription_grid(&page.items, window, cx)
            }
            _ => self.empty(),
        }
    }

    fn order_rows(&self, cx: &Context<Self>) -> Option<Vec<OrderRow>> {
        match self.panel.as_ref()? {
            Panel::FolderOrder(order) => Some(
                order
                    .items
                    .iter()
                    .enumerate()
                    .map(|(index, folder)| {
                        let card = self.card(
                            "favorite-order-card",
                            &folder.title,
                            &folder_summary(folder),
                            folder.cover.as_ref(),
                            None,
                            None,
                            cx,
                        );
                        self.order_row(order, index, card, cx)
                    })
                    .collect(),
            ),
            Panel::ResourceOrder { order, .. } => Some(
                order
                    .items
                    .iter()
                    .enumerate()
                    .map(|(index, (_, item))| {
                        let card = self.card(
                            "favorite-order-card",
                            &item.title,
                            &item.subtitle,
                            item.cover.as_ref(),
                            None,
                            None,
                            cx,
                        );
                        self.order_row(order, index, card, cx)
                    })
                    .collect(),
            ),
            _ => None,
        }
    }

    fn order_row<T: OrderItem>(
        &self,
        order: &OrderList<T>,
        index: usize,
        card: AnyElement,
        cx: &Context<Self>,
    ) -> OrderRow {
        let key = order.items[index].key();
        let buttons = Direction::ALL.map(|direction| {
            Button::new(direction.label())
                .small()
                .label(direction.label())
                .disabled(self.busy() || order.destination(index, direction).is_none())
                .on_click(
                    cx.listener(move |view, event: &gpui_kit::ClickEvent, _, cx| {
                        view.move_order_item(key, direction, event.is_keyboard(), cx);
                    }),
                )
        });
        OrderRow {
            id: key.element_id(),
            revision: order.revision,
            child: self
                .item(cx)
                .flex_shrink_0()
                .bg(rgb(self.palette.background))
                .block_mouse_except_scroll()
                .child(card)
                .children(buttons)
                .into_any_element(),
        }
    }

    fn editor(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let locked = editor.folder.as_ref().is_some_and(Folder::is_default);
        let busy = self.busy();
        let selected_cover = editor
            .local_cover
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned());
        bar()
            .child(
                Input::new(&editor.title)
                    .w(rems(16.))
                    .disabled(locked || busy),
            )
            .when(!locked, |bar| {
                bar.child(
                    Textarea::new(&editor.intro)
                        .w(rems(21.))
                        .h(rems(4.5))
                        .disabled(busy),
                )
                .child(
                    Button::new("choose-favorite-cover")
                        .label("选择封面")
                        .disabled(busy)
                        .on_click(cx.listener(|view, _, _, cx| view.choose_cover(cx))),
                )
                .when_some(selected_cover, |bar, name| bar.child(self.caption(name)))
                .when(
                    editor.cover.is_some() || editor.local_cover.is_some(),
                    |bar| {
                        bar.child(
                            Button::new("clear-favorite-cover")
                                .label("移除封面")
                                .disabled(busy)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    if let Some(Panel::Editor(editor)) = &mut view.panel {
                                        editor.cover = None;
                                        editor.local_cover = None;
                                        cx.notify();
                                    }
                                })),
                        )
                    },
                )
            })
            .child(
                choice(
                    "favorite-folder-privacy",
                    if editor.public { "公开" } else { "私密" },
                    editor.public,
                )
                .disabled(busy)
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(Panel::Editor(editor)) = &mut view.panel {
                        editor.public = !editor.public;
                        cx.notify();
                    }
                })),
            )
            .child(
                Button::new("save-favorite-folder")
                    .primary()
                    .label("保存收藏夹")
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, window, cx| view.save_folder(window, cx))),
            )
    }

    fn panel(&self, cx: &Context<Self>) -> Option<Div> {
        let busy = self.busy();
        let inside = match self.panel.as_ref()? {
            Panel::Editor(editor) => self.editor(editor, cx),
            Panel::FolderOrder(_) => bar().child(
                Button::new("save-favorite-folder-order")
                    .primary()
                    .label("保存收藏夹顺序")
                    .disabled(busy)
                    .on_click(
                        cx.listener(|view, _, window, cx| view.save_folder_order(window, cx)),
                    ),
            ),
            Panel::ResourceOrder { .. } => bar().child(
                Button::new("save-favorite-resource-order")
                    .primary()
                    .label("保存视频顺序")
                    .disabled(busy)
                    .on_click(
                        cx.listener(|view, _, window, cx| view.save_resource_order(window, cx)),
                    ),
            ),
            Panel::Confirm(confirm) => bar().child(self.caption(confirm.title())).child(
                Button::new("confirm-favorite-change")
                    .primary()
                    .label("确认")
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, window, cx| view.confirm(window, cx))),
            ),
            Panel::Share { folder, text } => {
                let folder = *folder;
                let text = text.clone();
                bar()
                    .child(Input::new(&text).w(rems(21.)).disabled(busy))
                    .child(
                        Button::new("publish-favorite-folder")
                            .primary()
                            .label("发布动态")
                            .disabled(busy)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                let text = text.read(cx).value().to_string();
                                view.change(
                                    window,
                                    cx,
                                    Some("已分享到动态".into()),
                                    move |api, account| {
                                        api.favorites()
                                            .share_favorite_folder(account, folder, &text)
                                    },
                                );
                            })),
                    )
            }
        };
        Some(
            inside.child(
                Button::new("close-favorite-panel")
                    .ghost()
                    .label("取消")
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.dismiss_panel(cx);
                    })),
            ),
        )
    }

    fn pager(&self, cx: &Context<Self>) -> Option<Div> {
        let Read::Ready(data) = &self.data else {
            return None;
        };
        let previous = self.page > 1;
        let next = data.has_more();
        if !previous && !next {
            return None;
        }
        let page = match data {
            Page::Resources(data) => data.server_page,
            _ => self.page,
        };
        Some(
            bar()
                .justify_center()
                .pb_2()
                .child(
                    Button::new("previous-favorite-page")
                        .label("上一页")
                        .disabled(!previous || self.busy())
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.page -= 1;
                            view.load(cx);
                        })),
                )
                .child(self.caption(format!("第 {page} 页")))
                .child(
                    Button::new("next-favorite-page")
                        .label("下一页")
                        .disabled(!next || self.busy())
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.page += 1;
                            view.load(cx);
                        })),
                ),
        )
    }
}

impl Render for FavoritesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if matches!(self.data, Read::Ready(Page::Guest)) {
            return self.body(window, cx);
        }
        let reveal = match self.panel.as_mut() {
            Some(Panel::FolderOrder(order)) => order.take_reveal(),
            Some(Panel::ResourceOrder { order, .. }) => order.take_reveal(),
            _ => None,
        };
        if let Some(index) = reveal {
            self.scroll.scroll_to_item(index);
        }
        let list = div().id("favorite-items");
        let list = if let Some(rows) = self.order_rows(cx) {
            list.flex().flex_col().gap_2().children(rows)
        } else {
            list.child(self.body(window, cx))
        };
        let layout = match &self.location {
            Location::Favorites | Location::Subscriptions => {
                let title = match self.location {
                    Location::Favorites => Library::Favorites,
                    _ => Library::Subscriptions,
                }
                .label();
                let mut header = self.root_header(title, cx);
                if let Some(notice) = &self.notice {
                    header = header.filter(self.caption(notice));
                }
                if self.work.is_some() {
                    header = header.filter(self.caption("正在处理…"));
                }
                PageLayout::new(&self.scroll, header, list).render()
            }
            Location::Detail { title, .. } => {
                let mut top = div().px_3().pt_3().flex().flex_col().gap_2();
                if let Some(panel) = self.panel(cx) {
                    top = top.child(panel);
                } else {
                    let resources = match &self.data {
                        Read::Ready(Page::Resources(resources)) => Some(resources),
                        _ => None,
                    };
                    top = top.child(self.detail_controls(title, resources, cx));
                    if let Some(resources) = resources
                        && self.source().is_some()
                    {
                        top = top
                            .child(self.resources_controls(resources, cx))
                            .children(self.selection(resources, cx));
                    }
                }
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        top.when_some(self.notice.as_ref(), |view, notice| {
                            view.child(self.caption(notice))
                        })
                        .when(self.work.is_some(), |view| {
                            view.child(self.caption("正在处理…"))
                        }),
                    )
                    .child(ui::scroll_area(&self.scroll, list.px_3().pb_3()))
            }
        };
        layout.children(self.panel.is_none().then(|| self.pager(cx)).flatten())
    }
}

fn bar() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn choice(id: impl Into<gpui_kit::ElementId>, label: &'static str, selected: bool) -> Button {
    let button = Button::new(id).label(label);
    if selected {
        button.primary()
    } else {
        button.ghost()
    }
}

fn folder_summary(folder: &Folder) -> String {
    let privacy = if folder.is_public() {
        "公开"
    } else {
        "私密"
    };
    format!("{privacy} · {} 个内容", folder.media_count)
}

fn follow_label(status: FollowStatus) -> &'static str {
    match status {
        FollowStatus::Finished => "看过",
        _ => status.label(),
    }
}
