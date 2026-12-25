use super::*;
use app_core::favorites::ResourceId;
use catalog::engagement::{self, Batch};

impl Directory {
    pub(in crate::features::feed) fn finish_batch(self) -> bool {
        if !self.selecting.get_untracked() {
            return false;
        }
        self.selecting.set(false);
        self.selected.set(HashSet::new());
        true
    }

    fn resource(self, b: Browser, index: usize) -> Option<ResourceId> {
        b.rows.with(|r| {
            r.favorite_ids
                .get(&r.items.get(index)?.target.key())
                .copied()
        })
    }

    pub(in crate::features::feed) fn toggle(self, b: Browser, index: usize) -> bool {
        if !self.selecting.get_untracked() {
            return false;
        }
        if let Some(id) = self.resource(b, index) {
            self.selected.update(|s| {
                if !s.remove(&id) {
                    s.insert(id);
                }
            });
        }
        true
    }

    pub(super) fn all_selected(self, b: Browser) -> bool {
        b.count.get();
        self.selected
            .with(|s| !s.is_empty() && b.rows.with(|r| s.len() == r.favorite_ids.len()))
    }

    pub(super) fn select_all(self, b: Browser) {
        if untracked(|| self.all_selected(b)) {
            self.selected.set(HashSet::new());
        } else {
            self.selected
                .set(b.rows.with(|r| r.favorite_ids.values().copied().collect()));
        }
    }

    pub(in crate::features::feed) fn mark(self, b: Browser, at: Position) -> View {
        let id = computed(move || {
            b.revision.get();
            self.resource(b, at.index())
        });
        let checked = move || {
            id.get()
                .is_some_and(|id| self.selected.with(|s| s.contains(&id)))
        };
        view()
            .absolute()
            .inset_0()
            .bind_test_id(move || format!("favorite-select-{}", at.index()))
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
            .rounded(px(tokens::radius::SM))
            .border_2()
            .border_color(move || {
                if checked() {
                    tokens::ACCENT.rgba()
                } else {
                    tokens::transparent()
                }
            })
            .child(when(
                move || id.get().is_some(),
                move || {
                    view()
                        .absolute()
                        .left(px(10.))
                        .top(px(10.))
                        .size(px(24.))
                        .border_1()
                        .border_color(tokens::INK)
                        .rounded(px(tokens::radius::SM))
                        .bg(move || {
                            if checked() {
                                tokens::ACCENT.rgba()
                            } else {
                                tokens::BG.rgba().opacity(0.8)
                            }
                        })
                        .items_center()
                        .justify_center()
                        .child(when(checked, move || {
                            icon(DONE, 17., || tokens::ON_ACCENT.rgba())
                        }))
                },
            ))
    }

    pub(in crate::features::feed) fn batch(self, b: Browser) -> View {
        let Browse::Library(Query::Collection(c), name) = b.route.get_untracked() else {
            return view();
        };
        let SubscriptionId::Folder(source) = c.id else {
            return view();
        };
        let selected = self.selected.get_untracked();
        let resources = b.rows.with(|rows| {
            let mut remaining = selected;
            rows.items
                .iter()
                .filter_map(|item| {
                    let id = *rows.favorite_ids.get(&item.target.key())?;
                    remaining.remove(&id).then_some(id)
                })
                .collect::<Vec<_>>()
        });
        let menu = Menu {
            b,
            directory: self,
            picker: Picker::for_shell(b.shell),
            uid: c.account,
            source,
            name: stored(name),
            resources: stored(resources),
            actions: stored(vec![]),
            stage: stored(Stage::Actions),
            busy: stored(false),
        };
        menu.actions();
        on_back_press(move || {
            menu.back();
            true
        });
        on_host_event("giligili.key", move |e| {
            if let Some(key) = e.as_str() {
                menu.picker
                    .key(key, move || menu.back(), move |i| menu.choose(i))
            }
        });
        menu.picker
            .view(move || menu.back(), move |i| menu.choose(i))
    }
}

