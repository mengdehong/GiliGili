use std::{future::Future, num::NonZeroU64};

use app_core::{
    Application, RequestError,
    accounts::Identity,
    favorites::Folder,
    links::LinkTarget,
    list::{
        HistoryKey, HistoryKeys, ListAction, ListKey, Progress, WatchLaterQueue, WatchLaterCleanup,
        WatchLaterTransfer,
    },
};
use gpui_kit::{Context, SharedString, Task, Window, component::WindowExt};

use ui_core::{
    accounts::AccountChanges,
    feed::WatchLater,
    playback::{EpisodePage, ListOrigin, ListPlayback},
    watch_sync,
};
use ui_kit::ui::{ConfirmAction, confirm};

use super::{Append, LibraryAccount, LibraryEvent, LibraryList, LibraryView, Selection, SelectionPreset};

#[derive(Default)]
pub(super) struct Actions {
    work: Option<Task<()>>,
    pub(super) transfer: Option<TransferFolders>,
}

impl Actions {
    pub(super) fn working(&self) -> bool {
        self.work.is_some()
    }
}

pub(super) struct TransferFolders {
    pub(super) operation: WatchLaterTransfer,
    pub(super) folders: Vec<Folder>,
}

#[derive(Clone)]
pub(super) enum Change {
    RemoveLater(Vec<NonZeroU64>),
    ClearLater(WatchLaterCleanup),
    TransferLater(Vec<NonZeroU64>, Folder, WatchLaterTransfer),
    RemoveHistory(Vec<HistoryKey>),
    RemoveMerged(usize, HistoryKeys),
    ClearHistory,
}

impl Change {
    fn confirm(&self, local: Option<Identity>) -> Option<(String, Option<SharedString>, ConfirmAction)> {
        let (title, detail, action) = match self {
            Self::RemoveLater(aids) => (
                format!("从稍后再看删除 {} 项？", aids.len()),
                None,
                ConfirmAction::Danger("删除"),
            ),
            Self::ClearLater(cleanup) => {
                let title = match cleanup {
                    WatchLaterCleanup::Invalid => "清空稍后再看中的失效视频？",
                    WatchLaterCleanup::Completed => "清空稍后再看中已看完的视频？",
                    WatchLaterCleanup::All => "清空整个稍后再看列表？",
                };
                (
                    title.into(),
                    Some("范围是整个稍后再看列表，包括未加载和被筛选隐藏的视频。".into()),
                    ConfirmAction::Danger("清空"),
                )
            }
            Self::TransferLater(aids, folder, WatchLaterTransfer::Move) => (
                format!("将 {} 项移动到「{}」？", aids.len(), folder.title),
                Some("这些视频将从稍后再看移除。".into()),
                ConfirmAction::Primary("移动"),
            ),
            Self::RemoveMerged(count, keys) => (
                format!("删除所选的 {count} 条观看记录？"),
                Some(
                    format!(
                        "将删除已加载的本机记录 {} 条、云端记录 {} 条，以及对应的本机续播进度。",
                        keys.local.len(),
                        keys.cloud.len()
                    )
                    .into(),
                ),
                ConfirmAction::Danger("删除"),
            ),
            Self::RemoveHistory(_) | Self::ClearHistory => {
                let (scope, detail) = match local {
                    Some(Identity::Guest) => ("本机游客", "对应的续播进度也会删除。"),
                    Some(Identity::Saved(_)) => {
                        ("本机", "仅影响当前账号在本机的记录和续播进度，云端记录不受影响。")
                    }
                    None => ("云端", "将删除 B 站账号的记录，本机记录不受影响。"),
                };
                if let Self::RemoveHistory(keys) = self {
                    (
                        format!("删除 {} 条{scope}观看记录？", keys.len()),
                        Some(detail.into()),
                        ConfirmAction::Danger("删除"),
                    )
                } else {
                    (
                        format!("清空全部{scope}观看记录？"),
                        Some(format!("包括未加载和被筛选隐藏的记录。{detail}").into()),
                        ConfirmAction::Danger("清空"),
                    )
                }
            }
            Self::TransferLater(_, _, WatchLaterTransfer::Copy) => {
                return None;
            }
        };
        Some((title, detail, action))
    }

