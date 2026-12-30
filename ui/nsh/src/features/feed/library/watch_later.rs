use super::*;
use crate::kit::sheet::{confirmation_dialog, confirmation_key};
use app_core::list::{WatchLaterCleanup, WatchLaterTransfer};
use nsh_client::catalog::engagement;
use std::num::NonZeroU64;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::features::feed) enum CleanupMode {
    Invalid,
    Completed,
    All,
}

impl CleanupMode {
    fn into_cleanup(self) -> WatchLaterCleanup {
        match self {
            Self::Invalid => WatchLaterCleanup::Invalid,
            Self::Completed => WatchLaterCleanup::Completed,
            Self::All => WatchLaterCleanup::All,
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::features::feed) struct WatchLaterBatch {
    pub(in crate::features::feed) selecting: Signal<bool>,
    pub(in crate::features::feed) selected: Signal<HashSet<NonZeroU64>>,
}

impl WatchLaterBatch {
    pub(in crate::features::feed) fn new() -> Self {
        Self {
            selecting: signal(false),
            selected: signal(HashSet::new()),
        }
    }

    pub(in crate::features::feed) fn enter(self, b: Browser) {
        if !b.shell.caps.secure_storage || b.count.get_untracked() == 0 {
            return;
        }
        self.selected.set(HashSet::new());
        self.selecting.set(true);
    }

    pub(in crate::features::feed) fn finish(self) -> bool {
        if !self.selecting.get_untracked() {
            return false;
        }
        self.selecting.set(false);
        self.selected.set(HashSet::new());
        true
    }

    pub(in crate::features::feed) fn aid(self, b: Browser, index: usize) -> Option<NonZeroU64> {
        b.rows.with(|r| {
            let card = r.items.get(index)?;
            r.watch_later_aids
                .get(&card.target.key())
                .copied()
                .or_else(|| match &card.target {
                    Target::Online(link) => match link.id {
                        app_core::links::VideoId::Av(aid) => Some(aid),
                        _ => None,
                    },
                    _ => None,
                })
        })
    }

    pub(in crate::features::feed) fn toggle(self, b: Browser, index: usize) -> bool {
        if !self.selecting.get_untracked() {
            return false;
        }
        if let Some(aid) = self.aid(b, index) {
            self.selected.update(|set| {
                if !set.remove(&aid) {
                    set.insert(aid);
                }
            });
        }
        true
    }

    pub(in crate::features::feed) fn available_aids(self, b: Browser) -> Vec<NonZeroU64> {
        let mut aids = Vec::new();
        let mut seen = HashSet::new();
        let count = b.rows.with(|r| r.items.len());
        for index in 0..count {
            if let Some(aid) = self.aid(b, index)
                && seen.insert(aid)
            {
                aids.push(aid);
            }
        }
        aids
    }

    pub(in crate::features::feed) fn all_selected(self, b: Browser) -> bool {
        b.count.get();
        let available = self.available_aids(b);
        !available.is_empty()
            && self
                .selected
                .with(|selected| available.iter().all(|aid| selected.contains(aid)))
    }

    pub(in crate::features::feed) fn select_all(self, b: Browser) {
        if untracked(|| self.all_selected(b)) {
            self.selected.set(HashSet::new());
        } else {
            self.selected
                .set(self.available_aids(b).into_iter().collect());
        }
    }

    pub(in crate::features::feed) fn mark(
        self,
        b: Browser,
        index: impl Fn() -> usize + Copy + 'static,
    ) -> View {
        let aid = computed(move || {
            b.revision.get();
            self.aid(b, index())
        });
        let checked = move || {
            aid.get()
                .is_some_and(|id| self.selected.with(|s| s.contains(&id)))
        };
        crate::features::feed::library::selection_overlay(
            b,
            "watch-later",
            index,
            move || aid.get().is_some(),
            checked,
            move || {
                self.toggle(b, index());
            },
        )
    }

    pub(in crate::features::feed) fn phone_bar(self, b: Browser) -> View {
        let ctx = b.shell.ui_ctx;
        let has_selected = move || self.selected.with(|s| !s.is_empty());
        view()
            .test_id("watch-later-batch-bar")
            .flex_none()
            .flex_row()
            .items_center()
            .gap(px(tokens::space::XS))
            .px(px(tokens::space::SM))
            .py(px(6.))
            .border_b_1()
            .border_color(tokens::hairline)
            .child(
                crate::kit::controls::pill_button(
                    ctx,
                    None,
                    move || {
                        if self.all_selected(b) {
                            "取消全选"
                        } else {
                            "全选已加载"
                        }
                    },
                    || false,
                    || false,
                    move || {
                        b.shell.note_touch_input();
                        self.select_all(b);
                    },
                )
                .test_id("watch-later-select-all"),
            )
            .child(view().flex_1())
            .child(
                crate::kit::controls::pill_button(
                    ctx,
                    None,
                    move || {
                        ui_nsh_widgets::library_list::batch_caption(
                            self.selected.with(HashSet::len),
                            "管理",
                        )
                    },
                    || false,
                    || false,
                    move || {
                        b.shell.note_touch_input();
                        if self.selected.with_untracked(|s| !s.is_empty()) {
                            b.sheet.set(Some(Sheet::WatchLaterBatch));
                        }
                    },
                )
                .disabled(move || !has_selected())
                .opacity(move || if has_selected() { 1.0_f32 } else { 0.45_f32 })
                .test_id("watch-later-batch-actions"),
            )
            .child(
                crate::kit::controls::pill_button(
                    ctx,
                    None,
                    "完成",
                    || false,
                    || false,
                    move || {
                        b.shell.note_touch_input();
                        self.finish();
                    },
                )
                .test_id("watch-later-done"),
            )
    }

    pub(in crate::features::feed) fn batch_sheet(self, b: Browser) -> View {
        let selected = self.selected.get_untracked();
        let aids: Vec<NonZeroU64> = self
            .available_aids(b)
            .into_iter()
            .filter(|aid| selected.contains(aid))
            .collect();
        let menu = BatchMenu {
            b,
            batch: self,
            picker: Picker::for_shell(b.shell),
            aids: stored(aids),
            actions: stored(Vec::new()),
            stage: stored(Stage::Actions),
            task: Task::new(),
            busy: stored(false),
        };
        menu.show_actions();
        on_back_press(move || {
            menu.back();
            true
        });
        crate::host::on_event(crate::host::KEY, move |e| {
            if let Some(key) = e.as_str() {
                menu.picker
                    .key(key, move || menu.back(), move |i| menu.choose(i));
            }
        });
        menu.picker
            .view(move || menu.back(), move |i| menu.choose(i))
            .test_id("watch-later-batch-sheet")
    }

    pub(in crate::features::feed) fn cleanup_sheet(
        self,
        b: Browser,
        initial: Option<CleanupMode>,
    ) -> View {
        let mode = signal(initial);
        let picker = Picker::for_shell(b.shell);
        let confirm_action = signal(false);
        let busy = signal(false);
        if initial.is_none() {
            picker.set(
                "清理稍后再看",
                vec![
                    Choice::new("清理已看完", "移除已看完的视频", false),
                    Choice::new("清理失效", "移除已失效的视频", false),
                    Choice::new("清空稍后再看", "移除稍后再看中的全部视频", false),
                ],
                Some(0),
            );
        }
        let close = move || {
            if !busy.get_untracked() {
                b.sheet.set(None);
            }
        };
        let pick_mode = move |index: usize| {
            let selected = match index {
                0 => CleanupMode::Completed,
                1 => CleanupMode::Invalid,
                2 => CleanupMode::All,
                _ => return,
            };
            confirm_action.set(false);
            mode.set(Some(selected));
        };
        let respond = move |yes: bool| {
            if busy.get_untracked() {
                return;
            }
            if !yes {
                if initial.is_none() {
                    mode.set(None);
                } else {
                    b.sheet.set(None);
                }
                return;
            }
            let Some(cleanup) = mode.get_untracked() else {
                return;
            };
            busy.set(true);
            let client = b.shell.client.get();
            let epoch = b.shell.identity_epoch.get_untracked();
            let owner = Owner::current();
            Owner::detached().run(|| {
                spawn(async move {
                    let result = client
                        .write(move |app| {
                            let uid = engagement::interaction_account(app)?;
                            engagement::clear_watch_later(app, uid, cleanup.into_cleanup())
                        })
                        .await;
                    if b.shell.identity_epoch.try_get() != Some(epoch) {
                        return;
                    }
                    if owner.is_live() {
                        b.sheet.set(None);
                    }
                    match result {
                        Ok(()) => {
                            self.finish();
                            b.watch_later_changed();
                            b.reset_grid();
                            b.fetch(Load::Refresh);
                            b.notify(match cleanup {
                                CleanupMode::Completed => "已清理已看完视频",
                                CleanupMode::Invalid => "已清理失效视频",
                                CleanupMode::All => "已清空稍后再看",
                            });
                        }
                        Err(RequestError::SignIn(_)) => b.sheet.set(Some(Sheet::Account)),
                        Err(error) => b.notify(describe(&error)),
                    }
                });
            });
        };
        on_back_press(move || {
            if mode.get_untracked().is_some() && initial.is_none() {
                respond(false);
            } else {
                close();
            }
            true
        });
        crate::host::on_event(crate::host::KEY, move |e| {
            let Some(key) = e.as_str() else { return };
            if mode.get_untracked().is_some() {
                confirmation_key(key, confirm_action, respond);
            } else {
                picker.key(key, close, pick_mode);
            }
        });
        view().absolute().inset_0().child(dynamic(move || {
            if let Some(cleanup) = mode.get() {
                let (title, detail, action) = match cleanup {
                    CleanupMode::Completed => (
                        "清理已看完的视频？",
                        "将从稍后再看移除所有已看完的视频。",
                        "清理",
                    ),
                    CleanupMode::Invalid => {
                        ("清理失效视频？", "将从稍后再看移除已失效的视频。", "清理")
                    }
                    CleanupMode::All => (
                        "清空整个稍后再看列表？",
                        "将移除稍后再看中的全部视频。此操作无法撤销。",
                        "清空",
                    ),
                };
                confirmation_dialog(
                    b.shell,
                    title,
                    Some(detail.into()),
                    action,
                    true,
                    confirm_action,
                    move || !busy.get(),
                    respond,
                )
                .into_element()
            } else {
                picker
                    .view(close, pick_mode)
                    .test_id("watch-later-cleanup-sheet")
                    .into_element()
            }
        }))
    }
}

#[derive(Clone, Copy)]
enum Stage {
    Actions,
    Destinations,
    Confirm,
}

#[derive(Clone, Copy)]
enum MenuAction {
    DeleteConfirm,
    LoadFolders(WatchLaterTransfer),
    Cancel,
    ApplyDelete,
    ApplyTransfer(NonZeroU64, WatchLaterTransfer),
}

#[derive(Clone, Copy)]
struct BatchMenu {
    b: Browser,
    batch: WatchLaterBatch,
    picker: Picker,
    aids: Stored<Vec<NonZeroU64>>,
    actions: Stored<Vec<MenuAction>>,
    stage: Stored<Stage>,
    task: Task,
    busy: Stored<bool>,
}

impl BatchMenu {
    fn show(self, stage: Stage, title: String, rows: Vec<(Choice, MenuAction)>) {
        self.stage.replace(stage);
        let (choices, actions) = rows.into_iter().unzip();
        self.actions.replace(actions);
        self.picker.set(title, choices, Some(0));
    }

    fn show_actions(self) {
        let count = self.aids.with(|v| v.len());
        self.show(
            Stage::Actions,
            format!("已选 {count} 项稍后再看"),
            vec![
                (
                    Choice::new("复制到收藏夹", "", false),
                    MenuAction::LoadFolders(WatchLaterTransfer::Copy),
                ),
                (
                    Choice::new("移动到收藏夹", "并从稍后再看移除", false),
                    MenuAction::LoadFolders(WatchLaterTransfer::Move),
                ),
                (
                    Choice::new("批量删除", "从稍后再看移除所选视频", false),
                    MenuAction::DeleteConfirm,
                ),
            ],
        );
    }

    fn back(self) {
        if self.busy.get() {
            return;
        }
        self.task.cancel();
        match self.stage.get() {
            Stage::Actions => self.b.sheet.set(None),
            Stage::Destinations | Stage::Confirm => self.show_actions(),
        }
    }

    fn choose(self, index: usize) {
        if self.busy.get() {
            return;
        }
        let Some(action) = self.actions.with(|list| list.get(index).copied()) else {
            return;
        };
        match action {
            MenuAction::Cancel => self.back(),
            MenuAction::DeleteConfirm => {
                let count = self.aids.with(|v| v.len());
                self.show(
                    Stage::Confirm,
                    format!("从稍后再看删除 {count} 项？"),
                    vec![
                        (Choice::new("取消", "", false), MenuAction::Cancel),
                        (Choice::new("删除", "", false), MenuAction::ApplyDelete),
                    ],
                );
            }
            MenuAction::LoadFolders(transfer) => self.load_folders(transfer),
            MenuAction::ApplyDelete => self.apply_delete(),
            MenuAction::ApplyTransfer(destination, transfer) => {
                self.apply_transfer(destination, transfer)
            }
        }
    }

    fn load_folders(self, transfer: WatchLaterTransfer) {
        self.busy.replace(true);
        self.picker.set("正在读取收藏夹…", Vec::new(), None);
        self.b.shell.load(
            self.task,
            Priority::Interactive,
            library::directory,
            move |result| {
                self.busy.replace(false);
                match result {
                    Ok((uid, folders)) => {
                        self.b.favorites.sync_folders(uid, folders.clone());
                        let rows: Vec<_> = folders
                            .iter()
                            .map(|f| {
                                (
                                    Choice::new(
                                        f.title.clone(),
                                        format!("{} 个视频", f.media_count),
                                        false,
                                    ),
                                    MenuAction::ApplyTransfer(f.id, transfer),
                                )
                            })
                            .collect();
                        if rows.is_empty() {
                            self.b.notify("暂无可用收藏夹");
                            self.show_actions();
                        } else {
                            self.show(
                                Stage::Destinations,
                                match transfer {
                                    WatchLaterTransfer::Copy => "复制到收藏夹".into(),
                                    WatchLaterTransfer::Move => "移动到收藏夹".into(),
                                },
                                rows,
                            );
                        }
                    }
                    Err(RequestError::SignIn(_)) => self.b.sheet.set(Some(Sheet::Account)),
                    Err(error) => {
                        self.b.notify(describe(&error));
                        self.show_actions();
                    }
                }
            },
        );
    }

    fn apply_delete(self) {
        let b = self.b;
        let aids = self.aids.get();
        let count = aids.len();
        let removed_set: HashSet<NonZeroU64> = aids.iter().copied().collect();
        let epoch = b.shell.identity_epoch.get_untracked();
        let client = b.shell.client.get();
        let owner = self.task.owner;
        self.busy.replace(true);
        self.picker.set("正在移除所选视频…", Vec::new(), None);
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| {
                        let uid = engagement::interaction_account(app)?;
                        engagement::delete_watch_later_batch(app, uid, &aids)
                    })
                    .await;
                if b.shell.identity_epoch.try_get() != Some(epoch) {
                    return;
                }
                if owner.is_live() {
                    b.sheet.set(None);
                }
                match result {
                    Ok(()) => {
                        let keys: HashSet<String> = b.rows.with(|rows| {
                            rows.items
                                .iter()
                                .filter(|card| {
                                    rows.watch_later_aids
                                        .get(&card.target.key())
                                        .is_some_and(|aid| removed_set.contains(aid))
                                        || matches!(
                                            &card.target,
                                            Target::Online(link)
                                                if matches!(
                                                    link.id,
                                                    app_core::links::VideoId::Av(aid)
                                                        if removed_set.contains(&aid)
                                                )
                                        )
                                })
                                .map(|card| card.target.key())
                                .collect()
                        });
                        b.watch_later_changed();
                        b.remove_cards(|card| keys.contains(&card.target.key()));
                        self.batch.finish();
                        b.notify(format!("已从稍后再看删除 {count} 项"));
                    }
                    Err(RequestError::SignIn(_)) => b.sheet.set(Some(Sheet::Account)),
                    Err(error) => b.notify(describe(&error)),
                }
            });
        });
    }

    fn apply_transfer(self, destination: NonZeroU64, transfer: WatchLaterTransfer) {
        let b = self.b;
        let aids = self.aids.get();
        let count = aids.len();
        let moved_set: HashSet<NonZeroU64> = aids.iter().copied().collect();
        let epoch = b.shell.identity_epoch.get_untracked();
        let client = b.shell.client.get();
        let owner = self.task.owner;
        self.busy.replace(true);
        self.picker.set("正在整理稍后再看…", Vec::new(), None);
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| {
                        let uid = engagement::interaction_account(app)?;
                        engagement::transfer_watch_later(app, uid, &aids, destination, transfer)
                    })
                    .await;
                if b.shell.identity_epoch.try_get() != Some(epoch) {
                    return;
                }
                if owner.is_live() {
                    b.sheet.set(None);
                }
                match result {
                    Ok(()) => {
                        if matches!(transfer, WatchLaterTransfer::Move) {
                            let keys: HashSet<String> = b.rows.with(|rows| {
                                rows.items
                                    .iter()
                                    .filter(|card| {
                                        rows.watch_later_aids
                                            .get(&card.target.key())
                                            .is_some_and(|aid| moved_set.contains(aid))
                                            || matches!(
                                                &card.target,
                                                Target::Online(link)
                                                    if matches!(
                                                        link.id,
                                                        app_core::links::VideoId::Av(aid)
                                                            if moved_set.contains(&aid)
                                                    )
                                            )
                                    })
                                    .map(|card| card.target.key())
                                    .collect()
                            });
                            b.watch_later_changed();
                            b.remove_cards(|card| keys.contains(&card.target.key()));
                        }
                        self.batch.finish();
                        b.notify(match transfer {
                            WatchLaterTransfer::Copy => format!("已复制 {count} 项到收藏夹"),
                            WatchLaterTransfer::Move => format!("已移动 {count} 项到收藏夹"),
                        });
                    }
                    Err(RequestError::SignIn(_)) => b.sheet.set(Some(Sheet::Account)),
                    Err(error) => b.notify(describe(&error)),
                }
            });
        });
    }
}
