use std::{path::Path, sync::Arc};

use ui_core::time::Instant;

use app_core::{
    accounts::Purpose,
    history::{
        LocalFileVersion, WatchedCoverage, WatchedKey, WatchedMedia, WatchedRevision, WatchedSave,
    },
    timeline::{PlaybackPhase, PlaybackSample, TimeRange, WatchedIntervals, WatchedRanges},
};
use gpui_kit::{App, Context};
use media_core::playback::{Phase, Start, Status};

use ui_core::{
    accounts::AccountChanges,
    incognito::Incognito,
    services::{LocalHistory, WatchedCleared, local_data},
};

use super::{DetailView, PlaybackSession, SAVE_INTERVAL};

#[derive(PartialEq, Eq)]
pub(super) enum PlaybackItem {
    UnversionedFile,
    Versioned(WatchedMedia),
}

impl PlaybackItem {
    pub(super) fn file(path: &Path) -> Self {
        let version = (|| {
            let metadata = std::fs::metadata(path).ok()?;
            Some(LocalFileVersion {
                path: path.to_str()?.to_owned(),
                byte_len: metadata.len(),
                modified: metadata.modified().ok()?,
            })
        })();
        version.map_or(Self::UnversionedFile, |file| Self::Versioned(WatchedMedia::File(file)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Scope {
    private: bool,
    account: u64,
    clear: u64,
}

impl Scope {
    fn read(private_playback: bool, cx: &App) -> Self {
        Self {
            private: private_playback || cx.global::<Incognito>().is_enabled(),
            account: AccountChanges::revision(cx, Purpose::History),
            clear: WatchedCleared::revision(cx),
        }
    }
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

struct PendingWatchedWrite {
    key: WatchedKey,
    revision: WatchedRevision,
    intervals: WatchedIntervals,
}

#[derive(Default)]
pub(super) struct WatchedPlayback {
    item: Option<PlaybackItem>,
    scope: Option<Scope>,
    session: WatchedRanges,
    pending_start: Option<f64>,
    retry_at: Option<Instant>,
    persisted: Option<Persisted>,
}

impl WatchedPlayback {
    pub(super) fn select(&mut self, item: PlaybackItem) {
        if self.item.as_ref() != Some(&item) {
            *self = Self { item: Some(item), ..Self::default() };
        }
    }

    pub(super) fn break_continuity(&mut self) {
        self.pending_start = None;
        self.session.break_continuity();
    }

    pub(super) fn start(&mut self, start: Start) {
        self.session.break_continuity();
        self.pending_start = Some(start.position.map_or(0., |time| time.as_secs_f64()));
    }

    fn invalidate(&mut self) {
        self.scope = None;
        self.session = WatchedRanges::default();
        self.pending_start = None;
        self.retry_at = None;
        self.persisted = None;
    }

    fn context_changed(&mut self, scope: Scope) -> bool {
        if self.scope.is_some_and(|previous| previous != scope) {
            self.invalidate();
            true
        } else {
            false
        }
    }

    fn bind(
        &mut self,
        scope: Scope,
        now: Instant,
        load: impl FnOnce(WatchedMedia) -> Result<(WatchedKey, WatchedCoverage), String>,
    ) -> Result<(), String> {
        self.context_changed(scope);
        self.scope = Some(scope);
        if !scope.private
            && self.persisted.is_none()
            && self.retry_at.is_none_or(|retry_at| now >= retry_at)
            && let Some(PlaybackItem::Versioned(media)) = &self.item
        {
            let next_save = self.retry_at.unwrap_or(now + SAVE_INTERVAL);
            self.retry_at = Some(now + SAVE_INTERVAL);
            let (key, coverage) = load(media.clone())?;
            self.retry_at = None;
            let mut persisted = Persisted {
                key,
                revision: coverage.revision,
                visible: coverage.intervals,
                pending: WatchedIntervals::default(),
                next_save,
            };
            for &range in self.session.ranges() {
                persisted.track(range);
            }
            self.persisted = Some(persisted);
        }
        Ok(())
    }

    pub(super) fn observe(&mut self, status: &Status, skip: bool) {
        if skip
            || self.item.is_none()
            || status.confirmed_position.is_none()
            || !status.duration.is_finite()
            || status.duration <= 0.
            || !status.position.is_finite()
        {
            self.session.break_continuity();
            return;
        }
        let phase = match status.phase {
            Phase::Playing => Some(PlaybackPhase::Playing),
            Phase::Paused => Some(PlaybackPhase::Paused),
            Phase::Ended => Some(PlaybackPhase::Ended),
            _ => None,
        };
        if let Some(phase) = phase {
            let sample = PlaybackSample {
                position: status.position.min(status.duration),
                rate: status.speed,
                seek_revision: status.seek_revision,
                phase,
            };
            if let Some(position) = self.pending_start.take()
                && phase == PlaybackPhase::Playing
                && sample.seek_revision == 0
            {
                self.session.observe(PlaybackSample { position, ..sample });
            }
            if let Some(range) = self.session.observe(sample)
                && let Some(persisted) = &mut self.persisted
            {
                persisted.track(range);
            }
        } else {
            self.session.break_continuity();
        }
    }

    fn ranges(&self, scope: Scope) -> &[TimeRange] {
        if self.scope != Some(scope) {
            return &[];
        }
        self.persisted
            .as_ref()
            .map_or_else(|| self.session.ranges(), |persisted| persisted.visible.as_slice())
    }

    fn take_pending(&mut self, scope: Scope, force: bool, now: Instant) -> Option<PendingWatchedWrite> {
        if scope.private || self.scope != Some(scope) {
            return None;
        }
        let persisted = self.persisted.as_mut()?;
        if persisted.pending.is_empty() || (!force && now < persisted.next_save) {
            return None;
        }
        persisted.next_save = now + SAVE_INTERVAL;
        Some(PendingWatchedWrite {
            key: persisted.key.clone(),
            revision: persisted.revision,
            intervals: std::mem::take(&mut persisted.pending),
        })
    }

    fn finish_write(
        &mut self,
        scope: Scope,
        write: &PendingWatchedWrite,
        result: &Result<WatchedSave, String>,
    ) -> bool {
        let Some(persisted) = &mut self.persisted else {
            return false;
        };
        if self.scope != Some(scope)
            || persisted.key != write.key
            || persisted.revision != write.revision
        {
            return false;
        }
        match result {
            Ok(WatchedSave::Saved) => false,
            Ok(WatchedSave::Cleared) => {
                self.invalidate();
                true
            }
            Err(_) => {
                for &range in write.intervals.as_slice() {
                    persisted.pending.insert(range);
                }
                false
            }
        }
    }

    #[cfg(test)]
    fn save(
        &mut self,
        scope: Scope,
        force: bool,
        now: Instant,
        merge: impl FnOnce(&WatchedKey, WatchedRevision, &WatchedIntervals) -> Result<WatchedSave, String>,
    ) -> Result<(), String> {
        let Some(write) = self.take_pending(scope, force, now) else {
            return Ok(());
        };
        let result = merge(&write.key, write.revision, &write.intervals);
        self.finish_write(scope, &write, &result);
        result.map(|_| ())
    }
}

impl DetailView {
    pub(super) fn watched_context_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_episode_history(cx);
        if cx.global::<Incognito>().is_enabled()
            && matches!(
                self.playback,
                PlaybackSession::Resolving { .. }
                    | PlaybackSession::Active { .. }
                    | PlaybackSession::SuspendedHot { .. }
                    | PlaybackSession::Failed { retry: Some(_), .. }
            )
        {
            self.watch.mark_private();
        }
        if self.sync_watched_context(Scope::read(self.watch.is_private(), cx), cx) {
            if self.playback.is_active() {
                self.bind_watched(cx);
            }
            cx.notify();
        }
    }

    fn sync_watched_context(&mut self, scope: Scope, cx: &mut Context<Self>) -> bool {
        let Some(previous) = self.watched.scope.filter(|previous| *previous != scope) else {
            return false;
        };
        if !previous.private && !scope.private && previous.clear == scope.clear {
            self.flush_watched(previous, true, cx);
        }
        self.watched.invalidate();
        true
    }

    pub(super) fn bind_watched(&mut self, cx: &mut Context<Self>) {
        let scope = Scope::read(self.watch.is_private(), cx);
        self.sync_watched_context(scope, cx);
        let result = self.watched.bind(scope, Instant::now(), |media| {
            let identity = self.api.accounts()?.selected(Purpose::History)?;
            let key = WatchedKey { identity, media };
            let coverage = cx
                .global::<LocalHistory>()
                .store()?
                .watched_coverage(&key)
                .map_err(|error| error.to_string())?;
            Ok((key, coverage))
        });
        if let Err(error) = result {
            local_data(cx).record_error("无法读取本地已看区间", &error);
        }
    }

    pub(super) fn watched_ranges(&self, cx: &App) -> &[TimeRange] {
        self.watched.ranges(Scope::read(self.watch.is_private(), cx))
    }

    pub(super) fn save_watched(&mut self, force: bool, cx: &mut Context<Self>) {
        let scope = Scope::read(self.watch.is_private(), cx);
        self.sync_watched_context(scope, cx);
        self.flush_watched(scope, force, cx);
    }

    fn flush_watched(&mut self, scope: Scope, force: bool, cx: &mut Context<Self>) {
        let Some(write) = self.watched.take_pending(scope, force, Instant::now()) else {
            return;
        };
        let write = Arc::new(write);
        let pending = Arc::clone(&write);
        let done = cx.global::<LocalHistory>().enqueue_write(move |store| {
            store
                .merge_watched_coverage(&pending.key, pending.revision, &pending.intervals)
                .map_err(|error| error.to_string())
        });
        cx.spawn(async move |view, cx| {
            let Ok(result) = done.recv().await else {
                return;
            };
            let _ = view.update(cx, |view, cx| {
                if view.watched.finish_write(scope, &write, &result) {
                    cx.notify();
                }
                if let Err(error) = result {
                    local_data(cx).record_error("无法保存本地已看区间", &error);
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use std::{
        num::NonZeroU64,
        time::{Duration, Instant},
    };

    use app_core::{
        accounts::Identity,
        history::{WatchedCoverage, WatchedKey, WatchedMedia, WatchedRevision, WatchedSave},
        links::Bvid,
        timeline::{TimeRange, WatchedIntervals},
    };
    use media_core::playback::{Phase, Start, Status};

    use super::{PlaybackItem, SAVE_INTERVAL, Scope, WatchedPlayback};

    fn playing(position: f64) -> Status {
        Status {
            phase: Phase::Playing,
            position,
            duration: 30.,
            confirmed_position: Some(Duration::from_secs_f64(position)),
            speed: 1.,
            ..Status::default()
        }
    }

    fn part(cid: u64) -> PlaybackItem {
        PlaybackItem::Versioned(WatchedMedia::Part {
            bvid: Bvid::parse("BV1mK4y1C7Bz").unwrap(),
            cid: NonZeroU64::new(cid).unwrap(),
        })
    }

    fn intervals(watched: &WatchedPlayback) -> Vec<(f64, f64)> {
        watched
            .session
            .ranges()
            .iter()
            .map(|range| (range.start(), range.end()))
            .collect()
    }

    #[test]
    fn records_confirmed_local_playback_without_timeline_metadata() {
        let mut watched = WatchedPlayback::default();
        watched.select(PlaybackItem::UnversionedFile);
        watched.observe(&playing(0.), false);
        watched.observe(&playing(0.1), false);
        watched.observe(&Status { confirmed_position: None, ..playing(0.15) }, false);
        watched.observe(&playing(0.2), true);
        watched.observe(&playing(0.25), true);
        watched.observe(&playing(0.3), false);
        watched.observe(&playing(0.4), false);
        assert_eq!(intervals(&watched), vec![(0., 0.1), (0.3, 0.4)]);
    }

    #[test]
    fn startup_interval_is_recorded_on_first_confirmed_playing_sample() {
        let mut watched = WatchedPlayback::default();
        watched.select(PlaybackItem::UnversionedFile);
        watched.start(Start::default());
        watched.observe(&Status::default(), false);
        assert!(watched.session.ranges().is_empty());
        watched.observe(&playing(0.33), false);
        assert_eq!(intervals(&watched), vec![(0., 0.33)]);
    }

    #[test]
    fn same_item_restarts_and_replays_without_joining_old_samples() {
        let mut watched = WatchedPlayback::default();
        watched.select(part(10));
        watched.observe(&playing(4.), false);
        watched.observe(&playing(4.1), false);
        watched.break_continuity();
        watched.select(part(10));
        watched.observe(&playing(4.2), false);
        watched.observe(&playing(4.3), false);
        watched.break_continuity();
        watched.observe(&playing(0.), false);
        watched.observe(&playing(0.1), false);
        assert_eq!(intervals(&watched), vec![(0., 0.1), (4., 4.1), (4.2, 4.3)]);

        watched.select(part(11));
        assert!(watched.session.ranges().is_empty());
        watched.observe(&playing(0.), false);
        watched.observe(&playing(0.1), false);
        assert_eq!(intervals(&watched), vec![(0., 0.1)]);
    }

    #[test]
    fn pauses_without_adding_coverage_and_resumes_at_the_same_position() {
        let mut watched = WatchedPlayback::default();
        watched.select(PlaybackItem::UnversionedFile);
        watched.observe(&playing(0.), false);
        assert!(watched.session.ranges().is_empty());
        watched.observe(&playing(0.1), false);
        for _ in 0..2 {
            watched.observe(&Status { phase: Phase::Paused, ..playing(0.125) }, false);
        }
        assert_eq!(intervals(&watched), vec![(0., 0.125)]);
        watched.observe(&playing(0.125), false);
        watched.observe(&playing(0.25), false);
        assert_eq!(intervals(&watched), vec![(0., 0.25)]);
    }

    #[test]
    fn resumed_position_does_not_count_as_coverage() {
        let mut watched = WatchedPlayback::default();
        watched.select(part(10));
        watched.start(Start {
            position: Some(Duration::from_secs(8)),
            ..Start::default()
        });
        watched.observe(&playing(8.), false);
        assert!(watched.session.ranges().is_empty());
        watched.observe(&playing(8.1), false);
        assert_eq!(intervals(&watched), vec![(8., 8.1)]);
    }

    #[test]
    fn confirmed_short_seek_leaves_a_gap_until_it_is_played() {
        let mut watched = WatchedPlayback::default();
        watched.select(PlaybackItem::UnversionedFile);
        watched.observe(&playing(0.), false);
        watched.observe(&playing(0.025), false);
        watched.observe(
            &Status {
                phase: Phase::Paused,
                seek_revision: 1,
                ..playing(0.1)
            },
            false,
        );
        assert_eq!(intervals(&watched), vec![(0., 0.025)]);
        for position in [0.1, 0.2, 0.3] {
            watched.observe(&Status { seek_revision: 1, ..playing(position) }, false);
        }
        assert_eq!(intervals(&watched), vec![(0., 0.025), (0.1, 0.3)]);

        for position in [0., 0.1, 0.2, 0.3] {
            watched.observe(&Status { seek_revision: 2, ..playing(position) }, false);
        }
        assert_eq!(intervals(&watched), vec![(0., 0.3)]);
    }

    fn range(start: f64, end: f64) -> TimeRange {
        TimeRange::new(start, end).unwrap()
    }

    fn public() -> Scope {
        Scope { private: false, account: 0, clear: 0 }
    }

    fn loaded(watched: &mut WatchedPlayback, scope: Scope, saved: &[TimeRange]) {
        load_at(watched, scope, Instant::now(), saved);
    }

    fn load_at(watched: &mut WatchedPlayback, scope: Scope, now: Instant, saved: &[TimeRange]) {
        watched
            .bind(scope, now, |media| {
                let mut intervals = WatchedIntervals::default();
                for &range in saved {
                    intervals.insert(range);
                }
                Ok((
                    WatchedKey { identity: Identity::Guest, media },
                    WatchedCoverage { revision: WatchedRevision(scope.clear), intervals },
                ))
            })
            .unwrap();
    }

    #[test]
    fn failed_read_retries_and_saves_only_the_played_gaps_in_recovered_coverage() {
        let mut watched = WatchedPlayback::default();
        watched.select(part(10));
        let scope = public();
        let now = Instant::now();
        assert!(watched.bind(scope, now, |_| Err("read failed".into())).is_err());
        let due = now + SAVE_INTERVAL;
        watched
            .bind(scope, due - Duration::from_millis(1), |_| unreachable!())
            .unwrap();
        watched.observe(&playing(1.), false);
        watched.observe(&playing(1.25), false);
        watched.break_continuity();
        watched.select(part(10));
        watched.observe(&playing(1.5), false);
        watched.observe(&playing(1.75), false);
        assert_eq!(watched.ranges(scope), &[range(1., 1.25), range(1.5, 1.75)]);

        load_at(&mut watched, scope, due, &[range(0., 1.1), range(1.2, 1.5)]);
        assert_eq!(watched.ranges(scope), &[range(0., 1.75)]);
        watched
            .save(scope, false, due, |_, _, pending| {
                assert_eq!(pending.as_slice(), &[range(1.1, 1.2), range(1.5, 1.75)]);
                Ok(WatchedSave::Saved)
            })
            .unwrap();
    }

    #[test]
    fn saves_only_new_playback_coverage_after_the_interval_or_on_departure() {
        let mut watched = WatchedPlayback::default();
        watched.select(part(10));
        let scope = public();
        loaded(&mut watched, scope, &[range(0., 5.)]);
        let due = watched.persisted.as_ref().unwrap().next_save;
        assert!(watched.session.ranges().is_empty());
        assert_eq!(watched.ranges(scope), &[range(0., 5.)]);

        watched.observe(&playing(2.), false);
        watched.observe(&playing(2.1), false);
        watched.save(scope, true, due, |_, _, _| unreachable!()).unwrap();

        watched.observe(&playing(10.), false);
        watched.observe(&playing(10.2), false);
        watched
            .save(scope, false, due - Duration::from_millis(1), |_, _, _| unreachable!())
            .unwrap();
        watched
            .save(scope, false, due, |key, revision, pending| {
                assert_eq!(key.identity, Identity::Guest);
                assert_eq!(revision, WatchedRevision(0));
                assert_eq!(pending.as_slice(), &[range(10., 10.2)]);
                Ok(WatchedSave::Saved)
            })
            .unwrap();
        watched
            .save(scope, false, due + SAVE_INTERVAL, |_, _, _| unreachable!())
            .unwrap();

        watched.observe(&playing(10.3), false);
        watched
            .save(scope, true, due, |_, _, pending| {
                assert_eq!(pending.as_slice(), &[range(10.2, 10.3)]);
                Ok(WatchedSave::Saved)
            })
            .unwrap();
    }

    #[test]
    fn incognito_never_loads_or_saves_and_same_item_public_replay_discards_private_ranges() {
        let mut watched = WatchedPlayback::default();
        watched.select(part(10));
        let public = public();
        let private = Scope { private: true, ..public };
        let saved = [range(0., 1.)];
        loaded(&mut watched, public, &saved);

        watched.observe(&playing(5.), false);
        watched.observe(&playing(5.2), false);
        assert!(watched.ranges(private).is_empty());
        watched.bind(private, Instant::now(), |_| unreachable!()).unwrap();
        assert!(watched.ranges(private).is_empty());

        watched.observe(&playing(10.), false);
        watched.observe(&playing(10.2), false);
        assert_eq!(watched.ranges(private), &[range(10., 10.2)]);
        watched
            .save(private, true, Instant::now(), |_, _, _| unreachable!())
            .unwrap();

        watched.select(part(10));
        loaded(&mut watched, public, &saved);
        assert_eq!(watched.ranges(public), &saved);
        watched
            .save(public, true, Instant::now(), |_, _, _| unreachable!())
            .unwrap();
    }

    #[test]
    fn account_change_or_clear_discards_dirty_and_loaded_intervals() {
        let mut watched = WatchedPlayback::default();
        watched.select(part(10));
        let original = public();
        let switched = Scope { account: 1, ..original };
        let cleared = Scope { clear: 1, ..switched };
        for (from, to) in [(original, switched), (switched, cleared)] {
            loaded(&mut watched, from, &[range(0., 1.)]);
            watched.observe(&playing(10.), false);
            watched.observe(&playing(10.2), false);
            assert!(watched.ranges(to).is_empty());
            watched
                .save(to, true, Instant::now(), |_, _, _| unreachable!())
                .unwrap();
            assert!(watched.context_changed(to));
            assert!(watched.session.ranges().is_empty());
            assert!(watched.persisted.is_none());
        }
        loaded(&mut watched, cleared, &[]);
        assert!(watched.ranges(cleared).is_empty());
    }

    #[test]
    fn failed_async_watched_write_restores_pending_ranges_without_dropping_newer_coverage() {
        let mut watched = WatchedPlayback::default();
        watched.select(part(10));
        let scope = public();
        loaded(&mut watched, scope, &[range(0., 2.)]);
        watched.observe(&playing(5.), false);
        watched.observe(&playing(5.5), false);
        watched.observe(&playing(6.), false);
        let first = watched.take_pending(scope, true, Instant::now()).unwrap();
        assert_eq!(first.intervals.as_slice(), &[range(5., 6.)]);
        watched.observe(&playing(6.5), false);
        watched.finish_write(scope, &first, &Err("failed".into()));
        let second = watched.take_pending(scope, true, Instant::now());
        assert_eq!(
            second.map(|write| write.intervals.as_slice().to_vec()),
            Some(vec![range(5., 6.5)])
        );
    }

    #[test]
    fn late_watched_write_cannot_restore_or_clear_another_part() {
        for result in [Err("failed".into()), Ok(WatchedSave::Cleared)] {
            let scope = public();
            let mut watched = WatchedPlayback::default();
            watched.select(part(10));
            loaded(&mut watched, scope, &[]);
            watched.observe(&playing(1.), false);
            watched.observe(&playing(1.25), false);
            let old = watched.take_pending(scope, true, Instant::now()).unwrap();

            watched.select(part(11));
            loaded(&mut watched, scope, &[range(3., 4.)]);
            watched.observe(&playing(5.), false);
            watched.observe(&playing(5.25), false);
            assert!(!watched.finish_write(scope, &old, &result));
            assert_eq!(watched.ranges(scope), &[range(3., 4.), range(5., 5.25)]);
            let current = watched.take_pending(scope, true, Instant::now()).unwrap();
            assert_eq!(current.intervals.as_slice(), &[range(5., 5.25)]);
        }
    }
}
