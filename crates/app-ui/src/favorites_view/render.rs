use app_core::{
    favorites::{
        FavoriteEntry, FavoriteEntryTarget, Folder, MANUAL_SORT_LIMIT, Subscription,
        SubscriptionId, Transfer,
    },
    links::LinkTarget,
    pgc::FollowStatus,
};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Div, ElementId, FontWeight, Window,
    base::input::InputState,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, Textarea},
        menu::{DropdownMenu, PopupMenuItem},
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
    gallery::{VideoCardMenu, VideoCreator},
    ui::{self, Read},
};

impl FavoritesView {
    fn caption(&self, text: impl Into<String>) -> Div {
        div()
            .text_sm()
            .text_color(rgb(self.palette.muted))
            .child(text.into())
    }

    fn tabs(&self, cx: &Context<Self>) -> Div {
        bar().children(Tab::ALL.map(|tab| {
            choice(("favorite-tab", tab as usize), tab.label(), self.tab == tab)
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

    fn category_controls(&self, cx: &Context<Self>) -> Div {
        match self.tab {
            Tab::Anime | Tab::Films => bar().children(FollowStatus::FOLLOWING.map(|status| {
                choice(
                    ("favorite-follow-filter", status as usize),
                    follow_label(status),
                    self.follow == status,
                )
                .disabled(self.work.is_some())
                .on_click(cx.listener(move |view, _, _, cx| {
                    if view.follow != status {
                        view.follow = status;
                        view.first(cx);
                    }
                }))
            })),
            Tab::Notes => bar().children(
                [
                    (NoteKind::Private, "未发布笔记"),
                    (NoteKind::Published, "公开笔记"),
                ]
                .map(|(kind, label)| {
                    choice(
                        ("favorite-note-filter", kind as usize),
                        label,
                        self.notes == kind,
                    )
                    .disabled(self.work.is_some())
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if view.notes != kind {
                            view.notes = kind;
                            view.notice = None;
                            view.first(cx);
                        }
                    }))
                }),
            ),
            _ => bar(),
        }
    }

    fn controls(&self, cx: &Context<Self>) -> Div {
        let busy = self.busy();
        let works = self.work.is_some();
        let mut controls = bar();
        if let Location::Detail { title, .. } = &self.location {
            let info = match &self.data {
                Read::Ready(Page::Resources(resources)) => resources.info.as_ref(),
                _ => None,
            };
            let title = info.map_or(title, |info| &info.title);
            controls = controls.child(
                div()
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_clamp(2)
                    .child(title.clone()),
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
        if matches!(self.location, Location::Favorites)
            && self.tab == Tab::Videos
            && self.uid.is_some()
        {
            controls = controls
                .child(
                    Button::new("new-favorite-folder")
                        .label("新建收藏夹")
                        .disabled(busy)
                        .on_click(
                            cx.listener(|view, _, window, cx| view.edit_folder(None, window, cx)),
                        ),
                )
                .child(
                    Button::new("sort-favorite-folders")
                        .label("收藏夹排序")
                        .disabled(
                            busy || self
                                .folders
                                .iter()
                                .filter(|folder| !folder.is_default())
                                .count()
                                < 2,
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.panel =
                                Some(Panel::FolderOrder(OrderList::new(view.folders.clone())));
                            view.scroll.set_offset(Default::default());
                            cx.notify();
                        })),
                );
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

    fn resources_controls(&self, resources: &Resources, cx: &Context<Self>) -> Div {
        let busy = self.busy();
        let mut tools = bar()
            .child(
                Button::new("favorite-play-all")
                    .primary()
                    .label("播放全部")
                    .disabled(busy || resources.items.is_empty())
                    .on_click(cx.listener(|view, _, _, cx| view.play_all(cx))),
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
            let view = cx.entity().downgrade();
            tools = tools.child(
                Button::new("favorite-order")
                    .label(self.order.label())
                    .disabled(busy)
                    .dropdown_menu(move |mut menu, _, _| {
                        for order in FavoriteOrder::ALL {
                            let view = view.clone();
                            menu = menu.item(PopupMenuItem::new(order.label()).on_click(
                                move |_, _, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.order = order;
                                        this.first(cx);
                                    });
                                },
                            ));
                        }
                        menu
                    }),
            );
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
                            .on_click(cx.listener(move |view, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(link.to_string()));
                                view.notice = Some("已复制链接。".into());
                                cx.notify();
                            })),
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
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.start_resource_order(folder, cx)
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
            .on_click(cx.listener(move |view, _, _, cx| {
                view.change(
                    cx,
                    if subscribed {
                        "已取消订阅。"
                    } else {
                        "已订阅。"
                    },
                    move |api, account| {
                        api.favorites()
                            .set_favorite_subscription(account, id, !subscribed)
                    },
                );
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
            .child(self.caption(format!("已选 {count} 项")))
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
                    let target = folder.id;
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(folder.title.clone()).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |view, cx| {
                                view.transfer(source, target, operation, cx)
                            });
                        },
                    ));
                }
                menu
            })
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
                metrics.thumbnail(cover, None, self.palette)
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

    fn folder_rows(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().font_weight(FontWeight::SEMIBOLD).child("我的收藏夹"))
            .children(self.folders.iter().enumerate().map(|(index, folder)| {
                self.item(cx)
                    .when(index + 1 < self.folders.len(), |row| {
                        row.border_b_1().border_color(rgb(self.palette.border))
                    })
                    .child(self.card(
                        ("favorite-folder", index),
                        &folder.title,
                        &folder_summary(folder),
                        folder.cover.as_ref(),
                        Some(Event::Show(Location::Detail {
                            id: SubscriptionId::Folder(folder.id),
                            title: folder.title.clone(),
                            origin: DetailOrigin::Folder,
                        })),
                        None,
                        cx,
                    ))
            }))
    }

    fn resource_rows(&self, resources: &Resources, cx: &Context<Self>) -> Div {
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
            return rows.child(self.folder_rows(cx));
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

    fn category_entry(&self, index: usize, item: &FavoriteEntry, cx: &Context<Self>) -> Div {
        let card = self.card(
            ("favorite-entry", index),
            &item.title,
            &item.subtitle,
            item.cover.as_ref(),
            item.link.clone().map(Event::Open),
            None,
            cx,
        );
        if let Some(FavoriteEntryTarget::Note { kind, id }) = item.action {
            let busy = self.busy() || self.panel.is_some();
            return self
                .item(cx)
                .child(
                    Checkbox::new(("select-favorite-note", index))
                        .checked(self.selected_notes.contains(&id))
                        .disabled(busy)
                        .on_click(
                            cx.listener(move |view, _: &bool, _, cx| view.toggle_note(id, cx)),
                        ),
                )
                .child(card)
                .child(
                    Button::new(("remove-favorite-note", index))
                        .small()
                        .label("删除笔记")
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.confirm_note_deletion(kind, vec![id], cx)
                        })),
                );
        }
        self.item(cx)
            .child(card)
            .when_some(item.action, |row, action| {
                let row = if let FavoriteEntryTarget::Pgc { season, status } = action {
                    let view = cx.entity().downgrade();
                    row.child(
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
                                            move |_, _, cx| {
                                                let _ = view.update(cx, |this, cx| {
                                                    this.change(
                                                        cx,
                                                        "已更新追番状态。",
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
                    row
                };
                row.child(
                    Button::new(("remove-favorite-entry", index))
                        .small()
                        .label(match action {
                            FavoriteEntryTarget::Pgc { .. } => "取消追更",
                            _ => "取消收藏",
                        })
                        .disabled(self.busy())
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.change(cx, "已取消收藏。", move |api, account| {
                                api.favorite_categories()
                                    .remove_favorite_entry(account, action)
                            });
                        })),
                )
            })
    }

    fn subscription_row(&self, index: usize, item: &Subscription, cx: &Context<Self>) -> Div {
        let kind = match item.id {
            SubscriptionId::Folder(_) => "收藏夹",
            SubscriptionId::Season(_) => "视频合集",
        };
        let subtitle = if item.available {
            format!("{kind} · {} 个内容", item.folder.media_count)
        } else {
            format!("{kind} · 已失效")
        };
        self.item(cx)
            .child(self.card(
                ("favorite-subscription", index),
                &item.folder.title,
                &subtitle,
                item.folder.cover.as_ref(),
                item.available.then(|| {
                    Event::Show(Location::Detail {
                        id: item.id,
                        title: item.folder.title.clone(),
                        origin: DetailOrigin::Subscription,
                    })
                }),
                None,
                cx,
            ))
            .child(self.subscription_button(
                ("remove-favorite-subscription", index),
                item.id,
                true,
                cx,
            ))
    }

    fn empty(&self) -> Div {
        ui::notice(
            self.palette,
            if self.keyword.is_empty() {
                "暂无内容"
            } else {
                "没有匹配的内容"
            },
            None,
        )
    }

    fn body(&self, cx: &Context<Self>) -> Div {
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
                ui::notice(self.palette, "无法加载收藏", Some(&error.to_string())).child(
                    Button::new("retry-favorites")
                        .label("重试")
                        .on_click(cx.listener(|view, _, _, cx| view.load(cx))),
                )
            }
            Read::Ready(Page::SignIn) => ui::notice(self.palette, "请登录主账号", None).child(
                Button::new("favorites-sign-in")
                    .primary()
                    .label("账号与登录")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::SignIn))),
            ),
            Read::Ready(Page::Resources(resources)) => self.resource_rows(resources, cx),
            Read::Ready(Page::Entries(page)) if !page.items.is_empty() => {
                div().flex().flex_col().gap_2().children(
                    page.items
                        .iter()
                        .enumerate()
                        .map(|(index, item)| self.category_entry(index, item, cx)),
                )
            }
            Read::Ready(Page::Subscriptions(page)) if !page.items.is_empty() => {
                div().flex().flex_col().gap_2().children(
                    page.items
                        .iter()
                        .enumerate()
                        .map(|(index, item)| self.subscription_row(index, item, cx)),
                )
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
                    .on_click(cx.listener(|view, _, _, cx| view.save_folder(cx))),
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
                    .on_click(cx.listener(|view, _, _, cx| view.save_folder_order(cx))),
            ),
            Panel::ResourceOrder { .. } => bar().child(
                Button::new("save-favorite-resource-order")
                    .primary()
                    .label("保存视频顺序")
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, _, cx| view.save_resource_order(cx))),
            ),
            Panel::Confirm(confirm) => bar().child(self.caption(confirm.title())).child(
                Button::new("confirm-favorite-change")
                    .primary()
                    .label("确认")
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, _, cx| view.confirm(cx))),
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
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let text = text.read(cx).value().to_string();
                                view.change(cx, "已分享到动态。", move |api, account| {
                                    api.favorites()
                                        .share_favorite_folder(account, folder, &text)
                                });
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let reveal = match self.panel.as_mut() {
            Some(Panel::FolderOrder(order)) => order.take_reveal(),
            Some(Panel::ResourceOrder { order, .. }) => order.take_reveal(),
            _ => None,
        };
        if let Some(index) = reveal {
            self.scroll.scroll_to_item(index);
        }
        let resources = match &self.data {
            Read::Ready(Page::Resources(resources)) => Some(resources),
            _ => None,
        };
        let top: Vec<AnyElement> = if let Some(panel) = self.panel(cx) {
            vec![panel.into_any_element()]
        } else {
            let mut controls = Vec::new();
            if matches!(self.location, Location::Favorites) {
                controls.push(self.tabs(cx).into_any_element());
                if self.tab != Tab::Videos {
                    controls.push(self.category_controls(cx).into_any_element());
                }
            }
            controls.push(self.controls(cx).into_any_element());
            if let Some(resources) = resources
                && self.source().is_some()
            {
                controls.push(self.resources_controls(resources, cx).into_any_element());
                if let Some(selection) = self.selection(resources, cx) {
                    controls.push(selection.into_any_element());
                }
            }
            if self.tab == Tab::Notes && !self.selected_notes.is_empty() {
                controls.push(
                    bar()
                        .child(self.caption(format!("已选 {} 条笔记", self.selected_notes.len())))
                        .child(
                            Button::new("delete-selected-notes")
                                .label("删除所选笔记")
                                .disabled(self.busy())
                                .on_click(cx.listener(|view, _, _, cx| {
                                    let ids = view.selected_notes.iter().copied().collect();
                                    view.confirm_note_deletion(view.notes, ids, cx);
                                })),
                        )
                        .child(
                            Button::new("clear-note-selection")
                                .ghost()
                                .label("清空选择")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.selected_notes.clear();
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                );
            }
            controls
        };
        let list = div()
            .id("favorite-items")
            .px_3()
            .pb_3();
        let list = if let Some(rows) = self.order_rows(cx) {
            list.flex().flex_col().gap_2().children(rows)
        } else {
            list.child(self.body(cx))
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .px_3()
                    .pt_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(top)
                    .when_some(self.notice.as_ref(), |view, notice| {
                        view.child(self.caption(notice))
                    })
                    .when(self.work.is_some(), |view| {
                        view.child(self.caption("正在处理…"))
                    }),
            )
            .child(ui::scroll_area(&self.scroll, list))
            .children(self.panel.is_none().then(|| self.pager(cx)).flatten())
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
