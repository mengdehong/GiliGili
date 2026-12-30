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

    pub fn seed(
        &mut self,
        lane: usize,
        start: u64,
        end: u64,
        width: f64,
        left: f64,
        velocity: f64,
    ) -> bool {
        if lane >= self.lanes
            || end <= start
            || self.active.len() >= MAX_VISIBLE
            || !width.is_finite()
            || width <= 0.
            || width > self.stage.width * 2.
            || !left.is_finite()
            || !velocity.is_finite()
        {
            return false;
        }
        let duration_ms = end - start;
        let placement = Placement {
            left,
            y: lane as f64 * self.stage.step,
            velocity,
            duration_ms,
        };
        self.active.push((lane, Motion { start, end, width, placement }));
        true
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

    #[test]
    fn seeded_active_lanes_prevent_incremental_overlap_and_reuse_expired_lanes() {
        let mut p = Planner::new(Viewport { height: 100., ..STAGE }).unwrap();
        let first = p.place(1000, Mode::Scroll, 120., false).unwrap();
        assert_eq!(first.y, 0.);

        let mut incremental = Planner::new(Viewport { height: 100., ..STAGE }).unwrap();
        assert!(incremental.seed(0, 1000, 1000 + first.duration_ms, 120., first.left, first.velocity,));
        let second = incremental.place(1200, Mode::Scroll, 120., false).unwrap();
        assert_eq!(second.y, 50.);

        let third = incremental
            .place(1000 + first.duration_ms, Mode::Scroll, 120., false)
            .unwrap();
        assert_eq!(third.y, 0.);
    }

    mod property_tests {
        use super::*;
        use proptest::prelude::*;

        #[derive(Clone, Copy, Debug)]
        struct StageSpec {
            width: f64,
            height: f64,
            step: f64,
            scroll_ms: f64,
            fixed_ms: f64,
            fixed_speed: bool,
            massive: bool,
        }

        impl From<StageSpec> for Viewport {
            fn from(spec: StageSpec) -> Self {
                Self {
                    width: spec.width,
                    height: spec.height,
                    step: spec.step,
                    scroll_ms: spec.scroll_ms,
                    fixed_ms: spec.fixed_ms,
                    fixed_speed: spec.fixed_speed,
                    massive: spec.massive,
                }
            }
        }

        fn arb_viewport() -> impl Strategy<Value = StageSpec> {
            (
                100.0f64..=4000.0,
                20.0f64..=2000.0,
                10.0f64..=200.0,
                1000.0f64..=20000.0,
                1000.0f64..=20000.0,
                any::<bool>(),
                any::<bool>(),
            )
                .prop_map(
                    |(width, height, step, scroll_ms, fixed_ms, fixed_speed, massive)| StageSpec {
                        width,
                        height,
                        step,
                        scroll_ms,
                        fixed_ms,
                        fixed_speed,
                        massive,
                    },
                )
        }

        fn arb_mode() -> impl Strategy<Value = Mode> {
            prop_oneof![
                Just(Mode::Scroll),
                Just(Mode::Reverse),
                Just(Mode::Top),
                Just(Mode::Bottom),
                Just(Mode::Advanced),
                Just(Mode::Other(7)),
            ]
        }

        fn arb_width() -> impl Strategy<Value = f64> {
            prop_oneof![
                8 => 1.0f64..=1200.0,
                1 => Just(0.0),
                1 => Just(-10.0),
                1 => Just(f64::NAN),
                1 => Just(f64::INFINITY),
                1 => Just(1e6),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 96,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn planner_obeys_bounds_visibility_cap_and_no_nan(
                spec in arb_viewport(),
                cues in prop::collection::vec((0u64..=2500, arb_mode(), arb_width(), any::<bool>()), 0..=64),
                tail_max_start in any::<bool>(),
            ) {
                let stage = Viewport::from(spec);
                let mut planner = Planner::new(stage).unwrap();
                let mut accepted: Vec<(u64, u64, f64, Placement)> = Vec::new();
                let mut now = 0u64;

                for (dt, mode, width, own) in cues {
                    now = now.saturating_add(dt);
                    let Some(p) = planner.place(now, mode, width, own) else {
                        continue;
                    };
                    prop_assert!(p.left.is_finite());
                    prop_assert!(p.y.is_finite());
                    prop_assert!(p.velocity.is_finite());
                    prop_assert!(p.y >= 0.0);
                    prop_assert!(p.y + stage.step <= stage.height + 1e-9);
                    prop_assert!(p.duration_ms > 0);
                    let end = now.checked_add(p.duration_ms);
                    prop_assert!(end.is_some());
                    match mode {
                        Mode::Scroll => prop_assert!(p.velocity < 0.0),
                        Mode::Reverse => prop_assert!(p.velocity > 0.0),
                        Mode::Top | Mode::Bottom => prop_assert_eq!(p.velocity, 0.0),
                        _ => prop_assert!(false),
                    }
                    accepted.push((now, end.unwrap(), width, p));
                    let active_count = accepted
                        .iter()
                        .filter(|&&(s, e, _, _)| s <= now && e > now)
                        .count();
                    prop_assert!(active_count <= MAX_VISIBLE);
                }

                if tail_max_start {
                    prop_assert!(planner.place(u64::MAX, Mode::Scroll, 50.0, false).is_none());
                }
            }

            #[test]
            fn planner_prevents_horizontal_collisions_when_not_massive_or_own(
                spec in arb_viewport(),
                cues in prop::collection::vec(
                    (
                        0u64..=2000,
                        prop_oneof![
                            Just(Mode::Scroll),
                            Just(Mode::Reverse),
                            Just(Mode::Top),
                            Just(Mode::Bottom),
                        ],
                        10.0f64..=800.0,
                    ),
                    0..=56,
                ),
            ) {
                let stage = Viewport { massive: false, ..Viewport::from(spec) };
                let mut planner = Planner::new(stage).unwrap();
                let mut accepted: Vec<(u64, u64, f64, Placement)> = Vec::new();
                let mut now = 0u64;

                for (dt, mode, width) in cues {
                    now = now.saturating_add(dt);
                    let Some(p) = planner.place(now, mode, width, false) else {
                        continue;
                    };
                    let end = now + p.duration_ms;
                    for &(prev_s, prev_e, prev_w, prev_p) in &accepted {
                        if (prev_p.y - p.y).abs() > 1e-9 {
                            continue;
                        }
                        let overlap_start = now.max(prev_s);
                        let overlap_end = end.min(prev_e);
                        if overlap_start >= overlap_end {
                            continue;
                        }
                        let mid = 0.5 * (overlap_start as f64 + overlap_end as f64);
                        for t in [overlap_start as f64, mid, overlap_end as f64] {
                            let x1 = prev_p.left + (t - prev_s as f64) * prev_p.velocity;
                            let x2 = p.left + (t - now as f64) * p.velocity;
                            let separated =
                                x1 + prev_w + 2.0 <= x2 + 1e-6 || x2 + width + 2.0 <= x1 + 1e-6;
                            prop_assert!(separated);
                        }
                    }
                    accepted.push((now, end, width, p));
                }
            }

            #[test]
            fn swept_overlap_obeys_endpoint_and_observer_symmetries(
                first in -1e5f64..=1e5,
                last in -1e5f64..=1e5,
                w1 in 0.1f64..=1e4,
                w2 in 0.1f64..=1e4,
            ) {
                let forward = swept_overlap(first, last, w1, w2);
                prop_assert_eq!(forward, swept_overlap(last, first, w1, w2));
                prop_assert_eq!(forward, swept_overlap(-first, -last, w2, w1));
            }

            #[test]
            fn trajectory_scales_linearly_with_space_and_preserves_duration(
                mode in prop_oneof![
                    Just(Mode::Scroll),
                    Just(Mode::Reverse),
                    Just(Mode::Top),
                    Just(Mode::Bottom),
                ],
                viewport in 50.0f64..=4000.0,
                width in 1.0f64..=2000.0,
                scroll_ms in 1000.0f64..=20000.0,
                fixed_ms in 1000.0f64..=20000.0,
                fixed_speed in any::<bool>(),
                k in 0.25f64..=4.0,
            ) {
                let base = Trajectory::new(mode, viewport, width, scroll_ms, fixed_ms, fixed_speed);
                let scaled = Trajectory::new(
                    mode,
                    viewport * k,
                    width * k,
                    scroll_ms,
                    fixed_ms,
                    fixed_speed,
                );
                prop_assert!((scaled.left - base.left * k).abs() <= 1e-6 * (1.0 + scaled.left.abs()));
                prop_assert!(
                    (scaled.velocity - base.velocity * k).abs()
                        <= 1e-9 * (1.0 + scaled.velocity.abs())
                );
                prop_assert!(
                    (scaled.duration - base.duration).abs() <= 1e-9 * (1.0 + scaled.duration.abs())
                );
            }
        }
    }
}
