use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    Bounds, DispatchPhase, Div, HitboxBehavior, HitboxId, MouseExitEvent, MouseMoveEvent, Pixels,
    Point, ScrollEvent, ScrollHandle, ScrollSource, Stateful, TouchPhase, canvas, div, prelude::*,
};

const SCROLL_IDLE: Duration = Duration::from_millis(350);
const POINTER_SLOP: f32 = 4.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target<Id> {
    Outer,
    Inner(Id),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Route<Id> {
    #[default]
    Native,
    Latched(Target<Id>),
}

#[derive(Clone, Copy)]
enum Input {
    Wheel,
    Contact,
    AwaitingMomentum,
    Momentum,
}

#[derive(Clone, Copy)]
struct Gesture<Id> {
    target: Target<Id>,
    input: Input,
    position: Point<Pixels>,
    last: Instant,
    check_edge: bool,
}

impl<Id> Gesture<Id> {
    fn continues(&self, event: &ScrollEvent, now: Instant) -> bool {
        let recent = now.saturating_duration_since(self.last) < SCROLL_IDLE;
        match (self.input, event.source) {
            (Input::Wheel, ScrollSource::Wheel | ScrollSource::Pointer) => {
                recent && !pointer_moved(self.position, event.position)
            }
            (Input::Contact, ScrollSource::Trackpad) => event.touch_phase != TouchPhase::Started,
            (
                Input::Contact | Input::AwaitingMomentum | Input::Momentum,
                ScrollSource::TrackpadMomentum,
            ) => recent,
            _ => false,
        }
    }
}

fn pointer_moved(previous: Point<Pixels>, current: Point<Pixels>) -> bool {
    let delta = current - previous;
    f32::from(delta.x).hypot(f32::from(delta.y)) >= POINTER_SLOP
}

struct Latch<Id>(Option<Gesture<Id>>);

impl<Id: Copy> Latch<Id> {
    fn move_pointer(&mut self, position: Point<Pixels>) {
        if self
            .0
            .is_some_and(|gesture| pointer_moved(gesture.position, position))
        {
            self.0 = None;
        }
    }

    fn update(
        &mut self,
        event: &ScrollEvent,
        delta: Point<Pixels>,
        now: Instant,
        hit: Option<Id>,
        visible: impl FnOnce(Id) -> bool,
        can_scroll: impl FnOnce(Id, Pixels) -> bool,
    ) -> Route<Id> {
        if event.touch_phase == TouchPhase::Cancelled {
            self.0 = None;
            return Route::Native;
        }
        if event.source.is_trackpad() && delta.x.abs() > delta.y.abs() {
            return Route::Native;
        }
        let input = match event.source {
            ScrollSource::Wheel | ScrollSource::Pointer => Input::Wheel,
            ScrollSource::Trackpad if event.touch_phase == TouchPhase::Ended => {
                Input::AwaitingMomentum
            }
            ScrollSource::Trackpad => Input::Contact,
            ScrollSource::TrackpadMomentum => Input::Momentum,
            ScrollSource::Touch => {
                self.0 = None;
                return Route::Native;
            }
        };
        let mut gesture = self
            .0
            .filter(|gesture| gesture.continues(event, now))
            .unwrap_or(Gesture {
                target: hit.map_or(Target::Outer, Target::Inner),
                input,
                position: event.position,
                last: now,
                check_edge: matches!(input, Input::Contact),
            });
        if let Target::Inner(id) = gesture.target {
            if !visible(id) {
                gesture.target = Target::Outer;
            } else if gesture.check_edge
                && matches!(input, Input::Contact)
                && delta.y != Pixels::ZERO
            {
                if !can_scroll(id, delta.y) {
                    gesture.target = Target::Outer;
                }
                gesture.check_edge = false;
            }
        }
        gesture.input = input;
        gesture.position = event.position;
        gesture.last = now;
        self.0 = (!(matches!(input, Input::Momentum) && event.touch_phase == TouchPhase::Ended))
            .then_some(gesture);
        Route::Latched(gesture.target)
    }
}

pub(crate) struct ScrollLatch<Id>(Rc<RefCell<Latch<Id>>>);

impl<Id> Default for ScrollLatch<Id> {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Latch(None))))
    }
}

#[derive(Clone, Copy)]
struct VisibleRegion {
    bounds: Bounds<Pixels>,
    hitbox: HitboxId,
}

struct Region<Id> {
    id: Id,
    scroll: ScrollHandle,
    visible: Rc<Cell<Option<VisibleRegion>>>,
}

