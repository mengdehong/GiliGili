use std::{
    collections::BTreeSet,
    num::NonZeroU64,
    sync::{OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};

use app_core::{
    RequestError,
    space::relations::{RelationBatchResult, RelationEdit},
};

use super::SpaceClient;
use crate::bilibili::{
    http_error,
    network::{CooldownReason, HttpError},
};

const QUEUE_CAPACITY: usize = 16;
const WRITE_INTERVAL: Duration = Duration::from_secs(1);
const MAX_BATCH_RETRY_DELAY: Duration = Duration::from_secs(30);

struct Write {
    client: SpaceClient,
    owner: NonZeroU64,
    edit: RelationEdit,
    answer: mpsc::Sender<Result<(), WriteError>>,
}

pub(super) enum WriteError {
    Request(RequestError),
    Cooldown(CooldownReason, Duration),
}

impl WriteError {
    pub(super) fn into_request_error(self) -> RequestError {
        match self {
            Self::Request(error) => error,
            Self::Cooldown(reason, delay) => http_error(HttpError::Cooldown(reason, delay)),
        }
    }
}

impl From<RequestError> for WriteError {
    fn from(error: RequestError) -> Self {
        Self::Request(error)
    }
}

impl From<HttpError> for WriteError {
    fn from(error: HttpError) -> Self {
        match error {
            HttpError::Cooldown(reason, delay) => Self::Cooldown(reason, delay),
            _ => Self::Request(http_error(error)),
        }
    }
}

pub(super) fn enqueue(
    client: &SpaceClient,
    owner: NonZeroU64,
    edit: RelationEdit,
) -> Result<(), WriteError> {
    static QUEUE: OnceLock<Result<mpsc::SyncSender<Write>, RequestError>> = OnceLock::new();
    let queue = QUEUE.get_or_init(start_queue).as_ref().map_err(Clone::clone)?;
    let (answer, response) = mpsc::channel();
    let stopped = || RequestError::Retryable("关注关系操作队列已停止，请稍后重试。".into());
    queue
        .send(Write { client: client.clone(), owner, edit, answer })
        .map_err(|_| stopped())?;
    response.recv().map_err(|_| stopped())?
}

fn start_queue() -> Result<mpsc::SyncSender<Write>, RequestError> {
    let (queue, writes) = mpsc::sync_channel::<Write>(QUEUE_CAPACITY);
    thread::Builder::new()
        .name("bilibili-relation-writes".into())
        .spawn(move || {
            let mut last_finished: Option<Instant> = None;
            for write in writes {
                if let Some(last) = last_finished {
                    thread::sleep(WRITE_INTERVAL.saturating_sub(last.elapsed()));
                }
                let result = write.client.write_relation(write.owner, write.edit);
                last_finished = Some(Instant::now());
                let _ = write.answer.send(result);
            }
        })
        .map_err(|error| {
            eprintln!("Bilibili relationship write queue: {error}");
            RequestError::Retryable("无法启动关注关系操作队列。".into())
        })?;
    Ok(queue)
}

pub(super) fn run_batch(
    targets: BTreeSet<NonZeroU64>,
    mut retry_limited: bool,
    mut write: impl FnMut(NonZeroU64) -> Result<(), WriteError>,
    wait: impl Fn(Duration),
) -> RelationBatchResult {
    let mut batch = RelationBatchResult::default();
    for uid in targets {
        let mut result = write(uid);
        if let Err(WriteError::Cooldown(CooldownReason::RateLimited, delay)) = result
            && retry_limited
            && delay <= MAX_BATCH_RETRY_DELAY
        {
            retry_limited = false;
            wait(delay);
            result = write(uid);
        }
        match result {
            Ok(()) => batch.completed.push((uid, Ok(()))),
            Err(error @ WriteError::Cooldown(..)) => {
                batch.paused = Some(error.into_request_error());
                break;
            }
            Err(WriteError::Request(error)) if error.needs_sign_in() => {
                batch.paused = Some(error);
                break;
            }
            Err(WriteError::Request(error)) => batch.completed.push((uid, Err(error))),
        }
    }
    batch
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn retries_one_rate_limited_write_and_pauses_on_the_next_limit() {
        let first = NonZeroU64::MIN;
        let second = first.saturating_add(1);
        let third = second.saturating_add(1);
        let fourth = third.saturating_add(1);
        let delay = Duration::from_secs(7);
        let waited = Cell::new(None);
        let mut calls = Vec::new();
        let batch = run_batch(
            [first, second, third, fourth].into(),
            true,
            |uid| {
                calls.push(uid);
                if calls.len() == 2 || uid == third {
                    Err(WriteError::Cooldown(CooldownReason::RateLimited, delay))
                } else {
                    Ok(())
                }
            },
            |delay| waited.set(Some(delay)),
        );

        assert_eq!(calls, [first, second, second, third]);
        assert_eq!(waited.get(), Some(delay));
        assert_eq!(
            batch.completed.iter().map(|(uid, _)| *uid).collect::<Vec<_>>(),
            [first, second]
        );
        assert!(batch.completed.iter().all(|(_, result)| result.is_ok()));
        assert!(batch.paused.is_some());
    }

    #[test]
    fn pauses_without_retrying_risk_control_or_long_cooldowns() {
        let first = NonZeroU64::MIN;
        for (reason, delay) in [
            (CooldownReason::RiskControl, Duration::from_secs(5)),
            (CooldownReason::RateLimited, MAX_BATCH_RETRY_DELAY + Duration::from_secs(1)),
        ] {
            let waited = Cell::new(false);
            let mut calls = Vec::new();
            let batch = run_batch(
                [first, first.saturating_add(1)].into(),
                true,
                |uid| {
                    calls.push(uid);
                    Err(WriteError::Cooldown(reason, delay))
                },
                |_| waited.set(true),
            );

            assert_eq!(calls, [first]);
            assert!(!waited.get());
            assert!(batch.completed.is_empty());
            assert!(batch.paused.is_some());
        }
    }
}
