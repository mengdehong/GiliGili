use std::time::{Duration, Instant};

use gpui_kit::{App, Context, Task, CursorVisibility, Div, Pixels, Window, div, prelude::*, px};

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

    pub fn suspend(&mut self, cx: &App) {
        self.cursor.restore(cx);
        self.wake.take();
        self.cancel_pan();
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
        self.cursor.sync(previous, self.visibility, hide_cursor, window, cx);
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
    fn step_volume(&mut self, delta: f32, window: &mut Window, cx: &mut Context<Self>) -> u16;
    fn hint(&mut self) -> &mut super::Hint;

    fn show_hint(&mut self, text: impl Into<String>, window: &Window, cx: &mut Context<Self>) {
        *self.hint() = super::Hint::show(Self::hint, text, window, cx);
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
        let hint = match self.controls_overlay().pan.update(event, size, position)? {
            TouchAction::Seek(seek) => return Some(seek),
            TouchAction::Brightness(_) if audio_only => return None,
            TouchAction::Brightness(delta) => self.controls_overlay().brightness.adjust(delta),
            TouchAction::Volume(delta) => format!("音量 {}%", self.step_volume(delta, window, cx)),
        };
        self.show_hint(hint, window, cx);
        None
    }
}

#[derive(Default)]
pub struct PlayerCursor {
    pub hovered: bool,
    hidden: bool,
}

impl PlayerCursor {
    pub fn sync(
        &mut self,
        previous: Visibility,
        current: Visibility,
        hide_cursor: bool,
        window: &Window,
        cx: &App,
    ) {
        if current.shown()
            || !hide_cursor
            || !self.hovered
            || !window.is_window_active()
            || !window.is_window_hovered()
            || window.last_input_was_touch()
        {
            self.restore(cx);
        } else if matches!(previous, Visibility::Grace(_)) && cx.is_cursor_visible() {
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

use crate::ui::{
    Palette,
    nsh_host::{self, Surface, Widget},
};
use ui_nsh_widgets::player::{self as widgets, Control};
use gpui_kit::{AnyElement, IntoElement};

#[derive(PartialEq)]
struct Scrim(f32);
impl Widget for Scrim {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        view().w_full().h(px(self.0)).child(widgets::bottom_scrim(self.0))
    }
}

pub fn bottom_scrim(height: f32) -> Div {
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h(px(height))
        .child(Surface {
            id: "player-bottom-scrim".into(),
            model: Scrim(height),
            palette: Palette::DARK,
            slots: vec![],
        })
}

#[derive(PartialEq)]
struct Group {
    controls: Vec<Control>,
    gap: f32,
}
impl Widget for Group {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        widgets::control_group(&self.controls, self.gap, nsh_host::desktop_scale(), |i| {
            nsh_host::slot(i).absolute().inset_0().size_full()
        })
    }
}

pub struct Buttons {
    id: &'static str,
    group: Group,
    slots: Vec<AnyElement>,
}
impl Buttons {
    pub fn new(id: &'static str, gap: f32) -> Self {
        Self {
            id,
            group: Group { controls: Vec::new(), gap },
            slots: Vec::new(),
        }
    }
    pub fn push(&mut self, control: Control, target: impl IntoElement) {
        self.group.controls.push(control);
        self.slots.push(target.into_any_element());
    }
    pub fn render(self) -> Div {
        let width = self.group.controls.iter().map(|c| c.width).sum::<f32>()
            + self.group.gap * self.slots.len().saturating_sub(1) as f32;
        let height = self.group.controls.iter().map(|c| c.height).fold(0., f32::max);
        div()
            .flex_none()
            .w(crate::ui::rem(width))
            .h(crate::ui::rem(height))
            .child(Surface {
                id: self.id.into(),
                model: self.group,
                palette: Palette::DARK,
                slots: self.slots,
            })
    }
}

#[derive(PartialEq)]
struct ListToolbar(widgets::ListTools);

impl Widget for ListToolbar {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        self.0.view(nsh_host::desktop_scale(), |i| {
            nsh_host::slot(i).absolute().inset_0().size_full()
        })
    }
}

pub fn list_toolbar(tools: widgets::ListTools, palette: Palette, slots: Vec<AnyElement>) -> Div {
    div().w_full().flex_none().child(Surface {
        id: "player-list-tools".into(),
        model: ListToolbar(tools),
        palette,
        slots,
    })
}

pub fn list_button(id: &'static str, label: &'static str) -> gpui_kit::component::button::Button {
    use gpui_kit::component::button::{Button, ButtonVariants};
    Button::new(id)
        .ghost()
        .size_full()
        .px_0()
        .rounded(px(4.))
        .accessibility_label(label)
        .tooltip(label)
}

use widgets::timeline::Track;
#[derive(PartialEq)]
struct Progress {
    style: Track,
    played: f32,
    buffered: f32,
}
impl Widget for Progress {
    fn render(&self) -> nsh_core::element::View {
        let Self { style, played, buffered } = *self;
        style.view(move || played, move || buffered)
    }
}

