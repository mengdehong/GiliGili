use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use app_core::network::{Priority, ReadContext};
use async_channel::{Receiver, Sender};
use reqwest::{Client, ResponseBuilderExt, blocking::Request};
use tokio::task::{AbortHandle, JoinSet};

use super::{Cooldowns, HttpError, REQUEST_TIMEOUT, Retry, retry_error, retry_status};

type Reply = Result<http::Response<Arc<[u8]>>, HttpError>;

#[derive(Clone)]
pub(super) struct Reads(Sender<Submission>);

struct Submission {
    query: Query,
    reader: Reader,
}

struct Reader {
    context: ReadContext,
    limit: u64,
    reply: mpsc::Sender<Reply>,
}

#[derive(PartialEq, Eq)]
pub(super) enum Generation {
    Asset(u64),
    Api(u64),
}

pub(super) struct Query {
    pub request: Request,
    pub client: Arc<Client>,
    pub retry: Retry,
    pub limit: u64,
    pub generation: Generation,
    pub allow_not_found: bool,
}

impl Query {
    fn matches(&self, other: &Self) -> bool {
        self.generation == other.generation
            && Arc::ptr_eq(&self.client, &other.client)
            && self.retry == other.retry
            && self.allow_not_found == other.allow_not_found
            && self.request.url() == other.request.url()
            && self.request.timeout() == other.request.timeout()
            && self.request.headers() == other.request.headers()
    }
}

enum JobState {
    Pending,
    Running { task: AbortHandle, attempt: u8 },
    WaitingRetry { attempts: u8, ready_at: Instant },
}

struct Job {
    query: Query,
    readers: Vec<Reader>,
    state: JobState,
}

impl Job {
    fn priority(&self) -> Option<Priority> {
        self.readers
            .iter()
            .filter(|reader| !reader.context.cancelled())
            .map(|reader| reader.context.effective_priority())
            .max()
    }

    fn finish(self, result: Reply) {
        for reader in self.readers {
            let reply = if reader.context.cancelled() {
                Err(HttpError::Cancelled)
            } else if result
                .as_ref()
                .is_ok_and(|response| response.body().len() as u64 > reader.limit)
            {
                Err(HttpError::InvalidResponse)
            } else {
                result.clone()
            };
            let _ = reader.reply.send(reply);
        }
    }
}

impl Reads {
    pub(super) fn new(cooldowns: Arc<Mutex<Cooldowns>>) -> Result<Self, String> {
        let (send, recv) = async_channel::bounded(128);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "无法初始化请求调度。")?;
        std::thread::Builder::new()
            .name("http-reads".into())
            .spawn(move || {
                runtime.block_on(Queue::new(cooldowns).run(recv));
            })
            .map_err(|_| "无法启动请求调度。")?;
        Ok(Self(send))
    }

    pub(super) fn get(&self, query: Query, context: ReadContext) -> Reply {
        if context.cancelled() {
            return Err(HttpError::Cancelled);
        }
        let (reply, receive) = mpsc::channel();
        let reader = Reader { context, limit: query.limit, reply };
        self.0
            .send_blocking(Submission { query, reader })
            .map_err(|_| HttpError::Transport)?;
        receive.recv().unwrap_or(Err(HttpError::Transport))
    }
}

struct Queue {
    cooldowns: Arc<Mutex<Cooldowns>>,
    jobs: Vec<Job>,
    running: JoinSet<Attempt>,
    next_retry: Instant,
    change_tx: Sender<()>,
    changes: Receiver<()>,
}

enum Attempt {
    Done(Reply),
    Retry(Duration),
}

const RETRY_SPACING: Duration = Duration::from_millis(100);
const RETRY_INTERVAL: Duration = Duration::from_millis(40);

impl Queue {
    fn new(cooldowns: Arc<Mutex<Cooldowns>>) -> Self {
        let (change_tx, changes) = async_channel::bounded(1);
        Self {
            cooldowns,
            jobs: Vec::new(),
            running: JoinSet::new(),
            next_retry: Instant::now(),
            change_tx,
            changes,
        }
    }

