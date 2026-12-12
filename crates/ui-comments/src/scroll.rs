use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, Bounds, Canvas, Context, Div, ListOffset, ListState, Pixels, Point, ScrollAnchor, ScrollHandle,
    Stateful, Window, base::ElementExt, canvas, prelude::*, px,
};
use ui_core::snapshot::Load;

use super::{CommentsView, Panel, ScrollBinding, Thread};

const THREAD_VIEWPORT_FRACTION: f32 = 0.55;
const THREAD_REVEAL_DURATION: Duration = Duration::from_millis(180);

#[derive(Clone)]
pub(super) enum Target {
    Area(ScrollHandle),
    List(ListState),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Position {
    Area(Point<Pixels>),
    List(ListOffset),
}

impl Target {
    pub(super) fn area(&self) -> &ScrollHandle {
        match self {
            Self::Area(handle) => handle,
            Self::List(_) => unreachable!(),
        }
    }

    pub(super) fn bounds(&self) -> Bounds<Pixels> {
        match self {
            Self::Area(handle) => handle.bounds(),
            Self::List(list) => list.viewport_bounds(),
        }
    }

    pub(super) fn position(&self) -> Position {
        match self {
            Self::Area(handle) => Position::Area(handle.offset()),
            Self::List(list) => Position::List(list.logical_scroll_top()),
        }
    }

    pub(super) fn restore(&self, position: Position) {
        match (self, position) {
            (Self::Area(handle), Position::Area(offset)) => handle.set_offset(offset),
            (Self::List(list), Position::List(offset)) => list.scroll_to(offset),
            _ => unreachable!(),
        }
    }

    fn center_card(&self, card: Bounds<Pixels>) {
        let viewport = self.bounds();
        let space = (viewport.size.height - card.size.height).max(Pixels::ZERO);
        self.shift(viewport.top() + space * 0.5 - card.top());
    }

    pub(super) fn shift(&self, delta: Pixels) {
        match self {
            Self::Area(handle) => {
                let mut offset = handle.offset();
                offset.y = (offset.y + delta).clamp(-handle.max_offset().y, Pixels::ZERO);
                handle.set_offset(offset);
            }
            Self::List(list) => list.scroll_by(-delta),
        }
    }
}

impl ScrollBinding {
    pub(super) fn thread_viewport(&self, window: &Window) -> (Pixels, Canvas<()>) {
        let height = thread_height(self.viewport_height.get(), window);
        let viewport_height = self.viewport_height.clone();
        let target = self.target.clone();
        let measurement = canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let measured = target.bounds().size.height;
                viewport_height.set(measured);
                if thread_height(measured, window) != height {
                    window.on_next_frame(|window, _| window.refresh());
                }
            },
        );
        (height, measurement)
    }
}

fn thread_height(viewport_height: Pixels, window: &Window) -> Pixels {
    let height = if viewport_height > Pixels::ZERO {
        viewport_height
    } else {
        window.viewport_size().height
    };
    (height * THREAD_VIEWPORT_FRACTION).min(px(480.))
}

pub(super) struct OpenReveal {
    position: Cell<Position>,
    motion: Cell<Option<RevealMotion>>,
}

#[derive(Clone, Copy)]
struct RevealMotion {
    start: Instant,
    distance: Pixels,
    applied: Pixels,
}

impl OpenReveal {
    pub(super) fn new(position: Position) -> Self {
        Self {
            position: Cell::new(position),
            motion: Cell::new(None),
        }
    }

