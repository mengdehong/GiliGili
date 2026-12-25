use super::geometry::{self as gallery, Thumb};

type Size = [f32; 2];

const MAX_SIDE: f32 = 8192.;
const PIXEL_BUDGET: f32 = 8. * 1024. * 1024.;

pub(super) fn decode_size([w, h]: Size, density: f32) -> Size {
    let scale = 1_f32
        .min(MAX_SIDE / w.max(h))
        .min((PIXEL_BUDGET / (w * h)).sqrt());
    [(w * scale).max(1.) / density, (h * scale).max(1.) / density]
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Fit,
    Read,
    Manual,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Camera {
    pub view: Size,
    native: Size,
    mode: Mode,
    zoom: f32,
    pub offset: Size,
    bookmark: f32,
    turns: u8,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            view: [1.; 2],
            native: [1.; 2],
            mode: Mode::Fit,
            zoom: 1.,
            offset: [0.; 2],
            bookmark: 0.,
            turns: 0,
        }
    }
}

impl Camera {
    pub fn photo(&mut self, pixels: Size, density: f32) {
        let native = pixels.map(|axis| axis.max(1.) / density);
        *self = Self {
            view: self.view,
            native,
            mode: Mode::Read,
            ..Self::default()
        };
        self.restore([0.5, 0.]);
    }

    pub fn rotate(&mut self) {
        self.native.swap(0, 1);
        self.turns = (self.turns + 1) % 4;
        self.bookmark = 0.;
        self.mode = Mode::Read;
        self.restore([0.5, 0.]);
    }

    pub fn degrees(self) -> f32 {
        f32::from(self.turns) * 90.
    }

    pub fn resize(&mut self, view: Size) {
        if view[0] <= 0. || view[1] <= 0. || view == self.view {
            return;
        }
        let progress = self.progress();
        if self.mode == Mode::Read {
            self.bookmark = progress[1];
        }
        self.view = view;
        self.restore(progress);
    }

    fn restore(&mut self, [x, y]: Size) {
        match self.mode {
            Mode::Fit => self.zoom = 1.,
            Mode::Read => self.zoom = self.reading_zoom(),
            Mode::Manual => self.zoom = self.zoom.min(self.max_zoom()),
        }
        let [w, h] = self.limits();
        self.offset = [w * (1. - 2. * x), h * (1. - 2. * y)];
    }

    fn fit(self) -> f32 {
        (self.view[0] / self.native[0]).min(self.view[1] / self.native[1])
    }

    fn reading_zoom(self) -> f32 {
        if gallery::tall(self.native[0], self.native[1]) {
            (gallery::automatic_scale(self.native, self.view) / self.fit()).clamp(1., 64.)
        } else {
            1.
        }
    }

    fn max_zoom(self) -> f32 {
        (self.reading_zoom() * 3.).clamp(6., 96.)
    }

    pub fn scale(self, layout: Size) -> f32 {
        self.fit() * self.zoom * (self.native[0] / layout[usize::from(self.turns % 2)])
    }

    fn extent(self) -> Size {
        let scale = self.fit() * self.zoom;
        self.native.map(|d| d * scale)
    }

    fn limits(self) -> Size {
        let size = self.extent();
        std::array::from_fn(|i| {
            let overflow = size[i] - self.view[i];
            if overflow > 0.5 { overflow * 0.5 } else { 0. }
        })
    }

    fn progress(self) -> Size {
        let limit = self.limits();
        std::array::from_fn(|i| {
            if limit[i] > 0. {
                (0.5 - self.offset[i] / (2. * limit[i])).clamp(0., 1.)
            } else if i == 1 && self.mode == Mode::Read {
                self.bookmark
            } else {
                0.5
            }
        })
    }

    pub fn thumb(self) -> Option<Thumb> {
        if self.limits()[1] == 0. {
            return None;
        }
        gallery::scroll_thumb(
            self.view[1],
            self.extent()[1],
            self.limits()[1] - self.offset[1],
        )
    }

    pub fn can_turn(self) -> bool {
        self.limits()[0] == 0.
    }

    pub fn reading(self) -> bool {
        self.reading_zoom() > 1. && self.limits()[1] > 0.
    }

