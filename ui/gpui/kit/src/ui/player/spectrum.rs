use gpui_kit::{
    App, Context, Div, Entity, Render, StyleRefinement, Subscription, Task, Window, Bounds, canvas, div,
    fill, point, prelude::*, px, rgb, size,
};
use media_output::OutputGate;

const SPREAD_SPEED: f32 = 1.5;
const MAX_HEIGHT: f32 = 26.;
const EDGE_SAMPLE: f32 = 79. / SPREAD_SPEED;
const SAMPLES: usize = EDGE_SAMPLE as usize + 3;

struct Spectrum {
    gate: Option<OutputGate>,
    samples: [f32; SAMPLES],
    accent: u32,
    stream: Option<(async_channel::Receiver<f32>, Task<()>)>,
    _visibility: Subscription,
}

impl Drop for Spectrum {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Spectrum {
    fn stop(&mut self) {
        if let Some((rx, task)) = self.stream.take() {
            rx.close();
            drop(task);
        }
        self.samples.fill(0.);
    }

    fn listen(&mut self, visible: bool, cx: &mut Context<Self>) {
        let Some(gate) = self.gate.as_ref().filter(|_| visible && !cx.reduce_motion()) else {
            self.stop();
            return;
        };
        if self.stream.is_none() {
            let rx = gate.subscribe_levels();
            let handle = rx.clone();
            let task = cx.spawn(async move |view, cx| {
                while let Ok(level) = rx.recv().await {
                    if view
                        .update(cx, |view, cx| {
                            if cx.reduce_motion() {
                                view.listen(false, cx);
                                cx.notify();
                            } else if level > 0. || view.samples.iter().any(|&value| value > 0.) {
                                view.samples.rotate_right(1);
                                view.samples[0] = level;
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
            self.stream = Some((handle, task));
        }
    }
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

fn wave_height(samples: &[f32; SAMPLES], distance: f32) -> f32 {
    let index = distance * EDGE_SAMPLE;
    let j = index.floor() as usize;
    let t = index.fract();
    let u = 1. - t;
    let inner_weight = |x: f32| 4. - 6. * x * x + 3. * x.powi(3);
    let height = (smoothstep(samples[j.abs_diff(1)]) * u.powi(3)
        + smoothstep(samples[j]) * inner_weight(t)
        + smoothstep(samples[j + 1]) * inner_weight(u)
        + smoothstep(samples[j + 2]) * t.powi(3))
        / 6.;
    height * (1. - distance.powi(4))
}

impl Render for Spectrum {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let samples = self.samples;
        let color = rgb(self.accent).opacity(0.25);
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let count = (f32::from(bounds.size.width) / 4.).clamp(2., 480.) as usize;
                let pitch = bounds.size.width / count as f32;
                for i in 0..count {
                    let x = ((i as f32 + 0.5) / count as f32 * 2. - 1.).abs();
                    let height = bounds.size.height * wave_height(&samples, x);
                    if height >= px(0.5) {
                        let origin = point(bounds.left() + pitch * i as f32, bounds.bottom() - height);
                        window.paint_quad(fill(Bounds::new(origin, size(pitch * 0.55, height)), color));
                    }
                }
            },
        )
        .size_full()
    }
}

pub fn spectrum(
    gate: Option<OutputGate>,
    accent: u32,
    window: &mut Window,
    cx: &mut App,
) -> Option<Div> {
    let gate = gate.filter(|_| !cx.reduce_motion());
    let slot = window.use_keyed_state("audio-spectrum", cx, |_, _| None::<Entity<Spectrum>>);
    let Some(gate) = gate else {
        if let Some(child) = slot.read(cx).clone() {
            child.update(cx, |view, cx| {
                view.gate = None;
                view.listen(false, cx);
            });
        }
        return None;
    };
    let child = if let Some(child) = slot.read(cx).clone() {
        child
    } else {
        let child = cx.new(|cx| Spectrum {
            gate: Some(gate.clone()),
            accent,
            samples: [0.; SAMPLES],
            stream: None,
            _visibility: cx.observe_window_visibility(
                window,
                |view: &mut Spectrum, visibility, _, cx| {
                    view.listen(visibility.is_visible(), cx);
                    cx.notify();
                },
            ),
        });
        slot.update(cx, |stored, _| *stored = Some(child.clone()));
        child
    };
    child.update(cx, |view, cx| {
        if !view.gate.as_ref().is_some_and(|current| current.same_player(&gate)) {
            view.stop();
            view.gate = Some(gate);
            cx.notify();
        }
        if view.accent != accent {
            view.accent = accent;
            cx.notify();
        }
        view.listen(window.is_visible(), cx);
    });
    Some(
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .w_full()
            .h(px(MAX_HEIGHT))
            .child(child.cached(StyleRefinement::default().size_full())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulses_spread_from_the_center_and_fade_out_in_silence() {
        let mut samples = [0.; SAMPLES];
        assert_eq!(wave_height(&samples, 0.), 0.);
        samples[0] = 1.;
        let peak = wave_height(&samples, 0.);
        assert!(peak > 0.6 && peak < 0.8);
        samples.rotate_right(20);
        assert_eq!(wave_height(&samples, 0.), 0.);
        assert!(wave_height(&samples, 20. * 1.5 / 79.) > 0.6);
        assert_eq!(wave_height(&samples, 20. / 79.), 0.);
        assert_eq!(wave_height(&[1.; SAMPLES], 0.5), 0.9375);
        assert_eq!(wave_height(&[1.; SAMPLES], 1.), 0.);
    }

    #[test]
    fn a_rising_level_spreads_over_multiple_samples_without_overshoot() {
        let mut samples = [0.65; SAMPLES];
        samples[..12].fill(0.85);
        let height = |index: f32| {
            let x = index / EDGE_SAMPLE;
            wave_height(&samples, x) / (1. - x.powi(4))
        };
        let high = height(8.);
        let low = height(15.);
        let mut previous = high;
        for step in 1..=28 {
            let current = height(8. + step as f32 / 4.);
            assert!(current <= previous + 0.00001);
            assert!(previous - current < (high - low) * 0.2);
            previous = current;
        }
    }

    #[test]
    fn small_level_changes_move_each_tip_without_lifting_the_whole_wave() {
        let mut samples = [0.8; SAMPLES];
        let center = wave_height(&samples, 0.);
        let distant = wave_height(&samples, 0.5);
        samples[0] = 0.85;
        let peak = wave_height(&samples, 0.);
        assert!((0.02..0.05).contains(&(peak - center)));
        assert_eq!(wave_height(&samples, 0.5), distant);
        samples[0] = 0.75;
        assert!((0.02..0.05).contains(&(center - wave_height(&samples, 0.))));
        samples[0] = 0.85;
        samples.rotate_right(12);
        let distance = 12. / EDGE_SAMPLE;
        assert!((wave_height(&samples, distance) - peak * (1. - distance.powi(4))).abs() < 0.001);
    }

    #[test]
    fn vertical_contrast_separates_quiet_and_loud_levels() {
        let height = |level| wave_height(&[level; SAMPLES], 0.);
        assert_eq!(height(0.), 0.);
        assert!(height(0.25) < 0.25);
        assert_eq!(height(0.5), 0.5);
        assert!(height(0.75) > 0.75);
        assert_eq!(height(1.), 1.);
    }

    #[test]
    fn spectrum_unsubscribes_immediately_when_gate_clears() {
        use gpui_kit::{TestAppContext, TestDispatcher, WindowVisibility};

        struct Host {
            gate: Option<OutputGate>,
        }

        impl Render for Host {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div().children(spectrum(self.gate.clone(), 0x00ff00, window, cx))
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let gate = OutputGate::default();
        let (view, cx) = app.add_window_view(|_, _| Host { gate: Some(gate.clone()) });
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        assert!(gate.levels_requested());

        cx.update(|window, cx| {
            view.update(cx, |host, cx| {
                host.gate = None;
                cx.notify();
            });
            let _ = window.draw(cx);
            assert!(!gate.levels_requested());
        });
        cx.simulate_visibility_change(WindowVisibility::Hidden);
        cx.simulate_visibility_change(WindowVisibility::Visible);
        assert!(!gate.levels_requested());

        cx.update(|window, cx| {
            view.update(cx, |host, cx| {
                host.gate = Some(gate.clone());
                cx.notify();
            });
            let _ = window.draw(cx);
        });
        assert!(gate.levels_requested());
    }
}
