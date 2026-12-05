use std::time::{Duration, Instant};

use app_core::video::Relation;
use gpui_kit::{
    Context, DispatchPhase, KeyDownEvent, KeyUpEvent, MouseButton, MouseExitEvent, MouseMoveEvent,
    Task, Window, canvas, component::button::Button, prelude::*,
};

use super::{ActionSite, Change, DetailView, motion::fraction};

const HOLD: Duration = Duration::from_millis(1100);
const TAP: Duration = Duration::from_millis(300);
const REWIND: Duration = Duration::from_millis(160);

#[derive(Clone, Copy, PartialEq, Eq)]
enum HoldInput {
    Pointer(ActionSite),
    Key,
}

#[derive(Debug, PartialEq, Eq)]
enum Release {
    Like,
    Triple,
    Cancel,
}

fn release_for(elapsed: Duration) -> Release {
    if elapsed >= HOLD {
        Release::Triple
    } else if elapsed < TAP {
        Release::Like
    } else {
        Release::Cancel
    }
}

struct Press {
    input: HoldInput,
    at: Instant,
    _deadline: Task<()>,
}

fn charge_progress(elapsed: Duration) -> Option<f32> {
    Some(fraction(elapsed.checked_sub(TAP)?, HOLD - TAP))
}

#[derive(Default)]
enum Charge {
    #[default]
    Idle,
    Pressing(Press),
    Rewinding {
        at: Instant,
        from: f32,
    },
}

#[derive(Clone, Copy)]
pub(super) struct ChargeFrame {
    pub(super) progress: f32,
    pub(super) opacity: f32,
    pub(super) tense: f32,
    pub(super) ticking: bool,
}

impl Charge {
    fn press(&self) -> Option<&Press> {
        match self {
            Self::Pressing(press) => Some(press),
            _ => None,
        }
    }

    fn frame(&self, pending: bool, now: Instant) -> Option<ChargeFrame> {
        if pending {
            return Some(ChargeFrame {
                progress: 1.,
                opacity: 1.,
                tense: 0.,
                ticking: false,
            });
        }
        match self {
            Self::Pressing(press) => {
                let elapsed = now.saturating_duration_since(press.at);
                let progress = charge_progress(elapsed)?;
                let tense = if elapsed >= Duration::from_millis(500) {
                    (elapsed.as_secs_f32() * 38.).sin() * 0.8
                } else {
                    0.
                };
                Some(ChargeFrame {
                    progress,
                    opacity: 1.,
                    tense,
                    ticking: progress < 1.,
                })
            }
            Self::Rewinding { at, from } => {
                let t = fraction(now.saturating_duration_since(*at), REWIND);
                (t < 1.).then_some(ChargeFrame {
                    progress: from * (1. - t).powi(2),
                    opacity: 1. - t,
                    tense: 0.,
                    ticking: true,
                })
            }
            Self::Idle => None,
        }
    }

    fn cancel(&mut self, now: Instant, reduce_motion: bool) -> bool {
        let Some(press) = self.press() else {
            return false;
        };
        let progress = charge_progress(now.saturating_duration_since(press.at));
        *self = match progress {
            Some(from) if from > 0. && !reduce_motion => Self::Rewinding { at: now, from },
            _ => Self::Idle,
        };
        true
    }
}

struct PendingKeyRelease {
    at: Instant,
    _task: Task<()>,
}

#[derive(Default)]
pub(super) struct HoldState {
    charge: Charge,
    key: Option<String>,
    key_release: Option<PendingKeyRelease>,
}

impl HoldState {
    pub(super) fn has_key(&self) -> bool {
        self.key.is_some()
    }

    pub(super) fn frame(&self, pending: bool) -> Option<ChargeFrame> {
        let now = self
            .key_release
            .as_ref()
            .map_or_else(Instant::now, |release| release.at);
        self.charge.frame(pending, now)
    }
}

fn activation_key(key: &str) -> bool {
    matches!(key, "space" | "enter")
}

