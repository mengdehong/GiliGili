use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, ClickEvent, FocusHandle, KeyBinding, KeyDownEvent, KeyUpEvent, Keystroke, ScrollDelta,
    ScrollEvent, ScrollSource, Window,
};

use crate::shortcuts::{PLAYBACK_SPACE, Shortcut, release_key};

use super::volume::STEP;

pub(crate) const X11_RELEASE_DELAY: Duration = Duration::from_millis(20);

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
pub(crate) struct FullscreenTab(pub(crate) bool);

pub(crate) const HIDDEN_CONTROLS: &str = "HiddenPlayerControls";

pub(crate) fn bind_fullscreen_tabs(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", FullscreenTab(false), Some(HIDDEN_CONTROLS)),
        KeyBinding::new("shift-tab", FullscreenTab(true), Some(HIDDEN_CONTROLS)),
    ]);
}

pub(crate) fn focus_revealed_controls(backwards: bool, window: &Window, cx: &App) {
    let focus = window.focused(cx);
    crate::ui::after_next_draw(window, move |window, cx| {
        if window.focused(cx) == focus {
            if backwards {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FullscreenMode {
    Native,
    InApp,
}

impl FullscreenMode {
    pub(crate) fn active(mode: Option<Self>, window: &Window) -> bool {
        mode == Some(Self::InApp) || window.is_fullscreen()
    }

    pub(crate) fn toggle(mode: &mut Option<Self>, target: Self, window: &Window) {
        if Self::active(*mode, window) {
            *mode = None;
            if window.is_fullscreen() {
                window.toggle_fullscreen();
            }
        } else {
            *mode = Some(target);
            if target == Self::Native {
                window.toggle_fullscreen();
            }
        }
    }
}

pub(crate) fn editing_input(window: &Window) -> bool {
    window.context_stack().iter().any(|context| {
        [
            "Input",
            "Modal",
            "Dialog",
            "PopupMenu",
            "PopoverContent",
            "Sheet",
        ]
        .iter()
        .any(|id| context.contains(id))
    })
}

pub(crate) fn playback_space(keystroke: &Keystroke, window: &Window) -> bool {
    keystroke.key == PLAYBACK_SPACE
        && !keystroke.modifiers.modified()
        && !crate::shortcuts::has_context(window, "Input")
}

pub(crate) fn focus_after_pointer(
    event: &ClickEvent,
    stage: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if matches!(event, ClickEvent::Mouse(_)) {
        window.focus(stage, cx);
    }
}

#[derive(Default)]
pub(crate) struct PressedKeys {
    x11: HashMap<String, KeyPress>,
}

enum KeyPress {
    Down,
    Released(Instant),
}

impl PressedKeys {
    pub(crate) fn accept(&mut self, event: &KeyDownEvent, shortcut: Shortcut, cx: &App) -> bool {
        if matches!(
            shortcut,
            Shortcut::VolumeUp
                | Shortcut::VolumeDown
                | Shortcut::SeekBackward
                | Shortcut::SeekForward
        ) {
            return true;
        }
        if shortcut == Shortcut::Pip || cx.compositor_name() != "X11" {
            return !event.is_held;
        }
        let now = Instant::now();
        self.x11.retain(|_, press| match press {
            KeyPress::Down => true,
            KeyPress::Released(at) => now.duration_since(*at) < X11_RELEASE_DELAY,
        });
        self.x11
            .insert(release_key(&event.keystroke).to_owned(), KeyPress::Down)
            .is_none()
    }

    pub(crate) fn release(&mut self, event: &KeyUpEvent) -> bool {
        let Some(press) = self.x11.get_mut(release_key(&event.keystroke)) else {
            return false;
        };
        *press = KeyPress::Released(Instant::now());
        true
    }

    pub(crate) fn clear(&mut self) {
        self.x11.clear();
    }
}

pub(crate) enum ScrollAction {
    Volume(f32),
    Seek(f64),
}

impl ScrollAction {
    pub(crate) fn from_event(
        event: &ScrollEvent,
        wheel_volume: bool,
        size: [f32; 2],
    ) -> Option<Self> {
        if event.source == ScrollSource::Touch || event.modifiers.modified() {
            return None;
        }
        match event.delta {
            ScrollDelta::Lines(delta) if delta.x.abs() > delta.y.abs() => {
                Some(Self::Seek(f64::from(delta.x) * 0.75))
            }
            ScrollDelta::Lines(delta) if wheel_volume && delta.y != 0. => {
                Some(Self::Volume(delta.y.signum() * STEP))
            }
            ScrollDelta::Pixels(delta) => {
                let [x, y] = [f32::from(delta.x), f32::from(delta.y)];
                if x.abs() > y.abs() && size[0] > 0. {
                    Some(Self::Seek(f64::from(x / size[0]) * 90.))
                } else if y != 0. && size[1] > 0. {
                    Some(Self::Volume(y / size[1] * 200.))
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}
