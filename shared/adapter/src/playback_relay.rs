use std::{
    collections::VecDeque,
    convert::Infallible,
    io,
    net::{Ipv4Addr, TcpListener},
    ops::Range,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use app_core::{
    offline::MediaContent,
    streams::{is_pcdn_host, startup_alternative},
};
use futures_util::stream;
use http::{HeaderValue, Method, Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Empty, StreamBody, combinators::UnsyncBoxBody};
use hyper::body::{Bytes, Frame, Incoming};
use media_core::{
    playback::stream::{RouteTrack, STARTUP_ROUTE_DELAY, VOD_TIMEOUT},
    source::{AudioCandidates, AudioResourceKey, Media, MediaCandidate, PlaybackRelay},
};
use reqwest::Client;
use tokio::{
    runtime,
    sync::watch,
    time::{Instant, timeout},
};
use url::Url;

use crate::media_http::{is_identity, is_redirect, media_url, parse_range, redirect_url, serve};

type Body = UnsyncBoxBody<Bytes, io::Error>;
const RESPONSE_BUDGET: Duration = if cfg!(test) {
    Duration::from_millis(400)
} else {
    VOD_TIMEOUT.saturating_sub(Duration::from_millis(300))
};

const BLOCK: usize = 64 * 1024;
const HEAD: u64 = 512 * 1024;
const LIMIT: usize = 4 * 1024 * 1024;
const METADATA_BUDGET: usize = 64 * 1024;
const MAX_BLOCKS: usize = (LIMIT - METADATA_BUDGET) / BLOCK;
const MAX_SPANS: usize = 8;
const MAX_KEY_LEN: usize = 4096;

#[derive(Default)]
struct AudioSlot {
    key: Option<AudioResourceKey>,
    generation: u64,
    identity: Option<Identity>,
    blocks: VecDeque<Block>,
}

struct Block {
    start: u64,
    data: Box<[u8]>,
    valid: Vec<Range<usize>>,
}

struct AudioCache {
    slot: Arc<Mutex<AudioSlot>>,
    generation: u64,
}

impl AudioCache {
    fn attach(slot: &Arc<Mutex<AudioSlot>>, key: Option<&AudioResourceKey>) -> Option<Self> {
        let key = key.filter(|k| {
            !k.video.is_empty()
                && !k.codec.is_empty()
                && k.quality != 0
                && k.video.len() + k.language.len() + k.codec.len() <= MAX_KEY_LEN
        });
        let mut state = slot.lock().ok()?;
        if state.key.as_ref() != key {
            *state = AudioSlot {
                key: key.cloned(),
                generation: state.generation.wrapping_add(1),
                ..AudioSlot::default()
            };
        }
        key.map(|_| Self { slot: slot.clone(), generation: state.generation })
    }

    fn lock(&self) -> Option<MutexGuard<'_, AudioSlot>> {
        let slot = self.slot.lock().ok()?;
        (slot.generation == self.generation).then_some(slot)
    }
}

impl AudioSlot {
    fn read(&self, offset: u64, end: u64) -> Option<Bytes> {
        let index = (offset % BLOCK as u64) as usize;
        let block = self.blocks.iter().find(|b| b.start == offset - index as u64)?;
        let range = block.valid.iter().find(|r| r.contains(&index))?;
        let last = (end - block.start).min((range.end - 1) as u64) as usize;
        Some(Bytes::from(block.data[index..=last].to_vec()))
    }

    fn take_block(&mut self, start: u64) -> Option<Block> {
        if let Some(i) = self.blocks.iter().position(|b| b.start == start) {
            return self.blocks.remove(i);
        }
        if self.blocks.len() < MAX_BLOCKS {
            return Some(Block {
                start,
                data: vec![0; BLOCK].into_boxed_slice(),
                valid: Vec::new(),
            });
        }
        let i = self.blocks.iter().position(|b| b.start >= HEAD)?;
        let mut block = self.blocks.remove(i)?;
        block.start = start;
        block.valid.clear();
        Some(block)
    }

    fn write(&mut self, mut offset: u64, mut data: &[u8]) {
        while !data.is_empty() {
            let index = (offset % BLOCK as u64) as usize;
            let start = offset - index as u64;
            let Some(mut block) = self.take_block(start) else {
                return;
            };
            let count = data.len().min(BLOCK - index);
            block.data[index..index + count].copy_from_slice(&data[..count]);
            let mut span = index..index + count;
            block.valid.retain(|r| {
                if r.end < span.start || r.start > span.end {
                    return true;
                }
                span.start = span.start.min(r.start);
                span.end = span.end.max(r.end);
                false
            });
            let i = block.valid.partition_point(|r| r.start < span.start);
            block.valid.insert(i, span);
            block.valid.truncate(MAX_SPANS);
            self.blocks.push_back(block);
            data = &data[count..];
            offset += count as u64;
        }
    }
}

struct Relay {
    main: Arc<Track>,
    audio: Option<Arc<Track>>,
    seek: watch::Sender<()>,
    _close: async_channel::Sender<()>,
}

struct Track {
    local: String,
    path: String,
    urls: Vec<Url>,
    client: Client,
    referer: HeaderValue,
    current: AtomicUsize,
    retry: watch::Sender<()>,
    exhausted: AtomicBool,
    generation: watch::Receiver<()>,
    identity: Mutex<Option<Identity>>,
    cache: Option<AudioCache>,
}

#[derive(Clone)]
struct Identity {
    total: u64,
    etag: Option<HeaderValue>,
    filename: String,
}

impl Identity {
    fn matches(&self, other: &Self) -> bool {
        self.total == other.total
            && match (&self.etag, &other.etag) {
                (Some(a), Some(b)) => a == b,
                _ => !self.filename.is_empty() && self.filename == other.filename,
            }
    }
}

impl PlaybackRelay for Relay {
    fn candidate(&self) -> MediaCandidate {
        MediaCandidate {
            url: self.main.local.clone(),
            audio: self.audio.as_ref().map(|audio| {
                Arc::new(AudioCandidates { primary: audio.local.clone(), backups: Vec::new() })
            }),
        }
    }

    fn upstream(&self) -> (&str, Option<&str>) {
        (self.main.url(), self.audio.as_ref().map(|a| a.url()))
    }

    fn cancel_pending(&self) {
        self.seek.send_replace(());
        self.main.exhausted.store(false, Ordering::Release);
        if let Some(audio) = &self.audio {
            audio.exhausted.store(false, Ordering::Release);
        }
    }

    fn retry_video_range(&self) -> bool {
        self.main.retry.send(()).is_ok()
    }

    fn exhausted(&self, audio_only: bool) -> Option<RouteTrack> {
        if self.main.exhausted.load(Ordering::Acquire) {
            Some(if audio_only {
                RouteTrack::Audio
            } else {
                RouteTrack::Video
            })
        } else if self
            .audio
            .as_ref()
            .is_some_and(|track| track.exhausted.load(Ordering::Acquire))
        {
            Some(RouteTrack::Audio)
        } else {
            None
        }
    }
}

pub fn playback_relay(media: &Media) -> Option<Box<dyn PlaybackRelay>> {
    let first = media.candidates.first()?;
    if media
        .candidates
        .iter()
        .any(|c| !c.url.starts_with("https://") || c.audio.is_some() != first.audio.is_some())
    {
        return None;
    }
    let client = crate::media_http::cdn_client(VOD_TIMEOUT).build().ok()?;
    static SLOT: LazyLock<Arc<Mutex<AudioSlot>>> = LazyLock::new(Default::default);
    start(media, client, &SLOT).map(|relay| Box::new(relay) as Box<dyn PlaybackRelay>)
}

