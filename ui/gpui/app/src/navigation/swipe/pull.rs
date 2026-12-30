use ui_core::time::FrameInstant as Instant;

use gpui_kit::{
    AnyElement, Context, Pixels, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, Window, prelude::*,
    px,
};

use super::{AXIS_BIAS, Motion, alignment_feedback, feedback};
use crate::{
    MainView,
    ui::{Palette, scroll_latch::WHEEL_EDGE_IDLE},
};

const THRESHOLD: f32 = 80.;
const TOP_TRAVEL: f32 = 40.;
const BOTTOM_TRAVEL: f32 = 64.;
const HOLD: f32 = 26.;

#[derive(Default)]
pub(super) struct Pull {
    contact: Option<ScrollSource>,
    impact: Option<Impact>,
    distance: f32,
    release: Option<Release>,
    snap: Option<Instant>,
}

enum Impact {
    Momentum,
    Wheel(Instant),
}

struct Release {
    started: Instant,
    from: f32,
    kind: ReleaseKind,
}

#[derive(Clone, Copy)]
enum ReleaseKind {
    Impact,
    Recoil(f32),
    Refresh,
}

#[derive(PartialEq, Debug)]
enum Outcome {
    Pass,
    Follow,
    Armed,
    Refresh,
    Rebound,
}

fn travel(distance: f32) -> f32 {
    feedback::travel(distance, if distance > 0. { TOP_TRAVEL } else { BOTTOM_TRAVEL })
}

impl Pull {
    fn holding(&self) -> bool {
        matches!(self.release.as_ref().map(|r| r.kind), Some(ReleaseKind::Refresh))
    }

    fn progress(&self, now: Instant, reduced: bool) -> f32 {
        match &self.release {
            None => (self.distance / THRESHOLD).clamp(0., 1.),
            Some(Release { kind: ReleaseKind::Refresh, .. }) if !reduced => 1.,
            Some(Release { kind: ReleaseKind::Recoil(distance), started, .. }) if !reduced => {
                (distance / THRESHOLD).clamp(0., 1.) * (1. - feedback::rebound(now, *started))
            }
            _ => 0.,
        }
    }

    pub(super) fn tracking(&self) -> bool {
        self.contact.is_some()
    }

    pub(super) fn cancel(&mut self, now: Instant) -> bool {
        self.contact = None;
        self.snap = None;
        if self.distance == 0. {
            return false;
        }
        self.release = Some(Release {
            started: now,
            from: travel(self.distance),
            kind: ReleaseKind::Recoil(self.distance),
        });
        self.distance = 0.;
        true
    }

    fn input_at(
        &mut self,
        event: &ScrollEvent,
        scroll: &dyn gpui_kit::component::scroll::ScrollbarHandle,
        refreshable: impl FnOnce() -> bool,
        now: Instant,
    ) -> Outcome {
        let bounds = scroll.viewport_bounds();
        if self.distance == 0. && !bounds.contains(&event.position) {
            self.contact = None;
            return Outcome::Pass;
        }
        let y = scroll.offset().y;
        let delta = event.delta.pixel_delta(px(20.)).y;
        let edge = if delta > Pixels::ZERO {
            y >= Pixels::ZERO
        } else if delta < Pixels::ZERO {
            let max = scroll.content_size().height - bounds.size.height;
            max > Pixels::ZERO && y <= -max + px(0.5)
        } else {
            false
        };
        let refreshable = (self.distance > 0. || edge && delta > Pixels::ZERO)
            && matches!(event.source, ScrollSource::Trackpad | ScrollSource::Touch)
            && refreshable();
        self.input(event, edge, refreshable, now)
    }

