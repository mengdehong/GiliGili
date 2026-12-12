use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    ops::Range,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

use reqwest::{StatusCode, blocking::Response, header};
use sha2::{Digest, Sha256};

use super::{DownloadError, DownloadOutcome, DownloadProgress, Package, verify_digest};
use crate::media_http::is_identity;

const WORKERS: usize = 8;
const PART_SIZE: u64 = 2 * 1024 * 1024;
const ATTEMPTS: usize = 3;
const PART_TIMEOUT: Duration = Duration::from_secs(14);
const CANCEL_INTERVAL: Duration = Duration::from_millis(100);
const BUFFER_SIZE: usize = 64 * 1024;

struct Chunk {
    offset: u64,
    bytes: Vec<u8>,
}

pub(super) enum Transfer {
    Finished(DownloadOutcome),
    Single { restart: bool },
}

pub(super) fn matches_range(response: &Response, range: Range<u64>, total: u64) -> bool {
    let expected = format!("bytes {}-{}/{total}", range.start, range.end - 1);
    response.status() == StatusCode::PARTIAL_CONTENT
        && is_identity(response.headers())
        && response
            .headers()
            .get(header::CONTENT_RANGE)
            .map(|value| value.as_bytes())
            == Some(expected.as_bytes())
        && response
            .content_length()
            .is_none_or(|size| size == range.end - range.start)
}

pub(super) fn download(
    package: &Package,
    output: &mut File,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(DownloadProgress),
    open: impl Fn(&str, Duration) -> Result<Response, String> + Sync,
) -> Result<Transfer, DownloadError> {
    let size = package.size;
    if size <= PART_SIZE {
        return Ok(Transfer::Single { restart: false });
    }
    let next = AtomicU64::new(0);
    let stop = AtomicBool::new(false);
    let workers = WORKERS.min(size.div_ceil(PART_SIZE) as usize);
    thread::scope(|scope| {
        let (tx, rx) = mpsc::sync_channel(workers);
        for _ in 0..workers {
            let tx = tx.clone();
            let (next, stop, open) = (&next, &stop, &open);
            let spawned = thread::Builder::new().spawn_scoped(scope, move || {
                while !stop.load(Ordering::Relaxed) {
                    let start = next.fetch_add(PART_SIZE, Ordering::Relaxed);
                    if start >= size {
                        break;
                    }
                    let range = start..(start + PART_SIZE).min(size);
                    if !fetch_part(range, size, open, stop, &tx) {
                        stop.store(true, Ordering::Relaxed);
                        break;
                    }
                }
            });
            if spawned.is_err() {
                break;
            }
        }
        drop(tx);
        let result = assemble(rx, &stop, package, output, cancelled, progress);
        stop.store(true, Ordering::Relaxed);
        result
    })
}

fn assemble(
    rx: mpsc::Receiver<Chunk>,
    stop: &AtomicBool,
    package: &Package,
    output: &mut File,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(DownloadProgress),
) -> Result<Transfer, DownloadError> {
    let mut received = 0;
    loop {
        if cancelled() {
            return Ok(Transfer::Finished(DownloadOutcome::Cancelled));
        }
        let message = rx.recv_timeout(CANCEL_INTERVAL);
        if cancelled() {
            return Ok(Transfer::Finished(DownloadOutcome::Cancelled));
        }
        if stop.load(Ordering::Relaxed) {
            return Ok(Transfer::Single { restart: received != 0 });
        }
        match message {
            Ok(Chunk { offset, bytes }) => {
                output
                    .seek(SeekFrom::Start(offset))
                    .and_then(|_| output.write_all(&bytes))
                    .map_err(DownloadError::File)?;
                received += bytes.len() as u64;
                progress(DownloadProgress::Downloading { received });
            }
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    if received != package.size {
        return Ok(Transfer::Single { restart: received != 0 });
    }
    progress(DownloadProgress::Verifying);
    output.rewind().map_err(DownloadError::File)?;
    let mut hash = Sha256::new();
    let mut buffer = [0; BUFFER_SIZE];
    loop {
        if cancelled() {
            return Ok(Transfer::Finished(DownloadOutcome::Cancelled));
        }
        let count = output.read(&mut buffer).map_err(DownloadError::File)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    verify_digest(hash, package).map(Transfer::Finished)
}

fn fetch_part(
    mut range: Range<u64>,
    size: u64,
    open: &impl Fn(&str, Duration) -> Result<Response, String>,
    stop: &AtomicBool,
    tx: &SyncSender<Chunk>,
) -> bool {
    let mut buffer = [0; BUFFER_SIZE];
    for _ in 0..ATTEMPTS {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        let start = Instant::now();
        let header = format!("bytes={}-{}", range.start, range.end - 1);
        let Ok(mut response) = open(&header, PART_TIMEOUT) else {
            continue;
        };
        if !matches_range(&response, range.clone(), size) {
            return false;
        }
        while !stop.load(Ordering::Relaxed) {
            let Ok(count) = response.read(&mut buffer) else {
                break;
            };
            if count == 0 {
                break;
            }
            if count as u64 > range.end - range.start {
                return false;
            }
            let chunk = Chunk {
                offset: range.start,
                bytes: buffer[..count].to_vec(),
            };
            if tx.send(chunk).is_err() {
                return false;
            }
            range.start += count as u64;
            if range.is_empty() {
                return matches!(response.read(&mut buffer[..1]), Ok(0));
            }
            if start.elapsed() >= PART_TIMEOUT {
                break;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests;
