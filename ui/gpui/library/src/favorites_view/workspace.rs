#[path = "resources.rs"]
mod resources;
#[path = "sidebar.rs"]
mod sidebar;
use crate::relations_view::host;
use ui_nsh_widgets::{favorites as widgets, library_list::PageState};
use super::{reorder::OrderKey, directory::Group};
use std::num::NonZeroU64;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Group(Group),
    Select(Option<(SubscriptionId, DetailOrigin)>, FavoritesTab),
    Filter(usize),
    Folder(widgets::FolderAction),
    Close,
    ClearCover,
    ChooseCover,
    Move(OrderKey, bool),
    Batch(NonZeroU64, widgets::Selection),
    Retry,
    Back,
    New,
    Toggle,
    SaveOrder,
    Share,
}

use app_core::{
    favorites::{FavoriteEntry, FavoriteEntryTarget, Folder, SubscriptionId},
    pgc::FollowStatus,
};
use gpui_kit::{
    AnyElement, Context, Div, ElementId, Stateful, Window,
    accesskit::Role,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, Textarea},
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb,
};

use super::{
    Append, DetailOrigin, FavoritesEvent, FavoriteOrder, FavoritesTab, FavoritesView, Location,
    NoteKind, Page, Panel, ResourceKey, Resources,
    reorder::{Direction, OrderItem, OrderList, OrderRow},
};
use ui_core::snapshot::Read;
use ui_core::services::CurrentSettings;
use ui_kit::{
    gallery::{CardMenu, CardRemoval, VideoCardMenu, VideoCreator},
    ui::{
        self, AuthGateEmptyState,
        browse::CONTROL_HEIGHT,
        grid::{CardGrid, Region, TileTitle},
        page::{
            MediaLayout, PageLayout, RowActions, RowSelection, VideoRow, library_body_width,
            list_playback_button, more_button,
        },
    },
};

impl FavoritesView {
    fn caption(&self, text: impl Into<String>) -> Div {
        ui::caption(self.palette).text_sm().child(text.into())
    }

