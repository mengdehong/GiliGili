use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    Cached,
    Queue,
}

impl Section {
    pub(super) fn split(self, items: Vec<Row>) -> (Vec<Row>, Vec<Row>) {
        items
            .into_iter()
            .partition(|item| (item.state == State::Complete) == (self == Self::Cached))
    }
}

impl Manager {
    pub(super) fn content(self) -> View {
        if self.shell.family == UiFamily::Phone {
            const PHASES: [Filter; 4] = [
                Filter::All,
                Filter::Downloading,
                Filter::Completed,
                Filter::Failed,
            ];
            return crate::kit::tabs::swipe_tabs(self.shell, move |swipe| {
                if self.modal() || !self.active.get_untracked() {
                    return;
                }
                if let Some(index) = swipe.index(&PHASES, self.phase.get_untracked()) {
                    self.select_phase(PHASES[index]);
                }
            })
            .map(crate::kit::transition::changes(
                self.shell.ui_ctx,
                move || self.phase.get() as usize,
                crate::kit::transition::ordered,
            ))
            .test_id("download-content");
        }
        crate::kit::tabs::swipe_tabs(self.shell, move |swipe| {
            if self.modal() || !self.active.get_untracked() {
                return;
            }
            self.switch(match swipe {
                crate::kit::tabs::Swipe::Next => Section::Queue,
                crate::kit::tabs::Swipe::Previous => Section::Cached,
            });
        })
        .map(crate::kit::transition::changes(
            self.shell.ui_ctx,
            move || self.section.get() == Some(Section::Queue),
            crate::kit::transition::ordered,
        ))
        .test_id("download-content")
    }

    fn switch(self, section: Section) {
        if self.work.get_untracked().is_busy() || self.section.get_untracked() == Some(section) {
            return;
        }
        self.exit_select();
        self.filter.reveal.cancel();
        self.focus.set(Focus::Section);
        self.section.set(Some(section));
        self.rows.update(|rows| {
            self.other_rows.with(|other| std::mem::swap(rows, other));
        });
        self.operation_note.set(None);
        self.list.scroll_to_offset(px(0.), false);
    }

    pub(super) fn section_key(self, focus: &Focus, key: &str) -> bool {
        let Some(section) = self.section.get_untracked() else {
            return false;
        };
        match (focus, key) {
            (Focus::Section, "left") => self.switch(Section::Cached),
            (Focus::Section, "right") => self.switch(Section::Queue),
            (Focus::Section, "up") => self.focus.set(Focus::Back),
            (Focus::Back | Focus::Search | Focus::Refresh | Focus::Actions, "down")
            | (Focus::Empty, "up") => self.focus.set(Focus::Section),
            (Focus::Row(target, _), "up")
                if self
                    .rows
                    .with_untracked(|r| r.first().is_some_and(|row| &row.key == target)) =>
            {
                self.focus.set(Focus::Section)
            }
            (Focus::Section, "ok" | "down") => {
                let target = self
                    .rows
                    .with_untracked(|r| r.first().map(|row| row.key.clone()));
                if let Some(target) = target {
                    self.focus.set(Focus::Row(target, false));
                    self.list.scroll_to_offset(px(0.), false);
                } else if !self.work.get_untracked().is_loading() {
                    self.focus.set(Focus::Empty);
                }
            }
            (_, "tab" | "shiftTab") => self.switch(if section == Section::Cached {
                Section::Queue
            } else {
                Section::Cached
            }),
            _ => return false,
        }
        true
    }

    pub(super) fn sections(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .test_id("download-tabs")
            .w_full()
            .flex_none()
            .flex_row()
            .items_center()
            .h(move || px(ctx.get().top_bar_height()))
            .gap(px(tokens::space::XS))
            .children(
                [
                    (Section::Cached, "已缓存", "cached-tab"),
                    (Section::Queue, "下载任务", "downloading-tab"),
                ]
                .into_iter()
                .map(move |(section, title, id)| {
                    let selected = move || self.section.get() == Some(section);
                    let focused = move || selected() && self.focused(&Focus::Section);
                    let caption = move || {
                        let counts = self.counts.get();
                        let n = if section == Section::Cached {
                            counts.0
                        } else {
                            counts.1
                        };
                        format!("{title} · {n}")
                    };
                    crate::kit::tabs::section_tab(
                        self.shell,
                        caption,
                        selected,
                        focused,
                        move || self.switch(section),
                    )
                    .test_id(id)
                }),
            )
    }
}