fn start(media: &Media, client: Client, slot: &Arc<Mutex<AudioSlot>>) -> Option<Relay> {
    let runtime = runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(4)
        .build()
        .ok()?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    let address = listener.local_addr().ok()?;
    listener.set_nonblocking(true).ok()?;
    let listener = {
        let _guard = runtime.enter();
        tokio::net::TcpListener::from_std(listener).ok()?
    };
    let (seek, generation) = watch::channel(());
    let track = |urls: Vec<&str>| {
        let urls = urls
            .into_iter()
            .map(|url| media_url(Url::parse(url).ok()?))
            .collect::<Option<Vec<_>>>()?;
        let path = format!("/{}.mp4", uuid::Uuid::new_v4().simple());
        Some(Track {
            local: format!("http://{address}{path}"),
            path,
            cache: None,
            urls,
            client: client.clone(),
            referer: HeaderValue::from_str(&media.referer).ok()?,
            current: AtomicUsize::new(0),
            retry: watch::channel(()).0,
            exhausted: AtomicBool::new(false),
            generation: generation.clone(),
            identity: Mutex::default(),
        })
    };
    let mut audio = match &media.candidates.first()?.audio {
        Some(a) => Some(track(
            std::iter::once(&a.primary)
                .chain(&a.backups)
                .map(String::as_str)
                .collect(),
        )?),
        None => None,
    };
    let mut main = track(media.candidates.iter().map(|c| c.url.as_str()).collect())?;
    audio.as_mut().unwrap_or(&mut main).cache = AudioCache::attach(slot, media.audio_key.as_ref());
    let main = Arc::new(main);
    let audio = audio.map(Arc::new);
    let (close, closed) = async_channel::bounded(1);
    let relay = Relay {
        main: main.clone(),
        audio: audio.clone(),
        seek,
        _close: close,
    };
    thread::Builder::new()
        .name("giligili-vod-relay".into())
        .spawn(move || {
            runtime.block_on(serve(listener, address.ip(), closed, move |request| {
                let path = request.uri().path();
                let track = if path == main.path {
                    Some(main.clone())
                } else {
                    audio.clone().filter(|a| a.path == path)
                };
                respond(request, track)
            }));
            runtime.shutdown_background();
        })
        .ok()?;
    Some(relay)
}

fn reply(status: StatusCode) -> Response<Body> {
    let mut response = Response::new(Empty::new().map_err(|never| match never {}).boxed_unsync());
    *response.status_mut() = status;
    response
}

async fn respond(
    request: Request<Incoming>,
    track: Option<Arc<Track>>,
) -> Result<Response<Body>, Infallible> {
    let Some(track) = track else {
        return Ok(reply(StatusCode::NOT_FOUND));
    };
    if request.method() != Method::GET && request.method() != Method::HEAD {
        return Ok(reply(StatusCode::METHOD_NOT_ALLOWED));
    }
    let range = request.headers().get(header::RANGE);
    let (start, requested_end) = if let Some(range) = range {
        let Some((start, end)) = range
            .to_str()
            .ok()
            .and_then(|r| r.strip_prefix("bytes="))
            .and_then(|r| r.split_once('-'))
        else {
            return Ok(reply(StatusCode::RANGE_NOT_SATISFIABLE));
        };
        let Ok(start) = start.parse::<u64>() else {
            return Ok(reply(StatusCode::RANGE_NOT_SATISFIABLE));
        };
        let requested_end = if end.is_empty() {
            RequestedEnd::Open
        } else {
            let Ok(end) = end.parse::<u64>() else {
                return Ok(reply(StatusCode::RANGE_NOT_SATISFIABLE));
            };
            if end < start {
                return Ok(reply(StatusCode::RANGE_NOT_SATISFIABLE));
            }
            RequestedEnd::Bounded(end)
        };
        (start, requested_end)
    } else {
        (0, RequestedEnd::Open)
    };
    let known_size = track.identity.lock().ok().and_then(|i| i.as_ref().map(|i| i.total));
    if let Some(size) = known_size.filter(|size| start >= *size) {
        let mut response = reply(StatusCode::RANGE_NOT_SATISFIABLE);
        if let Ok(value) = HeaderValue::from_str(&format!("bytes */{size}")) {
            response.headers_mut().insert(header::CONTENT_RANGE, value);
        }
        return Ok(response);
    }
    let transfer = match Transfer::prepare(track, start, requested_end).await {
        Ok(transfer) => transfer,
        Err(status) => return Ok(reply(status)),
    };
    let end = transfer.resolved_end();
    let total = transfer.total().unwrap_or_default();
    let mut response = reply(if range.is_some() {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    });
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("video/mp4"));
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(header::CONTENT_LENGTH, (end - start + 1).into());
    if range.is_some() {
        let Ok(value) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total}")) else {
            return Ok(reply(StatusCode::BAD_GATEWAY));
        };
        headers.insert(header::CONTENT_RANGE, value);
    }
    if request.method() == Method::GET {
        *response.body_mut() =
            StreamBody::new(stream::try_unfold(transfer, |mut transfer| async move {
                let bytes = transfer.next().await?;
                Ok::<_, io::Error>(bytes.map(|bytes| (Frame::data(bytes), transfer)))
            }))
            .boxed_unsync();
    }
    Ok(response)
}

struct Opened {
    index: usize,
    response: reqwest::Response,
    total: u64,
    first: Option<Bytes>,
}

impl Track {
    fn url(&self) -> &str {
        self.urls[self.current.load(Ordering::Acquire)].as_str()
    }

    async fn connect(
        &self,
        index: usize,
        start: u64,
        end: RequestedEnd,
        backup: Option<usize>,
    ) -> Result<Opened, RouteError> {
        let Some(backup) = backup else {
            return self.request(index, start, end, false).await;
        };
        let primary = self.request(index, start, end, true);
        tokio::pin!(primary);
        if let Ok(result) = timeout(STARTUP_ROUTE_DELAY, &mut primary).await {
            return result;
        }
        let alternate = self.request(backup, start, end, true);
        tokio::pin!(alternate);
        tokio::select! {
            biased;
            result = &mut primary => match result {
                Ok(opened) => Ok(opened),
                Err(error) => alternate.await.map_err(|_| error),
            },
            result = &mut alternate => match result {
                Ok(opened) => Ok(opened),
                Err(_) => primary.await,
            },
        }
    }

    async fn request(
        &self,
        index: usize,
        start: u64,
        end: RequestedEnd,
        prime: bool,
    ) -> Result<Opened, RouteError> {
        let range = end.range_header(start);
        let mut url = self.urls[index].clone();
        for _ in 0..=2 {
            let mut response = self
                .client
                .get(url.clone())
                .header(header::REFERER, self.referer.clone())
                .header(header::ACCEPT_ENCODING, "identity")
                .header(header::RANGE, &range)
                .send()
                .await
                .map_err(|_| RouteError::Network)?;
            let headers = response.headers();
            if is_redirect(response.status()) {
                url = redirect_url(&url, headers).ok_or(RouteError::Invalid)?;
                continue;
            }
            if !response.status().is_success() {
                return Err(RouteError::Http(response.status()));
            }
            let length = response.content_length();
            let first = if prime {
                let chunk = response.chunk().await.map_err(|_| RouteError::Network)?;
                Some(chunk.filter(|bytes| !bytes.is_empty()).ok_or(RouteError::Invalid)?)
            } else {
                None
            };
            let total = self
                .validate(index, start, end, &response, length)
                .ok_or(RouteError::Invalid)?;
            return Ok(Opened { index, response, total, first });
        }
        Err(RouteError::Invalid)
    }

