use super::*;
use ui_nsh_widgets::comments::{self as widgets, Tool as Filter};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum Tool {
    Sort(Sort),
    Mine,
    Refresh,
}

impl From<Tool> for Filter {
    fn from(value: Tool) -> Self {
        match value {
            Tool::Mine => Self::Mine,
            Tool::Refresh => Self::Refresh,
            Tool::Sort(Sort::Hot) => Self::Hot,
            Tool::Sort(Sort::New) => Self::Latest,
        }
    }
}

impl Discussion {
    #[cfg(test)]
    pub(in crate::features) fn test_set_total(self, total: Option<u64>) {
        self.total.set(total);
    }

    pub(in crate::features) fn title(self, label: &str) -> String {
        self.total
            .get()
            .map_or_else(|| label.to_owned(), |n| format!("{label} · {}", number(n)))
    }

    pub(in crate::features) fn selected(self) -> Tool {
        if self.mine.get() {
            Tool::Mine
        } else {
            Tool::Sort(self.sort.get())
        }
    }

    pub(in crate::features) fn adjacent(self, tool: Tool, key: &str) -> Tool {
        let mine = self.sent.with_untracked(|sent| !sent.is_empty());
        match (tool, key) {
            (Tool::Sort(Sort::Hot), "right") | (Tool::Mine, "left") => Tool::Sort(Sort::New),
            (Tool::Sort(Sort::New), "left") => Tool::Sort(Sort::Hot),
            (Tool::Sort(Sort::New), "right") | (Tool::Refresh, "left") if mine => Tool::Mine,
            (Tool::Sort(Sort::New) | Tool::Mine, "right") => Tool::Refresh,
            (Tool::Refresh, "left") => Tool::Sort(Sort::New),
            _ => tool,
        }
    }

    pub(in crate::features) fn activate(self, tool: Tool, panel: ElementRef) -> bool {
        if self.phone.busy.get_untracked() {
            return false;
        }
        if tool == untracked(|| self.selected()) {
            if tool == Tool::Sort(Sort::New) && !self.shell.tv {
                panel.scroll_to_offset(px(0.), false);
                return self.pull_refresh();
            }
            return false;
        }
        match tool {
            Tool::Sort(sort) => {
                self.mine.set(false);
                self.sort.set(sort);
            }
            Tool::Mine if self.sent.with_untracked(|sent| !sent.is_empty()) => self.mine.set(true),
            Tool::Mine => return false,
            Tool::Refresh => {}
        }
        panel.scroll_to_offset(px(0.), false);
        self.load(LoadMode::Reset);
        true
    }

    pub(in crate::features) fn toolbar(
        self,
        focus: impl Fn() -> Option<Tool> + Copy + 'static,
        press: impl Fn(Tool) + Copy + 'static,
    ) -> View {
        let count = move || {
            if self.mine.get() {
                String::new()
            } else {
                self.total.get().map(number).unwrap_or_default()
            }
        };
        self.render_toolbar(widgets::Toolbar::Full(count.into_reactive()), focus, press)
    }

    pub(in crate::features) fn toolbar_without_count(
        self,
        focus: impl Fn() -> Option<Tool> + Copy + 'static,
        press: impl Fn(Tool) + Copy + 'static,
    ) -> View {
        self.render_toolbar(widgets::Toolbar::Inline, focus, press)
    }

    pub(in crate::features) fn tab_tools(
        self,
        focus: impl Fn() -> Option<Tool> + Copy + 'static,
        press: impl Fn(Tool) + Copy + 'static,
    ) -> View {
        self.render_toolbar(widgets::Toolbar::SortOnly, focus, press)
    }

    fn render_toolbar(
        self,
        toolbar: widgets::Toolbar,
        focus: impl Fn() -> Option<Tool> + Copy + 'static,
        press: impl Fn(Tool) + Copy + 'static,
    ) -> View {
        widgets::toolbar(
            self.shell.ui_ctx,
            move || self.selected().into(),
            move || self.sent.with(|s| !s.is_empty()),
            toolbar,
            move || focus().map(Into::into),
            move || self.phone.busy.get(),
            move |tool| {
                self.shell.note_touch_input();
                press(match tool {
                    Filter::Hot => Tool::Sort(Sort::Hot),
                    Filter::Latest => Tool::Sort(Sort::New),
                    Filter::Mine => Tool::Mine,
                    Filter::Refresh => Tool::Refresh,
                })
            },
        )
    }
}
