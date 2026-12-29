use super::*;
use crate::theme::icons;
use crate::{
    kit::{
        controls::{self, ButtonVariant},
        sheet::{SheetConfig, adaptive_sheet},
    },
    picker::{Choice, Picker},
};
use app_core::space::relations::{FollowGroup, GroupId, ReportContent, ReportReason};
use mobile_client::creator::{self, BatchSummary, Query, Shelf};
use std::{collections::BTreeSet, num::NonZeroU64};
use ui_nsh_widgets::relations::{
    FollowGroupChip, RelationBatchAction, batch_action_bar, batch_status_banner, group_filter_bar,
    group_management_row, selection_badge,
};

#[derive(Clone, Default)]
enum GroupsLoad {
    #[default]
    Idle,
    Loading,
    Ready(Rc<Vec<FollowGroup>>),
    Failed(String),
}

#[derive(Clone, PartialEq, Eq)]
enum ObserveScope {
    None,
    Creator {
        epoch: u64,
        owner: NonZeroU64,
        target: NonZeroU64,
    },
    Search {
        epoch: u64,
        owner: NonZeroU64,
        query: mobile_client::search::Query,
        revision: u64,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CreatorSync {
    Needed,
    Loading,
    Ready,
}

#[derive(Clone, Copy)]
pub(super) struct Follows {
    values: Signal<BTreeSet<NonZeroU64>>,
    specials: Signal<BTreeSet<NonZeroU64>>,
    busy: Signal<Option<NonZeroU64>>,
    refresh_token: Signal<u64>,
    request: Task,
    groups_owner: Stored<Option<NonZeroU64>>,
    groups: Signal<GroupsLoad>,
    groups_request: Task,
    pub(super) selecting: Signal<bool>,
    selected: Signal<BTreeSet<NonZeroU64>>,
    batch_running: Signal<Option<String>>,
    batch_banner: Signal<Option<(String, bool)>>,
}

pub(super) fn batch_actions_for_shelf(shelf: Shelf) -> Vec<RelationBatchAction> {
    match shelf {
        Shelf::Following | Shelf::FollowingGroup(_) => vec![
            RelationBatchAction::AssignGroups,
            RelationBatchAction::Unfollow,
        ],
        Shelf::Fans | Shelf::MutualFans => vec![RelationBatchAction::RemoveFan],
        Shelf::Blacklist => vec![RelationBatchAction::Unblock],
        _ => Vec::new(),
    }
}

fn custom_groups(groups: &[FollowGroup]) -> Vec<&FollowGroup> {
    groups.iter().filter(|g| g.id.is_custom()).collect()
}

fn dismiss_sheet(b: Browser, busy: Signal<bool>) -> impl Fn() + Copy {
    let close = move || {
        if busy.get_untracked() {
            return;
        }
        dismiss_keyboard();
        b.sheet.set(None);
    };
    on_back_press(move || {
        close();
        true
    });
    on_host_event("giligili.key", move |e| {
        if e.as_str() == Some("back") {
            close();
        }
    });
    close
}

impl Follows {
    pub(super) fn new() -> Self {
        Self {
            values: signal(Default::default()),
            specials: signal(Default::default()),
            busy: signal(None),
            refresh_token: signal(0),
            request: Task::new(),
            groups_owner: stored(None),
            groups: signal_with(GroupsLoad::Idle, SignalEquals::Never),
            groups_request: Task::new(),
            selecting: signal(false),
            selected: signal(BTreeSet::new()),
            batch_running: signal(None),
            batch_banner: signal(None),
        }
    }

    pub(super) fn is_following(self, uid: NonZeroU64) -> bool {
        self.values.with_untracked(|set| set.contains(&uid))
    }

    pub(super) fn is_special(self, uid: NonZeroU64) -> bool {
        self.specials.with_untracked(|set| set.contains(&uid))
    }

    #[cfg(test)]
    pub(super) fn seed_following(self, uid: NonZeroU64, following: bool) {
        self.values.update(|set| {
            if following {
                set.insert(uid);
            } else {
                set.remove(&uid);
            }
        });
    }

    fn card_special(b: Browser, uid: NonZeroU64) -> Option<bool> {
        b.rows.with(|r| {
            r.items
                .iter()
                .find(|card| card.owner_id == Some(uid))
                .map(|card| card.badge.as_deref() == Some("特别关注"))
        })
    }

    fn card_name(b: Browser, uid: NonZeroU64) -> String {
        b.rows
            .with(|r| {
                r.items
                    .iter()
                    .find(|card| card.owner_id == Some(uid))
                    .map(|card| card.title.clone())
            })
            .unwrap_or_else(|| b.creator.title(uid))
    }

    pub(super) fn clear_management(self) {
        self.groups_request.cancel();
        self.groups_owner.replace(None);
        self.groups.set(GroupsLoad::Idle);
        self.selecting.set(false);
        self.selected.set(BTreeSet::new());
        self.batch_running.set(None);
        self.batch_banner.set(None);
    }

    pub(super) fn finish_batch(self) -> bool {
        if !self.selecting.get_untracked() || self.batch_running.with_untracked(Option::is_some) {
            return false;
        }
        self.selecting.set(false);
        self.selected.set(BTreeSet::new());
        true
    }

    pub(super) fn clear_selection_for_route(self) {
        if self.batch_running.with_untracked(Option::is_none) {
            self.selecting.set(false);
            self.selected.set(BTreeSet::new());
            self.batch_banner.set(None);
        }
    }

    pub(super) fn load_groups(self, b: Browser, uid: NonZeroU64, refresh: bool) {
        if !refresh
            && self.groups_owner.get() == Some(uid)
            && self
                .groups
                .with_untracked(|g| matches!(g, GroupsLoad::Loading | GroupsLoad::Ready(_)))
        {
            return;
        }
        self.groups_owner.replace(Some(uid));
        self.groups.set(GroupsLoad::Loading);
        let epoch = b.shell.identity_epoch.get_untracked();
        b.shell.load(
            self.groups_request,
            Priority::Interactive,
            move |app| creator::follow_groups(app, uid),
            move |result| {
                if epoch != b.shell.identity_epoch.get_untracked()
                    || self.groups_owner.get() != Some(uid)
                {
                    return;
                }
                match result {
                    Ok(groups) => self.groups.set(GroupsLoad::Ready(Rc::new(groups))),
                    Err(error) => self.groups.set(GroupsLoad::Failed(describe(&error))),
                }
            },
        );
    }

    pub(in crate::features::feed) fn swipe_shelves(self, shelf: Shelf) -> Vec<Shelf> {
        if self.selecting.get_untracked() {
            return Vec::new();
        }
        if shelf.is_following() {
            let mut shelves = vec![Shelf::Following];
            if let GroupsLoad::Ready(groups) = self.groups.get_untracked() {
                shelves.extend(groups.iter().map(|group| Shelf::FollowingGroup(group.id.0)));
            }
            return shelves;
        }
        if shelf.is_fans() {
            return vec![Shelf::Fans, Shelf::MutualFans];
        }
        Vec::new()
    }

    pub(super) fn relation_route(route: &Browse) -> Option<(NonZeroU64, Shelf)> {
        if let Browse::Creator(q) = route
            && q.mine
            && q.at.shelf.supports_relation_batch()
        {
            Some((q.at.uid, q.at.shelf))
        } else {
            None
        }
    }

    fn loaded_uids(b: Browser) -> Vec<NonZeroU64> {
        b.rows
            .with(|r| r.items.iter().filter_map(|card| card.owner_id).collect())
    }

    fn uid_at(b: Browser, index: usize) -> Option<NonZeroU64> {
        b.rows.with(|r| r.items.get(index)?.owner_id)
    }

    pub(super) fn toggle(self, b: Browser, index: usize) -> bool {
        if !self.selecting.get_untracked() || b.route.with_untracked(Self::relation_route).is_none()
        {
            return false;
        }
        if self.batch_running.with_untracked(Option::is_some) {
            return true;
        }
        if let Some(uid) = Self::uid_at(b, index) {
            self.selected.update(|set| {
                if !set.remove(&uid) {
                    set.insert(uid);
                }
            });
        }
        true
    }

    fn all_selected(self, b: Browser) -> bool {
        b.count.get();
        let loaded = Self::loaded_uids(b);
        !loaded.is_empty()
            && self
                .selected
                .with(|set| loaded.iter().all(|uid| set.contains(uid)))
    }

    fn toggle_select_all(self, b: Browser) {
        if self.batch_running.with_untracked(Option::is_some) {
            return;
        }
        if untracked(|| self.all_selected(b)) {
            self.selected.set(BTreeSet::new());
        } else {
            self.selected
                .set(Self::loaded_uids(b).into_iter().collect());
        }
    }

    pub(super) fn mark(self, b: Browser, at: Position) -> View {
        let uid = computed(move || {
            b.revision.get();
            Self::uid_at(b, at.index())
        });
        let checked = move || {
            uid.get()
                .is_some_and(|id| self.selected.with(|set| set.contains(&id)))
        };
        view()
            .absolute()
            .inset_0()
            .bind_test_id(move || format!("relation-select-{}", at.index()))
            .role(AccessibilityRole::Button)
            .label(move || {
                let index = at.index();
                b.rows.with(|r| {
                    r.items
                        .get(index)
                        .map_or_else(String::new, |c| format!("选择 {}", c.title))
                })
            })
            .accessibility_state(move || selection(checked()))
            .on_press(move || {
                b.shell.note_touch_input();
                self.toggle(b, at.index());
            })
            .rounded(px(tokens::radius::MD))
            .border_2()
            .border_color(move || {
                if checked() {
                    tokens::ACCENT.rgba()
                } else {
                    tokens::transparent()
                }
            })
            .child(when(
                move || uid.get().is_some(),
                move || {
                    view()
                        .absolute()
                        .right(px(10.))
                        .top(px(10.))
                        .child(dynamic(move || selection_badge(checked())))
                },
            ))
    }

    pub(super) fn toolbar(self, b: Browser) -> View {
        let ctx = b.shell.ui_ctx;
        view().w_full().gap(px(6.)).child(dynamic(move || {
            let (uid, shelf) = b.route.with(Self::relation_route)?;
            let running = self.batch_running.get();
            let busy = running.is_some();
            let banner = self.batch_banner.get();
            let selecting = self.selecting.get();
            let count = b.count.get();
            let main_bar = if selecting {
                let selected_count = self.selected.with(BTreeSet::len);
                let all_selected = self.all_selected(b);
                let actions = batch_actions_for_shelf(shelf);
                batch_action_bar(
                    ctx,
                    selected_count,
                    all_selected,
                    actions,
                    busy,
                    move || {
                        b.shell.note_touch_input();
                        self.toggle_select_all(b);
                    },
                    move |action| {
                        b.shell.note_touch_input();
                        if self.selected.with_untracked(BTreeSet::is_empty) {
                            return;
                        }
                        match action {
                            RelationBatchAction::AssignGroups => {
                                self.load_groups(b, uid, false);
                                b.sheet.set(Some(Sheet::AssignFollowGroups(uid)));
                            }
                            RelationBatchAction::Unblock => {
                                self.execute_batch(b, uid, action, None);
                            }
                            other => {
                                b.sheet.set(Some(Sheet::RelationBatchConfirm(uid, other)));
                            }
                        }
                    },
                    move || {
                        b.shell.note_touch_input();
                        self.finish_batch();
                    },
                )
            } else {
                let mut chips = Vec::new();
                let mut loading = false;
                let mut error = None;
                if shelf.is_following() {
                    chips.push(FollowGroupChip {
                        id: None,
                        label: "全部关注".into(),
                        count: None,
                        active: shelf == Shelf::Following,
                    });
                    match self.groups.get() {
                        GroupsLoad::Ready(groups) => {
                            for group in groups.iter() {
                                chips.push(FollowGroupChip {
                                    id: Some(group.id.0),
                                    label: group.name.clone(),
                                    count: Some(group.count),
                                    active: shelf == Shelf::FollowingGroup(group.id.0),
                                });
                            }
                        }
                        GroupsLoad::Loading => loading = true,
                        GroupsLoad::Failed(message) => error = Some(message),
                        GroupsLoad::Idle => {}
                    }
                } else if shelf.is_fans() {
                    chips.push(FollowGroupChip {
                        id: None,
                        label: "全部粉丝".into(),
                        count: None,
                        active: shelf == Shelf::Fans,
                    });
                    chips.push(FollowGroupChip {
                        id: Some(1),
                        label: "互相关注".into(),
                        count: None,
                        active: shelf == Shelf::MutualFans,
                    });
                }
                group_filter_bar(
                    ctx,
                    chips,
                    loading,
                    error,
                    shelf.is_following(),
                    count > 0,
                    busy,
                    move |group_id| {
                        b.shell.note_touch_input();
                        let next_shelf = if shelf.is_fans() {
                            if group_id.is_some() {
                                Shelf::MutualFans
                            } else {
                                Shelf::Fans
                            }
                        } else {
                            match group_id {
                                Some(id) => Shelf::FollowingGroup(id),
                                None => Shelf::Following,
                            }
                        };
                        if next_shelf != shelf {
                            b.go(Browse::Creator(Query::mine(uid, next_shelf)));
                        }
                    },
                    move || {
                        b.shell.note_touch_input();
                        self.load_groups(b, uid, true);
                    },
                    move || {
                        b.shell.note_touch_input();
                        self.load_groups(b, uid, false);
                        b.sheet.set(Some(Sheet::FollowGroups(uid)));
                    },
                    move || {
                        b.shell.note_touch_input();
                        self.batch_banner.set(None);
                        self.selected.set(BTreeSet::new());
                        self.selecting.set(true);
                    },
                )
            };
            let status = if let Some(progress) = running {
                Some(batch_status_banner(ctx, progress, false, true, None))
            } else {
                banner.map(|(message, is_error)| {
                    batch_status_banner(
                        ctx,
                        message,
                        is_error,
                        false,
                        Some(Box::new(move || self.batch_banner.set(None))),
                    )
                })
            };
            Some(view().w_full().gap(px(4.)).child(main_bar).children(status))
        }))
    }

    pub(super) fn groups_sheet(self, b: Browser, uid: NonZeroU64) -> View {
        let ctx = b.shell.ui_ctx;
        let busy = signal(false);
        let error = signal(String::new());
        let new_name = signal(String::new());
        let renaming = signal(None::<(GroupId, String)>);
        let rename_text = signal(String::new());
        let deleting = signal(None::<(GroupId, String)>);
        let close = dismiss_sheet(b, busy);

        type GroupWrite =
            Box<dyn FnOnce(&app_core::Application) -> Result<(), RequestError> + Send>;
        let owner = Owner::current();
        let run_group_write =
            move |task_fn: GroupWrite, deleted: Option<GroupId>| {
                if busy.get_untracked() {
                    return;
                }
                busy.set(true);
                error.set(String::new());
                let client = b.shell.client.get();
                let epoch = b.shell.identity_epoch.get_untracked();
                Owner::detached().run(|| {
                    spawn(async move {
                        let result = client.write(task_fn).await;
                        if b.shell.identity_epoch.try_get() != Some(epoch) {
                            return;
                        }
                        if owner.is_live() {
                            busy.set(false);
                        }
                        match result {
                            Ok(()) => {
                                if owner.is_live() {
                                    new_name.set(String::new());
                                    renaming.set(None);
                                    deleting.set(None);
                                }
                                if let Some(removed) = deleted && b.route.with_untracked(|r| {
                                    matches!(
                                        r,
                                        Browse::Creator(q)
                                            if q.mine
                                                && q.at.uid == uid
                                                && q.at.shelf == Shelf::FollowingGroup(removed.0)
                                    )
                                }) {
                                    b.go(Browse::Creator(Query::mine(uid, Shelf::Following)));
                                }
                                self.load_groups(b, uid, true);
                            }
                            Err(err) if owner.is_live() => error.set(describe(&err)),
                            Err(err) => b.notify(describe(&err)),
                        }
                    });
                });
            };

        let create_group = move || {
            let name = new_name.get_untracked();
            match creator::validate_group_name(&name) {
                Ok(valid) => {
                    dismiss_keyboard();
                    run_group_write(
                        Box::new(move |app| creator::create_follow_group(app, uid, &valid)),
                        None,
                    );
                }
                Err(err) => error.set(describe(&err)),
            }
        };

        let create_row = view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .child(
                view().flex_1().min_w_0().child(
                    crate::kit::search::search_field(ctx, "新建分组名称（1–16字）", 16, || false)
                        .test_id("follow-group-create-input")
                        .value(new_name)
                        .disabled(busy)
                        .on_change(move |s: &str| {
                            new_name.set(s.to_owned());
                            error.set(String::new());
                        })
                        .return_key_type(ReturnKeyType::Done)
                        .on_submit(move |_: &str| create_group()),
                ),
            )
            .child(
                controls::button(
                    ctx,
                    Some(PLUS),
                    "新建分组",
                    ButtonVariant::Primary,
                    || false,
                    || false,
                    move || !busy.get() && !new_name.with(|s| s.trim().is_empty()),
                    create_group,
                )
                .test_id("follow-group-create-submit"),
            );

        let body =
            view()
                .w_full()
                .p(px(16.))
                .gap(px(12.))
                .child(create_row)
                .child(when(
                    move || !error.with(String::is_empty),
                    move || {
                        text(move || error.get())
                            .test_id("follow-group-error")
                            .text_size(px(13.))
                            .text_color(tokens::status::DANGER)
                    },
                ))
                .child(dynamic(move || {
                    let (id, original) = renaming.get()?;
                    Some(
                        view()
                            .test_id("follow-group-rename-box")
                            .w_full()
                            .p(px(10.))
                            .rounded(px(tokens::radius::SM))
                            .bg(tokens::SURFACE)
                            .border_1()
                            .border_color(tokens::hairline)
                            .gap(px(8.))
                            .child(label(format!("重命名「{original}」"), 13., tokens::MUTED))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        view().flex_1().min_w_0().child(
                                            crate::kit::search::search_field(
                                                ctx,
                                                "输入新名称",
                                                16,
                                                || false,
                                            )
                                            .test_id("follow-group-rename-input")
                                            .value(rename_text)
                                            .disabled(busy)
                                            .on_change(move |s: &str| {
                                                rename_text.set(s.to_owned());
                                                error.set(String::new());
                                            }),
                                        ),
                                    )
                                    .child(
                                        controls::button(
                                            ctx,
                                            None,
                                            "保存",
                                            ButtonVariant::Primary,
                                            || false,
                                            || false,
                                            move || {
                                                !busy.get()
                                                    && !rename_text.with(|s| s.trim().is_empty())
                                            },
                                            move || {
                                                let next = rename_text.get_untracked();
                                                match creator::validate_group_name(&next) {
                                                    Ok(valid) => {
                                                        dismiss_keyboard();
                                                        run_group_write(
                                                            Box::new(move |app| {
                                                                creator::rename_follow_group(
                                                                    app, uid, id, &valid,
                                                                )
                                                            }),
                                                            None,
                                                        );
                                                    }
                                                    Err(err) => error.set(describe(&err)),
                                                }
                                            },
                                        )
                                        .test_id("follow-group-rename-save"),
                                    )
                                    .child(
                                        controls::pill_button(
                                            ctx,
                                            None,
                                            "取消",
                                            || false,
                                            || false,
                                            move || renaming.set(None),
                                        )
                                        .test_id("follow-group-rename-cancel"),
                                    ),
                            ),
                    )
                }))
                .child(dynamic(move || {
                    let (id, name) = deleting.get()?;
                    Some(
                        view()
                            .test_id("follow-group-delete-confirm")
                            .w_full()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .p(px(10.))
                            .rounded(px(tokens::radius::SM))
                            .bg(tokens::SURFACE)
                            .border_1()
                            .border_color(tokens::status::DANGER.rgba().opacity(0.45))
                            .child(
                                label(format!("确认删除分组「{name}」？"), 13., tokens::INK)
                                    .flex_1()
                                    .min_w_0(),
                            )
                            .child(
                                controls::pill_button(
                                    ctx,
                                    None,
                                    "取消",
                                    || false,
                                    || false,
                                    move || deleting.set(None),
                                )
                                .test_id("follow-group-delete-cancel"),
                            )
                            .child(
                                controls::button(
                                    ctx,
                                    None,
                                    "确认删除",
                                    ButtonVariant::Destructive,
                                    || false,
                                    || false,
                                    move || !busy.get(),
                                    move || {
                                        run_group_write(
                                            Box::new(move |app| {
                                                creator::delete_follow_group(app, uid, id)
                                            }),
                                            Some(id),
                                        );
                                    },
                                )
                                .test_id("follow-group-delete-ok"),
                            ),
                    )
                }))
                .child(dynamic(move || match self.groups.get() {
                    GroupsLoad::Loading | GroupsLoad::Idle => {
                        view().child(label("正在读取分组…", 13., tokens::MUTED))
                    }
                    GroupsLoad::Failed(message) => view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(label(message, 13., tokens::status::DANGER))
                        .child(controls::pill_button(
                            ctx,
                            None,
                            "重试",
                            || false,
                            || false,
                            move || self.load_groups(b, uid, true),
                        )),
                    GroupsLoad::Ready(groups) => {
                        let custom = custom_groups(&groups);
                        if custom.is_empty() {
                            return view().child(label(
                                "暂无自定义分组，可在上方新建。",
                                13.,
                                tokens::MUTED,
                            ));
                        }
                        let ids: Vec<GroupId> = custom.iter().map(|g| g.id).collect();
                        let is_busy = busy.get();
                        controls::grouped_surface(
                            ctx,
                            view().w_full().children(custom.into_iter().enumerate().map(
                                |(index, group)| {
                                    let id = group.id;
                                    let name = group.name.clone();
                                    let can_up = index > 0;
                                    let can_down = index + 1 < ids.len();
                                    let up_order = {
                                        let mut next = ids.clone();
                                        if can_up {
                                            next.swap(index, index - 1);
                                        }
                                        next
                                    };
                                    let down_order = {
                                        let mut next = ids.clone();
                                        if can_down {
                                            next.swap(index, index + 1);
                                        }
                                        next
                                    };
                                    let rename_name = name.clone();
                                    let delete_name = name.clone();
                                    group_management_row(
                                        ctx,
                                        index,
                                        name,
                                        group.count,
                                        can_up,
                                        can_down,
                                        is_busy,
                                        move || {
                                            let order = up_order.clone();
                                            run_group_write(
                                                Box::new(move |app| {
                                                    creator::sort_follow_groups(app, uid, &order)
                                                }),
                                                None,
                                            );
                                        },
                                        move || {
                                            let order = down_order.clone();
                                            run_group_write(
                                                Box::new(move |app| {
                                                    creator::sort_follow_groups(app, uid, &order)
                                                }),
                                                None,
                                            );
                                        },
                                        move || {
                                            deleting.set(None);
                                            rename_text.set(rename_name.clone());
                                            renaming.set(Some((id, rename_name.clone())));
                                        },
                                        move || {
                                            renaming.set(None);
                                            deleting.set(Some((id, delete_name.clone())));
                                        },
                                    )
                                },
                            )),
                        )
                    }
                }));

        adaptive_sheet(
            ctx,
            SheetConfig::new("follow-groups-sheet", "管理关注分组"),
            close,
            scroll().flex_1().child(body),
        )
    }

