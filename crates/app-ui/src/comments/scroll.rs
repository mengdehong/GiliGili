use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    App, Bounds, Div, ListOffset, ListState, Pixels, Point, ScrollAnchor, ScrollHandle, Stateful,
    Window, base::ElementExt, prelude::*,
};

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

#[derive(Clone)]
pub(super) enum Anchor {
    Area(ScrollAnchor),
    List {
        list: ListState,
        top: Rc<Cell<Option<Pixels>>>,
    },
}

impl Anchor {
    pub(super) fn new(target: &Target) -> Self {
        match target {
            Target::Area(handle) => Self::Area(ScrollAnchor::for_handle(handle.clone())),
            Target::List(list) => Self::List {
                list: list.clone(),
                top: Rc::new(Cell::new(None)),
            },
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
    use gpui_kit::{ListAlignment, px};

    use super::*;

    #[test]
    fn returning_from_a_thread_restores_the_dynamic_row_and_local_offset() {
        let list = ListState::new(80, ListAlignment::Top, px(160.));
        let target = Target::List(list.clone());
        let original = ListOffset {
            item_ix: 31,
            offset_in_item: px(245.),
        };
        list.scroll_to(original);
        let saved = target.position();
        list.scroll_to(ListOffset {
            item_ix: 31,
            offset_in_item: px(740.),
        });
        target.restore(saved);
        assert_eq!(list.logical_scroll_top(), original);
    }
}
