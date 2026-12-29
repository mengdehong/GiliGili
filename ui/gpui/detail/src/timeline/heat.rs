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

    fn watched_fill(
        self,
        color: impl Into<Hsla>,
        full_min_y: Pixels,
        watched_min_y: Pixels,
        bottom: Pixels,
    ) -> Background {
        let color = color.into();
        match self {
            Self::Standard => color.into(),
            Self::Dock => {
                let height = f32::from(bottom - full_min_y);
                let top_opacity = if height > 0. {
                    let fraction = (f32::from(watched_min_y - full_min_y) / height).clamp(0., 1.);
                    1. - 0.75 * fraction
                } else {
                    1.
                };
                linear_gradient(
                    180.,
                    linear_color_stop(color.opacity(top_opacity), 0.),
                    linear_color_stop(color.opacity(0.25), 1.),
                )
            }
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
    scale_factor: f32,
    segments: Vec<WaveSegment>,
    base: Option<WavePaths>,
    watched: Vec<TimeRange>,
    watched_spans: Vec<(Pixels, Pixels)>,
    watched_paths: Option<WavePaths>,
}

struct WavePaths {
    fill: Path,
    outline: Path,
    min_y: Pixels,
}

#[derive(Clone, Copy)]
enum WaveSegment {
    Cubic {
        p0: Point<Pixels>,
        p1: Point<Pixels>,
        p2: Point<Pixels>,
        p3: Point<Pixels>,
    },
    Line {
        p0: Point<Pixels>,
        p1: Point<Pixels>,
    },
}

impl WaveSegment {
    fn start(self) -> Point<Pixels> {
        match self {
            Self::Cubic { p0, .. } | Self::Line { p0, .. } => p0,
        }
    }

    fn end(self) -> Point<Pixels> {
        match self {
            Self::Cubic { p3, .. } => p3,
            Self::Line { p1, .. } => p1,
        }
    }

    fn start_x(self) -> Pixels {
        self.start().x
    }

    fn end_x(self) -> Pixels {
        self.end().x
    }

    fn clip(self, start_x: Pixels, end_x: Pixels) -> Option<Self> {
        let seg_start = self.start_x();
        let seg_end = self.end_x();
        let lo = start_x.max(seg_start);
        let hi = end_x.min(seg_end);
        if hi <= lo {
            return None;
        }
        let span = f32::from(seg_end - seg_start);
        if span <= 0. {
            return None;
        }
        let t0 = (f32::from(lo - seg_start) / span).clamp(0., 1.);
        let t1 = (f32::from(hi - seg_start) / span).clamp(0., 1.);
        if t1 <= t0 {
            return None;
        }
        Some(match self {
            Self::Line { p0, p1 } => {
                let mut a = lerp_point(p0, p1, t0);
                let mut b = lerp_point(p0, p1, t1);
                a.x = lo;
                b.x = hi;
                Self::Line { p0: a, p1: b }
            }
            Self::Cubic { p0, p1, p2, p3 } => {
                let [mut q0, q1, q2, mut q3] = sub_cubic([p0, p1, p2, p3], t0, t1);
                q0.x = lo;
                q3.x = hi;
                Self::Cubic { p0: q0, p1: q1, p2: q2, p3: q3 }
            }
        })
    }

    fn push_to(self, fill: &mut PathBuilder, outline: &mut PathBuilder) {
        match self {
            Self::Cubic { p1, p2, p3, .. } => {
                fill.cubic_bezier_to(p3, p1, p2);
                outline.cubic_bezier_to(p3, p1, p2);
            }
            Self::Line { p1, .. } => {
                fill.line_to(p1);
                outline.line_to(p1);
            }
        }
    }
}

impl HeatLayer {
    pub(super) fn new(heat: Heatmap) -> Self {
        Self { heat, geometry: RefCell::default() }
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
        let scale_factor = window.scale_factor();
        let mut geometry = self.geometry.borrow_mut();
        let rebuilt = !geometry
            .as_ref()
            .is_some_and(|cached| cached.bounds == bounds && cached.duration == duration);
        if rebuilt {
            let segments = build_segments(&self.heat, bounds, duration);
            let base = build_full_paths(&segments, bounds);
            *geometry = Some(Geometry {
                bounds,
                duration,
                scale_factor,
                segments,
                base,
                watched: Vec::new(),
                watched_spans: Vec::new(),
                watched_paths: None,
            });
        }
        let Some(cached) = geometry.as_mut() else {
            return;
        };
        let Some(base) = cached.base.as_ref() else {
            return;
        };

        if watched.is_empty() {
            if !cached.watched.is_empty() {
                cached.watched.clear();
                cached.watched_spans.clear();
                cached.watched_paths = None;
            }
        } else if rebuilt || cached.scale_factor != scale_factor || cached.watched.as_slice() != watched
        {
            let next_spans = watched_spans(bounds, duration, watched, window);
            cached.scale_factor = scale_factor;
            cached.watched.clear();
            cached.watched.extend_from_slice(watched);
            if rebuilt || cached.watched_spans != next_spans {
                cached.watched_paths = build_watched_paths(&cached.segments, bounds, &next_spans);
                cached.watched_spans = next_spans;
            }
        }

        let base_fill = base.fill.clone();
        let base_outline = base.outline.clone();
        let base_min_y = base.min_y;
        let watched_paint = cached
            .watched_paths
            .as_ref()
            .map(|paths| (paths.fill.clone(), paths.outline.clone(), paths.min_y));

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let (fill_alpha, outline_alpha) = finish.wave();
            window.paint_path(base_fill, finish.fill(white().opacity(fill_alpha)));
            window.paint_path(base_outline, white().opacity(outline_alpha));

            if let Some((watched_fill, watched_outline, watched_min_y)) = watched_paint {
                let (fill_alpha, outline_alpha) = finish.watched();
                window.paint_path(
                    watched_fill,
                    finish.watched_fill(
                        accent.opacity(fill_alpha),
                        base_min_y,
                        watched_min_y,
                        bounds.bottom(),
                    ),
                );
                window.paint_path(watched_outline, accent.opacity(outline_alpha));
            }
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
    let spans = watched_spans(bounds, duration, watched, window);
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        window.paint_quad(fill(bounds, white().opacity(finish.flat())));
        let (fill_alpha, outline_alpha) = finish.watched();
        let fill_color = accent.opacity(0.75).opacity(fill_alpha);
        let outline_color = accent.opacity(0.75).opacity(outline_alpha);
        for (start, end) in spans {
            let span_bounds =
                Bounds::new(point(start, bounds.top()), size(end - start, bounds.size.height));
            window.paint_quad(fill(span_bounds, fill_color));
            window.paint_quad(fill(
                Bounds::new(span_bounds.origin, size(span_bounds.size.width, OUTLINE_WIDTH)),
                outline_color,
            ));
        }
    });
}

