use super::*;
use crate::kit::sheet::{confirmation_dialog, confirmation_key};
use app_core::{
    accounts::{Identity, Purpose},
    list::{HistoryKey, HistoryKeys},
};
use nsh_client::history::DeleteOutcome;
use std::{collections::BTreeSet, num::NonZeroU64};

impl Browser {
    pub(in crate::features::feed) fn invalidate_history_views(self) {
        self.invalidate_creators(history);
    }
}

#[derive(Clone)]
enum Deletion {
    ClearCloud,
    Selected(HistoryKeys),
}

impl Deletion {
    fn resolve(
        source: HistorySource,
        clear: bool,
        selected: &[HistoryKey],
        merged: impl FnOnce(&[HistoryKey]) -> Option<HistoryKeys>,
    ) -> Option<Self> {
        if clear {
            return (source == HistorySource::Cloud).then_some(Self::ClearCloud);
        }
        if selected.is_empty() {
            return None;
        }
        let keys = match source {
            HistorySource::All => merged(selected)?,
            HistorySource::Cloud => HistoryKeys {
                cloud: selected.to_vec(),
                ..Default::default()
            },
            HistorySource::Local => return None,
        };
        (!keys.local.is_empty() || !keys.cloud.is_empty()).then_some(Self::Selected(keys))
    }

