use std::num::NonZeroU64;

use app_core::segments::{
    Action, Category, CommunitySegment, DEFAULT_SERVER, PgcKind, SegmentSpec, Segments, Vote,
    server_url, valid_user_id,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::http::header;
use url::Url;

use super::{Api, RequestError, links::Bvid};
use crate::bilibili::network::{HttpError, ResponseRead};

const CLIENT: &str = concat!("GiliGili/", env!("CARGO_PKG_VERSION"));

pub(super) fn pgc_kind(kind: &str) -> Option<PgcKind> {
    match kind {
        "CLIP_TYPE_OP" => Some(PgcKind::Opening),
        "CLIP_TYPE_ED" => Some(PgcKind::Ending),
        _ => None,
    }
}

fn endpoint(server: &str, route: &str) -> Result<Url, RequestError> {
    let mut url = server_url(server).map_err(|error| RequestError::Unavailable(error.into()))?;
    url.path_segments_mut()
        .expect("HTTPS URL can be a base")
        .pop_if_empty()
        .extend(["api", route]);
    Ok(url)
}

impl Segments for Api {
    fn community_segments(
        &self,
        server: &str,
        bvid: &Bvid,
        cid: NonZeroU64,
        refresh: bool,
    ) -> Result<Vec<CommunitySegment>, RequestError> {
        let categories = serde_json::to_string(&Category::ALL).expect("serialize categories");
        let request = self
            .transport
            .get(endpoint(server, "skipSegments")?.as_str())
            .header(header::ACCEPT, "application/json")
            .header("origin", "GiliGili")
            .header("x-ext-version", env!("CARGO_PKG_VERSION"))
            .query("videoID", bvid.as_str())
            .query("cid", cid.to_string())
            .query("categories", categories);
        let response = if refresh {
            request.header("x-skip-cache", "1").call()
        } else {
            request.call()
        };
        let mut response = match response {
            Ok(response) => response,
            Err(HttpError::StatusCode(404)) => return Ok(Vec::new()),
            Err(error) => return Err(request_error(error)),
        };
        let entries: Vec<Value> = response.read_json().map_err(request_error)?;
        decode_segments(entries, cid)
    }

    fn vote_segment(
        &self,
        server: &str,
        user_id: &str,
        uuid: &str,
        vote: Vote,
    ) -> Result<(), RequestError> {
        check_user_id(user_id)?;
        let request = self
            .transport
            .post(endpoint(server, "voteOnSponsorTime")?.as_str())
            .header("origin", "GiliGili")
            .header("x-ext-version", env!("CARGO_PKG_VERSION"))
            .query("UUID", uuid)
            .query("userID", user_id);
        let request = match vote {
            Vote::Up => request.query("type", "1"),
            Vote::Down => request.query("type", "0"),
            Vote::Category(category) => {
                let value = serde_json::to_value(category).expect("serialize category");
                request.query("category", value.as_str().expect("category name"))
            }
        };
        check_write_status(request.call().map_err(request_error)?.status().as_u16())
    }

    fn submit_segments(
        &self,
        server: &str,
        user_id: &str,
        bvid: &Bvid,
        cid: NonZeroU64,
        duration: f64,
        segments: &[SegmentSpec],
    ) -> Result<(), RequestError> {
        check_user_id(user_id)?;
        if !duration.is_finite()
            || duration <= 0.
            || segments.is_empty()
            || segments
                .iter()
                .any(|segment| segment.behavior().times(0.)[1] > duration)
        {
            return Err(RequestError::Unavailable("请检查片段时间。".into()));
        }
        #[derive(Serialize)]
        struct Submission {
            segment: [f64; 2],
            category: Category,
            #[serde(rename = "actionType")]
            action: Action,
        }
        let segments = segments
            .iter()
            .map(|spec| Submission {
                segment: spec.behavior().times(0.),
                category: spec.category(),
                action: spec.behavior().action(),
            })
            .collect::<Vec<_>>();
        let response = self
            .transport
            .post(endpoint(server, "skipSegments")?.as_str())
            .header("origin", "GiliGili")
            .header("x-ext-version", env!("CARGO_PKG_VERSION"))
            .send_json(serde_json::json!({
                "videoID": bvid.as_str(),
                "cid": cid.to_string(),
                "userID": user_id,
                "userAgent": CLIENT,
                "videoDuration": duration,
                "segments": segments,
            }))
            .map_err(request_error)?;
        check_write_status(response.status().as_u16())
    }
}

impl Api {
    pub(super) fn default_community_segments(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
    ) -> Result<Vec<CommunitySegment>, RequestError> {
        self.community_segments(DEFAULT_SERVER, bvid, cid, false)
    }
}

fn check_user_id(user_id: &str) -> Result<(), RequestError> {
    if !valid_user_id(user_id) {
        return Err(RequestError::Unavailable(
            "请在设置中填写有效的私人用户 ID。".into(),
        ));
    }
    Ok(())
}

fn check_write_status(code: u16) -> Result<(), RequestError> {
    if (200..300).contains(&code) {
        return Ok(());
    }
    Err(request_error(HttpError::StatusCode(code)))
}

#[derive(Deserialize)]
struct WireSegment {
    segment: [f64; 2],
    category: Category,
    #[serde(rename = "actionType")]
    action: Action,
    #[serde(rename = "UUID")]
    uuid: Option<String>,
    cid: String,
    description: Option<String>,
}

fn decode_segments(
    entries: Vec<Value>,
    cid: NonZeroU64,
) -> Result<Vec<CommunitySegment>, RequestError> {
    let mut segments: Vec<_> = entries
        .into_iter()
        .filter_map(|entry| {
            if !entry.is_object() {
                return Some(Err(RequestError::Retryable(
                    "空降助手返回的数据格式有误。".into(),
                )));
            }
            let entry: WireSegment = serde_json::from_value(entry).ok()?;
            if entry.cid.parse() != Ok(cid) {
                return None;
            }
            Some(Ok(CommunitySegment {
                spec: SegmentSpec::new(entry.category, entry.action, entry.segment)?,
                uuid: entry.uuid.filter(|id| !id.trim().is_empty()),
                description: entry
                    .description
                    .filter(|description| !description.trim().is_empty()),
            }))
        })
        .collect::<Result<_, _>>()?;
    segments.sort_by(|left, right| {
        left.spec.behavior().times(0.)[0].total_cmp(&right.spec.behavior().times(0.)[0])
    });
    Ok(segments)
}

fn request_error(error: HttpError) -> RequestError {
    RequestError::Retryable(match error {
        HttpError::StatusCode(403) => "空降助手的审核拒绝了本次请求（HTTP 403）。".into(),
        HttpError::StatusCode(409) => "空降助手已收到相同的片段（HTTP 409）。".into(),
        HttpError::StatusCode(429) => "提交过于频繁，请稍后再试（HTTP 429）。".into(),
        HttpError::StatusCode(code) => format!("空降助手返回 HTTP {code}。"),
        HttpError::Timeout => "请求空降助手超时。".into(),
        HttpError::InvalidResponse | HttpError::InvalidJson { .. } => {
            "空降助手返回的数据格式有误。".into()
        }
        _ => "无法完成对空降助手的请求。".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_server_prefix_and_rejects_addresses_with_credentials() {
        assert_eq!(
            endpoint("https://bsbsb.top/test/", "skipSegments")
                .unwrap()
                .as_str(),
            "https://bsbsb.top/test/api/skipSegments"
        );
        assert!(server_url("https://secret@bsbsb.top").is_err());
        assert!(server_url("http://bsbsb.top").is_err());
    }

    #[test]
    fn decodes_valid_records_and_filters_wrong_parts_and_invalid_combinations() {
        let decoded = decode_segments(vec![
            serde_json::json!({"cid":"7","UUID":"one","segment":[2.,4.],"category":"jumpscare","actionType":"mute"}),
            serde_json::json!({"cid":"8","UUID":"two","segment":[6.,8.],"category":"sponsor","actionType":"skip"}),
            serde_json::json!({"cid":"7","UUID":"three","segment":[6.,8.],"category":"jumpscare","actionType":"skip"}),
            serde_json::json!({"cid":"7","segment":[0.,0.],"category":"exclusive_access","actionType":"full"}),
            serde_json::json!({"cid":"7","segment":[5.,5.],"category":"poi_highlight","actionType":"poi"}),
        ], NonZeroU64::new(7).unwrap()).unwrap();
        assert_eq!(
            decoded
                .iter()
                .map(|record| record.spec.behavior().action())
                .collect::<Vec<_>>(),
            [Action::Full, Action::Mute, Action::Poi]
        );
        assert_eq!(decoded[1].uuid.as_deref(), Some("one"));
    }
}