    async fn run(mut self, recv: Receiver<Submission>) {
        loop {
            let retry_pending = self.jobs.iter().any(|job| match job.state {
                JobState::WaitingRetry { .. } => true,
                JobState::Pending | JobState::Running { .. } => false,
            });
            tokio::select! {
                item = recv.recv() => {
                    let Ok(item) = item else { break };
                    self.submit(item);
                    while let Ok(item) = recv.try_recv() {
                        self.submit(item);
                    }
                }
                Some(completed) = self.running.join_next_with_id(), if !self.running.is_empty() => {
                    let (id, attempt) = completed.unwrap_or_else(|error| {
                        (error.id(), Attempt::Done(Err(HttpError::Transport)))
                    });
                    self.complete(id, attempt);
                }
                _ = self.changes.recv(), if !self.jobs.is_empty() => {}
                _ = tokio::time::sleep(RETRY_INTERVAL), if retry_pending => {}
            }
            self.cancel_abandoned();
            self.dispatch();
        }
    }

    fn complete(&mut self, id: tokio::task::Id, outcome: Attempt) {
        let Some(index) = self.jobs.iter().position(|job| match &job.state {
            JobState::Running { task, .. } => task.id() == id,
            JobState::Pending | JobState::WaitingRetry { .. } => false,
        }) else {
            return;
        };
        let job = &mut self.jobs[index];
        let attempt = match std::mem::replace(&mut job.state, JobState::Pending) {
            JobState::Running { attempt, .. } => attempt,
            other @ (JobState::Pending | JobState::WaitingRetry { .. }) => {
                job.state = other;
                return;
            }
        };
        match outcome {
            Attempt::Done(Err(HttpError::InvalidResponse))
                if job.readers.iter().any(|r| r.limit > job.query.limit) =>
            {
                job.query.limit = job.readers.iter().map(|r| r.limit).max().unwrap_or_default();
                let prior = attempt.saturating_sub(1);
                job.state = if prior == 0 {
                    JobState::Pending
                } else {
                    JobState::WaitingRetry { attempts: prior, ready_at: Instant::now() }
                };
            }
            Attempt::Done(result) => self.jobs.remove(index).finish(result),
            Attempt::Retry(delay) => {
                let backoff = job.query.retry.delay * (1 << attempt.saturating_sub(1).min(3));
                job.state = JobState::WaitingRetry {
                    attempts: attempt,
                    ready_at: Instant::now() + delay.max(backoff),
                };
            }
        }
    }

    fn cancel_abandoned(&mut self) {
        self.jobs.retain_mut(|job| {
            job.readers.retain(|reader| {
                if reader.context.cancelled() {
                    let _ = reader.reply.send(Err(HttpError::Cancelled));
                    false
                } else {
                    true
                }
            });
            if !job.readers.is_empty() {
                return true;
            }
            match &job.state {
                JobState::Running { task, .. } => task.abort(),
                JobState::Pending | JobState::WaitingRetry { .. } => {}
            }
            false
        });
    }

    fn submit(&mut self, item: Submission) {
        item.reader.context.notify_on_change(&self.change_tx);
        if let Some(job) = self.jobs.iter_mut().find(|job| job.query.matches(&item.query)) {
            match job.state {
                JobState::Pending | JobState::WaitingRetry { .. } => {
                    job.query.limit = job.query.limit.max(item.query.limit);
                }
                JobState::Running { .. } => {}
            }
            job.readers.push(item.reader);
        } else {
            self.jobs.push(Job {
                query: item.query,
                readers: vec![item.reader],
                state: JobState::Pending,
            });
        }
    }

