use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    sync::Arc,
};

use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement, LayoutId,
    Pixels, Style, StyledText, Window,
};
use nsh_core::NodeId;
use rustc_hash::FxHashMap;

use crate::{
    geom::Mat4,
    render::{DrawCx, draw_children},
    surface::Surface,
    text::projected_label,
    view::NshView,
};

#[derive(Default)]
pub(crate) struct Slots(RefCell<FxHashMap<Arc<str>, Option<NodeId>>>);

impl Slots {
    pub(crate) fn assign(&self, view: &NshView, name: Option<&str>) -> bool {
        self.remove(view);
        let Some(name) = name else { return false };
        let mut slots = self.0.borrow_mut();
        let Some(id) = slots.get_mut(name) else {
            return false;
        };
        *id = Some(view.id());
        true
    }

    pub(crate) fn remove(&self, view: &NshView) {
        let state = view.state();
        if state.projected
            && let Some(name) = state.props.native_id.as_deref()
            && let Some(id) = self.0.borrow_mut().get_mut(name)
            && *id == Some(state.id)
        {
            *id = None;
        }
    }
}

#[derive(Clone)]
#[expect(missing_docs)]
pub struct ContentSlot {
    name: Arc<str>,
    surface: Rc<RefCell<Weak<Surface>>>,
}

impl ContentSlot {
    #[expect(missing_docs)]
    pub fn new(name: impl Into<Arc<str>>) -> Self {
        Self {
            name: name.into(),
            surface: Rc::default(),
        }
    }

    pub(crate) fn bind(&self, surface: &Rc<Surface>) {
        surface
            .slots
            .0
            .borrow_mut()
            .entry(self.name.clone())
            .or_default();
        self.surface.replace(Rc::downgrade(surface));
    }

    fn view(&self) -> Option<(Rc<Surface>, NshView)> {
        let surface = self.surface.borrow().upgrade()?;
        let node = surface
            .slots
            .0
            .borrow()
            .get(&self.name)
            .copied()
            .flatten()?;
        let view = surface.view(node)?;
        Some((surface, view))
    }

    #[expect(missing_docs)]
    pub fn label(
        self,
        painted: impl FnOnce(bool, &Window, &mut App) + 'static,
    ) -> impl IntoElement {
        Label {
            slot: self,
            painted: Some(painted),
        }
    }

    #[expect(missing_docs)]
    pub fn paint(
        &self,
        bounds: Bounds<Pixels>,
        ink: Option<gpui::Hsla>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some((surface, view)) = self.view() else {
            return false;
        };
        let clip = bounds.intersect(&window.content_mask().bounds);
        let origin = Mat4::new().translate(bounds.origin.x.into(), bounds.origin.y.into());
        let mut dcx = DrawCx::new(window, cx, clip, crate::system::dark(&surface));
        dcx.host_ink = ink;
        draw_children(&mut dcx, &view, origin, |_| true);
        true
    }
}

struct Label<F> {
    slot: ContentSlot,
    painted: Option<F>,
}

impl<F: FnOnce(bool, &Window, &mut App) + 'static> Element for Label<F> {
    type RequestLayoutState = Option<StyledText>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let Some((mut label, style)) = self
            .slot
            .view()
            .and_then(|(_, view)| projected_label(&view, window.text_style().color))
        else {
            return (window.request_layout(Style::default(), [], cx), None);
        };
        let (id, ()) = window.with_text_style(Some(style), |window| {
            label.request_layout(None, None, window, cx)
        });
        (id, Some(label))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(label) = state {
            label.prepaint(None, None, bounds, &mut (), window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let ok = state
            .as_ref()
            .is_some_and(|label| label.layout().paint_foreground(window, cx).is_ok());
        if let Some(painted) = self.painted.take() {
            painted(ok, window, cx);
        }
    }
}