fn watched_spans(
    bounds: Bounds<Pixels>,
    duration: f64,
    watched: &[TimeRange],
    window: &Window,
) -> Vec<(Pixels, Pixels)> {
    if !duration.is_finite() || duration <= 0. || bounds.size.width <= px(0.) {
        return Vec::new();
    }
    let mut spans: Vec<(Pixels, Pixels)> = Vec::new();
    for range in watched.iter().take_while(|range| range.start() < duration) {
        let raw_start = time_x(bounds, duration, range.start()).clamp(bounds.left(), bounds.right());
        let raw_end =
            time_x(bounds, duration, range.end().min(duration)).clamp(bounds.left(), bounds.right());
        if raw_end <= raw_start {
            continue;
        }
        let snapped_start = window.pixel_snap(raw_start).clamp(bounds.left(), bounds.right());
        let snapped_end = window.pixel_snap(raw_end).clamp(bounds.left(), bounds.right());
        let (start, end) = if snapped_end > snapped_start {
            (snapped_start, snapped_end)
        } else {
            (raw_start, raw_end)
        };
        if let Some((last_start, last_end)) = spans.last_mut()
            && window.pixel_snap(start) <= window.pixel_snap(*last_end)
            && end >= *last_start
        {
            *last_start = (*last_start).min(start);
            *last_end = (*last_end).max(end);
        } else {
            spans.push((start, end));
        }
    }
    spans
}

