use super::*;

impl Player {
    pub(super) fn large_screen(self, height: Signal<f32>) -> View {
        if self.shell.tv {
            return self.chrome_tv(height);
        }
        self.chrome_touch(height, move || {
            [
                self.touch_top_bar(Some(
                    self.drawer_buttons(move |tool| self.hud_press(tool))
                        .into_element(),
                )),
                self.large_controls(),
            ]
        })
    }

    pub(super) fn large_controls(self) -> View {
        let bar = self.layout();
        let row = self
            .transport_row(bar)
            .child(when(
                move || bar.get().visible(Tool::Rewind),
                move || {
                    [
                        self.seek_button(Tool::Rewind, REWIND, "后退")
                            .test_id("player-rewind"),
                        self.seek_button(Tool::Forward, SKIP, "前进")
                            .test_id("player-forward"),
                    ]
                },
            ))
            .child(
                self.shell
                    .tv
                    .then(|| self.drawer_buttons(move |tool| self.hud_press(tool))),
            );
        self.bottom_panel(self.playback_actions(row, bar))
    }
}
