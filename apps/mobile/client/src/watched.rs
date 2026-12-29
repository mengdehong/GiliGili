use std::time::{Duration, Instant};

use app_core::{
    Application, RequestError,
    accounts::Identity,
    history::{WatchedCoverage, WatchedKey, WatchedMedia, WatchedRevision, WatchedSave},
    timeline::{PlaybackPhase, PlaybackSample, TimeRange, WatchedIntervals, WatchedRanges},
};
use media_core::playback::Phase;

use crate::catalog::{Clip, Detail};

const SAVE_INTERVAL: Duration = Duration::from_secs(10);

fn storage_error(_: impl std::fmt::Display) -> RequestError {
    RequestError::Retryable("无法访问本地已看区间，请重试。".into())
}

pub fn media_for(detail: &Detail, clip: &Clip) -> Option<WatchedMedia> {
    if !detail.records_progress() || detail.video.interactive {
        return None;
    }
    let cid = clip.cid(detail).ok()?;
    Some(WatchedMedia::Part {
        bvid: detail.video.bvid.clone(),
        cid,
    })
}

pub fn load(
    app: &Application,
    identity: Identity,
    media: WatchedMedia,
) -> Result<(WatchedKey, WatchedCoverage), RequestError> {
    let key = WatchedKey { identity, media };
    let coverage = app
        .history()
        .map_err(storage_error)?
        .watched_coverage(&key)
        .map_err(storage_error)?;
    Ok((key, coverage))
}

pub fn merge(
    app: &Application,
    key: &WatchedKey,
    revision: WatchedRevision,
    intervals: &WatchedIntervals,
) -> Result<WatchedSave, RequestError> {
    app.with_history(|history| history.merge_watched_coverage(key, revision, intervals))
        .map_err(storage_error)
}

pub fn clear_all(app: &Application) -> Result<(), RequestError> {
    app.history()
        .map_err(storage_error)?
        .clear_watched_coverage()
        .map_err(storage_error)
}

struct Persisted {
    key: WatchedKey,
    revision: WatchedRevision,
    visible: WatchedIntervals,
    pending: WatchedIntervals,
    next_save: Instant,
}

impl Persisted {
    fn track(&mut self, range: TimeRange) {
        self.visible.for_each_uncovered(range, |gap| {
            self.pending.insert(gap);
        });
        self.visible.insert(range);
    }
}

pub struct PendingWrite {
    pub key: WatchedKey,
    pub revision: WatchedRevision,
    pub intervals: WatchedIntervals,
}

#[derive(Default)]
pub struct Tracker {
    media: Option<WatchedMedia>,
    session: WatchedRanges,
    pending_start: Option<f64>,
    persisted: Option<Persisted>,
    seek_revision: u64,
}

impl Tracker {
    pub fn select(&mut self, media: Option<WatchedMedia>) {
        if self.media != media {
            *self = Self {
                media,
                ..Self::default()
            };
        }
    }

    pub fn media(&self) -> Option<&WatchedMedia> {
        self.media.as_ref()
    }

    pub fn start(&mut self, position_secs: f64) {
        self.session.break_continuity();
        self.pending_start = Some(if position_secs.is_finite() && position_secs >= 0. {
            position_secs
        } else {
            0.
        });
    }

    pub fn seek_started(&mut self) {
        self.seek_revision = self.seek_revision.wrapping_add(1);
        self.pending_start = None;
        self.session.break_continuity();
    }

    pub fn break_continuity(&mut self) {
        self.pending_start = None;
        self.session.break_continuity();
    }

