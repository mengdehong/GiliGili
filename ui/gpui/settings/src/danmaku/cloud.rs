use gpui_kit::{
    App, Context, Div, Entity, FocusHandle, FontWeight, IntoElement, MouseButton, RenderOnce,
    Subscription, Window,
    base::{
        LogicalStyledExt, Slider, SliderIndicator, SliderTrack,
        slider::{SliderEvent, SliderState},
    },
    component::ActiveTheme,
    div,
    prelude::*,
    relative, rgb,
};

use super::Numeric;
use crate::ui::{self, Palette, rem};

const ID: &str = "danmaku-default-cloud";
const TICK: &str = "cloud-tick";
const AXIS: f32 = 18.;

type Commit = dyn Fn(&u16, &mut Window, &mut App);

#[derive(IntoElement)]
pub(super) struct CloudScale {
    pub(super) selected: u16,
    pub(super) palette: Palette,
    pub(super) commit: Box<Commit>,
}

struct ScaleState {
    slider: Entity<SliderState>,
    focus: FocusHandle,
    adjusting: bool,
    _events: Subscription,
    _activation: Subscription,
}

fn slider_state(value: u16) -> SliderState {
    let setting = Numeric::Cloud.setting();
    SliderState::new()
        .min(f32::from(setting.minimum))
        .max(f32::from(setting.maximum))
        .step(f32::from(setting.step))
        .default_value(f32::from(value))
}

impl RenderOnce for CloudScale {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(ID, cx, |window, cx: &mut Context<ScaleState>| {
            let slider = cx.new(|_| slider_state(self.selected));
            let events = cx.subscribe_in(&slider, window, move |state, _, event, window, cx| {
                state.adjusting = matches!(event, SliderEvent::Change(_));
                if let SliderEvent::Release(value) = event {
                    let level = value.end() as u16;
                    (self.commit)(&level, window, cx);
                }
                cx.notify();
            });
            let activation = cx.observe_window_activation(window, |state, window, cx| {
                if state.adjusting && !window.is_window_active() {
                    state.adjusting = false;
                    cx.stop_active_drag(window);
                    state
                        .slider
                        .update(cx, |slider, _| *slider = slider_state(slider.value().end() as u16));
                    cx.notify();
                }
            });
            ScaleState {
                slider,
                focus: cx.focus_handle().tab_stop(true),
                adjusting: false,
                _events: events,
                _activation: activation,
            }
        });
        let state = state.read(cx);
        let slider = state.slider.clone();
        let focus = state.focus.clone();
        let adjusting = state.adjusting;
        if !adjusting && slider.read(cx).value().end() != f32::from(self.selected) {
            slider.update(cx, |slider, cx| slider.set_value(f32::from(self.selected), window, cx));
        }
        let setting = Numeric::Cloud.setting();
        let level = slider.read(cx).value().end() as u16;
        let readout = (setting.format)(level);
        let palette = self.palette;
        let step = f32::from(setting.step) / f32::from(setting.maximum - setting.minimum);
        let marks = (setting.minimum..=setting.maximum)
            .step_by(usize::from(setting.step))
            .enumerate()
            .map(|(index, value)| {
                let major = index.is_multiple_of(3) || value == setting.maximum;
                tick(value, level, major, adjusting, palette)
                    .inset_s(relative((index as f32 - 0.5) * step), cx)
                    .w(relative(step))
            });
        let axis = SliderIndicator::new(&slider)
            .absolute()
            .left(rem(10.))
            .right(rem(10.))
            .top(rem(AXIS))
            .h(rem(1.))
            .bg(rgb(palette.panel_muted()).opacity(0.5))
            .child(
                div()
                    .absolute()
                    .inset_s(rem(0.), cx)
                    .h_full()
                    .w(relative(slider.read(cx).percentage().end))
                    .bg(rgb(palette.panel_accent())),
            )
            .children(marks);
        let focused = focus.is_focused(window) && window.last_input_was_keyboard();
        let track = SliderTrack::new(&slider)
            .relative()
            .size_full()
            .cursor_pointer()
            .when(focused, |track| {
                track.child(
                    div()
                        .absolute()
                        .inset(rem(-2.))
                        .rounded(rem(4.))
                        .border_1()
                        .border_color(cx.theme().ring),
                )
            })
            .child(axis);
        div()
            .id(ID)
            .flex()
            .items_center()
            .w(rem(308.))
            .max_w_full()
            .h(ui::CONTROL_HEIGHT)
            .gap(rem(10.))
            .font_features(ui::tabular_numbers())
            .child(
                Slider::new(&slider)
                    .accessibility_id(ID)
                    .accessibility_label(format!("{} · {readout}", setting.label))
                    .track_focus(&focus)
                    .flex_1()
                    .min_w_0()
                    .h(rem(2. * AXIS))
                    .child(track.capture_any_mouse_down(move |event, window, cx| {
                        if event.button == MouseButton::Left {
                            focus.focus(window, cx);
                        }
                    })),
            )
            .child(
                ui::numeric::readout(
                    "cloud-level",
                    setting.label,
                    readout,
                    palette,
                    move |value, window, cx| {
                        ui::numeric::adjust_slider(
                            &slider,
                            f32::from(Numeric::Cloud.from_display(value)),
                            window,
                            cx,
                        );
                    },
                )
                .w(rem(40.)),
            )
    }
}

