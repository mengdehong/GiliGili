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

pub fn bold_svg(svg: &str) -> String {
    svg.replace(r#"stroke-width="1.5""#, r#"stroke-width="2""#)
}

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
