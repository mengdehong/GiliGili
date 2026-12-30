use super::*;
use crate::kit::{
    controls::{self, ButtonVariant},
    sheet::{SheetConfig, adaptive_sheet},
};
use app_core::favorites::{Folder, FolderChange, ResourceId};
use catalog::engagement::{self, SortableResource};
use std::collections::HashSet;
use ui_nsh_widgets::relations::reorder_row;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Move {
    Top,
    Up,
    Down,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum OrderKey {
    Folder(NonZeroU64),
    Resource(ResourceId),
}

pub(super) trait OrderItem {
    fn key(&self) -> OrderKey;

    fn movable(&self) -> bool {
        true
    }
}

impl OrderItem for Folder {
    fn key(&self) -> OrderKey {
        OrderKey::Folder(self.id)
    }

    fn movable(&self) -> bool {
        !self.default_folder
    }
}

impl OrderItem for SortableResource {
    fn key(&self) -> OrderKey {
        OrderKey::Resource(self.id)
    }
}

#[derive(Clone)]
pub(super) struct OrderList<T> {
    initial: Vec<OrderKey>,
    pub(super) items: Vec<T>,
}

impl<T: OrderItem> OrderList<T> {
    pub(super) fn new(mut items: Vec<T>) -> Self {
        let mut seen = HashSet::with_capacity(items.len());
        items.retain(|item| seen.insert(item.key()));
        let initial = items.iter().map(OrderItem::key).collect();
        Self { initial, items }
    }

    fn movable_bounds(&self) -> Option<(usize, usize)> {
        let first = self.items.iter().position(OrderItem::movable)?;
        let last = self.items.iter().rposition(OrderItem::movable)?;
        Some((first, last))
    }

    pub(super) fn can_move(&self, index: usize, direction: Move) -> bool {
        let Some(item) = self.items.get(index) else {
            return false;
        };
        if !item.movable() {
            return false;
        }
        let Some((first, last)) = self.movable_bounds() else {
            return false;
        };
        match direction {
            Move::Top => index > first,
            Move::Up => index > first && self.items.get(index - 1).is_some_and(OrderItem::movable),
            Move::Down => index < last && self.items.get(index + 1).is_some_and(OrderItem::movable),
            Move::Bottom => index < last,
        }
    }

    pub(super) fn apply(&mut self, index: usize, direction: Move) -> Option<usize> {
        if !self.can_move(index, direction) {
            return None;
        }
        let (first, last) = self.movable_bounds()?;
        let destination = match direction {
            Move::Top => {
                let item = self.items.remove(index);
                self.items.insert(first, item);
                first
            }
            Move::Up => {
                let next = index - 1;
                self.items.swap(index, next);
                next
            }
            Move::Down => {
                let next = index + 1;
                self.items.swap(index, next);
                next
            }
            Move::Bottom => {
                let item = self.items.remove(index);
                self.items.insert(last, item);
                last
            }
        };
        Some(destination)
    }

    pub(super) fn is_dirty(&self) -> bool {
        self.items.len() != self.initial.len()
            || self
                .items
                .iter()
                .map(OrderItem::key)
                .ne(self.initial.iter().copied())
    }
}

fn dismiss_reorder(b: Browser, busy: Signal<bool>) -> impl Fn() + Copy {
    let close = move || {
        if busy.get_untracked() {
            return;
        }
        b.sheet.set(None);
    };
    on_back_press(move || {
        close();
        true
    });
    crate::host::on_event(crate::host::KEY, move |e| {
        if e.as_str() == Some("back") {
            close();
        }
    });
    close
}

impl Directory {
    pub(super) fn can_sort_folders(self) -> bool {
        self.data
            .with(|d| d.folders.iter().filter(|f| !f.default_folder).count() >= 2)
    }

    pub(in crate::features::feed) fn folder_order_sheet(self, b: Browser) -> View {
        let ctx = b.shell.ui_ctx;
        let (uid, folders) = self.data.with(|d| (d.account, d.folders.clone()));
        let order = stored(OrderList::new(folders));
        let rev = signal(0u64);
        let busy = signal(false);
        let error = signal(String::new());
        let close = dismiss_reorder(b, busy);

        let save = move || {
            if busy.get_untracked() || !order.with(|o| o.is_dirty()) {
                return;
            }
            let Some(uid) = uid else {
                error.set("请先登录主账号。".into());
                return;
            };
            let ids: Vec<NonZeroU64> = order.with(|o| o.items.iter().map(|f| f.id).collect());
            busy.set(true);
            error.set(String::new());
            let client = b.shell.client.get();
            let epoch = b.shell.identity_epoch.get_untracked();
            let owner = Owner::current();
            let applied = ids.clone();
            Owner::detached().run(|| {
                spawn(async move {
                    let result = client
                        .write(move |app| engagement::sort_folders(app, uid, &ids))
                        .await;
                    if b.shell.identity_epoch.try_get() != Some(epoch) {
                        return;
                    }
                    match result {
                        Ok(()) => {
                            self.data
                                .with(|d| FolderChange::Sort(applied).apply(&mut d.folders));
                            self.changed();
                            b.refresh_mine();
                            if owner.is_live() {
                                busy.set(false);
                                b.sheet.set(None);
                            }
                            b.notify("已保存收藏夹排序");
                        }
                        Err(err) if owner.is_live() => {
                            busy.set(false);
                            error.set(describe(&err));
                        }
                        Err(err) => b.notify(describe(&err)),
                    }
                });
            });
        };

        let header = view()
            .flex_none()
            .gap(px(8.))
            .px(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(tokens::hairline)
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        label("默认收藏夹固定在首位，调整后点击保存", 13., tokens::MUTED)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        controls::pill_button(ctx, None, "取消", || false, || false, close)
                            .test_id("favorite-reorder-cancel")
                            .disabled(busy),
                    )
                    .child(
                        controls::button(
                            ctx,
                            None,
                            move || {
                                if busy.get() {
                                    "正在保存…"
                                } else {
                                    "保存"
                                }
                            },
                            ButtonVariant::Primary,
                            || false,
                            || false,
                            move || {
                                rev.get();
                                !busy.get() && uid.is_some() && order.with(|o| o.is_dirty())
                            },
                            save,
                        )
                        .test_id("favorite-reorder-save"),
                    ),
            )
            .child(when(
                move || !error.with(String::is_empty),
                move || {
                    text(move || error.get())
                        .test_id("favorite-reorder-error")
                        .text_size(px(13.))
                        .text_color(tokens::status::DANGER)
                },
            ));

        let rows = list(
            move || {
                rev.get();
                order.with(|o| o.items.len())
            },
            move |at| {
                view().w_full().child(dynamic(move || {
                    rev.get();
                    let index = at.index();
                    let is_busy = busy.get();
                    let (title, subtitle, movable, can_up, can_down) = order.with(|o| {
                        let item = o.items.get(index)?;
                        Some((
                            item.title.clone(),
                            format!("{} 个视频", item.media_count),
                            item.movable(),
                            o.can_move(index, Move::Up),
                            o.can_move(index, Move::Down),
                        ))
                    })?;
                    let move_item = move |dir: Move| {
                        if !busy.get_untracked() && order.with(|o| o.apply(index, dir)).is_some() {
                            error.set(String::new());
                            rev.update(|n| *n += 1);
                        }
                    };
                    Some(reorder_row(
                        ctx,
                        index,
                        title,
                        subtitle,
                        movable,
                        can_up,
                        can_down,
                        is_busy,
                        move || move_item(Move::Top),
                        move || move_item(Move::Up),
                        move || move_item(Move::Down),
                        move || move_item(Move::Bottom),
                    ))
                }))
            },
        )
        .test_id("favorite-folder-order-list")
        .flex_1()
        .estimated_item_size(move || px(if ctx.get().is_phone() { 88. } else { 56. }));

        adaptive_sheet(
            ctx,
            SheetConfig::new("favorite-folder-order", "排序收藏夹"),
            close,
            view().flex_1().min_h_0().child(header).child(rows),
        )
    }

    pub(in crate::features::feed) fn resource_order_sheet(
        self,
        b: Browser,
        folder: NonZeroU64,
    ) -> View {
        let ctx = b.shell.ui_ctx;
        let (uid, folder_title) = self.data.with(|d| {
            (
                d.account,
                d.folders
                    .iter()
                    .find(|f| f.id == folder)
                    .map(|f| f.title.clone())
                    .unwrap_or_else(|| "收藏夹".into()),
            )
        });
        let cached_items = b.route.with_untracked(|route| {
            let Browse::Library(Query::Collection(c), _) = route else {
                return None;
            };
            if c.id != SubscriptionId::Folder(folder)
                || c.search_all.is_some()
                || !c.keyword.is_empty()
                || c.order != Sort::Added
                || c.reversed()
            {
                return None;
            }
            b.rows.with(|r| {
                if r.tail.has_more() || r.favorite_ids.is_empty() {
                    return None;
                }
                let items: Vec<SortableResource> = r
                    .items
                    .iter()
                    .filter_map(|card| {
                        let id = *r.favorite_ids.get(&card.target.key())?;
                        Some(SortableResource {
                            id,
                            title: card.title.clone(),
                            subtitle: card.owner.clone(),
                        })
                    })
                    .collect();
                (items.len() >= 2).then_some(items)
            })
        });
        let order = stored(OrderList::new(cached_items.clone().unwrap_or_default()));
        let loading = signal(cached_items.is_none());
        let load_error = signal(String::new());
        let rev = signal(0u64);
        let busy = signal(false);
        let error = signal(String::new());
        let load_task = Task::new();
        let close = dismiss_reorder(b, busy);

        let fetch_all = move || {
            let Some(uid) = uid else {
                loading.set(false);
                load_error.set("请先登录主账号。".into());
                return;
            };
            loading.set(true);
            load_error.set(String::new());
            let epoch = b.shell.identity_epoch.get_untracked();
            b.shell.load(
                load_task,
                Priority::Interactive,
                move |app| engagement::folder_resources_for_sort(app, uid, folder),
                move |result| {
                    if epoch != b.shell.identity_epoch.get_untracked() {
                        return;
                    }
                    loading.set(false);
                    match result {
                        Ok(items) if items.len() < 2 => {
                            load_error.set("至少需要两项可排序内容。".into());
                        }
                        Ok(items) => {
                            order.replace(OrderList::new(items));
                            rev.update(|n| *n += 1);
                        }
                        Err(err) => load_error.set(describe(&err)),
                    }
                },
            );
        };
        if cached_items.is_none() {
            fetch_all();
        }

        let save = move || {
            if busy.get_untracked() || loading.get_untracked() || !order.with(|o| o.is_dirty()) {
                return;
            }
            let Some(uid) = uid else {
                error.set("请先登录主账号。".into());
                return;
            };
            let desired: Vec<ResourceId> =
                order.with(|o| o.items.iter().map(|item| item.id).collect());
            busy.set(true);
            error.set(String::new());
            let client = b.shell.client.get();
            let epoch = b.shell.identity_epoch.get_untracked();
            let owner = Owner::current();
            Owner::detached().run(|| {
                spawn(async move {
                    let result = client
                        .write(move |app| {
                            engagement::sort_folder_resources(app, uid, folder, &desired)
                        })
                        .await;
                    if b.shell.identity_epoch.try_get() != Some(epoch) {
                        return;
                    }
                    match result {
                        Ok(()) => {
                            for stack in [b.previous, b.forward] {
                                stack.with(|items| {
                                    for visit in items {
                                        if matches!(
                                            &visit.grid.route,
                                            Browse::Library(Query::Collection(c), _)
                                                if c.id == SubscriptionId::Folder(folder)
                                        ) {
                                            visit.grid.rows = Rows::default();
                                        }
                                    }
                                });
                            }
                            if owner.is_live() {
                                busy.set(false);
                                b.sheet.set(None);
                            }
                            if let Browse::Library(Query::Collection(mut c), name) =
                                b.route.get_untracked()
                                && c.id == SubscriptionId::Folder(folder)
                            {
                                c.order = Sort::Added;
                                c.reverse = false;
                                b.reset_grid();
                                b.route.set(Browse::Library(Query::Collection(c), name));
                                b.fetch(Load::Refresh);
                            }
                            b.notify("已保存收藏内容排序");
                        }
                        Err(err) if owner.is_live() => {
                            busy.set(false);
                            error.set(describe(&err));
                        }
                        Err(err) => b.notify(describe(&err)),
                    }
                });
            });
        };

        let header = view()
            .flex_none()
            .gap(px(8.))
            .px(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(tokens::hairline)
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        label("调整顺序后点击保存同步到哔哩哔哩", 13., tokens::MUTED)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        controls::pill_button(ctx, None, "取消", || false, || false, close)
                            .test_id("favorite-reorder-cancel")
                            .disabled(busy),
                    )
                    .child(
                        controls::button(
                            ctx,
                            None,
                            move || {
                                if busy.get() {
                                    "正在保存…"
                                } else {
                                    "保存"
                                }
                            },
                            ButtonVariant::Primary,
                            || false,
                            || false,
                            move || {
                                rev.get();
                                !busy.get()
                                    && !loading.get()
                                    && uid.is_some()
                                    && order.with(|o| o.is_dirty())
                            },
                            save,
                        )
                        .test_id("favorite-reorder-save"),
                    ),
            )
            .child(when(
                move || !error.with(String::is_empty),
                move || {
                    text(move || error.get())
                        .test_id("favorite-reorder-error")
                        .text_size(px(13.))
                        .text_color(tokens::status::DANGER)
                },
            ));

        let content = dynamic(move || {
            if loading.get() {
                return crate::kit::status::Notice::Loading.panel(ctx, "正在加载收藏内容…", None);
            }
            if !load_error.with(String::is_empty) {
                return crate::kit::status::Notice::Error.action(
                    ctx,
                    load_error.get(),
                    "重试",
                    || false,
                    fetch_all,
                );
            }
            view().flex_1().min_h_0().child(
                list(
                    move || {
                        rev.get();
                        order.with(|o| o.items.len())
                    },
                    move |at| {
                        view().w_full().child(dynamic(move || {
                            rev.get();
                            let index = at.index();
                            let is_busy = busy.get();
                            let (title, subtitle, can_up, can_down) = order.with(|o| {
                                let item = o.items.get(index)?;
                                Some((
                                    item.title.clone(),
                                    item.subtitle.clone(),
                                    o.can_move(index, Move::Up),
                                    o.can_move(index, Move::Down),
                                ))
                            })?;
                            let move_item = move |dir: Move| {
                                if !busy.get_untracked()
                                    && order.with(|o| o.apply(index, dir)).is_some()
                                {
                                    error.set(String::new());
                                    rev.update(|n| *n += 1);
                                }
                            };
                            Some(reorder_row(
                                ctx,
                                index,
                                title,
                                subtitle,
                                true,
                                can_up,
                                can_down,
                                is_busy,
                                move || move_item(Move::Top),
                                move || move_item(Move::Up),
                                move || move_item(Move::Down),
                                move || move_item(Move::Bottom),
                            ))
                        }))
                    },
                )
                .test_id("favorite-resource-order-list")
                .flex_1()
                .estimated_item_size(move || px(if ctx.get().is_phone() { 88. } else { 56. })),
            )
        });

        adaptive_sheet(
            ctx,
            SheetConfig::new(
                "favorite-resource-order",
                format!("手动排序 · {folder_title}"),
            ),
            close,
            view().flex_1().min_h_0().child(header).child(content),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(id: u64, default_folder: bool) -> Folder {
        Folder {
            id: NonZeroU64::new(id).unwrap(),
            owner: Some(NonZeroU64::MIN),
            title: format!("收藏夹 {id}"),
            intro: String::new(),
            cover: None,
            media_count: id,
            contains_video: false,
            subscribed: None,
            default_folder,
            public: true,
        }
    }

    #[test]
    fn folder_order_pins_default_folder_and_supports_top_up_down_bottom() {
        let mut order = OrderList::new(vec![
            folder(1, true),
            folder(2, false),
            folder(3, false),
            folder(2, false),
            folder(4, false),
        ]);
        assert!(!order.is_dirty());
        assert!(!order.can_move(0, Move::Down));
        assert!(!order.can_move(1, Move::Up));
        assert!(!order.can_move(1, Move::Top));
        assert_eq!(order.apply(3, Move::Top), Some(1));
        assert!(order.is_dirty());
        assert_eq!(
            order.items.iter().map(|f| f.id.get()).collect::<Vec<_>>(),
            vec![1, 4, 2, 3]
        );
        assert_eq!(order.apply(1, Move::Bottom), Some(3));
        assert_eq!(
            order.items.iter().map(|f| f.id.get()).collect::<Vec<_>>(),
            vec![1, 2, 3, 4]
        );
        assert!(!order.is_dirty());
        assert_eq!(order.apply(1, Move::Down), Some(2));
        assert_eq!(order.apply(2, Move::Up), Some(1));
        assert!(!order.is_dirty());
    }

    #[test]
    fn resource_order_moves_across_full_range() {
        let items = (1..=4)
            .map(|n| SortableResource {
                id: ResourceId::video(NonZeroU64::new(n).unwrap()),
                title: format!("视频 {n}"),
                subtitle: String::new(),
            })
            .collect();
        let mut order = OrderList::new(items);
        assert_eq!(order.apply(2, Move::Top), Some(0));
        assert_eq!(
            order
                .items
                .iter()
                .map(|r| r.id.id.get())
                .collect::<Vec<_>>(),
            vec![3, 1, 2, 4]
        );
        assert_eq!(order.apply(0, Move::Bottom), Some(3));
        assert_eq!(
            order
                .items
                .iter()
                .map(|r| r.id.id.get())
                .collect::<Vec<_>>(),
            vec![1, 2, 4, 3]
        );
        assert!(order.is_dirty());
    }
}