impl DetailView {
    pub(super) fn hold_button(
        &self,
        button: Button,
        site: ActionSite,
        cx: &Context<Self>,
    ) -> Button {
        let input = HoldInput::Pointer(site);
        button
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _, window, cx| {
                    view.begin_reaction_hold(input, window, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |view, _, window, cx| {
                    view.release_reaction_hold(input, None, window, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |view, _, _, cx| {
                    view.cancel_press(input, cx);
                }),
            )
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                if activation_key(key) && !event.keystroke.modifiers.modified() {
                    window.prevent_default();
                    view.begin_like_shortcut(key, event.is_held, window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_key_up(cx.listener(|view, event: &KeyUpEvent, window, cx| {
                if activation_key(&event.keystroke.key) {
                    window.prevent_default();
                    view.release_like_shortcut(&event.keystroke.key, window, cx);
                    cx.stop_propagation();
                }
            }))
    }

    pub(super) fn hold_bounds(
        &self,
        site: ActionSite,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let input = HoldInput::Pointer(site);
        self.tools
            .actions
            .reactions
            .hold
            .charge
            .press()
            .filter(|press| press.input == input)?;
        let view = cx.weak_entity();
        Some(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let moving = view.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && !bounds.contains(&event.position) {
                            let _ = moving.update(cx, |view, cx| view.cancel_press(input, cx));
                        }
                    });
                    window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let _ = view.update(cx, |view, cx| view.cancel_press(input, cx));
                        }
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    fn begin_reaction_hold(
        &mut self,
        input: HoldInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.video_shortcuts_available()
            || self.tools.actions.reactions.hold.charge.press().is_some()
        {
            return false;
        }
        let at = Instant::now();
        self.tools.actions.reactions.hold.charge = Charge::Pressing(Press {
            input,
            at,
            _deadline: cx.spawn_in(window, async move |view, cx| {
                cx.background_executor()
                    .timer(TAP.saturating_sub(at.elapsed()))
                    .await;
                let _ = view.update_in(cx, |_, _, cx| cx.notify());
                cx.background_executor()
                    .timer(HOLD.saturating_sub(at.elapsed()))
                    .await;
                let _ = view.update_in(cx, |view, window, cx| {
                    if view.tools.actions.reactions.hold.key_release.is_none() {
                        view.release_reaction_hold(input, Some(HOLD), window, cx);
                    }
                });
            }),
        });
        cx.notify();
        true
    }

    fn release_reaction_hold(
        &mut self,
        input: HoldInput,
        elapsed: Option<Duration>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(press) = self
            .tools
            .actions
            .reactions
            .hold
            .charge
            .press()
            .filter(|press| press.input == input)
        else {
            return;
        };
        let elapsed = elapsed.unwrap_or_else(|| press.at.elapsed());
        if !window.is_window_active() && !self.player_window.in_pip() {
            self.cancel_triple_hold(cx);
            return;
        }
        match release_for(elapsed) {
            Release::Like => {
                self.tools.actions.reactions.hold.charge = Charge::Idle;
                self.run_video_change(Change::ToggleLike, window, cx);
                cx.notify();
            }
            Release::Triple => {
                let key = self.tools.actions.reactions.hold.key.take();
                self.tools.actions.reactions.hold.charge = Charge::Idle;
                if !self.relation().is_some_and(Relation::tripled) {
                    self.run_video_change(Change::Triple, window, cx);
                }
                self.tools.actions.reactions.hold.key = key;
                cx.notify();
            }
            Release::Cancel => self.clear_charge(cx),
        }
    }

    fn cancel_press(&mut self, input: HoldInput, cx: &mut Context<Self>) {
        if self
            .tools
            .actions
            .reactions
            .hold
            .charge
            .press()
            .is_some_and(|press| press.input == input)
        {
            self.clear_charge(cx);
        }
    }

    pub(in crate::detail) fn begin_like_shortcut(
        &mut self,
        key: &str,
        is_held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.tools.actions.reactions.hold;
        if state.key.as_deref() == Some(key) {
            if state.key_release.take().is_some() {
                let input = state
                    .charge
                    .press()
                    .filter(|press| press.at.elapsed() >= HOLD)
                    .map(|press| press.input);
                if let Some(input) = input {
                    self.release_reaction_hold(input, Some(HOLD), window, cx);
                } else {
                    cx.notify();
                }
            }
            return;
        }
        if !is_held && state.key.is_none() && self.begin_reaction_hold(HoldInput::Key, window, cx) {
            self.tools.actions.reactions.hold.key = Some(key.to_owned());
        }
    }

    pub(in crate::detail) fn release_like_shortcut(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let state = &mut self.tools.actions.reactions.hold;
        if state.key.as_deref() != Some(key) {
            return false;
        }
        let at = Instant::now();
        let press = state
            .charge
            .press()
            .map(|press| (press.input, at.saturating_duration_since(press.at)));
        if cx.compositor_name() == "X11" {
            let task = cx.spawn_in(window, async move |view, cx| {
                cx.background_executor()
                    .timer(crate::ui::player::input::X11_RELEASE_DELAY)
                    .await;
                let _ = view.update_in(cx, |view, window, cx| {
                    view.finish_reaction_key(press, window, cx)
                });
            });
            state.key_release = Some(PendingKeyRelease { at, _task: task });
        } else {
            self.finish_reaction_key(press, window, cx);
        }
        true
    }

    fn finish_reaction_key(
        &mut self,
        press: Option<(HoldInput, Duration)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.tools.actions.reactions.hold;
        state.key.take();
        state.key_release.take();
        if let Some((input, elapsed)) = press {
            self.release_reaction_hold(input, Some(elapsed), window, cx);
        }
    }

    pub(in crate::detail) fn cancel_triple_hold(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.tools.actions.reactions.hold;
        state.key.take();
        state.key_release.take();
        self.clear_charge(cx);
    }

    fn clear_charge(&mut self, cx: &mut Context<Self>) {
        if self
            .tools
            .actions
            .reactions
            .hold
            .charge
            .cancel(Instant::now(), cx.reduce_motion())
        {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brief_like_does_not_show_combo_charge() {
        let at = Instant::now();
        let mut charge = Charge::Pressing(Press {
            input: HoldInput::Pointer(ActionSite::Video),
            at,
            _deadline: Task::ready(()),
        });
        let released = at + Duration::from_millis(299);
        let frame = charge.frame(false, released);
        assert_eq!(frame.map(|frame| frame.progress), None);
        assert!(charge.cancel(released, false));
        assert!(charge.frame(false, released).is_none());
    }

    #[test]
    fn holding_like_fills_from_the_tap_boundary_to_the_combo_deadline() {
        let at = Instant::now();
        let charge = Charge::Pressing(Press {
            input: HoldInput::Key,
            at,
            _deadline: Task::ready(()),
        });
        let initial = charge.frame(false, at + TAP).unwrap();
        assert_eq!(initial.progress, 0.);
        assert_eq!(charge.frame(false, at + HOLD).unwrap().progress, 1.);
    }

    #[test]
    fn like_press_only_counts_as_a_tap_before_300_ms() {
        assert_eq!(release_for(Duration::from_millis(299)), Release::Like);
        assert_eq!(release_for(Duration::from_millis(300)), Release::Cancel);
        assert_eq!(release_for(Duration::from_millis(1099)), Release::Cancel);
        assert_eq!(release_for(Duration::from_millis(1100)), Release::Triple);
    }
}
