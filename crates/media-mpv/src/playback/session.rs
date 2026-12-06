use std::{
    io,
    sync::{Condvar, Mutex},
    thread::{JoinHandle, Thread, ThreadId},
};

use media_core::playback::Reporter;

#[derive(Default)]
pub(super) struct SessionSlot {
    state: Mutex<State>,
    released: Condvar,
}

#[derive(Default)]
struct State {
    active: Option<Session>,
    native: bool,
    stopping: Vec<JoinHandle<()>>,
}

struct Session {
    reporter: Reporter,
    worker: JoinHandle<()>,
}

impl Session {
    fn owns(&self, thread: ThreadId) -> bool {
        self.worker.thread().id() == thread
    }
}

impl SessionSlot {
    pub(super) fn replace(
        &self,
        reporter: Reporter,
        spawn: impl FnOnce() -> io::Result<JoinHandle<()>>,
    ) -> io::Result<Thread> {
        let mut state = self.state.lock().unwrap();
        let worker = spawn()?;
        let thread = worker.thread().clone();
        self.retire(&mut state);
        state.active = Some(Session { reporter, worker });
        Ok(thread)
    }

    pub(super) fn acquire(&self, reporter: &Reporter) -> Option<NativeSession<'_>> {
        let mut state = self
            .released
            .wait_while(self.state.lock().unwrap(), |state| {
                state.native && !reporter.is_closed()
            })
            .unwrap();
        if reporter.is_closed() {
            return None;
        }
        state.native = true;
        Some(NativeSession(self))
    }

    pub(super) fn is_running(&self, thread: ThreadId) -> bool {
        self.state
            .lock()
            .unwrap()
            .active
            .as_ref()
            .is_some_and(|session| session.owns(thread) && !session.reporter.is_closed())
    }

    pub(super) fn stop(&self, thread: ThreadId) {
        let mut state = self.state.lock().unwrap();
        if state
            .active
            .as_ref()
            .is_some_and(|session| session.owns(thread))
        {
            self.retire(&mut state);
        }
    }

    pub(super) fn wait_for_stopped(&self) {
        let stopping = std::mem::take(&mut self.state.lock().unwrap().stopping);
        for worker in stopping {
            let _ = worker.join();
        }
    }

    fn retire(&self, state: &mut State) {
        state.stopping.retain(|worker| !worker.is_finished());
        if let Some(Session { reporter, worker }) = state.active.take() {
            reporter.discard();
            worker.thread().unpark();
            if !worker.is_finished() {
                state.stopping.push(worker);
            }
            self.released.notify_all();
        }
    }
}

pub(super) struct NativeSession<'a>(&'a SessionSlot);

impl Drop for NativeSession<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().native = false;
        self.0.released.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{Arc, mpsc},
        thread,
        time::Duration,
    };

    use media_core::playback::Updates;

    use super::SessionSlot;

    #[test]
    fn a_replaced_waiter_exits_without_acquiring_the_native_slot() {
        let slot = Arc::new(SessionSlot::default());
        let (_first_updates, first) = Updates::channel();
        let (first_started, started) = mpsc::channel();
        let (release, hold) = mpsc::channel();
        let first_thread = slot
            .replace(first.clone(), || {
                let slot = slot.clone();
                thread::Builder::new().spawn(move || {
                    let _native = slot.acquire(&first).unwrap();
                    first_started.send(()).unwrap();
                    let _ = hold.recv();
                })
            })
            .unwrap();
        let deadline = Duration::from_secs(2);
        started.recv_timeout(deadline).unwrap();

        let (_second_updates, second) = Updates::channel();
        let (second_result, result) = mpsc::channel();
        slot.replace(second.clone(), || {
            let slot = slot.clone();
            thread::Builder::new().spawn(move || {
                let native = slot.acquire(&second);
                second_result.send(native.is_some()).unwrap();
            })
        })
        .unwrap();

        let (_latest_updates, latest) = Updates::channel();
        let (latest_result, latest_acquired) = mpsc::channel();
        let latest_thread = slot
            .replace(latest.clone(), || {
                let slot = slot.clone();
                thread::Builder::new().spawn(move || {
                    let native = slot.acquire(&latest);
                    latest_result.send(native.is_some()).unwrap();
                })
            })
            .unwrap();

        assert!(!result.recv_timeout(deadline).unwrap());
        assert!(latest_acquired.try_recv().is_err());
        assert!(!slot.is_running(first_thread.id()));
        slot.stop(first_thread.id());
        assert!(slot.is_running(latest_thread.id()));
        release.send(()).unwrap();
        assert!(latest_acquired.recv_timeout(deadline).unwrap());
        slot.stop(latest_thread.id());
        slot.wait_for_stopped();
    }
}