    pub fn bind(&mut self, key: WatchedKey, coverage: WatchedCoverage, now: Instant) -> bool {
        if self.media.as_ref() != Some(&key.media) {
            return false;
        }
        let mut persisted = Persisted {
            key,
            revision: coverage.revision,
            visible: coverage.intervals,
            pending: WatchedIntervals::default(),
            next_save: now + SAVE_INTERVAL,
        };
        for &range in self.session.ranges() {
            persisted.track(range);
        }
        self.persisted = Some(persisted);
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub fn observe(
        &mut self,
        phase: Phase,
        position_secs: f64,
        duration_secs: f64,
        rate: f64,
        external_seek_revision: u64,
        confirmed: bool,
        skip: bool,
    ) -> bool {
        if skip
            || self.media.is_none()
            || !confirmed
            || !duration_secs.is_finite()
            || duration_secs <= 0.
            || !position_secs.is_finite()
            || position_secs < 0.
        {
            self.session.break_continuity();
            return false;
        }
        let playback_phase = match phase {
            Phase::Playing => Some(PlaybackPhase::Playing),
            Phase::Paused => Some(PlaybackPhase::Paused),
            Phase::Ended => Some(PlaybackPhase::Ended),
            _ => None,
        };
        let Some(playback_phase) = playback_phase else {
            self.session.break_continuity();
            return false;
        };
        let revision = self.seek_revision.wrapping_add(external_seek_revision);
        let sample = PlaybackSample {
            position: position_secs.min(duration_secs),
            rate: if rate.is_finite() && rate > 0. {
                rate
            } else {
                1.
            },
            seek_revision: revision,
            phase: playback_phase,
        };
        if let Some(start) = self.pending_start.take()
            && playback_phase == PlaybackPhase::Playing
            && revision == 0
        {
            self.session.observe(PlaybackSample {
                position: start.min(duration_secs),
                ..sample
            });
        }
        if let Some(range) = self.session.observe(sample) {
            if let Some(persisted) = &mut self.persisted {
                persisted.track(range);
            }
            true
        } else {
            false
        }
    }

    pub fn ranges(&self) -> &[TimeRange] {
        self.persisted.as_ref().map_or_else(
            || self.session.ranges(),
            |persisted| persisted.visible.as_slice(),
        )
    }

    pub fn take_pending(&mut self, force: bool, now: Instant) -> Option<PendingWrite> {
        let persisted = self.persisted.as_mut()?;
        if persisted.pending.is_empty() || (!force && now < persisted.next_save) {
            return None;
        }
        persisted.next_save = now + SAVE_INTERVAL;
        let intervals = std::mem::take(&mut persisted.pending);
        Some(PendingWrite {
            key: WatchedKey {
                identity: persisted.key.identity,
                media: persisted.key.media.clone(),
            },
            revision: persisted.revision,
            intervals,
        })
    }

    pub fn restore_pending(&mut self, intervals: &WatchedIntervals) {
        if let Some(persisted) = &mut self.persisted {
            for &range in intervals.as_slice() {
                persisted.pending.insert(range);
            }
        }
    }

    pub fn clear(&mut self) {
        let media = self.media.take();
        *self = Self {
            media,
            ..Self::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use std::num::{NonZeroU32, NonZeroU64};

    use app_core::{
        history::{PlaybackHistory, ResumePoint, WatchedHistory},
        links::Bvid,
    };

    use super::*;

    fn part(cid: u64) -> WatchedMedia {
        WatchedMedia::Part {
            bvid: Bvid::parse("BV1mK4y1C7Bz").unwrap(),
            cid: NonZeroU64::new(cid).unwrap(),
        }
    }

    fn range(start: f64, end: f64) -> TimeRange {
        TimeRange::new(start, end).unwrap()
    }

    #[test]
    fn tracks_continuous_playback_and_leaves_seek_gaps() {
        let mut tracker = Tracker::default();
        tracker.select(Some(part(10)));
        tracker.start(0.);
        assert!(tracker.observe(Phase::Playing, 0.25, 60., 1., 0, true, false));
        assert!(tracker.observe(Phase::Playing, 0.5, 60., 1., 0, true, false));
        tracker.seek_started();
        assert!(!tracker.observe(Phase::Playing, 10., 60., 1., 0, true, false));
        assert!(tracker.observe(Phase::Playing, 10.2, 60., 1., 0, true, false));
        assert_eq!(tracker.ranges(), &[range(0., 0.5), range(10., 10.2)]);
    }

    #[test]
    fn persists_only_uncovered_gaps_and_clear_preserves_resume_point() {
        let dir = tempfile::tempdir().unwrap();
        let store =
            storage::history::HistoryStore::open(dir.path().join("history.sqlite3")).unwrap();
        let bvid = Bvid::parse("BV1mK4y1C7Bz").unwrap();
        let cid = NonZeroU64::new(42).unwrap();
        let point = ResumePoint {
            cid,
            part: NonZeroU32::MIN,
            position: Duration::from_secs(25),
        };
        store.save_resume(&bvid, point).unwrap();

        let media = WatchedMedia::Part {
            bvid: bvid.clone(),
            cid,
        };
        let key = WatchedKey {
            identity: Identity::Guest,
            media: media.clone(),
        };
        let now = Instant::now();
        let mut tracker = Tracker::default();
        tracker.select(Some(media.clone()));
        let coverage = store.watched_coverage(&key).unwrap();
        assert!(tracker.bind(
            WatchedKey {
                identity: Identity::Guest,
                media: media.clone(),
            },
            coverage,
            now
        ));
        tracker.observe(Phase::Playing, 1., 100., 1., 0, true, false);
        tracker.observe(Phase::Playing, 1.3, 100., 1., 0, true, false);
        let write = tracker.take_pending(true, now).unwrap();
        assert_eq!(
            store
                .merge_watched_coverage(&write.key, write.revision, &write.intervals)
                .unwrap(),
            WatchedSave::Saved
        );
        assert_eq!(
            store.watched_coverage(&key).unwrap().intervals.as_slice(),
            &[range(1., 1.3)]
        );
        assert_eq!(
            store
                .resume(Identity::Guest, &bvid)
                .unwrap()
                .map(|(_, p)| p),
            Some(point)
        );

        store.clear_watched_coverage().unwrap();
        tracker.clear();
        assert!(tracker.ranges().is_empty());
        assert!(store.watched_coverage(&key).unwrap().intervals.is_empty());
        assert_eq!(
            store
                .resume(Identity::Guest, &bvid)
                .unwrap()
                .map(|(_, p)| p),
            Some(point)
        );
    }
}
