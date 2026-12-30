//! Native renderers borrow a short-lived, immutable coverage snapshot by ID.
//! The registry cannot keep a player or a segment alive. A late worker gets
//! either the exact snapshot it requested or no result, never a reused slot.
#![cfg_attr(not(test), deny(clippy::indexing_slicing))]

use app_core::danmaku::mask::Segment;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

const HEADER: usize = 6;
const ORIENTED: usize = HEADER + 4;
const STRIDE: usize = 32;
const SAMPLE_MS: u64 = 40;
const BRIDGE_GAP_MS: u64 = 80;
const MAX_KEY: u64 = (1 << 53) - 1;

static NEXT: AtomicU64 = AtomicU64::new(1);
static WINDOWS: Mutex<BTreeMap<u64, Weak<Window>>> = Mutex::new(BTreeMap::new());

#[derive(Clone, Copy)]
struct Crop {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    matrix: [f64; 4],
}

impl Crop {
    fn read(batch: &[f64]) -> Option<Self> {
        let &[version, _, x, y, width, height, ..] = batch else {
            return None;
        };
        let matrix = if version == 4. {
            let &[_, _, _, _, _, _, a, b, c, d, ..] = batch else {
                return None;
            };
            if ![a, b, c, d].iter().all(|v| matches!(v, -1. | 0. | 1.))
                || a * a + b * b != 1.
                || c * c + d * d != 1.
                || a * c + b * d != 0.
            {
                return None;
            }
            [a, b, c, d]
        } else {
            [1., 0., 0., 1.]
        };
        let valid = |start: f64, span: f64| start >= 0. && span > 0. && start + span <= 1. + 1e-9;
        (valid(x, width) && valid(y, height)).then_some(Self { x, y, width, height, matrix })
    }

    fn picture_rect(self, [left, top, right, bottom]: [f64; 4]) -> [f32; 4] {
        let x = |u: f64| self.x + u.clamp(0., 1.) * self.width;
        let y = |v: f64| self.y + v.clamp(0., 1.) * self.height;
        let (l, t, r, bottom) = (x(left), y(top), x(right), y(bottom));
        if self.matrix == [1., 0., 0., 1.] {
            return [l as f32, t as f32, r as f32, bottom as f32];
        }
        // The inverse of an orthogonal matrix is its transpose. Every
        // supported transform preserves axis alignment of the ink bounds.
        let [a, b, c, d] = self.matrix;
        let source = |x: f64, y: f64| {
            (
                (a * (x - 0.5) + b * (y - 0.5) + 0.5) as f32,
                (c * (x - 0.5) + d * (y - 0.5) + 0.5) as f32,
            )
        };
        let (x0, y0) = source(l, t);
        let (x1, y1) = source(r, bottom);
        [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]
    }
}

pub struct Window {
    key: u64,
    segments: [Option<Arc<Segment>>; 2],
}

impl Window {
    pub fn new(segments: [Option<Arc<Segment>>; 2]) -> Option<Arc<Self>> {
        if segments.iter().all(Option::is_none) {
            return None;
        }
        // Must round trip through an IEEE-754 number at the UI boundary.
        let key = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n <= MAX_KEY).then_some(n + 1))
            .ok()?;
        let snapshot = Arc::new(Self { key, segments });
        WINDOWS.lock().ok()?.insert(key, Arc::downgrade(&snapshot));
        Some(snapshot)
    }

    pub fn key(&self) -> u64 {
        self.key
    }

    pub fn segments(&self) -> &[Option<Arc<Segment>>; 2] {
        &self.segments
    }

    // Sweep the ink across the sample instead of testing just its starting
    // pixel. Never read from a neighboring segment past its declared end.
    fn hidden(&self, row: &mut [f64; STRIDE], crop: Crop) -> bool {
        let [start, end, left, speed, width, top, bottom, ..] = *row;
        if !(0. ..=9e12).contains(&start)
            || !(1. ..=60_000.).contains(&(end - start))
            || ![left, speed, width, top, bottom].into_iter().all(f64::is_finite)
            || width <= 0.
            || top >= bottom
        {
            return false;
        }
        let (start, end) = (start as u64, end as u64);
        let mut edges = 0;
        let mut at = start;
        while at < end {
            let until = (at + SAMPLE_MS).min(end);
            let mid = Duration::from_millis(at + (until - at) / 2);
            let mask = self.segments.iter().flatten().find_map(|s| s.at(mid));
            let x = |t| left + speed * (t - start) as f64;
            if mask.is_some_and(|mask| {
                let (a, b) = (x(at), x(until));
                mask.overlaps(crop.picture_rect([a.min(b), top, a.max(b) + width, bottom]))
            }) {
                let previous_end = row.get(edges).copied().unwrap_or(0.) as u64;
                if edges == 0 || (edges + 2 < STRIDE && at > previous_end.saturating_add(BRIDGE_GAP_MS))
                {
                    if let Some(slot) = row.get_mut(edges + 1) {
                        *slot = at as f64;
                    }
                    edges += 2;
                }
                if let Some(slot) = row.get_mut(edges) {
                    *slot = until as f64;
                }
            }
            at = until;
        }
        if let Some(slot) = row.first_mut() {
            *slot = edges as f64;
        }
        true
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        if let Ok(mut windows) = WINDOWS.lock() {
            windows.remove(&self.key);
        }
    }
}