    pub(super) fn dispatch(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        use Action as A;
        match action {
            A::Group(group) => {
                if let Some(directory) = &mut self.directory {
                    directory.collapsed.toggle(group);
                    cx.notify()
                }
            }
            A::Toggle if self.panel.is_none() => {
                if let Some(directory) = &mut self.directory {
                    directory.expanded = !directory.expanded;
                    cx.notify()
                }
            }
            A::Select(item, tab) if self.panel.is_none() && self.work.is_none() => {
                let location = if let Some((id, origin)) = item {
                    let title = match origin {
                        DetailOrigin::Folder => self
                            .folders
                            .iter()
                            .find(|f| SubscriptionId::Folder(f.id) == id)
                            .map(|f| f.title.clone()),
                        _ => self
                            .directory
                            .as_ref()
                            .and_then(|d| d.subscriptions.iter().find(|f| f.id == id && f.available))
                            .map(|f| f.folder.title.clone()),
                    };
                    let Some(title) = title else { return };
                    Location::Detail { id, title, origin }
                } else {
                    Location::Favorites
                };
                if self.tab == tab && self.same_location(&location) {
                    if let Some(directory) = &mut self.directory {
                        directory.expanded = false;
                        cx.notify();
                    }
                } else {
                    self.select_directory_item(location, tab, cx);
                }
            }
            A::Back if self.work.is_none() => cx.emit(FavoritesEvent::CloseFolder),
            A::Retry => self.load(cx),
            A::Filter(i) if self.work.is_none() => match self.tab {
                FavoritesTab::Anime | FavoritesTab::Films => {
                    if let Some(&status) = FollowStatus::FOLLOWING.get(i)
                        && self.follow != status
                    {
                        self.follow = status;
                        self.first(cx);
                    }
                }
                FavoritesTab::Notes => {
                    if let Some(&kind) = [NoteKind::Private, NoteKind::Published].get(i)
                        && kind != self.notes
                    {
                        self.notes = kind;
                        self.first(cx);
                    }
                }
                _ => (),
            },
            A::Move(key, down) => self.move_order_item(
                key,
                if down { Direction::Down } else { Direction::Up },
                window.last_input_was_keyboard(),
                cx,
            ),
            _ if self.busy() => (),
            A::New if self.uid.is_some() && self.panel.is_none() => self.edit_folder(None, window, cx),
            A::Close => {
                self.dismiss_panel(cx);
            }
            A::ChooseCover => self.choose_cover(window, cx),
            A::ClearCover => {
                if let Some(Panel::Editor(editor)) = &mut self.panel {
                    editor.cover = None;
                    editor.local_cover = None;
                    cx.notify();
                }
            }
            A::Folder(widgets::FolderAction::Privacy) => {
                if let Some(Panel::Editor(editor)) = &mut self.panel {
                    editor.public = !editor.public;
                    cx.notify();
                }
            }
            A::Folder(widgets::FolderAction::Save) => self.save_folder(window, cx),
            A::SaveOrder => match self.panel {
                Some(Panel::FolderOrder(_)) => self.save_folder_order(window, cx),
                Some(Panel::ResourceOrder { .. }) => self.save_resource_order(window, cx),
                _ => (),
            },
            A::Share => {
                if let Some(Panel::Share { folder, text }) = &self.panel {
                    let folder = *folder;
                    let text = text.read(cx).value().to_string();
                    self.change(window, cx, "已分享到动态".into(), move |api, account| {
                        api.favorites().share_favorite_folder(account, folder, &text)
                    });
                }
            }
            A::Batch(folder, action)
                if self.folder_id() == Some(folder) && self.batch_selection.is_some() =>
            {
                match action {
                    widgets::Selection::Done => self.finish_batch(cx),
                    widgets::Selection::All => {
                        if let (Some(selection), Read::Ready(Page::Resources(resources))) =
                            (&mut self.batch_selection, &self.data)
                        {
                            if selection.len() == resources.positions.len() {
                                selection.clear();
                            } else {
                                selection.clone_from(&resources.positions);
                            }
                            cx.notify();
                        }
                    }
                    widgets::Selection::Remove if self.owned_folder().is_some() => {
                        self.confirm_resource_removal(folder, self.selected_resources(), window, cx)
                    }
                    _ => (),
                }
            }
            _ => (),
        }
    }

    fn same_location(&self, location: &Location) -> bool {
        match (&self.location, location) {
            (Location::Detail { id: a, .. }, Location::Detail { id: b, .. }) => a == b,
            (Location::Favorites, Location::Favorites) => true,
            _ => false,
        }
    }

