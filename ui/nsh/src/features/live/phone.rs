use super::*;

impl Room {
    pub(super) fn phone_controls(self) -> View {
        let ctx = self.shell.ui_ctx;
        let row = || view().flex_row().items_center().justify_center().w_full();
        let controls = move |navigation: bool| {
            self.tools
                .get()
                .into_iter()
                .filter(move |tool| {
                    tool.in_bar()
                        && navigation == matches!(tool, Tool::Previous | Tool::Play | Tool::Next)
                })
                .map(move |tool| self.control(tool))
        };
        view()
            .test_id("live-controls-phone")
            .w_full()
            .items_center()
            .gap(px(tokens::space::XS))
            .child(self.stream_info())
            .child(
                when(
                    move || ctx.get().safe_width() < 400.,
                    move || {
                        [
                            row().children(controls(true)),
                            row().children(controls(false)),
                        ]
                    },
                )
                .otherwise(move || {
                    row()
                        .gap(px(tokens::space::XS))
                        .children(controls(true))
                        .children(controls(false))
                }),
            )
    }
}