    fn submit(&self, api: &Application, account: &LibraryAccount) -> Result<(), RequestError> {
        let cookie = &account.cookie;
        let csrf = account
            .csrf
            .as_deref()
            .ok_or_else(|| RequestError::Unavailable("当前登录缺少操作凭据，请重新登录。".into()))?;
        match self {
            Self::RemoveLater(aids) => api.library().delete_watch_later(cookie, csrf, aids),
            Self::ClearLater(cleanup) => api.library().clear_watch_later(cookie, csrf, *cleanup),
            Self::TransferLater(aids, folder, operation) => {
                api.library().transfer_watch_later(
                    cookie,
                    csrf,
                    aids,
                    folder.id,
                    *operation,
                    account.uid,
                )?;
                api.invalidate_folders(account.uid, &[folder.id]);
                Ok(())
            }
            Self::RemoveHistory(keys) | Self::RemoveMerged(_, HistoryKeys { cloud: keys, .. }) => {
                api.library().delete_history(cookie, csrf, keys)
            }
            Self::ClearHistory => api.library().clear_history(cookie, csrf),
        }
    }

    fn receipt(&self) -> String {
        match self {
            Self::RemoveLater(aids) => {
                format!("已从稍后再看删除 {} 项", aids.len())
            }
            Self::ClearLater(cleanup) => match cleanup {
                WatchLaterCleanup::Invalid => "已清空稍后再看中的失效视频".into(),
                WatchLaterCleanup::Completed => "已清空稍后再看中已看完的视频".into(),
                WatchLaterCleanup::All => "已清空稍后再看".into(),
            },
            Self::TransferLater(aids, folder, operation) => {
                let action = match operation {
                    WatchLaterTransfer::Copy => "复制",
                    WatchLaterTransfer::Move => "移动",
                };
                format!("已{action} {} 项到「{}」", aids.len(), folder.title)
            }
            Self::RemoveHistory(keys) => {
                format!("已删除 {} 条观看记录", keys.len())
            }
            Self::RemoveMerged(count, _) => format!("已删除 {count} 条观看记录"),
            Self::ClearHistory => "已清空观看记录".into(),
        }
    }
}

impl LibraryView {
    fn can_act(&mut self, cx: &mut Context<Self>) -> bool {
        if self.account_revision != AccountChanges::revision(cx, self.list.purpose()) {
            self.refresh_account(cx);
            return false;
        }
        !self.actions.working()
    }

    fn action_account(&mut self, cx: &mut Context<Self>) -> Option<LibraryAccount> {
        if !self.can_act(cx) {
            return None;
        }
        self.account.clone()
    }

    fn run_action<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        request: impl FnOnce(Application) -> Result<T, RequestError> + Send + 'static,
        complete: impl FnOnce(&mut Self, Result<T, RequestError>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let api = ui_core::services::application(cx);
        let task = cx.background_executor().spawn(async move { request(api) });
        self.track_action(window, cx, task, complete);
    }