    fn begin_impact(&mut self, event: &ScrollEvent, hit: bool, now: Instant) -> bool {
        if matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.impact = None;
            return false;
        }
        if event.touch_phase == TouchPhase::Started {
            self.impact = None;
        }
        if !hit {
            return false;
        }
        if event.source == ScrollSource::TrackpadMomentum {
            !matches!(self.impact.replace(Impact::Momentum), Some(Impact::Momentum))
        } else {
            !matches!(self.impact.replace(Impact::Wheel(now)), Some(Impact::Wheel(last))
                if now.saturating_duration_since(last) < WHEEL_EDGE_IDLE)
        }
    }

    fn input(&mut self, event: &ScrollEvent, edge: bool, refreshable: bool, now: Instant) -> Outcome {
        let direct = matches!(event.source, ScrollSource::Touch | ScrollSource::Trackpad)
            && matches!(event.delta, ScrollDelta::Pixels(_));
        let delta = event.delta.pixel_delta(px(20.));
        let vertical = delta.y.abs() > delta.x.abs() * AXIS_BIAS;
        if !direct {
            let cancelled = self.cancel(now);
            let impact = self.begin_impact(event, edge && vertical, now);
            if cancelled {
                return Outcome::Rebound;
            }
            if impact && self.release.is_none() {
                let strength = if event.source == ScrollSource::TrackpadMomentum {
                    10.
                } else {
                    4.
                };
                self.release = Some(Release {
                    started: now,
                    from: strength * delta.y.signum(),
                    kind: ReleaseKind::Impact,
                });
                return Outcome::Rebound;
            }
            return Outcome::Pass;
        }
        self.impact = None;
        if event.touch_phase == TouchPhase::Started {
            self.cancel(now);
            self.contact = Some(event.source);
        }
        if self.contact != Some(event.source) {
            return Outcome::Pass;
        }
        if self.distance == 0. && !vertical && delta.x.abs() > delta.y.abs() * AXIS_BIAS {
            self.contact = None;
        }
        let ending = matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled);
        if ending {
            self.contact = None;
        }
        if self.distance == 0. && (!edge || !vertical || ending) {
            return Outcome::Pass;
        }
        if self.distance == 0. && self.holding() {
            return Outcome::Pass;
        }
        self.release = None;
        let next = self.distance + f32::from(delta.y);
        if ending || next < THRESHOLD || !refreshable {
            self.snap = None;
        }
        if self.distance * next < 0. {
            self.distance = 0.;
            return Outcome::Follow;
        }
        self.distance = next;
        if ending {
            let refresh = refreshable && event.touch_phase == TouchPhase::Ended && next >= THRESHOLD;
            self.release = Some(Release {
                started: now,
                from: travel(next),
                kind: if refresh {
                    ReleaseKind::Refresh
                } else if refreshable {
                    ReleaseKind::Recoil(next)
                } else {
                    ReleaseKind::Impact
                },
            });
            self.distance = 0.;
            if refresh {
                Outcome::Refresh
            } else {
                Outcome::Rebound
            }
        } else if refreshable && next >= THRESHOLD && self.snap.is_none() {
            self.snap = Some(now);
            Outcome::Armed
        } else {
            Outcome::Follow
        }
    }

    fn sample(&mut self, now: Instant, refreshing: bool, reduced: bool) -> (f32, bool) {
        let Some(release) = &mut self.release else {
            return (travel(self.distance), false);
        };
        let t = if reduced {
            1.
        } else {
            feedback::rebound(now, release.started)
        };
        let holding = matches!(release.kind, ReleaseKind::Refresh);
        let target = if holding { HOLD } else { 0. };
        let y = target + (release.from - target) * (1. - t);
        if holding && !refreshing {
            *release = Release {
                started: now,
                from: y,
                kind: ReleaseKind::Recoil(THRESHOLD),
            };
        } else if t == 1. {
            if !holding {
                self.release = None;
            }
            return (y, false);
        }
        (y, true)
    }
}