    fn next(&self, now: Instant, active: usize) -> Option<usize> {
        self.jobs
            .iter()
            .enumerate()
            .filter_map(|(index, job)| {
                let ready = match job.state {
                    JobState::Pending => true,
                    JobState::WaitingRetry { ready_at, .. } => now >= ready_at && now >= self.next_retry,
                    JobState::Running { .. } => false,
                };
                if !ready {
                    return None;
                }
                let priority = job.priority()?;
                (active < priority.concurrency()).then_some((priority, std::cmp::Reverse(index)))
            })
            .max()
            .map(|(_, index)| index.0)
    }

    fn dispatch(&mut self) {
        while let Some(index) = self.next(Instant::now(), self.running.len()) {
            let job = &mut self.jobs[index];
            if let Err(error) = super::check_cooldown(&self.cooldowns, job.query.request.url()) {
                self.jobs.remove(index).finish(Err(error));
                continue;
            }
            let prior_attempts = match job.state {
                JobState::Pending => 0,
                JobState::WaitingRetry { attempts, .. } => {
                    self.next_retry = Instant::now() + RETRY_SPACING;
                    attempts
                }
                JobState::Running { .. } => continue,
            };
            let query = &job.query;
            let request = query
                .client
                .get(query.request.url().clone())
                .headers(query.request.headers().clone())
                .timeout(query.request.timeout().copied().unwrap_or(REQUEST_TIMEOUT));
            let task = self.running.spawn(fetch(
                request,
                query.request.url().clone(),
                query.limit,
                prior_attempts < query.retry.count,
                query.allow_not_found,
                self.cooldowns.clone(),
            ));
            job.state = JobState::Running { task, attempt: prior_attempts + 1 };
        }
    }
}

async fn fetch(
    request: reqwest::RequestBuilder,
    url: url::Url,
    limit: u64,
    retry: bool,
    allow_not_found: bool,
    cooldowns: Arc<Mutex<Cooldowns>>,
) -> Attempt {
    let response = match request.send().await {
        Ok(response) => response,
        Err(error) if retry && retry_error(&url, &error) => return Attempt::Retry(Duration::ZERO),
        Err(error) => return Attempt::Done(Err(error.into())),
    };
    if retry
        && let Some(delay) = retry_status(&url, response.url(), response.status(), response.headers())
    {
        return Attempt::Retry(delay);
    }
    if !(allow_not_found && response.status() == reqwest::StatusCode::NOT_FOUND)
        && let Err(error) = super::check_response_status(
            &cooldowns,
            response.url(),
            response.status(),
            response.headers(),
        )
    {
        return Attempt::Done(Err(error));
    }
    Attempt::Done(buffer(response, limit, allow_not_found).await)
}

