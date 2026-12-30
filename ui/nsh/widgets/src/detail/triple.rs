use super::*;
use nsh_core::{element::CanvasArg, platform::Lifecycle};
use std::f32::consts::{FRAC_PI_2, TAU};

#[rustfmt::skip]
#[path = "../../../../../shared/ui-model/src/motion/triple.rs"]
mod timing;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Charging,
    Rewinding,
    Pending,
    Wave { added: [u8; 3], step: usize },
}

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Idle,
    Filling,
    Pulse(u8),
}

#[derive(Clone, Copy)]
pub struct TripleMotion {
    phase: Signal<Phase>,
    progress: AnimatedValue,
}

impl Default for TripleMotion {
    fn default() -> Self {
        Self {
            phase: signal(Phase::Idle),
            progress: animated_value(0.),
        }
    }
}

impl TripleMotion {
    pub fn reset(self) {
        self.phase.set(Phase::Idle);
        self.progress.set(0.);
    }

    pub fn pending(self) {
        self.progress.set(1.);
        self.phase.set(Phase::Pending);
    }

    pub fn finish(self, liked: bool, coins: u8, favorited: bool) {
        let added = [u8::from(liked), coins, u8::from(favorited)];
        if reduce_motion() || added == [0; 3] {
            self.reset();
            return;
        }
        self.phase.set(Phase::Wave { added, step: 0 });
        drop(spawn(async move {
            for step in 0..3 {
                timer(if step == 2 {
                    timing::LABEL
                } else {
                    timing::WAVE_STEP
                })
                .await;
                if self.phase.get_untracked() != (Phase::Wave { added, step }) {
                    return;
                }
                if step == 2 {
                    self.reset();
                } else {
                    self.phase.set(Phase::Wave {
                        added,
                        step: step + 1,
                    });
                }
            }
        }));
    }