pub fn rail(style: Track, played: f32, buffered: f32, palette: Palette) -> impl IntoElement {
    Surface {
        id: "player-rail".into(),
        model: Progress { style, played, buffered },
        palette,
        slots: vec![],
    }
}

#[derive(PartialEq)]
struct Caption(String, bool);
impl Widget for Caption {
    fn render(&self) -> nsh_core::element::View {
        widgets::timeline::preview_caption(self.0.clone(), nsh_host::desktop_scale(), self.1)
    }
}
pub fn preview_caption(caption: String, center: bool, palette: Palette) -> impl IntoElement {
    Surface {
        id: "preview-label".into(),
        palette,
        model: Caption(caption, center),
        slots: vec![],
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, TestDispatcher, TouchEvent, TouchPhase};

    #[test]
    fn transparent_player_faces_keep_separate_native_actions_on_update() {
        use gpui_kit::{Render, point};
        use ui_nsh_widgets::{icons, player::Face};

        #[derive(Default)]
        struct Transport {
            playing: bool,
            next: usize,
        }
        impl Render for Transport {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let mut group = Buttons::new("transport", 4.);
                let icon = if self.playing { icons::PAUSE } else { icons::PLAY };
                group.push(
                    Control::new(Face::Glyph(icon), 28.),
                    super::super::vod::text_button("toggle", "", cx)
                        .w(crate::ui::rem(28.))
                        .px_0()
                        .accessibility_label("播放")
                        .on_click(cx.listener(|state, _, _, cx| {
                            state.playing = !state.playing;
                            cx.notify();
                        })),
                );
                group.push(
                    Control::new(Face::Glyph(icons::NEXT), 28.),
                    div()
                        .id("next")
                        .size_full()
                        .on_click(cx.listener(|state, _, _, _| state.next += 1)),
                );
                div().w(px(180.)).child(group.render())
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (transport, cx) = app.add_window_view(|_, _| Transport::default());
        for expected in [true, false] {
            cx.run_until_parked();
            cx.simulate_click(point(px(12.), px(12.)), Default::default());
            cx.run_until_parked();
            cx.simulate_click(point(px(46.), px(12.)), Default::default());
            cx.update(|_, cx| {
                let t = transport.read(cx);
                assert_eq!(t.playing, expected);
                assert_eq!(t.next, if expected { 1 } else { 2 });
            });
        }
    }

    #[test]
    fn controls_hide_only_after_the_latest_grace_period() {
        let now = Instant::now();
        let delay = Duration::from_secs(2);
        let grace = Visibility::Held.update(false, false, now);
        let moved = grace.update(false, true, now + Duration::from_secs(1));
        assert!(moved.update(false, false, now + delay).shown());
        assert!(!moved.update(false, false, now + delay + Duration::from_secs(1)).shown());
    }

    #[test]
    fn releasing_a_hold_starts_a_fresh_grace_period() {
        let now = Instant::now();
        let delay = Duration::from_secs(2);
        let held = Visibility::Hidden.update(true, false, now);
        let release = now + delay;
        let grace = held.update(false, false, release);
        assert!(grace.update(false, false, release + Duration::from_secs(1)).shown());
        assert!(!grace.update(false, false, release + delay).shown());
    }

    #[test]
    fn idle_cursor_follows_the_player_and_restores_on_pause() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let cx = app.add_empty_window();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let mut cursor = PlayerCursor::default();
        let grace = Visibility::Grace(Instant::now());
        cx.update(|window, cx| {
            assert!(window.is_window_active());
            cursor.sync(grace, Visibility::Hidden, true, window, cx);
            assert!(cx.is_cursor_visible());
            cursor.hovered = true;
            cursor.sync(grace, Visibility::Hidden, false, window, cx);
            assert!(cx.is_cursor_visible());
            cursor.sync(grace, Visibility::Hidden, true, window, cx);
            assert_eq!(cx.is_cursor_visible(), !window.is_window_hovered());
            cursor.sync(Visibility::Hidden, Visibility::Held, true, window, cx);
            assert!(cx.is_cursor_visible());
        });
        cx.simulate_event(TouchEvent { phase: TouchPhase::Started, ..Default::default() });
        cx.update(|window, cx| {
            assert!(window.last_input_was_touch());
            cursor.sync(grace, Visibility::Hidden, true, window, cx);
            assert!(cx.is_cursor_visible());
        });
        cx.simulate_mouse_move(Default::default(), None, Default::default());
        cx.update(|window, cx| cursor.sync(grace, Visibility::Hidden, true, window, cx));
        cx.deactivate_window();
        cx.update(|window, cx| {
            cursor.sync(Visibility::Hidden, Visibility::Hidden, true, window, cx);
            assert!(cx.is_cursor_visible());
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
}
