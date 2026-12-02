pub mod mask;

use std::{
    num::{NonZeroU32, NonZeroU64},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use prost::Message;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use reqwest::{StatusCode, blocking::Response, header::{self, HeaderValue}};

use crate::bilibili::network::{HttpError, ResponseRead};
use super::{
    API, Api, Envelope, RequestError, SITE,
    accounts::{Buvid, Session},
    api_error, http_error,
    links::Bvid,
};

const MAX_RGB: u32 = 0xff_ffff;
const VIP_COLOR: i32 = 60001;
const ACTION_SOURCE: [(&str, &str); 5] = [
    ("polaris_app_id", "100"),
    ("polaris_platform", "5"),
    ("spmid", "333.788.0.0"),
    ("from_spmid", "333.788.0.0"),
    (
        "statistics",
        r#"{"appId":100,"platform":5,"abtest":"","version":""}"#,
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Index {
    pub segments: u64,
    pub closed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub closed: bool,
    pub comments: Vec<Danmaku>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Danmaku {
    pub id: NonZeroU64,
    pub position: Duration,
    pub mode: Mode,
    pub font_size: Option<NonZeroU32>,
    pub color: u32,
    pub colorful: bool,
    pub likes: u64,
    pub user_hash: String,
    pub text: String,
    pub weight: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Scroll,
    Bottom,
    Top,
    Reverse,
    Advanced,
    Other(i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendMode {
    Scroll,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendSize {
    Small,
    Standard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendColor {
    Rgb(u32),
    Vip,
}

#[derive(Debug, Clone)]
pub struct Draft {
    pub position: Duration,
    pub text: String,
    pub mode: SendMode,
    pub size: SendSize,
    pub color: SendColor,
}

pub enum Action {
    Like(bool),
    Report { reason: i32, detail: String },
    Recall,
}

#[derive(PartialEq, Eq)]
pub enum ActionResult {
    Applied,
    AlreadyApplied,
}

impl Api {
    pub fn danmaku_index(
        &self,
        bvid: &Bvid,
        aid: NonZeroU64,
        cid: NonZeroU64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Index, RequestError> {
        let mut response = self.danmaku_get(
            "/x/v2/dm/web/view",
            bvid,
            &[
                ("type", "1"),
                ("oid", &cid.to_string()),
                ("pid", &aid.to_string()),
            ],
            cookie,
        )?;
        decode_index(&danmaku_bytes(&mut response)?).map_err(|_| invalid_data())
    }

    pub fn danmaku_segment(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        index: u64,
        cookie: Option<&HeaderValue>,
    ) -> Result<Option<Segment>, RequestError> {
        let mut response = self.danmaku_get(
            "/x/v2/dm/web/seg.so",
            bvid,
            &[
                ("type", "1"),
                ("oid", &cid.to_string()),
                ("segment_index", &index.to_string()),
            ],
            cookie,
        )?;
        if response.status() == StatusCode::NOT_MODIFIED {
            return Ok(None);
        }
        decode_segment(&danmaku_bytes(&mut response)?)
            .map(Some)
            .map_err(|_| invalid_data())
    }

    pub fn send_danmaku(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        draft: &Draft,
        session: &Session,
        buvid: Option<&Buvid>,
    ) -> Result<NonZeroU64, RequestError> {
        if draft.text.trim().is_empty() {
            return Err(RequestError::Unavailable("请输入弹幕内容。".into()));
        }
        let progress = i32::try_from(draft.position.as_millis())
            .map_err(|_| RequestError::Unavailable("弹幕发送时间超出范围。".into()))?;
        let mode = match draft.mode {
            SendMode::Scroll => "1",
            SendMode::Top => "5",
            SendMode::Bottom => "4",
        };
        let size = match draft.size {
            SendSize::Small => "18",
            SendSize::Standard => "25",
        };
        let color = match draft.color {
            SendColor::Rgb(color) if color <= MAX_RGB => color,
            SendColor::Rgb(_) => return Err(RequestError::Unavailable("弹幕颜色无效。".into())),
            SendColor::Vip => MAX_RGB,
        };
        let rnd = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| RequestError::Retryable("系统时间无效，无法发送弹幕。".into()))?
            .as_micros();
        let mut fields = vec![
            ("type", "1".into()),
            ("oid", cid.to_string()),
            ("bvid", bvid.as_str().into()),
            ("progress", progress.to_string()),
            ("msg", draft.text.clone()),
            ("mode", mode.into()),
            ("fontsize", size.into()),
            ("color", color.to_string()),
            ("rnd", rnd.to_string()),
        ];
        if draft.color == SendColor::Vip {
            fields.push(("colorful", VIP_COLOR.to_string()));
        }
        let response: Envelope<Sent> =
            self.danmaku_post("/x/v2/dm/post", bvid, fields, session, buvid)?;
        required_data(response)?.dmid.ok_or_else(invalid_data)
    }

    pub fn danmaku_action(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        id: NonZeroU64,
        action: Action,
        session: &Session,
        buvid: Option<&Buvid>,
    ) -> Result<ActionResult, RequestError> {
        let mut fields = vec![("dmid", id.to_string())];
        let endpoint = match &action {
            Action::Like(liked) => {
                fields.extend([
                    ("op", if *liked { "1" } else { "2" }.into()),
                    ("oid", cid.to_string()),
                    ("platform", "web_player".into()),
                ]);
                "/x/v2/dm/thumbup/add"
            }
            Action::Report { reason, detail } => {
                if *reason == 11 && detail.trim().is_empty() {
                    return Err(RequestError::Unavailable("请填写举报详情。".into()));
                }
                fields.extend([
                    ("cid", cid.to_string()),
                    ("originCid", cid.to_string()),
                    ("reason", reason.to_string()),
                    ("block", "false".into()),
                ]);
                if !detail.trim().is_empty() {
                    fields.push(("content", detail.clone()));
                }
                "/x/dm/report/add"
            }
            Action::Recall => {
                fields.extend([("cid", cid.to_string()), ("type", "1".into())]);
                "/x/dm/recall"
            }
        };
        if !matches!(action, Action::Recall) {
            fields.extend(ACTION_SOURCE.map(|(name, value)| (name, value.into())));
        }
        let response: Envelope<Value> =
            self.danmaku_post(endpoint, bvid, fields, session, buvid)?;
        match (action, response.code) {
            (Action::Like(true), 65006) | (Action::Like(false), 65004) => {
                Ok(ActionResult::AlreadyApplied)
            }
            (Action::Report { .. }, 0) => {
                report_result(response.data).map(|()| ActionResult::Applied)
            }
            (_, 0) => Ok(ActionResult::Applied),
            (_, code) => Err(api_error(code, response.message)),
        }
    }

    pub fn danmaku_vip(
        &self,
        session: &Session,
        buvid: Option<&Buvid>,
    ) -> Result<bool, RequestError> {
        let response: Envelope<Vip> = self
            .transport
            .get(format!("{API}/x/web-interface/nav"))
            .no_redirect()
            .header(header::COOKIE, session.cookie_header(buvid))
            .header(header::REFERER, SITE)
            .header(header::ACCEPT, "application/json")
            .call()
            .map_err(http_error)?
            .read_json()
            .map_err(http_error)?;
        let vip = required_data(response)?;
        if !vip.is_login {
            return Err(api_error(-101, None));
        }
        vip.vip_status
            .map(|status| status == 1)
            .ok_or_else(invalid_data)
    }

    fn danmaku_get(
        &self,
        endpoint: &str,
        bvid: &Bvid,
        query: &[(&str, &str)],
        cookie: Option<&HeaderValue>,
    ) -> Result<Response, RequestError> {
        let mut request = self
            .transport
            .get(format!("{API}{endpoint}"))
            .no_redirect()
            .query_pairs(query.iter().copied())
            .header(header::REFERER, format!("{SITE}video/{bvid}/"));
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        request.call().map_err(http_error)
    }

    fn danmaku_post<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        bvid: &Bvid,
        mut fields: Vec<(&str, String)>,
        session: &Session,
        buvid: Option<&Buvid>,
    ) -> Result<Envelope<T>, RequestError> {
        let csrf = session.csrf().ok_or_else(|| {
            RequestError::Unavailable("当前登录缺少 CSRF 凭据，请重新登录。".into())
        })?;
        fields.push(("csrf", csrf.into()));
        let mut response = self
            .transport
            .post(format!("{API}{endpoint}"))
            .header(header::COOKIE, session.cookie_header(buvid))
            .header(header::ORIGIN, SITE.trim_end_matches('/'))
            .header(header::REFERER, format!("{SITE}video/{bvid}/"))
            .header(header::ACCEPT, "application/json")
            .send_form(fields)
            .map_err(http_error)?;
        response.read_json().map_err(http_error)
    }
}

#[derive(Deserialize)]
struct Sent {
    dmid: Option<NonZeroU64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Vip {
    is_login: bool,
    vip_status: Option<u8>,
}

fn danmaku_bytes(response: &mut Response) -> Result<Vec<u8>, RequestError> {
    if !response.status().is_success() {
        return Err(http_error(HttpError::StatusCode(
            response.status().as_u16(),
        )));
    }
    if response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|content_type| content_type.starts_with("application/json"))
    {
        let data: Envelope<Value> = response.read_json().map_err(http_error)?;
        return Err(if data.code == 0 {
            invalid_data()
        } else {
            api_error(data.code, data.message)
        });
    }
    response
        .read_bytes(4 * 1024 * 1024)
        .map_err(http_error)
}

fn required_data<T>(response: Envelope<T>) -> Result<T, RequestError> {
    if response.code != 0 {
        return Err(api_error(response.code, response.message));
    }
    response.data.ok_or_else(invalid_data)
}

fn invalid_data() -> RequestError {
    RequestError::Retryable("哔哩哔哩返回的数据不完整或格式有误。".into())
}

fn report_result(data: Option<Value>) -> Result<(), RequestError> {
    match data.and_then(|data| data["block"].as_i64()) {
        None | Some(0) => Ok(()),
        Some(-1) => Err(RequestError::Unavailable("请先激活账号。".into())),
        Some(-2) => Err(RequestError::Unavailable("哔哩哔哩拒绝了举报请求。".into())),
        Some(-3) => Err(RequestError::Unavailable("当前账号已被禁言。".into())),
        Some(-4) => Err(RequestError::Retryable(
            "举报操作过于频繁，请稍后重试。".into(),
        )),
        Some(-5) => Err(RequestError::Unavailable("已经举报过这条弹幕。".into())),
        Some(code) => Err(RequestError::Retryable(format!("举报失败（{code}）。"))),
    }
}

pub fn decode_index(bytes: &[u8]) -> Result<Index, prost::DecodeError> {
    let index = WireIndex::decode(bytes)?;
    Ok(Index {
        segments: index
            .config
            .and_then(|config| u64::try_from(config.segments).ok())
            .unwrap_or_default(),
        closed: index.state == 1,
    })
}

pub fn decode_segment(bytes: &[u8]) -> Result<Segment, prost::DecodeError> {
    let segment = WireSegment::decode(bytes)?;
    let mut comments: Vec<_> = segment
        .comments
        .into_iter()
        .filter_map(WireDanmaku::into_comment)
        .collect();
    comments.sort_by_key(|comment| comment.position);

    Ok(Segment {
        closed: segment.state == 1,
        comments,
    })
}

pub fn segment_index(position: Duration) -> u64 {
    position.as_secs() / (6 * 60) + 1
}

#[derive(Message)]
struct WireIndex {
    #[prost(int32, tag = "1")]
    state: i32,
    #[prost(message, optional, tag = "4")]
    config: Option<WireIndexConfig>,
}

#[derive(Message)]
struct WireIndexConfig {
    #[prost(int64, tag = "2")]
    segments: i64,
}

#[derive(Message)]
struct WireSegment {
    #[prost(message, repeated, tag = "1")]
    comments: Vec<WireDanmaku>,
    #[prost(int32, tag = "2")]
    state: i32,
}

#[derive(Message)]
struct WireDanmaku {
    #[prost(int64, tag = "1")]
    id: i64,
    #[prost(int32, tag = "2")]
    progress: i32,
    #[prost(int32, tag = "3")]
    mode: i32,
    #[prost(int32, tag = "4")]
    font_size: i32,
    #[prost(uint32, optional, tag = "5")]
    color: Option<u32>,
    #[prost(string, tag = "6")]
    user_hash: String,
    #[prost(string, tag = "7")]
    text: String,
    #[prost(int32, tag = "9")]
    weight: i32,
    #[prost(string, tag = "12")]
    id_str: String,
    #[prost(int64, tag = "15")]
    likes: i64,
    #[prost(int32, tag = "24")]
    colorful: i32,
}

impl WireDanmaku {
    fn into_comment(self) -> Option<Danmaku> {
        let id = u64::try_from(self.id)
            .ok()
            .and_then(NonZeroU64::new)
            .or_else(|| self.id_str.parse().ok())?;
        let position = Duration::from_millis(u64::try_from(self.progress).ok()?);
        let color = self.color.unwrap_or(MAX_RGB);
        if color > MAX_RGB || self.text.trim().is_empty() {
            return None;
        }

        Some(Danmaku {
            id,
            position,
            mode: match self.mode {
                1..=3 => Mode::Scroll,
                4 => Mode::Bottom,
                5 => Mode::Top,
                6 => Mode::Reverse,
                7 => Mode::Advanced,
                mode => Mode::Other(mode),
            },
            font_size: u32::try_from(self.font_size).ok().and_then(NonZeroU32::new),
            color,
            colorful: self.colorful == VIP_COLOR,
            likes: u64::try_from(self.likes).unwrap_or_default(),
            user_hash: self.user_hash,
            text: self.text,
            weight: self.weight,
        })
    }
}