    fn validate(
        &self,
        index: usize,
        start: u64,
        end: RequestedEnd,
        response: &reqwest::Response,
        length: Option<u64>,
    ) -> Option<u64> {
        let headers = response.headers();
        if !is_identity(headers) {
            return None;
        }
        let MediaContent::Partial { start: first, end: last, total } =
            parse_range(headers.get(header::CONTENT_RANGE)?)?
        else {
            return None;
        };
        if first != start || !end.matches_last(last, total) {
            return None;
        }
        match response.status() {
            StatusCode::PARTIAL_CONTENT if length.is_none_or(|len| len == last - first + 1) => {}
            StatusCode::OK if first == 0 && last == total - 1 && length == Some(total) => {}
            _ => return None,
        }
        let identity = Identity {
            total,
            filename: self.urls[index].path_segments()?.next_back()?.to_owned(),
            etag: headers
                .get(header::ETAG)
                .filter(|e| e.as_bytes().starts_with(b"\""))
                .cloned(),
        };
        let mut known = self.identity.lock().ok()?;
        if known.as_ref().is_some_and(|previous| !previous.matches(&identity)) {
            if let Some(mut slot) = self.cache.as_ref().and_then(AudioCache::lock)
                && slot.identity.as_ref().is_some_and(|old| !old.matches(&identity))
            {
                slot.blocks.clear();
                slot.identity = None;
            }
            return None;
        }
        let cacheable = identity.filename.len() <= MAX_KEY_LEN
            && identity.etag.as_ref().is_none_or(|e| e.len() <= MAX_KEY_LEN);
        if let Some(mut slot) = self.cache.as_ref().and_then(AudioCache::lock) {
            if slot.identity.as_ref().is_some_and(|old| !old.matches(&identity)) {
                slot.blocks.clear();
                slot.identity = None;
            }
            if cacheable {
                match &mut slot.identity {
                    None => slot.identity = Some(identity.clone()),
                    Some(old) if old.etag.is_none() && identity.etag.is_some() => {
                        old.etag = identity.etag.clone();
                    }
                    _ => {}
                }
            }
        }
        match &mut *known {
            None => *known = Some(identity),
            Some(previous) if previous.etag.is_none() && identity.etag.is_some() => {
                previous.etag = identity.etag;
            }
            _ => {}
        }
        Some(total)
    }
}

#[derive(Debug)]
enum RouteError {
    Http(StatusCode),
    Network,
    Timeout,
    Invalid,
}

fn route_attempts(urls: &[Url], current: usize) -> Vec<usize> {
    let edge = |i: &usize| urls[*i].host_str().is_some_and(is_pcdn_host);
    let (mut regular, mut peers): (Vec<_>, Vec<_>) = (0..urls.len()).partition(|i| !edge(i));
    regular.sort_by_key(|i| *i != current);
    let mut attempts = regular.clone();
    attempts.extend(regular);
    if current == 0 && peers.first() == Some(&current) {
        attempts.insert(0, peers.remove(0));
    }
    attempts.extend(peers);
    attempts
}