    fn root_header(&self, cx: &Context<Self>) -> Div {
        if let Some(panel) = self.panel(cx) {
            return panel;
        }
        let options = match self.tab {
            FavoritesTab::Anime | FavoritesTab::Films => FollowStatus::FOLLOWING
                .map(|status| (follow_label(status), self.follow == status))
                .to_vec(),
            FavoritesTab::Notes => vec![
                ("未发布笔记", self.notes == NoteKind::Private),
                ("公开笔记", self.notes == NoteKind::Published),
            ],
            _ => vec![],
        };
        div()
            .w_full()
            .child(host::panel(
                "favorites-root",
                self.palette,
                (self.tab.label(), options, self.work.is_none()),
                &self.events,
                vec![],
                |(title, options, enabled), ctx, s, tx| {
                    widgets::category_header(ctx, title, options, s, *enabled, move |i| {
                        tx.send(Action::Filter(i))
                    })
                },
            ))
            .when(!self.selected_notes.is_empty(), |header| {
                header.child(self.note_selection(cx))
            })
    }
    fn favorite_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let sortable = self.folders.iter().filter(|folder| !folder.is_default()).count() >= 2;
        let view = cx.weak_entity();
        more_button("favorite-actions")
            .h(CONTROL_HEIGHT)
            .disabled(self.busy() || self.panel.is_some())
            .dropdown_menu_with_anchor(gpui_kit::Anchor::TopCenter, move |menu, _, _| {
                let sort_view = view.clone();
                menu.item(PopupMenuItem::new("收藏夹排序").disabled(!sortable).on_click(
                    move |_, _, cx| {
                        let _ = sort_view.update(cx, |view, cx| {
                            view.panel = Some(Panel::FolderOrder(OrderList::new(view.folders.clone())));
                            view.scroll.set_offset(Default::default());
                            cx.notify();
                        });
                    },
                ))
            })
    }

    fn resource_order(&self, cx: &Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let selected = self.order;
        let all_on_season = self.searching_all() && self.folder_id().is_none();
        let reverse = self.reversed();
        let searchable = self.folder_id().is_some() || self.searching_all();
        let directions = [(false, "正序"), (true, "倒序")];
        let direction = directions[usize::from(reverse)].1;
        let label = match (searchable, reverse) {
            (true, true) => format!("{} · 倒序", selected.label()),
            (true, false) => selected.label().to_owned(),
            (false, _) => direction.to_owned(),
        };
        Button::new("favorite-order")
            .small()
            .ghost()
            .h(CONTROL_HEIGHT)
            .dropdown_caret(true)
            .label(label)
            .disabled(self.busy())
            .dropdown_menu_with_anchor(gpui_kit::Anchor::TopCenter, move |mut menu, _, _| {
                if searchable {
                    for order in FavoriteOrder::ALL {
                        let view = view.clone();
                        menu = menu.item(
                            PopupMenuItem::new(order.label()).checked(order == selected).on_click(
                                move |_, _, cx| {
                                    let _ = view.update(cx, |view, cx| {
                                        if view.order != order {
                                            view.order = order;
                                            view.first(cx);
                                        }
                                    });
                                },
                            ),
                        );
                    }
                    if all_on_season {
                        return menu;
                    }
                    menu = menu.separator();
                }
                directions.into_iter().fold(menu, |menu, (direction, label)| {
                    let view = view.clone();
                    menu.item(PopupMenuItem::new(label).checked(reverse == direction).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |view, cx| {
                                if view.reverse != direction {
                                    view.reverse = direction;
                                    view.first(cx);
                                }
                            });
                        },
                    ))
                })
            })
    }

    fn playback_control(
        &self,
        resources: Option<&Resources>,
        cx: &Context<Self>,
    ) -> ui::page::ListPlaybackButton {
        let tooltip = match self.location {
            _ if !self.keyword.is_empty() => "播放搜索结果中的全部视频",
            Location::Detail { id: SubscriptionId::Season(_), .. } => "播放此合集中的全部视频",
            _ => "播放当前收藏列表",
        };
        list_playback_button(
            "favorite-playback",
            !self.busy() && resources.is_some_and(|resources| !resources.items.is_empty()),
            tooltip,
            self.palette,
            cx,
            Self::play_list,
        )
    }

    fn set_subscription(
        &mut self,
        id: SubscriptionId,
        subscribed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !subscribed && matches!(id, SubscriptionId::Season(_)) {
            let revision = self.revision;
            let answer = ui::confirm_collection_unsubscribe(window, cx);
            cx.spawn_in(window, async move |view, cx| {
                if answer.recv().await == Ok(true) {
                    let _ = view.update_in(cx, |view, window, cx| {
                        if view.revision == revision {
                            view.apply_subscription(id, false, window, cx);
                        }
                    });
                }
            })
            .detach();
            return;
        }
        self.apply_subscription(id, subscribed, window, cx);
    }

    fn apply_subscription(
        &mut self,
        id: SubscriptionId,
        subscribed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let receipt = if subscribed {
            "已订阅"
        } else {
            "已取消订阅"
        };
        self.change(window, cx, receipt.into(), move |api, account| {
            api.favorites().set_favorite_subscription(account, id, subscribed)
        });
    }

    fn note_selection(&self, cx: &Context<Self>) -> Div {
        bar()
            .child(self.caption(format!("已选 {} 条笔记", self.selected_notes.len())))
            .child(
                Button::new("delete-selected-notes")
                    .small()
                    .label("删除所选笔记")
                    .disabled(self.busy())
                    .on_click(cx.listener(|view, _, window, cx| {
                        let ids = view.selected_notes.iter().copied().collect();
                        view.confirm_note_deletion(view.notes, ids, window, cx);
                    })),
            )
            .child(
                Button::new("clear-note-selection")
                    .small()
                    .ghost()
                    .label("清空选择")
                    .disabled(self.busy())
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.selected_notes.clear();
                        cx.notify();
                    })),
            )
    }

    fn video_menu(
        &self,
        title: &str,
        cover: Option<&str>,
        event: &Option<FavoritesEvent>,
        creator: Option<VideoCreator>,
        cx: &Context<Self>,
    ) -> Option<VideoCardMenu> {
        match event {
            Some(FavoritesEvent::Video { link, card, .. }) => {
                let link = link.clone();
                let card = card.clone();
                Some(VideoCardMenu::new(link.clone(), title, cover, creator).on_play(cx.listener(
                    move |_, _, _, cx| {
                        cx.emit(FavoritesEvent::Video {
                            link: link.clone(),
                            card: card.clone(),
                            play_now: true,
                        });
                    },
                )))
            }
            Some(FavoritesEvent::Open(target)) => {
                VideoCardMenu::from_link(target, title, cover, creator)
            }
            _ => None,
        }
    }

    fn card_link(
        &self,
        element: Stateful<Div>,
        title: &str,
        event: Option<FavoritesEvent>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let accent = self.palette.accent;
        let hover = self.palette.hover_fill();
        element.when_some(event, |item, event| {
            item.role(Role::Link)
                .aria_label(title.to_owned())
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .hover(move |item| item.text_color(rgb(accent)))
                .focus_visible(move |item| item.bg(hover).text_color(rgb(accent)))
                .on_click(cx.listener(move |_, click, window, cx| {
                    if ui_kit::gallery::WindowOpener::modified(click, cx) {
                        let target = match &event {
                            FavoritesEvent::Video { link, .. } => {
                                Some(app_core::links::LinkTarget::Video(link.clone()))
                            }
                            FavoritesEvent::Open(target) => Some(target.clone()),
                            _ => None,
                        };
                        if target.is_some_and(|target| {
                            ui_kit::gallery::WindowOpener::click_target(&target, click, window, cx)
                        }) {
                            return;
                        }
                    }
                    cx.emit(event.clone())
                }))
        })
    }

    fn media_row(&self, cx: &Context<Self>) -> ui::MediaRow {
        let scale = cx.global::<ui_core::services::CurrentSettings>().0.scale();
        ui::MediaRow::new(ui_kit::ui::page::content_width(self.detail_width(cx), scale), scale)
    }

    fn category_entry(
        &self,
        index: usize,
        item: &FavoriteEntry,
        slot: Option<&TileTitle>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let selecting = !self.selected_notes.is_empty();
        let event = item.link.clone().filter(|_| !selecting).map(FavoritesEvent::Open);
        let video = self.video_menu(&item.title, item.cover.as_deref(), &event, None, cx);
        let busy = self.busy() || self.panel.is_some();
        let remove = item.action.filter(|_| !selecting).map(|action| {
            let label = match action {
                FavoriteEntryTarget::Note { .. } => "删除笔记",
                FavoriteEntryTarget::Pgc { .. } => "取消追更",
                _ => "取消收藏",
            };
            CardRemoval::new(
                label,
                busy,
                cx.listener(move |view, _, window, cx| match action {
                    FavoriteEntryTarget::Note { kind, id } => {
                        view.confirm_note_deletion(kind, vec![id], window, cx)
                    }
                    FavoriteEntryTarget::Pgc { season, status } => {
                        view.confirm_removal(
                            window,
                            cx,
                            "取消追更？",
                            None,
                            label,
                            move |view, window, cx| {
                                view.set_pgc_follow(
                                    season,
                                    status,
                                    FollowStatus::Unfollowed,
                                    window,
                                    cx,
                                );
                            },
                        );
                    }
                    _ => view.confirm_removal(
                        window,
                        cx,
                        "取消收藏这项内容？",
                        None,
                        label,
                        move |view, window, cx| {
                            view.change(window, cx, "已取消收藏".into(), move |api, account| {
                                api.favorite_categories().remove_favorite_entry(account, action)
                            });
                        },
                    ),
                }),
            )
        });
        let menu = if selecting {
            None
        } else {
            CardMenu::managed(video, item.link.as_ref(), remove.clone())
        };
        let row = VideoRow::new(
            ("favorite-entry-row", index),
            MediaLayout::List,
            self.media_row(cx),
            self.palette,
        )
        .menu(menu);
        let cover = item.cover.as_ref().map(|cover| ui::video_cover(Some(cover)));
        let (row, content) = if let Some(slot) = slot {
            let row = row.region();
            let content = row
                .content_in_region(slot, &item.title, &item.subtitle, cover)
                .when_some(item.link.as_ref().filter(|_| !selecting), |content, target| {
                    let key = (None, ResourceKey::Link(target.clone()));
                    content.track_focus(&self.resource_focus.handle(key, cx))
                });
            (row, content)
        } else {
            let content = row.content(&item.title, &item.subtitle, cover);
            (row, content)
        };
        let card = self.card_link(content, &item.title, event, cx);
        if let Some(FavoriteEntryTarget::Note { id, .. }) = item.action {
            let checked = self.selected_notes.contains(&id);
            let checkbox = Checkbox::new("select-favorite-note")
                .accessibility_label(format!("选择 {}", item.title))
                .checked(checked)
                .disabled(busy)
                .on_click(cx.listener(move |view, _: &bool, _, cx| view.toggle_note(id, cx)));
            return row
                .selection(Some(RowSelection::checkbox_only(checkbox, checked)))
                .actions(remove.map(|remove| RowActions::default().child(remove.button())))
                .render(card);
        }
        let actions = remove.map(|remove| {
            let actions = RowActions::default();
            let actions = if let Some(FavoriteEntryTarget::Pgc { season, status }) = item.action {
                let view = cx.entity().downgrade();
                actions.child(
                    Button::new(("favorite-follow-status", index))
                        .small()
                        .label(follow_label(status))
                        .disabled(self.busy())
                        .dropdown_menu_with_anchor(
                            gpui_kit::Anchor::TopCenter,
                            move |mut menu, _, _| {
                                for next in
                                    FollowStatus::FOLLOWING.into_iter().filter(|next| *next != status)
                                {
                                    let view = view.clone();
                                    menu = menu.item(PopupMenuItem::new(follow_label(next)).on_click(
                                        move |_, window, cx| {
                                            let _ = view.update(cx, |this, cx| {
                                                this.set_pgc_follow(season, status, next, window, cx);
                                            });
                                        },
                                    ));
                                }
                                menu
                            },
                        ),
                )
            } else {
                actions
            };
            actions.child(remove.button())
        });
        row.actions(actions).render(card)
    }

    fn state(&self, state: PageState, cx: &Context<Self>) -> Div {
        let slots = matches!(state, PageState::SignIn(_))
            .then(|| {
                ui_account::login_button(
                    "login-favorites",
                    app_core::accounts::Purpose::Main,
                    cx,
                    |view, _, cx| {
                        view.refresh_account(cx);
                    },
                )
                .into_any_element()
            })
            .into_iter()
            .collect();
        div().w_full().child(host::panel(
            "favorites-state",
            self.palette,
            state,
            &self.events,
            slots,
            |state, ctx, s, tx| {
                use nsh_core::prelude::*;
                state
                    .panel(ctx)
                    .flex_none()
                    .min_h(px(180. * s))
                    .child(
                        matches!(state, PageState::SignIn(_))
                            .then(|| ui::nsh_host::slot(0).w(px(128. * s)).h(px(34. * s))),
                    )
                    .child(matches!(state, PageState::Error(_)).then(|| {
                        ui_nsh_widgets::controls::pill_button(
                            ctx,
                            None,
                            "重试",
                            || false,
                            || false,
                            move || tx.send(Action::Retry),
                        )
                    }))
            },
        ))
    }
    fn empty(&self, cx: &Context<Self>) -> Div {
        self.state(
            PageState::Empty(match self.location {
                Location::Favorites if self.tab == FavoritesTab::Videos => "暂无收藏夹",
                Location::Favorites => "暂无收藏",
                _ if self.keyword.is_empty() => "暂无内容",
                _ => "没有匹配的内容",
            }),
            cx,
        )
    }
    fn body(&self, window: &Window, cx: &Context<Self>) -> Div {
        match &self.data {
            Read::Idle | Read::Loading { .. } => self.state(PageState::Loading, cx),
            Read::Failed(error) if error.needs_sign_in() => {
                self.state(PageState::SignIn("登录后查看收藏".into()), cx)
            }
            Read::Failed(error) => self.state(PageState::Error(format!("无法加载收藏 · {error}")), cx),
            Read::Ready(Page::Guest) => {
                AuthGateEmptyState::Favorites.render(self.palette, cx, ui_account::open_guest_login)
            }
            Read::Ready(Page::Resources(resources)) => self.resource_rows(resources, window, cx),
            Read::Ready(Page::Entries { items, .. }) if !items.is_empty() => {
                let width = library_body_width(self.detail_width(cx), window);
                let grid = CardGrid::fit(width, 8. * cx.global::<CurrentSettings>().0.scale(), 1);
                let height = self.media_row(cx).height;
                let render =
                    |view: &Self, index: usize, slot: Option<&TileTitle>, cx: &Context<Self>| {
                        let Read::Ready(Page::Entries { items, .. }) = &view.data else {
                            return None;
                        };
                        Some(
                            view.category_entry(index, items.get(index)?, slot, cx)
                                .into_any_element(),
                        )
                    };
                if self.tab == FavoritesTab::Notes {
                    return div().child(grid.items(items.len(), height, cx, move |view, index, cx| {
                        render(view, index, None, cx)
                    }));
                }
                let region =
                    Region::media_rows(("favorite-category", self.tab as usize), MediaLayout::List, cx);
                div().child(grid.region_items(
                    region,
                    items.len(),
                    height,
                    cx,
                    move |view, index, slot, cx| render(view, index, Some(slot), cx),
                ))
            }
            _ => self.empty(cx),
        }
    }

    fn order_rows(&self, cx: &Context<Self>) -> Option<Vec<OrderRow>> {
        match self.panel.as_ref()? {
            Panel::FolderOrder(order) => Some(
                order
                    .items
                    .iter()
                    .enumerate()
                    .map(|(index, f)| {
                        self.order_row(order, index, &f.title, folder_summary(f), f.cover.clone(), cx)
                    })
                    .collect(),
            ),
            Panel::ResourceOrder { order, .. } => Some(
                order
                    .items
                    .iter()
                    .enumerate()
                    .map(|(index, (_, item))| {
                        self.order_row(
                            order,
                            index,
                            &item.title,
                            item.subtitle.clone(),
                            item.cover.clone(),
                            cx,
                        )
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
        title: &str,
        subtitle: String,
        cover: Option<String>,
        cx: &Context<Self>,
    ) -> OrderRow {
        use gpui_kit::{KeyDownEvent, Modifiers};
        let key = order.items[index].key();
        let allowed = Direction::ALL.map(|d| !self.busy() && order.destination(index, d).is_some());
        let palette = self.palette;
        let owner = cx.entity_id();
        let model = OrderMedia(widgets::OrderCard { title: title.to_owned(), subtitle, cover });
        let card = ui::nsh_host::Surface {
            id: "order-content".into(),
            palette,
            slots: vec![],
            model,
        };
        let controls = host::panel(
            "order-controls",
            palette,
            (key, allowed),
            &self.events,
            vec![],
            |&(key, allowed), ctx, _, tx| {
                widgets::reorder(ctx, allowed, move |down| tx.send(Action::Move(key, down)))
            },
        );
        let title = title.to_owned();
        let drag = OrderDrag { owner, key, index, title };
        let child = div()
            .id("favorite-order-card")
            .w_full()
            .bg(palette.field_fill())
            .flex()
            .items_center()
            .child(div().min_w_0().flex_1().child(card))
            .child(div().w(ui::rem(142.)).child(controls))
            .when(allowed.contains(&true), |row| {
                row.focusable()
                    .tab_stop(true)
                    .focus_visible(move |style| style.bg(palette.selection_fill()))
                    .on_key_down(cx.listener(move |state, event: &KeyDownEvent, _, cx| {
                        if event.keystroke.modifiers != Modifiers::shift() {
                            return;
                        }
                        let direction = match event.keystroke.key.as_str() {
                            "up" => Direction::Up,
                            "down" => Direction::Down,
                            _ => return,
                        };
                        cx.stop_propagation();
                        state.move_order_item(key, direction, true, cx);
                    }))
                    .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                    .drag_over::<OrderDrag>(move |style, drag, _, _| {
                        if drag.owner != owner || drag.key == key {
                            return style;
                        }
                        let style = style.border_color(rgb(palette.accent));
                        if drag.index < index {
                            style.border_b_2()
                        } else {
                            style.border_t_2()
                        }
                    })
                    .on_drop(cx.listener(move |state, drag: &OrderDrag, _, cx| {
                        if drag.owner == owner {
                            state.drop_order_item(drag.key, key, cx);
                        }
                    }))
            });
        OrderRow {
            id: key.element_id(),
            revision: order.revision,
            child: child.into_any_element(),
        }
    }
    fn panel(&self, _: &Context<Self>) -> Option<Div> {
        use widgets::PanelMode;
        let busy = self.busy();
        let mut slots = vec![];
        let mode = match self.panel.as_ref()? {
            Panel::Editor(editor) => {
                let locked = editor.folder.as_ref().is_some_and(Folder::is_default);
                slots.push(
                    Input::new(&editor.title)
                        .w_full()
                        .disabled(locked || busy)
                        .into_any_element(),
                );
                if !locked {
                    slots.push(
                        Textarea::new(&editor.intro)
                            .w_full()
                            .h_full()
                            .disabled(busy)
                            .into_any_element(),
                    );
                }
                PanelMode::Editor {
                    locked,
                    public: editor.public,
                    cover: editor
                        .local_cover
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|s| s.to_string_lossy().into_owned()),
                    clear: editor.cover.is_some() || editor.local_cover.is_some(),
                }
            }
            Panel::FolderOrder(_) => PanelMode::Order(false),
            Panel::ResourceOrder { .. } => PanelMode::Order(true),
            Panel::Share { text, .. } => {
                slots.push(Input::new(text).w_full().disabled(busy).into_any_element());
                PanelMode::Share
            }
        };
        Some(div().w_full().child(host::panel(
            "folder-form",
            self.palette,
            (mode, busy),
            &self.events,
            slots,
            |(mode, busy), ctx, s, tx| {
                use nsh_core::prelude::*;
                use widgets::PanelAction as P;
                mode.render(
                    ctx,
                    *busy,
                    ui::nsh_host::slot(0).w(px(224. * s)).max_w_full().h(px(34. * s)),
                    ui::nsh_host::slot(1).w(px(290. * s)).max_w_full().h(px(64. * s)),
                    move |event| {
                        tx.send(match event {
                            P::Folder(action) => Action::Folder(action),
                            P::Choose => Action::ChooseCover,
                            P::Clear => Action::ClearCover,
                            P::Close => Action::Close,
                            P::Order => Action::SaveOrder,
                            P::Share => Action::Share,
                        })
                    },
                )
            },
        )))
    }
    fn results(&self, window: &Window, cx: &Context<Self>) -> Div {
        let body = self.body(window, cx);
        let Read::Ready(data) = &self.data else {
            return body;
        };
        if self.panel.is_some() {
            return body;
        }
        let owner = cx.weak_entity();
        match data.next() {
            Append::Ready(_) if self.work.is_some() => body,
            Append::Ready(number) => {
                let number = *number;
                ui::page::on_list_near_bottom(
                    div().child(body),
                    ui::page::PaginationTrigger::HalfViewportBeforeBottom,
                    px(0.),
                    move |cx| {
                        let _ = owner.update(cx, |view, cx| view.append(number, cx));
                    },
                )
            }
            Append::Loading { .. } => body.child(ui::append_loading(cx)),
            Append::Failed { page, error } => {
                let number = *page;
                body.child(
                    bar()
                        .justify_center()
                        .py_2()
                        .child(self.caption(format!("无法加载更多内容。{error}")))
                        .child(
                            Button::new("retry-more-favorites")
                                .small()
                                .ghost()
                                .label("重试")
                                .disabled(self.work.is_some())
                                .on_click(cx.listener(move |view, _, _, cx| view.append(number, cx))),
                        ),
                )
            }
            Append::Finished => body,
        }
    }
}

impl Render for FavoritesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.reset_input) {
            self.input.update(cx, |input, cx| {
                input.set_value("", window, cx);
            });
        }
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
            list.child(self.results(window, cx))
        };
        let header = match &self.location {
            Location::Favorites => self.root_header(cx).into_any_element(),
            Location::Detail { title, .. } => {
                let resources = match &self.data {
                    Read::Ready(Page::Resources(resources)) => Some(resources),
                    _ => None,
                };
                self.detail_header(title, resources, cx).into_any_element()
            }
        };
        let header = div()
            .when(!self.palette.has_wallpaper(), |header| {
                header.bg(rgb(self.palette.background))
            })
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .child(header);
        let detail = PageLayout::library(&self.scroll, header, list).render();
        self.with_directory(detail, cx)
    }
}

fn bar() -> Div {
    div().flex().flex_wrap().items_center().gap_2()
}

fn folder_summary(folder: &Folder) -> String {
    let privacy = if folder.is_public() { "公开" } else { "私密" };
    format!("{privacy} · {} 个视频", folder.media_count)
}

fn follow_label(status: FollowStatus) -> &'static str {
    match status {
        FollowStatus::Finished => "看过",
        _ => status.label(),
    }
}

#[derive(Clone)]
struct OrderDrag {
    owner: gpui_kit::EntityId,
    key: OrderKey,
    index: usize,
    title: String,
}
impl Render for OrderDrag {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = ui::Palette::current(window, cx);
        div()
            .max_w(ui::rem(300.))
            .p_2()
            .rounded_md()
            .bg(palette.surface_fill())
            .text_color(rgb(palette.ink))
            .truncate()
            .child(self.title.clone())
    }
}

#[derive(PartialEq)]
struct OrderMedia(widgets::OrderCard);
impl ui::nsh_host::Widget for OrderMedia {
    fn render(&self) -> nsh_core::element::View {
        self.0.render(ui::nsh_host::desktop_scale())
    }
}
