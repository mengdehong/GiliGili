use super::*;

impl Room {
    pub(super) fn use_popover(self) -> bool {
        self.shell.family == UiFamily::LargeScreen
            && !self.full.get()
            && self.shell.ui_ctx.get().safe_width() >= 500.
    }

    pub(super) fn volume_menu(self) -> bool {
        self.settings
            .with(|settings| matches!(settings.first(), Some(Setting::Volume(_))))
    }

    pub(super) fn menu_popover(
        self,
        title: SharedString,
        anchor: ElementRef,
        rows: usize,
        body: impl IntoElement + 'static,
    ) -> View {
        crate::kit::sheet::Popover {
            id: "live-options",
            anchor,
            title,
            back: self.more_parent.get().is_some(),
            width: if self.shell.tv { 330. } else { 270. },
            rows,
        }
        .view_with_row_height(
            self.shell.ui_ctx,
            (!self.shell.tv).then_some(if self.volume_menu() {
                self.shell.ui_ctx.get_untracked().sheet_row_height()
            } else {
                36.
            }),
            body,
            |_| {},
            move || self.back(),
        )
    }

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
            .child(buttons(options).child((!self.shell.tv).then(|| self.expand_button())))
    }
}
