//! Shared linear motion and collision rules. The bounded lane planner uses
//! native pixels and media milliseconds. GPUI chooses its own variable-height lanes.
pub use app_core::danmaku::Mode;

pub const MAX_VISIBLE: usize = 32;

#[derive(Clone, Copy)]
pub struct Viewport {
    pub width: f64,
    pub height: f64,
    pub step: f64,
    pub scroll_ms: f64,
    pub fixed_ms: f64,
    pub fixed_speed: bool,
    pub massive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub left: f64,
    pub y: f64,
    pub velocity: f64,
    pub duration_ms: u64,
}

/// Widths and durations must use consistent units, e.g. pixels and seconds.
#[derive(Debug, Clone, Copy)]
pub struct Trajectory {
    pub left: f64,
    pub velocity: f64,
    pub duration: f64,
}

impl Trajectory {
    pub fn new(
        mode: Mode,
        viewport: f64,
        width: f64,
        scroll_duration: f64,
        fixed_duration: f64,
        fixed_speed: bool,
    ) -> Self {
        let distance = viewport + width;
        let speed = if fixed_speed { viewport } else { distance } / scroll_duration;
        let (left, velocity) = match mode {
            Mode::Scroll => (viewport, -speed),
            Mode::Reverse => (-width, speed),
            _ => ((viewport - width) / 2., 0.),
        };
        let duration = if velocity == 0. {
            fixed_duration
        } else {
            distance / speed
        };
        Self { left, velocity, duration }
    }
}

/// Linear relative motion crosses the occupied span iff the range between
/// its two endpoints intersects that span. Reserve two units between labels.
#[inline]
pub fn swept_overlap(first: f64, last: f64, width: f64, other_width: f64) -> bool {
    first.max(last) > -width - 2. && first.min(last) < other_width + 2.
}

#[derive(Clone, Copy)]
struct Motion {
    start: u64,
    end: u64,
    width: f64,
    placement: Placement,
}

impl Motion {
    fn new(start: u64, mode: Mode, width: f64, stage: Viewport) -> Option<Self> {
        if !width.is_finite() || width <= 0. || width > stage.width * 2. {
            return None;
        }
        if !matches!(mode, Mode::Scroll | Mode::Reverse | Mode::Top | Mode::Bottom) {
            return None;
        }
        let Trajectory { left, velocity, duration } = Trajectory::new(
            mode,
            stage.width,
            width,
            stage.scroll_ms,
            stage.fixed_ms,
            stage.fixed_speed,
        );
        let duration_ms = duration.round() as u64;
        Some(Self {
            start,
            end: start.checked_add(duration_ms)?,
            width,
            placement: Placement { left, y: 0., velocity, duration_ms },
        })
    }

    fn x(self, at: u64) -> f64 {
        self.placement.left + (at - self.start) as f64 * self.placement.velocity
    }

    // Relative horizontal displacement is linear. Check the span at both
    // ends, including a faster trailing cue catching the leader mid-screen.
    fn overlaps(self, other: Self) -> bool {
        let start = self.start.max(other.start);
        let end = self.end.min(other.end);
        if start >= end {
            return false;
        }
        let first = self.x(start) - other.x(start);
        let last = self.x(end) - other.x(end);
        swept_overlap(first, last, self.width, other.width)
    }
}

pub struct Planner {
    stage: Viewport,
    lanes: usize,
    active: Vec<(usize, Motion)>,
    previous: u64,
}

impl Planner {
    pub fn new(stage: Viewport) -> Option<Self> {
        if ![stage.width, stage.height, stage.step]
            .into_iter()
            .all(|v| (1. ..=65536.).contains(&v))
            || ![stage.scroll_ms, stage.fixed_ms]
                .into_iter()
                .all(|v| (1000. ..=20000.).contains(&v))
        {
            return None;
        }
        let lanes = ((stage.height / stage.step).floor() as usize).min(MAX_VISIBLE);
        Some(Self {
            stage,
            lanes,
            active: Vec::with_capacity(MAX_VISIBLE),
            previous: 0,
        })
    }