struct Frame<Id> {
    latch: Rc<RefCell<Latch<Id>>>,
    regions: RefCell<Vec<Region<Id>>>,
    route: Cell<Route<Id>>,
}

pub(crate) struct ScrollFrame<Id>(Rc<Frame<Id>>);

impl<Id> ScrollLatch<Id> {
    pub(crate) fn frame(&self) -> ScrollFrame<Id> {
        ScrollFrame(Rc::new(Frame {
            latch: self.0.clone(),
            regions: RefCell::default(),
            route: Cell::new(Route::Native),
        }))
    }
}

fn visible_bounds(bounds: Bounds<Pixels>, clip: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let clipped = bounds.intersect(&clip);
    (!clipped.is_empty()).then_some(clipped)
}

fn clamp_offset(y: Pixels, max: Pixels) -> Pixels {
    y.clamp(-max, Pixels::ZERO)
}

fn can_scroll(scroll: &ScrollHandle, delta: Pixels) -> bool {
    let max = scroll.max_offset().y;
    let y = clamp_offset(scroll.offset().y, max);
    clamp_offset(y + delta, max) != y
}

fn nested_motion<Id: Eq>(
    route: Route<Id>,
    id: Id,
    previous: Point<Pixels>,
    mut offset: Point<Pixels>,
    max: Pixels,
    trackpad: bool,
) -> (Point<Pixels>, bool) {
    let owns_scroll = match route {
        Route::Latched(Target::Inner(target)) if target == id => true,
        Route::Native => false,
        Route::Latched(_) => return (previous, false),
    };
    offset.y = clamp_offset(offset.y, max);
    (
        offset,
        owns_scroll && trackpad || offset.y != clamp_offset(previous.y, max),
    )
}

