use std::{
    future::{Future, poll_fn},
    num::{NonZeroU32, NonZeroU64},
    pin::pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
    time::{Duration, Instant},
};

use app_core::{
    Application, RequestError,
    accounts::Identity,
    history::{WatchPoint, WatchProgress},
    links::Bvid,
    network::Priority,
    watch_sync::{
        ResumeMerge, SeasonWatch, WatchReport, WatchSession, merge_resume, same_checkpoint,
    },
};
use async_channel::Sender;
use media_core::playback::Phase;

use crate::{Client, Job, Preferences, catalog::Detail, history::Recording, workers};

pub const RESUME_TIMEOUT: Duration = Duration::from_millis(1200);

#[derive(Default, Clone)]
struct Permission(Arc<Mutex<Option<Arc<AtomicBool>>>>);

impl Permission {
    fn set(&self, enabled: bool) {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if enabled != current.is_some() {
            if let Some(previous) = current.take() {
                previous.store(false, Ordering::Release);
            }
            *current = enabled.then(|| Arc::new(AtomicBool::new(true)));
        }
    }

    fn capture(&self) -> Option<Arc<AtomicBool>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[derive(Clone)]
pub(crate) struct Sync {
    permission: Permission,
    reports: Sender<Job>,
}

impl Sync {
    pub(crate) fn new(app: &Application, prefs: &Preferences) -> Result<Self, RequestError> {
        let sync = Self {
            permission: Permission::default(),
            reports: workers(app, "giligili-watch", 1, 12)?,
        };
        sync.configure(prefs);
        Ok(sync)
    }

    pub(crate) fn configure(&self, prefs: &Preferences) {
        self.permission.set(prefs.remember() && prefs.watch_sync);
    }
}

#[derive(Clone)]
struct Scope {
    permission: Arc<AtomicBool>,
    recording: Recording,
    uid: NonZeroU64,
}

impl Scope {
    fn valid(&self) -> bool {
        self.permission.load(Ordering::Acquire) && self.recording.is_current()
    }

    fn current(&self, app: &Application) -> Result<bool, RequestError> {
        Ok(self.valid() && app.watch_sync_uid()? == Some(self.uid))
    }

    fn allowed(&self, app: &Application) -> Result<bool, RequestError> {
        Ok(self.current(app)? && !app.watch_shadow(self.uid)? && self.valid())
    }
}

struct Target {
    scope: Scope,
    bvid: Bvid,
    aid: NonZeroU64,
    cid: NonZeroU64,
    season: Option<SeasonWatch>,
}

impl Client {
    fn watch_target(&self, detail: &Detail, part: NonZeroU32) -> Option<Target> {
        let permission = self.watch.permission.capture()?;
        let history = detail.history?;
        let Identity::Saved(uid) = history.identity else {
            return None;
        };
        if !history.recording.is_current() || detail.video.interactive || detail.local().is_some() {
            return None;
        }
        let season = if let Some(series) = detail.series() {
            if series.info.kind == app_core::pgc::SeasonKind::Course {
                return None;
            }
            let episode = series.episode(series.active_index())?;
            Some(SeasonWatch {
                season: series.info.id,
                category: series.info.category,
                episode: episode.id,
                duration: Duration::from_millis(episode.duration_ms),
            })
        } else {
            None
        };
        Some(Target {
            scope: Scope {
                permission,
                recording: history.recording,
                uid,
            },
            bvid: detail.video.bvid.clone(),
            aid: detail.video.aid()?,
            cid: detail.video.part(Some(part)).ok()?.cid,
            season,
        })
    }

    pub async fn resume_online(
        &self,
        detail: &Detail,
        local: (NonZeroU32, Duration),
        timeout: impl Future,
    ) -> (NonZeroU32, Duration) {
        if detail.requested.start.is_some() {
            return local;
        }
        let Some(target) = self.watch_target(detail, local.0) else {
            return local;
        };
        let scope = target.scope.clone();
        let fixed = detail.requested.part.is_some();
        let request = self.read(Priority::Interactive, move |app| {
            if !target.scope.allowed(app)? {
                return Ok(None);
            }
            let saved = app
                .playback_reader()
                .map_err(|_| crate::failure())?
                .account_resume(target.scope.uid, &target.bvid)
                .map_err(|_| crate::failure())?;
            let remote =
                app.read_watch_point(target.scope.uid, &target.bvid, target.cid, target.season)?;
            if !target.scope.current(app)? {
                return Ok(None);
            }
            let prior = saved
                .local
                .map(|v| v.point)
                .filter(|p| !fixed || p.cid == target.cid);
            Ok(match merge_resume(prior, saved.last_synced, remote) {
                ResumeMerge::UseRemote(point) => Some(point),
                ResumeMerge::Conflict | ResumeMerge::KeepLocal => None,
            })
        });
        let mut request = pin!(request);
        let mut deadline = pin!(timeout);
        let result = poll_fn(|cx| {
            if let Poll::Ready(result) = request.as_mut().poll(cx) {
                Poll::Ready(result.ok().flatten())
            } else {
                deadline.as_mut().poll(cx).map(|_| None)
            }
        })
        .await;
        if let Some(point) = result
            && scope.valid()
        {
            resume_point(&detail.video.parts, detail.requested.part, point).unwrap_or(local)
        } else {
            local
        }
    }

