use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    Axis, Context, DragMoveEvent, ElementId, Empty, Entity, IntoElement, MouseButton, Pixels,
    Render, Window, base::InteractiveElementExt, component::resizable::resize_handle, prelude::*,
};

pub(crate) use gpui_kit::component::resizable::HandleEdge;

#[derive(Clone, Copy)]
struct SplitPress {
    x: Pixels,
    width: Pixels,
}

impl SplitPress {
    fn width_at(self, x: Pixels, edge: HandleEdge) -> Pixels {
        self.width
            + match edge {
                HandleEdge::Trailing => x - self.x,
                HandleEdge::Leading => self.x - x,
            }
    }
}

struct SplitDrag(Entity<Cell<Option<SplitPress>>>);

struct DragPreview;

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

pub(crate) fn horizontal_split_handle<V: 'static>(
    id: &'static str,
    width: Pixels,
    edge: HandleEdge,
    window: &mut Window,
    cx: &mut Context<V>,
    update: impl Fn(&mut V, &Option<Pixels>, &mut Window, &mut Context<V>) + 'static,
) -> impl IntoElement + 'static {
    let source = ElementId::from((id, cx.entity_id()));
    let press = window.use_keyed_state((source, "press"), cx, |_, _| Cell::new(None));
    let update = Rc::new(cx.listener(update));

    resize_handle(id, Axis::Horizontal)
        .inside(edge)
        .on_mouse_down(MouseButton::Left, {
            let press = press.clone();
            move |event, _, cx| {
                press.read(cx).set(Some(SplitPress {
                    x: event.position.x,
                    width,
                }));
            }
        })
        .on_drag(SplitDrag(press.clone()), {
            let update = update.clone();
            move |drag, _, window, cx| {
                let state = drag.0.read(cx);
                if let Some(press) = state.get() {
                    let press = SplitPress { width, ..press };
                    state.set(Some(press));
                    update(
                        &Some(press.width_at(window.mouse_position().x, edge)),
                        window,
                        cx,
                    );
                }
                cx.new(|_| DragPreview)
            }
        })
        .on_drag_move({
            let update = update.clone();
            move |event: &DragMoveEvent<SplitDrag>, window, cx| {
                let drag = event.drag(cx);
                if drag.0 == press
                    && let Some(press) = press.read(cx).get()
                {
                    update(
                        &Some(press.width_at(event.event.position.x, edge)),
                        window,
                        cx,
                    );
                }
            }
        })
        .on_double_click(move |_, window, cx| update(&None, window, cx))
}
