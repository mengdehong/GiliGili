use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, Bounds, DispatchPhase, Div, ElementId, HitboxBehavior, HitboxId, List, ListState,
    MouseExitEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, ScrollHandle, ScrollSource, Stateful,
    TouchPhase, Window, canvas, div, prelude::*,
};

use super::stop_vertical_scroll_propagation;

const SCROLL_IDLE: Duration = Duration::from_millis(350);
const EDGE_HANDOFF_IDLE: Duration = Duration::from_millis(200);
const EDGE_DWELL: Duration = Duration::from_millis(300);
const POINTER_SLOP: f32 = 4.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target<Id> {
    Outer,
    OuterAfterEdge(Id),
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
    notified_near_end: bool,
}

impl<Id> Gesture<Id> {
    fn continues(&self, event: &ScrollEvent, now: Instant, wheel_latch: WheelLatch) -> bool {
        match (self.input, event.source) {
            (Input::Wheel, ScrollSource::Wheel | ScrollSource::Pointer) => {
                let idle = if matches!(self.target, Target::OuterAfterEdge(_)) {
                    EDGE_HANDOFF_IDLE
                } else {
                    SCROLL_IDLE
                };
                let recent = now.saturating_duration_since(self.last) < idle;
                let moved = pointer_moved(self.position, event.position);
                match wheel_latch {
                    WheelLatch::UntilPointerMoves => recent && !moved,
                    WheelLatch::KeepOuterUnderPointer => {
                        recent || !moved && matches!(self.target, Target::Outer)
                    }
                }
            }
            (Input::Contact, ScrollSource::Trackpad) => event.touch_phase != TouchPhase::Started,
            (Input::Contact | Input::AwaitingMomentum, ScrollSource::TrackpadMomentum) => true,
            (Input::Momentum, ScrollSource::TrackpadMomentum) => {
                event.touch_phase != TouchPhase::Started
            }
            _ => false,
        }
    }
}