fn route_budget(remaining: Duration, backups: usize, preferred: bool) -> Duration {
    let attempts = if preferred { backups.min(2) } else { backups };
    remaining / (attempts as u32 + 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RequestedEnd {
    Open,
    Bounded(u64),
}

impl RequestedEnd {
    fn resolve(self, total: u64) -> u64 {
        match self {
            Self::Open => total - 1,
            Self::Bounded(end) => end.min(total - 1),
        }
    }

    fn range_header(self, start: u64) -> String {
        match self {
            Self::Open => format!("bytes={start}-"),
            Self::Bounded(end) => format!("bytes={start}-{end}"),
        }
    }

    fn matches_last(self, last: u64, total: u64) -> bool {
        last == self.resolve(total)
    }

    fn cache_end(self) -> u64 {
        match self {
            Self::Open => u64::MAX,
            Self::Bounded(end) => end,
        }
    }
}

enum Source {
    PrimedCache(Bytes),
    Cache,
    Upstream {
        response: reqwest::Response,
        retry: Option<watch::Receiver<()>>,
        read_deadline: Option<Instant>,
    },
}

struct Transfer {
    track: Arc<Track>,
    generation: watch::Receiver<()>,
    routes: VecDeque<usize>,
    attempts: usize,
    offset: u64,
    requested_end: RequestedEnd,
    total: Option<u64>,
    source: Source,
    first: Option<Bytes>,
}

impl Transfer {
    fn new(track: Arc<Track>, offset: u64, requested_end: RequestedEnd) -> Self {
        let current = track.current.load(Ordering::Acquire);
        let routes = route_attempts(&track.urls, current);
        let mut generation = track.generation.clone();
        generation.borrow_and_update();
        Self {
            track,
            generation,
            routes: routes.into(),
            attempts: 0,
            offset,
            requested_end,
            total: None,
            source: Source::Cache,
            first: None,
        }
    }

    async fn prepare(
        track: Arc<Track>,
        offset: u64,
        requested_end: RequestedEnd,
    ) -> Result<Self, StatusCode> {
        let mut transfer = Self::new(track, offset, requested_end);
        if let Some(bytes) = transfer.cached() {
            transfer.source = Source::PrimedCache(bytes);
            return Ok(transfer);
        }
        let deadline = Instant::now() + RESPONSE_BUDGET;
        if transfer.open(requested_end, deadline, true).await {
            Ok(transfer)
        } else if transfer.stale() {
            Err(StatusCode::CONFLICT)
        } else {
            Err(StatusCode::BAD_GATEWAY)
        }
    }

    fn resolved_end(&self) -> u64 {
        match (self.requested_end, self.total) {
            (end, Some(total)) => end.resolve(total),
            (RequestedEnd::Bounded(end), None) => end,
            (RequestedEnd::Open, None) => u64::MAX,
        }
    }

    fn total(&self) -> Option<u64> {
        self.total
    }

    fn cached(&mut self) -> Option<Bytes> {
        let cache = self.track.cache.as_ref()?;
        let mut known = self.track.identity.lock().ok()?;
        let slot = cache.lock()?;
        let identity = slot.identity.as_ref()?;
        if known.as_ref().is_some_and(|old| !old.matches(identity)) {
            return None;
        }
        let cache_end = match self.total {
            Some(total) => self.requested_end.resolve(total),
            None => self.requested_end.cache_end(),
        };
        let bytes = slot.read(self.offset, cache_end)?;
        known.get_or_insert_with(|| identity.clone());
        self.total = Some(identity.total);
        self.track.exhausted.store(false, Ordering::Release);
        Some(bytes)
    }

    fn stale(&self) -> bool {
        self.generation.has_changed().unwrap_or(true)
    }

    async fn open(&mut self, request_end: RequestedEnd, deadline: Instant, mut preferred: bool) -> bool {
        self.source = Source::Cache;
        while let Some(i) = self.routes.pop_front() {
            if self.stale() {
                return false;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            self.attempts += 1;
            let attempt = self.attempts;
            let budget = route_budget(remaining, self.routes.len(), preferred);
            preferred = false;
            let backup = if attempt == 1 && self.offset == 0 && budget > STARTUP_ROUTE_DELAY {
                self.routes
                    .iter()
                    .copied()
                    .find(|&next| startup_alternative(&self.track.urls[i], &self.track.urls[next]))
            } else {
                None
            };
            let mut cancelled = self.generation.clone();
            let result = tokio::select! {
                biased;
                _ = cancelled.changed() => return false,
                result = timeout(budget, self.track.connect(i, self.offset, request_end, backup)) => result,
            };
            let host = self.track.urls[i].host_str().unwrap_or_default();
            let opened = match result.unwrap_or(Err(RouteError::Timeout)) {
                Ok(value) => value,
                Err(error) => {
                    eprintln!("CDN 请求失败 host={host} attempt={attempt} error={error:?}");
                    if matches!(
                        error,
                        RouteError::Http(
                            StatusCode::UNAUTHORIZED
                                | StatusCode::FORBIDDEN
                                | StatusCode::NOT_FOUND
                                | StatusCode::GONE
                        )
                    ) {
                        self.routes.retain(|&route| route != i);
                    }
                    continue;
                }
            };
            if self.stale() {
                return false;
            }
            let Opened { index, response, total, first } = opened;
            if index != i
                && let Some(pos) = self.routes.iter().position(|&route| route == index)
            {
                self.routes.remove(pos);
                self.routes.push_front(i);
            }
            let i = index;
            let host = self.track.urls[i].host_str().unwrap_or_default();
            self.first = first;
            if attempt > 1 || i != self.track.current.load(Ordering::Acquire) {
                eprintln!("CDN 请求恢复 host={host} attempt={attempt}");
            }
            self.total = Some(total);
            self.track.current.store(i, Ordering::Release);
            self.track.exhausted.store(false, Ordering::Release);
            let retry = (!self.routes.is_empty()).then(|| self.track.retry.subscribe());
            self.source = Source::Upstream { response, retry, read_deadline: Some(deadline) };
            return true;
        }
        if !self.stale() {
            self.track.exhausted.store(true, Ordering::Release);
        }
        false
    }

    async fn next(&mut self) -> io::Result<Option<Bytes>> {
        while self.offset <= self.resolved_end() {
            if self.stale() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            match std::mem::replace(&mut self.source, Source::Cache) {
                Source::PrimedCache(bytes) => {
                    self.offset += bytes.len() as u64;
                    return Ok(Some(bytes));
                }
                Source::Cache => {
                    if let Some(bytes) = self.cached() {
                        self.offset += bytes.len() as u64;
                        return Ok(Some(bytes));
                    }
                    let deadline = Instant::now() + RESPONSE_BUDGET;
                    if !self.open(self.requested_end, deadline, true).await {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                }
                Source::Upstream { mut response, mut retry, mut read_deadline } => {
                    let read = if let Some(first) = self.first.take() {
                        Ok(Ok(Some(first)))
                    } else {
                        let mut chunk = std::pin::pin!(response.chunk());
                        let retry_signaled =
                            retry.as_ref().is_some_and(|rx| rx.has_changed().unwrap_or(true));
                        if !retry_signaled
                            && let std::task::Poll::Ready(result) = futures_util::poll!(&mut chunk)
                        {
                            Ok(result)
                        } else {
                            let now = Instant::now();
                            let deadline = *read_deadline.get_or_insert(now + RESPONSE_BUDGET);
                            let remaining = deadline.saturating_duration_since(now);
                            let wait = if self.routes.is_empty() {
                                remaining
                            } else {
                                remaining / 2
                            };
                            tokio::select! {
                                biased;
                                _ = self.generation.changed() => {
                                    return Err(io::ErrorKind::Interrupted.into());
                                }
                                _ = async {
                                    if let Some(retry) = &mut retry {
                                        let _ = retry.changed().await;
                                    } else {
                                        std::future::pending::<()>().await;
                                    }
                                } => {
                                    read_deadline = Some(Instant::now() + RESPONSE_BUDGET);
                                    Err("seek")
                                }
                                result = timeout(wait, chunk) => result.map_err(|_| "timeout"),
                            }
                        }
                    };
                    let remaining_bytes = self.resolved_end() - self.offset + 1;
                    let read = match read {
                        Ok(Ok(Some(bytes))) if bytes.len() as u64 <= remaining_bytes => Ok(bytes),
                        Ok(Ok(Some(_))) => Err("invalid length"),
                        Ok(Ok(None)) => Err("unexpected EOF"),
                        Ok(Err(_)) => Err("network"),
                        Err(reason) => Err(reason),
                    };
                    match read {
                        Ok(bytes) => {
                            if let Some(cache) = &self.track.cache
                                && let Ok(known) = self.track.identity.lock()
                                && let Some(mut slot) = cache.lock()
                                && let (Some(a), Some(b)) = (known.as_ref(), slot.identity.as_ref())
                                && a.matches(b)
                            {
                                slot.write(self.offset, &bytes);
                            }
                            self.offset += bytes.len() as u64;
                            self.source = Source::Upstream { response, retry, read_deadline: None };
                            return Ok(Some(bytes));
                        }
                        Err(reason) => {
                            let deadline =
                                read_deadline.unwrap_or_else(|| Instant::now() + RESPONSE_BUDGET);
                            let host = response.url().host_str().unwrap_or_default();
                            eprintln!(
                                "CDN 读取中断 host={host} attempt={} reason={reason}",
                                self.attempts
                            );
                            let retry_end = RequestedEnd::Bounded(self.resolved_end());
                            if !self.open(retry_end, deadline, false).await {
                                return Err(io::ErrorKind::UnexpectedEof.into());
                            }
                        }
                    }
                }
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpStream,
    };

    fn fixture(paths: &[&str]) -> (Relay, TcpListener) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let media = Media {
            audio_key: None,
            volume: None,
            candidates: paths
                .iter()
                .map(|path| MediaCandidate {
                    url: format!("http://{}/{path}", listener.local_addr().unwrap()),
                    audio: None,
                })
                .collect(),
            referer: "https://www.bilibili.com/".into(),
        };
        crate::ensure_tls_provider();
        let relay =
            start(&media, Client::builder().no_proxy().build().unwrap(), &Default::default()).unwrap();
        (relay, listener)
    }

    fn get(url: &str, range: &str) -> reqwest::blocking::Response {
        crate::ensure_tls_provider();
        reqwest::blocking::Client::builder()
            .no_proxy()
            .timeout(VOD_TIMEOUT)
            .build()
            .unwrap()
            .get(url)
            .header(header::RANGE, range)
            .send()
            .unwrap()
    }

    fn request(listener: &TcpListener, path: &str, range: &str) -> TcpStream {
        let (socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(VOD_TIMEOUT)).unwrap();
        let lines = BufReader::new(&socket)
            .lines()
            .map(Result::unwrap)
            .take_while(|l| !l.is_empty())
            .collect::<Vec<_>>();
        assert_eq!(lines[0], format!("GET /{path} HTTP/1.1"));
        assert!(
            lines.iter().any(|l| l.eq_ignore_ascii_case(&format!("range: {range}"))),
            "{lines:?}"
        );
        socket
    }

    fn partial(mut socket: TcpStream, first: u64, etag: &str, data: &str) {
        write!(socket,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {first}-9/10\r\nContent-Length: {}\r\nETag: \"{etag}\"\r\nConnection: close\r\n\r\n{data}",10-first).unwrap();
    }

    fn audio_key(cid: u64) -> AudioResourceKey {
        AudioResourceKey {
            video: "video".into(),
            part: std::num::NonZeroU64::new(cid).unwrap(),
            quality: 30232,
            codec: "mp4a.40.2".into(),
            codec_id: None,
            language: String::new(),
        }
    }

    fn audio_relay(slot: &Arc<Mutex<AudioSlot>>, base: &str, video: Option<&str>) -> Relay {
        keyed_relay(slot, base, video, Some(1))
    }

    fn keyed_relay(
        slot: &Arc<Mutex<AudioSlot>>,
        base: &str,
        video: Option<&str>,
        cid: Option<u64>,
    ) -> Relay {
        let candidate = match video {
            Some(name) => MediaCandidate {
                url: format!("{base}/{name}"),
                audio: Some(Arc::new(AudioCandidates {
                    primary: format!("{base}/audio?video"),
                    backups: Vec::new(),
                })),
            },
            None => MediaCandidate { url: format!("{base}/audio?new"), audio: None },
        };
        let media = Media {
            audio_key: cid.map(audio_key),
            volume: None,
            candidates: vec![candidate],
            referer: "https://www.bilibili.com/".into(),
        };
        crate::ensure_tls_provider();
        start(&media, Client::builder().no_proxy().build().unwrap(), slot).unwrap()
    }

    #[test]
    fn identical_urls_never_share_audio_across_parts_or_unidentified_streams() {
        let slot = Default::default();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        for (cid, data) in [
            (Some(1), "0123456789"),
            (Some(2), "abcdefghij"),
            (None, "ABCDEFGHIJ"),
            (None, "9876543210"),
        ] {
            let listener = listener.try_clone().unwrap();
            let relay = keyed_relay(&slot, &base, None, cid);
            let server = thread::spawn(move || {
                partial(request(&listener, "audio?new", "bytes=0-"), 0, "same", data);
            });
            assert_eq!(get(&relay.main.local, "bytes=0-").text().unwrap(), data);
            server.join().unwrap();
        }
    }

    #[test]
    fn audio_survives_relay_role_quality_and_host_changes() {
        let slot = Default::default();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let relay = audio_relay(&slot, &base, Some("low"));
        assert!(relay.main.cache.is_none());
        let server = thread::spawn(move || {
            partial(request(&listener, "audio?video", "bytes=0-"), 0, "same", "0123456789");
            listener
        });
        assert_eq!(
            get(&relay.audio.as_ref().unwrap().local, "bytes=0-").text().unwrap(),
            "0123456789"
        );
        drop(relay);
        let listener = server.join().unwrap();
        listener.set_nonblocking(true).unwrap();
        for video in [None, Some("low"), Some("high")] {
            let relay = audio_relay(&slot, &base.replace("127.0.0.1", "localhost"), video);
            let url = &relay.audio.as_ref().unwrap_or(&relay.main).local;
            let response = get(url, "bytes=2-6");
            assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
            assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 2-6/10");
            assert_eq!(response.text().unwrap(), "23456");
            let full = reqwest::blocking::Client::builder()
                .no_proxy()
                .timeout(VOD_TIMEOUT)
                .build()
                .unwrap()
                .get(url)
                .send()
                .unwrap();
            assert_eq!(full.status(), StatusCode::OK);
            assert_eq!(full.text().unwrap(), "0123456789");
        }
        assert_eq!(listener.accept().unwrap_err().kind(), io::ErrorKind::WouldBlock);
    }

    #[test]
    fn head_and_playback_ranges_are_local_and_seeking_before_a_gap_never_opens_it() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let slot = Default::default();
        let relay = audio_relay(&slot, &base, None);
        let tail = HEAD + BLOCK as u64 - 2;
        {
            let mut state = slot.lock().unwrap();
            state.identity = Some(Identity {
                total: tail + 4,
                filename: "audio".into(),
                etag: None,
            });
            state.write(0, b"head");
            state.write(tail, b"body");
        }
        listener.set_nonblocking(true).unwrap();
        assert_eq!(get(&relay.main.local, "bytes=0-3").text().unwrap(), "head");
        assert_eq!(get(&relay.main.local, &format!("bytes={tail}-")).text().unwrap(), "body");
        runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                for cancel in [false, true] {
                    let mut transfer = Transfer::new(relay.main.clone(), 0, RequestedEnd::Open);
                    assert_eq!(transfer.next().await.unwrap().unwrap(), "head");
                    if cancel {
                        relay.cancel_pending();
                        assert_eq!(
                            transfer.next().await.unwrap_err().kind(),
                            io::ErrorKind::Interrupted
                        );
                    }
                }
            });
        assert_eq!(listener.accept().unwrap_err().kind(), io::ErrorKind::WouldBlock);
    }

    #[test]
    fn cached_prefix_streams_before_continuation_and_cancel_preserves_only_received_bytes() {
        use std::io::Read;
        let slot = Default::default();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let relay = audio_relay(&slot, &format!("http://{}", listener.local_addr().unwrap()), None);
        let url = &relay.main.local;
        let server = thread::spawn(move || {
            let held = request(&listener, "audio?new", "bytes=0-");
            partial(held.try_clone().unwrap(), 0, "same", "01234");
            (listener, held)
        });
        let mut first = get(url, "bytes=0-");
        let (listener, _held) = server.join().unwrap();
        first.read_exact(&mut [0; 5]).unwrap();
        relay.cancel_pending();
        assert!(first.read_exact(&mut [0]).is_err());
        drop(first);
        let mut second = get(url, "bytes=2-");
        assert_eq!(second.headers()[header::CONTENT_RANGE], "bytes 2-9/10");
        let mut prefix = [0; 3];
        second.read_exact(&mut prefix).unwrap();
        assert_eq!(&prefix, b"234");
        let failed = request(&listener, "audio?new", "bytes=5-");
        partial(failed, 5, "same", "56");
        let backup = request(&listener, "audio?new", "bytes=7-9");
        partial(backup, 7, "same", "789");
        let mut rest = Vec::new();
        second.read_to_end(&mut rest).unwrap();
        assert_eq!(rest, b"56789");
        assert_eq!(get(url, "bytes=0-").text().unwrap(), "0123456789");
        assert_eq!(relay.exhausted(false), None);
    }

    #[test]
    fn changed_identity_cannot_complete_a_cached_prefix() {
        let slot = Default::default();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let relay = audio_relay(&slot, &base, None);
        let server = thread::spawn(move || {
            let mut socket = request(&listener, "audio?new", "bytes=0-2");
            write!(socket,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-2/10\r\nContent-Length: 3\r\nETag: \"old\"\r\n\r\n012").unwrap();
            for _ in 0..2 {
                partial(request(&listener, "audio?new", "bytes=3-"), 3, "new", "xxxxxxx");
            }
        });
        assert_eq!(get(&relay.main.local, "bytes=0-2").text().unwrap(), "012");
        drop(relay);
        let relay = audio_relay(&slot, &base, None);
        assert!(get(&relay.main.local, "bytes=0-").bytes().is_err());
        server.join().unwrap();
        assert_eq!(relay.exhausted(true), Some(RouteTrack::Audio));
        assert!(slot.lock().unwrap().blocks.is_empty());
    }

    #[test]
    fn strong_etag_upgrades_cached_identity_and_blocks_later_mismatch() {
        let slot = Default::default();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let first = audio_relay(&slot, &base, None);
        let server = thread::spawn(move || {
            let mut socket = request(&listener, "audio?new", "bytes=0-2");
            write!(
                socket,
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-2/10\r\nContent-Length: 3\r\n\r\n012"
            )
            .unwrap();
            let mut socket = request(&listener, "audio?new", "bytes=3-5");
            write!(
                socket,
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 3-5/10\r\nContent-Length: 3\r\nETag: \"v1\"\r\n\r\n345"
            )
            .unwrap();
            for _ in 0..2 {
                partial(request(&listener, "audio?new", "bytes=6-"), 6, "v2", "xxxx");
            }
        });
        assert_eq!(get(&first.main.local, "bytes=0-2").text().unwrap(), "012");
        drop(first);
        let second = audio_relay(&slot, &base, None);
        assert_eq!(get(&second.main.local, "bytes=3-5").text().unwrap(), "345");
        drop(second);
        let third = audio_relay(&slot, &base, None);
        assert!(get(&third.main.local, "bytes=0-").bytes().is_err());
        server.join().unwrap();
        assert_eq!(third.exhausted(true), Some(RouteTrack::Audio));
        assert!(slot.lock().unwrap().blocks.is_empty());
    }

    #[test]
    fn audio_blocks_preserve_head_and_recent_bytes_without_filling_holes() {
        let slot = Default::default();
        let old = AudioCache::attach(&slot, Some(&audio_key(1))).unwrap();
        {
            let mut state = old.lock().unwrap();
            for i in 0..128 {
                state.write(i * BLOCK as u64, &vec![i as u8; BLOCK]);
                let allocated = state
                    .blocks
                    .iter()
                    .map(|b| b.data.len() + b.valid.capacity() * size_of::<Range<usize>>())
                    .sum::<usize>()
                    + state.blocks.capacity() * size_of::<Block>();
                assert!(allocated <= LIMIT);
            }
            for i in 0..128 {
                let offset = i * BLOCK as u64;
                let data = state.read(offset, u64::MAX);
                if offset < HEAD || i >= 128 - MAX_BLOCKS as u64 + HEAD / BLOCK as u64 {
                    assert_eq!(data.unwrap().as_ref(), vec![i as u8; BLOCK]);
                } else {
                    assert!(data.is_none());
                }
            }
        }
        let new = AudioCache::attach(&slot, Some(&audio_key(2))).unwrap();
        assert!(old.lock().is_none());
        let mut state = new.lock().unwrap();
        assert!(state.read(0, 9).is_none());
        state.write(0, b"012");
        state.write(5, b"567");
        assert_eq!(state.read(0, 9).unwrap(), "012");
        assert!(state.read(3, 9).is_none());
        state.write(2, b"2345");
        assert_eq!(state.read(0, 9).unwrap(), "01234567");
    }

    #[test]
    fn full_range_with_ok_status_can_resume_on_another_route() {
        let (relay, listener) = fixture(&["one", "two"]);
        let server = thread::spawn(move || {
            let mut socket = request(&listener, "one", "bytes=0-");
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Range: bytes 0-9/10\r\nContent-Length: 10\r\nETag: \"same\"\r\nConnection: close\r\n\r\n01234").unwrap();
            drop(socket);
            partial(request(&listener, "two", "bytes=5-9"), 5, "same", "56789");
        });
        let response = get(&relay.candidate().url, "bytes=0-");
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 0-9/10");
        assert_eq!(response.text().unwrap(), "0123456789");
        server.join().unwrap();
    }

    #[test]
    fn ok_status_requires_a_verified_full_range() {
        for (range, headers) in [
            ("bytes=2-", "Content-Range: bytes 2-9/10\r\nContent-Length: 8"),
            ("bytes=0-4", "Content-Range: bytes 0-9/10\r\nContent-Length: 10"),
            ("bytes=0-", "Content-Range: bytes 0-9/10\r\nContent-Length: 9"),
            ("bytes=0-", "Content-Range: bytes 0-8/10\r\nContent-Length: 9"),
            ("bytes=0-", "Content-Range: bytes 0-9/10"),
            ("bytes=0-", "Content-Length: 10"),
        ] {
            let (relay, listener) = fixture(&["one"]);
            let server = thread::spawn(move || {
                let mut socket = request(&listener, "one", range);
                write!(socket, "HTTP/1.1 200 OK\r\n{headers}\r\nConnection: close\r\n\r\n").unwrap();
            });
            assert_eq!(get(&relay.candidate().url, range).status(), StatusCode::BAD_GATEWAY);
            server.join().unwrap();
        }
    }

    #[test]
    fn a_slow_first_body_can_lose_to_a_mirror_without_losing_the_first_chunk() {
        let (relay, listener) = fixture(&["slow", "mirror"]);
        let server = thread::spawn(move || {
            let mut slow = request(&listener, "slow", "bytes=0-");
            write!(slow, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-9/10\r\nContent-Length: 10\r\n\r\n").unwrap();
            partial(request(&listener, "mirror", "bytes=0-"), 0, "mirror", "0123456789");
        });
        runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let mut opened = relay.main.connect(0, 0, RequestedEnd::Open, Some(1)).await.unwrap();
                assert_eq!(opened.index, 1);
                let mut data = opened.first.unwrap().to_vec();
                while let Some(chunk) = opened.response.chunk().await.unwrap() {
                    data.extend_from_slice(&chunk);
                }
                assert_eq!(data, b"0123456789");
            });
        server.join().unwrap();
    }

    #[test]
    fn ready_body_respects_demand_range_and_cancellation_without_a_timer() {
        let (relay, _listener) = fixture(&["one"]);
        runtime::Builder::new_current_thread().build().unwrap().block_on(async {
            for cancel in [false, true] {
                let polls = Arc::new(AtomicUsize::new(0));
                let counter = polls.clone();
                let chunks = ["ab", "cd", "ef"].into_iter().map(move |bytes| {
                    counter.fetch_add(1, Ordering::Relaxed);
                    Ok::<_, io::Error>(Frame::data(Bytes::from_static(bytes.as_bytes())))
                });
                let body = reqwest::Body::wrap(StreamBody::new(stream::iter(chunks)));
                let mut transfer = Transfer::new(relay.main.clone(), 2, RequestedEnd::Bounded(5));
                transfer.source = Source::Upstream {
                    response: Response::new(body).into(),
                    retry: None,
                    read_deadline: Some(Instant::now() + RESPONSE_BUDGET),
                };
                assert_eq!(transfer.next().await.unwrap().unwrap(), "ab");
                assert_eq!(polls.load(Ordering::Relaxed), 1);
                if cancel {
                    relay.cancel_pending();
                    assert_eq!(transfer.next().await.unwrap_err().kind(), io::ErrorKind::Interrupted);
                    assert_eq!(polls.load(Ordering::Relaxed), 1);
                } else {
                    assert_eq!(transfer.next().await.unwrap().unwrap(), "cd");
                    assert!(transfer.next().await.unwrap().is_none());
                    assert_eq!(polls.load(Ordering::Relaxed), 2);
                }
            }
        });
    }

    #[test]
    fn pending_seek_preempts_ready_bytes_and_resumes_at_the_same_offset() {
        let (relay, listener) = fixture(&["old", "backup"]);
        let server = thread::spawn(move || {
            partial(request(&listener, "backup", "bytes=5-9"), 5, "same", "56789");
        });
        runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let mut transfer = Transfer::new(relay.main.clone(), 5, RequestedEnd::Bounded(9));
                transfer.routes = VecDeque::from([1]);
                transfer.source = Source::Upstream {
                    response: Response::new(reqwest::Body::from("stale")).into(),
                    retry: Some(relay.main.retry.subscribe()),
                    read_deadline: Some(Instant::now() + RESPONSE_BUDGET),
                };
                assert!(relay.retry_video_range());
                let mut bytes = Vec::new();
                while let Some(chunk) = transfer.next().await.unwrap() {
                    bytes.extend_from_slice(&chunk);
                }
                assert_eq!(bytes, b"56789");
                assert_eq!(transfer.offset, 10);
            });
        server.join().unwrap();
    }

    #[test]
    fn interrupted_body_resumes_at_next_byte_without_changing_downstream_response() {
        let (relay, listener) = fixture(&["one", "wrong-range", "wrong-file", "two"]);
        let server = thread::spawn(move || {
            partial(request(&listener, "one", "bytes=2-"), 2, "original", "234");
            partial(request(&listener, "wrong-range", "bytes=5-9"), 4, "original", "456789");
            partial(request(&listener, "wrong-file", "bytes=5-9"), 5, "different", "xxxxx");
            partial(request(&listener, "two", "bytes=5-9"), 5, "original", "56789");
        });
        let response = get(&relay.candidate().url, "bytes=2-");
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 2-9/10");
        assert_eq!(response.text().unwrap(), "23456789");
        assert!(relay.upstream().0.ends_with("/two"));
        assert_eq!(relay.exhausted(false), None);
        assert_eq!(get(&relay.candidate().url, "bytes=10-").status(), 416);
        assert_eq!(relay.exhausted(false), None);
        server.join().unwrap();
    }

    #[test]
    fn stalled_seek_switches_upstream_without_reloading_or_repeating_bytes() {
        use std::io::Read;
        let (relay, listener) = fixture(&["slow", "backup"]);
        assert!(!relay.retry_video_range());
        let server = thread::spawn(move || {
            let slow = request(&listener, "slow", "bytes=2-");
            partial(slow.try_clone().unwrap(), 2, "same", "234");
            partial(request(&listener, "backup", "bytes=5-9"), 5, "same", "56789");
        });
        let mut response = get(&relay.candidate().url, "bytes=2-");
        let mut prefix = [0; 3];
        response.read_exact(&mut prefix).unwrap();
        assert_eq!(&prefix, b"234");
        assert!(relay.retry_video_range());
        let mut rest = Vec::new();
        response.read_to_end(&mut rest).unwrap();
        assert_eq!(rest, b"56789");
        assert!(relay.upstream().0.ends_with("/backup"));
        server.join().unwrap();
    }

    #[test]
    fn seek_cancels_waiting_headers_without_exhausting_routes() {
        let (relay, listener) = fixture(&["one"]);
        let url = relay.candidate().url;
        let old = thread::spawn(move || get(&url, "bytes=3-").status());
        let _held = request(&listener, "one", "bytes=3-");
        relay.cancel_pending();
        assert_eq!(old.join().unwrap(), StatusCode::CONFLICT);
        assert_eq!(relay.exhausted(false), None);
        let server =
            thread::spawn(move || partial(request(&listener, "one", "bytes=7-"), 7, "same", "789"));
        assert_eq!(get(&relay.candidate().url, "bytes=7-").text().unwrap(), "789");
        server.join().unwrap();
    }

    #[test]
    fn retries_regular_routes_before_peers_and_honors_a_pinned_peer() {
        let urls = [
            "https://one.example",
            "https://two.example",
            "https://xy123.mcdn.example",
        ]
        .map(|url| Url::parse(url).unwrap());
        assert_eq!(route_attempts(&urls, 1), [1, 0, 1, 0, 2]);
        assert_eq!(route_attempts(&urls, 2), [0, 1, 0, 1, 2]);
        let mut pinned = urls;
        pinned.rotate_right(1);
        assert_eq!(route_attempts(&pinned, 0), [0, 1, 2, 1, 2]);
    }

    #[test]
    fn a_slow_body_on_the_first_route_can_continue_without_a_switch() {
        let (relay, listener) = fixture(&["one", "two", "three"]);
        let server = thread::spawn(move || {
            let mut socket = request(&listener, "one", "bytes=0-");
            write!(socket,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-9/10\r\nContent-Length: 10\r\nConnection: close\r\n\r\n0123").unwrap();
            thread::sleep(Duration::from_millis(100));
            socket.write_all(b"456789").unwrap();
        });
        let response = get(&relay.candidate().url, "bytes=0-");
        assert_eq!(response.text().unwrap(), "0123456789");
        server.join().unwrap();
        assert_eq!(relay.exhausted(false), None);
    }

    #[test]
    fn a_successful_retry_keeps_the_current_quality() {
        let (relay, listener) = fixture(&["one", "two"]);
        let server = thread::spawn(move || {
            for path in ["one", "two"] {
                let mut socket = request(&listener, path, "bytes=0-");
                write!(
                    socket,
                    "HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            }
            partial(request(&listener, "one", "bytes=0-"), 0, "same", "0123456789");
        });
        assert_eq!(get(&relay.candidate().url, "bytes=0-").text().unwrap(), "0123456789");
        assert_eq!(relay.exhausted(false), None);
        server.join().unwrap();
    }

    #[test]
    fn audio_resumes_with_a_fresh_url_after_the_cached_prefix_and_expired_range() {
        let slot = Default::default();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let video = audio_relay(&slot, &base, Some("video"));
        let server = thread::spawn(move || {
            let mut socket = request(&listener, "audio?video", "bytes=0-2");
            write!(socket, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-2/10\r\nContent-Length: 3\r\nETag: \"same\"\r\nConnection: close\r\n\r\n012").unwrap();
            let mut socket = request(&listener, "audio?new", "bytes=3-");
            write!(
                socket,
                "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            partial(request(&listener, "audio?fresh", "bytes=3-"), 3, "same", "3456789");
        });
        let audio = video.candidate().audio.unwrap();
        assert_eq!(get(&audio.primary, "bytes=0-2").text().unwrap(), "012");
        drop(video);
        let expired = audio_relay(&slot, &base, None);
        assert!(get(&expired.main.local, "bytes=0-").bytes().is_err());
        assert_eq!(expired.exhausted(true), Some(RouteTrack::Audio));
        drop(expired);
        let media = Media {
            audio_key: Some(audio_key(1)),
            volume: None,
            candidates: vec![MediaCandidate { url: format!("{base}/audio?fresh"), audio: None }],
            referer: "https://www.bilibili.com/".into(),
        };
        crate::ensure_tls_provider();
        let fresh = start(&media, Client::builder().no_proxy().build().unwrap(), &slot).unwrap();
        assert_eq!(get(&fresh.main.local, "bytes=0-").text().unwrap(), "0123456789");
        assert_eq!(fresh.exhausted(true), None);
        server.join().unwrap();
    }

    #[test]
    fn split_audio_exhaustion_is_reported_and_seek_clears_it() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let relay = audio_relay(&Default::default(), &base, Some("video"));
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let mut socket = request(&listener, "audio?video", "bytes=0-");
                write!(
                    socket,
                    "HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            }
        });
        let audio = relay.candidate().audio.unwrap();
        assert_eq!(get(&audio.primary, "bytes=0-").status(), StatusCode::BAD_GATEWAY);
        server.join().unwrap();
        assert_eq!(relay.exhausted(false), Some(RouteTrack::Audio));
        relay.cancel_pending();
        assert_eq!(relay.exhausted(false), None);
    }

    #[test]
    fn forbidden_routes_are_skipped_for_the_rest_of_the_range() {
        let (relay, listener) = fixture(&["old", "other"]);
        let server = thread::spawn(move || {
            for path in ["old", "other"] {
                let mut socket = request(&listener, path, "bytes=0-");
                write!(
                    socket,
                    "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            }
            partial(request(&listener, "old", "bytes=0-"), 0, "same", "0123456789");
        });
        assert_eq!(get(&relay.candidate().url, "bytes=0-").status(), StatusCode::BAD_GATEWAY);
        assert_eq!(relay.exhausted(false), Some(RouteTrack::Video));
        assert_eq!(get(&relay.candidate().url, "bytes=0-").text().unwrap(), "0123456789");
        server.join().unwrap();
    }

    #[test]
    fn retries_every_route_before_reporting_exhaustion() {
        let (relay, listener) = fixture(&["one", "two"]);
        let server = thread::spawn(move || {
            for path in ["one", "two", "one", "two"] {
                let mut socket = request(&listener, path, "bytes=0-");
                write!(
                    socket,
                    "HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            }
        });
        assert_eq!(get(&relay.candidate().url, "bytes=0-").status(), StatusCode::BAD_GATEWAY);
        assert_eq!(relay.exhausted(false), Some(RouteTrack::Video));
        assert_eq!(relay.exhausted(true), Some(RouteTrack::Audio));
        server.join().unwrap();
    }

    #[test]
    fn cancel_pending_during_weak_network_retries_recovers_without_leaking_exhaustion() {
        let (relay, listener) = fixture(&["slow", "backup"]);
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let server = thread::spawn(move || {
            let held = request(&listener, "slow", "bytes=0-");
            started_tx.send(()).unwrap();
            let _ = release_rx.recv_timeout(VOD_TIMEOUT);
            drop(held);
            partial(request(&listener, "slow", "bytes=0-"), 0, "same", "0123456789");
        });
        let url = relay.candidate().url;
        let first = thread::spawn(move || get(&url, "bytes=0-").status());
        started_rx.recv_timeout(VOD_TIMEOUT).unwrap();
        relay.cancel_pending();
        assert_eq!(first.join().unwrap(), StatusCode::CONFLICT);
        assert_eq!(relay.exhausted(false), None);
        release_tx.send(()).unwrap();
        assert_eq!(get(&relay.candidate().url, "bytes=0-").text().unwrap(), "0123456789");
        assert_eq!(relay.exhausted(false), None);
        server.join().unwrap();
    }

    mod property_tests {
        use super::*;
        use proptest::prelude::*;
        use std::collections::{BTreeSet, HashMap};

        #[derive(Clone, Debug)]
        enum SlotOp {
            Write { block: u64, intra: usize, len: usize, seed: u8 },
            Read { block: u64, intra: usize, span: u64 },
        }

        fn slot_op_strategy() -> impl Strategy<Value = SlotOp> {
            let max_block = (MAX_BLOCKS as u64) + 16;
            prop_oneof![
                (0u64..max_block, 0usize..BLOCK, 1usize..=64, any::<u8>())
                    .prop_map(|(block, intra, len, seed)| SlotOp::Write { block, intra, len, seed }),
                (0u64..max_block, 0usize..BLOCK, 0u64..=128)
                    .prop_map(|(block, intra, span)| { SlotOp::Read { block, intra, span } }),
            ]
        }

        fn url_strategy() -> impl Strategy<Value = Url> {
            prop_oneof![
                (0u8..8).prop_map(|i| Url::parse(&format!("https://cdn{i}.example/v.m4s")).unwrap()),
                (0u8..8).prop_map(|i| Url::parse(&format!("https://upos-{i}.bilivideo.com/v.m4s")).unwrap()),
                (0u8..8).prop_map(|i| Url::parse(&format!("https://xy{i}.mcdn.bilivideo.cn/v.m4s")).unwrap()),
                (0u8..8).prop_map(|i| Url::parse(&format!("https://b-peer{i}.bilivideo.com/v.m4s")).unwrap()),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 64,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn audio_slot_respects_budget_preserves_head_and_never_fills_holes(
                ops in prop::collection::vec(slot_op_strategy(), 1..=30),
            ) {
                let mut slot = AudioSlot::default();
                let mut model: HashMap<u64, u8> = HashMap::new();
                let mut head_blocks: BTreeSet<u64> = BTreeSet::new();

                for op in ops {
                    match op {
                        SlotOp::Write { block, intra, len, seed } => {
                            let offset = block * BLOCK as u64 + intra as u64;
                            let payload: Vec<u8> =
                                (0..len).map(|i| seed.wrapping_add(i as u8)).collect();
                            slot.write(offset, &payload);
                            for (i, &byte) in payload.iter().enumerate() {
                                let pos = offset + i as u64;
                                model.insert(pos, byte);
                                let blk_start = pos - (pos % BLOCK as u64);
                                if blk_start < HEAD {
                                    head_blocks.insert(blk_start);
                                }
                            }
                        }
                        SlotOp::Read { block, intra, span } => {
                            let offset = block * BLOCK as u64 + intra as u64;
                            let end = offset.saturating_add(span);
                            if let Some(bytes) = slot.read(offset, end) {
                                prop_assert!(!bytes.is_empty());
                                prop_assert!(offset + bytes.len() as u64 - 1 <= end);
                                for (i, &byte) in bytes.iter().enumerate() {
                                    let pos = offset + i as u64;
                                    prop_assert_eq!(model.get(&pos).copied(), Some(byte));
                                }
                            }
                        }
                    }

                    prop_assert!(slot.blocks.len() <= MAX_BLOCKS);
                    let allocated = slot
                        .blocks
                        .iter()
                        .map(|b| b.data.len() + b.valid.capacity() * size_of::<Range<usize>>())
                        .sum::<usize>()
                        + slot.blocks.capacity() * size_of::<Block>();
                    prop_assert!(allocated <= LIMIT);

                    let mut starts = BTreeSet::new();
                    for blk in &slot.blocks {
                        prop_assert_eq!(blk.start % BLOCK as u64, 0);
                        prop_assert!(starts.insert(blk.start));
                        prop_assert!(blk.valid.len() <= MAX_SPANS);
                        for r in &blk.valid {
                            prop_assert!(r.start < r.end && r.end <= BLOCK);
                        }
                        for pair in blk.valid.windows(2) {
                            prop_assert!(pair[0].end < pair[1].start);
                        }
                    }
                    for &head_start in &head_blocks {
                        prop_assert!(starts.contains(&head_start));
                    }
                }
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 128,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn route_attempts_covers_every_route_and_prioritizes_regular_before_pcdn(
                (urls, current) in prop::collection::vec(url_strategy(), 1..=10)
                    .prop_flat_map(|urls| {
                        let len = urls.len();
                        (Just(urls), 0usize..len)
                    }),
            ) {
                let attempts = route_attempts(&urls, current);
                let is_pcdn = |i: usize| urls[i].host_str().is_some_and(is_pcdn_host);

                for &i in &attempts {
                    prop_assert!(i < urls.len());
                }
                for i in 0..urls.len() {
                    let count = attempts.iter().filter(|&&x| x == i).count();
                    if is_pcdn(i) {
                        prop_assert_eq!(count, 1);
                    } else {
                        prop_assert_eq!(count, 2);
                    }
                }

                let pinned_peer = current == 0 && is_pcdn(0);
                let tail = if pinned_peer {
                    prop_assert_eq!(attempts[0], 0);
                    &attempts[1..]
                } else {
                    if !is_pcdn(current) {
                        prop_assert_eq!(attempts[0], current);
                    }
                    &attempts[..]
                };

                let mut seen_pcdn = false;
                for &i in tail {
                    if is_pcdn(i) {
                        seen_pcdn = true;
                    } else {
                        prop_assert!(!seen_pcdn);
                    }
                }
            }
        }
    }
}
