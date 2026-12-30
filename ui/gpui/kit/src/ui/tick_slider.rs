use gpui_kit::{
    App, Context, ElementId, Entity, IntoElement, RenderOnce, SharedString, Subscription, Window,
    base::{
        Button, LogicalStyledExt,
        slider::{SliderEvent, SliderState, SliderValue},
    },
    div,
    prelude::*,
    px, relative, rgb,
};

use super::{Palette, numeric, rem};

pub enum TickSliderEvent {
    Change(u16),
}

type OnEvent = dyn Fn(TickSliderEvent, &mut Window, &mut App);

#[derive(IntoElement)]
pub struct TickSlider {
    pub id: ElementId,
    pub stops: Vec<u16>,
    pub selected: u16,
    pub palette: Palette,
    pub accessibility_label: SharedString,
    pub tick_caption: fn(u16, bool) -> Option<String>,
    pub stop_label: fn(u16) -> String,
    pub on_event: Box<OnEvent>,
}

struct TickSliderState {
    configured: Vec<u16>,
    stops: Vec<u16>,
    slider: Entity<SliderState>,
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
            if adjusting && let Some(&stop) = state.stops.get(value.end() as usize) {
                (state.on_event)(TickSliderEvent::Change(stop), window, cx);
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

        let stops = &ticks.read(cx).stops;
        let last = stops.len() - 1;
        let disabled = last == 0;
        let marks = stops.iter().copied().enumerate().map(|(index, stop)| {
            let endpoint = index == 0 || index == last;
            let chosen = stop == self.selected;
            let color = rgb(if chosen {
                self.palette.ink
            } else {
                self.palette.muted
            });
            let ticks = ticks.clone();
            let count = last.max(1) as f32;
            Button::new(("tick", index))
                .absolute()
                .when_else(
                    last < 4,
                    |mark| {
                        mark.inset_s(relative(index as f32 / count), cx)
                            .ms(rem(-20.), cx)
                            .w(rem(40.))
                    },
                    |mark| {
                        mark.inset_s(relative((index as f32 - 0.5) / count), cx)
                            .w(relative(1. / count))
                    },
                )
                .h_full()
                .tab_stop(false)
                .disabled(disabled)
                .selected(chosen)
                .accessibility_label((self.stop_label)(stop))
                .flex()
                .flex_col()
                .items_center()
                .justify_start()
                .gap(rem(3.))
                .text_size(rem(11.))
                .line_height(rem(14.))
                .whitespace_nowrap()
                .text_color(color)
                .hover(|mark| mark.text_color(rgb(self.palette.accent)))
                .child(div().w(px(if chosen { 2. } else { 1. })).h(rem(4.)).rounded_full().bg(
                    if chosen {
                        rgb(self.palette.accent)
                    } else {
                        color.opacity(0.65)
                    },
                ))
                .when_some((self.tick_caption)(stop, endpoint), |mark, caption| {
                    mark.child(div().w(rem(40.)).text_center().child(caption))
                })
                .on_click(move |_, window, cx| {
                    ticks.update(cx, |state, cx| {
                        (state.on_event)(TickSliderEvent::Change(stop), window, cx);
                    });
                })
        });
        div()
            .id(self.id)
            .px(rem(20.))
            .child(numeric::slider(&slider, self.accessibility_label, self.palette).disabled(disabled))
            .child(div().relative().h(rem(21.)).children(marks))
    }
}
