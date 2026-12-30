use std::{
    future::{Future, poll_fn},
    pin::{Pin, pin},
    task::{Context, Poll},
    time::Duration,
};

pub use app_core::network::Priority;
use app_core::network::{ReadContext, ReadScope};
use gpui_kit::{BackgroundExecutor, Task};

struct Permit(async_channel::Sender<()>);

impl Drop for Permit {
    fn drop(&mut self) {
        let _ = self.0.try_send(());
    }
}

struct Slots {
    tx: async_channel::Sender<()>,
    rx: async_channel::Receiver<()>,
}

async fn background_slot() -> Option<Permit> {
    static SLOTS: std::sync::LazyLock<Slots> = std::sync::LazyLock::new(|| {
        let workers = if cfg!(target_arch = "wasm32") {
            4
        } else {
            std::thread::available_parallelism().map_or(2, usize::from)
        };
        let count = workers.saturating_sub(1).clamp(1, Priority::Cover.concurrency());
        let (tx, rx) = async_channel::bounded(count);
        for _ in 0..count {
            let _ = tx.try_send(());
        }
        Slots { tx, rx }
    });
    SLOTS.rx.recv().await.ok()?;
    Some(Permit(SLOTS.tx.clone()))
}

pub async fn load_image<T>(context: ReadContext, read: impl FnOnce() -> Option<T>) -> Option<T> {
    let _slot = background_slot().await?;
    if context.cancelled() {
        return None;
    }
    context.run(read)
}

pub struct ReadTask<T> {
    task: Task<T>,
    _scope: ReadScope,
}

impl<T: 'static> ReadTask<T> {
    pub async fn within(self, executor: &BackgroundExecutor, limit: Duration) -> Option<T>
    where
        T: Unpin,
    {
        let mut request = pin!(self);
        let mut deadline = pin!(executor.timer(limit));
        poll_fn(|cx| match request.as_mut().poll(cx) {
            Poll::Ready(result) => Poll::Ready(Some(result)),
            Poll::Pending if deadline.as_mut().poll(cx).is_ready() => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        })
        .await
    }

    pub fn ready(value: T) -> Self {
        Self {
            task: Task::ready(value),
            _scope: ReadScope::default(),
        }
    }
}

impl<T: Unpin + 'static> Future for ReadTask<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        Pin::new(&mut self.task).poll(cx)
    }
}

pub trait ReadExecutor {
    fn spawn_read<T: Send + 'static>(
        &self,
        priority: Priority,
        read: impl Future<Output = T> + Send + 'static,
    ) -> ReadTask<T>;
}

impl ReadExecutor for BackgroundExecutor {
    fn spawn_read<T: Send + 'static>(
        &self,
        priority: Priority,
        read: impl Future<Output = T> + Send + 'static,
    ) -> ReadTask<T> {
        let scope = ReadScope::default();
        let context = scope.context(priority);
        let priority = match priority {
            Priority::Playback => gpui::Priority::High,
            Priority::Interactive | Priority::Cover => gpui::Priority::Medium,
            Priority::Background => gpui::Priority::Low,
        };
        let task = self.spawn_with_priority(priority, async move {
            let _slot = if context.priority <= Priority::Cover {
                background_slot().await
            } else {
                None
            };
            let mut read = pin!(read);
            poll_fn(|cx| context.run(|| read.as_mut().poll(cx))).await
        });
        ReadTask { task, _scope: scope }
    }
}