    /// Supply measured cues in nondecreasing media time. A missing placement
    /// drops just this row, with no waiting list retained for later frames.
    pub fn place(&mut self, start: u64, mode: Mode, width: f64, own: bool) -> Option<Placement> {
        if start < self.previous || self.lanes == 0 {
            return None;
        }
        self.previous = start;
        self.active.retain(|(_, m)| m.end > start);
        if self.active.len() >= MAX_VISIBLE {
            return None;
        }
        let mut motion = Motion::new(start, mode, width, self.stage)?;
        let mut collisions = [0u8; MAX_VISIBLE];
        for &(lane, other) in &self.active {
            if motion.overlaps(other) {
                collisions[lane] += 1;
            }
        }
        let mut best = None;
        for row in 0..self.lanes {
            let lane = if mode == Mode::Bottom {
                self.lanes - row - 1
            } else {
                row
            };
            let count = collisions[lane];
            if best.is_none_or(|(n, _)| count < n) {
                best = Some((count, lane));
            }
            if count == 0 {
                break;
            }
        }
        let (count, lane) = best?;
        if count != 0 && !own && !(self.stage.massive && motion.placement.velocity != 0.) {
            return None;
        }
        motion.placement.y = lane as f64 * self.stage.step;
        self.active.push((lane, motion));
        Some(motion.placement)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAGE: Viewport = Viewport {
        width: 1000.,
        height: 50.,
        step: 50.,
        scroll_ms: 7000.,
        fixed_ms: 4000.,
        fixed_speed: false,
        massive: false,
    };

    #[test]
    fn uniform_durations_reject_a_late_collision_but_equal_speed_can_share() {
        for fixed_speed in [false, true] {
            let mut planner = Planner::new(Viewport { fixed_speed, ..STAGE }).unwrap();
            let a = planner.place(0, Mode::Scroll, 100., false).unwrap();
            assert_eq!(a.duration_ms, if fixed_speed { 7700 } else { 7000 });
            assert_eq!(a.left, 1000.);
            let b = planner.place(1000, Mode::Scroll, 800., false);
            assert_eq!(b.is_some(), fixed_speed);
            if let Some(b) = b {
                assert_eq!(a.velocity, b.velocity);
                assert_eq!(b.duration_ms, 12600);
            }
        }
    }

    #[test]
    fn directions_share_free_lanes_with_fixed_comments_and_reuse_expired_rows() {
        let mut planner = Planner::new(Viewport { height: 150., ..STAGE }).unwrap();
        assert_eq!(planner.place(0, Mode::Bottom, 80., false).unwrap().y, 100.);
        assert_eq!(planner.place(0, Mode::Scroll, 80., false).unwrap().y, 0.);
        let reverse = planner.place(0, Mode::Reverse, 80., false).unwrap();
        assert_eq!(reverse.y, 50.);
        assert!(reverse.velocity > 0.);
        assert!(planner.place(0, Mode::Top, 80., false).is_none());
        assert_eq!(planner.place(4000, Mode::Top, 80., false).unwrap().y, 100.);
        assert_eq!(planner.place(7000, Mode::Reverse, 80., false).unwrap().y, 0.);
    }

    #[test]
    fn foreground_identity_and_dense_mode_still_obey_admission_limits() {
        let mut planner = Planner::new(Viewport { massive: true, ..STAGE }).unwrap();
        assert!(planner.place(0, Mode::Top, 80., false).is_some());
        assert!(planner.place(0, Mode::Top, 80., false).is_none());
        assert!(planner.place(0, Mode::Top, 80., true).is_some());
        for _ in 2..MAX_VISIBLE {
            assert!(planner.place(0, Mode::Scroll, 80., false).is_some());
        }
        assert!(planner.place(0, Mode::Scroll, 80., true).is_none());
        assert!(planner.place(7000, Mode::Scroll, 80., true).is_some());
    }

    #[test]
    fn malformed_geometry_and_out_of_order_input_do_not_escape_the_viewport() {
        assert!(Planner::new(Viewport { width: f64::NAN, ..STAGE }).is_none());
        assert!(Planner::new(Viewport { step: 0., ..STAGE }).is_none());
        let mut p = Planner::new(STAGE).unwrap();
        assert!(p.place(100, Mode::Scroll, f64::INFINITY, false).is_none());
        assert!(p.place(90, Mode::Scroll, 100., false).is_none());
        assert!(p.place(u64::MAX, Mode::Reverse, 100., false).is_none());
        let mut tiny = Planner::new(Viewport { height: 49., ..STAGE }).unwrap();
        assert!(tiny.place(0, Mode::Top, 30., true).is_none());
    }
}
