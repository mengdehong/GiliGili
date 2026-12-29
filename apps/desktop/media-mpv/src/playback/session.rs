use std::{
    collections::HashMap,
    io,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle, Thread, ThreadId},
    time::Duration,
};

use media_core::playback::{Phase, StartupStage, Status};
use media_output::Reporter;

use super::{Job, WorkerConfig};

const IDLE_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Default)]
pub(super) struct Sessions(Mutex<HashMap<u64, Arc<SessionSlot>>>);

impl Sessions {
    pub(super) fn get(&self, window_id: u64) -> Arc<SessionSlot> {
        let mut slots = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        slots.retain(|_, slot| Arc::strong_count(slot) > 1);
        slots.entry(window_id).or_default().clone()
    }

    pub(super) fn wait_for_stopped(&self) {
        let slots: Vec<_> = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        for slot in slots {
            slot.wait_for_stopped();
        }
    }
}

#[derive(Default)]
pub(super) struct SessionSlot {
    state: Mutex<State>,
    changed: Condvar,
}

#[cfg(test)]
pub(super) enum RecordedGain {
    Property(f64),
    Filter(String),
}

#[derive(Default)]
struct State {
    active: Option<Session>,
    native_owner: Option<ThreadId>,
    stopping: Vec<JoinHandle<()>>,
    #[cfg(test)]
    last_gain: Option<RecordedGain>,
}

enum WorkerActivity {
    IdleWarm,
    Queued(Job),
    Running { reporter: Arc<Reporter>, next: Option<Job> },
}

struct Session {
    config: WorkerConfig,
    activity: WorkerActivity,
    worker: JoinHandle<()>,
}

impl Session {
    fn is_busy(&self) -> bool {
        match &self.activity {
            WorkerActivity::IdleWarm => false,
            WorkerActivity::Queued(_) | WorkerActivity::Running { .. } => true,
        }
    }

    fn owns(&self, reporter: &Arc<Reporter>) -> bool {
        match &self.activity {
            WorkerActivity::IdleWarm => false,
            WorkerActivity::Queued(job) => Arc::ptr_eq(&job.reporter, reporter),
            WorkerActivity::Running { reporter: current, next } => {
                Arc::ptr_eq(current, reporter)
                    || next.as_ref().is_some_and(|job| Arc::ptr_eq(&job.reporter, reporter))
            }
        }
    }

    fn has_pending_job(&self) -> bool {
        match &self.activity {
            WorkerActivity::Queued(_) | WorkerActivity::Running { next: Some(_), .. } => true,
            WorkerActivity::IdleWarm | WorkerActivity::Running { next: None, .. } => false,
        }
    }

    fn cancel(&mut self) {
        let was_running = match std::mem::replace(&mut self.activity, WorkerActivity::IdleWarm) {
            WorkerActivity::IdleWarm => false,
            WorkerActivity::Queued(job) => {
                job.reporter.discard();
                true
            }
            WorkerActivity::Running { reporter, next } => {
                reporter.discard();
                if let Some(job) = next {
                    job.reporter.discard();
                }
                true
            }
        };
        if was_running {
            self.worker.thread().unpark();
        }
    }

    fn enqueue(&mut self, job: Job) {
        let mode_switch = job.options.mode_switch;
        let was_running = matches!(self.activity, WorkerActivity::Running { .. });
        self.cancel();
        self.activity = if was_running && mode_switch {
            let reporter = job.reporter.clone();
            WorkerActivity::Running { reporter, next: Some(job) }
        } else {
            WorkerActivity::Queued(job)
        };
    }

    fn take_mode_switch(&mut self) -> Option<Job> {
        match &mut self.activity {
            WorkerActivity::Running { next, .. } => next.take_if(|job| job.options.mode_switch),
            WorkerActivity::IdleWarm | WorkerActivity::Queued(_) => None,
        }
    }

    fn take_next(&mut self) -> Option<Job> {
        let job = match std::mem::replace(&mut self.activity, WorkerActivity::IdleWarm) {
            WorkerActivity::Queued(job) => Some(job),
            WorkerActivity::Running { next, .. } => next,
            WorkerActivity::IdleWarm => None,
        };
        if let Some(job) = job {
            self.activity = WorkerActivity::Running { reporter: job.reporter.clone(), next: None };
            Some(job)
        } else {
            None
        }
    }

    fn fail_current(&mut self, message: String) {
        let reporter = match std::mem::replace(&mut self.activity, WorkerActivity::IdleWarm) {
            WorkerActivity::IdleWarm => None,
            WorkerActivity::Queued(job) => Some(job.reporter),
            WorkerActivity::Running { reporter, next } => {
                if let Some(job) = next {
                    job.reporter.close();
                }
                Some(reporter)
            }
        };
        if let Some(reporter) = reporter {
            reporter.publish(Some(Status { phase: Phase::Failed(message), ..Status::default() }), None);
            reporter.close();
        }
    }

    fn close_current(&mut self) {
        match std::mem::replace(&mut self.activity, WorkerActivity::IdleWarm) {
            WorkerActivity::IdleWarm => {}
            WorkerActivity::Queued(job) => job.reporter.close(),
            WorkerActivity::Running { reporter, next } => {
                reporter.close();
                if let Some(job) = next {
                    job.reporter.close();
                }
            }
        }
    }
}

impl State {
    fn worker(&mut self, id: ThreadId) -> Option<&mut Session> {
        self.active
            .as_mut()
            .filter(|session| session.worker.thread().id() == id)
    }

