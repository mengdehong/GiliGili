use std::{
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use http::HeaderValue;
use media_core::{
    playback::{Phase, Status},
    time::Instant,
};

use crate::{
    Application, RequestError, VideoPart,
    accounts::{AccountScope, Buvid, Identity, Purpose, Session},
    history::{RemotePlaybackActivity, WatchPoint, WatchProgress, resumable_position},
    links::Bvid,
    list::{HistoryPosition, Progress},
};

pub const RESUME_TIMEOUT: Duration = Duration::from_millis(1200);
const MINIMUM_PLAYBACK: Duration = Duration::from_secs(4);
const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(30);
const SAMPLE_JITTER: Duration = Duration::from_millis(150);
const RECENT_WATCH_PAGES: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SeasonWatch {
    pub season: NonZeroU64,
    pub episode: NonZeroU64,
    pub category: Option<std::num::NonZeroU8>,
    pub duration: Duration,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SeasonHeartbeat {
    pub target: SeasonWatch,
    pub session: uuid::Uuid,
    pub started_at: i64,
    pub played: Duration,
    pub furthest: Duration,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WatchReport {
    pub season: Option<SeasonHeartbeat>,
    pub bvid: Bvid,
    pub aid: NonZeroU64,
    pub point: WatchPoint,
}

#[derive(Default)]
pub struct RecentWatches {
    pub videos: Vec<RemotePlaybackActivity>,
    pub seasons: Vec<crate::pgc_browse::PgcWatch>,
}

pub struct RecentWatchPage {
    pub entries: RecentWatches,
    pub next: Option<HistoryPosition>,
}

pub trait WatchRemote {
    fn recent_watch_page(
        &self,
        after: Option<HistoryPosition>,
        cookie: &HeaderValue,
    ) -> Result<RecentWatchPage, RequestError>;

    fn read_watch_point(
        &self,
        uid: NonZeroU64,
        bvid: &Bvid,
        cid: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Option<WatchPoint>, RequestError>;

    fn read_season_progress(
        &self,
        target: SeasonWatch,
        cookie: &HeaderValue,
    ) -> Result<Option<Progress>, RequestError>;

    fn report_watch(
        &self,
        report: &WatchReport,
        cookie: &HeaderValue,
        csrf: &str,
    ) -> Result<(), RequestError>;
}

impl Application {
    pub fn watch_sync_uid(&self) -> Result<Option<NonZeroU64>, RequestError> {
        Ok(self.history_account()?.map(|(session, _)| session.account().mid))
    }

    pub fn latest_watches(&self, uid: NonZeroU64) -> Result<RecentWatches, RequestError> {
        let (session, buvid) = self.watch_account(uid)?;
        let cookie = session.cookie_header(buvid.as_ref());
        let page = self.remote.recent_watch_page(None, &cookie)?;
        self.watch_account(uid)?;
        Ok(page.entries)
    }

    pub fn recent_watch_history(
        &self,
        uid: NonZeroU64,
        should_continue: impl Fn() -> bool,
    ) -> Result<RecentWatches, RequestError> {
        let (session, buvid) = self.watch_account(uid)?;
        let cookie = session.cookie_header(buvid.as_ref());
        let mut history = RecentWatches::default();
        let mut positions = Vec::with_capacity(RECENT_WATCH_PAGES);
        for _ in 0..RECENT_WATCH_PAGES {
            if !should_continue() {
                return Ok(history);
            }
            let page = self.remote.recent_watch_page(positions.last().copied(), &cookie)?;
            history.videos.extend(page.entries.videos);
            history.seasons.extend(page.entries.seasons);
            let Some(next) = page.next.filter(|next| !positions.contains(next)) else {
                break;
            };
            positions.push(next);
        }
        self.watch_account(uid)?;
        Ok(history)
    }

    pub fn watch_shadow(&self, uid: NonZeroU64) -> Result<bool, RequestError> {
        let (session, buvid) = self.watch_account(uid)?;
        self.library().history_paused(&session.cookie_header(buvid.as_ref()))
    }

    pub fn set_watch_shadow(&self, uid: NonZeroU64, paused: bool) -> Result<(), RequestError> {
        let (session, buvid) = self.watch_account(uid)?;
        let csrf = session
            .csrf()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| RequestError::SignIn("当前登录缺少 CSRF 凭据，请重新登录。".into()))?;
        self.library()
            .set_history_paused(&session.cookie_header(buvid.as_ref()), csrf, paused)?;
        self.invalidate_history(uid);
        Ok(())
    }

    pub fn read_watch_point(
        &self,
        uid: NonZeroU64,
        bvid: &Bvid,
        cid: NonZeroU64,
        season: Option<SeasonWatch>,
    ) -> Result<Option<WatchPoint>, RequestError> {
        let (session, buvid) = self.watch_account(uid)?;
        let cookie = session.cookie_header(buvid.as_ref());
        if let Some(target) = season {
            return Ok(self
                .remote
                .read_season_progress(target, &cookie)?
                .map(|progress| WatchPoint {
                    cid,
                    progress: match progress {
                        Progress::Completed => WatchProgress::Completed,
                        Progress::Elapsed(time) => WatchProgress::At(time),
                    },
                }));
        }
        self.remote.read_watch_point(uid, bvid, cid, &cookie)
    }

    pub fn report_watch(&self, uid: NonZeroU64, report: &WatchReport) -> Result<(), RequestError> {
        let (session, buvid) = self.watch_account(uid)?;
        let csrf = session
            .csrf()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| RequestError::SignIn("当前登录缺少 CSRF 凭据，请重新登录。".into()))?;
        self.remote
            .report_watch(report, &session.cookie_header(buvid.as_ref()), csrf)?;
        self.invalidate_history(uid);
        Ok(())
    }

    fn history_account(&self) -> Result<Option<(Session, Option<Buvid>)>, RequestError> {
        let selection = self
            .read_account(Purpose::History, AccountScope::SavedOnly)
            .map_err(|error| Purpose::History.read_error(error))?;
        let Identity::Saved(uid) = selection.identity else {
            return Ok(None);
        };
        let session = selection
            .session
            .filter(|session| session.account().mid == uid)
            .ok_or_else(|| RequestError::SignIn("观看记录账号的登录不可用，请重新登录。".into()))?;
        Ok(Some((session, selection.buvid)))
    }

    fn watch_account(&self, uid: NonZeroU64) -> Result<(Session, Option<Buvid>), RequestError> {
        self.history_account()?
            .filter(|(session, _)| session.account().mid == uid)
            .ok_or_else(|| RequestError::Unavailable("观看记录账号已切换。".into()))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResumeMerge {
    KeepLocal,
    UseRemote(WatchPoint),
    Conflict,
}

pub fn merge_resume(
    local: Option<WatchPoint>,
    base: Option<WatchPoint>,
    remote: Option<WatchPoint>,
) -> ResumeMerge {
    let Some(remote) = remote else {
        return ResumeMerge::KeepLocal;
    };
    let Some(local) = local else {
        return ResumeMerge::UseRemote(remote);
    };
    let Some(base) = base else {
        return ResumeMerge::KeepLocal;
    };
    if same_checkpoint(local, remote) || same_checkpoint(base, remote) {
        ResumeMerge::KeepLocal
    } else if same_checkpoint(base, local) {
        ResumeMerge::UseRemote(remote)
    } else {
        ResumeMerge::Conflict
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResolvedResume {
    pub cid: NonZeroU64,
    pub part: NonZeroU32,
    pub position: Duration,
}

pub fn resolve_resume(
    parts: &[VideoPart],
    fixed_cid: Option<NonZeroU64>,
    point: WatchPoint,
) -> Option<ResolvedResume> {
    if fixed_cid.is_some_and(|cid| point.cid != cid) {
        return None;
    }
    let index = parts.iter().position(|part| part.cid == point.cid)?;
    let part = if fixed_cid.is_none() && point.progress == WatchProgress::Completed {
        parts.get(index + 1).or_else(|| parts.first())?
    } else {
        &parts[index]
    };
    let position = match point.progress {
        WatchProgress::At(position) if part.duration.is_some_and(|duration| position > duration) => {
            return None;
        }
        WatchProgress::At(position) => resumable_position(position).unwrap_or(Duration::ZERO),
        WatchProgress::Completed => Duration::ZERO,
    };
    Some(ResolvedResume { cid: part.cid, part: part.number, position })
}

pub fn same_checkpoint(left: WatchPoint, right: WatchPoint) -> bool {
    left.cid == right.cid
        && match (left.progress, right.progress) {
            (WatchProgress::At(left), WatchProgress::At(right)) => left.as_secs() == right.as_secs(),
            (WatchProgress::Completed, WatchProgress::Completed) => true,
            _ => false,
        }
}

#[derive(Default)]
pub struct WatchSession {
    state: SessionState,
}

#[derive(Default)]
enum SessionState {
    #[default]
    Idle,
    Active(ActiveWatch),
    Completed {
        started: Option<(i64, uuid::Uuid)>,
        furthest: Duration,
        played: Duration,
        ended_at_revision: u64,
    },
}

#[derive(Default)]
struct ActiveWatch {
    started: Option<(i64, uuid::Uuid)>,
    furthest: Duration,
    playing: Option<PlaybackSample>,
    played: Duration,
    staged: Option<Duration>,
    checkpoint: Option<Checkpoint>,
}

impl ActiveWatch {
    fn emit_checkpoint(&mut self) -> Option<WatchProgress> {
        let position = self.staged?;
        if self.played < MINIMUM_PLAYBACK
            || self
                .checkpoint
                .as_ref()
                .is_some_and(|checkpoint| checkpoint.position == position)
        {
            return None;
        }
        self.checkpoint = Some(Checkpoint { played: self.played, position });
        Some(WatchProgress::At(position))
    }
}

#[derive(Default)]
pub struct ReviewGuard {
    sample: Option<PlaybackSample>,
    played: Duration,
}

impl ReviewGuard {
    pub fn observe(
        &mut self,
        now: Instant,
        phase: &Phase,
        position: Option<Duration>,
        revision: u64,
        speed: f64,
    ) {
        let previous = self.sample.take();
        let Some(position) = position else { return };
        if !speed.is_finite() || speed <= 0. || self.committed() {
            return;
        }
        let next = PlaybackSample { at: now, position, revision, speed };
        if let Some(delta) = previous.and_then(|sample| sample.advance_to(&next)) {
            self.played = self.played.saturating_add(delta);
        }
        if *phase == Phase::Playing {
            self.sample = Some(next);
        }
    }

    pub fn committed(&self) -> bool {
        self.played >= Duration::from_secs(60)
    }
}

struct PlaybackSample {
    at: Instant,
    position: Duration,
    revision: u64,
    speed: f64,
}

impl PlaybackSample {
    fn advance_to(&self, next: &Self) -> Option<Duration> {
        if self.revision != next.revision || self.speed != next.speed {
            return None;
        }
        let wall_time = next.at.checked_duration_since(self.at)?;
        let advance = next.position.checked_sub(self.position)?;
        let played = Duration::try_from_secs_f64(advance.as_secs_f64() / self.speed).ok()?;
        (played <= wall_time.saturating_add(SAMPLE_JITTER)).then_some(played.min(wall_time))
    }
}

struct Checkpoint {
    played: Duration,
    position: Duration,
}

impl WatchSession {
    pub fn heartbeat(&self, target: SeasonWatch) -> Option<SeasonHeartbeat> {
        match &self.state {
            SessionState::Idle => None,
            SessionState::Active(active) => {
                let (started_at, session) = active.started?;
                Some(SeasonHeartbeat {
                    target,
                    session,
                    started_at,
                    played: active.played,
                    furthest: active.furthest,
                })
            }
            SessionState::Completed { started, furthest, played, .. } => {
                let (started_at, session) = (*started)?;
                Some(SeasonHeartbeat {
                    target,
                    session,
                    started_at,
                    played: *played,
                    furthest: *furthest,
                })
            }
        }
    }

    pub fn observe(&mut self, now: Instant, status: &Status) -> Option<WatchProgress> {
        self.observe_position(
            now,
            &status.phase,
            status.confirmed_position,
            status.seek_revision,
            status.speed,
        )
    }

    pub fn observe_position(
        &mut self,
        now: Instant,
        phase: &Phase,
        confirmed: Option<Duration>,
        seek_revision: u64,
        speed: f64,
    ) -> Option<WatchProgress> {
        let previous = match &mut self.state {
            SessionState::Active(active) => active.playing.take(),
            SessionState::Idle | SessionState::Completed { .. } => None,
        };
        let position = confirmed?;
        match self.state {
            SessionState::Completed { ended_at_revision, .. } => {
                if seek_revision <= ended_at_revision
                    || !matches!(*phase, Phase::Playing | Phase::Paused)
                {
                    return None;
                }
                self.state = SessionState::Idle;
            }
            SessionState::Idle | SessionState::Active(_) => {}
        }
        if matches!(*phase, Phase::Loading | Phase::Failed(_)) {
            return None;
        }
        let active = match &mut self.state {
            SessionState::Active(active) => active,
            SessionState::Idle | SessionState::Completed { .. } => {
                self.state = SessionState::Active(ActiveWatch::default());
                match &mut self.state {
                    SessionState::Active(active) => active,
                    SessionState::Idle | SessionState::Completed { .. } => return None,
                }
            }
        };

        if speed.is_finite() && speed > 0. {
            if *phase == Phase::Playing {
                active
                    .started
                    .get_or_insert_with(|| (chrono::Utc::now().timestamp(), uuid::Uuid::new_v4()));
            }
            active.furthest = active.furthest.max(position);
            let sample = PlaybackSample { at: now, position, revision: seek_revision, speed };
            if let Some(played) = previous.and_then(|previous| previous.advance_to(&sample)) {
                active.played = active.played.saturating_add(played);
            }
            if *phase == Phase::Playing {
                active.playing = Some(sample);
            }
        }

        match *phase {
            Phase::Playing => {
                active.staged = Some(position);
                if active
                    .checkpoint
                    .as_ref()
                    .is_none_or(|checkpoint| active.played - checkpoint.played >= CHECKPOINT_INTERVAL)
                {
                    active.emit_checkpoint()
                } else {
                    None
                }
            }
            Phase::Paused => {
                active.staged = Some(position);
                active.playing = None;
                active.emit_checkpoint()
            }
            Phase::Ended => {
                let started = active.started;
                let furthest = active.furthest;
                let played = active.played;
                self.state = SessionState::Completed {
                    started,
                    furthest,
                    played,
                    ended_at_revision: seek_revision,
                };
                (played >= MINIMUM_PLAYBACK).then_some(WatchProgress::Completed)
            }
            Phase::Loading | Phase::Buffering | Phase::Failed(_) => None,
        }
    }

    pub fn suspend(&mut self) {
        match &mut self.state {
            SessionState::Active(active) => active.playing = None,
            SessionState::Idle | SessionState::Completed { .. } => {}
        }
    }

    pub fn flush(&mut self) -> Option<WatchProgress> {
        match &mut self.state {
            SessionState::Active(active) => {
                active.playing = None;
                active.emit_checkpoint()
            }
            SessionState::Idle | SessionState::Completed { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn millis(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn status(phase: Phase, position: u64, seek_revision: u64, speed: f64) -> Status {
        Status {
            phase,
            confirmed_position: Some(millis(position)),
            seek_revision,
            speed,
            ..Status::default()
        }
    }

    #[test]
    fn review_requires_a_minute_of_playback_excluding_pauses_and_seeks() {
        let mut guard = ReviewGuard::default();
        let now = Instant::now();
        let mut sample = |seconds, position, revision, phase| {
            guard.observe(
                now + Duration::from_secs(seconds),
                &phase,
                Some(Duration::from_secs(position)),
                revision,
                2.,
            );
            guard.committed()
        };
        assert!(!sample(0, 0, 0, Phase::Playing));
        assert!(!sample(30, 60, 0, Phase::Paused));
        assert!(!sample(120, 60, 0, Phase::Playing));
        assert!(!sample(121, 600, 1, Phase::Playing));
        assert!(!sample(150, 658, 1, Phase::Playing));
        assert!(sample(151, 660, 1, Phase::Playing));
    }

    #[test]
    fn threshold_uses_actual_play_time_at_the_current_speed() {
        let mut session = WatchSession::default();
        let start = Instant::now();
        let mut observe = |elapsed, position| {
            session.observe(start + millis(elapsed), &status(Phase::Playing, position, 0, 2.))
        };
        assert_eq!(observe(0, 120_000), None);
        assert_eq!(observe(3_999, 127_998), None);
        assert_eq!(observe(4_000, 128_000), Some(WatchProgress::At(millis(128_000))));
        assert_eq!(observe(33_999, 187_998), None);
        assert_eq!(observe(34_000, 188_000), Some(WatchProgress::At(millis(188_000))));
    }

    #[test]
    fn season_heartbeat_tracks_real_playback_across_seeks_and_restarts_after_replay() {
        let target = SeasonWatch {
            season: NonZeroU64::MIN,
            episode: NonZeroU64::new(21).unwrap(),
            category: Some(std::num::NonZeroU8::MIN),
            duration: millis(150_000),
        };
        let start = Instant::now();
        let mut session = WatchSession::default();
        assert_eq!(session.heartbeat(target), None);
        for (elapsed, position, revision) in [
            (0, 120_000, 0),
            (4_000, 128_000, 0),
            (5_000, 10_000, 1),
            (7_000, 14_000, 1),
        ] {
            session.observe(start + millis(elapsed), &status(Phase::Playing, position, revision, 2.));
        }
        assert_eq!(session.flush(), Some(WatchProgress::At(millis(14_000))));
        let beat = session.heartbeat(target).unwrap();
        assert_eq!(beat.played, millis(6_000));
        assert_eq!(beat.furthest, millis(128_000));
        assert_eq!(
            session.observe(start + millis(8_000), &status(Phase::Ended, 150_000, 1, 2.)),
            Some(WatchProgress::Completed)
        );
        assert_eq!(session.heartbeat(target).unwrap().session, beat.session);
        session.observe(start + millis(9_000), &status(Phase::Playing, 0, 2, 1.));
        let replay = session.heartbeat(target).unwrap();
        assert_ne!(beat.session, replay.session);
        assert_eq!(replay.played, Duration::ZERO);
        assert_eq!(replay.furthest, Duration::ZERO);
    }

    #[test]
    fn pauses_seeks_stalls_and_suspension_do_not_earn_play_time() {
        let mut session = WatchSession::default();
        let start = Instant::now();
        for (elapsed, phase, position, revision) in [
            (0, Phase::Playing, 5_000, 0),
            (2_000, Phase::Playing, 7_000, 0),
            (12_000, Phase::Paused, 7_000, 0),
            (22_000, Phase::Buffering, 7_000, 0),
            (32_000, Phase::Playing, 50_000, 1),
            (42_000, Phase::Playing, 50_000, 1),
            (42_100, Phase::Playing, 60_000, 1),
            (42_200, Phase::Playing, 55_000, 1),
        ] {
            assert_eq!(
                session.observe(start + millis(elapsed), &status(phase, position, revision, 1.)),
                None
            );
        }
        session.suspend();
        assert_eq!(
            session.observe(start + millis(62_200), &status(Phase::Playing, 75_000, 1, 1.)),
            None
        );
        assert_eq!(
            session.observe(start + millis(64_200), &status(Phase::Playing, 77_000, 1, 1.)),
            Some(WatchProgress::At(millis(77_000)))
        );
    }

    #[test]
    fn pause_and_stop_flush_a_new_confirmed_position_without_duplicates() {
        let mut session = WatchSession::default();
        let start = Instant::now();
        let mut observe = |elapsed, phase, position, revision| {
            session.observe(start + millis(elapsed), &status(phase, position, revision, 1.))
        };
        assert_eq!(observe(0, Phase::Playing, 0, 0), None);
        assert_eq!(
            observe(4_000, Phase::Playing, 4_000, 0),
            Some(WatchProgress::At(millis(4_000)))
        );
        assert_eq!(
            observe(6_000, Phase::Paused, 6_000, 0),
            Some(WatchProgress::At(millis(6_000)))
        );
        assert_eq!(observe(7_000, Phase::Paused, 6_000, 0), None);
        assert_eq!(observe(8_000, Phase::Playing, 15_000, 1), None);
        assert_eq!(observe(9_000, Phase::Playing, 16_000, 1), None);
        session.suspend();
        assert_eq!(session.flush(), Some(WatchProgress::At(millis(16_000))));
        assert_eq!(session.flush(), None);
    }

    #[test]
    fn completion_is_terminal_until_a_confirmed_replay_or_seek() {
        let mut session = WatchSession::default();
        let start = Instant::now();
        let observe = |session: &mut WatchSession, elapsed, phase, position, revision| {
            session.observe(start + millis(elapsed), &status(phase, position, revision, 1.))
        };
        assert_eq!(observe(&mut session, 0, Phase::Playing, 0, 0), None);
        assert_eq!(
            observe(&mut session, 4_000, Phase::Ended, 4_000, 0),
            Some(WatchProgress::Completed)
        );
        session.suspend();
        assert_eq!(session.flush(), None);
        assert_eq!(observe(&mut session, 5_000, Phase::Ended, 4_000, 0), None);
        assert_eq!(observe(&mut session, 6_000, Phase::Playing, 0, 0), None);
        assert_eq!(observe(&mut session, 7_000, Phase::Paused, 1_500, 1), None);
        assert_eq!(session.flush(), None);
        assert_eq!(observe(&mut session, 8_000, Phase::Playing, 0, 2), None);
        assert_eq!(
            observe(&mut session, 12_000, Phase::Playing, 4_000, 2),
            Some(WatchProgress::At(millis(4_000)))
        );
    }

    #[test]
    fn seeking_to_the_end_before_the_threshold_does_not_report() {
        let mut session = WatchSession::default();
        let start = Instant::now();
        assert_eq!(session.observe(start, &status(Phase::Playing, 0, 0, 1.)), None);
        assert_eq!(
            session.observe(start + millis(4_000), &status(Phase::Ended, 90_000, 1, 1.)),
            None
        );
        assert_eq!(session.flush(), None);
    }

    fn point(cid: u64, time: u64) -> WatchPoint {
        WatchPoint {
            cid: NonZeroU64::new(cid).unwrap(),
            progress: WatchProgress::At(millis(time)),
        }
    }

    #[test]
    fn resume_merge_only_adopts_remote_changes_when_local_has_not_also_changed() {
        let base = point(1, 7_000);
        let local = point(1, 7_850);
        let later = point(1, 24_000);
        let other_part = point(2, 7_000);
        let completed = WatchPoint { cid: base.cid, progress: WatchProgress::Completed };
        assert_eq!(merge_resume(Some(local), Some(base), None), ResumeMerge::KeepLocal);
        assert_eq!(merge_resume(None, None, Some(later)), ResumeMerge::UseRemote(later));
        assert_eq!(merge_resume(Some(local), None, Some(base)), ResumeMerge::KeepLocal);
        assert_eq!(merge_resume(Some(local), None, Some(later)), ResumeMerge::KeepLocal);
        assert_eq!(
            merge_resume(Some(local), Some(base), Some(later)),
            ResumeMerge::UseRemote(later)
        );
        assert_eq!(merge_resume(Some(later), Some(base), Some(local)), ResumeMerge::KeepLocal);
        assert_eq!(merge_resume(Some(later), Some(base), Some(other_part)), ResumeMerge::Conflict);
        assert_eq!(
            merge_resume(Some(local), Some(base), Some(completed)),
            ResumeMerge::UseRemote(completed)
        );
        assert_eq!(merge_resume(Some(completed), Some(base), Some(later)), ResumeMerge::Conflict);
    }

    #[test]
    fn flush_after_completed_cannot_emit_post_completion_checkpoints() {
        let mut session = WatchSession::default();
        let start = Instant::now();
        assert_eq!(session.observe(start, &status(Phase::Playing, 0, 0, 1.)), None);
        assert_eq!(
            session.observe(start + millis(4_000), &status(Phase::Playing, 4_000, 0, 1.)),
            Some(WatchProgress::At(millis(4_000)))
        );
        assert_eq!(
            session.observe(start + millis(6_000), &status(Phase::Playing, 6_000, 0, 1.)),
            None
        );
        assert_eq!(
            session.observe(start + millis(8_000), &status(Phase::Ended, 8_000, 0, 1.)),
            Some(WatchProgress::Completed)
        );
        assert!(matches!(session.state, SessionState::Completed { ended_at_revision: 0, .. }));
        assert_eq!(session.flush(), None);
        assert_eq!(
            session.observe(start + millis(9_000), &status(Phase::Paused, 7_000, 0, 1.)),
            None
        );
        assert_eq!(session.flush(), None);
    }

    #[test]
    fn resolve_resume_enforces_part_duration_and_completion_wrap() {
        let parts = [1, 2].map(|n| VideoPart {
            number: NonZeroU32::new(n).unwrap(),
            cid: NonZeroU64::new(u64::from(n)).unwrap(),
            title: String::new(),
            duration: Some(Duration::from_secs(60)),
        });
        let mut point = WatchPoint {
            cid: parts[1].cid,
            progress: WatchProgress::At(Duration::from_secs(30)),
        };
        assert_eq!(
            resolve_resume(&parts, None, point),
            Some(ResolvedResume {
                cid: parts[1].cid,
                part: parts[1].number,
                position: Duration::from_secs(30),
            })
        );
        assert_eq!(resolve_resume(&parts, Some(parts[0].cid), point), None);
        point.progress = WatchProgress::At(Duration::from_secs(61));
        assert_eq!(resolve_resume(&parts, None, point), None);
        point.progress = WatchProgress::Completed;
        assert_eq!(
            resolve_resume(&parts, None, point),
            Some(ResolvedResume {
                cid: parts[0].cid,
                part: parts[0].number,
                position: Duration::ZERO,
            })
        );
        assert_eq!(
            resolve_resume(&parts, Some(parts[1].cid), point),
            Some(ResolvedResume {
                cid: parts[1].cid,
                part: parts[1].number,
                position: Duration::ZERO,
            })
        );
        point.cid = NonZeroU64::new(3).unwrap();
        assert_eq!(resolve_resume(&parts, None, point), None);
        point = WatchPoint {
            cid: parts[1].cid,
            progress: WatchProgress::At(Duration::from_millis(900)),
        };
        assert_eq!(
            resolve_resume(&parts, None, point),
            Some(ResolvedResume {
                cid: parts[1].cid,
                part: parts[1].number,
                position: Duration::ZERO,
            })
        );
        point.progress = WatchProgress::At(Duration::from_secs(4));
        assert_eq!(
            resolve_resume(&parts, None, point),
            Some(ResolvedResume {
                cid: parts[1].cid,
                part: parts[1].number,
                position: Duration::ZERO,
            })
        );
        point.progress = WatchProgress::At(Duration::from_secs(5));
        assert_eq!(
            resolve_resume(&parts, None, point),
            Some(ResolvedResume {
                cid: parts[1].cid,
                part: parts[1].number,
                position: Duration::from_secs(5),
            })
        );
    }
}
