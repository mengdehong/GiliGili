use std::rc::Rc;

use gpui_kit::{
    App, Div, ElementId, Entity, FocusHandle, Focusable, FontWeight, IntoElement, MouseButton,
    RenderOnce, SharedString, Window,
    assets::IconName,
    base::{
        LogicalStyledExt, Slider, SliderIndicator, SliderThumb, SliderTrack,
        input::{InputEvent, InputState},
        slider::SliderState,
    },
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
    },
    div,
    prelude::*,
    relative, rgb,
};
use ui_core::settings::numeric_value;

use super::{Palette, rem, tabular_numbers};

#[derive(IntoElement)]
pub struct NumericSlider {
    state: Entity<SliderState>,
    label: SharedString,
    id: Option<SharedString>,
    palette: Palette,
    disabled: bool,
    gradient: Option<gpui_kit::AnyElement>,
}

pub fn slider(
    state: &Entity<SliderState>,
    label: impl Into<SharedString>,
    palette: Palette,
) -> NumericSlider {
    NumericSlider {
        state: state.clone(),
        label: label.into(),
        id: None,
        palette,
        disabled: false,
        gradient: None,
    }
}

pub fn adjust_slider(slider: &Entity<SliderState>, target: f32, window: &mut Window, cx: &mut App) {
    slider.update(cx, |state, cx| {
        let target = target.clamp(state.min_value(), state.max_value());
        state.step_thumb(false, target - state.value().end(), window, cx);
    });
}

impl NumericSlider {
    pub fn gradient(mut self, gradient: Div) -> Self {
        self.gradient = Some(gradient.into_any_element());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn accessibility_id(mut self, id: impl Into<SharedString>) -> Self {
        self.id = Some(id.into());
        self
    }
}

impl RenderOnce for NumericSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.state;
        let focus = window
            .use_keyed_state(("numeric-focus", state.entity_id()), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone()
            .tab_stop(!self.disabled);
        let focused = focus.is_focused(window);
        let keyboard = focused && window.last_input_was_keyboard();
        let fill = relative(state.read(cx).percentage().end);
        let accent = rgb(self.palette.panel_accent());
        let rail = rgb(self.palette.panel_ink()).opacity(if self.palette.has_wallpaper() {
            0.32
        } else {
            0.18
        });
        let gradient = self.gradient.is_some();
        let track = self.gradient.unwrap_or_else(|| {
            div()
                .absolute()
                .inset_s(rem(0.), cx)
                .w(fill)
                .h_full()
                .rounded_full()
                .bg(accent)
                .into_any_element()
        });
        let halo = accent.opacity(0.19);
        let ring = cx.theme().ring;
        Slider::new(&state)
            .horizontal()
            .disabled(self.disabled)
            .accessibility_label(self.label)
            .when_some(self.id, |slider, id| slider.accessibility_id(id))
            .when(!self.disabled || focused, |slider| slider.track_focus(&focus))
            .w_full()
            .when(self.disabled, |slider| slider.opacity(0.45))
            .child(
                SliderTrack::new(&state)
                    .disabled(self.disabled)
                    .flex()
                    .items_center()
                    .w_full()
                    .h(rem(26.))
                    .when(!self.disabled, |track| {
                        track.capture_any_mouse_down(move |event, window, cx| {
                            if event.button == MouseButton::Left {
                                focus.focus(window, cx);
                            }
                        })
                    })
                    .child(
                        SliderIndicator::new(&state)
                            .relative()
                            .w_full()
                            .h(rem(4.))
                            .rounded_full()
                            .bg(rail)
                            .child(track)
                            .when(!self.disabled, |track| {
                                track.child(
                                    SliderThumb::new(&state)
                                        .absolute()
                                        .inset_s(fill, cx)
                                        .ms(rem(-10.), cx)
                                        .top(rem(-8.))
                                        .size(rem(20.))
                                        .rounded_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .when(keyboard, |thumb| {
                                            thumb.border_1().border_color(ring).bg(halo)
                                        })
                                        .hover(move |thumb| thumb.bg(halo))
                                        .active(move |thumb| thumb.bg(halo))
                                        .child(
                                            div()
                                                .size(rem(12.))
                                                .flex_none()
                                                .rounded_full()
                                                .bg(accent)
                                                .when(gradient, |dot| {
                                                    dot.border_1()
                                                        .border_color(rgb(self.palette.panel_ink()))
                                                }),
                                        ),
                                )
                            }),
                    ),
            )
    }
}

pub fn reset(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    Button::new(id)
        .small()
        .ghost()
        .icon(IconName::RotateCcw)
        .w(rem(24.))
        .h(rem(26.))
        .px_0()
        .flex_none()
        .tooltip(label.clone())
        .accessibility_label(label)
}

type Commit = dyn Fn(f64, &mut Window, &mut App);

#[derive(IntoElement)]
struct Readout {
    id: ElementId,
    label: SharedString,
    display: SharedString,
    palette: Option<Palette>,
    centered: bool,
    commit: Rc<Commit>,
}

pub fn readout(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    display: impl Into<SharedString>,
    palette: Palette,
    on_commit: impl Fn(f64, &mut Window, &mut App) + 'static,
) -> Div {
    div()
        .flex_none()
        .w(rem(52.))
        .h(rem(26.))
        .font_features(tabular_numbers())
        .child(Readout {
            id: id.into(),
            label: label.into(),
            display: display.into(),
            palette: Some(palette),
            centered: false,
            commit: Rc::new(on_commit),
        })
}

