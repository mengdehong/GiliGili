use std::{
    pin::pin,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::Thread,
    time::Duration,
};

use crate::time::Instant;

use async_io::Timer;
use futures_util::future::{Either, select};
use super::{Phase, Status, stream};

const START_WATCHDOG: Duration = stream::START_TIMEOUT.saturating_add(Duration::from_secs(3));

#[derive(Clone, Default)]
pub struct OutputGate(Arc<OutputGateState>);

#[derive(Default)]
struct OutputGateState {
    levels: Mutex<Option<async_channel::Sender<f32>>>,
    muted: AtomicBool,
    video_hidden: AtomicBool,
    worker: OnceLock<Thread>,
}

impl OutputGate {
    fn set(&self, flag: &AtomicBool, value: bool) {
        if flag.swap(value, Ordering::Release) != value
            && let Some(worker) = self.0.worker.get()
        {
            worker.unpark();
        }
    }

    pub fn subscribe_levels(&self) -> async_channel::Receiver<f32> {
        let (tx, rx) = async_channel::bounded(1);
        *self.0.levels.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
        if let Some(worker) = self.0.worker.get() {
            worker.unpark();
        }
        rx
    }

    pub fn levels_requested(&self) -> bool {
        self.0
            .levels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|tx| !tx.is_closed())
    }

    pub fn publish_level(&self, level: f32) {
        if let Some(tx) = self.0.levels.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            let _ = tx.try_send(level);
        }
    }

    pub fn set_muted(&self, muted: bool) {
        self.set(&self.0.muted, muted);
    }

    pub fn set_video_visible(&self, visible: bool) {
        self.set(&self.0.video_hidden, !visible);
    }

    pub fn video_visible(&self) -> bool {
        !self.0.video_hidden.load(Ordering::Acquire)
    }

    pub fn same_player(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn muted(&self) -> bool {
        self.0.muted.load(Ordering::Acquire)
    }

    pub fn wake_worker_on_change(&self, worker: Thread) {
        let _ = self.0.worker.set(worker);
    }
}

pub struct Update<F> {
    pub status: Option<Status>,
    pub frame: Option<F>,
}

struct PendingUpdate<F> {
    update: Update<F>,
    attempt: Option<Instant>,
}

enum Startup {
    Waiting,
    Watching(Timer),
    Recovering(Timer),
    Finished,
}

pub struct Updates<F> {
    changed: Option<async_channel::Receiver<()>>,
    latest: Arc<Mutex<PendingUpdate<F>>>,
    startup: Startup,
    wake_on_close: Option<Thread>,
}

pub struct Reporter<F> {
    changed: async_channel::Sender<()>,
    latest: Arc<Mutex<PendingUpdate<F>>>,
}

impl<F> Updates<F> {
    pub fn channel() -> (Self, Reporter<F>) {
        let (sender, changed) = async_channel::bounded(1);
        let latest = Arc::new(Mutex::new(PendingUpdate::default()));
        let reporter = Reporter { changed: sender, latest: latest.clone() };
        (
            Self {
                changed: Some(changed),
                latest,
                startup: Startup::Waiting,
                wake_on_close: None,
            },
            reporter,
        )
    }

    pub fn limit_recovery(&mut self, deadline: Instant) {
        self.startup = Startup::Recovering(Timer::at(deadline));
    }

    pub fn wake_worker_on_close(&mut self, worker: Thread) {
        self.wake_on_close = Some(worker);
    }

    fn close(&mut self) {
        self.changed = None;
        if let Some(worker) = self.wake_on_close.take() {
            worker.unpark();
        }
    }

    pub async fn next(&mut self) -> Option<Update<F>> {
        loop {
            let changed = self.changed.as_ref()?.recv();
            let received = match &mut self.startup {
                Startup::Watching(deadline) => match select(pin!(changed), deadline).await {
                    Either::Left((result, _)) => Some(result),
                    Either::Right(_) => None,
                },
                Startup::Recovering(deadline) => match select(deadline, pin!(changed)).await {
                    Either::Left(_) => None,
                    Either::Right((result, _)) => Some(result),
                },
                Startup::Waiting | Startup::Finished => Some(changed.await),
            };
            let Some(received) = received else {
                let message = if matches!(self.startup, Startup::Recovering(_)) {
                    stream::CONNECTION_TIMEOUT_MESSAGE.to_owned()
                } else {
                    stream::StreamError::Timeout.to_string()
                };
                self.close();
                self.startup = Startup::Finished;
                return Some(Update {
                    status: Some(Status { phase: Phase::Failed(message), ..Status::default() }),
                    frame: None,
                });
            };
            received.ok()?;
            let PendingUpdate { update, attempt } =
                std::mem::take(&mut *self.latest.lock().unwrap_or_else(PoisonError::into_inner));
            if update
                .status
                .as_ref()
                .is_some_and(|status| match (&self.startup, &status.phase) {
                    (_, Phase::Loading) | (Startup::Recovering(_), Phase::Buffering) => false,
                    (Startup::Recovering(_), Phase::Playing) => status.confirmed_position.is_some(),
                    _ => true,
                })
            {
                self.startup = Startup::Finished;
            } else if let Some(attempt) = attempt {
                let expires = attempt + START_WATCHDOG;
                match &mut self.startup {
                    Startup::Waiting => self.startup = Startup::Watching(Timer::at(expires)),
                    Startup::Watching(deadline) => deadline.set_at(expires),
                    Startup::Recovering(_) | Startup::Finished => {}
                }
            }
            if update.status.is_some() || update.frame.is_some() {
                return Some(update);
            }
        }
    }
}

