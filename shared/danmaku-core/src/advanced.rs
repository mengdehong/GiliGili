#![cfg_attr(not(test), deny(clippy::indexing_slicing))]

use app_core::danmaku::{Advanced, Coordinate, Layer, Polyline, Trajectory};

pub const VERSION: f64 = 5.;
pub const HEADER: usize = 6;
pub const STRIDE: usize = 26;
pub const MAX_ITEMS: usize = 256;
pub const MAX_PATH_POINTS: usize = 4096;
const MAX_LEN: usize = HEADER + MAX_ITEMS * STRIDE + MAX_PATH_POINTS * 2;

#[derive(Clone, Debug, PartialEq)]
pub struct Primitive {
    pub x: f32,
    pub y: f32,
    pub alpha: f32,
    pub rotate_z: f32,
    pub horizontal_scale: f32,
    pub font_size: f32,
    pub color: u32,
    pub outline: bool,
    pub text: String,
    pub family: Option<String>,
    pub layer: Layer,
    pub animating: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub start_ms: f64,
    pub font_size: f32,
    pub color: u32,
    pub text_size: [f32; 2],
    pub motion: Advanced,
}

impl Item {
    pub fn end_ms(&self) -> f64 {
        self.start_ms + self.motion.duration * 1000.
    }

    pub fn next_change_ms(&self, now_ms: f64) -> Option<f64> {
        if self.motion.horizontal_scale.abs() < f32::EPSILON
            || (self.motion.alpha.0 <= 0. && self.motion.alpha.1 <= 0.)
        {
            return None;
        }
        if now_ms < self.start_ms {
            return Some(self.start_ms);
        }
        let end_ms = self.end_ms();
        if now_ms >= end_ms {
            return None;
        }
        let elapsed = (now_ms - self.start_ms) / 1000.;
        let next = self
            .motion
            .movement_start()
            .filter(|start| *start > elapsed)
            .unwrap_or(self.motion.duration);
        Some(self.start_ms + next * 1000.)
    }

    pub fn sample(&self, now_ms: f64, viewport: [f32; 2], global_opacity: f32) -> Option<Primitive> {
        let elapsed = (now_ms - self.start_ms) / 1000.;
        if elapsed < 0.
            || elapsed >= self.motion.duration
            || self.motion.horizontal_scale.abs() < f32::EPSILON
            || global_opacity <= 0.
            || (self.motion.alpha.0 <= 0. && self.motion.alpha.1 <= 0.)
        {
            return None;
        }
        let ([x, y], alpha) = self.motion.sample(elapsed, viewport, self.text_size);
        let opacity = (alpha * global_opacity).clamp(0., 1.);
        Some(Primitive {
            x,
            y,
            alpha: opacity,
            rotate_z: self.motion.rotation,
            horizontal_scale: self.motion.horizontal_scale,
            font_size: self.font_size,
            color: self.color,
            outline: self.motion.outline,
            text: self.motion.text.clone(),
            family: self.motion.family.clone(),
            layer: self.motion.layer,
            animating: self.motion.animating(elapsed),
        })
    }
}

pub(super) fn valid_size(n: usize) -> bool {
    (HEADER..=MAX_LEN).contains(&n)
}

pub(super) fn plan(values: &mut [f64]) -> bool {
    if !valid_size(values.len()) {
        return false;
    }
    let Some((header, body)) = values.split_first_chunk_mut::<HEADER>() else {
        return false;
    };
    let [version, now_ms, viewport_w, viewport_h, global_opacity, count_raw] = *header;
    if version != VERSION
        || !now_ms.is_finite()
        || now_ms < 0.
        || !viewport_w.is_finite()
        || viewport_w <= 0.
        || !viewport_h.is_finite()
        || viewport_h <= 0.
        || !global_opacity.is_finite()
        || !(0. ..=1.).contains(&global_opacity)
        || !count_raw.is_finite()
        || count_raw < 0.
        || count_raw.fract() != 0.
        || count_raw > MAX_ITEMS as f64
    {
        return false;
    }
    let count = count_raw as usize;
    let Some(items_len) = count.checked_mul(STRIDE) else {
        return false;
    };
    let Some((items_slice, path_data)) = body.split_at_mut_checked(items_len) else {
        return false;
    };
    if !path_data.len().is_multiple_of(2) || path_data.len() > MAX_PATH_POINTS * 2 {
        return false;
    }
    let viewport = [viewport_w as f32, viewport_h as f32];
    let opacity = global_opacity as f32;
    for row in items_slice.as_chunks_mut::<STRIDE>().0 {
        if !eval_row(row, path_data, now_ms, viewport, opacity) {
            return false;
        }
    }
    true
}