    fn advance(&self, row: Bounds<Pixels>, target: &Target, window: &mut Window, cx: &mut App) -> bool {
        if target.position() != self.position.get() {
            return false;
        }
        let viewport = target.bounds();
        if viewport.is_empty() {
            return false;
        }
        let now = cx.background_executor().now();
        let motion = self.motion.get().unwrap_or(RevealMotion {
            start: now,
            distance: (viewport.bottom() - row.bottom()).min(Pixels::ZERO),
            applied: Pixels::ZERO,
        });
        if motion.distance == Pixels::ZERO {
            return false;
        }
        let progress = if cx.reduce_motion() {
            1.
        } else {
            (now.duration_since(motion.start).as_secs_f32() / THREAD_REVEAL_DURATION.as_secs_f32())
                .min(1.)
        };
        let applied = motion.distance * (1. - (1. - progress).powi(3));
        target.shift(applied - motion.applied);
        self.position.set(target.position());
        self.motion.set(Some(RevealMotion { applied, ..motion }));
        window.refresh();
        progress < 1.
    }
}

impl CommentsView {
    pub(super) fn track_selected_card(
        &self,
        card: Stateful<Div>,
        id: super::Id,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let owner = cx.weak_entity();
        let presentation = self.scroll.presentation;
        card.on_prepaint(move |bounds, window, _| {
            window.on_next_frame(move |window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    if view.scroll.presentation != presentation
                        || view.pending_reveal != Some(id)
                        || view.selected != Some(id)
                    {
                        return;
                    }
                    let target = &view.scroll.active().target;
                    if target.bounds().is_empty() || bounds.is_empty() {
                        return;
                    }
                    target.center_card(bounds);
                    view.pending_reveal = None;
                    window.refresh();
                    cx.notify();
                });
            });
        })
    }

    pub(super) fn thread_reveal_marker(
        &self,
        thread: &Thread,
        cx: &Context<Self>,
    ) -> Option<Canvas<()>> {
        if matches!(thread.data, Load::Loading) {
            return None;
        }
        let reveal = thread.open_reveal.clone()?;
        let owner = cx.weak_entity();
        let presentation = self.scroll.presentation;
        Some(canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                window.on_next_frame(move |window, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        let Panel::Thread(thread) = &mut view.panel else {
                            return;
                        };
                        if thread
                            .open_reveal
                            .as_ref()
                            .is_some_and(|active| Rc::ptr_eq(active, &reveal))
                            && (view.scroll.presentation != presentation
                                || !reveal.advance(bounds, &view.scroll.active().target, window, cx))
                        {
                            thread.open_reveal = None;
                        }
                    });
                });
            },
        ))
    }
}

#[derive(Clone)]
pub(super) enum Anchor {
    Area(ScrollAnchor),
    List { list: ListState, top: Rc<Cell<Option<Pixels>>> },
}

impl Anchor {
    pub(super) fn new(target: &Target) -> Self {
        match target {
            Target::Area(handle) => Self::Area(ScrollAnchor::for_handle(handle.clone())),
            Target::List(list) => Self::List { list: list.clone(), top: Rc::new(Cell::new(None)) },
        }
    }

    pub(super) fn attach(&self, element: Stateful<Div>) -> Stateful<Div> {
        match self {
            Self::Area(anchor) => element.anchor_scroll(Some(anchor.clone())),
            Self::List { top, .. } => {
                let top = top.clone();
                element.on_prepaint(move |bounds, _, _| {
                    top.set(Some(bounds.top()));
                })
            }
        }
    }