impl<F> Drop for Updates<F> {
    fn drop(&mut self) {
        self.close();
    }
}

impl<F> Reporter<F> {
    pub fn is_closed(&self) -> bool {
        self.changed.is_closed()
    }

    pub fn close(&self) {
        self.changed.close();
    }

    pub fn discard(&self) {
        let pending = {
            let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
            self.close();
            std::mem::take(&mut *latest)
        };
        drop(pending);
    }

    pub fn begin_attempt(&self) {
        let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_closed() {
            return;
        }
        latest.attempt = Some(Instant::now());
        let _ = self.changed.try_send(());
    }

    pub fn discard_frame(&self) {
        let frame = self
            .latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .update
            .frame
            .take();
        drop(frame);
    }

    pub fn publish(&self, status: Option<Status>, frame: Option<F>) {
        if status.is_none() && frame.is_none() {
            return;
        }
        let previous_frame = {
            let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
            if self.is_closed() {
                return;
            }
            if status.is_some() {
                latest.update.status = status;
            }
            frame.and_then(|frame| latest.update.frame.replace(frame))
        };
        let _ = self.changed.try_send(());
        drop(previous_frame);
    }
}

impl<F> Default for Update<F> {
    fn default() -> Self {
        Self { status: None, frame: None }
    }
}

impl<F> Default for PendingUpdate<F> {
    fn default() -> Self {
        Self { update: Update::default(), attempt: None }
    }
}

impl<F> Clone for Reporter<F> {
    fn clone(&self) -> Self {
        Self {
            changed: self.changed.clone(),
            latest: self.latest.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;

    #[test]
    fn watchdog_arms_only_after_the_worker_begins_an_attempt() {
        let (mut updates, reporter) = Updates::<()>::channel();
        assert!(updates.next().now_or_never().is_none());
        assert!(matches!(updates.startup, Startup::Waiting));

        reporter.begin_attempt();

        assert!(updates.next().now_or_never().is_none());
        assert!(matches!(updates.startup, Startup::Watching(_)));
    }

    #[test]
    fn stalled_start_reports_one_failure_and_closes_the_reporter() {
        let (mut updates, reporter) = Updates::<()>::channel();
        updates.startup = Startup::Watching(Timer::at(Instant::now()));

        let update = updates.next().now_or_never().unwrap().unwrap();
        assert!(matches!(
            update.status.unwrap().phase,
            Phase::Failed(message) if message == stream::StreamError::Timeout.to_string()
        ));
        assert!(reporter.is_closed());
        assert!(updates.next().now_or_never().unwrap().is_none());
    }

    #[test]
    fn discarding_a_reporter_removes_queued_and_future_updates() {
        let (mut updates, reporter) = Updates::<()>::channel();
        let status = Status { phase: Phase::Playing, ..Status::default() };

        reporter.publish(Some(status.clone()), None);
        reporter.discard();
        reporter.begin_attempt();
        reporter.publish(Some(status), None);

        assert!(updates.next().now_or_never().unwrap().is_none());
        assert!(reporter.latest.lock().unwrap().attempt.is_none());
        assert!(reporter.latest.lock().unwrap().update.status.is_none());
    }

    #[test]
    fn recovery_deadline_survives_buffering_and_new_attempts() {
        let (mut updates, reporter) = Updates::<()>::channel();
        updates.limit_recovery(Instant::now() + Duration::from_secs(1));
        reporter.begin_attempt();
        reporter.publish(Some(Status { phase: Phase::Buffering, ..Status::default() }), None);
        let buffering = updates.next().now_or_never().unwrap().unwrap();
        assert!(matches!(buffering.status.unwrap().phase, Phase::Buffering));
        assert!(matches!(updates.startup, Startup::Recovering(_)));
        updates.limit_recovery(Instant::now());
        reporter.begin_attempt();
        reporter.publish(Some(Status { phase: Phase::Buffering, ..Status::default() }), None);
        let failure = updates.next().now_or_never().unwrap().unwrap();
        assert!(matches!(
            failure.status.unwrap().phase,
            Phase::Failed(message) if message == stream::CONNECTION_TIMEOUT_MESSAGE
        ));
        assert!(reporter.is_closed());
    }

    #[test]
    fn new_candidate_renews_startup_and_a_ready_status_disarms_it() {
        let (mut updates, reporter) = Updates::<()>::channel();
        updates.startup = Startup::Watching(Timer::at(Instant::now()));

        reporter.begin_attempt();
        assert!(updates.next().now_or_never().is_none());
        reporter.publish(Some(Status { phase: Phase::Playing, ..Status::default() }), None);

        let update = updates.next().now_or_never().unwrap().unwrap();
        assert!(matches!(update.status.unwrap().phase, Phase::Playing));
        assert!(matches!(updates.startup, Startup::Finished));
        assert!(!reporter.is_closed());
    }
}
