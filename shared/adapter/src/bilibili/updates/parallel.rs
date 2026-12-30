use std::{
    fs::{self, File},
    io::{self, Read, Write},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc, mpsc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use reqwest::{StatusCode, blocking::Response, header};
use sha2::{Digest, Sha256};

use super::{DownloadError, DownloadOutcome, DownloadProgress, Package, Source, verify_digest};
use crate::media_http::is_identity;

const WORKERS: usize = 8;
const PART_SIZE: u64 = if cfg!(test) { 4096 } else { 2 * 1024 * 1024 };
const ATTEMPTS: usize = 4;
const PART_TIMEOUT: Duration = Duration::from_secs(20);
const RACE_AFTER: Duration = if cfg!(test) {
    Duration::from_millis(30)
} else {
    Duration::from_secs(1)
};
const CANCEL_INTERVAL: Duration = if cfg!(test) {
    Duration::from_millis(10)
} else {
    Duration::from_millis(100)
};
const RETRY_BASE_MS: u64 = if cfg!(test) { 20 } else { 500 };
const BUFFER_SIZE: usize = 64 * 1024;

fn retry_wait(delay: Duration) -> Duration {
    if cfg!(test) { delay / 10 } else { delay }
}

pub(super) struct Cache {
    dir: PathBuf,
    _lock: File,
}

impl Cache {
    pub(super) fn open(root: &Path, package: &Package) -> io::Result<Self> {
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join("download.lock"))?;
        let start = Instant::now();
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) if start.elapsed() < PART_TIMEOUT => {
                    thread::sleep(CANCEL_INTERVAL)
                }
                Err(error) => return Err(error.into()),
            }
        }
        let parent = root.join("parts");
        fs::create_dir_all(&parent)?;
        let hash: String = package.sha256.iter().map(|b| format!("{b:02x}")).collect();
        let dir = parent.join(format!("{hash}-{}-{PART_SIZE}", package.size));
        for entry in fs::read_dir(&parent)? {
            let entry = entry?;
            if entry.path() != dir && entry.file_type()?.is_dir() {
                fs::remove_dir_all(entry.path())?;
            }
        }
        fs::create_dir_all(&dir)?;
        Ok(Self { dir, _lock: lock })
    }

    pub(super) fn clear(&self) -> io::Result<()> {
        fs::remove_dir_all(&self.dir)
    }

    fn part(&self, start: u64) -> PathBuf {
        self.dir.join(start.to_string())
    }
}

pub(super) enum Transfer {
    Finished(DownloadOutcome),
    Single(Vec<usize>),
}

impl From<io::Error> for DownloadError {
    fn from(error: io::Error) -> Self {
        Self::File(error)
    }
}

fn matches_range(response: &Response, range: Range<u64>, total: u64) -> bool {
    let Some(last) = range.end.checked_sub(1) else {
        return false;
    };
    let Some(expected_len) = range.end.checked_sub(range.start) else {
        return false;
    };
    let expected = format!("bytes {}-{last}/{total}", range.start);
    response.status() == StatusCode::PARTIAL_CONTENT
        && is_identity(response.headers())
        && response
            .headers()
            .get(header::CONTENT_RANGE)
            .map(|value| value.as_bytes())
            == Some(expected.as_bytes())
        && response.content_length().is_none_or(|size| size == expected_len)
}

enum PartState {
    Pending,
    Downloading { lane: usize, started: Instant },
    Raced { lanes: Vec<usize> },
    Complete,
}

impl PartState {
    fn is_pending(&self) -> bool {
        match self {
            Self::Pending => true,
            Self::Downloading { .. } | Self::Raced { .. } | Self::Complete => false,
        }
    }

    fn can_race(&self, lane: usize, now: Instant) -> bool {
        match *self {
            Self::Downloading { lane: active, started } => {
                active != lane && now.duration_since(started) >= RACE_AFTER
            }
            Self::Pending | Self::Raced { .. } | Self::Complete => false,
        }
    }

    fn assign(&mut self, lane: usize, now: Instant) {
        match std::mem::replace(self, Self::Pending) {
            Self::Pending => *self = Self::Downloading { lane, started: now },
            Self::Downloading { lane: first, .. } => {
                *self = Self::Raced { lanes: vec![first, lane] };
            }
            Self::Raced { mut lanes } => {
                lanes.push(lane);
                *self = Self::Raced { lanes };
            }
            Self::Complete => *self = Self::Complete,
        }
    }