#[derive(Clone, Copy)]
enum Stage {
    Actions,
    Destinations,
    Confirm,
}
#[derive(Clone, Copy)]
enum Action {
    Destinations(bool),
    Confirm(Batch),
    Cancel,
    Apply(Batch),
}

#[derive(Clone, Copy)]
struct Menu {
    b: Browser,
    directory: Directory,
    picker: Picker,
    uid: NonZeroU64,
    source: NonZeroU64,
    name: Stored<String>,
    resources: Stored<Vec<ResourceId>>,
    actions: Stored<Vec<Action>>,
    stage: Stored<Stage>,
    busy: Stored<bool>,
}

impl Menu {
    fn show(self, stage: Stage, title: String, rows: Vec<(Choice, Action)>) {
        self.stage.replace(stage);
        let (choices, actions) = rows.into_iter().unzip();
        self.actions.replace(actions);
        self.picker.set(title, choices, Some(0));
    }

    fn actions(self) {
        let mut rows = vec![];
        self.directory.data.with(|d| {
            let owned = d.folders.iter().any(|f| f.id == self.source);
            use ui_nsh_widgets::favorites::{BatchAction, batch_actions};
            rows.extend(
                batch_actions(owned, d.folders.iter().any(|f| f.id != self.source))
                    .into_iter()
                    .map(|event| {
                        (
                            Choice::new(event.label(), "", false),
                            match event {
                                BatchAction::Copy => Action::Destinations(false),
                                BatchAction::Move => Action::Destinations(true),
                                BatchAction::Remove => Action::Confirm(Batch::Remove),
                            },
                        )
                    }),
            );
        });
        self.show(
            Stage::Actions,
            format!("已选 {} 项", self.resources.with(|v| v.len())),
            rows,
        );
    }

    fn back(self) {
        if self.busy.get() {
            return;
        }
        match self.stage.get() {
            Stage::Actions => self.b.sheet.set(None),
            Stage::Destinations | Stage::Confirm => self.actions(),
        }
    }

    fn choose(self, index: usize) {
        if self.busy.get() {
            return;
        }
        let Some(action) = self.actions.with(|a| a.get(index).copied()) else {
            return;
        };
        match action {
            Action::Cancel => self.back(),
            Action::Destinations(moving) => {
                let rows = self.directory.data.with(|d| {
                    d.folders
                        .iter()
                        .filter(|f| f.id != self.source)
                        .map(|f| {
                            (
                                Choice::new(
                                    f.title.clone(),
                                    format!("{} 个视频", f.media_count),
                                    false,
                                ),
                                Action::Confirm(if moving {
                                    Batch::Move(f.id)
                                } else {
                                    Batch::Copy(f.id)
                                }),
                            )
                        })
                        .collect()
                });
                self.show(
                    Stage::Destinations,
                    if moving { "移动到" } else { "复制到" }.into(),
                    rows,
                );
            }
            Action::Confirm(operation) => {
                let count = self.resources.with(|v| v.len());
                let (verb, desc) = match operation {
                    Batch::Remove => ("移除", format!("移除 {count} 项？「{}」", self.name.get())),
                    Batch::Move(id) | Batch::Copy(id) => {
                        let verb = if matches!(operation, Batch::Copy(_)) {
                            "复制"
                        } else {
                            "移动"
                        };
                        let Some(name) = self.directory.data.with(|d| {
                            d.folders
                                .iter()
                                .find(|f| f.id == id)
                                .map(|f| f.title.clone())
                        }) else {
                            return self.actions();
                        };
                        (verb, format!("将 {count} 项{verb}到「{name}」？"))
                    }
                };
                self.show(
                    Stage::Confirm,
                    desc,
                    vec![
                        (Choice::new("取消", "", false), Action::Cancel),
                        (Choice::new(verb, "", false), Action::Apply(operation)),
                    ],
                );
            }
            Action::Apply(operation) => self.apply(operation),
        }
    }

