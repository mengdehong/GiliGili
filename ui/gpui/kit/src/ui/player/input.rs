use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, ClickEvent, FocusHandle, KeyBinding, KeyContext, KeyDownEvent, KeyUpEvent, Keystroke,
    ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, Window, component::WindowExt,
};

use ui_core::shortcuts::{PLAYBACK_SPACE, Shortcut, ShortcutBindings, release_key};

#[cfg(test)]
use super::volume::STEP;

const POPOVER_CONTENT: &str = "PopoverContent";
pub const CONTROL_POPOVER: &str = "PlayerControlPopover";

pub const X11_RELEASE_DELAY: Duration = Duration::from_millis(20);

#[derive(gpui_kit::Action, Clone, PartialEq)]
#[action(no_json)]
pub struct FullscreenTab(pub bool);

pub const HIDDEN_CONTROLS: &str = "HiddenPlayerControls";

pub fn bind_fullscreen_tabs(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", FullscreenTab(false), Some(HIDDEN_CONTROLS)),
        KeyBinding::new("shift-tab", FullscreenTab(true), Some(HIDDEN_CONTROLS)),
    ]);
}

pub fn focus_revealed_controls(backwards: bool, window: &Window, cx: &App) {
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
pub enum FullscreenMode {
    Native,
    InApp,
}

impl FullscreenMode {
    pub fn active(mode: Option<Self>, window: &Window) -> bool {
        match mode {
            Some(Self::InApp) => true,
            Some(Self::Native) => window.is_fullscreen(),
            None => false,
        }
    }

    pub fn sync(mode: &mut Option<Self>, window: &Window) {
        if *mode == Some(Self::Native)
            && !window.is_fullscreen_transitioning()
            && !window.is_fullscreen()
        {
            *mode = None;
        }
    }

    pub fn toggle(mode: &mut Option<Self>, target: Self, window: &Window) {
        if Self::active(*mode, window) {
            if mode.take() == Some(Self::Native) {
                window.toggle_fullscreen();
            }
        } else if target == Self::Native && !window.is_fullscreen() {
            *mode = Some(Self::Native);
            window.toggle_fullscreen();
        } else {
            *mode = Some(Self::InApp);
        }
    }
}

pub fn playback_character(key: &Keystroke) -> bool {
    let modifiers = key.modifiers;
    !modifiers.platform
        && !modifiers.control
        && !modifiers.alt
        && !modifiers.function
        && release_key(key).chars().count() == 1
}

pub fn editing_input(window: &Window) -> bool {
    !player_shortcuts_allowed(&window.context_stack())
}

pub fn player_shortcuts_allowed(contexts: &[KeyContext]) -> bool {
    !contexts.iter().any(|context| {
        context.contains("Input") || context.contains(POPOVER_CONTENT) || modal_or_menu(context)
    })
}

pub fn control_shortcuts_allowed(contexts: &[KeyContext]) -> bool {
    PlaybackSpace::for_focus(contexts) == PlaybackSpace::Playback
}

fn modal_or_menu(context: &KeyContext) -> bool {
    ["Modal", "Dialog", "PopupMenu", "Sheet", "AppMenuBar"]
        .iter()
        .any(|id| context.contains(id))
}

#[derive(Debug, PartialEq, Eq)]
enum PlaybackSpace {
    PassThrough,
    Reserved,
    Playback,
}

impl PlaybackSpace {
    fn for_focus(contexts: &[KeyContext]) -> Self {
        if contexts.iter().any(|context| context.contains("Input")) {
            return Self::PassThrough;
        }
        let mut popovers = contexts
            .iter()
            .rev()
            .filter(|context| context.contains(POPOVER_CONTENT) || context.contains(CONTROL_POPOVER));
        let unrelated = popovers.next().is_some_and(|context| context.contains(POPOVER_CONTENT))
            && popovers.next().is_none_or(|context| !context.contains(CONTROL_POPOVER));
        if unrelated || contexts.iter().any(modal_or_menu) {
            Self::Reserved
        } else {
            Self::Playback
        }
    }

    fn capture(keystroke: &Keystroke, in_pip: bool, window: &mut Window, cx: &mut App) -> Self {
        if in_pip || keystroke.key != PLAYBACK_SPACE || keystroke.modifiers.modified() {
            return Self::PassThrough;
        }
        let decision = Self::for_focus(&window.context_stack());
        if decision != Self::PassThrough {
            window.prevent_default();
            cx.stop_propagation();
        }
        decision
    }
}

pub fn focus_after_pointer(event: &ClickEvent, stage: &FocusHandle, window: &mut Window, cx: &mut App) {
    if matches!(event, ClickEvent::Mouse(_)) {
        window.focus(stage, cx);
    }
}

pub fn keep_player_focus_on_pointer(
    stage: FocusHandle,
) -> impl Fn(&gpui_kit::MouseDownEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| {
        if !window.default_prevented() {
            window.focus(&stage, cx);
            window.prevent_default();
        }
    }
}

#[derive(Default)]
pub struct PressedKeys {
    x11: HashMap<String, KeyPress>,
}

enum KeyPress {
    Down,
    Released(Instant),
}

impl PressedKeys {
    pub fn capture_playback_space_down(
        &mut self,
        event: &KeyDownEvent,
        in_pip: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        PlaybackSpace::capture(&event.keystroke, in_pip, window, cx) == PlaybackSpace::Playback
            && !window.has_active_dialog(cx)
            && ShortcutBindings::resolve(&event.keystroke, cx) == Some(Shortcut::PlayPause)
            && self.accept(event, Shortcut::PlayPause, cx)
    }

    pub fn capture_playback_space_up(
        &mut self,
        event: &KeyUpEvent,
        in_pip: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if PlaybackSpace::capture(&event.keystroke, in_pip, window, cx) != PlaybackSpace::PassThrough {
            self.release(event);
        }
    }

    pub fn accept(&mut self, event: &KeyDownEvent, shortcut: Shortcut, cx: &App) -> bool {
        if matches!(
            shortcut,
            Shortcut::VolumeUp | Shortcut::VolumeDown | Shortcut::SeekBackward | Shortcut::SeekForward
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

    pub fn release(&mut self, event: &KeyUpEvent) -> bool {
        let Some(press) = self.x11.get_mut(release_key(&event.keystroke)) else {
            return false;
        };
        *press = KeyPress::Released(Instant::now());
        true
    }

    pub fn clear(&mut self) {
        self.x11.clear();
    }
}

pub fn on_touch_drag_cancel(window: &mut Window, cancel: impl Fn(&mut Window, &mut App) + 'static) {
    window.on_mouse_event(move |event: &gpui_kit::TouchDragEvent, phase, window, cx| {
        if phase.capture() && event.phase == TouchPhase::Cancelled {
            cancel(window, cx);
        }
    });
}

#[derive(Default)]
pub(super) enum TouchPan {
    #[default]
    Idle,
    Seek(f64),
    Brightness,
    Volume,
}

#[derive(Debug, PartialEq)]
pub enum TouchSeek {
    Preview(f64),
    Commit(f64),
}

#[derive(Debug, PartialEq)]
pub(super) enum TouchAction {
    Brightness(f32),
    Seek(TouchSeek),
    Volume(f32),
}

impl TouchPan {
    pub fn update(
        &mut self,
        event: &ScrollEvent,
        size: [f32; 2],
        position: Option<f64>,
    ) -> Option<TouchAction> {
        let [width, height] = size;
        if event.source != ScrollSource::Touch
            || event.touch_phase == TouchPhase::Cancelled
            || width <= 0.
            || height <= 0.
        {
            *self = Self::Idle;
            return None;
        }
        let ScrollDelta::Pixels(delta) = event.delta else {
            return None;
        };
        if event.touch_phase == TouchPhase::Started {
            *self = if delta.x.abs() > delta.y.abs() {
                position.map(Self::Seek).unwrap_or_default()
            } else if f32::from(event.position.x) >= width / 2. && delta.y != gpui_kit::Pixels::ZERO {
                Self::Volume
            } else if delta.y != gpui_kit::Pixels::ZERO {
                Self::Brightness
            } else {
                Self::Idle
            };
        }
        let ended = event.touch_phase == TouchPhase::Ended;
        let action = match self {
            Self::Idle => None,
            Self::Brightness => (delta.y != gpui_kit::Pixels::ZERO)
                .then(|| TouchAction::Brightness(-f32::from(delta.y) / height)),
            Self::Volume => (delta.y != gpui_kit::Pixels::ZERO)
                .then(|| TouchAction::Volume(-f32::from(delta.y) / height * 100.)),
            Self::Seek(target) => {
                *target += f64::from(f32::from(delta.x) / width) * 90.;
                Some(TouchAction::Seek(if ended {
                    TouchSeek::Commit(*target)
                } else {
                    TouchSeek::Preview(*target)
                }))
            }
        };
        if ended {
            *self = Self::Idle;
        }
        action
    }
}

pub use media_core::playback::ScrollAction;

pub fn scroll_action(event: &ScrollEvent, size: [f32; 2]) -> Option<ScrollAction> {
    if event.source == ScrollSource::Touch || event.modifiers.modified() {
        return None;
    }
    match event.delta {
        ScrollDelta::Lines(delta) => ScrollAction::lines(delta.x, delta.y),
        ScrollDelta::Pixels(delta) => ScrollAction::points(delta.x.into(), delta.y.into(), size),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, TestDispatcher};

    #[test]
    fn a_native_exit_does_not_claim_the_next_window_fullscreen() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.add_empty_window().update(|window, _| {
            let mut mode = None;
            FullscreenMode::toggle(&mut mode, FullscreenMode::Native, window);
            window.toggle_fullscreen();
            FullscreenMode::sync(&mut mode, window);
            window.toggle_fullscreen();
            assert!(!FullscreenMode::active(mode, window));
        });
    }

    #[test]
    fn player_returns_to_the_existing_window_fullscreen_state() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.add_empty_window().update(|window, _| {
            for already_fullscreen in [false, true] {
                if already_fullscreen {
                    window.toggle_fullscreen();
                }
                for target in [FullscreenMode::Native, FullscreenMode::InApp] {
                    let mut mode = None;
                    assert!(!FullscreenMode::active(mode, window));
                    FullscreenMode::toggle(&mut mode, target, window);
                    assert!(FullscreenMode::active(mode, window));
                    assert_eq!(
                        window.is_fullscreen(),
                        already_fullscreen || target == FullscreenMode::Native
                    );
                    FullscreenMode::toggle(&mut mode, FullscreenMode::Native, window);
                    assert!(!FullscreenMode::active(mode, window));
                    assert_eq!(window.is_fullscreen(), already_fullscreen);
                }
            }
        });
    }

    #[test]
    fn touch_pan_commits_only_on_release_and_ignores_momentum() {
        use gpui_kit::{point, px};
        use TouchPhase::*;
        let mut pan = TouchPan::default();
        let mut step = |phase, x, y, start, position| {
            pan.update(
                &ScrollEvent {
                    source: ScrollSource::Touch,
                    touch_phase: phase,
                    position: point(px(start), px(10.)),
                    delta: ScrollDelta::Pixels(point(px(x), px(y))),
                    ..Default::default()
                },
                [400., 200.],
                position,
            )
        };
        assert_eq!(
            step(Started, 100., 0., 50., Some(10.)),
            Some(TouchAction::Seek(TouchSeek::Preview(32.5)))
        );
        assert_eq!(
            step(Ended, 100., 0., 50., Some(11.)),
            Some(TouchAction::Seek(TouchSeek::Commit(55.)))
        );
        assert_eq!(step(Moved, 20., 0., 50., Some(12.)), None);
        assert_eq!(
            step(Started, -100., 0., 50., Some(30.)),
            Some(TouchAction::Seek(TouchSeek::Preview(7.5)))
        );
        assert_eq!(step(Cancelled, 0., 0., 50., None), None);
        assert_eq!(step(Ended, 0., 0., 50., Some(30.)), None);
        assert_eq!(step(Started, 100., 0., 300., None), None);
        for position in [None, Some(10.)] {
            assert_eq!(step(Started, 0., -50., 50., position), Some(TouchAction::Brightness(0.25)));
            assert_eq!(step(Moved, 0., 50., 300., position), Some(TouchAction::Brightness(-0.25)));
            assert_eq!(step(Cancelled, 0., 0., 300., position), None);
            assert_eq!(step(Moved, 0., -50., 300., position), None);
            assert_eq!(step(Started, 0., -50., 300., position), Some(TouchAction::Volume(25.)));
            assert_eq!(step(Moved, 0., 50., 50., position), Some(TouchAction::Volume(-25.)));
            assert_eq!(step(Ended, 0., 0., 300., position), None);
            assert_eq!(step(Moved, 0., -50., 300., position), None);
        }
    }

    #[test]
    fn vertical_wheel_changes_volume_and_horizontal_wheel_seeks() {
        let wheel = |x, y| ScrollEvent {
            delta: ScrollDelta::Lines(gpui_kit::point(x, y)),
            source: ScrollSource::Wheel,
            ..Default::default()
        };
        assert!(
            matches!(scroll_action(&wheel(0., 1.), [400., 200.]), Some(ScrollAction::Volume(delta)) if delta == STEP)
        );
        assert!(
            matches!(scroll_action(&wheel(-1., 0.), [400., 200.]), Some(ScrollAction::Seek(delta)) if delta < 0.)
        );
    }

    #[test]
    fn unavailable_playback_actions_reserve_only_character_keys() {
        for key in ["c", "l", "shift-q", "/", "comma", "period"] {
            assert!(playback_character(&Keystroke::parse(key).unwrap()), "{key}");
        }
        for key in ["enter", "space", "up", "shift-right", "ctrl-c", "alt-l"] {
            assert!(!playback_character(&Keystroke::parse(key).unwrap()), "{key}");
        }
    }

    #[test]
    fn playback_space_allows_player_popovers_but_does_not_toggle_behind_menus() {
        let context = |name| KeyContext::parse(name).unwrap();
        let player = context("Global PlayerPage");
        let stage = [player.clone(), context("Player LivePlayer")];
        assert_eq!(PlaybackSpace::for_focus(&stage), PlaybackSpace::Playback);

        let mut popover = vec![player, context("VideoPage"), context("PlayerControls")];
        popover.extend([context("Popover"), context(POPOVER_CONTENT)]);
        assert_eq!(PlaybackSpace::for_focus(&popover), PlaybackSpace::Reserved);

        popover.insert(3, context(CONTROL_POPOVER));
        assert_eq!(PlaybackSpace::for_focus(&popover), PlaybackSpace::Playback);

        for overlay in ["Dialog", "PopupMenu", "Sheet", "Modal", "AppMenuBar", POPOVER_CONTENT] {
            let mut stack = popover.clone();
            stack.push(context(overlay));
            assert_eq!(PlaybackSpace::for_focus(&stack), PlaybackSpace::Reserved);
        }

        popover.push(context("Input"));
        assert_eq!(PlaybackSpace::for_focus(&popover), PlaybackSpace::PassThrough);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn pointer_clicks_on_chrome_and_lists_keep_player_focus_without_blocking_inputs() {
        use std::{cell::Cell, rc::Rc};

        use gpui_kit::{
            Context, Entity, Focusable, Modifiers, Render,
            component::{
                Root,
                button::Button,
                input::{Input, InputState},
            },
            div,
            prelude::*,
            px,
            test::TestWindowExt,
        };

        struct Page {
            workspace_focus: FocusHandle,
            player_focus: FocusHandle,
            list_focus: FocusHandle,
            popover_focus: FocusHandle,
            input: Entity<InputState>,
            clicks: Rc<Cell<usize>>,
        }

        impl Render for Page {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let clicks = self.clicks.clone();
                div()
                    .id("workspace")
                    .size_full()
                    .flex()
                    .flex_col()
                    .track_focus(&self.workspace_focus)
                    .on_any_mouse_down(keep_player_focus_on_pointer(self.player_focus.clone()))
                    .child(
                        div()
                            .debug_selector(|| "titlebar".into())
                            .h(px(36.))
                            .w_full(),
                    )
                    .child(
                        div()
                            .id("player")
                            .h(px(80.))
                            .w_full()
                            .track_focus(&self.player_focus),
                    )
                    .child(
                        div()
                            .id("list-pane")
                            .flex_1()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .p_2()
                            .track_focus(&self.list_focus)
                            .on_any_mouse_down(keep_player_focus_on_pointer(
                                self.player_focus.clone(),
                            ))
                            .child(
                                Button::new("list-action")
                                    .label("点赞")
                                    .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
                            )
                            .child(Input::new(&self.input).id("comment-input"))
                            .child(
                                div()
                                    .id("nested-popover")
                                    .debug_selector(|| "nested-popover".into())
                                    .h(px(28.))
                                    .w_full()
                                    .track_focus(&self.popover_focus),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "comment-body".into())
                                    .h(px(40.))
                                    .w_full(),
                            ),
                    )
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let workspace_focus = app.update(|cx| cx.focus_handle());
        let player_focus = app.update(|cx| cx.focus_handle());
        let list_focus = app.update(|cx| cx.focus_handle());
        let popover_focus = app.update(|cx| cx.focus_handle());
        let clicks = Rc::new(Cell::new(0));
        let mut field = None;
        let (_, cx) = app.add_window_view(|window, cx| {
            let input = cx.new(|cx| InputState::new(window, cx));
            field = Some(input.clone());
            let page = cx.new(|_| Page {
                workspace_focus: workspace_focus.clone(),
                player_focus: player_focus.clone(),
                list_focus: list_focus.clone(),
                popover_focus: popover_focus.clone(),
                input,
                clicks: clicks.clone(),
            });
            Root::new(page, window, cx)
        });
        cx.run_until_parked();
        let field = field.unwrap();
        let input_focus = cx.update(|_, cx| field.read(cx).focus_handle(cx));
        cx.update(|window, cx| {
            window.focus(&player_focus, cx);
            window.render_frame(cx);
            assert!(player_focus.is_focused(window));
        });
        let titlebar = cx.debug_bounds("titlebar").unwrap().center();
        let nested_popover = cx.debug_bounds("nested-popover").unwrap().center();
        let comment_body = cx.debug_bounds("comment-body").unwrap().center();

        cx.simulate_click(titlebar, Modifiers::default());
        cx.update(|window, _| {
            assert!(player_focus.is_focused(window));
            assert!(!workspace_focus.is_focused(window));
        });

        cx.simulate_click(comment_body, Modifiers::default());
        cx.update(|window, _| {
            assert!(player_focus.is_focused(window));
            assert!(!list_focus.is_focused(window));
        });

        cx.simulate_click(nested_popover, Modifiers::default());
        cx.update(|window, _| {
            assert!(popover_focus.is_focused(window));
            assert!(!player_focus.is_focused(window));
        });

        cx.simulate_click(comment_body, Modifiers::default());
        cx.update(|window, _| {
            assert!(player_focus.is_focused(window));
            assert!(!popover_focus.is_focused(window));
        });

        cx.update(|window, cx| {
            window.click("list-action", cx);
            assert_eq!(clicks.get(), 1);
            assert!(player_focus.is_focused(window));
            assert!(!list_focus.is_focused(window));

            window.click("comment-input", cx);
            assert!(input_focus.is_focused(window));
            assert!(!player_focus.is_focused(window));
        });

        cx.simulate_click(comment_body, Modifiers::default());
        cx.update(|window, _| {
            assert!(player_focus.is_focused(window));
            assert!(!input_focus.is_focused(window));
        });

        cx.update(|window, cx| {
            window.click("comment-input", cx);
            assert!(input_focus.is_focused(window));
        });

        cx.simulate_click(titlebar, Modifiers::default());
        cx.update(|window, _| {
            assert!(player_focus.is_focused(window));
            assert!(!input_focus.is_focused(window));
        });

        cx.update(|window, cx| {
            window.focus(&list_focus, cx);
            assert!(list_focus.is_focused(window));
        });
    }
}
