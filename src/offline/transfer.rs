use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use ureq::{
    Agent,
    http::{HeaderValue, StatusCode, header},
    tls::{RootCerts, TlsConfig, TlsProvider},
};

use crate::bilibili::{
    Api, USER_AGENT,
    download::{Group, Quality, Track},
};

use super::{Entry, Kind, Metadata, Options, Progress, read_json, write_file, write_json};

const TRANSFER: &str = "transfer.json";
const MEDIA: &str = "media.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Piece {
    identity: String,
    size: Option<u64>,
    etag: Option<String>,
    pub duration_ms: u64,
}

impl Piece {
    fn matches(&self, previous: &Self) -> bool {
        self.identity == previous.identity
            && self.size.is_some()
            && self.size == previous.size
            && self.etag == previous.etag
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Files {
    pub video: Vec<Piece>,
    pub audio: Option<Piece>,
    pub duration_ms: u64,
}

impl Files {
    fn piece_mut(&mut self, index: usize) -> &mut Piece {
        if index < self.video.len() {
            &mut self.video[index]
        } else {
            self.audio.as_mut().expect("this track is audio")
        }
    }

    fn tracks<'a>(&'a self, directory: &'a Path) -> impl Iterator<Item = (PathBuf, &'a Piece)> {
        self.video
            .iter()
            .enumerate()
            .map(move |(index, track)| (video_path(directory, index), track))
            .chain(
                self.audio
                    .iter()
                    .map(|track| (audio_path(directory), track)),
            )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateKind {
    Danmaku,
    Sponsor,
    Group,
    Volume,
    PlayInfo,
}

impl UpdateKind {
    pub const ALL: [Self; 5] = [
        Self::Danmaku,
        Self::Sponsor,
        Self::Group,
        Self::Volume,
        Self::PlayInfo,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Danmaku => "弹幕",
            Self::Sponsor => "空降片段",
            Self::Group => "合集信息",
            Self::Volume => "音量均衡",
            Self::PlayInfo => "字幕和分段信息",
        }
    }
}

pub(super) fn video_path(directory: &Path, index: usize) -> PathBuf {
    directory.join(format!("video-{index}.mp4"))
}

pub(super) fn audio_path(directory: &Path) -> PathBuf {
    directory.join("audio.m4a")
}

fn size(path: &Path) -> u64 {
    path.metadata()
        .ok()
        .filter(|info| info.is_file())
        .map_or(0, |info| info.len())
}

pub(super) fn completed(directory: &Path, kind: Kind) -> io::Result<Option<Files>> {
    let files: Option<Files> = read_json(&directory.join(MEDIA))?;
    Ok(files.filter(|files| {
        let has_tracks = match kind {
            Kind::Video => !files.video.is_empty(),
            Kind::Audio => files.video.is_empty() && files.audio.is_some(),
        };
        has_tracks && files.tracks(directory).all(|(path, part)| {
                part.size
                    .is_some_and(|expected| expected > 0 && size(&path) == expected)
            })
    }))
}

pub(super) fn progress(directory: &Path) -> io::Result<Progress> {
    let files: Option<Files> = match read_json(&directory.join(MEDIA))? {
        Some(files) => Some(files),
        None => read_json(&directory.join(TRANSFER))?,
    };
    Ok(files.map_or_else(Progress::default, |files| stats(directory, &files)))
}

fn stats(directory: &Path, files: &Files) -> Progress {
    files.tracks(directory).fold(
        Progress {
            bytes: 0,
            total: Some(0),
        },
        |mut progress, (path, part)| {
            progress.bytes = progress.bytes.saturating_add(size(&path));
            progress.total = progress
                .total
                .zip(part.size)
                .map(|(total, size)| total.saturating_add(size));
            progress
        },
    )
}

pub fn download(
    api: &Api,
    entry: &Entry,
    cookie: Option<&HeaderValue>,
    cancelled: &AtomicBool,
    mut report: impl FnMut(Progress),
) -> Result<u64, String> {
    let directory = entry.directory();
    if let Some(files) = completed(&directory, entry.options.kind()).map_err(io_error)? {
        return Ok(files.duration_ms);
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err("下载已停止。".into());
    }
    fs::create_dir_all(&directory).map_err(io_error)?;
    let streams = api
        .download_streams(&entry.episode, entry.options.request_quality(), cookie)
        .map_err(|error| error.to_string())?;
    let (video, audio) = match entry.options {
        Options::Video { video, audio, .. } => {
            let video = choose(&streams.video, video, "画质")?;
            let audio = match audio {
                Some(id) => Some(choose(&streams.audio, id, "音质")?),
                None => streams.audio.first(),
            };
            (video.tracks.as_slice(), audio.and_then(|quality| quality.tracks.first()))
        }
        Options::Audio { audio_quality } => {
            let audio = choose(&streams.audio, audio_quality, "音质")?;
            (&[][..], audio.tracks.first())
        }
    };
    let remote = video.iter().chain(audio);
    let transport = Transport::new(&streams.referer, cancelled);
    let journal = directory.join(TRANSFER);
    let previous: Option<Files> = read_json(&journal).map_err(io_error)?;
    let previous = match previous {
        Some(files) => Some(files),
        None => read_json(&directory.join(MEDIA)).map_err(io_error)?,
    };
    let old = previous
        .as_ref()
        .map(|files| {
            files
                .tracks(&directory)
                .map(|(path, part)| (path, part.clone()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut pieces = remote
        .clone()
        .enumerate()
        .map(|(index, track)| {
            let previous = old
                .get(index)
                .filter(|(path, _)| size(path) > 0)
                .map(|(_, part)| part);
            transport.piece(track, previous)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut files = Files {
        audio: audio.and_then(|_| pieces.pop()),
        video: pieces,
        duration_ms: if streams.duration_ms > 0 {
            streams.duration_ms
        } else {
            entry.episode.duration_ms
        },
    };
    for (path, piece) in files.tracks(&directory) {
        let same = old
            .iter()
            .any(|(old_path, old)| old_path == &path && piece.matches(old));
        if path.exists() && (!same || piece.size.is_some_and(|size| self::size(&path) > size)) {
            fs::remove_file(path).map_err(io_error)?;
        }
    }
    for (path, _) in old {
        if !files.tracks(&directory).any(|(current, _)| current == path) {
            fs::remove_file(&path).or_else(missing).map_err(io_error)?;
        }
    }
    fs::remove_file(directory.join(MEDIA))
        .or_else(missing)
        .map_err(io_error)?;
    write_json(&journal, &files).map_err(io_error)?;
    let mut progress = stats(&directory, &files);
    report(progress);
    let mut reported = Instant::now();
    let mut track_progress = |change: i128| {
        progress.bytes = u64::try_from(i128::from(progress.bytes) + change).unwrap_or(0);
        if reported.elapsed() >= Duration::from_millis(150) {
            report(progress);
            reported = Instant::now();
        }
    };
    for (index, track) in remote.enumerate() {
        let path = if index < files.video.len() {
            video_path(&directory, index)
        } else {
            audio_path(&directory)
        };
        let mut piece = files.piece_mut(index).clone();
        piece.size =
            Some(
                transport.fetch(track, &path, &mut piece, &mut track_progress, |piece| {
                    *files.piece_mut(index) = piece.clone();
                    write_json(&journal, &files)
                })?,
            );
        *files.piece_mut(index) = piece;
    }
    write_json(&journal, &files).map_err(io_error)?;
    report(stats(&directory, &files));
    transport.check()?;

    let mut episode = entry.episode.clone();
    episode.duration_ms = files.duration_ms;
    let mut info = Metadata {
        volume: streams.volume,
        clips: streams.clips,
        ..Metadata::default()
    };
    if let Some(url) = &episode.cover {
        let result = api
            .cover(url)
            .map_err(|error| error.to_string())
            .and_then(|bytes| write_file(&directory.join("cover.img"), &bytes).map_err(io_error));
        warn(&mut info, "封面", result);
    }
    if let Options::Video { play_info, .. } = entry.options {
        transport.check()?;
        let result = api
            .download_danmaku(&episode, cookie)
            .map_err(|error| error.to_string())
            .and_then(|bytes| write_file(&directory.join("danmaku.pb"), &bytes).map_err(io_error));
        warn(&mut info, "弹幕", result);
        transport.check()?;
        if episode.episode_id.is_none() {
            let result = api
                .download_sponsor(&episode)
                .map(|clips| info.clips = clips)
                .map_err(|error| error.to_string());
            warn(&mut info, "空降片段", result);
        }
        transport.check()?;
        if play_info {
            let result = api
                .download_play_info(&episode, cookie)
                .map(|play| {
                    info.subtitles = play.subtitles;
                    info.chapters = play.chapters;
                })
                .map_err(|error| error.to_string());
            warn(&mut info, "字幕和分段信息", result);
        }
    }
    transport.check()?;
    write_json(&directory.join("info.json"), &info).map_err(io_error)?;
    fs::rename(&journal, directory.join(MEDIA)).map_err(io_error)?;
    Ok(files.duration_ms)
}

fn choose<'a>(qualities: &'a [Quality], id: u32, label: &str) -> Result<&'a Quality, String> {
    qualities
        .iter()
        .find(|quality| quality.id == id && !quality.tracks.is_empty())
        .ok_or_else(|| format!("此分集没有所选{label}（{id}）。"))
}

fn warn(info: &mut Metadata, label: &str, result: Result<(), String>) {
    if let Err(error) = result {
        info.warnings.push(format!("{label}：{error}"));
    }
}

pub fn update(
    api: &Api,
    entry: &Entry,
    kind: UpdateKind,
    cookie: Option<&HeaderValue>,
) -> Result<Option<Option<Group>>, String> {
    let episode = &entry.episode;
    let directory = entry.directory();
    let info_path = directory.join("info.json");
    let mut info = entry.metadata().map_err(io_error)?;
    let mut group = None;
    match kind {
        UpdateKind::Danmaku => {
            let bytes = api
                .download_danmaku(episode, cookie)
                .map_err(|error| error.to_string())?;
            write_file(&directory.join("danmaku.pb"), &bytes).map_err(io_error)?;
        }
        UpdateKind::Sponsor if episode.episode_id.is_none() => {
            info.clips = api
                .download_sponsor(episode)
                .map_err(|error| error.to_string())?;
        }
        UpdateKind::Sponsor | UpdateKind::Volume => {
            let streams = api
                .download_streams(episode, entry.options.request_quality(), cookie)
                .map_err(|error| error.to_string())?;
            if kind == UpdateKind::Volume {
                info.volume = streams.volume;
            } else {
                info.clips = streams.clips;
            }
        }
        UpdateKind::Group => {
            group = Some(
                api.download_group(episode, cookie)
                    .map_err(|error| error.to_string())?,
            );
        }
        UpdateKind::PlayInfo => {
            let play = api
                .download_play_info(episode, cookie)
                .map_err(|error| error.to_string())?;
            info.subtitles = play.subtitles;
            info.chapters = play.chapters;
        }
    }
    info.warnings
        .retain(|warning| !warning.starts_with(kind.label()));
    write_json(&info_path, &info).map_err(io_error)?;
    Ok(group)
}

fn io_error(error: io::Error) -> String {
    format!("无法读写缓存文件。{error}")
}

fn missing(error: io::Error) -> io::Result<()> {
    if error.kind() == io::ErrorKind::NotFound {
        Ok(())
    } else {
        Err(error)
    }
}

struct Transport<'a> {
    agent: Agent,
    referer: &'a str,
    cancelled: &'a AtomicBool,
}

struct Range {
    start: u64,
    end: u64,
    total: u64,
}

enum TransferError {
    Remote(String),
    Disk(io::Error),
}

impl From<String> for TransferError {
    fn from(error: String) -> Self {
        Self::Remote(error)
    }
}

impl From<io::Error> for TransferError {
    fn from(error: io::Error) -> Self {
        Self::Disk(error)
    }
}

impl Range {
    fn parse(value: &HeaderValue) -> Option<Self> {
        let (range, total) = value
            .to_str()
            .ok()?
            .strip_prefix("bytes ")?
            .split_once('/')?;
        let (start, end) = range.split_once('-')?;
        let (start, end, total) = (start.parse().ok()?, end.parse().ok()?, total.parse().ok()?);
        (start <= end && end < total).then_some(Self { start, end, total })
    }
}

impl<'a> Transport<'a> {
    fn new(referer: &'a str, cancelled: &'a AtomicBool) -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent = Agent::config_builder()
            .https_only(true)
            .user_agent(USER_AGENT)
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_per_read(Some(Duration::from_secs(8)))
            .tls_config(tls)
            .build()
            .new_agent();
        Self {
            agent,
            referer,
            cancelled,
        }
    }

    fn check(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Relaxed) {
            Err("下载已停止。".into())
        } else {
            Ok(())
        }
    }

    fn request(&self, url: &str, range: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
        self.check()?;
        self.agent
            .get(url)
            .header(header::RANGE, range)
            .header(header::REFERER, self.referer)
            .header(header::ACCEPT_ENCODING, "identity")
            .call()
            .map_err(|error| format!("媒体请求失败。{error}"))
    }

    fn piece(&self, track: &Track, previous: Option<&Piece>) -> Result<Piece, String> {
        let mut last = "没有可用的媒体地址。".to_owned();
        let mut first = None;
        for url in &track.urls {
            match self.request(url, "bytes=0-0").and_then(|response| {
                Ok((
                    response_size(&response)?,
                    etag(&response).map(str::to_owned),
                ))
            }) {
                Ok((size, etag)) => {
                    let piece = Piece {
                        identity: track.identity.clone(),
                        size: size.or(track.size),
                        etag,
                        duration_ms: track.duration_ms,
                    };
                    if previous.is_none_or(|previous| piece.matches(previous)) {
                        return Ok(piece);
                    }
                    first.get_or_insert(piece);
                }
                Err(error) => last = error,
            }
            self.check()?;
        }
        first.ok_or(last)
    }

    fn fetch(
        &self,
        track: &Track,
        path: &Path,
        expected: &mut Piece,
        report: &mut impl FnMut(i128),
        mut save: impl FnMut(&Piece) -> io::Result<()>,
    ) -> Result<u64, String> {
        let mut offset = size(path);
        if expected.size == Some(offset) && offset > 0 {
            return Ok(offset);
        }
        let mut file = File::options()
            .create(true)
            .append(true)
            .open(path)
            .map_err(io_error)?;
        loop {
            let mut last = "没有可用的媒体地址。".to_owned();
            let mut advanced = false;
            for url in &track.urls {
                self.check()?;
                match self.receive(url, &mut file, &mut offset, expected, report, &mut save) {
                    Ok(true) => {
                        file.sync_all().map_err(io_error)?;
                        return (offset > 0)
                            .then_some(offset)
                            .ok_or_else(|| "媒体文件为空。".into());
                    }
                    Ok(false) => {
                        advanced = true;
                        break;
                    }
                    Err(TransferError::Remote(error)) => last = error,
                    Err(TransferError::Disk(error)) => return Err(io_error(error)),
                }
            }
            if !advanced {
                return Err(last);
            }
        }
    }

    fn receive(
        &self,
        url: &str,
        file: &mut File,
        offset: &mut u64,
        expected: &mut Piece,
        report: &mut impl FnMut(i128),
        save: &mut impl FnMut(&Piece) -> io::Result<()>,
    ) -> Result<bool, TransferError> {
        let mut response = self.request(url, &format!("bytes={offset}-"))?;
        let total = response_size(&response)?;
        let partial = response.status() == StatusCode::PARTIAL_CONTENT;
        let received_tag = etag(&response);
        if matches!((expected.size, total), (Some(expected), Some(total)) if expected != total)
            || (partial
                && *offset > 0
                && expected
                    .etag
                    .as_deref()
                    .is_some_and(|expected| received_tag != Some(expected)))
        {
            return Err(TransferError::Remote("媒体内容在下载期间发生变化。".into()));
        }
        let target = if partial {
            let range = content_range(&response)?;
            if range.start != *offset {
                return Err(TransferError::Remote(
                    "服务器返回的媒体起始位置有误。".into(),
                ));
            }
            Some(range.end + 1)
        } else {
            if *offset > 0 {
                file.set_len(0)?;
                report(-i128::from(*offset));
                *offset = 0;
            }
            total.or(expected.size)
        };
        if *offset == 0 && expected.etag.as_deref() != received_tag {
            expected.etag = received_tag.map(str::to_owned);
            save(expected)?;
        }
        let mut reader = response.body_mut().as_reader();
        let mut buffer = [0; 64 * 1024];
        loop {
            self.check()?;
            let len = reader
                .read(&mut buffer)
                .map_err(|error| format!("媒体下载中断。{error}"))?;
            if len == 0 {
                break;
            }
            let next = offset.saturating_add(len as u64);
            if target.is_some_and(|target| next > target) {
                return Err(TransferError::Remote(
                    "服务器返回了超出范围的媒体数据。".into(),
                ));
            }
            file.write_all(&buffer[..len])?;
            *offset = next;
            report(len as i128);
        }
        if target.is_some_and(|target| *offset != target) {
            return Err(TransferError::Remote("收到的媒体数据不完整。".into()));
        }
        Ok(total.or(expected.size).is_none_or(|total| *offset == total))
    }
}

fn etag(response: &ureq::http::Response<ureq::Body>) -> Option<&str> {
    let value = response.headers().get(header::ETAG)?.to_str().ok()?;
    (value.starts_with('"') && value.ends_with('"')).then_some(value)
}

fn content_range(response: &ureq::http::Response<ureq::Body>) -> Result<Range, String> {
    response
        .headers()
        .get(header::CONTENT_RANGE)
        .and_then(Range::parse)
        .ok_or_else(|| "媒体响应缺少有效的数据范围。".into())
}

fn response_size(response: &ureq::http::Response<ureq::Body>) -> Result<Option<u64>, String> {
    if response
        .headers()
        .get(header::CONTENT_ENCODING)
        .is_some_and(|value| value != "identity")
    {
        return Err("服务器返回了压缩的媒体响应。".into());
    }
    match response.status() {
        StatusCode::PARTIAL_CONTENT => Ok(Some(content_range(response)?.total)),
        StatusCode::OK => Ok(response
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok()?.parse().ok())),
        status => Err(format!("无法下载媒体（HTTP {status}）。")),
    }
}
