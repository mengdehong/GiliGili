use std::{
    fmt::{self, Write},
    num::NonZeroU64,
    time::Duration,
};

use prost::Message;
use serde::Deserialize;
use serde_json::value::RawValue;
use ureq::http::{HeaderValue, header};
use url::Url;

use crate::bilibili::network::ResponseRead;
use super::{Api, Envelope, RequestError, SITE, http_error, image_url, links::Bvid};

const DM_VIEW: &str = "https://app.bilibili.com/bilibili.community.service.dm.v1.DM/DmView";
const BODY_LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Clone)]
pub struct OnlineTrack {
    pub label: String,
    pub automatic: bool,
    url: Url,
}

impl Api {
    pub fn subtitle_tracks(
        &self,
        bvid: &Bvid,
        aid: Option<NonZeroU64>,
        cid: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<OnlineTrack>, RequestError> {
        let referer = format!("{SITE}video/{bvid}/");
        let mut info = self.play_info(bvid, cid, &referer, cookie, None)?;
        let tracks: Vec<_> = info.take_subtitles().collect();
        if tracks.is_empty()
            && info.login_mid.unwrap_or_default() == 0
            && let Some(aid) = info.aid.or(aid)
        {
            return self.guest_subtitle_tracks(aid, cid, &referer);
        }
        Ok(tracks)
    }

    pub fn last_watched_part(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Option<NonZeroU64>, RequestError> {
        let referer = format!("{SITE}video/{bvid}/");
        let info = self.play_info(bvid, cid, &referer, Some(cookie), Some(Duration::from_secs(2)))?;
        Ok(info.last_play_cid.and_then(NonZeroU64::new))
    }

    pub fn subtitle_document(
        &self,
        bvid: &Bvid,
        track: &OnlineTrack,
    ) -> Result<String, RequestError> {
        self.subtitle_body(track, &format!("{SITE}video/{bvid}/"))
    }

    pub(super) fn play_info(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        referer: &str,
        cookie: Option<&HeaderValue>,
        timeout: Option<Duration>,
    ) -> Result<WirePlayInfo, RequestError> {
        let mut request = self.envelope_request(
            "/x/player/v2",
            referer,
            [("bvid", bvid.as_str()), ("cid", &cid.to_string())],
            cookie,
        );
        if let Some(timeout) = timeout {
            request = request.timeout(timeout);
        }
        let info: WirePlayInfo = Envelope::read(request.call().map_err(http_error)?)?.into_data()?;
        if info.cid != cid {
            return Err(RequestError::Retryable(
                "哔哩哔哩返回了其他分 P 的播放信息。".into(),
            ));
        }
        Ok(info)
    }

    pub(super) fn subtitle_body(
        &self,
        track: &OnlineTrack,
        referer: &str,
    ) -> Result<String, RequestError> {
        self.transport
            .get(track.url.as_str())
            .header(header::REFERER, referer)
            .call()
            .map_err(http_error)?
            .read_text(BODY_LIMIT)
            .map_err(http_error)
    }

    fn guest_subtitle_tracks(
        &self,
        aid: NonZeroU64,
        cid: NonZeroU64,
        referer: &str,
    ) -> Result<Vec<OnlineTrack>, RequestError> {
        let request = DmViewRequest {
            aid: aid.get(),
            cid: cid.get(),
            video_type: 1,
        };
        let mut frame = vec![0];
        frame.extend_from_slice(&(request.encoded_len() as u32).to_be_bytes());
        request
            .encode(&mut frame)
            .expect("writing to Vec cannot fail");
        let mut response = self
            .transport
            .grpc_post(DM_VIEW)
            .header(header::REFERER, referer)
            .send(frame)
            .map_err(http_error)?;
        if response
            .headers()
            .get("grpc-status")
            .is_none_or(|status| status != "0")
        {
            return Err(RequestError::Retryable(
                "无法获取哔哩哔哩的游客字幕。".into(),
            ));
        }
        let body = response
            .read_bytes(BODY_LIMIT)
            .map_err(http_error)?;
        let invalid = || RequestError::Retryable("哔哩哔哩返回的字幕列表格式无效。".into());
        let ([compression, length @ ..], payload) =
            body.split_first_chunk::<5>().ok_or_else(invalid)?;
        if *compression != 0 || u32::from_be_bytes(*length) as usize != payload.len() {
            return Err(invalid());
        }
        let info = DmViewResponse::decode(payload).map_err(|_| invalid())?;
        Ok(info
            .subtitle
            .into_iter()
            .flat_map(|set| set.subtitles)
            .filter_map(WireSubtitle::into_track)
            .collect())
    }
}

#[derive(Deserialize)]
pub(super) struct WirePlayInfo {
    aid: Option<NonZeroU64>,
    cid: NonZeroU64,
    login_mid: Option<u64>,
    last_play_cid: Option<u64>,
    subtitle: Option<WireSubtitles>,
    pub(super) view_points: Option<Vec<ViewPoint>>,
    pub(super) dm_mask: Option<Box<RawValue>>,
}

impl WirePlayInfo {
    pub(super) fn take_subtitles(&mut self) -> impl Iterator<Item = OnlineTrack> + use<> {
        self.subtitle
            .take()
            .and_then(|set| set.subtitles)
            .unwrap_or_default()
            .into_iter()
            .filter_map(WireSubtitle::into_track)
    }
}

#[derive(Deserialize)]
pub(super) struct ViewPoint {
    pub(super) from: f64,
    pub(super) to: f64,
    pub(super) content: Option<String>,
}

#[derive(Deserialize)]
struct WireSubtitles {
    subtitles: Option<Vec<WireSubtitle>>,
}

#[derive(Message)]
struct DmViewRequest {
    #[prost(uint64, tag = "1")]
    aid: u64,
    #[prost(uint64, tag = "2")]
    cid: u64,
    #[prost(int32, tag = "3")]
    video_type: i32,
}

#[derive(Message)]
struct DmViewResponse {
    #[prost(message, optional, tag = "3")]
    subtitle: Option<DmSubtitles>,
}

#[derive(Message)]
struct DmSubtitles {
    #[prost(message, repeated, tag = "3")]
    subtitles: Vec<WireSubtitle>,
}

#[derive(Deserialize, Message)]
struct WireSubtitle {
    #[prost(string, optional, tag = "3")]
    lan: Option<String>,
    #[prost(string, optional, tag = "4")]
    lan_doc: Option<String>,
    #[prost(string, optional, tag = "5")]
    subtitle_url: Option<String>,
    #[serde(rename = "type")]
    #[prost(int32, optional, tag = "7")]
    kind: Option<i32>,
}

impl WireSubtitle {
    fn into_track(self) -> Option<OnlineTrack> {
        let url = image_url(self.subtitle_url.as_deref()?)?;
        let label = self
            .lan_doc
            .filter(|label| !label.is_empty())
            .or(self.lan.filter(|label| !label.is_empty()))
            .unwrap_or_else(|| "字幕".into());
        Some(OnlineTrack {
            label,
            automatic: self.kind == Some(1),
            url,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubtitleFormat {
    WebVtt,
    Srt,
    Json,
}

#[derive(Debug)]
pub enum ExportError {
    ExpectedObject,
    InvalidDocument(serde_json::Error),
    InvalidCue { index: usize, reason: String },
}

impl fmt::Display for ExportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExpectedObject => formatter.write_str("expected a Bilibili subtitle object"),
            Self::InvalidDocument(error) => write!(formatter, "invalid Bilibili subtitle: {error}"),
            Self::InvalidCue { index, reason } => {
                write!(formatter, "invalid subtitle body[{index}]: {reason}")
            }
        }
    }
}

impl std::error::Error for ExportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidDocument(error) => Some(error),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct Document<'a> {
    #[serde(borrow)]
    body: Vec<&'a RawValue>,
}

#[derive(Deserialize)]
struct BilibiliCue {
    from: f64,
    to: f64,
    content: String,
}

struct TimedCue {
    from: f64,
    start_ms: u64,
    end_ms: u64,
    text: String,
}

pub fn export_bilibili(json: &str, format: SubtitleFormat) -> Result<String, ExportError> {
    if !json.trim_start().starts_with('{') {
        return Err(ExportError::ExpectedObject);
    }
    let document: Document<'_> =
        serde_json::from_str(json).map_err(ExportError::InvalidDocument)?;
    let mut cues = Vec::new();
    for (index, raw) in document.body.into_iter().enumerate() {
        let invalid = |reason| ExportError::InvalidCue { index, reason };
        if !raw.get().starts_with('{') {
            return Err(invalid(
                "expected an object with from, to, and content fields".into(),
            ));
        }
        let cue: BilibiliCue =
            serde_json::from_str(raw.get()).map_err(|error| invalid(error.to_string()))?;
        if format == SubtitleFormat::Json {
            continue;
        }

        let start_ms = milliseconds(cue.from).ok_or_else(|| {
            invalid("from must be a finite, nonnegative time within the millisecond range".into())
        })?;
        let end_ms = milliseconds(cue.to).ok_or_else(|| {
            invalid("to must be a finite, nonnegative time within the millisecond range".into())
        })?;
        if cue.to <= cue.from {
            return Err(invalid("to must be greater than from".into()));
        }
        let text = cue.content.replace("\r\n", "\n").replace('\r', "\n");
        let text = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if !text.is_empty() {
            cues.push(TimedCue {
                from: cue.from,
                start_ms,
                end_ms: end_ms.max(start_ms + 1),
                text,
            });
        }
    }

    if format == SubtitleFormat::Json {
        return Ok(json.to_owned());
    }
    cues.sort_by(|left, right| {
        left.from
            .partial_cmp(&right.from)
            .expect("cue times are finite")
    });
    let (mut output, separator) = match format {
        SubtitleFormat::WebVtt => (String::from("WEBVTT\n\n"), '.'),
        SubtitleFormat::Srt => (String::new(), ','),
        SubtitleFormat::Json => unreachable!(),
    };
    for (index, cue) in cues.into_iter().enumerate() {
        if format == SubtitleFormat::Srt {
            writeln!(output, "{}", index + 1).unwrap();
        }
        let start = timestamp(cue.start_ms, separator);
        let end = timestamp(cue.end_ms, separator);
        let text = if format == SubtitleFormat::WebVtt {
            cue.text
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        } else {
            cue.text
        };
        write!(output, "{start} --> {end}\n{text}\n\n").unwrap();
    }
    Ok(output)
}

fn milliseconds(seconds: f64) -> Option<u64> {
    let millis = (seconds * 1_000.0).round();
    (seconds >= 0.0 && millis < u64::MAX as f64).then_some(millis as u64)
}

fn timestamp(millis: u64, separator: char) -> String {
    let hours = millis / 3_600_000;
    let minutes = millis / 60_000 % 60;
    let seconds = millis / 1_000 % 60;
    let fraction = millis % 1_000;
    format!("{hours:02}:{minutes:02}:{seconds:02}{separator}{fraction:03}")
}
