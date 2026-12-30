use super::*;
use ui_model::format::format_bytes;
use ui_nsh_widgets::downloads::{self, Phase, QueueAction, RowAction, TaskRow, Transfer};

pub(super) fn phase(state: &State) -> Phase {
    match state {
        State::Complete => Phase::Complete,
        State::Downloading => Phase::Downloading,
        State::Queued => Phase::Queued,
        State::Paused => Phase::Paused,
        State::Failed(_) => Phase::Failed,
        State::Removing => Phase::Removing,
        State::DeleteFailed(_) => Phase::DeleteFailed,
    }
}

pub(super) fn transfer(row: &Row, remember: bool, waiting_for_wifi: bool) -> Transfer {
    Transfer {
        phase: phase(&row.state),
        bytes: row.progress.bytes,
        total: row.progress.total,
        speed: None,
        playback: remember.then_some((row.position_ms, row.duration_ms)),
        waiting_for_wifi,
    }
}

#[cfg(test)]
pub(super) fn fraction(row: &Row, remember: bool) -> f32 {
    transfer(row, remember, false).fraction()
}

impl Manager {
    pub(super) fn summary(self) -> View {
        let running = move || {
            self.rows.with(|rows| {
                rows.iter()
                    .any(|row| matches!(row.state, State::Queued | State::Downloading))
            })
        };
        let notice = move || {
            if self.waiting_for_wifi.get() {
                Some("仅 Wi-Fi 下载已开启，等待 Wi-Fi 连接")
            } else if running() && self.shell.caps.background_download {
                Some("支持后台继续下载")
            } else if running() {
                Some("离开应用会暂停下载")
            } else {
                None
            }
        };
        downloads::summary(
            self.shell.ui_ctx,
            move || {
                self.rows.with(|rows| {
                    let complete = rows
                        .iter()
                        .filter(|row| row.state == State::Complete)
                        .count();
                    let bytes = rows
                        .iter()
                        .fold(0u64, |sum, row| sum.saturating_add(row.progress.bytes));
                    if self.shell.family == UiFamily::LargeScreen {
                        format_bytes(bytes)
                    } else {
                        format!("已完成 {complete}/{} · {}", rows.len(), format_bytes(bytes))
                    }
                })
            },
            notice,
            move |action| {
                if self.filtered() || self.shell.family == UiFamily::LargeScreen {
                    return false;
                }
                match action {
                    QueueAction::Pause => running(),
                    QueueAction::Resume => self
                        .rows
                        .with(|rows| rows.iter().any(|r| r.state == State::Paused)),
                    QueueAction::ClearCompleted => self
                        .rows
                        .with(|rows| rows.iter().any(|r| r.state == State::Complete)),
                }
            },
            move |action| {
                self.shell.note_touch_input();
                if !self.work.get_untracked().is_busy() {
                    self.queue_action(action);
                }
            },
        )
    }

    pub(super) fn queue_action(self, action: QueueAction) {
        let confirmation = match action {
            QueueAction::Pause => return self.operate(Operation::SetPaused(true)),
            QueueAction::Resume => return self.operate(Operation::SetPaused(false)),
            QueueAction::ClearCompleted => {
                let keys: Vec<_> = self.rows.with_untracked(|rows| {
                    rows.iter()
                        .filter(|r| r.state == State::Complete)
                        .map(|r| r.key.clone())
                        .collect()
                });
                if keys.is_empty() {
                    return;
                }
                Confirmation::ClearCompleted(keys)
            }
        };
        self.confirm_action.set(false);
        self.modal.set(ManagerModal::Confirm(confirmation));
    }

