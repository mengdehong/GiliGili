use std::sync::OnceLock;

pub const HOVER_DELAY_MS: u64 = 80;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f32,
    pub y: f32,
    pub sx: f32,
    pub sy: f32,
    pub degrees: f32,
    pub alpha: f32,
}

impl Pose {
    pub const REST: Self = Self {
        x: 0.,
        y: 0.,
        sx: 1.,
        sy: 1.,
        degrees: 0.,
        alpha: 1.,
    };

    fn blend(self, end: Self, t: f32) -> Self {
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        Self {
            x: lerp(self.x, end.x),
            y: lerp(self.y, end.y),
            sx: lerp(self.sx, end.sx),
            sy: lerp(self.sy, end.sy),
            degrees: lerp(self.degrees, end.degrees),
            alpha: lerp(self.alpha, end.alpha),
        }
    }

    fn around(mut self, [x, y]: [f32; 2]) -> Self {
        if x != 12. || y != 12. {
            let (dx, dy) = (12. - x, 12. - y);
            let (sin, cos) = self.degrees.to_radians().sin_cos();
            self.x += dx * self.sx * cos - dy * self.sy * sin - dx;
            self.y += dx * self.sx * sin + dy * self.sy * cos - dy;
        }
        self
    }
}

struct Key {
    percent: u8,
    pose: Pose,
}

const fn at(percent: u8) -> Key {
    Key { percent, pose: Pose::REST }
}

impl Key {
    const fn shift(mut self, x: f32, y: f32) -> Self {
        self.pose.x = x;
        self.pose.y = y;
        self
    }
    const fn turn(mut self, degrees: f32) -> Self {
        self.pose.degrees = degrees;
        self
    }
    const fn scale(mut self, x: f32, y: f32) -> Self {
        self.pose.sx = x;
        self.pose.sy = y;
        self
    }
    const fn fade(mut self, alpha: f32) -> Self {
        self.pose.alpha = alpha;
        self
    }
}

enum Curve {
    Linear,
    Smooth,
    Out,
}
use Curve::*;

type Markup = [OnceLock<String>; 2];

fn svg(bold: bool, shapes: impl Iterator<Item = &'static str>) -> String {
    let width = if bold { "2" } else { "1.5" };
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="{width}" stroke-linejoin="round" stroke-linecap="round">"#
    );
    out.extend(shapes);
    out.push_str("</svg>");
    out
}

pub struct Layer {
    shape: &'static str,
    pivot: [f32; 2],
    curve: Curve,
    keys: &'static [Key],
    markup: Markup,
}

const fn fixed(shape: &'static str) -> Layer {
    track(shape, [12., 12.], Linear, &[])
}

const fn track(shape: &'static str, pivot: [f32; 2], curve: Curve, keys: &'static [Key]) -> Layer {
    Layer {
        shape,
        pivot,
        curve,
        keys,
        markup: [OnceLock::new(), OnceLock::new()],
    }
}

impl Layer {
    pub fn svg(&'static self, bold: bool) -> &'static str {
        self.markup[usize::from(bold)].get_or_init(|| svg(bold, std::iter::once(self.shape)))
    }

    pub fn pose(&self, progress: f32) -> Pose {
        let t = progress.clamp(0., 1.) * 100.;
        let Some(pair) = self.keys.windows(2).find(|keys| t <= f32::from(keys[1].percent)) else {
            return Pose::REST;
        };
        let phase = (t - f32::from(pair[0].percent)) / f32::from(pair[1].percent - pair[0].percent);
        let eased = match self.curve {
            Linear => phase,
            Smooth => phase * phase * (3. - 2. * phase),
            Out => 1. - (1. - phase).powi(3),
        };
        pair[0].pose.blend(pair[1].pose, eased).around(self.pivot)
    }
}

pub struct Glyph {
    pub duration_ms: u64,
    pub layers: &'static [Layer],
    markup: Markup,
}

impl Glyph {
    pub fn svg(&'static self, bold: bool) -> &'static str {
        self.markup[usize::from(bold)].get_or_init(|| {
            svg(bold, self.layers.iter().filter(|l| l.pose(0.).alpha > 0.).map(|l| l.shape))
        })
    }
}

macro_rules! catalog {
    ($($name:ident, $duration:literal, [$($source:literal),*] => [$($layer:expr,)*];)*) => {
        $(
            pub static $name: Glyph = {
                static LAYERS: [Layer; [$(stringify!($layer),)*].len()] = [$($layer,)*];
                Glyph {duration_ms:$duration,layers:&LAYERS,markup:[OnceLock::new(),OnceLock::new()]}
            };
        )*

        pub fn lookup(source: &str) -> Option<&'static Glyph> {
            match source {
                $($(include_str!(concat!("../../../../assets/icons/", $source)) => Some(&$name),)*)*
                _ => None,
            }
        }

        #[cfg(test)]
        pub(crate) const ALL:&[&Glyph]=&[$(&$name,)*];
    }
}

include!("catalog.rs");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_has_finite_motion_and_finishes_at_rest() {
        assert_eq!(ALL.len(), 56);
        for glyph in ALL {
            assert!(glyph.layers.iter().any(|l| !l.keys.is_empty()));
            for layer in glyph.layers {
                if let Some(first) = layer.keys.first() {
                    assert_eq!(first.percent, 0);
                    assert_eq!(layer.keys.last().map(|key| key.percent), Some(100));
                }
                assert!(layer.keys.windows(2).all(|pair| pair[0].percent < pair[1].percent));
                for i in 0..=100 {
                    let pose = layer.pose(i as f32 / 100.);
                    assert!((0. ..=1.).contains(&pose.alpha));
                    assert!(
                        [pose.x, pose.y, pose.sx, pose.sy, pose.degrees]
                            .iter()
                            .all(|x| x.is_finite())
                    );
                }
                let end = layer.pose(1.);
                assert_eq!(end.alpha, layer.pose(0.).alpha);
                let rest = Pose { degrees: end.degrees, ..Pose::REST }.around(layer.pivot);
                assert!((end.x - rest.x).abs() < 0.001 && (end.y - rest.y).abs() < 0.001);
                assert_eq!((end.sx, end.sy), (1., 1.));
            }
        }
    }

    #[test]
    fn only_the_antenna_and_eyes_move_on_the_television() {
        assert_eq!(ANIME.layers[0].pose(0.5), Pose::REST);
        assert!(ANIME.layers[1].pose(0.5).degrees < 0.);
        assert!(ANIME.layers[2].pose(0.5).sy < 0.2);
        assert!(!COMMENTS.svg(false).contains("opacity"));
        assert!(!FAVORITES.svg(false).contains("fill=\"currentColor\""));
        assert!(FAVORITES.svg(true).contains("stroke-width=\"2\""));
        assert!(WATCH_LATER.layers[1].pose(0.42).degrees > 0.);
        assert!(HISTORY.layers[1].pose(0.42).degrees < 0.);
    }
}
