use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    App, Bounds, Canvas, Div, ListOffset, ListState, Pixels, Point, ScrollAnchor, ScrollHandle,
    Stateful, Window, base::ElementExt, canvas, prelude::*, px,
};

use super::ScrollBinding;

const THREAD_VIEWPORT_FRACTION: f32 = 0.55;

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
