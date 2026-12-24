use super::*;
use kit::controls::{icon_button, pill_button};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum Tool {
    Sort(Sort),
    Mine,
    Refresh,
}

impl Discussion {
    pub(in crate::features) fn title(self, video: &app_core::VideoDetail) -> String {
        self.total
            .get()
            .or_else(|| video.stats.as_ref().and_then(|s| s.replies))
            .map_or_else(|| "评论".into(), |n| format!("评论 {}", number(n)))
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
        if self.phone.busy.get_untracked() || tool == untracked(|| self.selected()) {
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
        self.load(false);
        true
    }

    pub(in crate::features) fn toolbar(
        self,
        focus: impl Fn() -> Option<Tool> + Copy + 'static,
        press: impl Fn(Tool) + Copy + 'static,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let tap = move |tool| {
            self.shell.note_touch_input();
            press(tool);
        };
        let filter = move |tool, title: &'static str, id: &'static str| {
            let active = move || self.selected() == tool;
            pill_button(
                ctx,
                None,
                title,
                move || focus() == Some(tool),
                active,
                move || tap(tool),
            )
            .test_id(id)
            .accessibility_state(move || selection(active()))
        };
        view()
            .flex_none()
            .flex_row()
            .items_center()
            .px(px(tokens::space::SM))
            .gap(px(tokens::space::XS))
            .child(filter(Tool::Sort(Sort::Hot), "热门", "comment-sort-hot"))
            .child(filter(Tool::Sort(Sort::New), "最新", "comment-sort-new"))
            .child(when(
                move || self.sent.with(|sent| !sent.is_empty()),
                move || filter(Tool::Mine, "我的", "comment-mine"),
            ))
            .child(view().flex_1())
            .child(
                icon_button(
                    ctx,
                    REFRESH,
                    "刷新评论",
                    move || focus() == Some(Tool::Refresh),
                    || false,
                    move || tap(Tool::Refresh),
                )
                .test_id("comment-refresh"),
            )
    }
}
