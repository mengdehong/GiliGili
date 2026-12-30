//! Match desktop's short right-arrow seek and 400 ms speed hold. The input
//! owner is explicit so that a touch release cannot finish a keyboard hold.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Idle,
    Waiting,
    Key(u16),
    Touch(u16),
}

#[derive(Clone, Copy)]
pub(super) struct Hold {
    state: Signal<State>,
    height: Signal<f32>,
    delay: Task,
    leave_playing: Task,
}

impl Hold {
    pub(super) fn new() -> Self {
        Self {
            state: signal(State::Idle),
            height: signal(56.),
            delay: Task::new(),
            leave_playing: Task::new(),
        }
    }

    pub(super) fn touching(self) -> bool {
        matches!(self.state.get_untracked(), State::Touch(_))
    }

    pub(super) fn reserved(self) -> f32 {
        match self.state.get() {
            State::Touch(_) | State::Key(_) => self.height.get(),
            _ => 0.,
        }
    }

    pub(super) fn indicator(self, tv: bool) -> Option<View> {
        let (State::Key(percent) | State::Touch(percent)) = self.state.get() else {
            return None;
        };
        Some(
            view()
                .absolute()
                .inset_0()
                .items_center()
                .pt(px(tokens::space::LG))
                .pointer_events(PointerEvents::None)
                .child(
                    view()
                        .test_id("player-hold")
                        .on_layout(move |b: &Bounds<Points>| self.height.set(b.size.height.0 + 16.))
                        .when(tv, |v| {
                            v.rounded(px(tokens::radius::MD))
                                .bg(rgb(tokens::player::SCRIM).opacity(0.84))
                                .border_1()
                                .border_color(rgb(tokens::player::BORDER))
                                .px(px(tokens::space::LG + 2.))
                                .py(px(tokens::space::SM))
                        })
                        .child(
                            label(
                                format!("长按 {}×", f64::from(percent) / 100.),
                                if tv {
                                    16.
                                } else {
                                    tokens::TypeScale::HANDHELD.body
                                },
                                tokens::player::INK,
                            )
                            .when(!tv, tokens::overlay_text),
                        ),
                )
                .map(crate::kit::transition::fade(120.)),
        )
    }
}

impl Player {
    pub(super) fn listen_for_release(self) {
        crate::host::on_event(crate::host::KEY_UP, move |value| match value.as_str() {
            Some("right") if self.shell.supports_keyboard_navigation() => {
                let before = self.hold.state.get_untracked();
                if matches!(before, State::Waiting | State::Key(_)) {
                    self.cancel_hold();
                    if before == State::Waiting {
                        self.seek_step(true);
                    }
                }
            }
            Some("cancel") => {
                self.cancel_hold();
                self.end_sample();
                self.levels.clear();
            }
            _ => {}
        });
        effect(move || {
            if lifecycle() == Lifecycle::Background || self.shell.in_pip.get() {
                self.cancel_hold();
                self.end_sample();
                self.levels.clear();
            }
        });
    }

    fn accepts_hold(self) -> bool {
        self.session_id().is_some()
            && self.with_native_untracked(|s| {
                s.is_some_and(|s| s.output_ready() && s.playing && s.foreground && !s.is_released())
            })
            && !self.surface.get_untracked().blocks_hold()
            && !self.downloading.get_untracked()
            && !self.shell.in_pip.get_untracked()
            && !self.has_error_untracked()
    }

    // A paused arrow retains immediate, repeatable seeking.
    pub(super) fn right_down(self) -> bool {
        if self.hold.state.get_untracked() != State::Idle {
            return true;
        }
        if !self.accepts_hold() {
            return false;
        }
        self.hold.state.set(State::Waiting);
        self.hold.delay.start(async move {
            timer(Duration::from_millis(400)).await;
            if self.hold.state.get_untracked() == State::Waiting && self.accepts_hold() {
                self.end_sample();
                self.apply_hold(State::Key);
            }
        });
        true
    }

    pub(super) fn touch_hold(self) {
        if self.hold.state.get_untracked() == State::Idle
            && self.accepts_hold()
            && self.guide.can_hold()
        {
            self.shell.keys.set(false);
            self.tool.set(None);
            self.end_sample();
            self.apply_hold(State::Touch);
        }
    }

    fn apply_hold(self, state: fn(u16) -> State) {
        let base = (self.speed.get_untracked() * 100.).round() as u16;
        let rate = self.shell.preferences.with_untracked(|p| p.held_rate(base));
        let next = state(rate);
        self.hold.leave_playing.cancel();
        self.hold.state.set(next);
        if matches!(next, State::Touch(_)) {
            crate::kit::trigger_haptic(
                self.shell.policy_untracked(),
                Haptic::Impact(HapticImpact::Light),
            );
        }
        self.video.command("hold", json!(f64::from(rate) / 100.));
        self.chrome.hide();
    }

    pub(super) fn sync_hold_playing(self, playing: bool) {
        if playing {
            self.hold.leave_playing.cancel();
            return;
        }
        match self.hold.state.get_untracked() {
            State::Idle => {}
            State::Waiting => self.cancel_hold(),
            State::Key(_) | State::Touch(_) => {
                self.hold.leave_playing.start(async move {
                    timer(Duration::from_millis(500)).await;
                    if !self.is_playing_untracked() {
                        self.cancel_hold();
                    }
                });
            }
        }
    }

    pub(super) fn release_touch(self) {
        if self.hold.touching() {
            self.cancel_hold();
        }
    }

    pub(super) fn cancel_hold(self) {
        let previous = self.hold.state.get_untracked();
        if previous == State::Idle {
            return;
        }
        self.hold.delay.cancel();
        self.hold.leave_playing.cancel();
        self.hold.state.set(State::Idle);
        if matches!(previous, State::Key(_) | State::Touch(_)) {
            self.video.command("hold", json!(0));
        }
    }
}