    pub(super) fn batch_bar(self) -> View {
        let ctx = self.shell.ui_ctx;
        let has_selected = move || self.selected.with(|s| !s.is_empty());
        let has_complete = move || !self.selected_complete_keys(false).is_empty();
        let has_complete_video = move || !self.selected_complete_keys(true).is_empty();
        let busy = move || self.work.get().is_busy();
        view()
            .test_id("downloads-batch-bar")
            .flex_none()
            .px(px(tokens::space::MD))
            .py(px(tokens::space::SM))
            .gap(px(tokens::space::XS))
            .bg(tokens::CHROME)
            .border_b_1()
            .border_color(tokens::hairline)
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::SM))
                    .child(
                        button(
                            ctx,
                            None,
                            move || {
                                if self.all_selected() {
                                    "取消全选"
                                } else {
                                    "全选"
                                }
                            },
                            ButtonVariant::Subtle,
                            || false,
                            || false,
                            move || !busy(),
                            move || {
                                self.shell.note_touch_input();
                                self.toggle_select_all();
                            },
                        )
                        .test_id("downloads-select-all"),
                    )
                    .child(
                        text(move || format!("已选 {} 项", self.selected.with(HashSet::len)))
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                            .text_color(tokens::MUTED)
                            .flex_1(),
                    )
                    .child(
                        button(
                            ctx,
                            None,
                            "完成",
                            ButtonVariant::Subtle,
                            || false,
                            || false,
                            move || !busy(),
                            move || {
                                self.shell.note_touch_input();
                                self.exit_select();
                            },
                        )
                        .test_id("downloads-select-done"),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(tokens::space::XS))
                    .child(
                        button(
                            ctx,
                            None,
                            "批量更新弹幕",
                            ButtonVariant::Subtle,
                            || false,
                            || false,
                            move || !busy() && has_complete(),
                            move || {
                                self.shell.note_touch_input();
                                let keys = self.selected_complete_keys(false);
                                self.batch_update(keys, UpdateKind::Danmaku);
                            },
                        )
                        .test_id("downloads-batch-danmaku"),
                    )
                    .child(
                        button(
                            ctx,
                            None,
                            "批量更新字幕与分段",
                            ButtonVariant::Subtle,
                            || false,
                            || false,
                            move || !busy() && has_complete_video(),
                            move || {
                                self.shell.note_touch_input();
                                let keys = self.selected_complete_keys(true);
                                self.batch_update(keys, UpdateKind::PlayInfo);
                            },
                        )
                        .test_id("downloads-batch-play-info"),
                    )
                    .child(
                        button(
                            ctx,
                            None,
                            "更多更新",
                            ButtonVariant::Subtle,
                            || false,
                            || false,
                            move || !busy() && has_complete(),
                            move || {
                                self.shell.note_touch_input();
                                self.offer_batch_updates();
                            },
                        )
                        .test_id("downloads-batch-more-update"),
                    )
                    .child(
                        button(
                            ctx,
                            None,
                            "批量删除",
                            ButtonVariant::Destructive,
                            || false,
                            || false,
                            move || !busy() && has_selected(),
                            move || {
                                self.shell.note_touch_input();
                                self.confirm_batch_delete();
                            },
                        )
                        .test_id("downloads-batch-delete"),
                    ),
            )
    }

    pub(super) fn list(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        downloads::tasks(
            ctx,
            self.list,
            move || self.rows.with(Vec::len),
            move |index| {
                self.rows
                    .with(|rows| rows.get(index).map(|row| row.key.clone()))
            },
            move |at| {
                let key = move || {
                    self.rows
                        .with(|rows| rows.get(at.index()).map(|row| row.key.clone()))
                };
                let data = computed(move || {
                    self.rows.with(|rows| {
                        let Some(row) = rows.get(at.index()) else {
                            return TaskRow::default();
                        };
                        let mut badges = Vec::new();
                        if row.order.1 > 1 {
                            badges.push(format!("P{}", row.order.1));
                        }
                        if row.key.kind == app_core::offline::Kind::Audio {
                            badges.push("音频".into());
                        }
                        if let Some(q) = row.quality {
                            badges.push(q.label().into());
                        }
                        let mut transfer = transfer(
                            row,
                            self.shell.preferences.with(|prefs| prefs.remember()),
                            self.waiting_for_wifi.get(),
                        );
                        transfer.speed = self
                            .speed
                            .with(|s| s.as_ref().filter(|(k, _)| k == &row.key).map(|(_, v)| *v));
                        TaskRow {
                            title: row.title.clone(),
                            badges,
                            transfer,
                            duration: if row.duration_ms >= 1000 {
                                clock(row.duration_ms / 1000)
                            } else {
                                String::new()
                            },
                            cover: row.cover.as_ref().map(|c| c.uri().to_owned()),
                            selected: self
                                .selecting
                                .get()
                                .then(|| self.selected.with(|s| s.contains(&row.key))),
                        }
                    })
                });
                downloads::task_row(
                    ctx,
                    at,
                    data,
                    move || self.rail.content_width(ctx.get()),
                    format_bytes,
                    move |delete| key().is_some_and(|k| self.focused(&Focus::Row(k, delete))),
                    move |action| {
                        let Some(key) = key() else {
                            return;
                        };
                        self.shell.note_touch_input();
                        match action {
                            RowAction::Primary => self.primary(key),
                            RowAction::Delete => self.confirm(key),
                            RowAction::Menu => self.offer(Some(key)),
                        }
                    },
                )
            },
            move || self.shell.note_touch_input(),
        )
    }
}
