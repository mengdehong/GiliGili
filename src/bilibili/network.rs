use std::{
    error::Error as _,
    fmt,
    io::{self, Read},
    str::FromStr,
    thread,
    time::{Duration, SystemTime},
};

use reqwest::{
    IntoUrl, Method, Proxy,
    blocking::{Body, Client, RequestBuilder, Response, multipart::Form},
    header::{self, HeaderName, HeaderValue},
    redirect::Policy,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use url::Url;

use super::USER_AGENT;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
pub(super) const BODY_LIMIT: u64 = 10 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct NetworkPrefs {
    pub proxy: Option<ProxyUrl>,
    pub http2: bool,
    pub verify_certificates: bool,
    pub retry_count: u8,
    pub retry_delay_ms: u64,
    pub cache_max_bytes: u64,
}

impl NetworkPrefs {
    pub const MAX_RETRY_COUNT: u8 = 8;
    pub const MAX_RETRY_DELAY_MS: u64 = 1_000;
    pub const MAX_CACHE_BYTES: u64 = 1024 * 1024 * 1024;
}

impl Default for NetworkPrefs {
    fn default() -> Self {
        Self {
            proxy: None,
            http2: false,
            verify_certificates: true,
            retry_count: 2,
            retry_delay_ms: 500,
            cache_max_bytes: 64 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProxyUrl(Url);

impl TryFrom<String> for ProxyUrl {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<ProxyUrl> for String {
    fn from(proxy: ProxyUrl) -> Self {
        proxy.to_string()
    }
}

impl FromStr for ProxyUrl {
    type Err = &'static str;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        const ERROR: &str = "请输入 HTTP 代理地址及端口，例如 http://127.0.0.1:7890。";
        let input = input.trim();
        let address = input.strip_prefix("http://").unwrap_or(input);
        let authority = address.strip_suffix('/').unwrap_or(address);
        let (host, port) = authority.rsplit_once(':').ok_or(ERROR)?;
        if host.is_empty()
            || host.contains(['/', '\\', '?', '#', '@', '%'])
            || host.chars().any(char::is_whitespace)
            || port.parse::<std::num::NonZeroU16>().is_err()
        {
            return Err(ERROR);
        }
        if host.contains(':') && !(host.starts_with('[') && host.ends_with(']')) {
            return Err(ERROR);
        }
        let url = Url::parse(&format!("http://{authority}")).map_err(|_| ERROR)?;
        if url.host().is_none() {
            return Err(ERROR);
        }
        Ok(Self(url))
    }
}

impl fmt::Display for ProxyUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let host = self.0.host().expect("proxy has a host");
        let port = self.0.port_or_known_default().expect("proxy has a port");
        write!(f, "http://{host}:{port}")
    }
}

#[derive(Debug)]
pub(super) enum HttpError {
    StatusCode(u16),
    Timeout,
    InvalidResponse,
    Transport,
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StatusCode(code) => write!(f, "请求返回 HTTP {code}。"),
            Self::Timeout => f.write_str("网络请求超时。"),
            Self::InvalidResponse => f.write_str("返回的数据超过大小限制或格式有误。"),
            Self::Transport => f.write_str("无法完成网络请求。"),
        }
    }
}

impl From<reqwest::Error> for HttpError {
    fn from(error: reqwest::Error) -> Self {
        if let Some(status) = error.status() {
            Self::StatusCode(status.as_u16())
        } else if error.is_timeout() {
            Self::Timeout
        } else {
            Self::Transport
        }
    }
}

impl From<io::Error> for HttpError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::TimedOut
            || error.get_ref().is_some_and(|source| {
                source
                    .downcast_ref::<reqwest::Error>()
                    .is_some_and(reqwest::Error::is_timeout)
            })
        {
            Self::Timeout
        } else {
            Self::InvalidResponse
        }
    }
}

impl From<serde_json::Error> for HttpError {
    fn from(_: serde_json::Error) -> Self {
        Self::InvalidResponse
    }
}

#[derive(Clone)]
pub(super) struct Transport {
    redirect: Client,
    direct: Client,
    grpc: Client,
    retry_count: u8,
    retry_delay: Duration,
}