impl MainView {
    pub(super) fn capture_pull(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let now = cx.background_executor().now();
        if event.modifiers.modified()
            || (event.touch_phase != TouchPhase::Started
                && matches!(self.history_swipe.motion, Motion::Horizontal { .. }))
            || !self.history_swipe_available(window, cx)
        {
            if self.history_swipe.pull.cancel(now) {
                cx.notify();
            }
            return false;
        }
        let mut pull = std::mem::take(&mut self.history_swipe.pull);
        let outcome = if let Some(scroll) = self.page_scroll(cx) {
            pull.input_at(
                event,
                scroll.handle,
                || self.page_can_refresh(cx) && !self.page_refreshing(cx),
                now,
            )
        } else {
            if pull.cancel(now) {
                cx.notify();
            }
            Outcome::Pass
        };
        self.history_swipe.pull = pull;
        if outcome == Outcome::Pass {
            return false;
        }
        cx.notify();
        if !matches!(event.source, ScrollSource::Touch | ScrollSource::Trackpad) {
            return false;
        }
        self.cancel_horizontal_swipe(cx);
        window.prevent_default();
        match outcome {
            Outcome::Armed => alignment_feedback(event, window),
            Outcome::Refresh | Outcome::Rebound => {
                self.history_swipe.suppress_momentum = true;
                if outcome == Outcome::Refresh {
                    self.refresh_page(window, cx);
                }
            }
            Outcome::Follow | Outcome::Pass => {}
        }
        true
    }

    pub(crate) fn gesture_content(
        &mut self,
        content: AnyElement,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = cx.background_executor().now();
        let reduced = cx.reduce_motion();
        let (x, side) = self.history_swipe.cue.frame(now, reduced, palette, window);
        let pull = &self.history_swipe.pull;
        if side.is_none() && pull.distance == 0. && pull.release.is_none() {
            return content;
        }
        let refreshing = pull.holding() && self.page_refreshing(cx);
        let progress = pull.progress(now, reduced);
        let scale = feedback::pop(pull.snap, now, reduced);
        let (y, moving) = self.history_swipe.pull.sample(now, refreshing, reduced);
        if moving || scale.is_some() {
            window.request_animation_frame();
        }
        let indicator =
            refreshing || progress > 0. && self.page_can_refresh(cx) && !self.page_refreshing(cx);
        let shift = if reduced { 0. } else { y };
        let mut surface = feedback::surface(content, x, shift);
        if indicator {
            surface = surface.child(feedback::refresh_cue(
                if reduced { HOLD } else { shift },
                progress,
                scale.unwrap_or(1.),
                refreshing,
                reduced,
                palette,
            ));
        }
        surface.children(side).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TouchPhase::*, div, point};
    use std::time::Duration;

    fn scroll(source: ScrollSource, phase: TouchPhase, y: f32) -> ScrollEvent {
        ScrollEvent {
            source,
            touch_phase: phase,
            delta: ScrollDelta::Pixels(point(px(0.), px(y))),
            ..Default::default()
        }
    }

