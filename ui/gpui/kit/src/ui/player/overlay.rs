use std::time::Duration;

use ui_core::time::FrameInstant as Instant;

use gpui_kit::{
    App, Context, Task, CursorVisibility, Div, Pixels, Window, black, div, linear_color_stop,
    linear_gradient, prelude::*, px,
};

pub use super::shell::ExpandedSidebar;

impl ExpandedSidebar {
    pub fn right(self) -> Pixels {
        px(self.right_offset())
    }
}

#[derive(Clone, Copy, Default)]
pub enum Visibility {
    #[default]
    Held,
    Grace(Instant),
    Hidden,
}

impl Visibility {
    pub fn update(self, held: bool, reveal: bool, now: Instant) -> Self {
        if held {
            Self::Held
        } else if reveal || matches!(self, Self::Held) {
            Self::Grace(now + Duration::from_secs(2))
        } else if matches!(self, Self::Grace(deadline) if deadline <= now) {
            Self::Hidden
        } else {
            self
        }
    }

    pub fn shown(self) -> bool {
        !matches!(self, Self::Hidden)
    }
}

#[derive(Default)]
pub struct ControlsOverlay {
    visibility: Visibility,
    wake: Option<Task<()>>,
    pan: super::input::TouchPan,
    suppress_stage_press: bool,
    pub brightness: super::frame::Brightness,
    pub cursor: PlayerCursor,
    pub strip_hovered: bool,
    pub header_hovered: bool,
}

impl ControlsOverlay {
    pub fn shown(&self) -> bool {
        self.visibility.shown()
    }

    pub fn reset(&mut self, cx: &App) {
        self.cursor.restore(cx);
        *self = Self::default();
    }

    pub fn cancel_pan(&mut self) {
        self.pan = Default::default();
    }

    pub fn capture_stage_press(&mut self, suppress: bool) {
        self.suppress_stage_press = suppress;
    }

    pub fn stage_press_suppressed(&self) -> bool {
        self.suppress_stage_press
    }

    pub fn take_suppressed_stage_press(&mut self) -> bool {
        std::mem::take(&mut self.suppress_stage_press)
    }

    pub fn clear_stage_press(&mut self) {
        self.suppress_stage_press = false;
    }

    pub fn suspend(&mut self, cx: &App) {
        self.cursor.restore(cx);
        self.wake.take();
        self.cancel_pan();
        self.clear_stage_press();
        self.strip_hovered = false;
        self.header_hovered = false;
        self.visibility = Visibility::Held;
    }

    fn hovered(&self, window: &Window) -> bool {
        !window.last_input_was_touch()
            && window.is_window_active()
            && (self.strip_hovered || self.header_hovered)
    }

    fn sync<T: PlayerControls>(
        &mut self,
        held: bool,
        reveal: bool,
        hide_cursor: bool,
        window: &Window,
        cx: &mut Context<T>,
    ) -> bool {
        let now = cx.background_executor().now();
        let previous = self.visibility;
        self.visibility = previous.update(held, reveal, now);
        self.cursor.sync(self.visibility, hide_cursor, window, cx);
        if let Visibility::Grace(deadline) = self.visibility {
            if self.wake.is_none() {
                let remaining = deadline.saturating_duration_since(now);
                self.wake = Some(cx.spawn_in(window, async move |view, cx| {
                    cx.background_executor().timer(remaining).await;
                    let _ = view.update_in(cx, |view, window, cx| {
                        view.controls_overlay().wake.take();
                        view.update_controls(false, window, cx);
                    });
                }));
            }
        } else {
            self.wake.take();
        }
        previous.shown() != self.shown()
    }
}

pub struct ControlPolicy {
    pub held: bool,
    pub hide_cursor: bool,
}

