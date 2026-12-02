use std::{num::NonZeroU64, time::Duration};

use app_core::live_interaction::{PendingTrace, TraceSession};
use hmac::{Hmac, Mac};
use md5::Md5;
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Sha224, Sha256, Sha384, Sha512};
use ureq::http::{HeaderValue, header};
use uuid::Uuid;

use super::{
    Envelope, Fields, LIVE_API, LiveClient, RequestError, http_error, referer, unix_millis,
};
use crate::bilibili::{USER_AGENT, streams::LiveArea};

const ORIGIN: &str = "https://live-trace.bilibili.com";
const TRACE_E: &str = "/xlive/data-interface/v1/x25Kn/E";
const TRACE_X: &str = "/xlive/data-interface/v1/x25Kn/X";
const LIVE_BUVID: &str = "LIVE_BUVID";

pub(super) struct Trace {
    client: LiveClient,
    room: NonZeroU64,
    anchor: NonZeroU64,
    area: LiveArea,
    buvid: String,
    uuid: String,
    sequence: u64,
}

struct TraceRequest {
    endpoint: &'static str,
    query: Fields,
}

#[derive(Deserialize)]
struct TraceHeartbeat {
    timestamp: u64,
    #[serde(default = "default_interval", rename = "heartbeat_interval")]
    interval: u32,
    secret_key: String,
    secret_rule: Vec<u8>,
}

fn default_interval() -> u32 {
    60
}

impl TraceHeartbeat {
    fn interval(&self) -> Duration {
        Duration::from_secs(self.interval.into())
    }
}

impl LiveClient {
    pub(super) fn begin_trace(
        mut self,
        room: NonZeroU64,
        anchor: NonZeroU64,
        area: LiveArea,
    ) -> Result<Trace, RequestError> {
        self.csrf()?;
        let response = self.api.authenticated_response(
            LIVE_API,
            "/room/v1/Room/get_info",
            &referer(room),
            &[("room_id", &room.to_string())],
            self.cookie.as_ref(),
        )?;
        let current = self
            .cookie
            .as_ref()
            .and_then(|cookie| cookie.to_str().ok())
            .unwrap_or_default();
        let buvid = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|cookie| {
                cookie
                    .to_str()
                    .ok()?
                    .split(';')
                    .next()
                    .and_then(device_cookie)
            })
            .find(|value| valid_device_cookie(value))
            .or_else(|| {
                current
                    .split(';')
                    .find_map(device_cookie)
                    .filter(|value| valid_device_cookie(value))
            })
            .ok_or_else(|| RequestError::Unavailable("平台未签发直播观看凭据 LIVE_BUVID。".into()))?
            .to_owned();
        let cookies = current
            .split(';')
            .map(str::trim)
            .filter(|cookie| !cookie.is_empty() && device_cookie(cookie).is_none())
            .chain(std::iter::once(""))
            .collect::<Vec<_>>()
            .join("; ");
        let mut cookie = HeaderValue::from_str(&format!("{cookies}{LIVE_BUVID}={buvid}"))
            .map_err(|_| RequestError::Unavailable("直播观看凭据格式无效。".into()))?;
        cookie.set_sensitive(true);
        self.cookie = Some(cookie);
        Ok(Trace {
            client: self,
            room,
            anchor,
            area,
            buvid,
            uuid: Uuid::new_v4().to_string(),
            sequence: 0,
        })
    }
}

fn device_cookie(cookie: &str) -> Option<&str> {
    let (name, value) = cookie.trim().split_once('=')?;
    (name == LIVE_BUVID).then_some(value)
}

fn valid_device_cookie(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(
            |byte| matches!(byte, 0x21 | 0x23..=0x2b | 0x2d..=0x3a | 0x3c..=0x5b | 0x5d..=0x7e),
        )
}

impl Trace {
    fn prepare_start(&self) -> Result<TraceRequest, RequestError> {
        let mut fields = self.fields(unix_millis()?)?;
        fields.extend([("is_patch", "0".into()), ("heart_beat", "[]".into())]);
        self.prepare(TRACE_E, fields)
    }

    fn prepare_advance(&self, previous: &TraceHeartbeat) -> Result<TraceRequest, RequestError> {
        let ts = unix_millis()?;
        let signature = self.signature(previous, ts)?;
        let mut fields = self.fields(ts)?;
        fields.extend([
            ("s", signature),
            ("ets", previous.timestamp.to_string()),
            ("benchmark", previous.secret_key.clone()),
            ("time", previous.interval.to_string()),
            ("trackid", "-99998".into()),
        ]);
        self.prepare(TRACE_X, fields)
    }

