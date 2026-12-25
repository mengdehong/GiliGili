//! Snapshot the user's choices before displaying them. Completing another
//! transfer while a picker is open must not displace the selected episode.
use media_core::playlist::Order;
use mobile_client::playlist::LocalEntries;

use super::*;
use crate::picker::Choice;

#[derive(Clone, Copy)]
enum Action {
    Play(Order, bool),
    Pause,
    Resume,
    ClearPositions,
    ClearCompleted,
    ClearFilter,
    UpdateInfo,
    Refresh,
}

pub(super) struct Menu {
    queue: Option<LocalEntries>,
    selected: Option<Key>,
    actions: Vec<Action>,
}

impl Manager {
    pub(super) fn offer(self, selected: Option<Key>) {
        if self.work.get_untracked().is_busy() || !self.active.get_untracked() {
            return;
        }
        if let Some(key) = &selected {
            self.focus.set(Focus::Row(key.clone(), false));
        } else {
            self.focus.set(Focus::Actions);
        }
        let (queue, running, paused, has_progress) = self.rows.with_untracked(|rows| {
            (
                self.hidden_complete.with(|hidden| {
                    let extra: &[Row] = if selected.is_some() { hidden } else { &[] };
                    LocalEntries::capture(rows.iter().chain(extra), selected.as_ref())
                }),
                rows.iter()
                    .filter(|row| matches!(row.state, State::Queued | State::Downloading))
                    .count(),
                rows.iter().filter(|row| row.state == State::Paused).count(),
                rows.iter().any(|row| row.position_ms > 0),
            )
        });
        let mut actions = vec![];
        let mut choices = vec![];
        let mut push = |action, title: &str, note: String| {
            actions.push(action);
            choices.push(Choice::new(title, note, false));
        };
        let mut title = "离线管理".to_owned();
        let audio = selected
            .as_ref()
            .is_some_and(|k| k.kind == app_core::offline::Kind::Audio);
        if let Some(entries) = &queue {
            let group = if entries.anchor.is_some() {
                "同组"
            } else if self.filtered() {
                "搜索结果"
            } else {
                "已完成"
            };
            let note = if entries.truncated {
                "  ·  已截取"
            } else {
                ""
            };
            let unit = if audio {
                "段音频"
            } else if selected.is_some() {
                "条视频"
            } else {
                "项"
            };
            title = format!("{group}  ·  {} {unit}{note}", entries.count());
            if let Some(index) = entries.anchor
                && entries.count() > 1
            {
                push(
                    Action::Play(Order::Forward, true),
                    "从这里连播",
                    format!("第 {} 条", index + 1),
                );
            }
            let order = if entries.anchor.is_some() {
                "分集顺序"
            } else {
                "加入顺序"
            };
            push(
                Action::Play(Order::Forward, false),
                if entries.count() > 1 {
                    "顺序播放"
                } else {
                    "播放"
                },
                if entries.count() > 1 {
                    order.into()
                } else {
                    String::new()
                },
            );
            if entries.count() > 1 {
                push(
                    Action::Play(Order::Reverse, false),
                    "倒序播放",
                    String::new(),
                );
                push(
                    Action::Play(Order::Shuffle, entries.anchor.is_some()),
                    "随机连播",
                    "首条之后打乱".into(),
                );
            }
        }
        if selected.is_some() && queue.is_some() {
            if !audio {
                push(
                    Action::UpdateInfo,
                    "更新字幕和分段信息",
                    "仅此集 · 需要联网".into(),
                );
            }
        } else if self.filtered() {
            push(Action::ClearFilter, "清除搜索", "返回全部离线任务".into());
        } else {
            if running > 0 {
                push(Action::Pause, "全部暂停", format!("{running} 项"));
            }
            if paused > 0 {
                push(Action::Resume, "全部继续", format!("{paused} 项已暂停"));
            }
            if selected.is_none()
                && self
                    .rows
                    .with_untracked(|rows| rows.iter().any(|r| r.state == State::Complete))
            {
                push(
                    Action::ClearCompleted,
                    "清除已完成",
                    "删除已完成的媒体文件和离线进度".into(),
                );
            }
            if selected.is_none() && has_progress {
                push(
                    Action::ClearPositions,
                    "清空离线进度",
                    "此设备的全部离线内容".into(),
                );
            }
            if actions.is_empty() {
                actions.push(Action::Refresh);
                choices.push(Choice::new("刷新离线任务", "暂无已完成的内容", false));
            }
        }
        self.picker.set(title, choices, None);
        self.modal
            .set(ManagerModal::ActionMenu(Rc::new(RefCell::new(Some(
                Menu {
                    queue,
                    actions,
                    selected,
                },
            )))));
    }

    pub(super) fn dismiss(self) {
        if matches!(self.modal.get_untracked(), ManagerModal::ActionMenu(_)) {
            self.modal.set(ManagerModal::None);
        }
    }

    pub(super) fn choose(self, index: usize) {
        let ManagerModal::ActionMenu(slot) = self.modal.get_untracked() else {
            return;
        };
        self.modal.set(ManagerModal::None);
        let Some(menu) = slot.borrow_mut().take() else {
            return;
        };
        let Some(action) = menu.actions.get(index).copied() else {
            return;
        };
        match action {
            Action::Play(order, here) => {
                if let Some(queue) = menu.queue.and_then(|q| q.start(order, here)) {
                    self.nav.start_queue(queue);
                }
            }
            Action::Pause => self.queue_action(ui_nsh_widgets::downloads::QueueAction::Pause),
            Action::Resume => self.queue_action(ui_nsh_widgets::downloads::QueueAction::Resume),
            Action::ClearCompleted => {
                self.queue_action(ui_nsh_widgets::downloads::QueueAction::ClearCompleted)
            }
            Action::ClearPositions => {
                self.confirm_action.set(false);
                self.modal
                    .set(ManagerModal::Confirm(Confirmation::ClearPositions));
            }
            Action::UpdateInfo => {
                if let Some(key) = menu.selected {
                    self.update_info(key);
                }
            }
            Action::ClearFilter => self.filter_by(""),
            Action::Refresh => self.refresh(),
        }
    }
}
