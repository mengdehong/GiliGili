use serde::{Deserialize, Serialize};

pub const ASPECT_RATIO: f32 = 16. / 9.;

/// Session-local video geometry. Rotate the picture clockwise, then
/// reflect horizontally in the display's coordinate system.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Picture {
    pub fit: PictureFit,
    turns: u8,
    mirrored: bool,
}

impl Picture {
    pub const ROTATIONS: [u16; 4] = [0, 90, 180, 270];

    pub fn rotation(self) -> u16 {
        u16::from(self.turns) * 90
    }

    pub fn mirrored(self) -> bool {
        self.mirrored
    }

    pub fn rotate_to(&mut self, degrees: u16) {
        if degrees.is_multiple_of(90) {
            self.turns = ((degrees / 90) % 4) as u8;
        }
    }

    pub fn rotate_clockwise(&mut self) {
        self.turns = (self.turns + 1) % 4;
    }

    pub fn rotate_counterclockwise(&mut self) {
        self.turns = (self.turns + 3) % 4;
    }

    pub fn set_mirrored(&mut self, mirrored: bool) {
        self.mirrored = mirrored;
    }

    pub fn toggle_mirror(&mut self) {
        self.mirrored = !self.mirrored;
    }

    pub fn fit_label(self) -> &'static str {
        FITS.iter()
            .find(|(fit, _)| *fit == self.fit)
            .map_or("自动", |item| item.1)
    }

    pub fn summary(self) -> String {
        match (self.fit, self.rotation(), self.mirrored) {
            (_, 0, false) => self.fit_label().into(),
            (PictureFit::Auto, 0, true) => "水平镜像".into(),
            (PictureFit::Auto, angle, false) => format!("{angle}°"),
            _ => "已调整".into(),
        }
    }

    pub fn reset_orientation(&mut self) {
        self.turns = 0;
        self.mirrored = false;
    }

    /// Two column vectors [a, b, c, d] for centered, normalized coordinates.
    /// Positive y points down. The transpose maps display points to source.
    pub fn matrix(self) -> [i8; 4] {
        let [a, b, c, d] = match self.turns {
            1 => [0, 1, -1, 0],
            2 => [-1, 0, 0, -1],
            3 => [0, -1, 1, 0],
            _ => [1, 0, 0, 1],
        };
        if self.mirrored {
            [-a, b, -c, d]
        } else {
            [a, b, c, d]
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PictureFit {
    #[default]
    Auto,
    Stretch,
    Crop,
    Width,
    Height,
    Original,
    ScaleDown,
    FourThree,
    SixteenNine,
}

pub const FITS: [(PictureFit, &str); 9] = [
    (PictureFit::Auto, "自动"),
    (PictureFit::Stretch, "拉伸"),
    (PictureFit::Crop, "裁剪"),
    (PictureFit::Width, "等宽"),
    (PictureFit::Height, "等高"),
    (PictureFit::Original, "原始"),
    (PictureFit::ScaleDown, "限制"),
    (PictureFit::FourThree, "4:3"),
    (PictureFit::SixteenNine, "16:9"),
];

impl PictureFit {
    pub fn layout(self, stage: [f32; 2], display: Option<[u32; 2]>, scale: f32) -> (f32, f32) {
        let [width, height] = stage;
        let [source_width, source_height] = display.unwrap_or([640, 360]);
        let source_width = (source_width as f32 / scale).max(1.);
        let source_height = (source_height as f32 / scale).max(1.);
        match self {
            PictureFit::Stretch => (width, height),
            PictureFit::Width => (width, width * source_height / source_width),
            PictureFit::Height => (height * source_width / source_height, height),
            PictureFit::Original => (source_width, source_height),
            PictureFit::Auto | PictureFit::Crop | PictureFit::ScaleDown => {
                let x = width / source_width;
                let y = height / source_height;
                let scale = match self {
                    PictureFit::Crop => x.max(y),
                    PictureFit::ScaleDown => x.min(y).min(1.),
                    _ => x.min(y),
                };
                (source_width * scale, source_height * scale)
            }
            PictureFit::FourThree | PictureFit::SixteenNine => {
                let ratio = if self == PictureFit::FourThree {
                    4. / 3.
                } else {
                    ASPECT_RATIO
                };
                let height = height.min(width / ratio);
                (height * ratio, height)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clockwise_quarters_and_display_mirror_are_independent_of_fit() {
        let mut picture = Picture { fit: PictureFit::Crop, ..Picture::default() };
        for (turns, matrix) in [[1, 0, 0, 1], [0, 1, -1, 0], [-1, 0, 0, -1], [0, -1, 1, 0]]
            .into_iter()
            .enumerate()
        {
            assert_eq!(picture.rotation(), Picture::ROTATIONS[turns]);
            assert_eq!(picture.matrix(), matrix);
            picture.toggle_mirror();
            let [a, b, c, d] = matrix;
            assert_eq!(picture.matrix(), [-a, b, -c, d]);
            picture.toggle_mirror();
            picture.rotate_clockwise();
        }
        assert_eq!(picture.rotation(), 0);
        picture.rotate_to(450);
        picture.rotate_to(17);
        assert_eq!(picture.rotation(), 90);
        picture.toggle_mirror();
        picture.reset_orientation();
        picture.rotate_counterclockwise();
        assert_eq!(picture.rotation(), 270);
        assert_eq!(picture.matrix(), [0, -1, 1, 0]);
        picture.set_mirrored(true);
        assert_eq!(picture.matrix(), [0, -1, -1, 0]);
        picture.rotate_clockwise();
        assert_eq!(picture.rotation(), 0);
        assert_eq!(picture.matrix(), [-1, 0, 0, 1]);
        picture.set_mirrored(false);
        assert_eq!(picture.matrix(), [1, 0, 0, 1]);
        assert_eq!(picture.fit, PictureFit::Crop);
    }

    #[test]
    fn landscape_on_square_surface_has_distinct_contain_cover_and_stretch_modes() {
        let size = |mode: PictureFit| mode.layout([800., 800.], Some([1600, 900]), 1.);
        assert_eq!(size(PictureFit::Auto), (800., 450.));
        assert_eq!(size(PictureFit::Stretch), (800., 800.));
        assert_eq!(size(PictureFit::Width), size(PictureFit::Auto));
        let pixels = |(w, h): (f32, f32)| (w.round(), h.round());
        assert_eq!(pixels(size(PictureFit::Height)), pixels(size(PictureFit::Crop)));
        let (w, h) = size(PictureFit::Crop);
        assert_eq!(h, 800.);
        assert!((w - 800. * ASPECT_RATIO).abs() < 0.001);
        assert_eq!(size(PictureFit::FourThree), (800., 600.));
        assert_eq!(size(PictureFit::SixteenNine), size(PictureFit::Auto));
    }

    #[test]
    fn original_uses_physical_pixels_and_scale_down_never_upscales() {
        let size = |mode: PictureFit, width| mode.layout([width, 600.], Some([400, 800]), 2.);
        assert_eq!(size(PictureFit::Auto, 800.), (300., 600.));
        assert_eq!(size(PictureFit::ScaleDown, 800.), (200., 400.));
        assert_eq!(size(PictureFit::Original, 100.), (200., 400.));
        assert_eq!(size(PictureFit::ScaleDown, 100.), (100., 200.));
        assert_eq!(size(PictureFit::Width, 800.), (800., 1600.));
        assert_eq!(size(PictureFit::Height, 800.), (300., 600.));
    }
}