    fn prompt(&self, count: usize) -> (String, String, &'static str) {
        match self {
            Self::ClearCloud => (
                "清空账号的全部云端观看记录？".into(),
                "将清空当前账号的云端观看历史，包括未加载和筛选隐藏的记录。本机记录和离线进度将保留。此操作无法撤销。".into(),
                "清空",
            ),
            Self::Selected(keys) if keys.local.is_empty() => (
                format!("删除所选 {count} 条云端观看记录？"),
                "将从哔哩哔哩平台删除所选观看记录。本机记录和离线进度将保留。".into(),
                "删除",
            ),
            Self::Selected(keys) if keys.cloud.is_empty() => (
                format!("删除所选 {count} 条本机观看记录？"),
                "将删除当前账号在本机的对应记录和续播进度。云端记录和离线进度将保留。".into(),
                "删除",
            ),
            Self::Selected(keys) => (
                format!("删除所选 {count} 条观看记录？"),
                format!("将删除已加载的本机记录 {} 条、云端记录 {} 条，以及对应的本机续播进度。离线进度将保留。", keys.local.len(), keys.cloud.len()),
                "删除",
            ),
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::features::feed) struct CloudHistory {
    pub(in crate::features::feed) account: Stored<Option<NonZeroU64>>,
    pub(in crate::features::feed) paused: Signal<Option<bool>>,
    pub(in crate::features::feed) toggling: Signal<bool>,
    pub(in crate::features::feed) selecting: Signal<bool>,
    pub(in crate::features::feed) selected: Signal<BTreeSet<HistoryKey>>,
    pub(super) categories: Stored<Option<(NonZeroU64, Vec<HistoryFilter>)>>,
    status_task: Task,
}

impl CloudHistory {
    pub(in crate::features::feed) fn new() -> Self {
        Self {
            account: stored(None),
            paused: signal(None),
            toggling: signal(false),
            selecting: signal(false),
            selected: signal(BTreeSet::new()),
            categories: stored(None),
            status_task: Task::new(),
        }
    }

    pub(in crate::features::feed) fn clear(self) {
        self.status_task.cancel();
        self.categories.replace(None);
        self.account.replace(None);
        self.paused.set(None);
        self.toggling.set(false);
        self.finish();
    }

    pub(in crate::features::feed) fn remember_categories(
        self,
        b: Browser,
        loaded: &catalog::Loaded,
    ) {
        let (Some(Identity::Saved(uid)), Some(page)) = (loaded.identity, loaded.history.as_ref())
        else {
            return;
        };
        if page.warning.is_none()
            && b.route.with_untracked(|route| {
                matches!(
                    route,
                    Browse::Library(Query::History { category: HistoryFilter::All, keyword, .. }, _)
                        if keyword.is_empty()
                )
            })
        {
            self.categories
                .replace(Some((uid, page.categories.clone())));
        }
    }

    pub(in crate::features::feed) fn can_manage(self, b: Browser) -> bool {
        b.revision.get();
        b.shell.caps.secure_storage
            && b.load.with(|state| matches!(state, FeedLoad::Idle))
            && b.route.with(cloud_history)
            && b.rows.with(|rows| match rows.history.as_ref() {
                Some(page) => page.warning.is_none(),
                None => b.route.with(HistorySource::current) == HistorySource::Cloud,
            })
    }

    pub(in crate::features::feed) fn enter(self, b: Browser) {
        if !self.can_manage(b) || b.count.get_untracked() == 0 {
            return;
        }
        self.selected.set(BTreeSet::new());
        self.selecting.set(true);
    }

    pub(in crate::features::feed) fn finish(self) -> bool {
        let selecting = self.selecting.get_untracked();
        self.selecting.set(false);
        self.selected.set(BTreeSet::new());
        selecting
    }

    pub(in crate::features::feed) fn load_status(self, b: Browser) {
        if !b.shell.caps.secure_storage {
            return;
        }
        let epoch = b.shell.identity_epoch.get_untracked();
        b.shell.load(
            self.status_task,
            Priority::Background,
            nsh_client::history::cloud_paused,
            move |result| {
                if b.shell.identity_epoch.try_get() != Some(epoch) {
                    return;
                }
                match result {
                    Ok((uid, paused)) => {
                        self.account.replace(Some(uid));
                        self.paused.set(Some(paused));
                    }
                    Err(RequestError::SignIn(_)) => {
                        self.account.replace(None);
                        self.paused.set(None);
                    }
                    Err(_) => {}
                }
            },
        );
    }

    pub(in crate::features::feed) fn toggle_paused(self, b: Browser) {
        if self.toggling.get_untracked() || !b.shell.caps.secure_storage {
            return;
        }
        let next = !self.paused.get_untracked().unwrap_or(false);
        let expected = self
            .account
            .get()
            .or_else(|| match b.history.identity.get() {
                Some(app_core::accounts::Identity::Saved(uid)) => Some(uid),
                _ => None,
            });
        let Some(uid) = expected else {
            b.sheet.set(Some(Sheet::AccountFor(
                app_core::accounts::Purpose::History,
            )));
            return;
        };
        self.toggling.set(true);
        let client = b.shell.client.get();
        let epoch = b.shell.identity_epoch.get_untracked();
        b.shell.owner.run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| nsh_client::history::set_cloud_paused(app, uid, next))
                    .await;
                if b.shell.identity_epoch.try_get() != Some(epoch) {
                    return;
                }
                self.toggling.set(false);
                match result {
                    Ok(paused) => {
                        self.account.replace(Some(uid));
                        self.paused.set(Some(paused));
                        b.notify(if paused {
                            "已暂停平台观看记录"
                        } else {
                            "已恢复平台观看记录"
                        });
                    }
                    Err(RequestError::SignIn(_)) => b.sheet.set(Some(Sheet::AccountFor(
                        app_core::accounts::Purpose::History,
                    ))),
                    Err(error) => b.notify(describe(&error)),
                }
            });
        });
    }

    pub(in crate::features::feed) fn toggle(self, b: Browser, index: usize) -> bool {
        if !self.selecting.get_untracked() {
            return false;
        }
        history::toggle(b, index, self.selected);
        true
    }

    pub(in crate::features::feed) fn delete_single(self, b: Browser, key: HistoryKey) {
        if !self.can_manage(b) {
            b.notify("观看记录尚未完整加载，请刷新后重试");
            return;
        }
        self.selected.set(BTreeSet::from([key]));
        b.sheet.set(Some(Sheet::CloudHistoryConfirm(false)));
    }

    pub(in crate::features::feed) fn batch(self, b: Browser) -> View {
        let enabled = move || self.can_manage(b) && self.selected.with(|s| !s.is_empty());
        view()
            .test_id("cloud-history-batch-bar")
            .flex_row()
            .items_center()
            .gap(px(tokens::space::XS))
            .px(px(tokens::space::SM))
            .h(px(46.))
            .when(!b.shell.policy_untracked().is_phone(), |v| {
                v.bg(tokens::CHROME)
            })
            .child(history::presets(b, "cloud-history", self.selected))
            .child(view().flex_1())
            .child(
                crate::kit::controls::pill_button(
                    b.shell.ui_ctx,
                    None,
                    move || {
                        ui_nsh_widgets::library_list::batch_caption(
                            self.selected.with(BTreeSet::len),
                            "删除",
                        )
                    },
                    || false,
                    || false,
                    move || {
                        b.shell.note_touch_input();
                        if enabled() {
                            b.sheet.set(Some(Sheet::CloudHistoryConfirm(false)));
                        }
                    },
                )
                .px(px(tokens::space::SM))
                .disabled(move || !enabled())
                .opacity(move || if enabled() { 1.0_f32 } else { 0.45_f32 })
                .test_id("cloud-history-delete-selected"),
            )
            .child(
                crate::kit::controls::pill_button(
                    b.shell.ui_ctx,
                    None,
                    "完成",
                    || false,
                    || false,
                    move || {
                        b.shell.note_touch_input();
                        self.finish();
                    },
                )
                .px(px(tokens::space::SM))
                .test_id("cloud-history-done"),
            )
    }

    pub(in crate::features::feed) fn mark(
        self,
        b: Browser,
        index: impl Fn() -> usize + Copy + 'static,
    ) -> View {
        history::mark(b, "cloud-history", index, self.selected)
    }

    pub(in crate::features::feed) fn paused_badge(self) -> View {
        view()
            .test_id("cloud-history-paused-badge")
            .px(px(7.))
            .py(px(2.))
            .rounded(px(tokens::radius::SM))
            .bg(tokens::status::WARNING_TINT)
            .child(
                text("平台记录已暂停")
                    .text_size(px(12.))
                    .text_color(tokens::status::WARNING)
                    .number_of_lines(1),
            )
    }

    pub(in crate::features::feed) fn phone_strip(self, b: Browser) -> View {
        view()
            .flex_none()
            .when(!b.shell.policy_untracked().is_phone(), |v| {
                v.bg(tokens::CHROME)
            })
            .child(
                when(self.selecting, move || self.batch(b))
                    .otherwise(move || large_screen::filters_bar(b)),
            )
    }

    pub(in crate::features::feed) fn confirm_sheet(self, b: Browser, clear_all: bool) -> View {
        let confirm_action = signal(false);
        let busy = signal(false);
        let epoch = b.shell.identity_epoch.get_untracked();
        let identity = b.history.identity.get();
        let route = stored(b.route.get_untracked());
        let revision = b.revision.get_untracked();
        let selected = self.selected.get_untracked();
        let count = selected.len();
        let keys: Vec<_> = history::keys(b)
            .into_iter()
            .filter(|k| selected.contains(k))
            .collect();
        let source = route.with(|r| HistorySource::current(r));
        let plan = if untracked(|| self.can_manage(b)) && (clear_all || keys.len() == count) {
            Deletion::resolve(source, clear_all, &keys, |keys| {
                b.rows
                    .with(|rows| rows.history.as_ref()?.deletion_keys(keys))
            })
        } else {
            None
        };
        let (title, detail, action) = plan.as_ref().map_or_else(
            || {
                (
                    "暂时无法删除观看记录".into(),
                    "记录来源已变化或尚未完整加载，请刷新后重新选择。".into(),
                    "关闭",
                )
            },
            |plan| plan.prompt(count),
        );
        let destructive = plan.is_some();
        let plan = stored(plan);
        let owner = Owner::current();
        let respond = move |yes: bool| {
            if busy.get_untracked() {
                return;
            }
            if !yes || !destructive {
                if !self.selecting.get_untracked() {
                    self.selected.set(BTreeSet::new());
                }
                b.sheet.set(None);
                return;
            }
            if b.shell.identity_epoch.get_untracked() != epoch
                || identity != b.history.identity.get()
                || b.route.get_untracked() != route.get()
                || revision != b.revision.get_untracked()
                || !self.can_manage(b)
            {
                b.sheet.set(None);
                b.notify("观看记录已变更，请重新选择");
                return;
            }
            let Some(Identity::Saved(uid)) = identity else {
                b.sheet.set(Some(Sheet::AccountFor(Purpose::History)));
                return;
            };
            let Some(deletion) = plan.get() else { return };
            busy.set(true);
            let client = b.shell.client.get();
            let target = route.get();
            b.shell.owner.run(|| {
                spawn(async move {
                    let result = client
                        .write(move |app| match deletion {
                            Deletion::ClearCloud => nsh_client::history::clear_cloud(app, uid)
                                .map(|()| DeleteOutcome::Complete),
                            Deletion::Selected(keys) => nsh_client::history::delete_selected(
                                app,
                                Identity::Saved(uid),
                                &keys,
                            ),
                        })
                        .await;
                    if b.shell.identity_epoch.try_get() != Some(epoch) {
                        return;
                    }
                    if result.is_ok() {
                        b.invalidate_history_views();
                    }
                    if !owner.is_live() || b.route.get_untracked() != target {
                        return;
                    }
                    b.sheet.set(None);
                    match result {
                        Ok(outcome) => {
                            self.finish();
                            b.reset_grid();
                            b.fetch(Load::Refresh);
                            match outcome {
                                DeleteOutcome::CloudOnly => {
                                    b.notify("云端记录已删除，本机记录删除失败，请在本机历史中重试")
                                }
                                DeleteOutcome::Complete if clear_all => b.notify("已清空云端历史"),
                                DeleteOutcome::Complete => {
                                    b.notify(format!("已删除 {count} 条观看记录"))
                                }
                            }
                        }
                        Err(RequestError::SignIn(_)) => {
                            b.sheet.set(Some(Sheet::AccountFor(Purpose::History)))
                        }
                        Err(error) => b.notify(format!("删除观看记录失败，{}", describe(&error))),
                    }
                });
            });
        };
        on_back_press(move || {
            respond(false);
            true
        });
        crate::host::on_event(crate::host::KEY, move |e| {
            if let Some(key) = e.as_str() {
                confirmation_key(key, confirm_action, respond);
            }
        });
        confirmation_dialog(
            b.shell,
            title,
            Some(detail.into()),
            action,
            destructive,
            confirm_action,
            move || !busy.get(),
            respond,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(business: &str, id: u64) -> HistoryKey {
        HistoryKey {
            business: business.into(),
            kid: NonZeroU64::new(id).unwrap(),
        }
    }

    #[test]
    fn merged_history_deletion_preserves_source_keys_and_counts_visible_rows() {
        let visible = vec![key("archive", 101)];
        let plan = Deletion::resolve(HistorySource::All, false, &visible, |selected| {
            assert_eq!(selected, visible);
            Some(HistoryKeys {
                local: vec![key("local", 7), key("local", 8)],
                cloud: vec![key("archive", 101)],
            })
        })
        .unwrap();
        let (title, detail, _) = plan.prompt(visible.len());
        assert_eq!(title, "删除所选 1 条观看记录？");
        assert!(detail.contains("本机记录 2 条、云端记录 1 条"));
        let Deletion::Selected(keys) = plan else {
            panic!()
        };
        assert_eq!(keys.local, [key("local", 7), key("local", 8)]);
        assert_eq!(keys.cloud, visible);
    }

    #[test]
    fn cloud_history_clear_is_exclusive_and_missing_merged_mappings_never_fall_back() {
        let selected = [key("local", 3)];
        assert!(matches!(
            Deletion::resolve(HistorySource::Cloud, true, &[], |_| None),
            Some(Deletion::ClearCloud)
        ));
        for source in [HistorySource::All, HistorySource::Local] {
            assert!(Deletion::resolve(source, true, &[], |_| None).is_none());
            assert!(Deletion::resolve(source, false, &selected, |_| None).is_none());
        }
        assert!(
            Deletion::resolve(HistorySource::All, false, &selected, |_| Some(
                HistoryKeys::default()
            ))
            .is_none()
        );
        assert!(Deletion::resolve(HistorySource::Cloud, false, &[], |_| None).is_none());
    }
}
