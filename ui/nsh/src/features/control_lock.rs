//! Fullscreen input shield shared by video and live playback. The native
//! media surface stays mounted. The normal gesture targets do not.
use super::*;
use std::time::Duration;

#[derive(Clone, Copy)]
pub(super) struct ControlLock {
    pub active: Signal<bool>,
    shown: Signal<bool>,
    hide: Task,
}

impl ControlLock {
    pub fn new(locked: bool) -> Self {
        Self {
            active: signal(locked),
            shown: signal(false),
            hide: Task::new(),
        }
    }

    pub fn set(self, locked: bool) {
        self.hide.cancel();
        self.shown.set(false);
        self.active.set(locked);
        if locked {
            self.reveal();
        }
    }

    pub fn reveal(self) {
        if !self.active.get_untracked() || self.shown.get_untracked() {
            return;
        }
        self.shown.set(true);
        self.hide.start(async move {
            timer(Duration::from_secs(3)).await;
            self.shown.set(false);
        });
    }

    pub fn intercept(self, key: &str, unlock: impl FnOnce()) -> bool {
        if !self.active.get_untracked() {
            return false;
        }
        match key {
            // Preserve platform transport events and the remote play/pause key.
            "play" | "pause" | "toggle" => return false,
            "back" => unlock(),
            "ok" if self.shown.get_untracked() => unlock(),
            _ => self.reveal(),
        }
        true
    }

    pub fn layer(self, shell: Shell, unlock: impl Fn() + Copy + 'static) -> View {
        let ctx = shell.ui_ctx;
        view()
            .absolute()
            .inset_0()
            .justify_center()
            .items_end()
            .pr(move || {
                let policy = ctx.get();
                px(policy.fullscreen_hud_insets().right + tokens::space::SM)
            })
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .test_id("locked-stage")
                    .on_press(move || {
                        shell.note_touch_input();
                        self.reveal();
                    })
                    .on_wheel(move |_: &WheelEvent| self.reveal()),
            )
            .child(when(self.shown, move || {
                let focused = move || kit::focus::shows_focus(ctx.get(), true);
                view()
                    .test_id("unlock-controls")
                    .role(AccessibilityRole::Button)
                    .label("解锁控件")
                    .accessibility_state(move || selection(focused()))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .h(move || px(tokens::ControlScale::for_distance(ctx.get().distance).button))
                    .px(px(tokens::space::LG))
                    .gap(px(tokens::space::SM))
                    .rounded_full()
                    .bg(move || {
                        if focused() {
                            tokens::FOCUS_SURFACE.rgba()
                        } else {
                            tokens::player::floating_btn_bg()
                        }
                    })
                    .border(move || px(kit::focus::focus_border_width(ctx.get())))
                    .border_color(move || {
                        if focused() {
                            tokens::FOCUS_RING.rgba()
                        } else {
                            tokens::player::floating_btn_border()
                        }
                    })
                    .hover(|v| v.bg(tokens::player::floating_btn_hover()))
                    .on_press(move || {
                        shell.note_touch_input();
                        unlock();
                    })
                    .child(dynamic(move || {
                        let size = tokens::ControlScale::for_distance(ctx.get().distance).icon;
                        icon(tokens::icons::UNLOCK, size, || tokens::ACCENT.rgba())
                    }))
                    .child(
                        text("解锁控件")
                            .text_size(move || {
                                px(tokens::TypeScale::for_distance(ctx.get().distance).label)
                            })
                            .text_color(rgb(tokens::player::INK))
                            .font_weight(FontWeight::MEDIUM)
                            .number_of_lines(1),
                    )
            }))
    }
}

#[cfg(test)]
mod tests {
    use crate::{CLOCK, SHIELD, tokens};

    #[test]
    fn lock_unlock_and_speed_use_distinct_glyphs() {
        assert_ne!(tokens::icons::LOCK, SHIELD);
        assert_ne!(tokens::icons::UNLOCK, SHIELD);
        assert_ne!(tokens::icons::LOCK, tokens::icons::UNLOCK);
        assert_ne!(tokens::icons::SPEED, CLOCK);
    }
}
