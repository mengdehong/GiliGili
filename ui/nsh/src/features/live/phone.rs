use super::*;

impl Room {
    pub(super) fn phone_controls(self) -> View {
        view()
            .test_id("live-controls-phone")
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .children(
                [
                    Tool::Play,
                    Tool::Refresh,
                    Tool::Chat,
                    Tool::Quality,
                    Tool::Sound,
                    Tool::More,
                ]
                .into_iter()
                .map(move |t| self.control(t)),
            )
            .child(self.expand_button())
    }
}