    pub(super) fn assign_groups_sheet(self, b: Browser, uid: NonZeroU64) -> View {
        let ctx = b.shell.ui_ctx;
        let chosen = signal(BTreeSet::<GroupId>::new());
        let busy = signal(false);
        let close = dismiss_sheet(b, busy);
        let selected_count = self.selected.with_untracked(BTreeSet::len);

        let content = view()
            .w_full()
            .p(px(16.))
            .gap(px(12.))
            .child(label(
                format!("为已选 {selected_count} 位关注设置分组（不选任何分组则移至默认分组）"),
                13.,
                tokens::MUTED,
            ))
            .child(dynamic(move || match self.groups.get() {
                GroupsLoad::Loading | GroupsLoad::Idle => {
                    view().child(label("正在读取分组…", 13., tokens::MUTED))
                }
                GroupsLoad::Failed(message) => {
                    view().child(label(message, 13., tokens::status::DANGER))
                }
                GroupsLoad::Ready(groups) => {
                    let custom = custom_groups(&groups);
                    if custom.is_empty() {
                        return view().child(label(
                            "暂无自定义分组，确认后将归入默认分组。",
                            13.,
                            tokens::MUTED,
                        ));
                    }
                    controls::grouped_surface(
                        ctx,
                        view().w_full().children(custom.into_iter().enumerate().map(
                            |(index, group)| {
                                let id = group.id;
                                let checked = move || chosen.with(|set| set.contains(&id));
                                view()
                                    .test_id(&format!("assign-group-choice-{index}"))
                                    .w_full()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.))
                                    .px(px(12.))
                                    .py(px(10.))
                                    .border_b_1()
                                    .border_color(tokens::hairline)
                                    .role(AccessibilityRole::Button)
                                    .label(group.name.clone())
                                    .accessibility_state(move || selection(checked()))
                                    .on_press(move || {
                                        chosen.update(|set| {
                                            if !set.remove(&id) {
                                                set.insert(id);
                                            }
                                        });
                                    })
                                    .child(dynamic(move || selection_badge(checked())))
                                    .child(
                                        text(group.name.clone())
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(14.))
                                            .text_color(tokens::INK),
                                    )
                                    .child(
                                        text(format!("{}", group.count))
                                            .text_size(px(12.))
                                            .text_color(tokens::MUTED),
                                    )
                            },
                        )),
                    )
                }
            }))
            .child(
                view()
                    .flex_row()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        controls::pill_button(ctx, None, "取消", || false, || false, close)
                            .test_id("assign-groups-cancel"),
                    )
                    .child(
                        controls::button(
                            ctx,
                            None,
                            "确认设置",
                            ButtonVariant::Primary,
                            || false,
                            || false,
                            move || selected_count > 0,
                            move || {
                                let groups = chosen.get_untracked();
                                b.sheet.set(None);
                                self.execute_batch(
                                    b,
                                    uid,
                                    RelationBatchAction::AssignGroups,
                                    Some(groups),
                                );
                            },
                        )
                        .test_id("assign-groups-confirm"),
                    ),
            );

        adaptive_sheet(
            ctx,
            SheetConfig::new("assign-follow-groups", "设置关注分组"),
            close,
            scroll().flex_1().child(content),
        )
    }

    pub(super) fn confirm_batch_sheet(
        self,
        b: Browser,
        uid: NonZeroU64,
        action: RelationBatchAction,
    ) -> View {
        let count = self.selected.with_untracked(BTreeSet::len);
        let picker = Picker::for_shell(b.shell);
        picker.set(
            format!("确认对已选 {count} 位用户执行「{}」？", action.label()),
            vec![
                Choice::new("取消", "", false).icon(icons::CLOSE),
                Choice::new(action.label(), "", false).icon(icons::DONE),
            ],
            Some(0),
        );
        let close = move || b.sheet.set(None);
        let choose = move |index| {
            close();
            if index == 1 {
                self.execute_batch(b, uid, action, None);
            }
        };
        on_back_press(move || {
            close();
            true
        });
        on_host_event("giligili.key", move |event| {
            if let Some(key) = event.as_str() {
                picker.key(key, close, choose);
            }
        });
        picker.view(close, choose)
    }

    fn execute_batch(
        self,
        b: Browser,
        uid: NonZeroU64,
        action: RelationBatchAction,
        groups: Option<BTreeSet<GroupId>>,
    ) {
        if self.batch_running.with_untracked(Option::is_some) {
            return;
        }
        let targets = self.selected.get_untracked();
        if targets.is_empty() {
            return;
        }
        let total = targets.len();
        let epoch = b.shell.identity_epoch.get_untracked();
        let route_snapshot = b.route.get_untracked();
        self.batch_banner.set(None);
        self.batch_running.set(Some(format!(
            "正在执行{}（共 {total} 位）…",
            action.label()
        )));
        let client = b.shell.client.get();
        let groups_for_apply = groups.clone();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| match action {
                        RelationBatchAction::AssignGroups => creator::batch_assign_groups(
                            app,
                            uid,
                            groups.unwrap_or_default(),
                            targets,
                        ),
                        RelationBatchAction::Unfollow => creator::batch_unfollow(app, uid, targets),
                        RelationBatchAction::RemoveFan => {
                            creator::batch_remove_fans(app, uid, targets)
                        }
                        RelationBatchAction::Unblock => creator::batch_unblock(app, uid, targets),
                    })
                    .await;
                if b.shell.identity_epoch.try_get() != Some(epoch) {
                    return;
                }
                self.batch_running.set(None);
                match result {
                    Ok(summary) => {
                        self.apply_batch_summary(
                            b,
                            uid,
                            &route_snapshot,
                            action,
                            groups_for_apply.as_ref(),
                            summary,
                        );
                    }
                    Err(err) => {
                        self.batch_banner.set(Some((describe(&err), true)));
                    }
                }
            });
        });
    }

    fn apply_batch_summary(
        self,
        b: Browser,
        uid: NonZeroU64,
        origin_route: &Browse,
        action: RelationBatchAction,
        assigned_groups: Option<&BTreeSet<GroupId>>,
        summary: BatchSummary,
    ) {
        let succeeded = &summary.succeeded;
        let has_failures = summary.has_failures();
        let message = summary.message();
        self.selected
            .update(|set| set.retain(|id| !succeeded.contains(id)));
        if !succeeded.is_empty() {
            self.values.update(|known| {
                if action == RelationBatchAction::Unfollow {
                    for id in succeeded {
                        known.remove(id);
                    }
                }
            });
            let remove_from_view = match (action, origin_route) {
                (
                    RelationBatchAction::Unfollow
                    | RelationBatchAction::RemoveFan
                    | RelationBatchAction::Unblock,
                    _,
                ) => true,
                (RelationBatchAction::AssignGroups, Browse::Creator(q)) => {
                    match (q.at.shelf.follow_group(), assigned_groups) {
                        (Some(GroupId::DEFAULT), Some(groups)) => !groups.is_empty(),
                        (Some(group), Some(groups)) if group.is_custom() => {
                            !groups.contains(&group)
                        }
                        _ => false,
                    }
                }
                _ => false,
            };
            if remove_from_view && b.route.get_untracked() == *origin_route {
                b.remove_relation_cards(succeeded);
            }
            if action == RelationBatchAction::Unfollow {
                b.following.clear();
            }
            if matches!(
                action,
                RelationBatchAction::AssignGroups | RelationBatchAction::Unfollow
            ) {
                self.load_groups(b, uid, true);
            }
            b.space.load(b, uid, true);
        }
        self.batch_banner.set(Some((message, has_failures)));
        if !has_failures && b.count.get_untracked() == 0 {
            self.selecting.set(false);
        }
    }

    pub(super) fn refresh_creator(self) {
        self.refresh_token.update(|n| *n = n.wrapping_add(1));
    }

    pub(super) fn observe(self, b: Browser) {
        let checked = stored(0usize);
        let scope = stored(ObserveScope::None);
        let account = stored(None);
        let creator_sync = stored(CreatorSync::Needed);
        let detail_was_open = stored(false);
        let last_refresh = stored(0u64);
        effect(move || {
            let epoch = b.shell.identity_epoch.get();
            if account.replace(Some(epoch)) != Some(epoch) {
                self.busy.set(None);
            }
            let uid = b.main_uid();
            let route = b.route.get();
            let detail_open = b.detail.is_open();
            let refresh_gen = self.refresh_token.get();
            let next_scope = match (uid, &route) {
                (Some(owner), Browse::Creator(q)) if !q.mine && q.at.uid != owner => {
                    ObserveScope::Creator {
                        epoch,
                        owner,
                        target: q.at.uid,
                    }
                }
                (Some(owner), Browse::Search(q))
                    if b.shell.policy_untracked().is_tablet()
                        && matches!(
                            q.category,
                            app_core::search::Category::User | app_core::search::Category::All
                        ) =>
                {
                    ObserveScope::Search {
                        epoch,
                        owner,
                        query: q.clone(),
                        revision: b.revision.get(),
                    }
                }
                _ => ObserveScope::None,
            };
            let scope_changed = scope.with(|old| *old != next_scope);
            if scope_changed {
                scope.replace(next_scope.clone());
                checked.replace(0);
                creator_sync.replace(CreatorSync::Needed);
                self.request.cancel();
                self.values.set(Default::default());
                self.specials.set(Default::default());
            }
            let was_detail_open = detail_was_open.replace(detail_open);
            let refreshed = last_refresh.replace(refresh_gen) != refresh_gen;
            if detail_open {
                self.request.cancel();
                if creator_sync.get() == CreatorSync::Loading {
                    creator_sync.replace(CreatorSync::Needed);
                }
                return;
            }
            if !scope_changed && (was_detail_open || refreshed) {
                match next_scope {
                    ObserveScope::Creator { .. } => {
                        creator_sync.replace(CreatorSync::Needed);
                    }
                    ObserveScope::Search { .. } if was_detail_open => {
                        checked.replace(0);
                    }
                    _ => {}
                }
            }
            if self.busy.get().is_some() {
                self.request.cancel();
                if creator_sync.get() == CreatorSync::Loading {
                    creator_sync.replace(CreatorSync::Needed);
                }
                return;
            }
            match next_scope {
                ObserveScope::None => {}
                ObserveScope::Creator { owner, target, .. } => {
                    if creator_sync.get() != CreatorSync::Needed {
                        return;
                    }
                    creator_sync.replace(CreatorSync::Loading);
                    let expected = next_scope.clone();
                    b.shell.load(
                        self.request,
                        Priority::Background,
                        move |app| creator::relationship(app, owner, target),
                        move |result| {
                            if scope.with(|current| *current != expected) {
                                return;
                            }
                            match result {
                                Ok(rel) => {
                                    creator_sync.replace(CreatorSync::Ready);
                                    let follows = rel.follows();
                                    if self.values.with_untracked(|known| known.contains(&target))
                                        != follows
                                    {
                                        self.values.update(|known| {
                                            if follows {
                                                known.insert(target);
                                            } else {
                                                known.remove(&target);
                                            }
                                        });
                                    }
                                    if self
                                        .specials
                                        .with_untracked(|known| known.contains(&target))
                                        != rel.special
                                    {
                                        self.specials.update(|known| {
                                            if rel.special {
                                                known.insert(target);
                                            } else {
                                                known.remove(&target);
                                            }
                                        });
                                    }
                                }
                                Err(_) => {
                                    creator_sync.replace(CreatorSync::Needed);
                                }
                            }
                        },
                    );
                }
                ObserveScope::Search { owner, .. } => {
                    let end = b.count.get();
                    let start = checked.get().min(end);
                    let targets: Vec<NonZeroU64> = b.rows.with(|r| {
                        r.items
                            .iter()
                            .skip(start)
                            .chain(r.related.iter().filter(|_| start == 0))
                            .filter_map(|card| match card.target {
                                Target::Creator(at) => Some(at.uid),
                                _ => None,
                            })
                            .collect()
                    });
                    if targets.is_empty() {
                        return;
                    }
                    let expected = next_scope.clone();
                    let checked_targets = targets.clone();
                    self.request.cancel();
                    b.shell.load(
                        self.request,
                        Priority::Background,
                        move |app| {
                            let client = app.space_client()?;
                            if client.uid() != Some(owner) {
                                return Err(RequestError::PermissionDenied);
                            }
                            client.followed_users(owner, &targets)
                        },
                        move |r| {
                            if scope.with(|current| *current != expected) {
                                return;
                            }
                            if let Ok(values) = r {
                                checked.replace(end);
                                self.values.update(|known| {
                                    for id in &checked_targets {
                                        if values.contains(id) {
                                            known.insert(*id);
                                        } else {
                                            known.remove(id);
                                        }
                                    }
                                });
                            }
                        },
                    );
                }
            }
        });
    }

    fn press_follow(
        self,
        b: Browser,
        uid: NonZeroU64,
        action: ui_nsh_widgets::relations::ConnectionAction,
    ) {
        b.shell.note_touch_input();
        if b.main_uid().is_none() {
            b.sheet.set(Some(if b.shell.tv {
                Sheet::Account
            } else {
                Sheet::AccountFor(app_core::accounts::Purpose::Main)
            }));
        } else {
            self.change(
                b,
                uid,
                action != ui_nsh_widgets::relations::ConnectionAction::Unfollow,
            );
        }
    }

    pub(super) fn button(self, b: Browser, uid: NonZeroU64) -> View {
        let following = move || self.values.with(|values| values.contains(&uid));
        view().flex_none().child(when(
            move || b.main_uid() != Some(uid) && b.shell.secure_storage,
            move || {
                ui_nsh_widgets::relations::follow_button(
                    b.shell.ui_ctx,
                    following,
                    move || self.busy.get() == Some(uid),
                    move || self.busy.get().is_none(),
                    move |action| self.press_follow(b, uid, action),
                )
                .test_id(&format!("follow-{uid}"))
            },
        ))
    }

    pub(super) fn creator_button(self, b: Browser, uid: NonZeroU64, on_scrim: bool) -> View {
        let width = move || px(ui_nsh_widgets::UserCard::follow_width(b.shell.ui_ctx.get()));
        let following = move || self.values.with(|values| values.contains(&uid));
        let busy = move || self.busy.get() == Some(uid);
        let enabled = move || self.busy.get().is_none();
        let caption = move || {
            if busy() {
                "处理中"
            } else if following() {
                "已关注"
            } else {
                "＋ 关注"
            }
        };
        let press = move || {
            let action = if following() {
                ui_nsh_widgets::relations::ConnectionAction::Unfollow
            } else {
                ui_nsh_widgets::relations::ConnectionAction::Follow
            };
            self.press_follow(b, uid, action);
        };
        view().flex_none().child(when(
            move || b.main_uid() != Some(uid) && b.shell.secure_storage,
            move || {
                if on_scrim {
                    ui_nsh_widgets::space::scrim_button(
                        b.shell.ui_ctx,
                        None,
                        caption,
                        || false,
                        move || !following(),
                        move || enabled() && !busy(),
                        press,
                    )
                    .w(width)
                    .test_id(&format!("follow-{uid}"))
                } else {
                    ui_nsh_widgets::space::follow_button(
                        b.shell.ui_ctx,
                        caption,
                        following,
                        || false,
                        move || enabled() && !busy(),
                        press,
                    )
                    .flex_none()
                    .w(width)
                    .test_id(&format!("follow-{uid}"))
                }
            },
        ))
    }

    fn change(self, b: Browser, uid: NonZeroU64, follow: bool) {
        use mobile_client::catalog::engagement;
        let Some(actor) = b.main_uid() else {
            return;
        };
        if self.busy.get_untracked().is_some() {
            return;
        }
        let epoch = b.shell.identity_epoch.get_untracked();
        self.busy.set(Some(uid));
        let client = b.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| engagement::set_follow(app, actor, uid, follow))
                    .await;
                if b.shell.identity_epoch.try_get() != Some(epoch)
                    || self.busy.try_get() != Some(Some(uid))
                {
                    return;
                }
                self.busy.set(None);
                match result {
                    Ok(status) => {
                        self.values.update(|values| {
                            if status.following {
                                values.insert(uid);
                            } else {
                                values.remove(&uid);
                            }
                        });
                        if !status.following {
                            self.specials.update(|set| {
                                set.remove(&uid);
                            });
                        }
                        b.following.clear();
                        if b.route.with_untracked(social::timeline) {
                            b.following.load(b.shell, true);
                        }
                        b.notify(if status.following {
                            "已关注"
                        } else {
                            "已取消关注"
                        });
                    }
                    Err(error) => b.notify(describe(&error)),
                }
            })
        });
    }

    pub(super) fn toggle_special(self, b: Browser, uid: NonZeroU64) {
        let Some(actor) = b.main_uid() else {
            b.sheet
                .set(Some(Sheet::AccountFor(app_core::accounts::Purpose::Main)));
            return;
        };
        if self.busy.get_untracked().is_some() {
            return;
        }
        let current = Self::card_special(b, uid).unwrap_or_else(|| self.is_special(uid));
        let next = !current;
        let epoch = b.shell.identity_epoch.get_untracked();
        self.busy.set(Some(uid));
        let client = b.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| creator::set_special_follow(app, actor, uid, next))
                    .await;
                if b.shell.identity_epoch.try_get() != Some(epoch)
                    || self.busy.try_get() != Some(Some(uid))
                {
                    return;
                }
                self.busy.set(None);
                match result {
                    Ok(()) => {
                        self.specials.update(|set| {
                            if next {
                                set.insert(uid);
                            } else {
                                set.remove(&uid);
                            }
                        });
                        let removed_from_special_group = b.route.with_untracked(|route| {
                            matches!(
                                route,
                                Browse::Creator(q)
                                    if q.mine
                                        && q.at.shelf == Shelf::FollowingGroup(GroupId::SPECIAL.0)
                                        && !next
                            )
                        });
                        if removed_from_special_group {
                            b.remove_relation_cards(&BTreeSet::from([uid]));
                        } else {
                            b.rows.with(|rows| {
                                for card in &mut rows.items {
                                    if card.owner_id == Some(uid) {
                                        let mut updated = (**card).clone();
                                        updated.badge = next.then(|| "特别关注".to_owned());
                                        *card = Rc::new(updated);
                                    }
                                }
                            });
                            b.revision.update(|r| *r += 1);
                        }
                        self.load_groups(b, actor, true);
                        b.notify(if next {
                            "已设为特别关注"
                        } else {
                            "已取消特别关注"
                        });
                    }
                    Err(error) => b.notify(describe(&error)),
                }
            });
        });
    }

    pub(super) fn user_menu(self, b: Browser, uid: NonZeroU64, shelf: Shelf) -> View {
        #[derive(Clone, Copy)]
        enum UserAction {
            ToggleSpecial,
            Unfollow,
            RemoveFan,
            Chat,
            Report,
        }
        let name = Self::card_name(b, uid);
        let special = Self::card_special(b, uid).unwrap_or_else(|| self.is_special(uid));
        let mut entries = Vec::new();
        let mut actions = Vec::new();
        if shelf.is_following() {
            entries.push(
                Choice::new(
                    if special {
                        "取消特别关注"
                    } else {
                        "设为特别关注"
                    },
                    "",
                    special,
                )
                .icon(icons::STAR),
            );
            actions.push(UserAction::ToggleSpecial);
            entries.push(Choice::new("取消关注", "", false).icon(icons::REMOVE));
            actions.push(UserAction::Unfollow);
        } else if shelf.is_fans() {
            entries.push(Choice::new("移除粉丝", "", false).icon(icons::REMOVE));
            actions.push(UserAction::RemoveFan);
        }
        if b.shell.secure_storage && b.main_uid() != Some(uid) {
            entries.push(Choice::new("发私信", "", false).icon(icons::SEND));
            actions.push(UserAction::Chat);
            entries.push(Choice::new("举报用户", "", false).icon(icons::FLAG));
            actions.push(UserAction::Report);
        }
        let picker = Picker::for_shell(b.shell);
        picker.set(name, entries, None);
        let actions = stored(actions);
        let close = move || b.sheet.set(None);
        let choose = move |index| {
            let Some(action) = actions.with(|list| list.get(index).copied()) else {
                close();
                return;
            };
            match action {
                UserAction::ToggleSpecial => {
                    close();
                    self.toggle_special(b, uid);
                }
                UserAction::Unfollow => {
                    close();
                    self.change(b, uid, false);
                }
                UserAction::RemoveFan => b.sheet.set(Some(Sheet::RemoveFan(uid))),
                UserAction::Chat => b.sheet.set(Some(Sheet::Chat(uid))),
                UserAction::Report => b.sheet.set(Some(Sheet::ReportUser(uid))),
            }
        };
        on_back_press(move || {
            close();
            true
        });
        on_host_event("giligili.key", move |event| {
            if let Some(key) = event.as_str() {
                picker.key(key, close, choose);
            }
        });
        picker.view(close, choose)
    }

    pub(super) fn confirm_remove_fan(self, b: Browser, uid: NonZeroU64) -> View {
        let name = Self::card_name(b, uid);
        let picker = Picker::for_shell(b.shell);
        picker.set(
            format!("确认移除粉丝「{name}」？"),
            vec![
                Choice::new("取消", "", false).icon(icons::CLOSE),
                Choice::new("移除粉丝", "对方将不再关注你", false).icon(icons::REMOVE),
            ],
            Some(0),
        );
        let close = move || b.sheet.set(None);
        let choose = move |i| {
            close();
            if i == 1 {
                self.remove_fan_now(b, uid);
            }
        };
        on_back_press(move || {
            close();
            true
        });
        on_host_event("giligili.key", move |event| {
            if let Some(key) = event.as_str() {
                picker.key(key, close, choose);
            }
        });
        picker.view(close, choose)
    }

    fn remove_fan_now(self, b: Browser, uid: NonZeroU64) {
        let Some(actor) = b.main_uid() else {
            return;
        };
        if self.busy.get_untracked().is_some() {
            return;
        }
        let epoch = b.shell.identity_epoch.get_untracked();
        self.busy.set(Some(uid));
        let client = b.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| creator::remove_fan(app, actor, uid))
                    .await;
                if b.shell.identity_epoch.try_get() != Some(epoch)
                    || self.busy.try_get() != Some(Some(uid))
                {
                    return;
                }
                self.busy.set(None);
                match result {
                    Ok(()) => {
                        if b.route.with_untracked(
                            |r| matches!(r, Browse::Creator(q) if q.mine && q.at.shelf.is_fans()),
                        ) {
                            b.remove_relation_cards(&BTreeSet::from([uid]));
                        }
                        b.space.load(b, actor, true);
                        b.notify("已移除粉丝");
                    }
                    Err(error) => b.notify(describe(&error)),
                }
            });
        });
    }

    pub(super) fn report_user_sheet(self, b: Browser, uid: NonZeroU64) -> View {
        let ctx = b.shell.ui_ctx;
        let selected_content = signal(BTreeSet::<ReportContent>::new());
        let selected_reason = signal(None::<ReportReason>);
        let busy = signal(false);
        let error = signal(String::new());
        let close = dismiss_sheet(b, busy);
        let name = Self::card_name(b, uid);

        let submit = move || {
            let Some(actor) = b.main_uid() else {
                b.sheet
                    .set(Some(Sheet::AccountFor(app_core::accounts::Purpose::Main)));
                return;
            };
            let content = selected_content.get_untracked();
            if content.is_empty() {
                error.set("请至少选择一项违规内容。".into());
                return;
            }
            if busy.get_untracked() {
                return;
            }
            let reason = selected_reason.get_untracked();
            busy.set(true);
            error.set(String::new());
            let client = b.shell.client.get();
            let epoch = b.shell.identity_epoch.get_untracked();
            let owner = Owner::current();
            Owner::detached().run(|| {
                spawn(async move {
                    let result = client
                        .write(move |app| creator::report_user(app, actor, uid, content, reason))
                        .await;
                    if b.shell.identity_epoch.try_get() != Some(epoch) {
                        return;
                    }
                    if owner.is_live() {
                        busy.set(false);
                    }
                    match result {
                        Ok(()) => {
                            b.sheet.set(None);
                            b.notify("举报已提交");
                        }
                        Err(err) if owner.is_live() => error.set(describe(&err)),
                        Err(err) => b.notify(describe(&err)),
                    }
                });
            });
        };

        let body =
            view()
                .w_full()
                .p(px(16.))
                .gap(px(12.))
                .child(label(
                    format!("举报对象：{name} (UID {uid})"),
                    13.,
                    tokens::MUTED,
                ))
                .child(label("违规内容（至少选一项）", 13., tokens::INK))
                .child(controls::grouped_surface(
                    ctx,
                    view()
                        .w_full()
                        .children(ReportContent::ALL.into_iter().enumerate().map(
                            |(index, item)| {
                                let checked =
                                    move || selected_content.with(|set| set.contains(&item));
                                view()
                                    .test_id(&format!("report-user-content-{index}"))
                                    .w_full()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.))
                                    .px(px(12.))
                                    .py(px(10.))
                                    .border_b_1()
                                    .border_color(tokens::hairline)
                                    .role(AccessibilityRole::Button)
                                    .label(item.label())
                                    .accessibility_state(move || selection(checked()))
                                    .on_press(move || {
                                        error.set(String::new());
                                        selected_content.update(|set| {
                                            if !set.remove(&item) {
                                                set.insert(item);
                                            }
                                        });
                                    })
                                    .child(dynamic(move || selection_badge(checked())))
                                    .child(
                                        text(item.label())
                                            .flex_1()
                                            .text_size(px(14.))
                                            .text_color(tokens::INK),
                                    )
                            },
                        )),
                ))
                .child(label("违规原因（选填）", 13., tokens::INK))
                .child(
                    view().w_full().flex_row().flex_wrap().gap(px(6.)).children(
                        ReportReason::ALL
                            .into_iter()
                            .enumerate()
                            .map(|(index, item)| {
                                let active = move || selected_reason.get() == Some(item);
                                controls::pill_button(
                                    ctx,
                                    None,
                                    item.label(),
                                    || false,
                                    active,
                                    move || {
                                        selected_reason.update(|current| {
                                            *current = if *current == Some(item) {
                                                None
                                            } else {
                                                Some(item)
                                            };
                                        });
                                    },
                                )
                                .test_id(&format!("report-user-reason-{index}"))
                            }),
                    ),
                )
                .child(when(
                    move || !error.with(String::is_empty),
                    move || {
                        text(move || error.get())
                            .test_id("report-user-error")
                            .text_size(px(13.))
                            .text_color(tokens::status::DANGER)
                    },
                ))
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            controls::pill_button(ctx, None, "取消", || false, || false, close)
                                .test_id("report-user-cancel"),
                        )
                        .child(
                            controls::button(
                                ctx,
                                None,
                                "提交举报",
                                ButtonVariant::Destructive,
                                || false,
                                || false,
                                move || !busy.get() && selected_content.with(|set| !set.is_empty()),
                                submit,
                            )
                            .test_id("report-user-submit"),
                        ),
                );

        adaptive_sheet(
            ctx,
            SheetConfig::new("report-user-sheet", "举报用户"),
            close,
            scroll().flex_1().child(body),
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use app_core::space::relations::RelationBatchResult;
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use serde_json::json;

    fn sample_users() -> Vec<Card> {
        [(101u64, "测试UP一"), (102, "测试UP二"), (103, "测试UP三")]
            .into_iter()
            .map(|(uid, name)| {
                let id = NonZeroU64::new(uid).unwrap();
                Card {
                    target: Target::Creator(id.into()),
                    title: name.into(),
                    owner: "简介".into(),
                    owner_id: Some(id),
                    duration: None,
                    cover: None,
                    views: None,
                    document: None,
                    post: None,
                    published: None,
                    viewed_at: None,
                    history_key: None,
                    danmaku: None,
                    progress: None,
                    badge: None,
                }
            })
            .collect()
    }

    #[component]
    fn RelationsPage() -> impl IntoElement {
        crate::with_shell(|shell| {
            let b = browser(shell);
            let owner = NonZeroU64::MIN;
            b.follows.groups_owner.replace(Some(owner));
            b.follows.groups.set(GroupsLoad::Ready(Rc::new(vec![
                FollowGroup {
                    id: GroupId::SPECIAL,
                    name: "特别关注".into(),
                    count: 1,
                },
                FollowGroup {
                    id: GroupId(201),
                    name: "技术".into(),
                    count: 12,
                },
                FollowGroup {
                    id: GroupId(202),
                    name: "音乐".into(),
                    count: 5,
                },
            ])));
            b.route
                .set(Browse::Creator(Query::mine(owner, Shelf::Following)));
            b.display(
                catalog::Page {
                    items: sample_users(),
                    next: None,
                }
                .into(),
                Load::Open,
            );
            on_host_event("test.partial_batch", move |_| {
                let route = b.route.get_untracked();
                let u1 = NonZeroU64::new(101).unwrap();
                let u2 = NonZeroU64::new(102).unwrap();
                let summary = BatchSummary::from_result(
                    3,
                    RelationBatchResult {
                        completed: vec![
                            (u1, Ok(())),
                            (u2, Err(RequestError::Retryable("操作失败".into()))),
                        ],
                        paused: Some(RequestError::Retryable("请求频繁".into())),
                    },
                );
                b.follows.apply_batch_summary(
                    b,
                    owner,
                    &route,
                    RelationBatchAction::Unfollow,
                    None,
                    summary,
                );
            });
            on_host_event("test.switch_shelf", move |ev| {
                let shelf = match ev.as_str() {
                    Some("fans") => Shelf::Fans,
                    Some("blacklist") => Shelf::Blacklist,
                    _ => Shelf::Following,
                };
                b.route.set(Browse::Creator(Query::mine(owner, shelf)));
                b.display(
                    catalog::Page {
                        items: sample_users(),
                        next: None,
                    }
                    .into(),
                    Load::Open,
                );
            });
            view()
                .size_full()
                .child(match shell.family {
                    UiFamily::Phone => b.phone_workspace(),
                    UiFamily::LargeScreen => b.large_workspace(),
                })
                .child(dynamic(move || match b.sheet.get()? {
                    Sheet::FollowGroups(uid) => Some(untracked(|| b.follows.groups_sheet(b, uid))),
                    Sheet::AssignFollowGroups(uid) => {
                        Some(untracked(|| b.follows.assign_groups_sheet(b, uid)))
                    }
                    Sheet::RelationBatchConfirm(uid, action) => {
                        Some(untracked(|| b.follows.confirm_batch_sheet(b, uid, action)))
                    }
                    Sheet::RemoveFan(uid) => {
                        Some(untracked(|| b.follows.confirm_remove_fan(b, uid)))
                    }
                    Sheet::ReportUser(uid) => {
                        Some(untracked(|| b.follows.report_user_sheet(b, uid)))
                    }
                    _ => None,
                }))
                .child({
                    on_host_event("test.open_report", move |_| {
                        b.sheet
                            .set(Some(Sheet::ReportUser(NonZeroU64::new(101).unwrap())));
                    });
                    on_host_event("test.open_remove_fan", move |_| {
                        b.sheet
                            .set(Some(Sheet::RemoveFan(NonZeroU64::new(101).unwrap())));
                    });
                    view()
                })
        })
    }

    #[test]
    fn tablet_follow_groups_and_batch_management_flow() -> Result<(), String> {
        let private = tempfile::tempdir().unwrap();
        let root = windowed_root::<RelationsPage>()
            .app_id("io.github.giligili.relations")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs","test.partial_batch","test.switch_shelf","test.open_report","test.open_remove_fan"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(1280.),
            height: px(800.),
        };
        cfg.support_dir = Some(private.path().join("runtime"));
        cfg.data_dir = Some(private.path().join("state"));
        cfg.host
            .send(
                "giligili.environment",
                json!({"tv":false,"smallest_width_dp":800,"secure_storage":false,
                    "files":crate::fixture_storage().join("files"),
                    "cache":crate::fixture_storage().join("cache")}),
            )
            .unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render()?;

        ui.wait_for("id:relation-toolbar")?;
        assert!(ui.shows("全部关注") && ui.shows("技术 12") && ui.shows("音乐 5"));
        assert!(ui.shows("管理分组") && ui.shows("批量管理"));

        ui.press("id:relation-manage-groups")?;
        ui.wait_for("id:follow-groups-sheet")?;
        assert!(
            ui.screen()
                .accessibility_state("id:follow-group-create-submit")?
                .disabled
        );
        ui.type_text("id:follow-group-create-input", "游戏")?;
        assert!(
            !ui.screen()
                .accessibility_state("id:follow-group-create-submit")?
                .disabled
        );
        assert!(
            ui.screen()
                .accessibility_state("id:follow-group-up-0")?
                .disabled
        );
        assert!(
            !ui.screen()
                .accessibility_state("id:follow-group-down-0")?
                .disabled
        );
        assert!(
            !ui.screen()
                .accessibility_state("id:follow-group-up-1")?
                .disabled
        );
        assert!(
            ui.screen()
                .accessibility_state("id:follow-group-down-1")?
                .disabled
        );
        ui.press("id:follow-group-rename-0")?;
        ui.wait_for("id:follow-group-rename-box")?;
        ui.press("id:follow-group-rename-cancel")?;
        ui.press("id:follow-group-delete-1")?;
        ui.wait_for("id:follow-group-delete-confirm")?;
        ui.press("id:follow-group-delete-cancel")?;
        ui.send_host_event("giligili.key", json!("back"))?;
        assert!(ui.screen().id("id:follow-groups-sheet").is_err());

        ui.press("id:relation-batch-toggle")?;
        ui.wait_for("id:relation-batch-bar")?;
        assert!(ui.shows("已选 0 位"));
        assert!(
            ui.screen()
                .accessibility_state("id:relation-batch-assign")?
                .disabled
        );
        assert!(
            ui.screen()
                .accessibility_state("id:relation-batch-unfollow")?
                .disabled
        );
        ui.press("id:relation-select-all")?;
        ui.wait_for("text:已选 3 位")?;
        assert!(
            !ui.screen()
                .accessibility_state("id:relation-batch-assign")?
                .disabled
        );
        ui.press("id:relation-select-1")?;
        ui.wait_for("text:已选 2 位")?;

        ui.press("id:relation-batch-assign")?;
        ui.wait_for("id:assign-follow-groups")?;
        ui.press("id:assign-group-choice-0")?;
        ui.press("id:assign-groups-cancel")?;

        ui.press("id:relation-batch-unfollow")?;
        ui.wait_for("text:确认对已选 2 位用户执行「批量取消关注」？")?;
        ui.send_host_event("giligili.key", json!("back"))?;

        ui.press("id:relation-select-all")?;
        ui.wait_for("text:已选 3 位")?;
        ui.send_host_event("test.partial_batch", json!(null))?;
        ui.wait_for("id:relation-batch-status")?;
        assert!(ui.shows("已完成 1 项，失败 1 项，暂停 1 项：请求频繁"));
        ui.wait_for("text:已选 2 位")?;
        ui.press("id:relation-batch-done")?;

        ui.send_host_event("test.switch_shelf", json!("fans"))?;
        ui.wait_for("text:互相关注")?;
        assert!(ui.shows("全部粉丝") && ui.shows("互相关注"));
        ui.press("id:relation-batch-toggle")?;
        ui.wait_for("id:relation-batch-remove-fan")?;
        ui.press("id:relation-batch-done")?;

        ui.send_host_event("test.open_remove_fan", json!(null))?;
        ui.wait_for("text:确认移除粉丝「测试UP一」？")?;
        ui.send_host_event("giligili.key", json!("back"))?;

        ui.send_host_event("test.open_report", json!(null))?;
        ui.wait_for("id:report-user-sheet")?;
        assert!(
            ui.screen()
                .accessibility_state("id:report-user-submit")?
                .disabled
        );
        ui.press("id:report-user-content-0")?;
        assert!(
            !ui.screen()
                .accessibility_state("id:report-user-submit")?
                .disabled
        );
        ui.press("id:report-user-reason-0")?;
        ui.press("id:report-user-cancel")?;
        assert!(ui.screen().id("id:report-user-sheet").is_err());

        ui.send_host_event("test.switch_shelf", json!("blacklist"))?;
        ui.press("id:relation-batch-toggle")?;
        ui.wait_for("id:relation-batch-unblock")?;
        Ok(())
    }

    #[test]
    fn phone_follow_groups_and_batch_management_flow() -> Result<(), String> {
        let private = tempfile::tempdir().unwrap();
        let root = windowed_root::<RelationsPage>()
            .app_id("io.github.giligili.relations.phone")
            .capabilities_json(
                r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.codecs","test.partial_batch","test.switch_shelf","test.open_report","test.open_remove_fan"]}"#,
            );
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(390.),
            height: px(780.),
        };
        cfg.support_dir = Some(private.path().join("runtime"));
        cfg.data_dir = Some(private.path().join("state"));
        cfg.host
            .send(
                "giligili.environment",
                json!({"tv":false,"smallest_width_dp":390,"secure_storage":false,
                    "files":crate::fixture_storage().join("files"),
                    "cache":crate::fixture_storage().join("cache")}),
            )
            .unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render()?;

        ui.wait_for("id:relation-toolbar")?;
        assert!(ui.shows("全部关注") && ui.shows("技术 12") && ui.shows("音乐 5"));
        for id in ["id:relation-manage-groups", "id:relation-batch-toggle"] {
            let cell = ui.screen().layout(id)?.ok_or(id)?;
            assert!(!cell.hidden && !cell.clipped, "{id}");
        }

        ui.press("id:relation-manage-groups")?;
        ui.wait_for("id:follow-groups-sheet")?;
        ui.press("id:follow-group-down-0")?;
        ui.wait_for("text:此内容需要登录后查看")?;
        assert!(
            !ui.screen()
                .accessibility_state("id:follow-group-down-0")?
                .disabled
        );
        ui.type_text("id:follow-group-create-input", "游戏")?;
        assert!(
            !ui.screen()
                .accessibility_state("id:follow-group-create-submit")?
                .disabled
        );
        ui.send_host_event("giligili.key", json!("back"))?;
        assert!(ui.screen().id("id:follow-groups-sheet").is_err());

        ui.press("id:relation-batch-toggle")?;
        ui.wait_for("id:relation-batch-bar")?;
        for id in [
            "id:relation-select-all",
            "id:relation-batch-assign",
            "id:relation-batch-unfollow",
            "id:relation-batch-done",
        ] {
            let cell = ui.screen().layout(id)?.ok_or(id)?;
            assert!(!cell.hidden && !cell.clipped, "{id}");
        }
        ui.press("id:relation-select-all")?;
        ui.wait_for("text:已选 3 位")?;
        ui.press("id:relation-batch-assign")?;
        ui.wait_for("id:assign-follow-groups")?;
        ui.press("id:assign-groups-cancel")?;
        ui.press("id:relation-batch-done")?;

        ui.send_host_event("test.switch_shelf", json!("fans"))?;
        ui.wait_for("text:互相关注")?;
        ui.press("id:relation-batch-toggle")?;
        ui.wait_for("id:relation-batch-remove-fan")?;
        Ok(())
    }
}
