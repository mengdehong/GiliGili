use gpui_kit::{
    App, Context, ElementId, Entity, FocusHandle, IntoElement, MouseButton, RenderOnce, SharedString,
    Subscription, Window,
    base::{
        ElementExt, LayoutDirection, LogicalStyledExt, Slider, SliderThumb, SliderTrack,
        slider::{SliderEvent, SliderState, SliderValue},
    },
    component::ActiveTheme,
    div,
    prelude::*,
    px, relative,
};

use super::{
    Palette,
    nsh_host::{Widget, Surface},
};

#[derive(PartialEq)]
struct Marks {
    ticks: Vec<(bool, Option<String>)>,
    height: f32,
    rem: f32,
    rtl: bool,
}

impl Widget for Marks {
    fn render(&self) -> nsh_core::element::View {
        use nsh_core::prelude::*;
        use ui_nsh_widgets::{controls, tokens as tones};
        let last = self.ticks.len().saturating_sub(1).max(1) as f32;
        let rem = self.rem;
        let height = self.height;
        view()
            .w_full()
            .h(px(height + rem * 1.125))
            .pointer_events(PointerEvents::None)
            .children(self.ticks.iter().enumerate().map(|(index, (normal, caption))| {
                let color = if *normal { tones::INK } else { tones::MUTED };
                let at = index as f32 / last;
                view()
                    .absolute()
                    .top_0()
                    .left(relative(if self.rtl { 1. - at } else { at }))
                    .w(px(rem * 3.))
                    .ml(px(-rem * 1.5))
                    .items_center()
                    .gap(px(rem * 0.125))
                    .child(
                        view().h(px(height)).justify_end().child(
                            controls::divider()
                                .w(px(if *normal { 2. } else { 1. }))
                                .h(px(if *normal { height } else { height * 0.5 }))
                                .rounded_full()
                                .bg(color),
                        ),
                    )
                    .child(caption.clone().map(|label| {
                        text(label)
                            .text_size(px(0.75 * rem))
                            .line_height(px(rem))
                            .number_of_lines(1)
                            .text_color(color)
                    }))
            }))
    }
}

pub enum TickSliderEvent {
    Change(u16),
    Release,
    Cancel,
}

type OnEvent = dyn Fn(TickSliderEvent, &mut Window, &mut App);

#[derive(IntoElement)]
pub struct TickSlider {
    pub id: ElementId,
    pub stops: Vec<u16>,
    pub selected: u16,
    pub normal: u16,
    pub palette: Palette,
    pub accessibility_label: SharedString,
    pub tick_caption: Option<fn(u16, bool) -> Option<String>>,
    pub on_event: Box<OnEvent>,
}

struct TickSliderState {
    configured: Vec<u16>,
    stops: Vec<u16>,
    slider: Entity<SliderState>,
    focus: FocusHandle,
    adjusting: bool,
    on_event: Box<OnEvent>,
    slider_events: Subscription,
    _activation: Subscription,
}

impl TickSliderState {
    fn subscribe(slider: &Entity<SliderState>, window: &Window, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe_in(slider, window, |state, _, event, window, cx| {
            let (value, adjusting) = match event {
                SliderEvent::Change(value) => (value, true),
                SliderEvent::Release(value) => (value, false),
            };
            state.adjusting = adjusting;
            if let Some(&stop) = state.stops.get(value.end() as usize) {
                let event = if adjusting {
                    TickSliderEvent::Change(stop)
                } else {
                    TickSliderEvent::Release
                };
                (state.on_event)(event, window, cx);
            }
            cx.notify();
        })
    }

    fn activation_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.is_window_active() || !self.adjusting {
            return;
        }
        self.adjusting = false;
        cx.stop_active_drag(window);
        let slider = self.slider.read(cx);
        let slider = SliderState::new().max(slider.max_value()).default_value(slider.value());
        self.slider = cx.new(|_| slider);
        self.slider_events = Self::subscribe(&self.slider, window, cx);
        (self.on_event)(TickSliderEvent::Cancel, window, cx);
        cx.notify();
    }
}

fn slider_with_stops(configured: &[u16], selected: u16) -> (Vec<u16>, SliderState) {
    let mut stops = configured.to_vec();
    stops.sort_unstable();
    stops.dedup();
    let index = match stops.binary_search(&selected) {
        Ok(index) => index,
        Err(index) => {
            stops.insert(index, selected);
            index
        }
    };
    let slider = SliderState::new()
        .max(stops.len().saturating_sub(1).max(1) as f32)
        .default_value(index as f32);
    (stops, slider)
}

