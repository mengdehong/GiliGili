mod bcc;

use std::{num::NonZeroU64, sync::Arc, time::Duration};

use app_core::{
    network::NetworkFailure,
    subtitles::{OnlineTrack, SubtitleFormat, Subtitles},
};
use http::{HeaderValue, header};
use prost::Message;
use serde::Deserialize;
use serde_json::value::RawValue;

use super::{
    Api, Request, RequestError, SITE, cache, grpc, http_error, image_url, links::Bvid,
    network::HttpError, signing,
};
use crate::bilibili::network::ResponseRead;

const DM_VIEW: &str = "https://app.bilibili.com/bilibili.community.service.dm.v1.DM/DmView";
const BODY_LIMIT: u64 = app_core::subtitles::MAX_TRACK_BYTES as u64;

impl Api {
    pub(super) fn cached_play_info(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        referer: &str,
        cookie: Option<&HeaderValue>,
        timeout: Option<Duration>,
    ) -> Result<Arc<WirePlayInfo>, RequestError> {
        if app_core::network::ReadContext::current().cancelled() {
            return Err(http_error(HttpError::Cancelled));
        }
        let key = cache::PlayInfoKey::new(bvid, cid, cookie, self.cache.generation());
        let api = self.clone();
        let bvid = bvid.clone();
        let referer = referer.to_owned();
        let cookie = cookie.cloned();
        self.play_infos.get(
            key,
            timeout,
            || RequestError::Network(NetworkFailure::Timeout),
            move || api.fetch_play_info(&bvid, cid, &referer, cookie.as_ref()).map(Arc::new),
        )
    }

    fn fetch_play_info(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        referer: &str,
        cookie: Option<&HeaderValue>,
    ) -> Result<WirePlayInfo, RequestError> {
        let request =
            match self.sign_wbi_query([("bvid", bvid.to_string()), ("cid", cid.to_string())], cookie) {
                Ok(query) => self.envelope_request("/x/player/wbi/v2", referer, query, cookie),
                Err(signing::WbiError::MissingKeys | signing::WbiError::Rejected(..))
                    if cookie.is_none() =>
                {
                    self.envelope_request(
                        "/x/player/v2",
                        referer,
                        [("bvid", bvid.as_str()), ("cid", &cid.to_string())],
                        None,
                    )
                }
                Err(error) => return Err(error.into()),
            };
        self.read_play_info(request, cid)
    }

    fn read_play_info(
        &self,
        request: Request<'_>,
        cid: NonZeroU64,
    ) -> Result<WirePlayInfo, RequestError> {
        let info: WirePlayInfo = self.read_envelope(request.call().map_err(http_error)?)?.into_data()?;
        if info.cid != cid {
            return Err(RequestError::Retryable("哔哩哔哩返回了其他分 P 的播放信息。".into()));
        }
        Ok(info)
    }

    fn subtitle_body(&self, track: &OnlineTrack, referer: &str) -> Result<String, RequestError> {
        self.transport
            .get(track.url().as_str())
            .limit(BODY_LIMIT)
            .header(header::REFERER, referer)
            .call()
            .map_err(http_error)?
            .read_text(BODY_LIMIT)
            .map_err(http_error)
    }

    pub(super) fn cached_subtitle(
        &self,
        track: &OnlineTrack,
        referer: &str,
    ) -> Result<String, RequestError> {
        let json = self.subtitle_body(track, referer)?;
        bcc::cached(&json, self.budget.extra_limit(app_core::subtitles::MAX_CUES))
            .map_err(|_| RequestError::InvalidResponse("哔哩哔哩返回的字幕格式无效或超出限制。".into()))
    }

    pub(super) fn tracks_from_info(
        &self,
        info: &WirePlayInfo,
        aid: Option<NonZeroU64>,
        referer: &str,
    ) -> Result<Vec<OnlineTrack>, RequestError> {
        let tracks = info.subtitles();
        if tracks.is_empty()
            && info.login_mid.unwrap_or_default() == 0
            && let Some(aid) = info.aid.or(aid)
        {
            return self.guest_subtitle_tracks(aid, info.cid, referer);
        }
        Ok(tracks)
    }

