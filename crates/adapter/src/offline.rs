use std::time::Duration;

use app_core::offline::{MediaContent, MediaResponse, MediaTransport};
use ureq::{
    Agent,
    http::{HeaderValue, StatusCode, header},
    tls::{RootCerts, TlsConfig, TlsProvider},
};

use crate::bilibili::USER_AGENT;

pub(crate) struct Transport {
    agent: Agent,
}

impl Transport {
    pub(crate) fn new() -> Self {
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
        Self { agent }
    }
}

impl MediaTransport for Transport {
    fn request(
        &self,
        url: &str,
        referer: &str,
        start: u64,
        end: Option<u64>,
    ) -> Result<MediaResponse, String> {
        let range = match end {
            Some(end) => format!("bytes={start}-{end}"),
            None => format!("bytes={start}-"),
        };
        let response = self
            .agent
            .get(url)
            .header(header::RANGE, range)
            .header(header::REFERER, referer)
            .header(header::ACCEPT_ENCODING, "identity")
            .call()
            .map_err(|error| format!("媒体请求失败。{error}"))?;
        let headers = response.headers();
        if headers
            .get(header::CONTENT_ENCODING)
            .is_some_and(|value| value != "identity")
        {
            return Err("服务器返回了压缩的媒体响应。".into());
        }
        let content = match response.status() {
            StatusCode::PARTIAL_CONTENT => headers
                .get(header::CONTENT_RANGE)
                .and_then(parse_range)
                .ok_or_else(|| "媒体响应缺少有效的数据范围。".to_owned())?,
            StatusCode::OK => MediaContent::Full(
                headers
                    .get(header::CONTENT_LENGTH)
                    .and_then(|value| value.to_str().ok()?.parse().ok()),
            ),
            status => return Err(format!("无法下载媒体（HTTP {status}）。")),
        };
        let etag = headers
            .get(header::ETAG)
            .and_then(|value| value.to_str().ok())
            .filter(|value| value.starts_with('"') && value.ends_with('"'))
            .map(str::to_owned);
        Ok(MediaResponse {
            content,
            etag,
            body: Box::new(response.into_body().into_reader()),
        })
    }
}

fn parse_range(value: &HeaderValue) -> Option<MediaContent> {
    let (range, total) = value
        .to_str()
        .ok()?
        .strip_prefix("bytes ")?
        .split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let (start, end, total) = (start.parse().ok()?, end.parse().ok()?, total.parse().ok()?);
    (start <= end && end < total).then_some(MediaContent::Partial { start, end, total })
}