    fn fields(&self, ts: u128) -> Result<Vec<(&'static str, String)>, RequestError> {
        let LiveArea {
            parent_id: parent,
            id: area,
        } = self.area;
        Ok(vec![
            (
                "id",
                format!("[{parent},{area},{},{}]", self.sequence, self.room),
            ),
            (
                "device",
                serde_json::json!([self.buvid, self.uuid]).to_string(),
            ),
            ("ruid", self.anchor.to_string()),
            ("ts", ts.to_string()),
            ("ua", USER_AGENT.into()),
            ("csrf", self.client.csrf()?.into()),
        ])
    }

    fn prepare(
        &self,
        endpoint: &'static str,
        fields: Vec<(&'static str, String)>,
    ) -> Result<TraceRequest, RequestError> {
        Ok(TraceRequest {
            endpoint,
            query: self.client.signed(fields)?,
        })
    }

    fn submit(&mut self, request: TraceRequest) -> Result<TraceHeartbeat, RequestError> {
        let response = self
            .client
            .post(self.room, ORIGIN, request.endpoint)
            .query_pairs(&request.query)
            .call()
            .map_err(http_error)?;
        let data = Envelope::<TraceHeartbeat>::read(response)?.into_data()?;
        if data.interval == 0
            || data.secret_key.is_empty()
            || data.secret_rule.is_empty()
            || data.secret_rule.iter().any(|rule| *rule > 5)
        {
            return Err(RequestError::Unavailable(
                "平台返回的直播观看凭据无效。".into(),
            ));
        }
        self.sequence += 1;
        Ok(data)
    }

    fn signature(&self, previous: &TraceHeartbeat, ts: u128) -> Result<String, RequestError> {
        #[derive(Serialize)]
        struct Payload<'a> {
            platform: &'a str,
            parent_id: NonZeroU64,
            area_id: NonZeroU64,
            seq_id: u64,
            room_id: NonZeroU64,
            buvid: &'a str,
            uuid: &'a str,
            ets: u64,
            time: u32,
            ts: u128,
        }

        let LiveArea {
            parent_id,
            id: area_id,
        } = self.area;
        let mut data = serde_json::to_string(&Payload {
            platform: "web",
            parent_id,
            area_id,
            seq_id: self.sequence,
            room_id: self.room,
            buvid: &self.buvid,
            uuid: &self.uuid,
            ets: previous.timestamp,
            time: previous.interval,
            ts,
        })
        .map_err(|_| RequestError::Unavailable("无法编码直播观看凭据。".into()))?;
        let key = previous.secret_key.as_bytes();
        for rule in &previous.secret_rule {
            macro_rules! digest {
                ($algorithm:ty) => {{
                    let mut mac = Hmac::<$algorithm>::new_from_slice(key)
                        .map_err(|_| RequestError::Unavailable("直播观看签名密钥无效。".into()))?;
                    mac.update(data.as_bytes());
                    format!("{:x}", mac.finalize().into_bytes())
                }};
            }
            data = match rule {
                0 => digest!(Md5),
                1 => digest!(Sha1),
                2 => digest!(Sha256),
                3 => digest!(Sha224),
                4 => digest!(Sha512),
                5 => digest!(Sha384),
                _ => {
                    return Err(RequestError::Unavailable(
                        "平台返回的直播观看签名规则未知。".into(),
                    ));
                }
            };
        }
        Ok(data)
    }
}

pub(super) struct TraceState {
    trace: Trace,
    heartbeat: Option<TraceHeartbeat>,
}

impl TraceState {
    pub(super) fn new(trace: Trace) -> Self {
        Self {
            trace,
            heartbeat: None,
        }
    }
}

impl TraceSession for TraceState {
    fn prepare(mut self: Box<Self>) -> Result<PendingTrace, RequestError> {
        let request = match &self.heartbeat {
            Some(previous) => self.trace.prepare_advance(previous),
            None => self.trace.prepare_start(),
        }?;
        Ok(Box::new(move || {
            let heartbeat = self.trace.submit(request)?;
            let interval = heartbeat.interval();
            self.heartbeat = Some(heartbeat);
            Ok((self, interval))
        }))
    }
}