    fn guest_subtitle_tracks(
        &self,
        aid: NonZeroU64,
        cid: NonZeroU64,
        referer: &str,
    ) -> Result<Vec<OnlineTrack>, RequestError> {
        let request = DmViewRequest { aid: aid.get(), cid: cid.get(), video_type: 1 };
        let frame = grpc::frame_bytes(request.encode_to_vec(), false)
            .map_err(|_| RequestError::Unavailable("无法在游客模式下构造字幕请求。".into()))?;
        let mut response = self
            .transport
            .grpc_post(DM_VIEW)
            .header(header::REFERER, referer)
            .send(frame)
            .map_err(http_error)?;
        grpc::check_status(response.headers())
            .map_err(|_| RequestError::Retryable("无法在游客模式下获取哔哩哔哩字幕。".into()))?;
        let body = response.read_bytes(BODY_LIMIT).map_err(http_error)?;
        let info: DmViewResponse = grpc::decode_frame(&body, BODY_LIMIT)
            .ok_or_else(|| RequestError::InvalidResponse("哔哩哔哩返回的字幕列表格式无效。".into()))?;
        Ok(info
            .subtitle
            .into_iter()
            .flat_map(|set| set.subtitles)
            .filter_map(|subtitle| subtitle.to_track())
            .collect())
    }
}

#[derive(Deserialize)]
pub(super) struct WirePlayInfo {
    aid: Option<NonZeroU64>,
    pub(super) cid: NonZeroU64,
    pub(super) login_mid: Option<u64>,
    pub(super) last_play_cid: Option<u64>,
    pub(super) last_play_time: Option<i64>,
    subtitle: Option<WireSubtitles>,
    #[serde(default)]
    pub(super) view_points: serde_json::Value,
    pub(super) dm_mask: Option<Box<RawValue>>,
}

impl WirePlayInfo {
    pub(super) fn subtitles(&self) -> Vec<OnlineTrack> {
        self.subtitle
            .as_ref()
            .and_then(|set| set.subtitles.as_ref())
            .into_iter()
            .flatten()
            .filter_map(WireSubtitle::to_track)
            .collect()
    }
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
    fn to_track(&self) -> Option<OnlineTrack> {
        let url = image_url(self.subtitle_url.as_deref()?)?;
        let automatic =
            self.kind == Some(1) || self.lan.as_deref().is_some_and(|lan| lan.starts_with("ai-"));
        let label = self
            .lan_doc
            .as_deref()
            .filter(|label| !label.is_empty())
            .or_else(|| self.lan.as_deref().filter(|label| !label.is_empty()))
            .unwrap_or("字幕");
        let (label, automatic) = app_core::subtitles::track_label(label, automatic);
        Some(OnlineTrack::new(label.to_owned(), automatic, url))
    }
}

impl Subtitles for Api {
    fn subtitle_tracks(
        &self,
        bvid: &Bvid,
        aid: Option<NonZeroU64>,
        cid: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Vec<OnlineTrack>, RequestError> {
        let referer = format!("{SITE}video/{bvid}/");
        let info = self.cached_play_info(bvid, cid, &referer, cookie, None)?;
        self.tracks_from_info(&info, aid, &referer)
    }

    fn last_watched_part(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        cookie: &HeaderValue,
    ) -> Result<Option<NonZeroU64>, RequestError> {
        let referer = format!("{SITE}video/{bvid}/");
        let info =
            self.cached_play_info(bvid, cid, &referer, Some(cookie), Some(Duration::from_secs(2)))?;
        Ok(info.last_play_cid.and_then(NonZeroU64::new))
    }

    fn subtitle_cues(
        &self,
        bvid: &Bvid,
        track: &OnlineTrack,
        max_cues: usize,
    ) -> Result<Vec<media_core::subtitles::Cue>, RequestError> {
        let json = self.subtitle_body(track, &format!("{SITE}video/{bvid}/"))?;
        bcc::timed(&json, max_cues)
            .map_err(|_| RequestError::InvalidResponse("无法识别字幕格式或内容超出限制。".into()))
    }

    fn subtitle_text(
        &self,
        bvid: &Bvid,
        track: &OnlineTrack,
        format: SubtitleFormat,
    ) -> Result<String, RequestError> {
        let json = self.subtitle_body(track, &format!("{SITE}video/{bvid}/"))?;
        bcc::export_bilibili(&json, format).map_err(|error| RequestError::Retryable(error.to_string()))
    }

    fn import_bcc(&self, source: &str) -> Result<String, String> {
        bcc::export_bilibili(source.trim_start_matches('\u{feff}'), SubtitleFormat::WebVtt)
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_tracks_survive_missing_type_and_redundant_labels() {
        for (lan, label, kind, automatic) in [
            ("ai-zh", "中文（自动生成）", None, true),
            ("zh-Hans", "中文", Some(1), true),
            ("zh-Hans", "中文", Some(0), false),
        ] {
            let track = WireSubtitle {
                lan: Some(lan.into()),
                lan_doc: Some(label.into()),
                subtitle_url: Some("//i0.hdslb.com/subtitle.json".into()),
                kind,
            }
            .to_track()
            .unwrap();
            assert_eq!(track.automatic, automatic);
            assert_eq!(track.label, "中文");
        }
    }
}
