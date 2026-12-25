use super::*;
use crate::policy::UiContext;
use kit::controls::{pill_button, render_icon_button};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum Tool {
    Sort(Sort),
    Mine,
    Refresh,
}

pub(super) fn sort_button(
    ctx: Memo<UiContext>,
    title: &'static str,
    focused: impl Fn() -> bool + Copy + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    if ctx.get_untracked().is_tv() {
        return pill_button(ctx, None, title, focused, active, press);
    }
    kit::focus::focus_ring_only(
        view()
            .h(px(26.))
            .px(px(8.))
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .label(title)
            .on_press(press)
            .child(text(title).text_size(px(12.5)).text_color(move || {
                if active() {
                    tokens::INK.rgba()
                } else {
                    tokens::MUTED.rgba()
                }
            })),
        ctx,
        focused,
        5.,
    )
    .bg(move || {
        if active() {
            tokens::INK.rgba().opacity(0.12)
        } else {
            tokens::transparent()
        }
    })
    .active(|v| v.opacity(0.75))
}

impl Discussion {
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
        let compact = !ctx.get_untracked().is_tv();
        let filter = move |tool, title: &'static str, id: &'static str| {
            let active = move || self.selected() == tool;
            sort_button(
                ctx,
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
            .px(px(12.))
            .when(compact, |v| {
                v.py(px(7.))
                    .border_b(move || px(1. / pixel_ratio().max(1.)))
                    .border_color(tokens::BORDER)
            })
            .gap(px(tokens::space::XS))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .when(compact, |group| {
                        group.p(px(2.)).rounded(px(7.)).bg(tokens::hairline)
                    })
                    .when(!compact, |group| group.gap(px(tokens::space::XS)))
                    .child(filter(Tool::Sort(Sort::Hot), "热门", "comment-sort-hot"))
                    .child(filter(Tool::Sort(Sort::New), "最新", "comment-sort-new"))
                    .child(when(
                        move || self.sent.with(|sent| !sent.is_empty()),
                        move || filter(Tool::Mine, "我的", "comment-mine"),
                    )),
            )
            .child(
                label(
                    move || {
                        if self.mine.get() {
                            String::new()
                        } else {
                            self.total.get().map(number).unwrap_or_default()
                        }
                    },
                    if compact { 12. } else { 16. },
                    tokens::MUTED,
                )
                .min_w_0()
                .flex_1(),
            )
            .child(
                render_icon_button(
                    ctx,
                    REFRESH,
                    "刷新评论",
                    compact.then_some(30.),
                    move || focus() == Some(Tool::Refresh),
                    || false,
                    || true,
                    move || tap(Tool::Refresh),
                )
                .test_id("comment-refresh"),
            )
    }
}