    pub(super) fn scroll_to(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Area(anchor) => anchor.scroll_to(window, cx),
            Self::List { list, top } => {
                let list = list.clone();
                let top = top.clone();
                window.on_next_frame(move |_, _| {
                    if let Some(top) = top.get() {
                        list.scroll_by(top - list.viewport_bounds().top());
                    }
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{ListAlignment, Render, TestAppContext, TestDispatcher, div, list, point, px, size};

    use super::*;

    #[test]
    fn inline_reply_panel_tracks_the_viewport_of_its_parent_list() {
        struct ReplyPanelList {
            list: ListState,
            scroll: Rc<ScrollBinding>,
            panel_height: Rc<Cell<Pixels>>,
        }

        impl Render for ReplyPanelList {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let scroll = self.scroll.clone();
                let panel_height = self.panel_height.clone();
                list(self.list.clone(), move |_, window, _| {
                    let (height, measurement) = scroll.thread_viewport(window);
                    panel_height.set(height);
                    div()
                        .relative()
                        .w_full()
                        .h(height)
                        .child(measurement.absolute().inset_0())
                        .into_any_element()
                })
                .size_full()
            }
        }

        let mut cx = TestAppContext::build(TestDispatcher::new(0), None);
        let cx = cx.add_empty_window();
        let list = ListState::new(1, ListAlignment::Top, px(160.));
        let scroll = Rc::new(ScrollBinding::new(Target::List(list.clone())));
        let panel_height = Rc::new(Cell::new(Pixels::ZERO));
        let view = cx.update(|_, cx| {
            cx.new(|_| ReplyPanelList { list, scroll, panel_height: panel_height.clone() })
        });

        for (viewport, expected) in [(px(200.), px(110.)), (px(400.), px(220.))] {
            for _ in 0..2 {
                cx.draw(point(px(0.), px(0.)), size(px(500.), viewport), |_, _| {
                    view.clone().into_any_element()
                });
            }
            assert_eq!(panel_height.get(), expected);
        }
    }

    #[test]
    fn selected_reply_centers_in_the_outer_viewport_after_inner_list_layout() {
        struct NestedReplies {
            target: Target,
            replies: ListState,
            card: Rc<Cell<Option<Bounds<Pixels>>>>,
        }

        impl Render for NestedReplies {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let card = self.card.clone();
                let replies = self.replies.clone();
                let content = move || {
                    let card = card.clone();
                    div()
                        .w_full()
                        .pt(px(600.))
                        .pb(px(600.))
                        .child(
                            list(replies.clone(), move |index, _, _| {
                                let card = card.clone();
                                div()
                                    .id(("reply", index))
                                    .w_full()
                                    .h(px(60.))
                                    .when(index == 32, |item| {
                                        item.on_prepaint(move |bounds, _, _| card.set(Some(bounds)))
                                    })
                                    .into_any_element()
                            })
                            .w_full()
                            .h(px(180.)),
                        )
                        .into_any_element()
                };
                match &self.target {
                    Target::Area(handle) => div()
                        .id("outer")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(handle)
                        .child(content())
                        .into_any_element(),
                    Target::List(state) => list(state.clone(), move |_, _, _| content())
                        .size_full()
                        .into_any_element(),
                }
            }
        }

        let mut cx = TestAppContext::build(TestDispatcher::new(0), None);
        let cx = cx.add_empty_window();
        for target in [
            Target::Area(ScrollHandle::new()),
            Target::List(ListState::new(1, ListAlignment::Top, px(160.))),
        ] {
            let replies = ListState::new(50, ListAlignment::Top, px(100.));
            replies.scroll_to(ListOffset { item_ix: 32, offset_in_item: px(0.) });
            let card = Rc::new(Cell::new(None));
            let view = cx.update(|_, cx| {
                cx.new(|_| NestedReplies { target: target.clone(), replies, card: card.clone() })
            });
            let draw = |cx: &mut gpui_kit::VisualTestContext| {
                cx.draw(point(px(0.), px(0.)), size(px(480.), px(400.)), |_, _| {
                    view.clone().into_any_element()
                });
                card.take().unwrap()
            };
            let bounds = draw(cx);
            assert!(bounds.top() > target.bounds().bottom());
            target.center_card(bounds);
            let visible = draw(cx);
            assert_eq!(visible.top(), target.bounds().top() + px(170.));
        }
    }

    #[test]
    fn returning_from_a_thread_restores_the_dynamic_row_and_local_offset() {
        let list = ListState::new(80, ListAlignment::Top, px(160.));
        let target = Target::List(list.clone());
        let original = ListOffset { item_ix: 31, offset_in_item: px(245.) };
        list.scroll_to(original);
        let saved = target.position();
        list.scroll_to(ListOffset { item_ix: 31, offset_in_item: px(740.) });
        target.restore(saved);
        assert_eq!(list.logical_scroll_top(), original);
    }
}