    fn retire(&mut self) {
        self.stopping.retain(|worker| !worker.is_finished());
        if let Some(mut session) = self.active.take() {
            session.cancel();
            self.stopping.push(session.worker);
        }
    }
}

impl SessionSlot {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    pub(super) fn worker_id(&self) -> Option<ThreadId> {
        self.lock().active.as_ref().map(|session| session.worker.thread().id())
    }

    #[cfg(test)]
    pub(super) fn record_last_gain(&self, gain: Option<RecordedGain>) {
        self.lock().last_gain = gain;
    }

    #[cfg(test)]
    pub(super) fn take_last_gain(&self) -> Option<RecordedGain> {
        self.lock().last_gain.take()
    }

    pub(super) fn dispatch(
        self: &Arc<Self>,
        config: WorkerConfig,
        job: Option<Job>,
    ) -> io::Result<Thread> {
        let mut state = self.lock();
        if let Some(session) = &mut state.active {
            if job.is_none() && session.is_busy() {
                return Ok(session.worker.thread().clone());
            }
            if session.config.compatible(&config) {
                if let Some(job) = job {
                    if let Some(trace) = config.trace {
                        trace.mark(StartupStage::WorkerReused);
                    }
                    session.enqueue(job);
                    self.changed.notify_all();
                }
                return Ok(session.worker.thread().clone());
            }
        }
        let slot = self.clone();
        let init = config.clone();
        let worker = thread::Builder::new().name("giligili-player".into()).spawn(move || {
            let Some(_native) = slot.acquire() else {
                return;
            };
            if let Err(message) = super::run(&slot, init) {
                let mut state = slot.lock();
                if let Some(session) = state.worker(thread::current().id()) {
                    session.fail_current(message);
                    state.retire();
                }
            }
        })?;
        let thread = worker.thread().clone();
        state.retire();
        state.active = Some(Session {
            config,
            activity: job.map_or(WorkerActivity::IdleWarm, WorkerActivity::Queued),
            worker,
        });
        self.changed.notify_all();
        Ok(thread)
    }

    fn acquire(&self) -> Option<NativeSession<'_>> {
        let id = thread::current().id();
        let mut state = self
            .changed
            .wait_while(self.lock(), |state| {
                state.native_owner.is_some() && state.worker(id).is_some()
            })
            .unwrap_or_else(PoisonError::into_inner);
        state.worker(id)?;
        state.native_owner = Some(id);
        Some(NativeSession { slot: self, owner: id })
    }

    pub(super) fn take_mode_switch(&self) -> Option<Job> {
        self.lock().worker(thread::current().id())?.take_mode_switch()
    }

    pub(super) fn next(&self) -> Option<Job> {
        let id = thread::current().id();
        let (mut state, _) = self
            .changed
            .wait_timeout_while(self.lock(), IDLE_TIMEOUT, |state| {
                state.worker(id).is_some_and(|session| !session.has_pending_job())
            })
            .unwrap_or_else(PoisonError::into_inner);
        let job = state.worker(id)?.take_next();
        if job.is_none() {
            state.retire();
        }
        job
    }

    pub(super) fn is_running(&self, reporter: &Arc<Reporter>) -> bool {
        !reporter.is_closed()
            && self
                .lock()
                .active
                .as_ref()
                .is_some_and(|session| session.owns(reporter))
    }

    pub(super) fn stop(&self, reporter: &Arc<Reporter>) {
        let mut state = self.lock();
        if let Some(session) = &mut state.active
            && session.owns(reporter)
        {
            if session.config.reusable() {
                session.cancel();
            } else {
                state.retire();
            }
            self.changed.notify_all();
        }
    }

    pub(super) fn wait_for_stopped(&self) {
        let stopping = {
            let mut state = self.lock();
            if state.active.as_ref().is_some_and(|session| !session.is_busy()) {
                state.retire();
                self.changed.notify_all();
            }
            std::mem::take(&mut state.stopping)
        };
        for worker in stopping {
            let _ = worker.join();
        }
    }
}

struct NativeSession<'a> {
    slot: &'a SessionSlot,
    owner: ThreadId,
}

impl Drop for NativeSession<'_> {
    fn drop(&mut self) {
        let mut state = self.slot.lock();
        if state.native_owner == Some(self.owner) {
            state.native_owner = None;
        }
        if let Some(session) = state.worker(self.owner) {
            session.close_current();
            state.retire();
        }
        self.slot.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::{
        MpvBackend,
        tests::{online, video, video_options},
    };
    use media_output::Backend;

    #[test]
    fn a_replaced_waiter_exits_without_acquiring_the_native_slot() {
        let backend = MpvBackend::default();
        let video = video();
        let slot = backend.sessions.get(0);
        slot.lock().native_owner = Some(thread::current().id());
        let start = |seconds| {
            let mut options = video_options(true);
            options.output.buffer.seconds = seconds;
            backend
                .start(online(video.path()), String::new(), options, "test")
                .unwrap()
        };
        let (old, _old_updates) = start(12);
        let (superseded, _superseded_updates) = start(24);
        let (latest, _updates) = start(36);
        drop(old);
        assert!(!superseded.is_running());
        assert!(latest.is_running());
        let (joined, result) = std::sync::mpsc::channel();
        thread::scope(|scope| {
            scope.spawn(|| {
                slot.wait_for_stopped();
                let _ = joined.send(());
            });
            let retired = result.recv_timeout(Duration::from_secs(3));
            slot.lock().native_owner = None;
            slot.changed.notify_all();
            assert!(retired.is_ok());
        });
        drop(superseded);
        assert!(latest.is_running());
        drop(latest);
        backend.wait_for_stopped_players();
    }
}
