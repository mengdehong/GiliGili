use std::cell::RefCell;

use app_core::timeline::{Heatmap, TimeRange};
use gpui_kit::{
    Background, Bounds, ContentMask, Hsla, Path, PathBuilder, Pixels, Point, Rgba, Window, fill,
    linear_color_stop, linear_gradient, point, px, size, white,
};

const OUTLINE_WIDTH: Pixels = px(1.);
const WAVE_FLOOR: Pixels = px(2.);

#[derive(Clone, Copy)]
pub(super) enum Finish {
    Standard,
    Dock,
}

impl Finish {
    fn wave(self) -> (f32, f32) {
        match self {
            Self::Standard => (0.10, 0.25),
            Self::Dock => (0.08, 0.18),
        }
    }

    fn watched(self) -> (f32, f32) {
        match self {
            Self::Standard => (0.24, 0.85),
            Self::Dock => (0.18, 0.62),
        }
    }

    fn flat(self) -> f32 {
        match self {
            Self::Standard => 0.08,
            Self::Dock => 0.06,
        }
    }

    fn fill(self, color: impl Into<Hsla>) -> Background {
        let color = color.into();
        match self {
            Self::Standard => color.into(),
            Self::Dock => linear_gradient(
                180.,
                linear_color_stop(color, 0.),
                linear_color_stop(color.opacity(0.25), 1.),
            ),
        }
    }
}

pub(super) struct HeatLayer {
    heat: Heatmap,
    geometry: RefCell<Option<Geometry>>,
}

struct Geometry {
    bounds: Bounds<Pixels>,
    duration: f64,
    paths: Option<Paths>,
}

struct Paths {
    fill: Path,
    outline: Path,
}

impl HeatLayer {
    pub(super) fn new(heat: Heatmap) -> Self {
        Self {
            heat,
            geometry: RefCell::default(),
        }
    }

    pub(super) fn paint(
        &self,
        bounds: Bounds<Pixels>,
        duration: f64,
        watched: &[TimeRange],
        accent: Rgba,
        finish: Finish,
        window: &mut Window,
    ) {
        let mut geometry = self.geometry.borrow_mut();
        if !geometry
            .as_ref()
            .is_some_and(|cached| cached.bounds == bounds && cached.duration == duration)
        {
            *geometry = Some(Geometry {
                bounds,
                duration,
                paths: build_paths(&self.heat, bounds, duration),
            });
        }
        let Some(paths) = geometry.as_ref().and_then(|cached| cached.paths.as_ref()) else {
            return;
        };

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let (fill, outline) = finish.wave();
            window.paint_path(paths.fill.clone(), finish.fill(white().opacity(fill)));
            window.paint_path(paths.outline.clone(), white().opacity(outline));

            paint_watched(
                bounds,
                duration,
                watched,
                accent,
                finish,
                window,
                |_, fill, outline, window| {
                    window.paint_path(paths.fill.clone(), finish.fill(fill));
                    window.paint_path(paths.outline.clone(), outline);
                },
            );
        });
    }
}

pub(super) fn paint_flat(
    bounds: Bounds<Pixels>,
    duration: f64,
    watched: &[TimeRange],
    accent: Rgba,
    finish: Finish,
    window: &mut Window,
) {
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        window.paint_quad(fill(bounds, white().opacity(finish.flat())));
        paint_watched(
            bounds,
            duration,
            watched,
            accent.opacity(0.75),
            finish,
            window,
            |bounds, color, outline, window| {
                window.paint_quad(fill(bounds, color));
                window.paint_quad(fill(
                    Bounds::new(bounds.origin, size(bounds.size.width, OUTLINE_WIDTH)),
                    outline,
                ));
            },
        );
    });
}

