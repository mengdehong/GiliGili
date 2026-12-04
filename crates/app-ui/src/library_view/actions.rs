use media_core::playlist::{Order, Playlist};
use std::{collections::BTreeSet, num::NonZeroU64};

use app_core::{
    Application, RequestError,
    favorites::Folder,
    list::{HistoryKey, List, ListItem, ListKey, Progress, WatchLaterCleanup, WatchLaterTransfer},
};
use gpui_kit::{Context, PromptLevel, Task, Window, component::WindowExt};

use crate::{account_view::AccountChanges, ui::Load};

use super::{LibraryAccount, LibraryEvent, LibraryList, LibraryView};

#[derive(Default)]
pub(super) struct Actions {
    work: Option<Task<()>>,
    status_request: Option<Task<()>>,
    pub(super) history_status: Option<Load<bool>>,
    pub(super) notice: Option<String>,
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

pub(super) enum Change {
    RemoveLater(Vec<NonZeroU64>),
    ClearLater(WatchLaterCleanup),
    TransferLater(Vec<NonZeroU64>, Folder, WatchLaterTransfer),
    RemoveHistory(Vec<HistoryKey>),
    ClearHistory,
    PauseHistory(bool),
}

impl Change {
    fn confirm(&self) -> Option<(String, &'static str)> {
        let (title, action) = match self {
            Self::RemoveLater(aids) => (format!("从稍后再看删除 {} 项？", aids.len()), "删除"),
            Self::ClearLater(cleanup) => {
                let title = match cleanup {
                    WatchLaterCleanup::Invalid => "清空稍后再看中的失效视频？",
                    WatchLaterCleanup::Completed => "清空稍后再看中已看完的视频？",
                    WatchLaterCleanup::All => "清空整个稍后再看列表？",
                };
                (title.into(), "清空")
            }
            Self::TransferLater(aids, folder, WatchLaterTransfer::Move) => (
                format!("将 {} 项移动到「{}」？", aids.len(), folder.title),
                "移动",
            ),
            Self::RemoveHistory(keys) => (format!("删除 {} 条观看记录？", keys.len()), "删除"),
            Self::ClearHistory => ("清空账号的全部观看记录？".into(), "清空"),
            Self::PauseHistory(_) | Self::TransferLater(_, _, WatchLaterTransfer::Copy) => {
                return None;
            }
        };
        Some((title, action))
    }

    fn submit(&self, api: &Application, account: &LibraryAccount) -> Result<(), RequestError> {
        let cookie = &account.cookie;
        let csrf = account.csrf.as_deref().ok_or_else(|| {
            RequestError::Unavailable("当前登录缺少操作凭据，请重新登录。".into())
        })?;
        match self {
            Self::RemoveLater(aids) => api.library().delete_watch_later(cookie, csrf, aids),
            Self::ClearLater(cleanup) => api.library().clear_watch_later(cookie, csrf, *cleanup),
            Self::TransferLater(aids, folder, operation) => api.library().transfer_watch_later(
                cookie,
                csrf,
                aids,
                folder.id,
                *operation,
                account.uid,
            ),
            Self::RemoveHistory(keys) => api.library().delete_history(cookie, csrf, keys),
            Self::ClearHistory => api.library().clear_history(cookie, csrf),
            Self::PauseHistory(paused) => api.library().set_history_paused(cookie, csrf, *paused),
        }
    }

    fn receipt(&self) -> Option<String> {
        let receipt = match self {
            Self::RemoveLater(aids) if aids.len() > 1 => {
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
            Self::RemoveHistory(keys) if keys.len() > 1 => {
                format!("已删除 {} 条观看记录", keys.len())
            }
            Self::ClearHistory => "已清空观看记录".into(),
            _ => return None,
        };
        Some(receipt)
    }
}

impl LibraryView {
    fn action_account(&mut self, cx: &mut Context<Self>) -> Option<LibraryAccount> {
        if self.account_revision != AccountChanges::revision(cx, self.list.purpose()) {
            self.refresh_account(cx);
            return None;
        }
        if self.actions.working() {
            return None;
        }
        self.account.clone()
    }

