use ui_core::network::{Priority, ReadExecutor};
use ui_core::time::Instant;
use std::{
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use app_core::{
    Application, VideoDetail, VideoPart,
    accounts::{Identity, Purpose},
    history::{LocalWatch, PlaybackRecord, ResumePoint, WatchPoint, WatchProgress},
    links::Bvid,
    watch_sync::{
        RESUME_TIMEOUT, ResumeMerge, SeasonWatch, WatchReport, WatchSession, merge_resume,
        resolve_resume,
    },
};
use gpui_kit::{App, BackgroundExecutor};
use media_core::playback::Status;

use ui_core::{accounts::AccountChanges, incognito::Incognito, services::LocalHistory, watch_sync};

use super::{PlaybackStart, StartPosition};

pub(super) fn local_position(bvid: &Bvid, cx: &App) -> Result<Option<ResumePoint>, String> {
    let store = cx.global::<LocalHistory>().store()?;
    let identity = LocalHistory::playback_identity(&ui_core::services::application(cx));
    store
        .resume(identity, bvid)
        .map(|point| point.map(|(_, point)| point))
        .map_err(|error| error.to_string())
}

pub(super) struct Plan {
    season: Option<SeasonWatch>,
    bvid: Bvid,
    aid: Option<NonZeroU64>,
    parts: Vec<VideoPart>,
    cid: NonZeroU64,
    fixed_part: bool,
    resume: bool,
    scope: Option<watch_sync::Scope>,
    revision: u64,
}

pub(super) struct Decision {
    pub(super) tracking: Tracking,
    pub(super) resume: Option<PlaybackStart>,
    pub(super) conflict: bool,
}

impl Plan {
    pub(super) fn new(
        video: &VideoDetail,
        cid: NonZeroU64,
        season: Option<&super::pgc::SeasonPlayback>,
        fixed_part: bool,
        resume: bool,
        cx: &App,
    ) -> Self {
        Self {
            season: season.map(|playback| SeasonWatch {
                season: playback.work.id,
                episode: playback.episode().id,
                category: playback.work.category,
                duration: Duration::from_millis(playback.episode().duration_ms),
            }),
            bvid: video.bvid.clone(),
            aid: video.aid,
            parts: video.parts.clone(),
            cid,
            fixed_part,
            resume,
            scope: watch_sync::scope(cx),
            revision: AccountChanges::revision(cx, Purpose::History),
        }
    }

    pub(super) async fn resolve(
        self,
        api: &Application,
        executor: &BackgroundExecutor,
    ) -> Option<Decision> {
        let Identity::Saved(uid) = LocalHistory::playback_identity(api) else {
            return None;
        };
        let mut resume = None;
        let mut conflict = false;
        let saved = api
            .playback_reader()
            .ok()
            .and_then(|store| store.account_resume(uid, &self.bvid).ok())
            .unwrap_or_default();
        if self.can_merge() {
            let local = saved
                .local
                .and_then(|value| self.selection(value.point).map(|_| value.point));
            let remote = self
                .fetch(api, uid, executor)
                .await
                .filter(|point| self.selection(*point).is_some());
            match merge_resume(local, saved.last_synced, remote) {
                ResumeMerge::UseRemote(point) => resume = self.selection(point),
                ResumeMerge::KeepLocal => resume = local.and_then(|point| self.selection(point)),
                ResumeMerge::Conflict => {
                    resume = local.and_then(|point| self.selection(point));
                    conflict = true;
                }
            }
        }
        let active = resume.map_or(self.cid, |selection| selection.cid);
        let part = self.parts.iter().find(|part| part.cid == active)?.number;
        let tracking = Tracking {
            season: self.season,
            uid,
            bvid: self.bvid,
            aid: self.aid,
            cid: active,
            part,
            saved: saved
                .local
                .filter(|entry| entry.point.cid == active)
                .map(|entry| entry.point.progress),
            scope: self.scope,
            revision: self.revision,
            session: WatchSession::default(),
        };
        Some(Decision { tracking, resume, conflict })
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) fn can_merge(&self) -> bool {
        self.resume && self.scope.is_some()
    }

    fn selection(&self, point: WatchPoint) -> Option<PlaybackStart> {
        let resolved = resolve_resume(&self.parts, self.fixed_part.then_some(self.cid), point)?;
        let position = if !resolved.position.is_zero() {
            StartPosition::Resume(resolved.position)
        } else {
            StartPosition::Beginning
        };
        Some(PlaybackStart { cid: resolved.cid, part: resolved.part, position })
    }

    async fn fetch(
        &self,
        api: &Application,
        uid: NonZeroU64,
        executor: &BackgroundExecutor,
    ) -> Option<WatchPoint> {
        let api = api.clone();
        let bvid = self.bvid.clone();
        let cid = self.cid;
        let season = self.season;
        executor
            .spawn_read(Priority::Playback, async move {
                api.read_watch_point(uid, &bvid, cid, season).ok().flatten()
            })
            .within(executor, RESUME_TIMEOUT)
            .await
            .flatten()
    }
}

#[derive(Default)]
pub(super) enum PlaybackWatch {
    #[default]
    Standard,
    Tracking(Box<Tracking>),
    Private,
}

impl PlaybackWatch {
    pub(super) fn is_private(&self) -> bool {
        matches!(self, Self::Private)
    }

    pub(super) fn mark_private(&mut self) {
        *self = Self::Private;
    }

    pub(super) fn begin_session(&mut self, private: bool) {
        *self = if private { Self::Private } else { Self::Standard };
    }

    pub(super) fn attach(&mut self, tracking: Option<Tracking>, cx: &App) {
        if self.is_private() || cx.global::<Incognito>().is_enabled() {
            *self = Self::Private;
        } else {
            *self = tracking.map_or(Self::Standard, |tracking| Self::Tracking(Box::new(tracking)));
        }
    }

    pub(super) fn tracking_mut(&mut self) -> Option<&mut Tracking> {
        match self {
            Self::Tracking(tracking) => Some(tracking),
            Self::Standard | Self::Private => None,
        }
    }

    pub(super) fn observe(&mut self, status: &Status, valid: bool, cx: &mut App) {
        if cx.global::<Incognito>().is_enabled() {
            if matches!(self, Self::Tracking(_)) {
                *self = Self::Private;
            }
            return;
        }
        if let Self::Tracking(tracking) = self {
            tracking.observe(status, valid, cx);
        }
    }

    pub(super) fn flush(&mut self, cx: &mut App) {
        if cx.global::<Incognito>().is_enabled() {
            if matches!(self, Self::Tracking(_)) {
                *self = Self::Private;
            }
            return;
        }
        if let Self::Tracking(tracking) = self {
            tracking.flush(cx);
        }
    }

    pub(super) fn detach_tracking(&mut self, cx: &mut App) {
        if matches!(self, Self::Tracking(_)) {
            let Self::Tracking(mut tracking) = std::mem::replace(self, Self::Standard) else {
                unreachable!()
            };
            if !cx.global::<Incognito>().is_enabled() {
                tracking.flush(cx);
            }
        }
    }

    pub(super) fn take_and_flush(&mut self, cx: &mut App) -> bool {
        match std::mem::take(self) {
            Self::Private => true,
            Self::Standard => false,
            Self::Tracking(mut tracking) => {
                if !cx.global::<Incognito>().is_enabled() {
                    tracking.flush(cx);
                }
                false
            }
        }
    }
}

pub(super) struct Tracking {
    season: Option<SeasonWatch>,
    uid: NonZeroU64,
    bvid: Bvid,
    aid: Option<NonZeroU64>,
    cid: NonZeroU64,
    part: NonZeroU32,
    saved: Option<WatchProgress>,
    scope: Option<watch_sync::Scope>,
    revision: u64,
    session: WatchSession,
}

impl Tracking {
    pub(super) fn load_is_current(&self, cx: &App) -> bool {
        AccountChanges::revision(cx, Purpose::History) == self.revision
            && self.scope == watch_sync::scope(cx)
    }

    pub(super) fn prepare_save(
        &mut self,
        progress: WatchProgress,
    ) -> (Option<PlaybackRecord>, Option<ResumePoint>) {
        let entry = LocalWatch { point: self.point(progress), part: self.part };
        let record = (self.saved != Some(progress)).then(|| {
            self.saved = Some(progress);
            PlaybackRecord::AccountResume { uid: self.uid, watch: entry }
        });
        (record, entry.resume_point())
    }

    pub(super) fn rollback_saved(&mut self, progress: WatchProgress) {
        if self.saved == Some(progress) {
            self.saved = None;
        }
    }

    pub(super) fn observe(&mut self, status: &Status, valid: bool, cx: &mut App) {
        if self.scope.is_none() {
            return;
        }
        if !valid {
            self.session.suspend();
            return;
        }
        if let Some(target) = &mut self.season
            && target.duration.is_zero()
            && let Ok(duration) = Duration::try_from_secs_f64(status.duration)
        {
            target.duration = duration;
        }
        if let Some(progress) = self.session.observe(Instant::now(), status) {
            self.enqueue(progress, cx);
        }
    }

    pub(super) fn flush(&mut self, cx: &mut App) {
        if let Some(progress) = self.session.flush() {
            self.enqueue(progress, cx);
        }
        self.session.suspend();
    }

    fn point(&self, progress: WatchProgress) -> WatchPoint {
        WatchPoint { cid: self.cid, progress }
    }

    fn enqueue(&self, progress: WatchProgress, cx: &mut App) {
        if let (Some(scope), Some(aid)) = (self.scope, self.aid) {
            let season = match self.season {
                Some(target) => {
                    let Some(heartbeat) = self.session.heartbeat(target) else {
                        return;
                    };
                    Some(heartbeat)
                }
                None => None,
            };
            watch_sync::enqueue(
                scope,
                self.uid,
                WatchReport {
                    season,
                    bvid: self.bvid.clone(),
                    aid,
                    point: self.point(progress),
                },
                cx,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, TestDispatcher};
    use media_core::playback::Phase;
    use ui_core::services::CurrentSettings;

    fn test_app() -> TestAppContext {
        let app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(|cx| {
            let settings = ui_core::preferences::Settings {
                watch_sync_enabled: Some(true),
                ..Default::default()
            };
            cx.set_global(CurrentSettings(settings));
            cx.set_global(Incognito::Off);
            watch_sync::init(cx);
        });
        app
    }

    fn primed_session() -> WatchSession {
        let mut session = WatchSession::default();
        let now = Instant::now();
        let _ = session.observe(now - Duration::from_secs(20), &playing_status(0));
        let _ = session.observe(now - Duration::from_secs(10), &playing_status(10));
        let _ = session.observe(now - Duration::from_secs(5), &playing_status(15));
        session
    }

    fn tracking(cx: &App) -> Tracking {
        Tracking {
            season: None,
            uid: NonZeroU64::MIN,
            bvid: Bvid::parse("BV1xx411c7mD").unwrap(),
            aid: Some(NonZeroU64::MIN),
            cid: NonZeroU64::MIN,
            part: NonZeroU32::MIN,
            saved: None,
            scope: watch_sync::scope(cx),
            revision: AccountChanges::revision(cx, Purpose::History),
            session: primed_session(),
        }
    }

    fn playing_status(seconds: u64) -> Status {
        Status {
            phase: Phase::Playing,
            position: seconds as f64,
            confirmed_position: Some(Duration::from_secs(seconds)),
            duration: 120.,
            speed: 1.,
            ..Status::default()
        }
    }

    fn paused_status(seconds: u64) -> Status {
        Status { phase: Phase::Paused, ..playing_status(seconds) }
    }

    #[test]
    fn private_playback_detaches_tracking_and_blocks_watch_sync_when_incognito_is_off() {
        assert!(primed_session().flush().is_some());
        let app = test_app();
        app.update(|cx| {
            let mut watch = PlaybackWatch::default();
            watch.attach(Some(tracking(cx)), cx);
            assert!(watch.tracking_mut().is_some());
            assert!(!watch.is_private());

            watch.mark_private();
            assert!(watch.is_private());
            assert!(watch.tracking_mut().is_none());

            watch.observe(&paused_status(25), true, cx);
            watch.flush(cx);
            watch.detach_tracking(cx);
            assert!(watch.is_private());

            watch.attach(Some(tracking(cx)), cx);
            assert!(watch.is_private());
            assert!(watch.tracking_mut().is_none());
            watch.observe(&paused_status(30), true, cx);
            watch.flush(cx);
            assert!(watch.take_and_flush(cx));
            assert!(!watch.is_private());
        });
    }

    #[test]
    fn begin_session_private_ignores_incoming_tracking_with_global_incognito_off() {
        let app = test_app();
        app.update(|cx| {
            let mut watch = PlaybackWatch::default();
            watch.begin_session(true);
            assert!(watch.is_private());

            watch.attach(Some(tracking(cx)), cx);
            assert!(watch.is_private());
            assert!(watch.tracking_mut().is_none());

            watch.observe(&paused_status(20), true, cx);
            watch.flush(cx);
            assert!(watch.take_and_flush(cx));
            assert!(!watch.is_private());
        });
    }

    #[test]
    fn enabling_global_incognito_turns_active_tracking_private_without_flushing() {
        let app = test_app();
        app.update(|cx| {
            let mut watch = PlaybackWatch::default();
            watch.attach(Some(tracking(cx)), cx);

            cx.set_global(Incognito::Temporary);
            watch.observe(&paused_status(20), true, cx);
            assert!(watch.is_private());
            assert!(watch.tracking_mut().is_none());

            cx.set_global(Incognito::Off);
            watch.flush(cx);
            assert!(watch.take_and_flush(cx));
        });
    }
}