    pub fn hold<S: 'static>(
        self,
        target: View,
        on_start: impl Fn() -> Option<S> + 'static,
        on_complete: impl Fn(S) + Copy + 'static,
    ) -> View {
        let task = stored(None::<Spawned<()>>);
        let stop = move || {
            let Some(job) = task.try_with(Option::take).flatten() else {
                return false;
            };
            job.cancel();
            self.phase.try_get() == Some(Phase::Charging)
        };
        cleanup(move || {
            if stop() {
                self.reset();
            }
        });
        let cancel = move || {
            if !stop() {
                return;
            }
            if reduce_motion() {
                self.reset();
                return;
            }
            self.phase.set(Phase::Rewinding);
            let end = self
                .progress
                .timing(0., timing::REWIND.as_millis() as f32, Easing::EaseOut);
            drop(spawn(async move {
                if end.await && self.phase.get_untracked() == Phase::Rewinding {
                    self.reset();
                }
            }));
        };
        effect(move || {
            if (lifecycle() == Lifecycle::Background || self.phase.get() != Phase::Charging)
                && stop()
            {
                self.reset();
            }
        });
        target
            .long_press_delay(timing::TAP.as_millis() as f32)
            .on_long_press(move || {
                if matches!(self.phase.get_untracked(), Phase::Charging | Phase::Pending)
                    || lifecycle() == Lifecycle::Background
                {
                    return;
                }
                let Some(snapshot) = on_start() else { return };
                self.phase.set(Phase::Charging);
                self.progress.set(0.);
                let _ = self
                    .progress
                    .timing(1., timing::CHARGE.as_millis() as f32, Easing::Linear);
                task.replace(Some(spawn(async move {
                    timer(timing::CHARGE).await;
                    task.replace(None);
                    if self.phase.get_untracked() == Phase::Charging {
                        self.pending();
                        on_complete(snapshot);
                    }
                })));
            })
            .on_press_up(cancel)
            .on_touch(move |e: &nsh_core::TouchEvent| {
                if matches!(
                    e.phase,
                    nsh_core::TouchPhase::Cancel | nsh_core::TouchPhase::End
                ) || e.points.len() != 1
                {
                    cancel();
                }
            })
    }

    pub fn icon(
        self,
        button: Action,
        size: f32,
        selected: impl Fn() -> bool + Copy + 'static,
        idle: impl Fn() -> Rgba + Copy + 'static,
        accent: impl Fn() -> Rgba + Copy + 'static,
    ) -> View {
        let (index, glyph, id) = match button {
            Action::Like => (0, &glyph::LIKE, "triple-like-ring"),
            Action::Coin => (1, &glyph::COIN, "triple-coin-ring"),
            Action::Favorite => (2, &glyph::FAVORITES, "triple-favorite-ring"),
            _ => unreachable!(),
        };
        let mark = computed(move || match self.phase.get() {
            Phase::Idle => Mark::Idle,
            Phase::Wave { added, .. } if added[index] == 0 => Mark::Idle,
            Phase::Wave { added, step } if step >= index => Mark::Pulse(added[index]),
            _ => Mark::Filling,
        });
        let motion = IconMotion::new();
        let last = stored((untracked(selected), Mark::Idle));
        effect(move || {
            let now = (selected(), mark.get());
            let prev = last.replace(now);
            if (matches!(now.1, Mark::Pulse(_)) && now.1 != prev.1)
                || (now.0 && !prev.0 && now.1 == Mark::Idle)
            {
                motion.activate();
            }
        });
        view()
            .relative()
            .size(px(size))
            .flex_none()
            .pointer_events(PointerEvents::None)
            .child(dynamic(move || {
                if mark.get() == Mark::Filling {
                    let active = untracked(selected);
                    return self
                        .charging_icon(button, size, active, idle(), accent(), id)
                        .into_element();
                }
                let tint = move || if selected() { accent() } else { idle() };
                let primary = matches!(mark.get(), Mark::Pulse(_)).then(|| button.glyph(true));
                let icon = motion.draw_with(
                    glyph,
                    size,
                    false,
                    tint,
                    move || button.glyph(selected()),
                    primary,
                );
                let pulse = match mark.get() {
                    Mark::Pulse(amount) => {
                        Some(pulse(size, accent(), (index == 1).then_some(amount)))
                    }
                    _ => None,
                };
                view().size_full().child(icon).child(pulse).into_element()
            }))
    }

    fn charging_icon(
        self,
        button: Action,
        size: f32,
        active: bool,
        idle: Rgba,
        accent: Rgba,
        id: &'static str,
    ) -> View {
        let p = self.progress;
        let mut mark = view().size_full().relative();
        if button == Action::Like && !reduce_motion() {
            let times = std::array::from_fn::<_, 49, _>(|i| i as f32 / 48.);
            mark = mark
                .bind_rotate(&p.interpolate(&times, &times.map(timing::thumb_degrees)))
                .bind_scale(&p.interpolate(&[0., 1.], &[1., timing::thumb_scale(1.)]));
        }
        if active {
            mark = mark.child(icon(button.glyph(true), size, move || accent));
        } else {
            let base = rgb(timing::tint_base(tokens::is_dark()));
            let strength = p.interpolate(
                &[0., 1.],
                &[timing::tint_strength(0.), timing::tint_strength(1.)],
            );
            let stops = [0., 0.01, 0.99, 1.];
            let rise = p.interpolate(&stops, &stops.map(|t| size * timing::fill_height(t)));
            let offset = rise.mul(-1.).add(size);
            let layer = |y: AnimatedNode, child: View| {
                view()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .bind_translate_y(&y)
                    .child(child.bind_translate_y(&y.mul(-1.)))
            };
            let solid = button.glyph(true);
            mark = mark
                .overflow_hidden()
                .child(layer(
                    rise.mul(-1.),
                    view()
                        .size_full()
                        .child(icon(button.glyph(false), size, move || idle)),
                ))
                .child(layer(
                    offset,
                    view()
                        .size_full()
                        .child(icon(solid, size, move || base))
                        .child(
                            view()
                                .absolute()
                                .inset_0()
                                .bind_opacity(&strength)
                                .child(icon(solid, size, move || accent)),
                        ),
                ));
        }
        let end = p.mul(-TAU).add(-FRAC_PI_2);
        view()
            .size_full()
            .relative()
            .child(mark)
            .child(ring(size, accent, (&end).into()).test_id(id))
    }
}

fn ring(size: f32, accent: Rgba, end: CanvasArg) -> View {
    let radius = timing::radius(size);
    let center = radius + timing::stroke(size);
    let offset = px(size * 0.5 - center);
    view()
        .absolute()
        .left(offset)
        .top(offset)
        .size(px(2. * center))
        .child(
            canvas(move || {
                Painter::new()
                    .stroke_color(accent)
                    .line_width(px(timing::stroke(size)))
                    .line_cap(nsh_core::canvas::LineCap::Round)
                    .begin_path()
                    .arc_counterclockwise(
                        px(center),
                        px(center),
                        px(radius),
                        radians(-FRAC_PI_2),
                        end.clone(),
                    )
                    .stroke()
            })
            .size_full(),
        )
}

fn pulse(size: f32, accent: Rgba, coins: Option<u8>) -> View {
    let t = animated_value(0.);
    let _ = t.timing(1., timing::LABEL.as_millis() as f32, Easing::EaseOut);
    let fade = t.interpolate(&[0., 1.], &[1., 0.]);
    view()
        .absolute()
        .inset_0()
        .child(
            ring(size, accent.opacity(0.75), radians(-FRAC_PI_2 - TAU).into())
                .bind_opacity(&fade)
                .bind_scale(&t.interpolate(&[0., 1.], &[0.73, 1.32])),
        )
        .child(coins.map(|amount| {
            text(format!("+{amount}"))
                .absolute()
                .left(px(size + 3.))
                .w(px(22.))
                .top(px(-6.))
                .text_size(px(11.))
                .text_color(accent)
                .number_of_lines(1)
                .bind_opacity(&fade)
                .bind_translate_y(&t.mul(-10.))
        }))
}
