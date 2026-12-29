//! Fullscreen input shield shared by video and live playback. The native
//! media surface stays mounted. The normal gesture targets do not.
use super::*;
use std::time::Duration;

const LOCK_CONFIRM_DURATION: Duration = Duration::from_millis(1000);
const UNLOCK_REVEAL_DURATION: Duration = Duration::from_millis(1500);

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
            self.reveal_for(LOCK_CONFIRM_DURATION);
        } else {
            self.state.set(LockState::Unlocked);
        }
    }

    pub fn reveal(self) {
        self.reveal_for(UNLOCK_REVEAL_DURATION);
    }

    fn reveal_for(self, duration: Duration) {
        if matches!(self.state.get_untracked(), LockState::Unlocked) {
            return;
        }
        self.state.set(LockState::Locked { hint_visible: true });
        self.hide.start(async move {
            timer(duration).await;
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

    #[cfg(test)]
    pub(super) fn hide_hint(self) {
        self.hide.cancel();
        if matches!(self.state.get_untracked(), LockState::Locked { .. }) {
            self.state.set(LockState::Locked {
                hint_visible: false,
            });
        }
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
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .test_id("locked-stage")
                    .on_press(move || {
                        shell.note_touch_input();
                        self.reveal();
                    })
                    .when(shell.supports_playback_wheel(), |v| {
                        v.on_wheel(move |_: &WheelEvent| self.reveal())
                    }),
            )
            .child(when(
                move || matches!(self.state.get(), LockState::Locked { hint_visible: true }),
                move || {
                    stage_side(true)
                        .left(move || {
                            let policy = ctx.get();
                            if policy.is_tv() {
                                px(policy.fullscreen_hud_insets().left)
                            } else {
                                safe_area().left + px(12.)
                            }
                        })
                        .map(crate::kit::transition::fade(150.))
                        .child(ui_nsh_widgets::player::unlock_button(ctx, move || {
                            shell.note_touch_input();
                            unlock();
                        }))
                },
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_hint_durations_are_brief_and_auto_hide_on_left_edge() -> Result<(), String> {
        use nsh_core::platform::Os;
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};
        use serde_json::json;

        assert!(LOCK_CONFIRM_DURATION <= Duration::from_millis(1200));
        assert!(UNLOCK_REVEAL_DURATION <= Duration::from_millis(1600));

        #[component]
        fn LockLayerFixture() -> impl IntoElement {
            crate::with_shell(|shell| {
                let lock = ControlLock::new(false);
                let locked = signal(false);
                let unlocked = signal(false);
                view()
                    .size_full()
                    .child(
                        view()
                            .size(px(44.))
                            .test_id("trigger-lock")
                            .on_press(move || {
                                locked.set(true);
                                lock.set(true);
                            }),
                    )
                    .child(when(
                        move || locked.get(),
                        move || {
                            lock.layer(shell, move || {
                                locked.set(false);
                                lock.set(false);
                                unlocked.set(true);
                            })
                        },
                    ))
                    .child(text(move || if unlocked.get() { "done" } else { "wait" }))
            })
        }

        let private = tempfile::tempdir().map_err(|e| e.to_string())?;
        let dir = crate::fixture_storage();
        let root = windowed_root::<LockLayerFixture>()
            .app_id("io.github.giligili.control-lock")
            .capabilities_json(r#"{"host":["giligili.environment","giligili.getEnvironment"]}"#);
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(844.),
            height: px(390.),
        };
        cfg.support_dir = Some(private.path().join("runtime"));
        cfg.data_dir = Some(private.path().join("state"));
        cfg.host.send(
            "giligili.environment",
            json!({
                "tv": false,
                "device_kind": "handheld",
                "smallest_width_dp": 390,
                "secure_storage": false,
                "files": dir.join("files"),
                "cache": dir.join("cache")
            }),
        )?;
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.wait_for("id:trigger-lock")?;
        ui.press("id:trigger-lock")?;
        ui.wait_for("id:unlock-controls")?;
        assert!(!ui.shows("解锁控件"));
        let bounds = ui
            .screen()
            .layout("id:unlock-controls")?
            .ok_or("unlock bounds")?
            .bounds;
        assert!(bounds.origin.x.0 < 80.);
        assert!((bounds.size.width.0 - bounds.size.height.0).abs() < 1.);
        ui.wait(LOCK_CONFIRM_DURATION + Duration::from_millis(250))?;
        assert!(ui.screen().id("id:unlock-controls").is_err());

        ui.press("id:locked-stage")?;
        ui.wait_for("id:unlock-controls")?;
        ui.press("id:unlock-controls")?;
        ui.wait_for("text:done")?;
        Ok(())
    }
}