    #[test]
    fn one_trackpad_contact_scrolls_the_viewport_then_pulls_at_the_edge() {
        use gpui_kit::{HitboxBehavior, ScrollHandle, TestAppContext, TestDispatcher, canvas};
        use std::{
            cell::{Cell, RefCell},
            rc::Rc,
        };

        struct Page(ScrollHandle, Rc<RefCell<Pull>>, Rc<Cell<usize>>, ScrollHandle);

        impl Render for Page {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let Self(scroll, pull, count, popup) = self;
                let (scroll, pull, count) = (scroll.clone(), pull.clone(), count.clone());
                div()
                    .relative()
                    .size(px(300.))
                    .child(
                        div()
                            .id("viewport")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .child(div().h(px(900.))),
                    )
                    .child(
                        canvas(
                            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                            move |_, hitbox, window, _| {
                                crate::navigation::swipe::on_page_scroll(
                                    window,
                                    hitbox.id,
                                    move |event, _, cx| {
                                        let Some(event) = event else {
                                            pull.borrow_mut().cancel(Instant::now());
                                            return;
                                        };
                                        let outcome = pull.borrow_mut().input_at(
                                            event,
                                            &scroll,
                                            || true,
                                            Instant::now(),
                                        );
                                        if outcome == Outcome::Refresh {
                                            count.set(count.get() + 1);
                                        }
                                        if outcome != Outcome::Pass {
                                            cx.stop_propagation();
                                        }
                                    },
                                );
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(
                        div()
                            .id("popup")
                            .absolute()
                            .top_0()
                            .right_0()
                            .size(px(120.))
                            .occlude()
                            .overflow_y_scroll()
                            .track_scroll(popup)
                            .child(div().h(px(600.))),
                    )
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let viewport = ScrollHandle::new();
        let count = Rc::new(Cell::new(0));
        let popup = ScrollHandle::new();
        let (_, cx) = app.add_window_view(|_, _| {
            Page(viewport.clone(), Default::default(), count.clone(), popup.clone())
        });
        cx.run_until_parked();
        let mut send = |x, phase, delta| {
            let mut event = scroll(ScrollSource::Trackpad, phase, delta);
            event.position = point(px(x), px(60.));
            cx.simulate_event(event);
            cx.run_until_parked();
        };
        send(240., Started, -90.);
        send(240., Ended, 0.);
        assert_eq!(popup.offset().y, px(-90.));
        send(240., Started, 90.);
        send(240., Ended, 0.);
        assert_eq!(popup.offset().y, Pixels::ZERO);
        assert_eq!(count.get(), 0);
        send(60., Started, -90.);
        send(60., Ended, 0.);
        assert_eq!(viewport.offset().y, px(-90.));
        send(60., Started, 90.);
        assert_eq!(viewport.offset().y, Pixels::ZERO);
        send(60., Moved, 85.);
        assert_eq!(count.get(), 0);
        send(60., Ended, 0.);
        assert_eq!(count.get(), 1);
    }

    #[test]
    fn only_direct_travel_beyond_the_edge_counts_and_release_fires_once() {
        for source in [ScrollSource::Trackpad, ScrollSource::Touch] {
            let mut pull = Pull::default();
            let now = Instant::now();
            let mut step =
                |phase, delta, edge| pull.input(&scroll(source, phase, delta), edge, true, now);
            assert_eq!(step(Started, 130., false), Outcome::Pass);
            assert_eq!(step(Moved, 79., true), Outcome::Follow);
            assert_eq!(step(Ended, 0., true), Outcome::Rebound);
            assert_eq!(step(Started, 5., false), Outcome::Pass);
            assert_eq!(step(Moved, 79., true), Outcome::Follow);
            assert_eq!(step(Ended, 1., true), Outcome::Refresh);
            assert_eq!(step(Ended, 100., true), Outcome::Pass);
            let later = now + Duration::from_millis(300);
            assert_eq!(pull.sample(later, true, false), (HOLD, false));
            assert_eq!(pull.sample(later, false, false), (HOLD, true));
            assert_eq!(pull.sample(later + Duration::from_millis(300), false, false), (0., false));
        }
    }

    #[test]
    fn refresh_curve_stays_centered_above_the_page_from_threshold_to_hold() {
        use gpui_kit::{Render, TestAppContext, TestDispatcher};

        struct Page(f32, bool);
        impl Render for Page {
            fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let palette = Palette::for_theme(&Default::default(), window);
                let body = div().size_full().debug_selector(|| "body".into()).into_any_element();
                div().flex().flex_col().size(px(300.)).child(
                    feedback::surface(body, 0., self.0)
                        .child(feedback::refresh_cue(self.0, 1., 1.26, self.1, false, palette)),
                )
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (view, cx) = app.add_window_view(|_, _| Page(travel(THRESHOLD), false));
        for (height, refreshing) in [(travel(THRESHOLD), false), (travel(1000.), false), (HOLD, true)] {
            view.update(cx, |page, cx| {
                *page = Page(height, refreshing);
                cx.notify();
            });
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                let mut paints = Vec::new();
                window.rendered_scene().paths[0].append_to(
                    &mut paints,
                    &mut Vec::new(),
                    &mut Vec::new(),
                );
                let outline = paints[0].bounds;
                let scale = window.scale_factor();
                assert!((outline.center().x.0 / scale - 150.).abs() < 1.);
                assert!(outline.size.width.0 / scale > 135.);
                assert!(outline.bottom().0 / scale <= height + 1.);
            });
            let body = cx.debug_bounds("body").unwrap();
            assert!((body.top() - px(height)).abs() <= px(1.));
            assert!(body.top() <= px(TOP_TRAVEL));
        }
    }

    #[test]
    fn crossing_the_refresh_threshold_pops_once_until_retracted() {
        let mut pull = Pull::default();
        let now = Instant::now();
        let mut step =
            |phase, delta| pull.input(&scroll(ScrollSource::Trackpad, phase, delta), true, true, now);
        assert_eq!(step(Started, 79.), Outcome::Follow);
        assert_eq!(step(Moved, 1.), Outcome::Armed);
        assert_eq!(step(Moved, 20.), Outcome::Follow);
        assert_eq!(step(Moved, -21.), Outcome::Follow);
        assert_eq!(step(Moved, 1.), Outcome::Armed);
        assert_eq!(step(Ended, 0.), Outcome::Refresh);
        assert!(pull.snap.is_none());
    }

    #[test]
    fn recoil_cancel_bottom_and_busy_pages_never_commit() {
        let now = Instant::now();
        for (amount, recoil, phase, available) in [
            (100., -21., Ended, true),
            (100., 0., Cancelled, true),
            (-100., 0., Ended, true),
            (100., 0., Ended, false),
        ] {
            let mut pull = Pull::default();
            let mut step =
                |phase, y| pull.input(&scroll(ScrollSource::Trackpad, phase, y), true, available, now);
            let expected = if amount >= THRESHOLD && available {
                Outcome::Armed
            } else {
                Outcome::Follow
            };
            assert_eq!(step(Started, amount), expected);
            assert_eq!(step(Moved, recoil), Outcome::Follow);
            assert_eq!(step(phase, 0.), Outcome::Rebound);
            assert_eq!(pull.sample(now, false, true), (0., false));
        }
    }

    #[test]
    fn long_momentum_hits_each_edge_only_once_until_a_new_gesture() {
        for direction in [1., -1.] {
            let mut pull = Pull::default();
            let start = Instant::now();
            let source = ScrollSource::TrackpadMomentum;
            let mut impacts = 0;
            for step in 0..60 {
                let now = start + Duration::from_millis(step * 16);
                pull.sample(now, false, false);
                let event = scroll(
                    source,
                    if step == 0 { Started } else { Moved },
                    direction * (60 - step) as f32,
                );
                if pull.input(&event, true, true, now) == Outcome::Rebound {
                    impacts += 1;
                }
            }
            assert_eq!(impacts, 1);
            let later = start + Duration::from_secs(1);
            assert_eq!(
                pull.input(&scroll(source, Ended, direction), true, true, later),
                Outcome::Pass
            );
            assert_eq!(
                pull.input(&scroll(source, Started, direction), true, true, later),
                Outcome::Rebound
            );
        }
    }

    #[test]
    fn continuous_wheel_input_rebounds_once_and_resets_after_a_pause() {
        for source in [ScrollSource::Wheel, ScrollSource::Pointer] {
            let mut pull = Pull::default();
            let start = Instant::now();
            let event = scroll(source, Moved, 12.);
            assert_eq!(pull.input(&event, true, true, start), Outcome::Rebound);
            for step in 1..10 {
                let now = start + Duration::from_millis(step * 60);
                pull.sample(now, false, false);
                assert_eq!(pull.input(&event, true, true, now), Outcome::Pass);
            }
            assert_eq!(
                pull.input(&event, true, true, start + Duration::from_secs(1)),
                Outcome::Rebound
            );
        }
    }

    #[test]
    fn momentum_and_wheel_can_only_bounce_even_after_an_armed_pull() {
        let now = Instant::now();
        for source in [
            ScrollSource::TrackpadMomentum,
            ScrollSource::Pointer,
            ScrollSource::Wheel,
        ] {
            let mut pull = Pull::default();
            pull.input(&scroll(ScrollSource::Trackpad, Started, 120.), true, true, now);
            assert_eq!(pull.input(&scroll(source, Started, 120.), true, true, now), Outcome::Rebound);
            assert_eq!(pull.input(&scroll(source, Ended, 120.), true, true, now), Outcome::Pass);
            assert_eq!(
                pull.input(&scroll(ScrollSource::Trackpad, Ended, 0.), true, true, now),
                Outcome::Pass
            );
        }
    }
}