fn pointer_moved(previous: Point<Pixels>, current: Point<Pixels>) -> bool {
    let delta = current - previous;
    f32::from(delta.x).hypot(f32::from(delta.y)) >= POINTER_SLOP
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum WheelLatch {
    #[default]
    UntilPointerMoves,
    KeepOuterUnderPointer,
}

#[derive(Clone, Copy)]
enum EdgeHandoff {
    OnContactStart,
    AfterDwell,
    ContentFits,
}

struct Boundary<Id> {
    id: Id,
    down: bool,
    since: Instant,
}

struct Latch<Id> {
    gesture: Option<Gesture<Id>>,
    boundary: Option<Boundary<Id>>,
    wheel_latch: WheelLatch,
}

impl<Id: Clone + Eq> Latch<Id> {
    fn move_pointer(&mut self, position: Point<Pixels>) {
        if self.gesture.as_ref().is_some_and(|gesture| {
            matches!(gesture.input, Input::Wheel) && pointer_moved(gesture.position, position)
        }) {
            self.boundary = None;
            if self.wheel_latch == WheelLatch::UntilPointerMoves {
                self.gesture = None;
            }
        }
    }

    fn scroll_outside(&mut self, event: &ScrollEvent) {
        self.boundary = None;
        if matches!(
            (event.source, event.touch_phase),
            (_, TouchPhase::Cancelled)
                | (ScrollSource::Trackpad, TouchPhase::Started)
                | (ScrollSource::TrackpadMomentum, TouchPhase::Ended)
        ) {
            self.gesture = None;
        }
    }

    fn dwell_elapsed(&mut self, id: &Id, delta: Pixels, now: Instant) -> bool {
        let down = delta < Pixels::ZERO;
        let boundary = self
            .boundary
            .take()
            .filter(|edge| &edge.id == id && edge.down == down)
            .unwrap_or_else(|| Boundary { id: id.clone(), down, since: now });
        let elapsed = now.saturating_duration_since(boundary.since) >= EDGE_DWELL;
        self.boundary = Some(boundary);
        elapsed
    }

    fn notify_near_end(&mut self, notify: impl FnOnce() -> bool) {
        if let Some(gesture) = self.gesture.as_mut()
            && !gesture.notified_near_end
        {
            gesture.notified_near_end = notify();
        }
    }

    fn update(
        &mut self,
        event: &ScrollEvent,
        delta: Point<Pixels>,
        now: Instant,
        hit: Option<Id>,
        visible: impl FnOnce(&Id) -> bool,
        edge_handoff: impl FnOnce(&Id, Pixels) -> Option<EdgeHandoff>,
    ) -> Route<Id> {
        if event.touch_phase == TouchPhase::Cancelled {
            self.gesture = None;
            self.boundary = None;
            return Route::Native;
        }
        let horizontal = event.source.is_trackpad() && delta.x.abs() > delta.y.abs();
        let input = match event.source {
            ScrollSource::Wheel | ScrollSource::Pointer => Input::Wheel,
            ScrollSource::Trackpad if event.touch_phase == TouchPhase::Ended => Input::AwaitingMomentum,
            ScrollSource::Trackpad => Input::Contact,
            ScrollSource::TrackpadMomentum => Input::Momentum,
            ScrollSource::Touch => {
                self.gesture = None;
                self.boundary = None;
                return Route::Native;
            }
        };
        let mut gesture = self
            .gesture
            .take()
            .filter(|gesture| gesture.continues(event, now, self.wheel_latch))
            .unwrap_or_else(|| Gesture {
                target: match input {
                    Input::AwaitingMomentum | Input::Momentum => Target::Outer,
                    _ => hit.clone().map_or(Target::Outer, Target::Inner),
                },
                input,
                position: event.position,
                last: now,
                check_edge: matches!(input, Input::Contact | Input::Wheel),
                notified_near_end: false,
            });
        let vertical_motion = !horizontal && delta.y != Pixels::ZERO;
        if vertical_motion
            && matches!(input, Input::Contact | Input::Wheel)
            && let Target::OuterAfterEdge(id) = &gesture.target
            && hit.as_ref() == Some(id)
            && self
                .boundary
                .as_ref()
                .is_some_and(|edge| edge.down != (delta.y < Pixels::ZERO))
        {
            gesture.target = Target::Inner(id.clone());
        }
        if let Target::Inner(id) = &gesture.target {
            if !visible(id) {
                gesture.target = Target::Outer;
                self.boundary = None;
            } else if vertical_motion {
                match edge_handoff(id, delta.y) {
                    Some(EdgeHandoff::OnContactStart)
                        if gesture.check_edge && matches!(input, Input::Contact) =>
                    {
                        gesture.target = Target::Outer;
                    }
                    Some(EdgeHandoff::AfterDwell) => {
                        if self.dwell_elapsed(id, delta.y, now) {
                            gesture.target = Target::OuterAfterEdge(id.clone());
                        }
                    }
                    Some(EdgeHandoff::ContentFits) => {
                        self.boundary = None;
                        gesture.target = Target::OuterAfterEdge(id.clone());
                    }
                    _ => self.boundary = None,
                }
                if matches!(input, Input::Contact | Input::Wheel) {
                    gesture.check_edge = false;
                }
            }
        } else if matches!(gesture.target, Target::Outer) {
            self.boundary = None;
        }
        gesture.input = input;
        if self.wheel_latch == WheelLatch::UntilPointerMoves {
            gesture.position = event.position;
        }
        gesture.last = now;
        let route = if horizontal {
            Route::Native
        } else {
            Route::Latched(gesture.target.clone())
        };
        self.gesture = (!(matches!(input, Input::Momentum) && event.touch_phase == TouchPhase::Ended))
            .then_some(gesture);
        route
    }
}

pub struct ScrollLatch<Id>(Rc<RefCell<Latch<Id>>>);

impl<Id> Default for ScrollLatch<Id> {
    fn default() -> Self {
        Self::new(WheelLatch::default())
    }
}

#[derive(Clone, Copy)]
struct VisibleRegion {
    bounds: Bounds<Pixels>,
    hitbox: HitboxId,
}

impl<Id: Eq> Route<Id> {
    fn owns_inner(&self, id: &Id) -> bool {
        matches!(self, Self::Latched(Target::Inner(target)) if target == id)
    }

    fn handed_off_from(&self, id: &Id) -> bool {
        matches!(self, Self::Latched(Target::OuterAfterEdge(target)) if target == id)
    }

    fn forwards_to(&self, id: &Id, region: Option<VisibleRegion>, position: Point<Pixels>) -> bool {
        self.owns_inner(id) && region.is_some_and(|region| !region.bounds.contains(&position))
    }
}

struct Region<Id> {
    id: Id,
    edge_handoff: Box<dyn Fn(Pixels) -> Option<EdgeHandoff>>,
    visible: Rc<Cell<Option<VisibleRegion>>>,
}

struct Frame<Id> {
    latch: Rc<RefCell<Latch<Id>>>,
    regions: RefCell<Vec<Region<Id>>>,
    route: RefCell<Route<Id>>,
}

#[derive(Clone)]
pub struct ScrollFrame<Id>(Rc<Frame<Id>>);

type NearEndCallback = Box<dyn Fn(&mut App) -> bool>;

pub struct NestedListRouting<'a> {
    pub frame: &'a ScrollFrame<ElementId>,
    pub id: ElementId,
    pub on_near_end: Option<NearEndCallback>,
}

