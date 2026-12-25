use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    sync::Arc,
};

use gpui::{App, Bounds, Pixels, Window};
use nsh_core::NodeId;
use rustc_hash::FxHashMap;

use crate::{
    geom::Mat4,
    render::{DrawCx, draw_children},
    surface::Surface,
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

    #[expect(missing_docs)]
    pub fn paint(
        &self,
        bounds: Bounds<Pixels>,
        ink: Option<gpui::Hsla>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(surface) = self.surface.borrow().upgrade() else {
            return false;
        };
        let node = surface.slots.0.borrow().get(&self.name).copied().flatten();
        let Some(view) = node.and_then(|id| surface.view(id)) else {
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