fn build_segments(heat: &Heatmap, bounds: Bounds<Pixels>, duration: f64) -> Vec<WaveSegment> {
    if !duration.is_finite()
        || duration <= 0.
        || [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
            .into_iter()
            .any(|edge| !f32::from(edge).is_finite())
        || bounds.size.width <= px(0.)
        || bounds.size.height <= px(0.)
    {
        return Vec::new();
    }

    let samples = heat.points();
    let Some(&first_sample) = samples.first() else {
        return Vec::new();
    };
    let top = bounds.top() + OUTLINE_WIDTH / 2.;
    let floor = (bounds.bottom() - WAVE_FLOOR).max(top);
    let y = |value| floor - (floor - top) * value;
    let interval = heat.interval();

    let mut segments = Vec::with_capacity(samples.len());
    let mut previous = point(bounds.left(), y(first_sample));

    for (index, values) in samples.windows(2).enumerate() {
        let start = interval * index as f64;
        if start >= duration {
            break;
        }
        let end = (interval * (index + 1) as f64).min(duration);
        let x = time_x(bounds, duration, end);
        let fraction = ((end - start) / interval).min(1.) as f32;
        let (to, first, second) = curve(previous, x, y(values[1]), fraction);
        if to.x > previous.x {
            segments.push(WaveSegment::Cubic { p0: previous, p1: first, p2: second, p3: to });
        }
        previous = to;
    }

    if previous.x < bounds.right() {
        segments.push(WaveSegment::Line {
            p0: previous,
            p1: point(bounds.right(), previous.y),
        });
    }
    segments
}

fn build_full_paths(segments: &[WaveSegment], bounds: Bounds<Pixels>) -> Option<WavePaths> {
    let first = segments.first()?.start();
    let mut fill = PathBuilder::fill();
    let mut outline = PathBuilder::stroke(OUTLINE_WIDTH);
    let mut min_y = first.y;
    fill.move_to(bounds.bottom_left());
    fill.line_to(first);
    outline.move_to(first);
    for &segment in segments {
        segment.push_to(&mut fill, &mut outline);
        min_y = min_y.min(segment.end().y);
    }
    fill.line_to(bounds.bottom_right());
    fill.close();
    Some(WavePaths {
        fill: fill.build().ok()?,
        outline: outline.build().ok()?,
        min_y,
    })
}

fn build_watched_paths(
    segments: &[WaveSegment],
    bounds: Bounds<Pixels>,
    spans: &[(Pixels, Pixels)],
) -> Option<WavePaths> {
    if segments.is_empty() || spans.is_empty() {
        return None;
    }
    let mut fill = PathBuilder::fill();
    let mut outline = PathBuilder::stroke(OUTLINE_WIDTH);
    let mut min_y = bounds.bottom();
    let mut any = false;
    let mut seg_idx = 0usize;

    for &(span_start, span_end) in spans {
        if span_end <= span_start {
            continue;
        }
        while seg_idx < segments.len() && segments[seg_idx].end_x() <= span_start {
            seg_idx += 1;
        }
        let mut started = false;
        let mut i = seg_idx;
        while i < segments.len() && segments[i].start_x() < span_end {
            if let Some(piece) = segments[i].clip(span_start, span_end) {
                if !started {
                    let start_pt = piece.start();
                    fill.move_to(point(span_start, bounds.bottom()));
                    fill.line_to(start_pt);
                    outline.move_to(start_pt);
                    min_y = min_y.min(start_pt.y);
                    started = true;
                    any = true;
                }
                piece.push_to(&mut fill, &mut outline);
                min_y = min_y.min(piece.end().y);
            }
            if segments[i].end_x() <= span_end {
                seg_idx = i + 1;
            }
            i += 1;
        }
        if started {
            fill.line_to(point(span_end, bounds.bottom()));
            fill.close();
        }
    }

    if !any {
        return None;
    }
    Some(WavePaths {
        fill: fill.build().ok()?,
        outline: outline.build().ok()?,
        min_y,
    })
}

type Cubic = [Point<Pixels>; 4];

fn lerp_point(a: Point<Pixels>, b: Point<Pixels>, t: f32) -> Point<Pixels> {
    point(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

fn split_cubic([p0, p1, p2, p3]: Cubic, t: f32) -> (Cubic, Cubic) {
    let p01 = lerp_point(p0, p1, t);
    let p12 = lerp_point(p1, p2, t);
    let p23 = lerp_point(p2, p3, t);
    let p012 = lerp_point(p01, p12, t);
    let p123 = lerp_point(p12, p23, t);
    let p0123 = lerp_point(p012, p123, t);
    ([p0, p01, p012, p0123], [p0123, p123, p23, p3])
}

fn sub_cubic(cubic: Cubic, t0: f32, t1: f32) -> Cubic {
    let right = if t0 > 0. { split_cubic(cubic, t0).1 } else { cubic };
    if t1 < 1. {
        let u = ((t1 - t0) / (1. - t0)).clamp(0., 1.);
        split_cubic(right, u).0
    } else {
        right
    }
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
    use gpui_kit::{Bounds, Pixels, Point, point, px, size};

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

    #[test]
    fn watched_spans_merge_pixel_adjacent_ranges_and_keep_visible_gaps() {
        use super::watched_spans;
        use app_core::timeline::TimeRange;
        use gpui_kit::{Context, IntoElement, Render, TestAppContext, TestDispatcher, Window, div};

        struct Probe;
        impl Render for Probe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (_, cx) = app.add_window_view(|_, _| Probe);
        cx.update(|window, _| {
            let bounds = Bounds::new(point(px(0.), px(0.)), size(px(100.), px(20.)));
            let step = 1. / f64::from(window.scale_factor().max(1.));
            let ranges = [
                TimeRange::new(0., 10. + 0.2 * step).unwrap(),
                TimeRange::new(10. + 0.4 * step, 20.).unwrap(),
                TimeRange::new(20. + step, 30.).unwrap(),
                TimeRange::new(50. + 0.1 * step, 50. + 0.4 * step).unwrap(),
                TimeRange::new(99., 120.).unwrap(),
            ];
            let spans = watched_spans(bounds, 100., &ranges, window);
            assert_eq!(spans.len(), 4);
            assert_eq!(spans[0], (px(0.), px(20.)));
            assert_eq!(spans[1], (px((20. + step) as f32), px(30.)));
            assert!(spans[2].1 > spans[2].0);
            assert_eq!(spans[3], (px(99.), px(100.)));

            let down_snapped = [
                TimeRange::new(10. + 0.1 * step, 10. + 0.4 * step).unwrap(),
                TimeRange::new(10. + 0.45 * step, 12.).unwrap(),
            ];
            let merged = watched_spans(bounds, 100., &down_snapped, window);
            assert_eq!(merged, vec![(px(10.), px(12.))]);
        });
    }

    #[test]
    fn clipped_watched_segments_match_full_curve_points() {
        use super::{WaveSegment, build_segments, build_watched_paths};
        use app_core::timeline::Heatmap;

        fn eval_cubic(
            p0: Point<Pixels>,
            p1: Point<Pixels>,
            p2: Point<Pixels>,
            p3: Point<Pixels>,
            t: f32,
        ) -> Point<Pixels> {
            let u = 1. - t;
            point(
                p0.x * (u * u * u)
                    + p1.x * (3. * u * u * t)
                    + p2.x * (3. * u * t * t)
                    + p3.x * (t * t * t),
                p0.y * (u * u * u)
                    + p1.y * (3. * u * u * t)
                    + p2.y * (3. * u * t * t)
                    + p3.y * (t * t * t),
            )
        }

        let heat = Heatmap::normalize(10., vec![10., 100., 25., 80.]).unwrap().unwrap();
        let bounds = Bounds::new(point(px(10.), px(4.)), size(px(400.), px(24.)));
        let segments = build_segments(&heat, bounds, 40.);
        assert_eq!(segments.len(), 4);
        let WaveSegment::Cubic { p0, p1, p2, p3 } = segments[0] else {
            panic!("expected cubic segment");
        };
        let clipped = segments[0].clip(px(35.), px(85.)).unwrap();
        let WaveSegment::Cubic { p0: q0, p1: q1, p2: q2, p3: q3 } = clipped else {
            panic!("expected clipped cubic");
        };
        for step in 0..=4 {
            let s = step as f32 / 4.;
            let sub_pt = eval_cubic(q0, q1, q2, q3, s);
            let full_t = f32::from(sub_pt.x - p0.x) / f32::from(p3.x - p0.x);
            let full_pt = eval_cubic(p0, p1, p2, p3, full_t);
            assert!((f32::from(sub_pt.y - full_pt.y)).abs() < 1e-3);
        }

        let spans = [(px(35.), px(85.)), (px(95.), px(160.)), (px(320.), px(410.))];
        let paths = build_watched_paths(&segments, bounds, &spans);
        assert!(paths.is_some());
    }

    #[test]
    fn heat_layer_caches_and_paints_fragmented_ranges_across_finishes() {
        use super::{Finish, HeatLayer};
        use app_core::timeline::{Heatmap, TimeRange};
        use gpui_kit::{
            Context, IntoElement, Render, TestAppContext, TestDispatcher, Window, canvas, div,
            prelude::*, rgb,
        };
        use std::rc::Rc;

        struct Probe {
            layer: Rc<HeatLayer>,
            watched: Vec<TimeRange>,
            finish: Finish,
        }

        impl Render for Probe {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let view = cx.weak_entity();
                div().w(px(600.)).h(px(24.)).child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, (), window, cx| {
                            if let Some(view) = view.upgrade() {
                                let state = view.read(cx);
                                state.layer.paint(
                                    bounds,
                                    600.,
                                    &state.watched,
                                    rgb(0xfb7299),
                                    state.finish,
                                    window,
                                );
                            }
                        },
                    )
                    .size_full(),
                )
            }
        }

        let heat = Heatmap::normalize(
            3.,
            (0..200).map(|i| 5. + 95. * ((i as f64 * 0.21).sin().abs())).collect(),
        )
        .unwrap()
        .unwrap();
        let layer = Rc::new(HeatLayer::new(heat));
        let watched: Vec<TimeRange> = (0..100)
            .filter_map(|i| TimeRange::new(i as f64 * 6., i as f64 * 6. + 3.))
            .collect();
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (entity, cx) = app.add_window_view(|_, _| Probe {
            layer: layer.clone(),
            watched: watched.clone(),
            finish: Finish::Standard,
        });
        cx.run_until_parked();
        assert!(
            layer
                .geometry
                .borrow()
                .as_ref()
                .and_then(|g| g.watched_paths.as_ref())
                .is_some()
        );
        assert_eq!(layer.geometry.borrow().as_ref().unwrap().watched_spans.len(), 100);

        cx.update(|_, cx| {
            entity.update(cx, |view, cx| {
                view.finish = Finish::Dock;
                view.watched.clear();
                cx.notify();
            });
        });
        cx.run_until_parked();
        assert!(
            layer
                .geometry
                .borrow()
                .as_ref()
                .and_then(|g| g.watched_paths.as_ref())
                .is_none()
        );
    }
}
