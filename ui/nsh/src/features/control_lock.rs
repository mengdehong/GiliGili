//! Fullscreen input shield shared by video and live playback. The native
//! media surface stays mounted. The normal gesture targets do not.
use super::*;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LockState {
    Unlocked,
    Locked { hint_visible: bool },
}

#[derive(Clone, Copy)]
pub(super) struct ControlLock {
    state: Signal<LockState>,
    hide: Task,
}

impl ControlLock {
    pub fn new(locked: bool) -> Self {
        Self {
            state: signal(if locked {
                LockState::Locked {
                    hint_visible: false,
                }
            } else {
                LockState::Unlocked
            }),
            hide: Task::new(),
        }
    }

    pub fn set(self, locked: bool) {
        self.hide.cancel();
        if locked {
            self.state.set(LockState::Locked {
                hint_visible: false,
            });
            self.reveal();
        } else {
            self.state.set(LockState::Unlocked);
        }
    }

    pub fn reveal(self) {
        match self.state.get_untracked() {
            LockState::Unlocked | LockState::Locked { hint_visible: true } => return,
            LockState::Locked {
                hint_visible: false,
            } => {}
        }
        self.state.set(LockState::Locked { hint_visible: true });
        self.hide.start(async move {
            timer(Duration::from_secs(3)).await;
            if matches!(
                self.state.get_untracked(),
                LockState::Locked { hint_visible: true }
            ) {
                self.state.set(LockState::Locked {
                    hint_visible: false,
                });
            }
        });
    }

    pub fn intercept(self, key: &str, unlock: impl FnOnce()) -> bool {
        let hint_visible = match self.state.get_untracked() {
            LockState::Unlocked => return false,
            LockState::Locked { hint_visible } => hint_visible,
        };
        match key {
            "play" | "pause" | "toggle" => return false,
            "back" => unlock(),
            "ok" if hint_visible => unlock(),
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
            .child(when(
                move || matches!(self.state.get(), LockState::Locked { hint_visible: true }),
                move || {
                    ui_nsh_widgets::player::unlock_button(ctx, move || {
                        shell.note_touch_input();
                        unlock();
                    })
                },
            ))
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