    pub fn button(self) -> &'static str {
        if self.reading_zoom() > 1. {
            if self.zoom > 1. { "全图" } else { "阅读" }
        } else if self.zoom > 1. {
            "还原"
        } else {
            "放大"
        }
    }

    pub fn pan(&mut self, delta: Size) {
        let limits = self.limits();
        self.offset =
            std::array::from_fn(|i| (self.offset[i] + delta[i]).clamp(-limits[i], limits[i]));
    }

    pub fn zoom_by(&mut self, factor: f32, anchor: Size) {
        if !factor.is_finite() || factor <= 0. {
            return;
        }
        let zoom = (self.zoom * factor).clamp(1., self.max_zoom());
        let ratio = zoom / self.zoom;
        self.offset = std::array::from_fn(|i| {
            gallery::zoom_origin(self.offset[i], anchor[i] - self.view[i] * 0.5, ratio)
        });
        self.zoom = zoom;
        self.mode = if zoom > 1. { Mode::Manual } else { Mode::Fit };
        self.pan([0.; 2]);
    }

    pub fn toggle(&mut self, anchor: Option<Size>) {
        if self.zoom > 1. {
            self.bookmark = self.progress()[1];
            self.mode = Mode::Fit;
            self.restore([0.5; 2]);
        } else if self.reading_zoom() > 1. && anchor.is_none() {
            self.mode = Mode::Read;
            self.restore([0.5, self.bookmark]);
        } else {
            let zoom = if self.reading_zoom() > 1. {
                self.reading_zoom()
            } else {
                2.5
            };
            self.zoom_by(zoom, anchor.unwrap_or_else(|| self.view.map(|v| v * 0.5)));
        }
    }

    pub fn direction(&mut self, key: &str) {
        if self.zoom == 1. {
            self.toggle(None);
            return;
        }
        let [w, h] = self.view;
        let step = if self.reading() { 0.76 } else { 0.3 };
        self.pan(match key {
            "left" => [w * 0.3, 0.],
            "right" => [-w * 0.3, 0.],
            "up" => [0., h * step],
            _ => [0., -h * step],
        });
    }
}

#[derive(Default)]
pub struct Canvas {
    pub scale: Option<f32>,
    offset: Size,
    fullscreen: bool,
}

impl Canvas {
    pub const INSET: f32 = 72.;
    pub const TOP: f32 = 50.;
    pub const BOTTOM: f32 = 78.;

    pub fn new(fullscreen: bool) -> Self {
        Self {
            fullscreen,
            ..Self::default()
        }
    }
    pub fn reset(&mut self) {
        *self = Self::new(self.fullscreen);
    }
    pub fn top(&self) -> f32 {
        if self.fullscreen { 0. } else { Self::TOP }
    }
    pub fn reading_height(&self, height: f32) -> f32 {
        if self.fullscreen {
            height
        } else {
            (height - Self::TOP - Self::BOTTOM).max(1.)
        }
    }
    pub fn scale(&self, native: Size, [width, height]: Size) -> f32 {
        self.scale.unwrap_or_else(|| {
            let width = if self.fullscreen {
                width
            } else {
                (width - Self::INSET).max(1.)
            };
            gallery::automatic_scale(native, [width, self.reading_height(height)])
        })
    }
    fn origin(&self, viewport: Size, extent: Size) -> Size {
        [
            (viewport[0] - extent[0]) * 0.5,
            if self.scale.is_none() && gallery::tall(extent[0], extent[1]) {
                self.top()
            } else {
                (viewport[1] - extent[1]) * 0.5
            },
        ]
    }
    pub fn frame(&self, native: Size, viewport: Size) -> (Size, Size) {
        let extent = native.map(|n| n * self.scale(native, viewport));
        let base = self.origin(viewport, extent);
        let mut origin = std::array::from_fn(|i| base[i] + self.offset[i]);
        let top = self.top();
        let height = self.reading_height(viewport[1]);
        if gallery::tall(native[0], native[1]) && extent[1] > height {
            origin[1] = origin[1].clamp(top + height - extent[1], top);
        } else {
            origin[1] = origin[1].max(40. - extent[1]).min(viewport[1] - 62.);
        }
        origin[0] = origin[0].max(36. - extent[0]).min(viewport[0] - 36.);
        (origin, extent)
    }
    pub fn pan(&mut self, native: Size, viewport: Size, delta: Size) {
        if !delta.iter().all(|v| v.is_finite()) {
            return;
        }
        let (origin, extent) = self.frame(native, viewport);
        let base = self.origin(viewport, extent);
        self.offset = std::array::from_fn(|i| origin[i] - base[i] + delta[i]);
    }
    pub fn zoom(&mut self, native: Size, viewport: Size, anchor: Size, scale: f32) {
        if !scale.is_finite() || scale <= 0. || !anchor.iter().all(|v| v.is_finite()) {
            return;
        }
        let (origin, _) = self.frame(native, viewport);
        let ratio = scale / self.scale(native, viewport);
        self.scale = Some(scale);
        let base = self.origin(viewport, native.map(|v| v * scale));
        self.offset =
            std::array::from_fn(|i| gallery::zoom_origin(origin[i], anchor[i], ratio) - base[i]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) {
        assert!((a - b).abs() < 0.002, "{a} != {b}");
    }

    #[test]
    fn long_picture_starts_at_top_and_retains_the_reading_position() -> Result<(), &'static str> {
        let mut at = Camera::default();
        at.resize([1280., 670.]);
        at.photo([1125., 20608.], 2.);
        let extent = at.extent();
        close(extent[0], 840.);
        close(at.thumb().map_or(-1., |thumb| thumb.top), 0.);
        assert!(at.can_turn());
        at.direction("down");
        let down = at.progress()[1];
        assert!(down > 0.);
        close(down * (extent[1] - 670.), 670. * 0.76);
        at.toggle(None);
        assert_eq!(at.button(), "阅读");
        assert!(at.thumb().is_none());
        at.toggle(None);
        close(at.progress()[1], down);
        at.resize([360., 780.]);
        close(at.extent()[0], 360.);
        close(at.progress()[1], down);
        for _ in 0..24 {
            at.direction("down");
        }
        let thumb = at.thumb().ok_or("scroll thumb missing")?;
        close(thumb.top + thumb.height, 780.);
        close(at.progress()[1], 1.);
        at.direction("up");
        assert!(at.progress()[1] < 1.);
        at.photo([1200., 900.], 2.);
        assert_eq!(at.offset, [0., 0.]);
        assert_eq!(at.button(), "放大");
        Ok(())
    }