impl<Id> ScrollLatch<Id> {
    pub fn new(wheel_latch: WheelLatch) -> Self {
        Self(Rc::new(RefCell::new(Latch { gesture: None, boundary: None, wheel_latch })))
    }

    pub fn frame(&self) -> ScrollFrame<Id> {
        ScrollFrame(Rc::new(Frame {
            latch: self.0.clone(),
            regions: RefCell::default(),
            route: RefCell::default(),
        }))
    }
}

fn visible_bounds(bounds: Bounds<Pixels>, clip: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let clipped = bounds.intersect(&clip);
    (!clipped.is_empty()).then_some(clipped)
}

fn scroll_region(bounds: Bounds<Pixels>, window: &mut Window, _: &mut App) -> Option<VisibleRegion> {
    let bounds = visible_bounds(bounds, window.content_mask().bounds)?;
    let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal).id;
    Some(VisibleRegion { bounds, hitbox })
}

fn clamp_offset(y: Pixels, max: Pixels) -> Pixels {
    y.clamp(-max, Pixels::ZERO)
}

fn can_scroll(scroll: &ScrollHandle, delta: Pixels) -> bool {
    let max = scroll.max_offset().y;
    let y = clamp_offset(scroll.offset().y, max);
    clamp_offset(y + delta, max) != y
}

fn list_remaining_distance(list: &ListState) -> Option<Pixels> {
    let viewport = list.viewport_bounds();
    let last = list.bounds_for_item(list.item_count().checked_sub(1)?)?;
    Some((last.bottom() - viewport.bottom()).max(Pixels::ZERO))
}

pub(super) fn list_can_scroll(list: &ListState, delta: Pixels) -> bool {
    if delta > Pixels::ZERO {
        list.scroll_px_offset_for_scrollbar().y < Pixels::ZERO
    } else {
        delta < Pixels::ZERO
            && list
                .is_scrolled_to_end()
                .map_or_else(|| list_remaining_distance(list) != Some(Pixels::ZERO), |at_end| !at_end)
    }
}

fn approaches_list_end(remaining: Option<Pixels>, viewport_height: Pixels, delta: Pixels) -> bool {
    delta < Pixels::ZERO
        && viewport_height > Pixels::ZERO
        && remaining.is_some_and(|remaining| remaining + delta <= viewport_height / 2.)
}

