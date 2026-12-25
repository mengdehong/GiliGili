use gpui_kit::{Bounds, Pixels, Point, Size, point, px, size};

use ui_core::gallery;

use ui_nsh_widgets::gallery::Canvas;

fn axes(size: Size<Pixels>) -> [f32; 2] {
    [size.width.into(), size.height.into()]
}

#[derive(Default)]
pub(super) struct Camera {
    pub(super) canvas: Canvas,
    drag: Option<Point<Pixels>>,
    strip: Pixels,
}
impl Camera {
    pub(super) fn new(fullscreen: bool) -> Self {
        Self {
            canvas: Canvas::new(fullscreen),
            ..Default::default()
        }
    }
    pub(super) fn with_strip(mut self, visible: bool) -> Self {
        if visible {
            self.strip = px(52.);
        }
        self
    }
    fn viewport(&self, viewport: Size<Pixels>) -> [f32; 2] {
        [viewport.width.into(), (viewport.height - self.strip).max(px(1.)).into()]
    }
    pub(super) fn center(&self, viewport: Size<Pixels>) -> Point<Pixels> {
        let [width, height] = self.viewport(viewport);
        point(px(width * 0.5), px(height * 0.5))
    }
    pub(super) fn reset(&mut self) {
        self.canvas.reset();
        self.drag = None;
    }
    pub(super) fn top(&self) -> Pixels {
        px(self.canvas.top())
    }
    pub(super) fn reading_height(&self, viewport: Size<Pixels>) -> Pixels {
        px(self.canvas.reading_height(self.viewport(viewport)[1]))
    }
    pub(super) fn scale(&self, image: Size<Pixels>, viewport: Size<Pixels>) -> f32 {
        self.canvas.scale(axes(image), self.viewport(viewport))
    }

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
        let ([x, y], [w, h]) = self.canvas.frame(axes(native), self.viewport(viewport));
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }
    pub(super) fn pan(&mut self, native: Size<Pixels>, viewport: Size<Pixels>, delta: Point<Pixels>) {
        self.canvas
            .pan(axes(native), self.viewport(viewport), [delta.x.into(), delta.y.into()]);
    }
    pub(super) fn zoom(
        &mut self,
        native: Size<Pixels>,
        viewport: Size<Pixels>,
        anchor: Point<Pixels>,
        scale: f32,
    ) {
        self.canvas.zoom(
            axes(native),
            self.viewport(viewport),
            [anchor.x.into(), anchor.y.into()],
            scale,
        );
    }
}

pub(super) fn tall(image: Size<Pixels>) -> bool {
    gallery::tall(image.width.into(), image.height.into())
}

pub(super) fn window_size(
    image: Size<Pixels>,
    screen: Size<Pixels>,
    minimum: Size<Pixels>,
) -> Size<Pixels> {
    let limit = screen.map(|axis| axis * 0.8);
    let scale = Camera::default().scale(image, limit);
    size(
        (image.width * scale + px(Canvas::INSET))
            .min(limit.width)
            .max(minimum.width),
        (image.height * scale + px(Canvas::TOP + Canvas::BOTTOM))
            .min(limit.height)
            .max(minimum.height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullscreen_uses_the_entire_viewport_even_after_reset() {
        let viewport = size(px(1280.), px(800.));
        let mut camera = Camera::new(true);
        let native = size(px(2560.), px(1600.));
        camera.zoom(native, viewport, point(px(300.), px(200.)), 1.);
        camera.reset();
        assert_eq!(camera.frame(native, viewport), Bounds::new(point(px(0.), px(0.)), viewport));
        let long = size(px(800.), px(4000.));
        assert_eq!(camera.frame(long, viewport).origin.y, px(0.));
        camera.pan(long, viewport, point(px(0.), px(-5000.)));
        assert_eq!(camera.frame(long, viewport).bottom(), viewport.height);
    }

    #[test]
    fn pop_out_follows_image_shape_and_limits_long_images_to_reading_width() {
        let screen = size(px(1920.), px(1080.));
        let minimum = size(px(410.), px(280.));
        assert_eq!(window_size(size(px(64.), px(64.)), screen, minimum), minimum);
        let landscape = window_size(size(px(3000.), px(1000.)), screen, minimum);
        assert_eq!(landscape.width, px(1536.));
        assert_eq!(landscape.height, px(616.));
        let portrait = window_size(size(px(500.), px(1000.)), screen, minimum);
        assert_eq!(portrait, size(px(440.), px(864.)));
        let long = window_size(size(px(500.), px(4000.)), screen, minimum);
        assert_eq!(long, size(px(912.), px(864.)));
    }

    #[test]
    fn small_images_enlarge_within_the_viewport_and_stop_at_double_size() {
        let viewport = size(px(1000.), px(720.));
        assert_eq!(Camera::default().scale(size(px(100.), px(80.)), viewport), 2.);
        assert_eq!(Camera::default().scale(size(px(600.), px(400.)), viewport), 592. / 400.);
        assert_eq!(Camera::default().scale(size(px(400.), px(900.)), viewport), 592. / 900.);
    }

    #[test]
    fn narrow_windows_use_the_available_width_for_long_images() {
        let viewport = size(px(432.), px(600.));
        let native = size(px(720.), px(2400.));
        assert_eq!(Camera::default().scale(native, viewport), 0.5);
    }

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
        assert_eq!(initial.size.width, px(840.));
        assert_eq!(initial.origin.y, px(50.));
        camera.pan(native, viewport, point(px(0.), px(-5000.)));
        assert_eq!(camera.frame(native, viewport).bottom(), px(642.));
        camera.pan(native, viewport, point(px(0.), px(10.)));
        assert_eq!(camera.frame(native, viewport).bottom(), px(652.));
    }

    #[test]
    fn long_photo_end_stays_above_the_strip_after_reset() {
        let viewport = size(px(900.), px(600.));
        let native = size(px(720.), px(5200.));
        let mut camera = Camera::new(false).with_strip(true);
        camera.reset();
        camera.pan(native, viewport, point(px(0.), px(-6000.)));
        assert_eq!(camera.frame(native, viewport).bottom(), px(470.));
        assert_eq!(camera.center(viewport).y, px(274.));
    }

    #[test]
    fn zoom_keeps_the_point_under_the_cursor_in_place() {
        let viewport = size(px(960.), px(720.));
        let native = size(px(888.), px(592.));
        let mut camera = Camera::default();
        let anchor = point(px(310.), px(240.));
        let before = camera.frame(native, viewport);
        camera.zoom(native, viewport, anchor, 2.);
        let after = camera.frame(native, viewport);
        assert_eq!(anchor - after.origin, (anchor - before.origin).map(|axis| axis * 2.));
    }
}
