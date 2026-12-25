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

fn transfer(row: &Row, remember: bool) -> Transfer {
    Transfer {
        phase: phase(&row.state),
        bytes: row.progress.bytes,
        total: row.progress.total,
        speed: None,
        playback: remember.then_some((row.position_ms, row.duration_ms)),
    }
}

#[cfg(test)]
pub(super) fn fraction(row: &Row, remember: bool) -> f32 {
    transfer(row, remember).fraction()
}

impl Manager {
    pub(super) fn summary(self) -> View {
        let running = move || {
            self.rows.with(|rows| {
                rows.iter()
                    .any(|row| matches!(row.state, State::Queued | State::Downloading))
            })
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
            running,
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
                if !self.busy.get_untracked() {
                    self.queue_action(action);
                }
            },
        )
    }

    pub(super) fn queue_action(self, action: QueueAction) {
        let confirmation = match action {
            QueueAction::Pause => return self.operate(Operation::SetPaused(true)),
            QueueAction::Resume => Confirmation::Resume,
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
        self.confirmation.set(Some(confirmation));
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
                        let mut transfer =
                            transfer(row, self.shell.preferences.with(|prefs| prefs.remember()));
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
                            folder: false,
                            prioritize: false,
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
                            RowAction::Folder => {}
                        }
                    },
                )
            },
            move || self.shell.note_touch_input(),
        )
    }
}