    fn release(&mut self, lane: usize, now: Instant) {
        match std::mem::replace(self, Self::Pending) {
            Self::Pending => {}
            Self::Downloading { lane: active, started } => {
                if active != lane {
                    *self = Self::Downloading { lane: active, started };
                }
            }
            Self::Raced { mut lanes } => {
                lanes.retain(|&active| active != lane);
                match lanes.as_slice() {
                    [] => *self = Self::Pending,
                    [remaining] => {
                        *self = Self::Downloading { lane: *remaining, started: now };
                    }
                    _ => *self = Self::Raced { lanes },
                }
            }
            Self::Complete => *self = Self::Complete,
        }
    }
}

struct Part {
    path: PathBuf,
    range: Range<u64>,
    file: Option<File>,
    state: PartState,
    complete: Arc<AtomicBool>,
}

impl Part {
    fn append(&mut self, offset: u64, bytes: &[u8]) -> io::Result<u64> {
        let Some(delta) = self.range.start.checked_sub(offset) else {
            return Ok(0);
        };
        let Ok(skip) = usize::try_from(delta) else {
            return Ok(0);
        };
        let Some(bytes) = bytes.get(skip..) else {
            return Ok(0);
        };
        if bytes.is_empty() {
            return Ok(0);
        }
        let file = match &mut self.file {
            Some(file) => file,
            None => self
                .file
                .insert(File::options().create(true).append(true).open(&self.path)?),
        };
        file.write_all(bytes)?;
        self.range.start = self.range.start.saturating_add(bytes.len() as u64);
        if self.range.is_empty() {
            self.file = None;
            self.state = PartState::Complete;
            self.complete.store(true, Ordering::Relaxed);
        }
        Ok(bytes.len() as u64)
    }
}

enum Event {
    Bytes(u64, Vec<u8>),
    Done(Attempt),
}

enum Attempt {
    Complete,
    Superseded,
    Unsupported,
    Failed(String),
    Retry(Option<Duration>),
}

struct Window {
    limit: usize,
    successes: usize,
}

impl Window {
    fn record(&mut self, success: bool) {
        if !success {
            self.limit = (self.limit / 2).max(1);
            self.successes = 0;
        } else {
            self.successes += 1;
            if self.successes >= self.limit {
                self.limit = (self.limit + 1).min(WORKERS);
                self.successes = 0;
            }
        }
    }
}

pub(super) fn download(
    sources: &[Source],
    package: &Package,
    cache: &Cache,
    output: &mut File,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(DownloadProgress),
    open: impl Fn(&Source, &str, Duration) -> Result<Response, String> + Send + Sync + 'static,
) -> Result<Transfer, DownloadError> {
    let size = package.size;
    let mut parts = Vec::new();
    let mut received = 0;
    for start in (0..size).step_by(PART_SIZE as usize) {
        let end = (start + PART_SIZE).min(size);
        let path = cache.part(start);
        let len = match fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() && m.len() <= end - start => m.len(),
            Ok(m) if m.is_file() => {
                File::create(&path)?;
                0
            }
            Ok(_) => return Err(io::Error::other("分片缓存无效。").into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
            Err(e) => return Err(e.into()),
        };
        received += len;
        if start + len < end {
            parts.push(Part {
                path,
                range: start + len..end,
                file: None,
                state: PartState::Pending,
                complete: Arc::default(),
            });
        }
    }
    progress(DownloadProgress::Starting { received });
    let result = transfer(sources, parts, size, cancelled, progress, open, received)?;
    if let Some(result) = result {
        return Ok(result);
    }
    progress(DownloadProgress::Verifying);
    assemble(package, cache, output, cancelled)
}

enum LaneState {
    Active { ready_at: Instant, failures: usize },
    Unsupported,
    Failed(String),
}

struct Lane {
    window: Window,
    active: usize,
    state: LaneState,
}

impl Lane {
    fn new(now: Instant) -> Self {
        Self {
            window: Window { limit: 1, successes: 0 },
            active: 0,
            state: LaneState::Active { ready_at: now, failures: 0 },
        }
    }

    fn is_available(&self) -> bool {
        match self.state {
            LaneState::Active { .. } => true,
            LaneState::Unsupported | LaneState::Failed(_) => false,
        }
    }

