use super::*;

pub(super) const QUALITY_WIDTH: f32 = 92.;

pub(super) fn inline_refresh(ctx: crate::policy::UiContext) -> bool {
    ctx.viewport.width.0 - ctx.fullscreen_hud_insets().horizontal()
        >= 6. * tokens::MIN_TOUCH_TARGET + QUALITY_WIDTH
}

impl Room {
    pub(super) fn phone_controls(self) -> View {
        view()
            .test_id("live-controls-phone")
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .child(self.control(Tool::Play))
            .child(when(
                move || inline_refresh(self.shell.policy()),
                move || self.control(Tool::Refresh),
            ))
            .children(
                [Tool::Chat, Tool::Quality, Tool::Sound, Tool::More]
                    .into_iter()
                    .map(move |t| self.control(t)),
            )
            .child(self.expand_button())
    }
}