pub trait PlayerControls: Sized + 'static {
    fn controls_overlay(&mut self) -> &mut ControlsOverlay;
    fn control_policy(&self, window: &Window, cx: &App) -> Option<ControlPolicy>;
    fn toggle_playback(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn step_volume(
        &mut self,
        delta: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> super::VolumeHint;
    fn hint(&mut self) -> &mut super::Hint;

    fn show_hint(&mut self, text: impl Into<String>, window: &Window, cx: &mut Context<Self>) {
        *self.hint() = super::Hint::show(Self::hint, text, window, cx);
        cx.notify();
    }

    fn show_volume_hint(&mut self, volume: super::VolumeHint, window: &Window, cx: &mut Context<Self>) {
        *self.hint() = super::Hint::show_volume(Self::hint, volume, window, cx);
        cx.notify();
    }

    fn sync_control_visibility(
        &mut self,
        reveal: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(policy) = self
            .control_policy(window, cx)
            .filter(|_| window.visibility().is_visible() && !window.is_fullscreen_transitioning())
        else {
            self.controls_overlay().suspend(cx);
            return false;
        };
        let controls = self.controls_overlay();
        controls.sync(
            policy.held || controls.hovered(window),
            reveal,
            policy.hide_cursor,
            window,
            cx,
        )
    }

    fn update_controls(&mut self, reveal: bool, window: &Window, cx: &mut Context<Self>) {
        if self.sync_control_visibility(reveal, window, cx) {
            cx.notify();
        }
    }

    fn touch_tap(&mut self, double: bool, window: &mut Window, cx: &mut Context<Self>) {
        if double {
            self.toggle_playback(window, cx);
        } else if self.controls_overlay().shown() {
            let controls = self.controls_overlay();
            controls.visibility = Visibility::Hidden;
            controls.wake.take();
            cx.notify();
        } else {
            self.update_controls(true, window, cx);
        }
    }

    fn touch_scroll(
        &mut self,
        event: &gpui_kit::ScrollEvent,
        size: [f32; 2],
        position: Option<f64>,
        audio_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<super::input::TouchSeek> {
        use super::input::TouchAction;
        window.prevent_default();
        match self.controls_overlay().pan.update(event, size, position)? {
            TouchAction::Seek(seek) => return Some(seek),
            TouchAction::Brightness(_) if audio_only => return None,
            TouchAction::Brightness(delta) => {
                let hint = self.controls_overlay().brightness.adjust(delta);
                self.show_hint(hint, window, cx);
            }
            TouchAction::Volume(delta) => {
                let volume = self.step_volume(delta, window, cx);
                self.show_volume_hint(volume, window, cx);
            }
        }
        None
    }
}

#[derive(Default)]
pub struct PlayerCursor {
    pub hovered: bool,
    hidden: bool,
}

impl PlayerCursor {
    pub fn sync(&mut self, current: Visibility, hide_cursor: bool, window: &Window, cx: &App) {
        if current.shown()
            || !hide_cursor
            || !self.hovered
            || !window.is_window_active()
            || !window.is_window_hovered()
            || window.last_input_was_touch()
        {
            self.restore(cx);
        } else if cx.is_cursor_visible() {
            cx.set_cursor_visibility(CursorVisibility::HiddenUntilMouseMoves);
            self.hidden = !cx.is_cursor_visible();
        }
    }

    pub fn restore(&mut self, cx: &App) {
        if std::mem::take(&mut self.hidden) && !cx.is_cursor_visible() {
            cx.set_cursor_visibility(CursorVisibility::Visible);
        }
    }
}

pub fn restore_after_shortcut(window: &Window, cx: &mut App) {
    if window.is_window_active()
        && window.last_input_was_keyboard()
        && !super::input::editing_input(window)
    {
        cx.defer(|cx| cx.set_cursor_visibility(CursorVisibility::Visible));
    }
}

pub fn bottom_scrim(height: f32) -> Div {
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h(px(height))
        .bg(linear_gradient(
            180.,
            linear_color_stop(black().opacity(0.), 0.),
            linear_color_stop(black().opacity(0.78), 1.),
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, TestDispatcher, TouchEvent, TouchPhase};

    #[test]
    fn controls_hide_only_after_the_latest_or_released_grace_period() {
        let now = Instant::now();
        let delay = Duration::from_secs(2);
        let grace = Visibility::Held.update(false, false, now);
        let moved = grace.update(false, true, now + Duration::from_secs(1));
        assert!(moved.update(false, false, now + delay).shown());
        assert!(!moved.update(false, false, now + delay + Duration::from_secs(1)).shown());

        let held = Visibility::Hidden.update(true, false, now);
        let release = now + delay;
        let grace = held.update(false, false, release);
        assert!(grace.update(false, false, release + Duration::from_secs(1)).shown());
        assert!(!grace.update(false, false, release + delay).shown());
    }

    struct ToggleHarness {
        overlay: ControlsOverlay,
        hint: super::super::Hint,
    }

    impl PlayerControls for ToggleHarness {
        fn controls_overlay(&mut self) -> &mut ControlsOverlay {
            &mut self.overlay
        }

        fn control_policy(&self, _: &Window, _: &App) -> Option<ControlPolicy> {
            Some(ControlPolicy { held: false, hide_cursor: false })
        }

        fn toggle_playback(&mut self, _: &mut Window, _: &mut Context<Self>) {}

        fn step_volume(
            &mut self,
            _: f32,
            _: &mut Window,
            _: &mut Context<Self>,
        ) -> super::super::VolumeHint {
            super::super::VolumeHint { level: 0, limit: 100, muted: false }
        }

        fn hint(&mut self) -> &mut super::super::Hint {
            &mut self.hint
        }
    }

    impl Render for ToggleHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[test]
    fn suspending_on_a_layout_switch_drops_a_hover_the_new_controls_will_not_report() {
        use gpui_kit::component::Root;

        let clock = TestDispatcher::new(0);
        let mut app = TestAppContext::build(clock.clone(), None);
        app.update(gpui_kit::init);
        let (root, cx) = app.add_window_view(|window, cx| {
            Root::new(
                cx.new(|_| ToggleHarness {
                    overlay: ControlsOverlay::default(),
                    hint: super::super::Hint::default(),
                }),
                window,
                cx,
            )
        });
        let view =
            root.read_with(cx, |root, _| root.view().clone().downcast::<ToggleHarness>().unwrap());
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();

        view.update_in(cx, |view, window, cx| {
            view.overlay.strip_hovered = true;
            view.update_controls(false, window, cx);
        });
        assert!(view.read_with(cx, |view, _| view.overlay.shown()));

        view.update_in(cx, |view, window, cx| {
            view.overlay.suspend(cx);
            view.update_controls(true, window, cx);
        });
        clock.advance_clock(Duration::from_secs(3));
        clock.run_until_parked();
        assert!(!view.read_with(cx, |view, _| view.overlay.shown()));
    }

    #[test]
    fn idle_cursor_follows_the_player_and_restores_on_pause() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let cx = app.add_empty_window();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let mut cursor = PlayerCursor::default();
        cx.update(|window, cx| {
            assert!(window.is_window_active());
            cursor.sync(Visibility::Hidden, true, window, cx);
            assert!(cx.is_cursor_visible());
            cursor.hovered = true;
            cursor.sync(Visibility::Hidden, false, window, cx);
            assert!(cx.is_cursor_visible());
            cursor.sync(Visibility::Hidden, true, window, cx);
            assert_eq!(cx.is_cursor_visible(), !window.is_window_hovered());
            cursor.sync(Visibility::Held, true, window, cx);
            assert!(cx.is_cursor_visible());
        });
        cx.simulate_event(TouchEvent { phase: TouchPhase::Started, ..Default::default() });
        cx.update(|window, cx| {
            assert!(window.last_input_was_touch());
            cursor.sync(Visibility::Hidden, true, window, cx);
            assert!(cx.is_cursor_visible());
        });
        cx.simulate_mouse_move(Default::default(), None, Default::default());
        cx.update(|window, cx| cursor.sync(Visibility::Hidden, true, window, cx));
        cx.deactivate_window();
        cx.update(|window, cx| {
            cursor.sync(Visibility::Hidden, true, window, cx);
            assert!(cx.is_cursor_visible());
        });
    }

    #[test]
    fn hidden_cursor_reasserts_after_unexpected_reveal_and_reactivation() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let cx = app.add_empty_window();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let mut cursor = PlayerCursor { hovered: true, hidden: false };
        cx.update(|window, cx| {
            cursor.sync(Visibility::Hidden, true, window, cx);
            assert_eq!(cx.is_cursor_visible(), !window.is_window_hovered());
            cx.set_cursor_visibility(CursorVisibility::Visible);
            assert!(cx.is_cursor_visible());
            cursor.sync(Visibility::Hidden, true, window, cx);
            assert_eq!(cx.is_cursor_visible(), !window.is_window_hovered());
        });
        cx.deactivate_window();
        cx.update(|window, cx| {
            cursor.sync(Visibility::Hidden, true, window, cx);
            assert!(cx.is_cursor_visible());
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx.update(|window, cx| {
            cursor.sync(Visibility::Hidden, true, window, cx);
            assert_eq!(cx.is_cursor_visible(), !window.is_window_hovered());
        });
    }

    #[test]
    fn leaving_the_player_preserves_a_cursor_hidden_by_typing() {
        let app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(|cx| {
            cx.set_cursor_visibility(CursorVisibility::HiddenUntilMouseMoves);
            PlayerCursor::default().restore(cx);
            assert!(!cx.is_cursor_visible());
        });
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum TestPanel {
        Speed,
        Quality,
    }

    impl super::super::menu::MenuPanel for TestPanel {
        fn trigger(self) -> Self {
            self
        }
    }

    struct StagePopoverHarness {
        overlay: ControlsOverlay,
        menu: super::super::menu::ControlMenu<TestPanel>,
        select: gpui_kit::Entity<gpui_kit::component::select::SelectState<Vec<gpui_kit::SharedString>>>,
        stage_clicks: usize,
        speed_holds: usize,
        speed_actions: usize,
    }

    impl StagePopoverHarness {
        fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
            let select = cx.new(|cx| {
                gpui_kit::component::select::SelectState::new(
                    vec!["1080P".into(), "720P".into()],
                    Some(gpui_kit::component::IndexPath::default()),
                    window,
                    cx,
                )
            });
            Self {
                overlay: ControlsOverlay::default(),
                menu: Default::default(),
                select,
                stage_clicks: 0,
                speed_holds: 0,
                speed_actions: 0,
            }
        }

        fn panel_popover(
            &self,
            id: &'static str,
            panel: TestPanel,
            trigger_id: &'static str,
            label: &'static str,
            content: Option<Div>,
            cx: &Context<Self>,
        ) -> gpui_kit::Stateful<Div> {
            let trigger = gpui_kit::component::button::Button::new(trigger_id)
                .label(label)
                .h(px(32.))
                .w(px(72.));
            let popover = self.menu.popover(id, panel, trigger).on_open_change(cx.listener(
                move |view, opening: &bool, _, cx| {
                    if *opening {
                        view.menu.open(panel);
                    } else if view.menu.is_open_for(panel) {
                        view.menu.close();
                    }
                    cx.notify();
                },
            ));
            super::super::menu::render_popover(
                id,
                popover,
                content,
                super::super::menu::MenuActivation::Click::<
                    fn(&mut Self, &super::super::menu::MenuEvent, &mut Window, &mut Context<Self>),
                >,
                cx,
            )
        }
    }

    impl Render for StagePopoverHarness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            use gpui_kit::{
                ClickEvent, MouseButton, MouseDownEvent,
                component::{
                    button::Button,
                    menu::{ContextMenuExt, PopupMenuItem},
                    select::Select,
                },
            };

            let stage = div()
                .id("player-stage")
                .debug_selector(|| "player-stage".into())
                .relative()
                .size_full()
                .capture_any_mouse_down(cx.listener(|view, event: &MouseDownEvent, _, cx| {
                    if event.button == MouseButton::Left {
                        let suppress = view.menu.active().is_some()
                            || gpui_kit::base::GlobalState::is_in_deferred_context(cx);
                        view.overlay.capture_stage_press(suppress);
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|view, _, _, _| {
                        if !view.overlay.stage_press_suppressed() {
                            view.speed_holds += 1;
                        }
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|view, _, _, _| view.overlay.clear_stage_press()),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|view, _, _, _| view.overlay.clear_stage_press()),
                )
                .child(div().id("video-stage").absolute().inset_0().on_click(cx.listener(
                    |view, event: &ClickEvent, _, _| {
                        if matches!(event, ClickEvent::Mouse(_))
                            && view.overlay.take_suppressed_stage_press()
                        {
                            return;
                        }
                        view.stage_clicks += 1;
                    },
                )));

            let stage_menu = div()
                .id("player-stage-context")
                .size_full()
                .child(stage)
                .context_menu(|menu, _, _| menu.item(PopupMenuItem::new("单集循环")))
                .occlude(true);

            let speed = self.panel_popover(
                "speed-popover",
                TestPanel::Speed,
                "speed-trigger",
                "倍速",
                (self.menu.active() == Some(TestPanel::Speed)).then(|| {
                    div().w(px(140.)).child(
                        Button::new("speed-action")
                            .debug_selector(|| "speed-action".into())
                            .label("2.0x")
                            .on_click(cx.listener(|view, _, _, _| {
                                view.speed_actions += 1;
                            })),
                    )
                }),
                cx,
            );
            let quality = self.panel_popover(
                "quality-popover",
                TestPanel::Quality,
                "quality-trigger",
                "画质",
                (self.menu.active() == Some(TestPanel::Quality)).then(|| {
                    div()
                        .w(px(160.))
                        .debug_selector(|| "quality-select-wrap".into())
                        .child(Select::new(&self.select).id("quality-select"))
                }),
                cx,
            );

            div().relative().size_full().child(stage_menu).child(
                div()
                    .id("controls-strip")
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(48.))
                    .block_mouse_except_scroll()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(div().debug_selector(|| "speed-trigger".into()).child(speed))
                    .child(div().debug_selector(|| "quality-trigger".into()).child(quality)),
            )
        }
    }

    #[test]
    fn dismissing_player_overlays_on_stage_does_not_trigger_stage_click_or_hold() {
        use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, component::Root, point};

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (harness, cx) = app.add_window_view(|window, cx| {
            let view = cx.new(|cx| StagePopoverHarness::new(window, cx));
            Root::new(view, window, cx)
        });
        let view = harness
            .read_with(cx, |root, _| root.view().clone().downcast::<StagePopoverHarness>().unwrap());
        let redraw = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
        };
        redraw(cx);
        redraw(cx);

        let blank_stage = point(px(40.), px(40.));
        let speed_trigger = cx.debug_bounds("speed-trigger").unwrap().center();
        let quality_trigger = cx.debug_bounds("quality-trigger").unwrap().center();

        cx.simulate_click(speed_trigger, Modifiers::default());
        redraw(cx);
        assert_eq!(view.read_with(cx, |v, _| v.menu.active()), Some(TestPanel::Speed));

        let speed_action = cx.debug_bounds("speed-action").unwrap().center();
        cx.simulate_click(speed_action, Modifiers::default());
        redraw(cx);
        assert_eq!(
            view.read_with(cx, |v, _| (v.menu.active(), v.speed_actions, v.stage_clicks, v.speed_holds)),
            (Some(TestPanel::Speed), 1, 0, 0)
        );

        cx.simulate_click(blank_stage, Modifiers::default());
        redraw(cx);
        assert_eq!(
            view.read_with(cx, |v, _| (v.menu.active(), v.stage_clicks, v.speed_holds)),
            (None, 0, 0)
        );

        cx.simulate_click(blank_stage, Modifiers::default());
        redraw(cx);
        assert_eq!(view.read_with(cx, |v, _| (v.stage_clicks, v.speed_holds)), (1, 1));

        cx.simulate_click(speed_trigger, Modifiers::default());
        redraw(cx);
        assert_eq!(view.read_with(cx, |v, _| v.menu.active()), Some(TestPanel::Speed));
        cx.simulate_click(quality_trigger, Modifiers::default());
        redraw(cx);
        assert_eq!(
            view.read_with(cx, |v, _| (v.menu.active(), v.stage_clicks)),
            (Some(TestPanel::Quality), 1)
        );

        let select_trigger = cx.debug_bounds("quality-select-wrap").unwrap().center();
        cx.simulate_click(select_trigger, Modifiers::default());
        redraw(cx);
        cx.simulate_click(blank_stage, Modifiers::default());
        redraw(cx);
        assert_eq!(
            view.read_with(cx, |v, _| (v.menu.active(), v.stage_clicks, v.speed_holds)),
            (None, 1, 1)
        );
        assert!(!cx.update(|_, cx| gpui_kit::base::GlobalState::is_in_deferred_context(cx)));

        cx.simulate_click(speed_trigger, Modifiers::default());
        redraw(cx);
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: blank_stage,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(-10.), px(-10.)),
            modifiers: Modifiers::default(),
            click_count: 1,
        });
        redraw(cx);
        assert_eq!(view.read_with(cx, |v, _| (v.menu.active(), v.stage_clicks)), (None, 1));
        cx.simulate_click(blank_stage, Modifiers::default());
        redraw(cx);
        assert_eq!(view.read_with(cx, |v, _| v.stage_clicks), 2);

        let outside_menu = point(px(300.), px(40.));
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Right,
            position: blank_stage,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        });
        redraw(cx);
        cx.simulate_click(outside_menu, Modifiers::default());
        redraw(cx);
        assert_eq!(view.read_with(cx, |v, _| v.stage_clicks), 2);
        cx.simulate_click(outside_menu, Modifiers::default());
        redraw(cx);
        assert_eq!(view.read_with(cx, |v, _| v.stage_clicks), 3);
    }
}