fn paint_watched(
    bounds: Bounds<Pixels>,
    duration: f64,
    watched: &[TimeRange],
    accent: Rgba,
    finish: Finish,
    window: &mut Window,
    paint: impl Fn(Bounds<Pixels>, Rgba, Rgba, &mut Window),
) {
    let (fill, outline) = finish.watched();
    let fill = accent.opacity(fill);
    let outline = accent.opacity(outline);
    for range in watched.iter().take_while(|range| range.start() < duration) {
        let start = time_x(bounds, duration, range.start());
        let end = time_x(bounds, duration, range.end().min(duration));
        if end <= start {
            continue;
        }
        let bounds = Bounds::new(
            point(start, bounds.top()),
            size(end - start, bounds.size.height),
        );
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            paint(bounds, fill, outline, window);
        });
    }
}

fn build_paths(heat: &Heatmap, bounds: Bounds<Pixels>, duration: f64) -> Option<Paths> {
    if !duration.is_finite()
        || duration <= 0.
        || [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
            .into_iter()
            .any(|edge| !f32::from(edge).is_finite())
        || bounds.size.width <= px(0.)
        || bounds.size.height <= px(0.)
    {
        return None;
    }

    let top = bounds.top() + OUTLINE_WIDTH / 2.;
    let floor = (bounds.bottom() - WAVE_FLOOR).max(top);
    let y = |value| floor - (floor - top) * value;
    let interval = heat.interval();
    let samples = heat.points();

    let mut fill = PathBuilder::fill();
    let mut outline = PathBuilder::stroke(OUTLINE_WIDTH);
    let mut previous = point(bounds.left(), y(*samples.first()?));
    fill.move_to(bounds.bottom_left());
    fill.line_to(previous);
    outline.move_to(previous);

    for (index, values) in samples.windows(2).enumerate() {
        let start = interval * index as f64;
        if start >= duration {
            break;
        }
        let end = (interval * (index + 1) as f64).min(duration);
        let x = time_x(bounds, duration, end);
        let fraction = ((end - start) / interval).min(1.) as f32;
        let (to, first, second) = curve(previous, x, y(values[1]), fraction);
        fill.cubic_bezier_to(to, first, second);
        outline.cubic_bezier_to(to, first, second);
        previous = to;
    }

    if previous.x < bounds.right() {
        let end = point(bounds.right(), previous.y);
        fill.line_to(end);
        outline.line_to(end);
    }
    fill.line_to(bounds.bottom_right());
    fill.close();
    Some(Paths {
        fill: fill.build().ok()?,
        outline: outline.build().ok()?,
    })
}

fn time_x(bounds: Bounds<Pixels>, duration: f64, seconds: f64) -> Pixels {
    bounds.left() + bounds.size.width * (seconds / duration) as f32
}

fn curve(
    start: Point<Pixels>,
    end_x: Pixels,
    end_y: Pixels,
    fraction: f32,
) -> (Point<Pixels>, Point<Pixels>, Point<Pixels>) {
    let dx = (end_x - start.x) / 3.;
    let dy = end_y - start.y;
    let squared = fraction * fraction;
    (
        point(end_x, start.y + dy * (squared * (3. - 2. * fraction))),
        point(start.x + dx, start.y),
        point(end_x - dx, start.y + dy * squared),
    )
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, point, px, size};

    use super::{curve, time_x};

    #[test]
    fn maps_samples_to_real_seconds_at_the_current_origin() {
        let bounds = Bounds::new(point(px(20.), px(30.)), size(px(426.), px(12.)));
        assert_eq!(time_x(bounds, 213., 0.), px(20.));
        assert_eq!(time_x(bounds, 213., 9.), px(38.));
        assert_eq!(time_x(bounds, 213., 207.), px(434.));
        assert_eq!(time_x(bounds, 213., 213.), px(446.));
    }

    #[test]
    fn clips_a_partial_wave_at_the_same_height_as_the_full_curve() {
        let start = point(px(10.), px(10.));
        let (end, first, second) = curve(start, px(16.), px(2.), 0.5);
        assert_eq!(end, point(px(16.), px(6.)));
        assert_eq!(first, point(px(12.), px(10.)));
        assert_eq!(second, point(px(14.), px(8.)));
    }
}
