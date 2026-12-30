use std::{cell::RefCell, rc::Rc, sync::Arc};

use ui_core::time::FrameInstant as Instant;

use gpui_kit::{
    AnyElement, App, Bounds, Div, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    ObjectFit, Pixels, Window, prelude::*,
};

use super::{
    CoverVariant, ImageCache, ImageKey, cover_size, feed_cover,
    image_policy::{Motion, Visibility},
};

#[derive(Clone, Default)]
pub struct ListImages(Rc<RefCell<Vec<Image>>>);

#[derive(Clone, Copy)]
enum Mode {
    Contained,
    Cover,
    TopCover,
}

struct Image {
    url: Arc<str>,
    mode: Mode,
    position: Position,
}

enum Position {
    Pending(Instant, LayoutId),
    Measured(Bounds<Pixels>),
}

impl ListImages {
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    pub fn cover(&self, url: &str, fit: ObjectFit) -> Div {
        let url: Arc<str> = url.into();
        let mode = if matches!(fit, ObjectFit::Cover) {
            Mode::Cover
        } else {
            Mode::Contained
        };
        let child = super::display_picture(url.clone(), fit, super::COVER_RADIUS, None);
        let tracked = TrackedImage { child, url, mode, images: self.clone() };
        super::DisplayCover::container(Some(tracked.into_any_element()), super::COVER_RADIUS)
    }

    pub fn top_cover(&self, url: &str) -> Div {
        let url: Arc<str> = url.into();
        let child = super::display_top_picture(url.clone(), super::COVER_RADIUS);
        let tracked = TrackedImage {
            child,
            url,
            mode: Mode::TopCover,
            images: self.clone(),
        };
        super::DisplayCover::container(Some(tracked.into_any_element()), super::COVER_RADIUS)
    }

    pub fn prefetch(
        &self,
        row: Bounds<Pixels>,
        viewport: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for image in self.0.borrow_mut().iter_mut() {
            let mut bounds = match image.position {
                Position::Pending(frame, id) if frame == window.frame_time() => {
                    let mut bounds = window.layout_bounds(id);
                    bounds.origin -= window.element_offset();
                    image.position = Position::Measured(bounds);
                    bounds
                }
                Position::Pending(..) => continue,
                Position::Measured(bounds) => bounds,
            };
            bounds.origin += row.origin;
            let Visibility::Nearby(distance) = Visibility::classify(bounds, viewport, Motion::default())
            else {
                continue;
            };
            let size = cover_size(bounds.size.width, bounds.size.height, window.scale_factor());
            match image.mode {
                Mode::Cover => {
                    feed_cover::load(image.url.clone(), size, Visibility::Nearby(distance), window, cx);
                }
                Mode::Contained => {
                    let source = super::CoverSource {
                        url: image.url.clone(),
                        variant: CoverVariant::Contained(size),
                    };
                    ImageCache::nearby(ImageKey::Cover(source), distance, size.rgba_bytes(), window, cx);
                }
                Mode::TopCover => {
                    let source = super::CoverSource {
                        url: image.url.clone(),
                        variant: CoverVariant::TopCropped(size),
                    };
                    ImageCache::nearby(ImageKey::Cover(source), distance, size.rgba_bytes(), window, cx);
                }
            }
        }
    }
}

struct TrackedImage {
    child: AnyElement,
    url: Arc<str>,
    mode: Mode,
    images: ListImages,
}

impl Element for TrackedImage {
    type RequestLayoutState = ();
    type PrepaintState = bool;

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
    ) -> (LayoutId, ()) {
        let id = self.child.request_layout(window, cx);
        self.images.0.borrow_mut().push(Image {
            url: self.url.clone(),
            mode: self.mode,
            position: Position::Pending(window.frame_time(), id),
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let visible = bounds.intersects(&window.content_mask().bounds);
        if visible {
            self.child.prepaint(window, cx);
        }
        visible
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        visible: &mut bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if *visible {
            self.child.paint(window, cx);
        }
    }
}