impl Transport {
    pub(super) fn new(prefs: &NetworkPrefs) -> Result<Self, String> {
        let build = |redirect, http2: bool| {
            let mut builder = Client::builder()
                .tls_backend_native()
                .tls_danger_accept_invalid_certs(!prefs.verify_certificates)
                .tls_danger_accept_invalid_hostnames(!prefs.verify_certificates)
                .user_agent(USER_AGENT)
                .https_only(true)
                .timeout(REQUEST_TIMEOUT)
                .redirect(redirect)
                .referer(false)
                .retry(reqwest::retry::never());
            if !http2 {
                builder = builder.http1_only();
            }
            if let Some(proxy) = &prefs.proxy {
                builder = builder.proxy(
                    Proxy::all(proxy.0.clone()).map_err(|_| "无法设置 HTTP 代理。".to_owned())?,
                );
            }
            builder
                .build()
                .map_err(|_| "无法初始化网络客户端。".to_owned())
        };
        let direct = build(Policy::none(), prefs.http2)?;
        let grpc = if prefs.http2 {
            build(Policy::none(), false)?
        } else {
            direct.clone()
        };
        Ok(Self {
            redirect: build(Policy::limited(10), prefs.http2)?,
            direct,
            grpc,
            retry_count: prefs.retry_count.min(NetworkPrefs::MAX_RETRY_COUNT),
            retry_delay: Duration::from_millis(
                prefs.retry_delay_ms.min(NetworkPrefs::MAX_RETRY_DELAY_MS),
            ),
        })
    }

    pub(super) fn get(&self, url: impl IntoUrl) -> Request<'_> {
        self.request(Method::GET, url, Route::FollowRedirects)
    }

    pub(super) fn post(&self, url: impl IntoUrl) -> Request<'_> {
        self.request(Method::POST, url, Route::Direct)
    }

    pub(super) fn grpc_post(&self, url: impl IntoUrl) -> Request<'_> {
        self.request(Method::POST, url, Route::Grpc)
            .header(header::CONTENT_TYPE, "application/grpc")
    }

    fn request(&self, method: Method, url: impl IntoUrl, route: Route) -> Request<'_> {
        let retry = matches!(method, Method::GET | Method::HEAD);
        Request {
            transport: self,
            builder: self.direct.request(method, url).timeout(REQUEST_TIMEOUT),
            route,
            retry,
        }
    }
}

enum Route {
    FollowRedirects,
    Direct,
    Grpc,
}

pub(super) struct Request<'a> {
    transport: &'a Transport,
    builder: RequestBuilder,
    route: Route,
    retry: bool,
}

impl Request<'_> {
    pub(super) fn no_redirect(mut self) -> Self {
        if matches!(self.route, Route::FollowRedirects) {
            self.route = Route::Direct;
        }
        self
    }

    pub(super) fn no_retry(mut self) -> Self {
        self.retry = false;
        self
    }

    pub(super) fn timeout(mut self, timeout: Duration) -> Self {
        self.builder = self.builder.timeout(timeout);
        self
    }

    pub(super) fn header<K, V>(mut self, name: K, value: V) -> Self
    where
        HeaderName: TryFrom<K>,
        <HeaderName as TryFrom<K>>::Error: Into<ureq::http::Error>,
        HeaderValue: TryFrom<V>,
        <HeaderValue as TryFrom<V>>::Error: Into<ureq::http::Error>,
    {
        self.builder = self.builder.header(name, value);
        self
    }

    pub(super) fn query(self, name: impl AsRef<str>, value: impl AsRef<str>) -> Self {
        self.query_pairs([(name, value)])
    }

    pub(super) fn query_pairs<K: AsRef<str>, V: AsRef<str>>(
        mut self,
        pairs: impl IntoIterator<Item = (K, V)>,
    ) -> Self {
        let pairs: Vec<_> = pairs.into_iter().collect();
        let pairs: Vec<_> = pairs
            .iter()
            .map(|(key, value)| (key.as_ref(), value.as_ref()))
            .collect();
        self.builder = self.builder.query(&pairs);
        self
    }

    pub(super) fn send(mut self, body: impl Into<Body>) -> Result<Response, HttpError> {
        self.builder = self.builder.body(body);
        self.call()
    }

    pub(super) fn send_multipart(mut self, form: Form) -> Result<Response, HttpError> {
        self.builder = self.builder.multipart(form);
        self.call()
    }

    pub(super) fn send_json(mut self, value: impl Serialize) -> Result<Response, HttpError> {
        self.builder = self.builder.json(&value);
        self.call()
    }

    pub(super) fn send_form(
        self,
        fields: impl IntoIterator<Item = (impl AsRef<str>, impl AsRef<str>)>,
    ) -> Result<Response, HttpError> {
        let body: String = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish();
        self.header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .send(body)
    }

    pub(super) fn call(self) -> Result<Response, HttpError> {
        let request = self.builder.build()?;
        let headers = request.headers();
        let carries_credentials = headers.contains_key(header::COOKIE)
            || headers.contains_key(header::AUTHORIZATION)
            || headers.contains_key(header::PROXY_AUTHORIZATION)
            || !request.url().username().is_empty()
            || request.url().password().is_some();
        let client = match self.route {
            Route::FollowRedirects if !carries_credentials => &self.transport.redirect,
            Route::FollowRedirects | Route::Direct => &self.transport.direct,
            Route::Grpc => &self.transport.grpc,
        };
        let attempts = if self.retry {
            self.transport.retry_count
        } else {
            0
        };
        for attempt in 1..=attempts {
            let Some(next) = request.try_clone() else {
                break;
            };
            let delay = match client.execute(next) {
                Ok(response) if retry_status(response.status().as_u16()) => {
                    let delay = retry_after(&response);
                    if delay > REQUEST_TIMEOUT {
                        return check_status(response);
                    }
                    delay
                }
                Err(error) if retry_error(&error) => Duration::ZERO,
                result => return check_status(result?),
            };
            thread::sleep(delay.max(self.transport.retry_delay * u32::from(attempt)));
        }
        check_status(client.execute(request)?)
    }
}

