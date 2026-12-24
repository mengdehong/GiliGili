use super::*;

impl Room {
    pub(super) fn large_controls(self) -> View {
        let ctx = self.shell.ui_ctx;
        let tools: Vec<_> = self
            .tools
            .get()
            .into_iter()
            .filter(|tool| tool.in_bar())
            .collect();
        let (transport, options) = tools.split_at(
            tools
                .iter()
                .position(|t| *t == Tool::Quality)
                .unwrap_or(tools.len()),
        );
        let buttons = move |items: &[Tool]| {
            view()
                .flex_row()
                .items_center()
                .gap(px(2.))
                .children(items.iter().copied().map(move |t| self.control(t)))
        };
        let narrow = move || ctx.get().safe_width() < 500.;
        view()
            .test_id("live-controls-large")
            .w_full()
            .items_center()
            .style_when(move || !narrow(), |v| v.flex_row())
            .child(buttons(transport))
            .child(when(
                move || !narrow(),
                move || {
                    self.stream_info()
                        .flex_1()
                        .min_w_0()
                        .mx(px(tokens::space::MD))
                },
            ))
            .child(buttons(options))
    }
}