pub fn centered_readout(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    display: impl Into<SharedString>,
    palette: impl Into<Option<Palette>>,
    on_commit: impl Fn(f64, &mut Window, &mut App) + 'static,
) -> Div {
    div()
        .w_full()
        .h(rem(26.))
        .font_features(tabular_numbers())
        .child(Readout {
            id: id.into(),
            label: label.into(),
            display: display.into(),
            palette: palette.into(),
            centered: true,
            commit: Rc::new(on_commit),
        })
}

struct Edit {
    input: Option<Entity<InputState>>,
    trigger: FocusHandle,
}

impl RenderOnce for Readout {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let editor = window.use_keyed_state((self.id.clone(), "number-edit"), cx, |_, cx| Edit {
            input: None,
            trigger: cx.focus_handle(),
        });
        let state = editor.read(cx);
        let centered = self.centered;
        let palette = self.palette.unwrap_or_else(|| Palette::current(window, cx));
        let ink = rgb(palette.panel_ink());
        let label = format!("微调{}", self.label);
        if let Some(input) = state.input.clone() {
            let focus = input.read(cx).focus_handle(cx);
            return div()
                .id(self.id)
                .debug_selector(|| "editing-number".into())
                .size_full()
                .rounded(rem(4.))
                .bg(palette.hover_fill())
                .on_mouse_down_out(move |event, window, cx| {
                    if event.button == MouseButton::Left && focus.is_focused(window) {
                        window.blur(cx);
                    }
                })
                .capture_key_down(move |event, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        window.prevent_default();
                        editor.update(cx, |edit, cx| {
                            edit.input = None;
                            edit.trigger.focus(window, cx);
                            cx.notify();
                        });
                    }
                })
                .child(
                    Input::new(&input)
                        .aria_label(label)
                        .appearance(false)
                        .when_else(centered, |el| el.text_center(), |el| el.text_right())
                        .h_full()
                        .px(rem(4.))
                        .text_size(rem(13.))
                        .text_color(ink),
                )
                .into_any_element();
        }
        let original = numeric_value(&self.display).or_else(|| (self.display == "关闭").then_some(0.));
        Button::new(self.id)
            .ghost()
            .small()
            .track_focus(&state.trigger)
            .size_full()
            .px(rem(4.))
            .accessibility_label(format!("{} · {}", label, self.display))
            .tooltip(label)
            .child(
                div()
                    .w_full()
                    .whitespace_nowrap()
                    .when_else(centered, |el| el.text_center(), |el| el.text_right())
                    .text_size(rem(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ink)
                    .child(self.display),
            )
            .on_click(move |_, window, cx| {
                editor.update(cx, |edit, cx| {
                    let input = cx.new(|cx| {
                        InputState::new(window, cx)
                            .default_value(original.map(|n| n.to_string()).unwrap_or_default())
                    });
                    let commit = self.commit.clone();
                    cx.subscribe_in(&input, window, move |edit, input, event, window, cx| {
                        let restore = matches!(event, InputEvent::PressEnter { .. });
                        if (!restore && !matches!(event, InputEvent::Blur))
                            || edit.input.as_ref() != Some(input)
                        {
                            return;
                        }
                        let value = numeric_value(&input.read(cx).value());
                        if restore && value.is_none() {
                            input.update(cx, |input, cx| input.select_all(window, cx));
                            return;
                        }
                        edit.input = None;
                        if restore {
                            edit.trigger.focus(window, cx);
                        }
                        if let Some(value) = value
                            && Some(value) != original
                        {
                            commit(value, window, cx);
                        }
                        cx.notify();
                    })
                    .detach();
                    input.update(cx, |field, cx| {
                        field.focus(window, cx);
                        field.select_all(window, cx);
                    });
                    edit.input = Some(input);
                    cx.notify();
                });
            })
            .into_any_element()
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use gpui_kit::{Context, Modifiers, TestAppContext, TestDispatcher, component::Root};

    #[derive(Default)]
    struct Field(Vec<f64>);

    impl Render for Field {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let view = cx.entity();
            let value = self.0.last().copied().unwrap_or(110.);
            div()
                .child(
                    readout("zoom", "缩放", format!("{value}%"), Palette::DARK, move |n, _, cx| {
                        view.update(cx, |view, cx| {
                            view.0.push(n);
                            cx.notify();
                        });
                    })
                    .debug_selector(|| "value".into()),
                )
                .child(Button::new("other").label("其他").debug_selector(|| "other".into()))
        }
    }

    #[test]
    fn numeric_edits_select_the_number_and_commit_once_or_cancel() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let view = app.update(|cx| cx.new(|_| Field::default()));
        let (_, cx) = app.add_window_view(|window, cx| Root::new(view.clone(), window, cx));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let point = cx.debug_bounds("value").unwrap().center();
        let other = cx.debug_bounds("other").unwrap().center();
        cx.simulate_click(point, Modifiers::default());
        cx.simulate_input("120");
        cx.simulate_keystrokes("enter");
        assert_eq!(cx.read(|cx| view.read(cx).0.clone()), [120.]);
        cx.simulate_click(point, Modifiers::default());
        cx.simulate_input("150");
        cx.simulate_keystrokes("escape");
        cx.simulate_click(other, Modifiers::default());
        assert_eq!(cx.read(|cx| view.read(cx).0.clone()), [120.]);
        cx.simulate_click(point, Modifiers::default());
        assert!(cx.debug_bounds("editing-number").is_some());
        cx.simulate_input("85.5");
        cx.simulate_click(other, Modifiers::default());
        assert_eq!(cx.read(|cx| view.read(cx).0.clone()), [120., 85.5]);
    }
}