    fn can_schedule(&self, now: Instant) -> bool {
        match self.state {
            LaneState::Active { ready_at, .. } => self.active < self.window.limit && ready_at <= now,
            LaneState::Unsupported | LaneState::Failed(_) => false,
        }
    }

    fn record_complete(&mut self) {
        self.window.record(true);
        match &mut self.state {
            LaneState::Active { failures, .. } => *failures = 0,
            LaneState::Unsupported | LaneState::Failed(_) => {}
        }
    }

    fn mark_unsupported(&mut self) {
        match self.state {
            LaneState::Active { .. } => self.state = LaneState::Unsupported,
            LaneState::Unsupported | LaneState::Failed(_) => {}
        }
    }

    fn mark_failed(&mut self, source_name: &str, message: &str) {
        match self.state {
            LaneState::Active { .. } => {
                self.state = LaneState::Failed(format!("{source_name}：{message}"));
            }
            LaneState::Unsupported | LaneState::Failed(_) => {}
        }
    }

    fn retry(&mut self, source_name: &str, delay: Option<Duration>, now: Instant) {
        self.window.record(false);
        match &mut self.state {
            LaneState::Active { ready_at, failures } => {
                *failures += 1;
                if *failures >= ATTEMPTS || delay.is_some_and(|d| d > Duration::from_secs(30)) {
                    self.state = LaneState::Failed(format!("{source_name}：下载中断，请稍后重试。"));
                } else {
                    let shift = u32::try_from(failures.saturating_sub(1)).unwrap_or(u32::MAX).min(16);
                    let backoff = Duration::from_millis(RETRY_BASE_MS.saturating_mul(1u64 << shift));
                    let delay = delay.map(retry_wait).unwrap_or_default();
                    *ready_at = (*ready_at).max(now + backoff.max(delay));
                }
            }
            LaneState::Unsupported | LaneState::Failed(_) => {}
        }
    }
}

fn assignment(lanes: &[Lane], parts: &[Part], now: Instant) -> Option<(usize, usize)> {
    let pending = parts.iter().position(|part| part.state.is_pending());
    lanes
        .iter()
        .enumerate()
        .filter(|(_, lane)| lane.can_schedule(now))
        .filter_map(|(source, _)| {
            let index =
                pending.or_else(|| parts.iter().position(|part| part.state.can_race(source, now)))?;
            Some((source, index))
        })
        .min_by_key(|&(source, _)| lanes.get(source).map_or(usize::MAX, |lane| lane.active))
}

fn transfer(
    sources: &[Source],
    mut parts: Vec<Part>,
    size: u64,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(DownloadProgress),
    open: impl Fn(&Source, &str, Duration) -> Result<Response, String> + Send + Sync + 'static,
    mut received: u64,
) -> Result<Option<Transfer>, DownloadError> {
    let mut schedule = Instant::now();
    let mut lanes: Vec<_> = sources.iter().map(|_| Lane::new(schedule)).collect();
    let open = Arc::new(open);
    let (tx, rx) = mpsc::sync_channel(WORKERS);
    loop {
        if cancelled() {
            return Ok(Some(Transfer::Finished(DownloadOutcome::Cancelled)));
        }
        if received == size {
            return Ok(None);
        }
        let mut running = lanes.iter().map(|lane| lane.active).sum::<usize>();
        while running < WORKERS && Instant::now() >= schedule {
            let now = Instant::now();
            let Some((i, j)) = assignment(&lanes, &parts, now) else {
                schedule = now + CANCEL_INTERVAL;
                break;
            };
            let Some(part) = parts.get_mut(j) else {
                break;
            };
            let Some(lane) = lanes.get_mut(i) else {
                break;
            };
            let Some(source) = sources.get(i).cloned() else {
                break;
            };
            part.state.assign(i, now);
            lane.active += 1;
            running += 1;
            let range = part.range.clone();
            let open = open.clone();
            let tx = tx.clone();
            let complete = part.complete.clone();
            thread::Builder::new()
                .name("giligili-update-part".into())
                .spawn(move || {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        fetch_part(
                            range,
                            size,
                            |header| open(&source, header, PART_TIMEOUT),
                            |offset, bytes| {
                                !complete.load(Ordering::Relaxed)
                                    && tx.send((i, j, Event::Bytes(offset, bytes))).is_ok()
                            },
                        )
                    }))
                    .unwrap_or_else(|_| {
                        eprintln!("[giligili] update parallel worker panicked");
                        Attempt::Failed("下载线程已停止。".into())
                    });
                    let _ = tx.send((i, j, Event::Done(result)));
                })?;
        }
        if running == 0 && lanes.iter().all(|lane| !lane.is_available()) {
            let mut single = Vec::new();
            let mut failures = Vec::new();
            for (index, lane) in lanes.iter().enumerate() {
                match &lane.state {
                    LaneState::Unsupported => single.push(index),
                    LaneState::Failed(message) => failures.push(message.as_str()),
                    LaneState::Active { .. } => {}
                }
            }
            if !single.is_empty() {
                return Ok(Some(Transfer::Single(single)));
            }
            return Err(DownloadError::Source(failures.join(" ")));
        }
        let Ok((i, j, event)) = rx.recv_timeout(CANCEL_INTERVAL) else {
            continue;
        };
        let Some(part) = parts.get_mut(j) else {
            continue;
        };
        let result = match event {
            Event::Bytes(offset, bytes) => {
                let written = part.append(offset, &bytes)?;
                if written != 0 {
                    received += written;
                    progress(DownloadProgress::Downloading { received });
                }
                continue;
            }
            Event::Done(result) => result,
        };
        let now = Instant::now();
        schedule = now;
        part.state.release(i, now);
        let Some(lane) = lanes.get_mut(i) else {
            continue;
        };
        lane.active = lane.active.saturating_sub(1);
        let source_name = sources.get(i).map_or("", Source::name);
        match result {
            Attempt::Complete => lane.record_complete(),
            Attempt::Superseded => {}
            Attempt::Unsupported => lane.mark_unsupported(),
            Attempt::Failed(message) => lane.mark_failed(source_name, &message),
            Attempt::Retry(delay) => lane.retry(source_name, delay, now),
        }
    }
}