    #[test]
    fn reading_through_a_tall_and_narrow_window_keeps_the_bookmark() {
        let mut at = Camera::default();
        at.resize([1000., 500.]);
        at.photo([450., 1470.], 1.);
        at.direction("down");
        let progress = at.progress()[1];
        at.resize([310., 1200.]);
        assert!(at.thumb().is_none());
        at.resize([1000., 500.]);
        close(at.progress()[1], progress);
    }

    #[test]
    fn rotating_swaps_axes_refits_and_resets_pan() {
        let mut at = Camera::default();
        at.resize([800., 600.]);
        at.photo([800., 400.], 1.);
        at.toggle(None);
        at.pan([40., 50.]);
        at.rotate();
        assert_eq!(at.offset, [0., 0.]);
        assert_eq!(at.extent(), [300., 600.]);
        close(at.scale([800., 400.]), 0.75);
        for _ in 0..3 {
            at.rotate();
        }
        assert_eq!(at.degrees(), 0.);
        assert_eq!(at.extent(), [800., 400.]);
    }

    #[test]
    fn zoom_at_pointer_pan_limits_and_new_viewport() {
        let mut at = Camera::default();
        at.photo([1280., 1280.], 2.);
        at.resize([400., 400.]);
        at.toggle(Some([120., 270.]));
        close(at.offset[0], 120.);
        close(at.offset[1], -105.);
        assert!(!at.can_turn());
        at.pan([333., -450.]);
        assert_eq!(at.offset, [300., -300.]);
        at.zoom_by(0.01, [200., 200.]);
        assert_eq!(at.offset, [0., 0.]);
        assert_eq!(at.zoom, 1.);
        at.photo([2000., 1000.], 2.);
        at.zoom_by(2., [190., 110.]);
        at.pan([333., -450.]);
        assert_eq!(at.offset, [200., 0.]);
        at.zoom_by(f32::INFINITY, [0., 0.]);
        assert_eq!(at.zoom, 2.);
    }

    #[test]
    fn decode_box_is_bounded_and_its_effect_on_display_is_compensated() {
        for native in [
            [1125., 20608.],
            [800., 400.],
            [3., 200000.],
            [10000., 10000.],
        ] {
            for density in [1., 1.25, 2., 3.5] {
                let mut at = Camera::default();
                at.resize([1280., 670.]);
                at.photo(native, density);
                let layout = decode_size(native, density);
                assert!(layout[0] * density <= MAX_SIDE + 1.);
                assert!(layout[1] * density <= MAX_SIDE + 1.);
                assert!(layout[0] * layout[1] * density * density <= PIXEL_BUDGET + 2.);
                close(layout[0] * at.scale(layout), at.extent()[0]);
            }
        }
    }
}