    fn run_action<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        request: impl FnOnce(Application) -> Result<T, RequestError> + Send + 'static,
        complete: impl FnOnce(&mut Self, Result<T, RequestError>, &mut Window, &mut Context<Self>)
        + 'static,
    ) {
        let api = crate::application(cx);
        let revision = self.account_revision;
        self.actions.notice = None;
        self.actions.work = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { request(api) })
                .await;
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

    pub(super) fn ensure_history_status(
        &mut self,
        account: &LibraryAccount,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.list, LibraryList::History) || self.actions.history_status.is_some() {
            return;
        }
        let api = crate::application(cx);
        let cookie = account.cookie.clone();
        let revision = self.account_revision;
        self.actions.history_status = Some(Load::Loading);
        self.actions.status_request = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api.library().history_paused(&cookie) })
                .await;
            let _ = view.update(cx, |view, cx| {
                if revision == AccountChanges::revision(cx, view.list.purpose()) {
                    view.actions.status_request = None;
                    view.actions.history_status = Some(result.into());
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn refresh_history_status(&mut self, cx: &mut Context<Self>) {
        if let Some(account) = self.action_account(cx) {
            self.actions.status_request.take();
            self.actions.history_status = None;
            self.ensure_history_status(&account, cx);
        }
    }

    pub(super) fn toggle_selected(&mut self, key: &ListKey, cx: &mut Context<Self>) {
        if self.action_account(cx).is_none() {
            return;
        }
        let Some(selection) = &mut self.selection else {
            return;
        };
        if !selection.remove(key) {
            selection.insert(key.clone());
        }
        self.actions.transfer = None;
        cx.notify();
    }

    pub(super) fn toggle_selection_mode(&mut self, cx: &mut Context<Self>) {
        if self.action_account(cx).is_some() {
            self.selection = self.selection.is_none().then(BTreeSet::new);
            self.actions.transfer = None;
            cx.notify();
        }
    }

    pub(super) fn select_loaded(&mut self, cx: &mut Context<Self>) {
        if self.action_account(cx).is_none() {
            return;
        }
        let keys = self.loaded_keys().cloned().collect::<BTreeSet<_>>();
        if let Some(selection) = &mut self.selection {
            if keys.is_subset(selection) {
                selection.clear();
            } else {
                *selection = keys;
            }
            self.actions.transfer = None;
            cx.notify();
        }
    }

    pub(super) fn loaded_keys(&self) -> impl Iterator<Item = &ListKey> {
        self.entries()
            .into_iter()
            .flat_map(|entries| entries.items.iter().filter_map(|item| item.key.as_ref()))
    }

    pub(super) fn completed_history(&self) -> impl Iterator<Item = &HistoryKey> {
        self.entries().into_iter().flat_map(|entries| {
            entries
                .items
                .iter()
                .filter_map(|item| match (&item.key, item.progress) {
                    (Some(ListKey::History(key)), Some(Progress::Completed)) => Some(key),
                    _ => None,
                })
        })
    }

    fn selected_aids(&self) -> Vec<NonZeroU64> {
        self.selection
            .iter()
            .flatten()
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
                    .flatten()
                    .filter_map(|key| match key {
                        ListKey::History(key) => Some(key.clone()),
                        ListKey::WatchLater(_) => None,
                    })
                    .collect(),
            ),
        };
        self.change(change, window, cx);
    }

    pub(super) fn delete_completed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change(
            Change::RemoveHistory(self.completed_history().cloned().collect()),
            window,
            cx,
        );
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
        if self.selection.as_ref().is_none_or(BTreeSet::is_empty) {
            return;
        }
        self.actions.transfer = None;
        self.run_action(
            window,
            cx,
            move |api| {
                api.favorites()
                    .favorite_folders(account.uid, &account.cookie)
            },
            move |view, result, _, _| match result {
                Ok(folders) if folders.is_empty() => {
                    view.actions.notice = Some("当前账号没有收藏夹".into())
                }
                Ok(folders) => view.actions.transfer = Some(TransferFolders { operation, folders }),
                Err(error) => view.actions.notice = Some(format!("无法加载收藏夹。{error}")),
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
        self.change(
            Change::TransferLater(self.selected_aids(), folder, operation),
            window,
            cx,
        );
    }

    pub(super) fn change(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.action_account(cx) else {
            return;
        };
        match &change {
            Change::RemoveLater(aids) | Change::TransferLater(aids, _, _) if aids.is_empty() => {
                return;
            }
            Change::RemoveHistory(keys) if keys.is_empty() => return,
            _ => {}
        }
        let Some((title, action)) = change.confirm() else {
            self.submit_change(change, account, window, cx);
            return;
        };
        let revision = self.account_revision;
        let answer = window.prompt(PromptLevel::Warning, &title, None, &[action, "取消"], cx);
        self.actions.work = Some(cx.spawn_in(window, async move |view, cx| {
            let confirmed = answer.await.ok() == Some(0);
            let _ = view.update_in(cx, |view, window, cx| {
                if revision != AccountChanges::revision(cx, view.list.purpose()) {
                    view.refresh_account(cx);
                    return;
                }
                view.actions.work = None;
                if confirmed {
                    view.submit_change(change, account, window, cx);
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
        let update_status = matches!(change, Change::PauseHistory(_));
        self.run_action(
            window,
            cx,
            move |api| {
                change.submit(&api, &account)?;
                Ok(change)
            },
            move |view, result, window, cx| {
                match result {
                    Ok(change) => {
                        if let Some(receipt) = change.receipt() {
                            window.push_notification(receipt, cx);
                        }
                        match change {
                            Change::TransferLater(_, _, WatchLaterTransfer::Copy) => {
                                if let Some(selection) = &mut view.selection {
                                    selection.clear();
                                }
                                view.actions.transfer = None;
                            }
                            Change::RemoveLater(aids)
                            | Change::TransferLater(aids, _, WatchLaterTransfer::Move) => {
                                view.first_page(&aids, cx);
                            }
                            Change::PauseHistory(_) => {}
                            _ => view.first_page(&[], cx),
                        }
                    }
                    Err(error) => view.actions.notice = Some(format!("操作失败。{error}")),
                }
                if update_status {
                    view.refresh_history_status(cx);
                }
            },
        );
    }

    pub(super) fn play_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.action_account(cx) else {
            return;
        };
        let query = self.watch_later;
        let keyword = self.keyword.clone();
        self.run_action(
            window,
            cx,
            move |api| {
                let mut episodes = Vec::new();
                let mut cursor = None;
                loop {
                    let page = api.library().content_list(
                        List::WatchLater(query),
                        &keyword,
                        cursor.as_ref(),
                        &account.cookie,
                    )?;
                    episodes.extend(
                        page.items
                            .into_iter()
                            .filter_map(ListItem::into_queued_episode),
                    );
                    let Some(next) = page.next else {
                        break;
                    };
                    cursor = Some(next);
                }
                Playlist::new(episodes, 0, Order::Forward).ok_or_else(|| {
                    RequestError::Unavailable("当前列表没有可加入播放队列的普通视频。".into())
                })
            },
            |view, result, _, cx| match result {
                Ok(playlist) => cx.emit(LibraryEvent::Playlist(playlist)),
                Err(error) => view.actions.notice = Some(error.to_string()),
            },
        );
    }

    pub(super) fn open_item(&mut self, action: LibraryEvent, cx: &mut Context<Self>) {
        if self.action_account(cx).is_some() {
            cx.emit(action);
        }
    }
}