pub(super) fn valid_size(n: usize) -> bool {
    [HEADER, ORIENTED]
        .into_iter()
        .any(|h| (h..=h + STRIDE * 800).contains(&n) && (n - h).is_multiple_of(STRIDE))
}

/// V3 header [3, window key, x, y, width, height] describes the visible
/// rectangle within the full picture. V4 adds the four entries of
/// Picture::matrix after the crop. Each 32-double row starts with absolute
/// [startMs, endMs, left, velocityPerMs, width, top, bottom]. Geometry is
/// normalized to the visible area. Output [n, t1, t2, ...] gives n ordered
/// edges in media ms. Hidden on [t1,t2), [t3,t4), ... . No tick crosses FFI.
pub(super) fn plan(values: &mut [f64]) -> bool {
    let header = match values.first() {
        Some(3.) => HEADER,
        Some(4.) => ORIENTED,
        _ => return false,
    };
    let Some(&key_raw) = values.get(1) else {
        return false;
    };
    if !valid_size(values.len()) || values.len() % STRIDE != header || key_raw.fract() != 0. {
        return false;
    }
    let Some(crop) = Crop::read(values) else {
        return false;
    };
    let snapshot = WINDOWS
        .lock()
        .ok()
        .and_then(|windows| windows.get(&(key_raw as u64)).and_then(Weak::upgrade));
    let Some(snapshot) = snapshot else {
        return false;
    };
    let Some(rows) = values.get_mut(header..) else {
        return false;
    };
    rows.as_chunks_mut::<STRIDE>()
        .0
        .iter_mut()
        .all(|row| snapshot.hidden(row, crop))
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::danmaku::mask::{Coverage, Frame};

    fn frame(position: u64, occupied: bool) -> Frame {
        // Vertical band [0.375, 0.625), top half only.
        let mut rows = [0; Coverage::HEIGHT];
        if occupied {
            rows[..32].fill(((1u128 << 24) - 1) << 36);
        }
        Frame { position, coverage: Coverage::from_rows(rows) }
    }

    fn window(frames: Vec<Frame>, end: u64) -> Arc<Window> {
        Window::new([Some(Arc::new(Segment::new(frames, end))), None]).unwrap()
    }

    fn run(mask: &Window, start: f64, speed: f64, y: f64) -> Vec<f64> {
        run_crop(mask, [0., 0., 1., 1.], start, speed, y)
    }

    fn run_crop(mask: &Window, crop: [f64; 4], start: f64, speed: f64, y: f64) -> Vec<f64> {
        let mut batch = [0.; HEADER + STRIDE];
        batch[..2].copy_from_slice(&[3., mask.key() as f64]);
        batch[2..HEADER].copy_from_slice(&crop);
        batch[HEADER..HEADER + 7].copy_from_slice(&[0., 2000., start, speed, 0.125, y, y + 0.1]);
        assert!(crate::batch::plan(&mut batch));
        batch[HEADER + 1..HEADER + 1 + batch[HEADER] as usize].to_vec()
    }

    #[test]
    fn turned_picture_and_subject_coverage_agree_for_both_mirror_states() {
        use media_core::playback::Picture;
        let mask = window(vec![frame(0, true)], 2000);
        let hidden = |picture: Picture, left, top| {
            let mut batch = [0.; ORIENTED + STRIDE];
            batch[..HEADER].copy_from_slice(&[4., mask.key() as f64, 0., 0., 1., 1.]);
            batch[HEADER..ORIENTED].copy_from_slice(&picture.matrix().map(f64::from));
            batch[ORIENTED..ORIENTED + 7].copy_from_slice(&[0., 2000., left, 0., 0.08, top, top + 0.08]);
            assert!(crate::batch::plan(&mut batch));
            batch[ORIENTED] != 0.
        };
        let mut picture = Picture::default();
        for (left, top) in [(0.46, 0.16), (0.76, 0.46), (0.46, 0.76), (0.16, 0.46)] {
            assert!(hidden(picture, left, top));
            assert!(!hidden(picture, 0.92 - left, 0.92 - top));
            picture.toggle_mirror();
            assert!(hidden(picture, 0.92 - left, top));
            assert!(!hidden(picture, left, 0.92 - top));
            picture.toggle_mirror();
            picture.rotate_clockwise();
        }
        let key = mask.key() as f64;
        assert!(!crate::batch::plan(&mut [4., key, 0., 0., 1., 1.]));
        assert!(!crate::batch::plan(&mut [4., key, 0., 0., 1., 1., 1., 0., 1., 0.]));
        assert!(!crate::batch::plan(&mut [4., key, 0., 0., 1., 1., 0.4, 0., 0., 1.]));
    }

    #[test]
    fn crossing_and_reverse_have_same_hidden_span_below_subject_stays_visible() {
        let mask = window(vec![frame(0, true)], 2000);
        let edges = run(&mask, 0., 0.0005, 0.2);
        assert_eq!(edges, [480., 1280.]);
        assert_eq!(run(&mask, 0.875, -0.0005, 0.2), edges);
        assert!(run(&mask, 0., 0.0005, 0.7).is_empty());
    }

    #[test]
    fn cropped_coordinates_use_only_visible_ink_and_reject_invalid_viewports() {
        let mask = window(vec![frame(0, true)], 2000);
        let center = [0.375, 0., 0.25, 1.];
        assert!(run(&mask, 0., 0., 0.1).is_empty());
        assert_eq!(run_crop(&mask, center, 0., 0., 0.1), [0., 2000.]);
        assert!(run_crop(&mask, center, -0.2, 0., 0.1).is_empty());
        assert!(run_crop(&mask, [0., 0.5, 1., 0.5], 0.5, 0., 0.1).is_empty());
        assert!(!crate::batch::plan(&mut [3., mask.key() as f64, 0., 0., 0., 1.]));
        assert!(!crate::batch::plan(&mut [3., mask.key() as f64, 0., 0.2, 1., 0.9]));
        assert!(!crate::batch::plan(&mut [3., mask.key() as f64, f64::NAN, 0., 1., 1.]));
    }

    #[test]
    fn fixed_comment_bridges_one_gap_and_ends_at_coverage_boundary() {
        let mask = window(
            vec![
                frame(200, true),
                frame(600, false),
                frame(680, true),
                frame(1120, false),
                frame(1400, true),
            ],
            1680,
        );
        assert_eq!(run(&mask, 0.5, 0., 0.1), [200., 1120., 1400., 1680.]);
    }

    #[test]
    fn advancing_segments_keeps_readers_independent_and_retires_old_handle() {
        let first = Arc::new(Segment::new(vec![frame(0, true)], 480));
        let next = Arc::new(Segment::new(vec![frame(480, true)], 1000));
        let old = Window::new([Some(first), Some(next.clone())]).unwrap();
        let reader = old.clone();
        let key = old.key();
        let newer = Window::new([Some(next), None]).unwrap();
        drop(old);
        assert_eq!(run(&reader, 0.5, 0., 0.2), [0., 1000.]);
        drop(reader);
        assert!(!crate::batch::plan(&mut [3., key as f64, 0., 0., 1., 1.]));
        assert_eq!(run(&newer, 0.5, 0., 0.2), [480., 1000.]);
    }
}