impl<Id: Copy + Eq + 'static> ScrollFrame<Id> {
    pub(crate) fn observe(&self, viewport: Div) -> Div {
        let frame = self.0.clone();
        viewport.relative().child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal).id,
                move |_, hitbox, window, _| {
                    let latch = frame.latch.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, _| {
                        if phase == DispatchPhase::Capture {
                            latch.borrow_mut().move_pointer(event.position);
                        }
                    });
                    let latch = frame.latch.clone();
                    window.on_mouse_event(move |_: &MouseExitEvent, phase, _, _| {
                        if phase == DispatchPhase::Capture {
                            latch.borrow_mut().0 = None;
                        }
                    });
                    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        frame.route.set(Route::Native);
                        if !hitbox.should_handle_scroll(window) {
                            return;
                        }
                        let regions = frame.regions.borrow();
                        let hit = regions.iter().rev().find_map(|region| {
                            let visible = region.visible.get()?;
                            visible
                                .hitbox
                                .should_handle_scroll(window)
                                .then_some(region.id)
                        });
                        frame.route.set(frame.latch.borrow_mut().update(
                            event,
                            event.delta.pixel_delta(window.line_height()),
                            cx.background_executor().now(),
                            hit,
                            |id| {
                                regions
                                    .iter()
                                    .any(|region| region.id == id && region.visible.get().is_some())
                            },
                            |id, delta| {
                                regions.iter().any(|region| {
                                    region.id == id && can_scroll(&region.scroll, delta)
                                })
                            },
                        ));
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    pub(crate) fn chain_vertical_scroll(
        &self,
        id: Id,
        scroll: &ScrollHandle,
        content: impl IntoElement,
    ) -> Stateful<Div> {
        let scroll = scroll.clone();
        let visible = Rc::new(Cell::new(None));
        self.0.regions.borrow_mut().push(Region {
            id,
            scroll: scroll.clone(),
            visible: visible.clone(),
        });
        let frame = self.0.clone();
        div()
            .id("nested-scroll-chain")
            .relative()
            .flex_none()
            .child(
                canvas(
                    |bounds, window, _| {
                        let bounds = visible_bounds(bounds, window.content_mask().bounds)?;
                        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal).id;
                        Some(VisibleRegion { bounds, hitbox })
                    },
                    move |_, region, window, _| {
                        visible.set(region);
                        let Some(region) = region else { return };
                        let view = window.current_view();
                        let line_height = window.line_height();
                        let mut previous = scroll.offset();
                        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture {
                                previous = scroll.offset();
                                return;
                            }
                            let route = frame.route.get();
                            let native_hit = region.hitbox.should_handle_scroll(window);
                            let actual = scroll.offset();
                            let mut offset = actual;
                            if !native_hit {
                                if route != Route::Latched(Target::Inner(id))
                                    || region.bounds.contains(&event.position)
                                {
                                    return;
                                }
                                let delta = event.delta.pixel_delta(line_height);
                                offset.y +=
                                    if !event.source.is_trackpad() && delta.y == Pixels::ZERO {
                                        delta.x
                                    } else {
                                        delta.y
                                    };
                            }
                            let (offset, stop) = nested_motion(
                                route,
                                id,
                                previous,
                                offset,
                                scroll.max_offset().y,
                                event.source.is_trackpad(),
                            );
                            if offset != actual {
                                scroll.set_offset(offset);
                                if !native_hit {
                                    cx.notify(view);
                                }
                            }
                            if stop {
                                cx.stop_propagation();
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{ScrollDelta, point, px, size};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum List {
        Episodes,
        Danmaku,
    }

    const OUTER: Route<List> = Route::Latched(Target::Outer);
    const EPISODES: Route<List> = Route::Latched(Target::Inner(List::Episodes));
    const DANMAKU: Route<List> = Route::Latched(Target::Inner(List::Danmaku));

    struct GestureTest {
        latch: Latch<List>,
        now: Instant,
        position: Point<Pixels>,
        hit: Option<List>,
        drawn: Option<List>,
        can_scroll: bool,
    }

    impl GestureTest {
        fn new(hit: Option<List>) -> Self {
            Self {
                latch: Latch(None),
                now: Instant::now(),
                position: point(px(20.), px(20.)),
                hit,
                drawn: Some(List::Episodes),
                can_scroll: true,
            }
        }

        fn wait(&mut self, ms: u64) {
            self.now += Duration::from_millis(ms);
        }

        fn send(
            &mut self,
            source: ScrollSource,
            touch_phase: TouchPhase,
            x: f32,
            y: f32,
        ) -> Route<List> {
            let delta = point(px(x), px(y));
            self.latch.update(
                &ScrollEvent {
                    position: self.position,
                    delta: ScrollDelta::Pixels(delta),
                    source,
                    touch_phase,
                    ..ScrollEvent::default()
                },
                delta,
                self.now,
                self.hit,
                |id| self.drawn == Some(id),
                |_, _| self.can_scroll,
            )
        }

        fn wheel(&mut self) -> Route<List> {
            self.send(ScrollSource::Wheel, TouchPhase::Moved, 0., -20.)
        }
    }

    #[test]
    fn outer_trackpad_latch_survives_the_list_moving_under_the_pointer_and_momentum() {
        use ScrollSource::{Trackpad, TrackpadMomentum};
        use TouchPhase::{Ended, Moved, Started};

        let mut gesture = GestureTest::new(None);
        assert_eq!(gesture.send(Trackpad, Started, 0., 0.), OUTER);
        gesture.hit = Some(List::Episodes);
        assert_eq!(gesture.send(Trackpad, Moved, 0., -10.), OUTER);
        assert_eq!(gesture.send(Trackpad, Ended, 0., 0.), OUTER);
        for phase in [Started, Moved, Ended] {
            gesture.wait(10);
            assert_eq!(gesture.send(TrackpadMomentum, phase, 0., -5.), OUTER);
        }
        assert_eq!(gesture.send(Trackpad, Moved, 0., -5.), EPISODES);
    }

    #[test]
    fn inner_trackpad_keeps_momentum_at_the_edge_but_a_new_gesture_can_chain() {
        use ScrollSource::{Trackpad, TrackpadMomentum};
        use TouchPhase::{Ended, Moved, Started};

        let mut gesture = GestureTest::new(Some(List::Episodes));
        assert_eq!(gesture.send(Trackpad, Started, 0., -10.), EPISODES);
        gesture.can_scroll = false;
        assert_eq!(gesture.send(Trackpad, Moved, 0., -10.), EPISODES);
        assert_eq!(gesture.send(Trackpad, Ended, 0., 0.), EPISODES);
        assert_eq!(gesture.send(TrackpadMomentum, Moved, 0., -5.), EPISODES);
        let bottom = point(px(0.), px(-100.));
        let overshoot = point(px(0.), px(-105.));
        assert_eq!(
            nested_motion(EPISODES, List::Episodes, bottom, overshoot, px(100.), true),
            (bottom, true)
        );
        assert_eq!(gesture.send(Trackpad, Started, 0., 0.), EPISODES);
        assert_eq!(gesture.send(Trackpad, Moved, 0., -10.), OUTER);
        gesture.can_scroll = true;
        assert_eq!(gesture.send(Trackpad, Started, 0., 10.), EPISODES);
    }

    #[test]
    fn wheel_bursts_hold_the_outer_target_until_the_idle_threshold() {
        let mut gesture = GestureTest::new(None);
        assert_eq!(gesture.wheel(), OUTER);
        gesture.hit = Some(List::Episodes);
        gesture.wait(349);
        assert_eq!(gesture.wheel(), OUTER);
        gesture.wait(350);
        assert_eq!(gesture.wheel(), EPISODES);
    }

    #[test]
    fn active_pointer_movement_and_adjacent_wheel_positions_unlock_at_four_pixels() {
        let mut gesture = GestureTest::new(None);
        let start = gesture.position;
        assert_eq!(gesture.wheel(), OUTER);
        gesture.hit = Some(List::Episodes);

        gesture.latch.move_pointer(start + point(px(3.99), px(0.)));
        assert_eq!(gesture.wheel(), OUTER);
        gesture.latch.move_pointer(start + point(px(4.), px(0.)));
        gesture.position += point(px(4.), px(0.));
        assert_eq!(gesture.wheel(), EPISODES);

        gesture.hit = None;
        gesture.wait(350);
        assert_eq!(gesture.wheel(), OUTER);
        gesture.hit = Some(List::Episodes);
        gesture.position += point(px(4.), px(0.));
        assert_eq!(gesture.wheel(), EPISODES);
    }

    #[test]
    fn horizontal_trackpad_events_leave_the_vertical_lock_alone() {
        use ScrollSource::{Trackpad, TrackpadMomentum};
        use TouchPhase::{Ended, Moved, Started};

        let mut gesture = GestureTest::new(None);
        assert_eq!(gesture.send(Trackpad, Started, 0., -10.), OUTER);
        gesture.hit = Some(List::Episodes);
        assert_eq!(gesture.send(Trackpad, Moved, 10., -1.), Route::Native);
        assert_eq!(gesture.send(Trackpad, Ended, 0., 0.), OUTER);
        assert_eq!(gesture.send(TrackpadMomentum, Moved, 0., -3.), OUTER);
        gesture.wait(350);
        assert_eq!(gesture.send(TrackpadMomentum, Moved, 0., -3.), EPISODES);
    }

    #[test]
    fn replacing_or_clipping_a_list_does_not_retarget_an_active_gesture() {
        use ScrollSource::Trackpad;
        use TouchPhase::{Moved, Started};

        let viewport = Bounds::new(point(px(0.), px(0.)), size(px(100.), px(100.)));
        let hidden = Bounds::new(point(px(0.), px(100.)), size(px(100.), px(40.)));
        let shown = Bounds::new(point(px(0.), px(80.)), size(px(100.), px(40.)));
        assert!(visible_bounds(hidden, viewport).is_none());
        let shown = visible_bounds(shown, viewport).unwrap();
        assert!(shown.contains(&point(px(10.), px(90.))));
        assert!(!shown.contains(&point(px(10.), px(110.))));

        let mut gesture = GestureTest::new(Some(List::Episodes));
        assert_eq!(gesture.send(Trackpad, Started, 0., -10.), EPISODES);
        gesture.drawn = Some(List::Danmaku);
        gesture.hit = Some(List::Danmaku);
        assert_eq!(gesture.send(Trackpad, Moved, 0., -10.), OUTER);
        assert_eq!(gesture.send(Trackpad, Started, 0., -10.), DANMAKU);
        gesture.drawn = None;
        assert_eq!(gesture.send(Trackpad, Started, 0., -10.), OUTER);
    }

    #[test]
    fn outer_latch_restores_both_axes_and_wheel_can_chain_at_the_edge() {
        let bottom = point(px(-4.), px(-100.));
        let overshoot = point(px(-8.), px(-120.));
        assert_eq!(
            nested_motion(OUTER, List::Episodes, bottom, overshoot, px(100.), false),
            (bottom, false)
        );
        assert_eq!(
            nested_motion(EPISODES, List::Episodes, bottom, overshoot, px(100.), false),
            (point(px(-8.), px(-100.)), false)
        );
        let above = point(px(-4.), px(-95.));
        assert_eq!(
            nested_motion(EPISODES, List::Episodes, above, overshoot, px(100.), false),
            (point(px(-8.), px(-100.)), true)
        );
    }
}