async fn buffer(mut response: reqwest::Response, limit: u64, allow_not_found: bool) -> Reply {
    let status = response.status();
    let mut body = Vec::new();
    if status.is_success() || (allow_not_found && status == reqwest::StatusCode::NOT_FOUND) {
        if response.content_length().is_some_and(|size| size > limit) {
            return Err(HttpError::InvalidResponse);
        }
        while let Some(chunk) = response.chunk().await? {
            if (body.len() + chunk.len()) as u64 > limit {
                return Err(HttpError::InvalidResponse);
            }
            body.extend_from_slice(&chunk);
        }
    }
    let mut reply = http::Response::builder()
        .url(response.url().clone())
        .status(status)
        .version(response.version())
        .body(Arc::from(body))
        .map_err(|_| HttpError::InvalidResponse)?;
    *reply.headers_mut() = std::mem::take(response.headers_mut());
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::network::ReadScope;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
    };

    fn queue() -> Queue {
        Queue::new(Arc::default())
    }

    fn submission(url: &str, priority: Priority) -> (Submission, mpsc::Receiver<Reply>) {
        let (reply, receive) = mpsc::channel();
        let mut context = ReadContext::default();
        context.priority = priority;
        static CLIENT: std::sync::LazyLock<Arc<Client>> = std::sync::LazyLock::new(|| {
            crate::ensure_tls_provider();
            Arc::new(Client::builder().no_proxy().build().unwrap())
        });
        let query = Query {
            request: Request::new(reqwest::Method::GET, url.parse().unwrap()),
            client: CLIENT.clone(),
            retry: Retry { count: 1, delay: Duration::ZERO },
            limit: 16,
            generation: Generation::Api(0),
            allow_not_found: false,
        };
        (
            Submission {
                query,
                reader: Reader { context, reply, limit: 16 },
            },
            receive,
        )
    }

    #[test]
    fn opening_a_prefetch_promotes_the_queued_read_without_resubmitting() {
        let mut queue = queue();
        let scope = ReadScope::default();
        let (mut item, _reply) = submission("https://api.bilibili.com/x/a", Priority::Background);
        item.reader.context = scope.context(Priority::Background);
        queue.submit(item);
        assert_eq!(queue.next(Instant::now(), 6), None);
        scope.promote(Priority::Cover);
        assert!(queue.changes.try_recv().is_ok());
        assert_eq!(queue.next(Instant::now(), 5), Some(0));
        assert_eq!(queue.next(Instant::now(), 6), None);
        scope.promote(Priority::Interactive);
        assert!(queue.changes.try_recv().is_ok());
        assert_eq!(queue.next(Instant::now(), 6), Some(0));
        assert_eq!(queue.next(Instant::now(), 10), None);
        drop(scope);
        assert!(queue.changes.try_recv().is_ok());
        assert_eq!(queue.next(Instant::now(), 0), None);
    }

    #[test]
    fn higher_priority_subscribers_promote_only_matching_requests() {
        let mut queue = queue();
        let url = "https://api.bilibili.com/x/a";
        let scope = ReadScope::default();
        queue.submit(submission(url, Priority::Background).0);
        queue.submit(submission("https://api.bilibili.com/x/b", Priority::Interactive).0);
        let mut first = submission(url, Priority::Playback).0;
        first.reader.context = scope.context(Priority::Playback);
        queue.submit(first);
        assert_eq!(queue.jobs.len(), 2);
        assert_eq!(queue.next(Instant::now(), 10), Some(0));
        drop(scope);
        queue.cancel_abandoned();
        assert_eq!(queue.next(Instant::now(), 10), None);
        assert_eq!(queue.next(Instant::now(), 6), Some(1));

        let mut other = submission(url, Priority::Interactive).0;
        other.query.generation = Generation::Api(1);
        queue.submit(other);
        let mut other = submission(url, Priority::Interactive).0;
        other
            .query
            .request
            .headers_mut()
            .insert(reqwest::header::COOKIE, "user=1".parse().unwrap());
        queue.submit(other);
        let mut other = submission(url, Priority::Interactive).0;
        crate::ensure_tls_provider();
        other.query.client = Arc::new(Client::builder().no_proxy().build().unwrap());
        queue.submit(other);
        let mut other = submission(url, Priority::Interactive).0;
        other.query.retry.delay = Duration::from_millis(100);
        queue.submit(other);
        assert_eq!(queue.jobs.len(), 6);
    }

    #[test]
    fn simultaneous_readers_share_bytes_but_keep_individual_limits_and_cancellation() {
        let mut queue = queue();
        let scope = ReadScope::default();
        let mut consumers = Vec::new();
        for i in 0..8 {
            let (mut item, receive) = submission("https://example.org/a", Priority::Cover);
            if i == 0 {
                item.reader.context = scope.context(Priority::Cover);
            } else if i == 1 {
                item.query.limit = 1;
                item.reader.limit = 1;
            }
            queue.submit(item);
            consumers.push(receive);
        }
        assert_eq!(queue.jobs.len(), 1);
        drop(scope);
        queue.cancel_abandoned();
        let bytes: Arc<[u8]> = Arc::from([1, 2]);
        queue.jobs.pop().unwrap().finish(Ok(http::Response::new(bytes.clone())));
        for (i, receive) in consumers.into_iter().enumerate() {
            let result = receive.try_recv().unwrap();
            match i {
                0 => assert!(matches!(result, Err(HttpError::Cancelled))),
                1 => assert!(matches!(result, Err(HttpError::InvalidResponse))),
                _ => assert!(Arc::ptr_eq(result.unwrap().body(), &bytes)),
            }
        }
        assert!(queue.jobs.is_empty());
    }

    #[test]
    fn retry_spacing_does_not_delay_new_playback() {
        let mut queue = queue();
        queue.submit(submission("https://example.org/a", Priority::Cover).0);
        queue.submit(submission("https://example.org/b", Priority::Cover).0);
        let now = Instant::now();
        for job in &mut queue.jobs {
            job.state = JobState::WaitingRetry { attempts: 1, ready_at: now };
        }
        queue.next_retry = now + RETRY_SPACING;
        assert_eq!(queue.next(now, 0), None);
        assert_eq!(queue.next(queue.next_retry, 0), Some(0));
        queue.submit(submission("https://example.org/play", Priority::Playback).0);
        assert_eq!(queue.next(Instant::now(), 0), Some(2));
    }

    #[test]
    fn job_state_handles_limit_upgrade_and_retry_backoff_transitions() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut queue = queue();
            let (first, _rx1) = submission("https://example.org/item", Priority::Interactive);
            queue.submit(first);
            let task = queue.running.spawn(std::future::pending::<Attempt>());
            let id = task.id();
            queue.jobs[0].state = JobState::Running { task, attempt: 1 };

            let (mut larger, _rx2) = submission("https://example.org/item", Priority::Interactive);
            larger.query.limit = 64;
            larger.reader.limit = 64;
            queue.submit(larger);
            assert_eq!(queue.jobs[0].query.limit, 16);

            queue.complete(id, Attempt::Done(Err(HttpError::InvalidResponse)));
            assert_eq!(queue.jobs[0].query.limit, 64);
            assert!(matches!(queue.jobs[0].state, JobState::Pending));

            let task = queue.running.spawn(std::future::pending::<Attempt>());
            let id = task.id();
            queue.jobs[0].state = JobState::Running { task, attempt: 1 };
            queue.complete(id, Attempt::Retry(Duration::from_millis(200)));
            let ready_at = match queue.jobs[0].state {
                JobState::WaitingRetry { attempts: 1, ready_at } => ready_at,
                JobState::Pending | JobState::Running { .. } | JobState::WaitingRetry { .. } => {
                    panic!("expected waiting retry state")
                }
            };
            assert_eq!(queue.next(ready_at - Duration::from_millis(1), 0), None);
            assert_eq!(queue.next(ready_at, 0), Some(0));
        });
    }

    #[test]
    fn leaving_the_last_page_interrupts_an_unfinished_http_body() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/pending", listener.local_addr().unwrap());
        let reads = Reads::new(Arc::default()).unwrap();
        let scope = ReadScope::default();
        let (mut item, receive) = submission(&url, Priority::Interactive);
        item.reader.context = scope.context(Priority::Interactive);
        reads.0.send_blocking(item).unwrap();
        let (mut socket, _) = listener.accept().unwrap();
        let timeout = Duration::from_secs(4);
        socket.set_read_timeout(Some(timeout)).unwrap();
        let mut input = BufReader::new(&socket);
        let mut line = String::new();
        while !line.ends_with("\r\n\r\n") {
            assert_ne!(input.read_line(&mut line).unwrap(), 0);
        }
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n1")
            .unwrap();
        drop(scope);
        assert!(matches!(receive.recv_timeout(timeout).unwrap(), Err(HttpError::Cancelled)));
        let mut byte = [0];
        match socket.read(&mut byte) {
            Ok(count) => assert_eq!(count, 0),
            Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset),
        }
    }

    mod property_tests {
        use super::*;
        use proptest::prelude::*;

        fn priority_strategy() -> impl Strategy<Value = Priority> {
            prop_oneof![
                Just(Priority::Background),
                Just(Priority::Cover),
                Just(Priority::Interactive),
                Just(Priority::Playback),
            ]
        }

        #[derive(Clone, Debug)]
        struct JobSpec {
            priority: Priority,
            cancelled: bool,
            retry_offset_ms: Option<u64>,
        }

        fn job_spec_strategy() -> impl Strategy<Value = JobSpec> {
            (priority_strategy(), any::<bool>(), prop::option::of(0u64..=500u64)).prop_map(
                |(priority, cancelled, retry_offset_ms)| JobSpec {
                    priority,
                    cancelled,
                    retry_offset_ms,
                },
            )
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 128,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn queue_next_matches_priority_fifo_and_injected_instant_schedule(
                specs in prop::collection::vec(job_spec_strategy(), 1..=14),
                next_retry_ms in 0u64..=300u64,
                query_ms in 0u64..=600u64,
                extra_ms in 0u64..=300u64,
                active_a in 0usize..=14usize,
                active_b in 0usize..=14usize,
            ) {
                let base = Instant::now();
                let mut queue = queue();
                queue.next_retry = base + Duration::from_millis(next_retry_ms);
                let mut scopes = Vec::new();
                for (i, spec) in specs.iter().enumerate() {
                    let (mut item, _rx) =
                        submission(&format!("https://example.org/{i}"), spec.priority);
                    let scope = ReadScope::default();
                    item.reader.context = scope.context(spec.priority);
                    if spec.cancelled {
                        scope.cancel();
                    }
                    scopes.push(scope);
                    queue.submit(item);
                    if let Some(offset) = spec.retry_offset_ms {
                        queue.jobs[i].state = JobState::WaitingRetry {
                            attempts: 1,
                            ready_at: base + Duration::from_millis(offset),
                        };
                    }
                }

                let now = base + Duration::from_millis(query_ms);
                let later = now + Duration::from_millis(extra_ms);
                let (lo_active, hi_active) = if active_a <= active_b {
                    (active_a, active_b)
                } else {
                    (active_b, active_a)
                };

                let expected = specs
                    .iter()
                    .enumerate()
                    .filter_map(|(index, spec)| {
                        if spec.cancelled {
                            return None;
                        }
                        if let Some(offset) = spec.retry_offset_ms {
                            let ready_at = base + Duration::from_millis(offset);
                            if now < ready_at || now < queue.next_retry {
                                return None;
                            }
                        }
                        (lo_active < spec.priority.concurrency())
                            .then_some((spec.priority, std::cmp::Reverse(index)))
                    })
                    .max()
                    .map(|(_, rev)| rev.0);

                let actual = queue.next(now, lo_active);
                prop_assert_eq!(actual, expected);

                if queue.next(now, hi_active).is_some() {
                    prop_assert!(actual.is_some());
                }
                if actual.is_some() {
                    prop_assert!(queue.next(later, lo_active).is_some());
                }
            }

            #[test]
            fn matching_pending_submissions_coalesce_and_keep_max_limit(
                limits in prop::collection::vec(1u64..=10_000u64, 1..=8),
                priorities in prop::collection::vec(priority_strategy(), 1..=8),
            ) {
                let mut queue = queue();
                let mut max_limit = 0u64;
                let mut max_priority = Priority::Background;
                let count = limits.len().min(priorities.len());
                for i in 0..count {
                    let (mut item, _rx) = submission("https://example.org/shared", priorities[i]);
                    item.query.limit = limits[i];
                    item.reader.limit = limits[i];
                    max_limit = max_limit.max(limits[i]);
                    max_priority = max_priority.max(priorities[i]);
                    queue.submit(item);
                }
                prop_assert_eq!(queue.jobs.len(), 1);
                prop_assert_eq!(queue.jobs[0].query.limit, max_limit);
                prop_assert_eq!(queue.jobs[0].priority(), Some(max_priority));
            }
        }
    }
}