impl RenderOnce for TickSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ticks =
            window.use_keyed_state(self.id.clone(), cx, |window, cx: &mut Context<TickSliderState>| {
                let (stops, slider) = slider_with_stops(&self.stops, self.selected);
                let slider = cx.new(|_| slider);
                let slider_events = TickSliderState::subscribe(&slider, window, cx);
                TickSliderState {
                    configured: self.stops.clone(),
                    stops,
                    slider,
                    focus: cx.focus_handle(),
                    adjusting: false,
                    on_event: self.on_event,
                    slider_events,
                    _activation: cx
                        .observe_window_activation(window, TickSliderState::activation_changed),
                }
            });
        let state = ticks.read(cx);
        if !state.adjusting && (state.configured != self.stops || !state.stops.contains(&self.selected))
        {
            ticks.update(cx, |state, cx| {
                let (stops, slider) = slider_with_stops(&self.stops, self.selected);
                state.configured = self.stops;
                state.stops = stops;
                state.slider.update(cx, |state, _| *state = slider);
            });
        }
        let state = ticks.read(cx);
        let slider = state.slider.clone();
        if !state.adjusting
            && let Ok(index) = state.stops.binary_search(&self.selected)
            && slider.read(cx).value() != SliderValue::Single(index as f32)
        {
            slider.update(cx, |slider, cx| slider.set_value(index as f32, window, cx));
        }

        let captions = self.tick_caption.is_some();
        let mark_height = if captions {
            px(8.)
        } else {
            window.rem_size() * 0.375
        };
        let last = ticks.read(cx).stops.len() - 1;
        let disabled = last == 0;
        let fill = relative(slider.read(cx).percentage().end);
        let focus = ticks.read(cx).focus.clone().tab_stop(!disabled);
        let focused = focus.is_focused(window);
        let bar = cx.theme().tokens.slider_bar;
        let thumb = cx.theme().tokens.slider_thumb;
        let ring = cx.theme().ring;
        let thumb_size = window.rem_size();
        let bar_height = thumb_size * 0.375;
        let half_label = window.rem_size() * 1.5;
        let marks = Marks {
            ticks: ticks
                .read(cx)
                .stops
                .iter()
                .copied()
                .enumerate()
                .map(|(i, stop)| {
                    (
                        stop == self.normal,
                        self.tick_caption.and_then(|caption| caption(stop, i == 0 || i == last)),
                    )
                })
                .collect(),
            height: mark_height.into(),
            rem: window.rem_size().into(),
            rtl: LayoutDirection::global(cx).is_rtl(),
        };
        div()
            .id(self.id)
            .px(if captions { half_label } else { px(12.) })
            .child(
                Slider::new(&slider)
                    .horizontal()
                    .disabled(disabled)
                    .when(!disabled || focused, |slider| slider.track_focus(&focus))
                    .accessibility_label(self.accessibility_label)
                    .w_full()
                    .child(
                        SliderTrack::new(&slider)
                            .disabled(disabled)
                            .flex()
                            .items_center()
                            .h_6()
                            .w_full()
                            .child(
                                div()
                                    .id("slider-bar")
                                    .relative()
                                    .h(bar_height)
                                    .w_full()
                                    .rounded_full()
                                    .bg(bar.opacity(0.2))
                                    .on_prepaint({
                                        let ticks = ticks.clone();
                                        let slider = slider.clone();
                                        move |bounds, _, cx| {
                                            if !ticks.read(cx).adjusting
                                                && slider.read(cx).bounds() != bounds
                                            {
                                                slider.update(cx, |state, _| state.set_bounds(bounds));
                                            }
                                        }
                                    })
                                    .child(
                                        div()
                                            .absolute()
                                            .inset_s(px(0.), cx)
                                            .w(fill)
                                            .h_full()
                                            .rounded_full()
                                            .bg(bar),
                                    )
                                    .when(!disabled, |track| {
                                        track.child(
                                            SliderThumb::new(&slider)
                                                .absolute()
                                                .inset_s(fill, cx)
                                                .ms(-thumb_size / 2., cx)
                                                .top((bar_height - thumb_size) / 2.)
                                                .size(thumb_size)
                                                .rounded_full()
                                                .border_1()
                                                .border_color(if focused {
                                                    ring
                                                } else {
                                                    bar.opacity(0.5)
                                                })
                                                .hover(|thumb| thumb.border_color(ring))
                                                .bg(thumb)
                                                .capture_any_mouse_down(move |event, window, cx| {
                                                    if event.button == MouseButton::Left {
                                                        focus.focus(window, cx);
                                                    }
                                                }),
                                        )
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .relative()
                    .when_else(
                        captions,
                        |row| row.h(mark_height + window.rem_size() * 1.125),
                        |row| row.h_2(),
                    )
                    .child(Surface {
                        id: "slider-marks".into(),
                        palette: self.palette,
                        model: marks,
                        slots: vec![],
                    }),
            )
    }
}
