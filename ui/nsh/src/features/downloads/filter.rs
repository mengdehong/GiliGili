use super::*;

#[derive(Clone, Copy)]
pub(super) struct Search {
    pub(super) draft: Signal<String>,
    pub(super) term: Signal<String>,
    previous: Stored<Option<Key>>,
    pending: Stored<bool>,
    pub(super) reveal: Task,
}

impl Search {
    pub(super) fn new() -> Self {
        Self {
            draft: signal(String::new()),
            term: signal(String::new()),
            previous: stored(None),
            pending: stored(false),
            reveal: Task::new(),
        }
    }
}

impl Manager {
    pub(super) fn title(self) -> String {
        self.filter.term.with(|term| {
            if term.is_empty() {
                if self.shell.family == UiFamily::LargeScreen {
                    "离线缓存".into()
                } else {
                    "离线下载".into()
                }
            } else {
                format!("搜索  ·  {term}")
            }
        })
    }

    pub(super) fn filtered(self) -> bool {
        !self.filter.term.with(String::is_empty)
    }

    pub(super) fn start_search(self) {
        if self.work.get_untracked().is_busy() {
            return;
        }
        self.filter.draft.set(self.filter.term.get_untracked());
        self.modal.set(ManagerModal::Search);
    }

    pub(super) fn cancel_search(self) {
        if matches!(self.modal.get_untracked(), ManagerModal::Search) {
            self.modal.set(ManagerModal::None);
        }
        dismiss_keyboard();
    }

    pub(super) fn filter_by(self, text: &str) {
        self.cancel_search();
        if self.work.get_untracked().is_busy() {
            return;
        }
        let term: String = text.trim().chars().take(80).collect();
        let old = self.filter.term.get_untracked();
        if old == term {
            return;
        }
        if old.is_empty() {
            self.filter
                .previous
                .replace(match self.focus.get_untracked() {
                    Focus::Row(key, _) => Some(key),
                    _ => None,
                });
        }
        self.filter.reveal.cancel();
        self.filter.term.set(term);
        self.filter.pending.replace(true);
        self.focus.set(Focus::Search);
        self.operation_note.set(None);
        self.error.set(None);
        self.rows.set(Vec::new());
        self.hidden_complete.replace(Vec::new());
        self.other_rows.replace(Vec::new());
        self.counts.set((0, 0));
        self.work.set(ManagerWork::InitialLoading);
        self.refresh();
    }

    pub(super) fn restore_after_search(self) {
        if !self.filter.pending.replace(false) {
            return;
        }
        let previous = if self.filtered() {
            None
        } else {
            self.filter.previous.replace(None)
        };
        let focused = self.rows.with_untracked(|rows| {
            let at = previous
                .and_then(|key| rows.iter().position(|r| r.key == key))
                .unwrap_or(0);
            rows.get(at).map(|row| (at, row.key.clone()))
        });
        if let Some((at, key)) = focused {
            self.focus.set(Focus::Row(key.clone(), false));
            self.filter.reveal.start(async move {
                next_frame().await;
                if self.active.get_untracked()
                    && self.focus.get_untracked() == Focus::Row(key, false)
                {
                    self.list
                        .scroll_to_index(at as u32, Percentage(0.5), px(0.), false);
                }
            });
        } else {
            self.focus.set(Focus::Empty);
        }
    }

    pub(super) fn search_dialog(self) -> View {
        crate::picker::filter_dialog(
            self.shell,
            self.filter.draft,
            "downloads-query",
            crate::picker::Prompt::Search("标题、合集或 BV 号"),
            "只查本机离线任务，留空或返回可恢复全部。",
            move || self.cancel_search(),
            move |text| self.filter_by(text),
        )
    }
}