    fn apply(self, operation: Batch) {
        let b = self.b;
        let epoch = b.shell.identity_epoch.get_untracked();
        let client = b.shell.client.get();
        let owner = Owner::current();
        let uid = self.uid;
        let source = self.source;
        let resources = self.resources.get();
        let count = resources.len();
        self.busy.replace(true);
        self.picker.set("正在更新收藏夹…", vec![], None);
        Owner::detached().run(|| {
            spawn(async move {
                let removed_ids: HashSet<ResourceId> = resources.iter().copied().collect();
                let result = client
                    .write(move |app| {
                        engagement::change_favorites(app, uid, source, operation, &resources)
                    })
                    .await;
                if b.shell.identity_epoch.try_get() != Some(epoch) {
                    return;
                }
                if owner.is_live() {
                    b.sheet.set(None);
                }
                if let Err(error) = result {
                    b.notify(describe(&error));
                    return;
                }
                let target_folder = match operation {
                    Batch::Copy(target) | Batch::Move(target) => Some(target),
                    Batch::Remove => None,
                };
                let affects = |route: &Browse| match route {
                    Browse::Library(Query::Collection(c), _) => match c.id {
                        SubscriptionId::Folder(id) => {
                            id == source || target_folder == Some(id) || c.search_all.is_some()
                        }
                        _ => c.search_all.is_some(),
                    },
                    _ => false,
                };
                for stack in [b.previous, b.forward] {
                    stack.with(|items| {
                        for visit in items {
                            if affects(&visit.grid.route) {
                                visit.grid.rows = Rows::default();
                            }
                        }
                    });
                }
                let route = b.route.get_untracked();
                let viewing_source = matches!(
                    &route,
                    Browse::Library(Query::Collection(c), _)
                        if c.id == SubscriptionId::Folder(source) && c.search_all.is_none()
                );
                let viewing_target = target_folder.is_some_and(|target| {
                    matches!(
                        &route,
                        Browse::Library(Query::Collection(c), _)
                            if c.id == SubscriptionId::Folder(target) && c.search_all.is_none()
                    )
                });
                match operation {
                    Batch::Copy(_) => {
                        self.directory.selected.set(HashSet::new());
                        self.directory.load(b, true);
                        if viewing_target {
                            b.reset_grid();
                            b.fetch(Load::Refresh);
                        }
                        b.notify(format!("已复制 {count} 项"));
                    }
                    Batch::Remove | Batch::Move(_) => {
                        let removed_count = if viewing_source {
                            let reverse = matches!(
                                &route,
                                Browse::Library(Query::Collection(c), _) if c.reversed()
                            );
                            let keys: HashSet<String> = b.rows.with(|rows| {
                                rows.favorite_ids
                                    .iter()
                                    .filter_map(|(key, id)| {
                                        removed_ids.contains(id).then(|| key.clone())
                                    })
                                    .collect()
                            });
                            let removed = b.remove_favorite_cards(&keys, !reverse);
                            self.directory
                                .selected
                                .update(|selected| selected.retain(|id| !removed_ids.contains(id)));
                            if b.count.get_untracked() == 0 && b.rows.with(|r| !r.tail.has_more()) {
                                self.directory.finish_batch();
                            }
                            if removed > 0 { removed } else { count }
                        } else {
                            self.directory.selected.set(HashSet::new());
                            if viewing_target {
                                b.reset_grid();
                                b.fetch(Load::Refresh);
                            }
                            count
                        };
                        self.directory.data.with(|d| {
                            if let Some(folder) = d.folders.iter_mut().find(|f| f.id == source) {
                                folder.media_count =
                                    folder.media_count.saturating_sub(removed_count as u64);
                            }
                        });
                        self.directory.changed();
                        if matches!(operation, Batch::Move(_)) {
                            self.directory.load(b, true);
                            b.notify(format!("已移动 {count} 项"));
                        } else {
                            b.notify(format!("已移除 {count} 项"));
                        }
                    }
                }
            });
        });
    }
}
