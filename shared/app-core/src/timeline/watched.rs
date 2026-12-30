const MAX_SAMPLE_GAP_SECONDS: f64 = 0.75;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeRange {
    start: f64,
    end: f64,
}

impl TimeRange {
    pub fn new(start: f64, end: f64) -> Option<Self> {
        (start.is_finite() && end.is_finite() && start >= 0. && start < end)
            .then_some(Self { start, end })
    }

    pub fn start(self) -> f64 {
        self.start
    }

    pub fn end(self) -> f64 {
        self.end
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PlaybackPhase {
    Playing,
    Paused,
    Ended,
}

#[derive(Clone, Copy)]
pub struct PlaybackSample {
    pub position: f64,
    pub rate: f64,
    pub seek_revision: u64,
    pub phase: PlaybackPhase,
}

#[derive(Default)]
pub struct WatchedRanges {
    ranges: WatchedIntervals,
    anchor: Option<PlaybackSample>,
}

impl WatchedRanges {
    pub fn ranges(&self) -> &[TimeRange] {
        self.ranges.as_slice()
    }

    pub fn break_continuity(&mut self) {
        self.anchor = None;
    }

    pub fn observe(&mut self, sample: PlaybackSample) -> Option<TimeRange> {
        let previous = self.anchor.take();
        if !sample.position.is_finite()
            || sample.position < 0.
            || !sample.rate.is_finite()
            || sample.rate <= 0.
        {
            return None;
        }
        if sample.phase != PlaybackPhase::Ended {
            self.anchor = Some(sample);
        }
        let previous = previous?;
        let gap = sample.position - previous.position;
        let rate = previous.rate.max(sample.rate);
        if sample.seek_revision == previous.seek_revision
            && (previous.phase == PlaybackPhase::Playing || sample.phase == PlaybackPhase::Playing)
            && gap > 0.
            && gap <= MAX_SAMPLE_GAP_SECONDS * rate
        {
            let range = TimeRange::new(previous.position, sample.position)?;
            self.ranges.insert(range);
            Some(range)
        } else {
            None
        }
    }
}

#[derive(Default)]
pub struct WatchedIntervals(Vec<TimeRange>);

impl WatchedIntervals {
    pub fn as_slice(&self) -> &[TimeRange] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn for_each_uncovered(&self, range: TimeRange, mut visit: impl FnMut(TimeRange)) {
        let first = self.0.partition_point(|saved| saved.end <= range.start);
        let mut start = range.start;
        for saved in self.0[first..].iter().take_while(|saved| saved.start < range.end) {
            if let Some(gap) = TimeRange::new(start, saved.start) {
                visit(gap);
            }
            start = saved.end;
        }
        if let Some(gap) = TimeRange::new(start, range.end) {
            visit(gap);
        }
    }

    pub fn insert(&mut self, mut range: TimeRange) -> bool {
        let first = self.0.partition_point(|saved| saved.end < range.start);
        let after = self.0.partition_point(|saved| saved.start <= range.end);
        if first == after {
            self.0.insert(first, range);
        } else {
            let earliest = self.0[first];
            if after == first + 1 && earliest.start <= range.start && earliest.end >= range.end {
                return false;
            }
            range.start = range.start.min(earliest.start);
            range.end = range.end.max(self.0[after - 1].end);
            self.0[first] = range;
            self.0.drain(first + 1..after);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{PlaybackPhase, PlaybackSample, TimeRange, WatchedRanges};

    fn sample(position: f64, seek_revision: u64) -> PlaybackSample {
        PlaybackSample {
            position,
            rate: 1.,
            seek_revision,
            phase: PlaybackPhase::Playing,
        }
    }

    fn range(start: f64, end: f64) -> TimeRange {
        TimeRange { start, end }
    }

    #[test]
    fn half_second_updates_with_jitter_keep_playback_continuous() {
        for rate in [0.5, 1., 2.] {
            let mut watched = WatchedRanges::default();
            for elapsed_ms in [0, 500, 1001, 1504, 2020, 2520, 3100] {
                let position = f64::from(elapsed_ms) / 1000. * rate;
                watched.observe(PlaybackSample { rate, ..sample(position, 0) });
            }
            assert_eq!(watched.ranges(), &[range(0., 3.1 * rate)]);
        }
    }

    #[test]
    fn preserves_a_small_forward_seek_gap_until_it_is_played() {
        let mut watched = WatchedRanges::default();
        watched.observe(sample(20., 0));
        assert!(watched.ranges().is_empty());
        watched.observe(sample(20.1, 0));
        watched.observe(sample(20.15, 1));
        watched.observe(sample(20.3, 1));
        assert_eq!(watched.ranges(), &[range(20., 20.1), range(20.15, 20.3)]);

        watched.observe(sample(20.05, 2));
        watched.observe(sample(20.2, 2));
        assert_eq!(watched.ranges(), &[range(20., 20.3)]);
    }

    #[test]
    fn restarting_or_replaying_seeds_a_new_interval() {
        let mut watched = WatchedRanges::default();
        watched.observe(sample(3., 0));
        watched.observe(sample(3.1, 0));
        watched.break_continuity();
        watched.observe(sample(3.15, 0));
        watched.observe(sample(3.2, 0));
        watched.observe(sample(0., 0));
        watched.observe(sample(0.2, 0));
        assert_eq!(watched.ranges(), &[range(0., 0.2), range(3., 3.1), range(3.15, 3.2)]);
    }

    #[test]
    fn pause_and_buffering_break_continuity_at_the_same_position() {
        let mut watched = WatchedRanges::default();
        watched.observe(sample(1., 0));
        watched.observe(sample(1.1, 0));

        watched.break_continuity();
        watched.observe(sample(1.2, 0));
        watched.observe(sample(1.3, 0));
        watched.break_continuity();
        watched.observe(sample(1.3, 0));
        watched.observe(sample(1.4, 0));
        assert_eq!(watched.ranges(), &[range(1., 1.1), range(1.2, 1.4)]);
    }

    #[test]
    fn uses_playback_rate_to_detect_large_gaps() {
        let mut watched = WatchedRanges::default();
        let fast = |position| PlaybackSample { rate: 2., ..sample(position, 0) };
        let slow = |position| PlaybackSample { rate: 0.25, ..sample(position, 0) };

        watched.observe(sample(1., 0));
        watched.observe(fast(1.8));
        watched.break_continuity();
        watched.observe(slow(2.));
        watched.observe(slow(2.4));
        watched.observe(slow(2.5));
        assert_eq!(watched.ranges(), &[range(1., 1.8), range(2.4, 2.5)]);
    }

    #[test]
    fn includes_the_continuous_end_but_not_a_seek_to_the_end() {
        let mut watched = WatchedRanges::default();
        let ended = |position, revision| PlaybackSample {
            phase: PlaybackPhase::Ended,
            ..sample(position, revision)
        };

        watched.observe(sample(8., 0));
        watched.observe(sample(8.1, 0));
        watched.observe(ended(8.2, 1));
        assert_eq!(watched.ranges(), &[range(8., 8.1)]);

        watched.observe(sample(8.15, 2));
        watched.observe(ended(8.2, 2));
        watched.observe(ended(8.3, 2));
        assert_eq!(watched.ranges(), &[range(8., 8.1), range(8.15, 8.2)]);
    }
}
