use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    Cached,
    Queue,
}

impl Section {
    pub(super) fn select(self, items: &mut Vec<Row>) -> (usize, usize) {
        let cached = items
            .iter()
            .filter(|item| item.state == State::Complete)
            .count();
        let counts = (cached, items.len() - cached);
        items.retain(|item| (item.state == State::Complete) == (self == Self::Cached));
        counts
    }
}

impl Manager {
    fn switch(self, section: Section) {
        if self.busy.get_untracked() || self.section.get_untracked() == Some(section) {
            return;
        }
        self.filter.reveal.cancel();
        self.focus.set(Focus::Section);
        self.section.set(Some(section));
        self.rows.set(Vec::new());
        self.operation_note.set(None);
        self.loading.set(true);
        self.refresh();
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
                } else if !self.loading.get_untracked() {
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
            .pl(move || px(ctx.get().overscan_padding().left + tokens::space::MD))
            .pr(move || px(ctx.get().overscan_padding().right + tokens::space::MD))
            .border_b_1()
            .border_b_color(tokens::hairline())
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
                    let row = view()
                        .test_id(id)
                        .role(AccessibilityRole::Tab)
                        .label(caption)
                        .accessibility_state(move || selection(selected()))
                        .h(move || px(ctx.get().sheet_row_height()))
                        .px(px(12.))
                        .items_center()
                        .justify_center()
                        .on_press(move || {
                            self.shell.note_touch_input();
                            self.switch(section);
                        })
                        .child(
                            text(caption)
                                .number_of_lines(1)
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).body)
                                })
                                .text_color(move || {
                                    rgb(if selected() {
                                        tokens::INK
                                    } else {
                                        tokens::MUTED
                                    })
                                }),
                        )
                        .child(when(selected, || {
                            view()
                                .absolute()
                                .bottom_0()
                                .w(px(56.))
                                .h(px(2.))
                                .bg(rgb(tokens::ACCENT))
                        }));
                    crate::kit::focus::focus_ring_only(row, ctx, focused, tokens::radius::SM)
                }),
            )
    }
}
