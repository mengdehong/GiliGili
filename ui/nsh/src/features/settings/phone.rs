use super::*;
impl Editor {
    pub(super) fn phone(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .flex_1()
            .min_h_0()
            .pl(move || px(ctx.get().overscan_padding().left))
            .pr(move || px(ctx.get().overscan_padding().right))
            .pb(move || px(ctx.get().overscan_padding().bottom))
            .child(
                scroll()
                    .flex_1()
                    .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
                    .child(
                        view()
                            .w_full()
                            .flex_col()
                            .gap(px(tokens::space::XS))
                            .py(px(tokens::space::SM))
                            .px(px(tokens::space::MD))
                            .children(
                                Category::ALL.into_iter().map(move |cat| {
                                    dynamic(move || self.settings_group(cat, true))
                                }),
                            ),
                    ),
            )
    }
}
