use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

use media_core::{playback::Status, time::Instant};

#[derive(Clone, Default)]
pub struct OutputGate(Arc<OutputGateState>);

#[derive(Default)]
struct OutputGateState {
    levels: Mutex<Option<async_channel::Sender<f32>>>,
    muted: AtomicBool,
    video_hidden: AtomicBool,
}

impl OutputGate {
    pub fn subscribe_levels(&self) -> async_channel::Receiver<f32> {
        let (tx, rx) = async_channel::bounded(1);
        *self.0.levels.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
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
        self.0.muted.store(muted, Ordering::Release);
    }

    pub fn set_video_visible(&self, visible: bool) {
        self.0.video_hidden.store(!visible, Ordering::Release);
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
}

pub struct Update<F> {
    pub status: Option<Status>,
    pub frame: Option<F>,
}

impl<F> Default for Update<F> {
    fn default() -> Self {
        Self { status: None, frame: None }
    }
}

struct PendingUpdate<F> {
    update: Update<F>,
    attempt: Option<Instant>,
}

impl<F> Default for PendingUpdate<F> {
    fn default() -> Self {
        Self { update: Update::default(), attempt: None }
    }
}

pub struct Updates<F> {
    changed: Option<async_channel::Receiver<()>>,
    latest: Arc<Mutex<PendingUpdate<F>>>,
}

pub struct Reporter<F> {
    changed: async_channel::Sender<()>,
    latest: Arc<Mutex<PendingUpdate<F>>>,
}

impl<F> Clone for Reporter<F> {
    fn clone(&self) -> Self {
        Self {
            changed: self.changed.clone(),
            latest: self.latest.clone(),
        }
    }
}

impl<F> Updates<F> {
    pub fn channel() -> (Self, Reporter<F>) {
        let (sender, changed) = async_channel::bounded(1);
        let latest = Arc::new(Mutex::new(PendingUpdate::default()));
        let reporter = Reporter { changed: sender, latest: latest.clone() };
        (Self { changed: Some(changed), latest }, reporter)
    }

    pub fn limit_recovery(&mut self, _deadline: Instant) {}

    pub async fn next(&mut self) -> Option<Update<F>> {
        loop {
            self.changed.as_ref()?.recv().await.ok()?;
            let PendingUpdate { update, .. } =
                std::mem::take(&mut *self.latest.lock().unwrap_or_else(PoisonError::into_inner));
            if update.status.is_some() || update.frame.is_some() {
                return Some(update);
            }
        }
    }
}

impl<F> Drop for Updates<F> {
    fn drop(&mut self) {
        self.changed = None;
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