    fn track_action<T: 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        request: impl Future<Output = Result<T, RequestError>> + 'static,
        complete: impl FnOnce(&mut Self, Result<T, RequestError>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let revision = self.account_revision;
        self.actions.work = Some(cx.spawn_in(window, async move |view, cx| {
            let result = request.await;
            let _ = view.update_in(cx, |view, window, cx| {
                if revision != AccountChanges::revision(cx, view.list.purpose()) {
                    view.refresh_account(cx);
                    return;
                }
                view.actions.work = None;
                complete(view, result, window, cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn resume_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.action_account(cx) else {
            return;
        };
        if !matches!(watch_sync::history_paused(account.uid, cx), Some(Ok(true))) {
            return;
        }
        let request = watch_sync::set_history_paused(account.uid, false, cx);
        self.track_action(window, cx, request, |_, result, window, cx| {
            if let Err(error) = result {
                window.push_notification(format!("无法恢复 B 站观看记录。{error}"), cx);
            }
        });
    }

    pub(super) fn set_selected(&mut self, key: &ListKey, checked: bool, cx: &mut Context<Self>) {
        if !self.can_act(cx) {
            return;
        }
        let Some(selection) = &mut self.selection else {
            return;
        };
        selection.preset = None;
        if checked {
            selection.keys.insert(key.clone());
        } else {
            selection.keys.remove(key);
        }
        self.actions.transfer = None;
        cx.notify();
    }

    pub(super) fn set_selection_mode(&mut self, selecting: bool, cx: &mut Context<Self>) {
        if self.selection.is_some() != selecting
            && self.can_act(cx)
            && (!selecting || self.entries().is_some())
        {
            self.selection = selecting.then(Selection::default);
            self.actions.transfer = None;
            cx.notify();
        }
    }

    pub fn dismiss_management(&mut self, cx: &mut Context<Self>) -> bool {
        if self.selection.is_none() {
            return false;
        }
        self.set_selection_mode(false, cx);
        true
    }

    pub(super) fn toggle_selection(&mut self, preset: SelectionPreset, cx: &mut Context<Self>) {
        if !self.can_act(cx) {
            return;
        }
        let (Some(selection), Some(entries)) = (&self.selection, self.entries()) else {
            return;
        };
        let keys = preset.keys(entries);
        if keys.is_empty() {
            return;
        }
        self.selection = Some(if selection.active(entries) == Some(preset) {
            Selection::default()
        } else {
            Selection { keys: keys.clone(), preset: Some(preset) }
        });
        self.actions.transfer = None;
        cx.notify();
    }

    fn selected_aids(&self) -> Vec<NonZeroU64> {
        self.selection
            .iter()
            .flat_map(|selection| &selection.keys)
            .filter_map(|key| match key {
                ListKey::WatchLater(aid) => Some(*aid),
                ListKey::History(_) => None,
            })
            .collect()
    }

    pub(super) fn delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let change = match self.list {
            LibraryList::WatchLater => Change::RemoveLater(self.selected_aids()),
            LibraryList::History => Change::RemoveHistory(
                self.selection
                    .iter()
                    .flat_map(|selection| &selection.keys)
                    .filter_map(|key| match key {
                        ListKey::History(key) => Some(key.clone()),
                        ListKey::WatchLater(_) => None,
                    })
                    .collect(),
            ),
        };
        self.change(change, window, cx);
    }

    pub(super) fn choose_transfer(
        &mut self,
        operation: WatchLaterTransfer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self.action_account(cx) else {
            return;
        };
        if self
            .selection
            .as_ref()
            .is_none_or(|selection| selection.keys.is_empty())
        {
            return;
        }
        self.actions.transfer = None;
        self.run_action(
            window,
            cx,
            move |api| api.favorites().favorite_folders(account.uid, &account.cookie),
            move |view, result, window, cx| match result {
                Ok(folders) if folders.is_empty() => window.push_notification("当前账号没有收藏夹", cx),
                Ok(folders) => {
                    view.actions.transfer = Some(TransferFolders { operation, folders });
                    window.push_notification("已加载收藏夹，请再次点击选择目标", cx);
                }
                Err(error) => window.push_notification(format!("无法加载收藏夹。{error}"), cx),
            },
        );
    }

    pub(super) fn transfer_to(
        &mut self,
        folder: Folder,
        operation: WatchLaterTransfer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change(Change::TransferLater(self.selected_aids(), folder, operation), window, cx);
    }

    pub(super) fn change(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_act(cx) {
            return;
        }
        let Some(entries) = self.entries() else { return };
        if self.combined_history() && matches!(change, Change::ClearHistory) {
            return;
        }
        let mut local = self.local_history();
        let change = match (change, &entries.merged) {
            (Change::RemoveHistory(selected), Some(merged)) => {
                let Some(keys) = merged.deletion_keys(&selected) else {
                    return;
                };
                if keys.cloud.is_empty() {
                    let Some(account) = &self.account else { return };
                    local = Some(Identity::Saved(account.uid));
                    Change::RemoveHistory(keys.local)
                } else if keys.local.is_empty() {
                    Change::RemoveHistory(keys.cloud)
                } else {
                    Change::RemoveMerged(selected.len(), keys)
                }
            }
            (change, _) => change,
        };
        let account = match local {
            Some(_) if matches!(change, Change::ClearHistory | Change::RemoveHistory(_)) => None,
            Some(_) => return,
            None => self.account.clone(),
        };
        match &change {
            Change::RemoveLater(aids) | Change::TransferLater(aids, _, _) if aids.is_empty() => {
                return;
            }
            Change::RemoveHistory(keys) if keys.is_empty() => return,
            _ => {}
        }
        let Some((title, detail, action)) = change.confirm(local) else {
            if let Some(account) = account {
                self.submit_change(change, account, window, cx);
            }
            return;
        };
        let revision = self.account_revision;
        let answer = confirm(window, cx, title, detail, action);
        self.actions.work = Some(cx.spawn_in(window, async move |view, cx| {
            let confirmed = answer.recv().await == Ok(true);
            let _ = view.update_in(cx, |view, window, cx| {
                if revision != AccountChanges::revision(cx, view.list.purpose()) {
                    view.refresh_account(cx);
                    return;
                }
                view.actions.work = None;
                if confirmed {
                    if let Some(account) = account {
                        view.submit_change(change, account, window, cx);
                    } else if let Some(identity) = local {
                        let operation = change.clone();
                        let history_wait = ui_core::services::LocalHistory::pending_wait(cx);
                        view.run_action(
                            window,
                            cx,
                            move |api| {
                                history_wait();
                                let keys = match &operation {
                                    Change::RemoveHistory(keys) => Some(keys.as_slice()),
                                    Change::ClearHistory => None,
                                    _ => return Err(RequestError::Unavailable("不支持此操作".into())),
                                };
                                api.history()
                                    .map_err(RequestError::Unavailable)?
                                    .delete_local_history(identity, keys)
                                    .map_err(|_| RequestError::Unavailable("无法删除本机记录".into()))
                            },
                            move |view, result, window, cx| {
                                view.complete_change(change, result, window, cx)
                            },
                        );
                    }
                } else {
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn submit_change(
        &mut self,
        change: Change,
        account: LibraryAccount,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let operation = change.clone();
        let complete = move |view: &mut Self, result, window: &mut Window, cx: &mut Context<Self>| {
            view.complete_change(change, result, window, cx);
        };
        if matches!(self.list, LibraryList::History) {
            let history_wait = ui_core::services::LocalHistory::pending_wait(cx);
            let response = watch_sync::mutate_history(
                account.uid,
                false,
                move |api| {
                    operation.submit(&api, &account)?;
                    api.invalidate_history(account.uid);
                    if let Change::RemoveMerged(_, keys) = operation {
                        history_wait();
                        let removed = api.history().is_ok_and(|history| {
                            history
                                .delete_local_history(Identity::Saved(account.uid), Some(&keys.local))
                                .is_ok()
                        });
                        if !removed {
                            return Err(RequestError::Unavailable(
                                "云端记录已删除，本机记录删除失败。".into(),
                            ));
                        }
                    }
                    Ok(())
                },
                cx,
            );
            self.track_action(window, cx, response, complete);
        } else {
            self.run_action(
                window,
                cx,
                move |api| {
                    operation.submit(&api, &account)?;
                    api.invalidate_watch_later(account.uid);
                    Ok(())
                },
                complete,
            );
        }
    }

    fn complete_change(
        &mut self,
        change: Change,
        result: Result<(), RequestError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                window.push_notification(change.receipt(), cx);
                match change {
                    Change::TransferLater(_, _, WatchLaterTransfer::Copy) => {
                        if let Some(selection) = &mut self.selection {
                            *selection = Selection::default();
                        }
                        self.actions.transfer = None;
                    }
                    Change::RemoveLater(aids)
                    | Change::TransferLater(aids, _, WatchLaterTransfer::Move) => {
                        WatchLater::removed(&aids, cx);
                        self.first_page(&aids, cx);
                    }
                    Change::ClearLater(WatchLaterCleanup::All) => {
                        WatchLater::clear(cx);
                        self.first_page(&[], cx);
                    }
                    _ => self.first_page(&[], cx),
                }
            }
            Err(error) => {
                window.push_notification(format!("操作失败。{error}"), cx);
                if matches!(change, Change::RemoveMerged(..)) {
                    self.first_page(&[], cx);
                }
            }
        }
    }

    pub(super) fn play_list(&mut self, action: ListAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.action_account(cx) else {
            return;
        };
        let mut queue = WatchLaterQueue {
            query: self.watch_later,
            keyword: self.keyword.clone(),
            ..Default::default()
        };
        self.run_action(
            window,
            cx,
            move |api| {
                let mut episodes = queue.load_page(&api, &account.cookie)?;
                while queue.next.is_some() {
                    episodes.extend(queue.load_page(&api, &account.cookie)?);
                }
                Ok(episodes)
            },
            move |_, result, window, cx| match result {
                Ok(episodes) => match ListPlayback::new(ListOrigin::WatchLater, episodes, action, cx) {
                    Some(playback) => cx.emit(LibraryEvent::Playlist(playback)),
                    None => window.push_notification("当前列表没有可连续播放的普通视频。", cx),
                },
                Err(error) => window.push_notification(error.to_string(), cx),
            },
        );
    }

    pub(super) fn open_item(
        &mut self,
        target: &LinkTarget,
        progress: Option<Progress>,
        play_now: bool,
        cx: &mut Context<Self>,
    ) {
        if self.selection.is_some() || !self.can_act(cx) {
            return;
        }
        let Some(entries) = self.entries() else { return };
        if matches!(self.list, LibraryList::WatchLater)
            && let LinkTarget::Video(link) = target
            && let Some(mut playback) = entries.play_from(link)
        {
            if let Some(account) = &self.account
                && let Append::Ready(cursor)
                | Append::Loading { cursor, .. }
                | Append::Failed { cursor, .. } = &entries.next
            {
                let cookie = account.cookie.clone();
                let mut queue = WatchLaterQueue {
                    next: Some(cursor.clone()),
                    query: self.watch_later,
                    keyword: self.keyword.clone(),
                    excluded: entries.keys.clone(),
                };
                queue
                    .excluded
                    .extend(entries.removed.iter().copied().map(ListKey::WatchLater));
                playback = playback.with_pages(move |api| {
                    let entries = queue.load_page(api, &cookie)?;
                    Ok(EpisodePage { entries, has_more: queue.next.is_some() })
                });
            }
            cx.emit(LibraryEvent::Playlist(playback));
        } else {
            cx.emit(LibraryEvent::Open { target: target.clone(), progress, play_now });
        }
    }
}