fn assemble(
    package: &Package,
    cache: &Cache,
    output: &mut File,
    cancelled: &dyn Fn() -> bool,
) -> Result<Transfer, DownloadError> {
    let size = package.size;
    let mut hash = Sha256::new();
    let mut buffer = [0; BUFFER_SIZE];
    for start in (0..size).step_by(PART_SIZE as usize) {
        let mut part = File::open(cache.part(start))?;
        loop {
            if cancelled() {
                return Ok(Transfer::Finished(DownloadOutcome::Cancelled));
            }
            let n = part.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            let Some(chunk) = buffer.get(..n) else {
                break;
            };
            output.write_all(chunk)?;
            hash.update(chunk);
        }
    }
    let verified = verify_digest(hash, package);
    if verified.is_err() {
        cache.clear()?;
        fs::create_dir(&cache.dir)?;
    }
    verified.map(Transfer::Finished)
}

fn fetch_part(
    mut range: Range<u64>,
    size: u64,
    open: impl FnOnce(&str) -> Result<Response, String>,
    send: impl Fn(u64, Vec<u8>) -> bool,
) -> Attempt {
    if range.is_empty() {
        return Attempt::Complete;
    }
    let Some(last) = range.end.checked_sub(1) else {
        return Attempt::Failed("分片范围无效。".into());
    };
    let header = format!("bytes={}-{last}", range.start);
    let Ok(mut response) = open(&header) else {
        return Attempt::Retry(None);
    };
    let status = response.status();
    if status == StatusCode::OK {
        return Attempt::Unsupported;
    }
    if status.is_server_error()
        || matches!(status, StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT)
    {
        return Attempt::Retry(super::super::network::retry_after(response.headers()));
    }
    if !matches_range(&response, range.clone(), size) {
        return Attempt::Failed(format!("分片响应无效（{status}）。"));
    }
    let mut buffer = [0; BUFFER_SIZE];
    while !range.is_empty() {
        let Ok(n) = response.read(&mut buffer) else {
            return Attempt::Retry(None);
        };
        if n == 0 {
            return Attempt::Retry(None);
        }
        let Some(remaining) = range.end.checked_sub(range.start) else {
            return Attempt::Failed("分片大小无效。".into());
        };
        if n as u64 > remaining {
            return Attempt::Failed("分片大小无效。".into());
        }
        let Some(chunk) = buffer.get(..n) else {
            return Attempt::Failed("分片读取异常。".into());
        };
        if !send(range.start, chunk.to_vec()) {
            return Attempt::Superseded;
        }
        range.start = range.start.saturating_add(n as u64);
    }
    Attempt::Complete
}

#[cfg(test)]
mod tests;
