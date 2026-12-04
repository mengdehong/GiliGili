use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    Axis, Context, DragMoveEvent, ElementId, Empty, Entity, IntoElement, MouseButton, Pixels,
    Point, Render, Window, base::InteractiveElementExt, component::resizable::resize_handle,
    prelude::*,
};

pub(crate) use gpui_kit::component::resizable::HandleEdge;

#[derive(Clone, Copy)]
struct SplitPress {
    position: Point<Pixels>,
    extent: Pixels,
}

impl SplitPress {
    fn extent_at(self, position: Point<Pixels>, axis: Axis, edge: HandleEdge) -> Pixels {
        let delta = match axis {
            Axis::Horizontal => position.x - self.position.x,
            Axis::Vertical => position.y - self.position.y,
        };
        self.extent
            + match edge {
                HandleEdge::Trailing => delta,
                HandleEdge::Leading => -delta,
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
    split_handle(id, Axis::Horizontal, width, edge, window, cx, update)
}

pub(crate) fn vertical_split_handle<V: 'static>(
    id: &'static str,
    height: Pixels,
    window: &mut Window,
    cx: &mut Context<V>,
    update: impl Fn(&mut V, &Option<Pixels>, &mut Window, &mut Context<V>) + 'static,
) -> impl IntoElement + 'static {
    split_handle(
        id,
        Axis::Vertical,
        height,
        HandleEdge::Trailing,
        window,
        cx,
        update,
    )
}

fn split_handle<V: 'static>(
    id: &'static str,
    axis: Axis,
    extent: Pixels,
    edge: HandleEdge,
    window: &mut Window,
    cx: &mut Context<V>,
    update: impl Fn(&mut V, &Option<Pixels>, &mut Window, &mut Context<V>) + 'static,
) -> impl IntoElement + 'static {
    let source = ElementId::from((id, cx.entity_id()));
    let press = window.use_keyed_state((source, "press"), cx, |_, _| Cell::new(None));
    let update = Rc::new(cx.listener(update));

    resize_handle(id, axis)
        .inside(edge)
        .on_mouse_down(MouseButton::Left, {
            let press = press.clone();
            move |event, _, cx| {
                press.read(cx).set(Some(SplitPress {
                    position: event.position,
                    extent,
                }));
            }
        })
        .on_drag(SplitDrag(press.clone()), {
            let update = update.clone();
            move |drag, _, window, cx| {
                let state = drag.0.read(cx);
                if let Some(press) = state.get() {
                    let press = SplitPress { extent, ..press };
                    state.set(Some(press));
                    update(
                        &Some(press.extent_at(window.mouse_position(), axis, edge)),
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
                        &Some(press.extent_at(event.event.position, axis, edge)),
                        window,
                        cx,
                    );
                }
            }
        })
        .on_double_click(move |_, window, cx| update(&None, window, cx))
}