fn check_status(response: Response) -> Result<Response, HttpError> {
    let status = response.status();
    if status.is_client_error() || status.is_server_error() {
        Err(HttpError::StatusCode(status.as_u16()))
    } else {
        Ok(response)
    }
}

fn retry_status(code: u16) -> bool {
    matches!(code, 408 | 429 | 500 | 502 | 503 | 504)
}

fn retry_after(response: &Response) -> Duration {
    let Some(value) = response
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
    else {
        return Duration::ZERO;
    };
    if let Ok(seconds) = value.parse::<u64>() {
        return Duration::from_secs(seconds);
    }
    httpdate::parse_http_date(value)
        .ok()
        .and_then(|date| date.duration_since(SystemTime::now()).ok())
        .unwrap_or_default()
}

fn retry_error(error: &reqwest::Error) -> bool {
    if error.is_timeout() {
        return true;
    }
    let mut source = error.source();
    while let Some(error) = source {
        if let Some(io) = error.downcast_ref::<io::Error>()
            && matches!(
                io.kind(),
                io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::BrokenPipe
            )
        {
            return true;
        }
        if let Some(hyper) = error.downcast_ref::<hyper::Error>()
            && hyper.is_incomplete_message()
        {
            return true;
        }
        source = error.source();
    }
    false
}

pub(super) trait ResponseRead {
    fn read_bytes(&mut self, limit: u64) -> Result<Vec<u8>, HttpError>;
    fn read_text(&mut self, limit: u64) -> Result<String, HttpError>;
    fn read_json_limited<T: DeserializeOwned>(&mut self, limit: u64) -> Result<T, HttpError>;
    fn read_json<T: DeserializeOwned>(&mut self) -> Result<T, HttpError> {
        self.read_json_limited(BODY_LIMIT)
    }
}

impl ResponseRead for Response {
    fn read_bytes(&mut self, limit: u64) -> Result<Vec<u8>, HttpError> {
        if self.content_length().is_some_and(|length| length > limit) {
            return Err(HttpError::InvalidResponse);
        }
        let mut bytes = Vec::new();
        self.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(HttpError::InvalidResponse);
        }
        Ok(bytes)
    }

    fn read_text(&mut self, limit: u64) -> Result<String, HttpError> {
        String::from_utf8(self.read_bytes(limit)?).map_err(|_| HttpError::InvalidResponse)
    }

    fn read_json_limited<T: DeserializeOwned>(&mut self, limit: u64) -> Result<T, HttpError> {
        Ok(serde_json::from_slice(&self.read_bytes(limit)?)?)
    }
}

pub(super) fn public_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
}