    pub fn track_watch(&self, detail: &Detail, part: NonZeroU32) -> Option<Tracker> {
        Some(Tracker {
            session: WatchSession::default(),
            target: self.watch_target(detail, part)?,
            seeks: 0,
            client: self.clone(),
        })
    }
}

fn resume_point(
    parts: &[app_core::VideoPart],
    fixed: Option<NonZeroU32>,
    point: WatchPoint,
) -> Option<(NonZeroU32, Duration)> {
    let part = parts
        .iter()
        .find(|p| p.cid == point.cid && fixed.is_none_or(|n| p.number == n))?;
    let position = match point.progress {
        WatchProgress::Completed if fixed.is_none() => {
            let index = parts.iter().position(|p| p.cid == point.cid)?;
            return Some((
                parts.get(index + 1).or_else(|| parts.first())?.number,
                Duration::ZERO,
            ));
        }
        WatchProgress::Completed => Duration::ZERO,
        WatchProgress::At(position) if part.duration.is_none_or(|length| position <= length) => {
            position
        }
        _ => return None,
    };
    Some((part.number, position))
}

pub struct Tracker {
    session: WatchSession,
    target: Target,
    seeks: u64,
    client: Client,
}

impl Tracker {
    pub fn sought(&mut self) {
        self.seeks = self.seeks.saturating_add(1);
        self.session.suspend();
    }

    pub fn observe(
        &mut self,
        phase: &Phase,
        position: Option<Duration>,
        duration: Duration,
        speed: f64,
    ) {
        if !self.target.scope.valid() {
            self.session.suspend();
            return;
        }
        if let Some(season) = &mut self.target.season
            && season.duration.is_zero()
        {
            season.duration = duration;
        }
        if let Some(point) =
            self.session
                .observe_position(Instant::now(), phase, position, self.seeks, speed)
        {
            self.report(point);
        }
    }

    pub fn flush(&mut self) {
        if let Some(point) = self.session.flush() {
            self.report(point);
        }
    }

    fn report(&self, progress: WatchProgress) {
        let target = &self.target;
        if !target.scope.valid() {
            return;
        }
        let season = match target.season {
            Some(season) => {
                let Some(beat) = self.session.heartbeat(season) else {
                    return;
                };
                Some(beat)
            }
            None => None,
        };
        let report = WatchReport {
            season,
            bvid: target.bvid.clone(),
            aid: target.aid,
            point: WatchPoint {
                cid: target.cid,
                progress,
            },
        };
        let scope = target.scope.clone();
        let client = self.client.clone();
        let pending = self.client.watch.reports.force_send(Box::new(move |app| {
            if let Err(error) = post(app, &client, scope, report) {
                log::warn!("watch progress sync failed ({})", error.diagnostic());
            }
        }));
        if !matches!(pending, Ok(None)) {
            log::warn!("watch progress queue saturated");
        }
    }
}

fn post(
    app: &Application,
    client: &Client,
    scope: Scope,
    report: WatchReport,
) -> Result<(), RequestError> {
    if !scope.allowed(app)? {
        return Ok(());
    }
    app.report_watch(scope.uid, &report)?;
    if !scope.valid() {
        return Ok(());
    }
    let remote = app.read_watch_point(
        scope.uid,
        &report.bvid,
        report.point.cid,
        report.season.map(|s| s.target),
    )?;
    if let Some(point) = remote.filter(|p| same_checkpoint(*p, report.point)) {
        client.save(move |app| {
            if scope.current(app)? {
                app.history()
                    .map_err(|_| crate::failure())?
                    .save_synced_resume(scope.uid, &report.bvid, point)
                    .map_err(|_| crate::failure())?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::HistoryMode;
    use app_core::VideoPart;

    #[test]
    fn privacy_changes_revoke_outstanding_reports_without_reusing_an_old_grant() {
        let prefs = Preferences::default();
        assert!(!prefs.watch_sync);
        let permission = Permission::default();
        assert!(permission.capture().is_none());
        let mut prefs = Preferences {
            watch_sync: true,
            ..prefs
        };
        for mode in [HistoryMode::Paused, HistoryMode::Disabled] {
            permission.set(prefs.remember() && prefs.watch_sync);
            let queued = permission.capture().unwrap();
            prefs.history_mode = mode;
            permission.set(prefs.remember() && prefs.watch_sync);
            assert!(permission.capture().is_none());
            prefs.history_mode = HistoryMode::Remember;
            permission.set(true);
            assert!(!queued.load(Ordering::Acquire));
            assert!(permission.capture().unwrap().load(Ordering::Acquire));
        }
    }

    #[test]
    fn remote_progress_has_to_match_the_clip_and_requested_part() {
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
            resume_point(&parts, None, point),
            Some((parts[1].number, Duration::from_secs(30)))
        );
        assert_eq!(resume_point(&parts, Some(parts[0].number), point), None);
        point.progress = WatchProgress::At(Duration::from_secs(61));
        assert_eq!(resume_point(&parts, None, point), None);
        point.progress = WatchProgress::Completed;
        assert_eq!(
            resume_point(&parts, None, point),
            Some((parts[0].number, Duration::ZERO))
        );
        point.cid = NonZeroU64::new(3).unwrap();
        assert_eq!(resume_point(&parts, None, point), None);
    }
}
