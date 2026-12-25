use super::*;
use crate::kit::player_chrome::hud_chip;

impl Player {
    pub(super) fn phone(self, height: Signal<f32>) -> View {
        self.chrome_touch(height, move || {
            let bar = self.layout();
            let ctx = self.shell.ui_ctx;
            let row = self.transport_row(bar).child(when(
                move || bar.get().visible(Tool::Episodes),
                move || {
                    hud_chip(
                        ctx,
                        if self.playlist.queued() {
                            "队列"
                        } else {
                            "选集"
                        },
                        move || self.tool.get() == Some(Tool::Episodes),
                        move || self.drawer_tab() == Some(FullscreenDrawerTab::Episodes),
                        move || self.hud_press(Tool::Episodes),
                    )
                    .test_id("player-drawer-episodes")
                },
            ));
            [
                self.touch_top_bar(None),
                self.bottom_panel(self.playback_actions(row, bar)),
            ]
        })
    }
}
