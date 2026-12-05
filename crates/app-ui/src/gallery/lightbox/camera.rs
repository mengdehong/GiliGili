use gpui_kit::{Bounds, Pixels, Point, Size, point, px};

#[derive(Default)]
pub(super) struct Camera {
    pub(super) scale: Option<f32>,
    offset: Point<Pixels>,
    drag: Option<Point<Pixels>>,
}

impl Camera {
    pub(super) fn begin_drag(
        &mut self,
        native: Size<Pixels>,
        viewport: Size<Pixels>,
        position: Point<Pixels>,
    ) -> bool {
        if !self.frame(native, viewport).contains(&position) {
            return false;
        }
        self.drag = Some(position);
        true
    }

    pub(super) fn drag_to(
        &mut self,
        native: Size<Pixels>,
        viewport: Size<Pixels>,
        position: Point<Pixels>,
    ) -> bool {
        let Some(previous) = self.drag else {
            return false;
        };
        self.pan(native, viewport, position - previous);
        self.drag = Some(position);
        true
    }

    pub(super) fn end_drag(&mut self) -> bool {
        self.drag.take().is_some()
    }

    pub(super) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub(super) fn frame(&self, native: Size<Pixels>, viewport: Size<Pixels>) -> Bounds<Pixels> {
        let scale = self.scale.unwrap_or_else(|| fit(native, viewport));
        let image = native.map(|axis| axis * scale);
        let mut origin = self.base_origin(native, viewport, image) + self.offset;
        let top = px(50.);
        let bottom = viewport.height - px(78.);
        if tall(native) && image.height > bottom - top {
            origin.y = origin.y.clamp(bottom - image.height, top);
        } else {
            origin.y = origin
                .y
                .clamp(px(40.) - image.height, viewport.height - px(62.));
        }
        origin.x = origin
            .x
            .clamp(px(36.) - image.width, viewport.width - px(36.));
        Bounds::new(origin, image)
    }

    fn base_origin(
        &self,
        native: Size<Pixels>,
        viewport: Size<Pixels>,
        image: Size<Pixels>,
    ) -> Point<Pixels> {
        point(
            (viewport.width - image.width) / 2.,
            if self.scale.is_none() && tall(native) {
                px(50.)
            } else {
                (viewport.height - image.height) / 2.
            },
        )
    }

    pub(super) fn pan(
        &mut self,
        native: Size<Pixels>,
        viewport: Size<Pixels>,
        delta: Point<Pixels>,
    ) {
        let frame = self.frame(native, viewport);
        self.offset = frame.origin - self.base_origin(native, viewport, frame.size) + delta;
    }

    pub(super) fn zoom(
        &mut self,
        native: Size<Pixels>,
        viewport: Size<Pixels>,
        anchor: Point<Pixels>,
        scale: f32,
    ) {
        let frame = self.frame(native, viewport);
        let ratio = scale / (frame.size.width / native.width);
        let origin = anchor - (anchor - frame.origin).map(|axis| axis * ratio);
        self.scale = Some(scale);
        self.offset = origin
            - point(
                (viewport.width - native.width * scale) / 2.,
                (viewport.height - native.height * scale) / 2.,
            );
    }
}

pub(super) fn tall(image: Size<Pixels>) -> bool {
    image.height > image.width * 2.
}

pub(super) fn fit(image: Size<Pixels>, viewport: Size<Pixels>) -> f32 {
    let available_width = (viewport.width - px(72.)).max(px(1.));
    let available_height = (viewport.height - px(128.)).max(px(1.));
    if tall(image) {
        ((viewport.width / 2.).min(available_width) / image.width).min(1.)
    } else {
        (available_width / image.width)
            .min(available_height / image.height)
            .min(1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    #[test]
    fn drag_moves_an_image_at_its_initial_scale() {
        let viewport = size(px(800.), px(600.));
        let native = size(px(1000.), px(500.));
        let mut camera = Camera::default();
        let initial = camera.frame(native, viewport);
        let start = point(px(400.), px(300.));
        let delta = point(px(80.), px(40.));

        camera.begin_drag(native, viewport, start);
        camera.drag_to(native, viewport, start + delta);
        camera.end_drag();
        camera.drag_to(native, viewport, start);

        let moved = camera.frame(native, viewport);
        assert_eq!(moved.origin, initial.origin + delta);
        assert_eq!(moved.size, initial.size);
    }

    #[test]
    fn drag_does_not_move_an_image_when_started_on_the_background() {
        let viewport = size(px(800.), px(600.));
        let native = size(px(1000.), px(500.));
        let mut camera = Camera::default();
        let initial = camera.frame(native, viewport);

        camera.begin_drag(native, viewport, point(px(20.), px(60.)));
        camera.drag_to(native, viewport, point(px(400.), px(300.)));

        assert_eq!(camera.frame(native, viewport), initial);
    }

    #[test]
    fn fit_starts_at_the_top_and_pan_reaches_the_end_of_a_long_image() {
        let viewport = size(px(1000.), px(720.));
        let native = size(px(1080.), px(5000.));
        let mut camera = Camera::default();
        let initial = camera.frame(native, viewport);
        assert_eq!(initial.size.width, px(500.));
        assert_eq!(initial.origin.y, px(50.));
        camera.pan(native, viewport, point(px(0.), px(-5000.)));
        assert_eq!(camera.frame(native, viewport).bottom(), px(642.));
        camera.pan(native, viewport, point(px(0.), px(10.)));
        assert_eq!(camera.frame(native, viewport).bottom(), px(652.));
    }

    #[test]
    fn zoom_keeps_the_point_under_the_cursor_in_place() {
        let viewport = size(px(960.), px(720.));
        let native = size(px(640.), px(480.));
        let mut camera = Camera::default();
        let anchor = point(px(310.), px(240.));
        let before = camera.frame(native, viewport);
        camera.zoom(native, viewport, anchor, 2.);
        let after = camera.frame(native, viewport);
        assert_eq!(
            anchor - after.origin,
            (anchor - before.origin).map(|axis| axis * 2.)
        );
    }
}