fn nested_motion<Id: Eq>(
    route: &Route<Id>,
    id: &Id,
    previous: Point<Pixels>,
    mut offset: Point<Pixels>,
    max: Pixels,
    trackpad: bool,
) -> (Point<Pixels>, bool) {
    let owns_scroll = route.owns_inner(id);
    if !owns_scroll && !matches!(route, Route::Native) {
        return (previous, false);
    }
    offset.y = clamp_offset(offset.y, max);
    (offset, owns_scroll && trackpad || offset.y != clamp_offset(previous.y, max))
}

impl<Id: Clone + Eq + 'static> ScrollFrame<Id> {
    pub fn observe<E: ParentElement + Styled>(&self, viewport: E) -> E {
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
                            let mut latch = latch.borrow_mut();
                            latch.gesture = None;
                            latch.boundary = None;
                        }
                    });
                    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        let mut route = frame.route.borrow_mut();
                        *route = Route::Native;
                        if !hitbox.should_handle_scroll(window) {
                            frame.latch.borrow_mut().scroll_outside(event);
                            return;
                        }
                        let regions = frame.regions.borrow();
                        let hit = regions.iter().rev().find_map(|region| {
                            let visible = region.visible.get()?;
                            visible.hitbox.should_handle_scroll(window).then(|| region.id.clone())
                        });
                        *route = frame.latch.borrow_mut().update(
                            event,
                            event.delta.pixel_delta(window.line_height()),
                            cx.background_executor().now(),
                            hit,
                            |id| {
                                regions
                                    .iter()
                                    .any(|region| &region.id == id && region.visible.get().is_some())
                            },
                            |id, delta| {
                                regions
                                    .iter()
                                    .find(|region| &region.id == id && region.visible.get().is_some())
                                    .and_then(|region| (region.edge_handoff)(delta))
                            },
                        );
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    fn register_region(
        &self,
        id: Id,
        edge_handoff: impl Fn(Pixels) -> Option<EdgeHandoff> + 'static,
    ) -> Rc<Cell<Option<VisibleRegion>>> {
        let visible = Rc::new(Cell::new(None));
        self.0.regions.borrow_mut().push(Region {
            id,
            edge_handoff: Box::new(edge_handoff),
            visible: visible.clone(),
        });
        visible
    }

    pub(super) fn chain_list(
        &self,
        id: Id,
        state: &ListState,
        viewport: Div,
        list: List,
        on_near_end: Option<NearEndCallback>,
    ) -> Div {
        let scroll = state.clone();
        let state = state.clone();
        let visible = self.register_region(id.clone(), move |delta| {
            if list_can_scroll(&state, delta) {
                None
            } else if state.scroll_px_offset_for_scrollbar().y == Pixels::ZERO
                && list_remaining_distance(&state) == Some(Pixels::ZERO)
            {
                Some(EdgeHandoff::ContentFits)
            } else {
                Some(EdgeHandoff::AfterDwell)
            }
        });
        let region = visible.clone();
        let frame = self.0.clone();
        viewport
            .relative()
            .child(
                canvas(scroll_region, move |_, bounds, _, _| visible.set(bounds))
                    .absolute()
                    .inset_0(),
            )
            .child(list.with_scroll_routing(move |event, hit, window, cx| {
                let route = frame.route.borrow();
                let owns_scroll = route.owns_inner(&id);
                let delta = event.delta.pixel_delta(window.line_height()).y;
                let accepts = if hit {
                    owns_scroll || matches!(*route, Route::Native) && list_can_scroll(&scroll, delta)
                } else {
                    route.forwards_to(&id, region.get(), event.position)
                };
                let at_handoff = hit && route.handed_off_from(&id);
                drop(route);
                if accepts {
                    stop_vertical_scroll_propagation(event, window, cx);
                }
                if (owns_scroll || at_handoff)
                    && let Some(callback) = &on_near_end
                {
                    frame.latch.borrow_mut().notify_near_end(|| {
                        approaches_list_end(
                            list_remaining_distance(&scroll),
                            scroll.viewport_bounds().size.height,
                            delta,
                        ) && callback(cx)
                    });
                }
                accepts
            }))
    }

    pub fn chain_vertical_scroll(
        &self,
        id: Id,
        scroll: &ScrollHandle,
        content: impl IntoElement,
    ) -> Stateful<Div> {
        let scroll = scroll.clone();
        let visible = self.register_region(id.clone(), {
            let scroll = scroll.clone();
            move |delta| (!can_scroll(&scroll, delta)).then_some(EdgeHandoff::OnContactStart)
        });
        let frame = self.0.clone();
        div()
            .id("nested-scroll-chain")
            .relative()
            .flex_none()
            .child(
                canvas(scroll_region, move |_, region, window, _| {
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
                        let route = frame.route.borrow();
                        let native_hit = region.hitbox.should_handle_scroll(window);
                        let actual = scroll.offset();
                        let mut offset = actual;
                        if !native_hit {
                            if !route.forwards_to(&id, Some(region), event.position) {
                                return;
                            }
                            let delta = event.delta.pixel_delta(line_height);
                            offset.y += if !event.source.is_trackpad() && delta.y == Pixels::ZERO {
                                delta.x
                            } else {
                                delta.y
                            };
                        }
                        let (offset, stop) = nested_motion(
                            &route,
                            &id,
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
                })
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
        Replies,
    }

    const OUTER: Route<List> = Route::Latched(Target::Outer);
    const AFTER_EDGE: Route<List> = Route::Latched(Target::OuterAfterEdge(List::Replies));
    const EPISODES: Route<List> = Route::Latched(Target::Inner(List::Episodes));
    const DANMAKU: Route<List> = Route::Latched(Target::Inner(List::Danmaku));
    const REPLIES: Route<List> = Route::Latched(Target::Inner(List::Replies));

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
                latch: Latch {
                    gesture: None,
                    boundary: None,
                    wheel_latch: WheelLatch::default(),
                },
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
                |id| self.drawn.as_ref() == Some(id),
                |id, _| {
                    (!self.can_scroll).then_some(match id {
                        List::Replies => EdgeHandoff::AfterDwell,
                        _ => EdgeHandoff::OnContactStart,
                    })
                },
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
        gesture.hit = Some(List::Replies);
        gesture.drawn = gesture.hit;
        gesture.position += point(px(0.), px(30.));
        gesture.latch.move_pointer(gesture.position);
        assert_eq!(gesture.send(Trackpad, Moved, 0., -10.), OUTER);
        assert_eq!(gesture.send(Trackpad, Ended, 0., 0.), OUTER);
        for phase in [Started, Moved, Ended] {
            gesture.wait(10);
            assert_eq!(gesture.send(TrackpadMomentum, phase, 0., -5.), OUTER);
        }
        assert_eq!(gesture.send(Trackpad, Started, 0., -5.), REPLIES);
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
            nested_motion(&EPISODES, &List::Episodes, bottom, overshoot, px(100.), true),
            (bottom, true)
        );
        assert_eq!(gesture.send(Trackpad, Started, 0., 0.), EPISODES);
        assert_eq!(gesture.send(Trackpad, Moved, 0., -10.), OUTER);
        gesture.can_scroll = true;
        assert_eq!(gesture.send(Trackpad, Started, 0., 10.), EPISODES);
    }

    #[test]
    fn trackpad_replies_hold_the_edge_for_300_ms_across_contact_and_momentum() {
        use ScrollSource::{Trackpad, TrackpadMomentum};
        use TouchPhase::{Ended, Moved, Started};

        let mut gesture = GestureTest::new(Some(List::Replies));
        gesture.drawn = gesture.hit;
        assert_eq!(gesture.send(Trackpad, Started, 0., -10.), REPLIES);
        gesture.can_scroll = false;
        assert_eq!(gesture.send(Trackpad, Moved, 0., -10.), REPLIES);
        assert_eq!(gesture.send(Trackpad, Ended, 0., 0.), REPLIES);
        gesture.wait(299);
        assert_eq!(gesture.send(TrackpadMomentum, Started, 0., -5.), REPLIES);
        gesture.wait(1);
        assert_eq!(gesture.send(TrackpadMomentum, Moved, 0., -5.), AFTER_EDGE);
    }

    #[test]
    fn near_end_requires_downward_motion_and_a_measured_end() {
        assert!(!approaches_list_end(None, px(400.), px(-100.)));
        assert!(!approaches_list_end(Some(px(0.)), px(400.), px(10.)));
        assert!(!approaches_list_end(Some(px(250.)), px(400.), px(-49.)));
        assert!(approaches_list_end(Some(px(250.)), px(400.), px(-50.)));
    }

    #[test]
    fn near_end_notifies_once_across_contact_and_momentum() {
        use ScrollSource::{Trackpad, TrackpadMomentum};
        use TouchPhase::{Ended, Moved, Started};

        let mut gesture = GestureTest::new(Some(List::Replies));
        gesture.drawn = gesture.hit;
        let mut requests = 0;
        let mut request = || {
            requests += 1;
            true
        };
        assert_eq!(gesture.send(Trackpad, Started, 0., -10.), REPLIES);
        gesture.latch.notify_near_end(|| false);
        gesture.latch.notify_near_end(&mut request);
        gesture.latch.notify_near_end(&mut request);
        assert_eq!(gesture.send(Trackpad, Ended, 0., 0.), REPLIES);
        assert_eq!(gesture.send(TrackpadMomentum, Moved, 0., -10.), REPLIES);
        gesture.latch.notify_near_end(&mut request);
        assert_eq!(gesture.send(Trackpad, Started, 0., -10.), REPLIES);
        gesture.latch.notify_near_end(&mut request);
        assert_eq!(requests, 2);
    }

    #[test]
    fn wheel_replies_hold_both_edges_for_300_ms() {
        use ScrollSource::Wheel;
        use TouchPhase::Moved;

        for delta in [-20., 20.] {
            let mut gesture = GestureTest::new(Some(List::Replies));
            gesture.drawn = gesture.hit;
            gesture.latch.wheel_latch = WheelLatch::KeepOuterUnderPointer;
            assert_eq!(gesture.send(Wheel, Moved, 0., delta), REPLIES);
            gesture.can_scroll = false;
            assert_eq!(gesture.send(Wheel, Moved, 0., delta), REPLIES);
            gesture.wait(299);
            assert_eq!(gesture.send(Wheel, Moved, 0., delta), REPLIES);
            gesture.wait(1);
            assert_eq!(gesture.send(Wheel, Moved, 0., delta), AFTER_EDGE);
            gesture.wait(350);
            assert_eq!(gesture.send(Wheel, Moved, 0., delta), AFTER_EDGE);
            gesture.can_scroll = true;
            assert_eq!(gesture.send(Wheel, Moved, 0., -delta), REPLIES);
        }
    }

    #[test]
    fn wheel_replies_restart_the_edge_timer_when_direction_changes() {
        let mut gesture = GestureTest::new(Some(List::Replies));
        gesture.drawn = gesture.hit;
        gesture.can_scroll = false;
        assert_eq!(gesture.wheel(), REPLIES);
        gesture.wait(150);
        assert_eq!(gesture.send(ScrollSource::Wheel, TouchPhase::Moved, 0., 20.), REPLIES);
        gesture.wait(150);
        assert_eq!(gesture.wheel(), REPLIES);
        gesture.wait(300);
        assert_eq!(gesture.wheel(), AFTER_EDGE);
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
    fn moving_the_pointer_into_replies_during_a_page_wheel_burst_keeps_scrolling_the_page() {
        let mut gesture = GestureTest::new(None);
        gesture.latch.wheel_latch = WheelLatch::KeepOuterUnderPointer;
        assert_eq!(gesture.wheel(), OUTER);
        gesture.hit = Some(List::Replies);
        gesture.drawn = gesture.hit;
        gesture.position += point(px(0.), px(30.));
        gesture.latch.move_pointer(gesture.position);
        gesture.wait(50);
        assert_eq!(gesture.wheel(), OUTER);
        gesture.wait(350);
        assert_eq!(gesture.wheel(), REPLIES);
    }

    #[test]
    fn slow_wheel_ticks_do_not_enter_replies_that_moved_under_a_stationary_pointer() {
        for source in [ScrollSource::Wheel, ScrollSource::Pointer] {
            let mut gesture = GestureTest::new(None);
            gesture.latch.wheel_latch = WheelLatch::KeepOuterUnderPointer;
            assert_eq!(gesture.send(source, TouchPhase::Moved, 0., -20.), OUTER);
            gesture.hit = Some(List::Replies);
            gesture.drawn = gesture.hit;
            for gap in [350, 1000] {
                gesture.wait(gap);
                assert_eq!(gesture.send(source, TouchPhase::Moved, 0., -20.), OUTER);
            }
            gesture.wait(350);
            gesture.position += point(px(0.), px(4.));
            assert_eq!(gesture.send(source, TouchPhase::Moved, 0., -20.), REPLIES);
        }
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
    fn diagonal_trackpad_start_and_delayed_momentum_keep_the_original_target() {
        use ScrollSource::{Trackpad, TrackpadMomentum};
        use TouchPhase::{Ended, Moved, Started};

        let mut gesture = GestureTest::new(None);
        assert_eq!(gesture.send(Trackpad, Started, 10., -1.), Route::Native);
        gesture.hit = Some(List::Replies);
        gesture.drawn = gesture.hit;
        assert_eq!(gesture.send(Trackpad, Moved, 0., -10.), OUTER);
        assert_eq!(gesture.send(Trackpad, Ended, 0., 0.), OUTER);
        assert_eq!(gesture.send(TrackpadMomentum, Started, 0., -3.), OUTER);
        gesture.wait(350);
        assert_eq!(gesture.send(TrackpadMomentum, Moved, 0., -3.), OUTER);
        assert_eq!(gesture.send(TrackpadMomentum, Ended, 0., 0.), OUTER);
        assert_eq!(gesture.send(Trackpad, Started, 0., -10.), REPLIES);
    }

    #[test]
    fn momentum_without_contact_in_the_viewport_does_not_select_replies() {
        use ScrollSource::{Trackpad, TrackpadMomentum};
        use TouchPhase::{Ended, Moved, Started};

        let mut gesture = GestureTest::new(Some(List::Replies));
        gesture.drawn = gesture.hit;
        assert_eq!(gesture.send(Trackpad, Ended, 0., 0.), OUTER);
        assert_eq!(gesture.send(TrackpadMomentum, Started, 0., -5.), OUTER);
        assert_eq!(gesture.send(TrackpadMomentum, Ended, 0., 0.), OUTER);

        assert_eq!(gesture.send(Trackpad, Started, 0., -10.), REPLIES);
        assert_eq!(gesture.send(Trackpad, Ended, 0., 0.), REPLIES);
        gesture.wait(350);
        assert_eq!(gesture.send(TrackpadMomentum, Started, 0., -5.), REPLIES);
        gesture.latch.scroll_outside(&ScrollEvent {
            source: Trackpad,
            touch_phase: Started,
            ..ScrollEvent::default()
        });
        assert_eq!(gesture.send(TrackpadMomentum, Moved, 0., -5.), OUTER);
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
            nested_motion(&OUTER, &List::Episodes, bottom, overshoot, px(100.), false),
            (bottom, false)
        );
        assert_eq!(
            nested_motion(&EPISODES, &List::Episodes, bottom, overshoot, px(100.), false),
            (point(px(-8.), px(-100.)), false)
        );
        let above = point(px(-4.), px(-95.));
        assert_eq!(
            nested_motion(&EPISODES, &List::Episodes, above, overshoot, px(100.), false),
            (point(px(-8.), px(-100.)), true)
        );
    }
}