fn eval_row(
    row: &mut [f64; STRIDE],
    path_data: &[f64],
    now_ms: f64,
    viewport: [f32; 2],
    global_opacity: f32,
) -> bool {
    let [
        start_ms,
        duration_ms,
        delay_ms,
        travel_ms,
        alpha_start,
        alpha_end,
        ease_in,
        text_w,
        text_h,
        rotate_z,
        horizontal_scale,
        kind,
        p0,
        p1,
        p2,
        p3,
        p4,
        p5,
        p6,
        p7,
        ..,
    ] = *row;

    if !(0. ..=9_000_000_000_000.).contains(&start_ms)
        || !(1. ..=60_000.).contains(&duration_ms)
        || !(0. ..=60_000.).contains(&delay_ms)
        || !(0. ..=60_000.).contains(&travel_ms)
        || !(0. ..=1.).contains(&alpha_start)
        || !(0. ..=1.).contains(&alpha_end)
        || !matches!(ease_in, 0. | 1.)
        || !text_w.is_finite()
        || text_w < 0.
        || !text_h.is_finite()
        || text_h < 0.
        || !rotate_z.is_finite()
        || !horizontal_scale.is_finite()
    {
        return false;
    }

    let end_ms = start_ms + duration_ms;
    let hidden = (horizontal_scale as f32).abs() < f32::EPSILON
        || global_opacity <= 0.
        || (alpha_start <= 0. && alpha_end <= 0.)
        || now_ms >= end_ms;
    let Some(output) = row.get_mut(20..26) else {
        return false;
    };
    let inactive = hidden || now_ms < start_ms;
    if inactive {
        let change = if hidden { -1. } else { start_ms };
        output.copy_from_slice(&[0., 0., 0., 0., 0., change]);
    }

    let trajectory = match kind {
        0. => {
            let coord = |val: f64, rel: f64| -> Option<Coordinate> {
                if !val.is_finite() || !matches!(rel, 0. | 1.) {
                    return None;
                }
                Some(if rel == 1. {
                    Coordinate::Relative(val as f32)
                } else {
                    Coordinate::Absolute(val as f32)
                })
            };
            let (Some(fx), Some(fy), Some(tx), Some(ty)) =
                (coord(p0, p1), coord(p2, p3), coord(p4, p5), coord(p6, p7))
            else {
                return false;
            };
            if inactive {
                return true;
            }
            Trajectory::Line { from: [fx, fy], to: [tx, ty] }
        }
        1. => {
            let offset_raw = p0;
            let points_raw = p1;
            if !offset_raw.is_finite()
                || offset_raw < 0.
                || offset_raw.fract() != 0.
                || !points_raw.is_finite()
                || points_raw < 1.
                || points_raw.fract() != 0.
                || points_raw > MAX_PATH_POINTS as f64
            {
                return false;
            }
            let offset = offset_raw as usize;
            let point_count = points_raw as usize;
            let Some(end) = point_count.checked_mul(2).and_then(|span| offset.checked_add(span)) else {
                return false;
            };
            let Some(coords) = path_data.get(offset..end) else {
                return false;
            };
            if inactive {
                return coords.iter().all(|&v| (v as f32).is_finite());
            }
            let Some(polyline) =
                Polyline::new(coords.as_chunks::<2>().0.iter().map(|&[px, py]| [px as f32, py as f32]))
            else {
                return false;
            };
            Trajectory::Path(polyline)
        }
        _ => return false,
    };

    let motion = Advanced {
        layer: Layer { segment: 0, order: 0 },
        text: String::new(),
        family: None,
        trajectory,
        alpha: (alpha_start as f32, alpha_end as f32),
        duration: duration_ms / 1000.,
        travel: travel_ms / 1000.,
        delay: delay_ms / 1000.,
        ease_in: ease_in == 1.,
        outline: false,
        rotation: rotate_z as f32,
        horizontal_scale: horizontal_scale as f32,
    };

    let elapsed = (now_ms - start_ms) / 1000.;
    let ([x, y], alpha) = motion.sample(elapsed, viewport, [text_w as f32, text_h as f32]);
    let effective_alpha = (alpha * global_opacity).clamp(0., 1.);
    let animating = motion.animating(elapsed);
    let next_ms = if motion.movement_start().is_some_and(|start| start > elapsed) {
        start_ms + delay_ms
    } else {
        end_ms
    };

    output.copy_from_slice(&[
        1.,
        f64::from(x),
        f64::from(y),
        f64::from(effective_alpha),
        if animating { 1. } else { 0. },
        next_ms,
    ]);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_batch(now_ms: f64, viewport: [f64; 2], global_opacity: f64, row: [f64; 20]) -> Vec<f64> {
        let mut batch = vec![0.; HEADER + STRIDE];
        batch[..HEADER].copy_from_slice(&[
            VERSION,
            now_ms,
            viewport[0],
            viewport[1],
            global_opacity,
            1.,
        ]);
        batch[HEADER..HEADER + 20].copy_from_slice(&row);
        assert!(crate::batch::plan(&mut batch));
        batch
    }

    #[test]
    fn line_easing_coordinates_alpha_and_boundaries_match_app_core() {
        let row = [
            1000., 4000., 500., 2000., 0.2, 1.0, 1., 100., 40., 30., 0.5, 0., 0.1, 1., 0.9, 1., 0.9, 1.,
            100., 0.,
        ];
        let before = line_batch(500., [1000., 500.], 0.5, row);
        assert_eq!(before[HEADER + 20], 0.);
        assert_eq!(before[HEADER + 24], 0.);
        assert_eq!(before[HEADER + 25], 1000.);

        let during_delay = line_batch(1250., [1000., 500.], 0.5, row);
        assert_eq!(during_delay[HEADER + 20], 1.);
        assert!((during_delay[HEADER + 21] - 100.).abs() < 1e-4);
        assert!((during_delay[HEADER + 22] - 450.).abs() < 1e-4);
        assert!((during_delay[HEADER + 23] - 0.125).abs() < 1e-4);
        assert_eq!(during_delay[HEADER + 24], 1.);
        assert_eq!(during_delay[HEADER + 25], 1500.);

        let mid_travel = line_batch(2500., [1000., 500.], 1.0, row);
        assert_eq!(mid_travel[HEADER + 20], 1.);
        assert!((mid_travel[HEADER + 21] - 300.).abs() < 1e-4);
        assert!((mid_travel[HEADER + 22] - 362.5).abs() < 1e-4);
        assert!((mid_travel[HEADER + 23] - 0.5).abs() < 1e-4);
        assert_eq!(mid_travel[HEADER + 24], 1.);
        assert_eq!(mid_travel[HEADER + 25], 5000.);

        let after = line_batch(5000., [1000., 500.], 1.0, row);
        assert_eq!(after[HEADER + 20], 0.);
        assert_eq!(after[HEADER + 25], -1.);
    }

    #[test]
    fn relative_anchor_near_edge_clamps_by_text_extent_and_ease_out_matches() {
        let row = [
            0., 2000., 0., 1000., 1.0, 1.0, 0., 120., 40., 0., 1.0, 0., 0.9, 1., 0.95, 1., 0.9, 1.,
            0.95, 1.,
        ];
        let sampled = line_batch(500., [1000., 500.], 1.0, row);
        assert_eq!(sampled[HEADER + 20], 1.);
        assert!((sampled[HEADER + 21] - 780.).abs() < 1e-4);
        assert!((sampled[HEADER + 22] - 435.).abs() < 1e-4);
        assert_eq!(sampled[HEADER + 24], 0.);
        assert_eq!(sampled[HEADER + 25], 2000.);

        let mut moving = row;
        moving[12] = 0.;
        moving[13] = 0.;
        moving[14] = 0.;
        moving[15] = 0.;
        moving[16] = 100.;
        moving[17] = 0.;
        moving[18] = 0.;
        moving[19] = 0.;
        let ease_out = line_batch(500., [1000., 500.], 1.0, moving);
        assert!((ease_out[HEADER + 21] - 75.).abs() < 1e-4);
        assert_eq!(ease_out[HEADER + 24], 1.);
    }

    #[test]
    fn polyline_path_samples_by_arc_length_and_degenerate_y_rotation_hides() {
        let mut batch = vec![0.; HEADER + STRIDE * 2 + 6];
        batch[..HEADER].copy_from_slice(&[VERSION, 500., 1280., 720., 0.8, 2.]);
        let path_row = [
            0., 2000., 0., 1000., 1.0, 1.0, 1., 50., 20., 15., -0.5, 1., 0., 3., 0., 0., 0., 0., 0., 0.,
        ];
        let hidden_row = [
            0., 2000., 0., 0., 1.0, 1.0, 0., 50., 20., 0., 0., 0., 10., 0., 20., 0., 10., 0., 20., 0.,
        ];
        batch[HEADER..HEADER + 20].copy_from_slice(&path_row);
        batch[HEADER + STRIDE..HEADER + STRIDE + 20].copy_from_slice(&hidden_row);
        batch[HEADER + STRIDE * 2..].copy_from_slice(&[0., 0., 100., 0., 100., 100.]);
        assert!(crate::batch::plan(&mut batch));
        assert_eq!(batch[HEADER + 20], 1.);
        assert!((batch[HEADER + 21] - 50.).abs() < 1e-4);
        assert!((batch[HEADER + 22] - 0.).abs() < 1e-4);
        assert!((batch[HEADER + 23] - 0.8).abs() < 1e-4);
        assert_eq!(batch[HEADER + 24], 1.);

        assert_eq!(batch[HEADER + STRIDE + 20], 0.);
        assert_eq!(batch[HEADER + STRIDE + 24], 0.);
        assert_eq!(batch[HEADER + STRIDE + 25], -1.);
    }

    #[test]
    fn item_sample_returns_styled_primitive_and_rejects_malformed_v5_buffers() {
        let item = Item {
            start_ms: 1000.,
            font_size: 42.,
            color: 0xff8800,
            text_size: [100., 42.],
            motion: Advanced {
                layer: Layer { segment: 2, order: 5 },
                text: "弹幕艺术".into(),
                family: Some("SimSun".into()),
                trajectory: Trajectory::Line {
                    from: [Coordinate::Absolute(10.), Coordinate::Absolute(20.)],
                    to: [Coordinate::Absolute(110.), Coordinate::Absolute(20.)],
                },
                alpha: (1.0, 0.5),
                duration: 2.,
                travel: 1.,
                delay: 0.,
                ease_in: true,
                outline: true,
                rotation: 90.,
                horizontal_scale: -0.5,
            },
        };
        assert_eq!(item.next_change_ms(500.), Some(1000.));
        assert_eq!(item.next_change_ms(1500.), Some(3000.));
        assert_eq!(item.next_change_ms(3000.), None);
        let primitive = item.sample(1500., [1280., 720.], 0.8).unwrap();
        assert!((primitive.x - 35.).abs() < 1e-4);
        assert!((primitive.y - 20.).abs() < 1e-4);
        assert!((primitive.alpha - 0.7).abs() < 1e-4);
        assert_eq!(primitive.rotate_z, 90.);
        assert_eq!(primitive.horizontal_scale, -0.5);
        assert_eq!(primitive.font_size, 42.);
        assert_eq!(primitive.color, 0xff8800);
        assert!(primitive.outline);
        assert_eq!(primitive.text, "弹幕艺术");
        assert_eq!(primitive.layer, Layer { segment: 2, order: 5 });
        assert!(primitive.animating);

        assert!(!crate::batch::plan(&mut [VERSION, 0., 100., 100., 1.]));
        assert!(!crate::batch::plan(&mut [VERSION, -1., 100., 100., 1., 0.]));
        assert!(!crate::batch::plan(&mut [VERSION, 0., 0., 100., 1., 0.]));
        assert!(!crate::batch::plan(&mut [VERSION, 0., 100., 100., 1.5, 0.]));
        assert!(!crate::batch::plan(&mut [VERSION, 0., 100., 100., 1., 1.]));
        let mut bad_path = vec![0.; HEADER + STRIDE];
        bad_path[..HEADER].copy_from_slice(&[VERSION, 0., 100., 100., 1., 1.]);
        bad_path[HEADER..HEADER + 14]
            .copy_from_slice(&[0., 1000., 0., 0., 1., 1., 0., 10., 10., 0., 1., 1., 0., 2.]);
        assert!(!crate::batch::plan(&mut bad_path));
        bad_path[HEADER] = 1000.;
        assert!(!crate::batch::plan(&mut bad_path));
    }

    #[test]
    fn permanently_hidden_items_skip_wakeups_and_exact_ms_boundaries_do_not_drift() {
        let degenerate_scale = [
            1000., 2000., 0., 0., 1., 1., 0., 50., 20., 0., 0., 0., 10., 0., 20., 0., 10., 0., 20., 0.,
        ];
        let before_degenerate = line_batch(500., [1000., 500.], 1.0, degenerate_scale);
        assert_eq!(before_degenerate[HEADER + 20], 0.);
        assert_eq!(before_degenerate[HEADER + 25], -1.);

        let zero_alpha = [
            1000., 2000., 0., 1000., 0., 0., 0., 50., 20., 0., 1., 0., 0., 0., 0., 0., 100., 0., 0., 0.,
        ];
        let before_zero_alpha = line_batch(500., [1000., 500.], 1.0, zero_alpha);
        assert_eq!(before_zero_alpha[HEADER + 20], 0.);
        assert_eq!(before_zero_alpha[HEADER + 25], -1.);
        let during_zero_alpha = line_batch(1500., [1000., 500.], 1.0, zero_alpha);
        assert_eq!(during_zero_alpha[HEADER + 20], 0.);
        assert_eq!(during_zero_alpha[HEADER + 25], -1.);

        let fade_in = [
            1000., 2000., 0., 0., 0., 1., 0., 50., 20., 0., 1., 0., 10., 0., 20., 0., 10., 0., 20., 0.,
        ];
        let at_fade_start = line_batch(1000., [1000., 500.], 1.0, fade_in);
        assert_eq!(at_fade_start[HEADER + 20], 1.);
        assert_eq!(at_fade_start[HEADER + 23], 0.);
        assert_eq!(at_fade_start[HEADER + 24], 1.);
        assert_eq!(at_fade_start[HEADER + 25], 3000.);

        let zero_global = line_batch(1500., [1000., 500.], 0.0, fade_in);
        assert_eq!(zero_global[HEADER + 20], 0.);
        assert_eq!(zero_global[HEADER + 25], -1.);

        let exact_delay = [
            1000., 290., 29., 100., 1., 1., 0., 50., 20., 0., 1., 0., 0., 0., 0., 0., 100., 0., 0., 0.,
        ];
        let during_delay = line_batch(1010., [1000., 500.], 1.0, exact_delay);
        assert_eq!(during_delay[HEADER + 24], 0.);
        assert_eq!(during_delay[HEADER + 25], 1029.);
        let after_delay = line_batch(1029., [1000., 500.], 1.0, exact_delay);
        assert_eq!(after_delay[HEADER + 24], 1.);
        assert_eq!(after_delay[HEADER + 25], 1290.);

        let hidden_item = Item {
            start_ms: 1000.,
            font_size: 36.,
            color: 0xffffff,
            text_size: [50., 20.],
            motion: Advanced {
                layer: Layer { segment: 1, order: 0 },
                text: "x".into(),
                family: None,
                trajectory: Trajectory::Line {
                    from: [Coordinate::Absolute(0.); 2],
                    to: [Coordinate::Absolute(0.); 2],
                },
                alpha: (0., 0.),
                duration: 2.,
                travel: 0.,
                delay: 0.,
                ease_in: false,
                outline: true,
                rotation: 0.,
                horizontal_scale: 1.,
            },
        };
        assert_eq!(hidden_item.next_change_ms(500.), None);
        assert_eq!(hidden_item.sample(1500., [1000., 500.], 1.0), None);
    }
}