fn tick(value: u16, level: u16, major: bool, adjusting: bool, palette: Palette) -> Div {
    let selected = value == level;
    let ink = rgb(palette.panel_ink());
    let muted = rgb(palette.panel_muted());
    let accent = rgb(palette.panel_accent());
    let color = if selected && level == 0 {
        muted
    } else if value <= level {
        accent
    } else if major {
        muted
    } else {
        muted.opacity(0.72)
    };
    let half = if selected {
        6.
    } else if major {
        5.
    } else {
        3.
    };
    let marker = div()
        .id(("cloud-mark", usize::from(value)))
        .debug_selector(move || format!("cloud-mark-{value}"))
        .absolute()
        .left(relative(0.5))
        .top(rem(AXIS - half))
        .w(rem(1.))
        .h(rem(2. * half + 1.))
        .bg(color)
        .when_else(
            selected,
            |marker| {
                marker.ml(rem(-2.)).w(rem(5.)).rounded(rem(2.)).child(
                    div()
                        .absolute()
                        .inset(rem(-3.))
                        .rounded(rem(4.))
                        .bg(palette.soft_fill(0.15))
                        .when(!adjusting, |ring| ring.opacity(0.).group_hover(TICK, |s| s.opacity(1.))),
                )
            },
            |marker| marker.group_hover(TICK, |s| s.bg(ink).h(rem(11.)).top(rem(AXIS - 5.))),
        );
    let label = div()
        .absolute()
        .top(rem(AXIS + 7.))
        .w_full()
        .text_center()
        .text_size(rem(10.5))
        .line_height(rem(11.))
        .text_color(muted)
        .when(!major && !selected, |label| label.opacity(0.))
        .when_else(
            selected,
            |label| label.text_color(color).font_weight(FontWeight::MEDIUM),
            |label| label.group_hover(TICK, |s| s.opacity(1.).text_color(ink)),
        )
        .child(if value == 0 {
            "关".into()
        } else {
            value.to_string()
        });
    div()
        .group(TICK)
        .absolute()
        .top(rem(-AXIS))
        .h(rem(2. * AXIS))
        .child(marker)
        .child(label)
}

#[cfg(all(test, debug_assertions))]
#[test]
fn cloud_scale_previews_drag_and_commits_on_release_and_key_steps() {
    use gpui_kit::{Modifiers, Role, TestAppContext, TestDispatcher, test::TestQueryExt};

    struct Form(Vec<u16>);

    impl Render for Form {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            window.set_rem_size(ui::BASE_REM_SIZE);
            ui::settings::row_inset().child(CloudScale {
                selected: self.0.last().copied().unwrap_or_default(),
                palette: Palette::LIGHT,
                commit: Box::new(cx.listener(|form, &level, _, cx| {
                    form.0.push(level);
                    cx.notify();
                })),
            })
        }
    }

    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let (form, cx) = app.add_window_view(|_, _| Form(Vec::new()));
    let level =
        |window: &mut Window, _: &mut App| window.find_all_by_role(Role::Slider)[0].numeric_value();
    let start = cx.debug_bounds("cloud-mark-3").unwrap().center();
    let middle = cx.debug_bounds("cloud-mark-4").unwrap().center();
    let end = cx.debug_bounds("cloud-mark-5").unwrap().center();
    let modifiers = Modifiers::default();
    cx.simulate_mouse_move(start, None, modifiers);
    cx.simulate_mouse_down(start, MouseButton::Left, modifiers);
    assert_eq!(cx.update(level), Some(3.));
    cx.simulate_mouse_move(middle, MouseButton::Left, modifiers);
    cx.simulate_mouse_move(end, MouseButton::Left, modifiers);
    assert_eq!(cx.update(level), Some(5.));
    assert!(cx.read(|cx| form.read(cx).0.is_empty()));
    cx.simulate_mouse_up(end, MouseButton::Left, modifiers);
    assert_eq!(cx.read(|cx| form.read(cx).0.clone()), [5]);
    cx.simulate_keystrokes("right end home");
    assert_eq!(cx.read(|cx| form.read(cx).0.clone()), [5, 6, 11, 0]);
}
