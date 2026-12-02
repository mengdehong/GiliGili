pub(crate) use app_core::network::*;
use std::{
    collections::HashMap,
    error::Error as _,
    fmt,
    io::{self, Read},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant, SystemTime},
};

use reqwest::{
    IntoUrl, Method, Proxy,
    blocking::{Body, Client, RequestBuilder, Response, multipart::Form},
    header::{self, HeaderName, HeaderValue},
    redirect::Policy,
};

use serde::{Serialize, de::DeserializeOwned};

use url::Url;

use super::USER_AGENT;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
const DEFAULT_COOLDOWN: Duration = Duration::from_secs(30);

pub(super) const BODY_LIMIT: u64 = 10 * 1024 * 1024;

#[derive(Clone, Debug)]
pub(super) enum HttpError {
    StatusCode(u16),
    RateLimited(Duration),
    Timeout,
    InvalidResponse,
    InvalidJson {
        category: serde_json::error::Category,
        line: usize,
        column: usize,
    },
    Transport,
}

impl HttpError {
    pub(super) fn diagnostic(&self) -> String {
        match self {
            Self::InvalidJson {
                category,
                line,
                column,
            } => {
                format!("JSON {category:?} at line {line}, column {column}")
            }
            _ => format!("{self:?}"),
        }
    }
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StatusCode(code) => write!(f, "请求返回 HTTP {code}。"),
            Self::RateLimited(delay) => {
                let seconds = delay
                    .as_secs()
                    .saturating_add(u64::from(delay.subsec_nanos() > 0));
                write!(f, "哔哩哔哩限制了访问频率，请在 {seconds} 秒后重试。")
            }
            Self::Timeout => f.write_str("网络请求超时。"),
            Self::InvalidResponse | Self::InvalidJson { .. } => {
                f.write_str("返回的数据超过大小限制或格式有误。")
            }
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
    fn from(error: serde_json::Error) -> Self {
        Self::InvalidJson {
            category: error.classify(),
            line: error.line(),
            column: error.column(),
        }
    }
}

#[derive(Clone)]
pub(super) struct Transport {
    redirect: Client,
    direct: Client,
    verified: Client,
    grpc: Client,
    retry_count: u8,
    retry_delay: Duration,
    cooldowns: Arc<Mutex<Cooldowns>>,
}

type Cooldowns = HashMap<String, HashMap<String, Instant>>;

impl Transport {
    pub(super) fn new(prefs: &NetworkPrefs) -> Result<Self, String> {
        let build = |redirect, http2: bool, verify_certificates: bool| {
            let mut builder = Client::builder()
                .tls_backend_native()
                .tls_danger_accept_invalid_certs(!verify_certificates)
                .tls_danger_accept_invalid_hostnames(!verify_certificates)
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
                    Proxy::all(proxy.as_url().clone())
                        .map_err(|_| "无法设置 HTTP 代理。".to_owned())?,
                );
            }
            builder
                .build()
                .map_err(|_| "无法初始化网络客户端。".to_owned())
        };
        let direct = build(Policy::none(), prefs.http2, prefs.verify_certificates)?;
        let verified = if prefs.verify_certificates {
            direct.clone()
        } else {
            build(Policy::none(), prefs.http2, true)?
        };
        let grpc = if prefs.http2 {
            build(Policy::none(), false, prefs.verify_certificates)?
        } else {
            direct.clone()
        };
        Ok(Self {
            redirect: build(Policy::limited(10), prefs.http2, prefs.verify_certificates)?,
            direct,
            verified,
            grpc,
            retry_count: prefs.retry_count.min(NetworkPrefs::MAX_RETRY_COUNT),
            retry_delay: Duration::from_millis(
                prefs.retry_delay_ms.min(NetworkPrefs::MAX_RETRY_DELAY_MS),
            ),
            cooldowns: Arc::default(),
        })
    }

    pub(super) fn check_cooldown(&self, url: &Url) -> Result<(), HttpError> {
        if let Some(host) = bilibili_host(url)
            && let Some(expires) = self
                .cooldowns
                .lock()
                .unwrap()
                .get(host)
                .and_then(|paths| paths.get(url.path()))
            && let Some(remaining) = expires.checked_duration_since(Instant::now())
            && !remaining.is_zero()
        {
            return Err(HttpError::RateLimited(remaining));
        }
        Ok(())
    }

    pub(super) fn observe_api_code(&self, url: &Url, code: i32) {
        if api_rate_limited(code) {
            self.cool_down(url, DEFAULT_COOLDOWN);
        }
    }

    fn cool_down(&self, url: &Url, delay: Duration) {
        let Some(host) = bilibili_host(url) else {
            return;
        };
        let now = Instant::now();
        let expires = now.checked_add(delay).unwrap_or(now + DEFAULT_COOLDOWN);
        let mut cooldowns = self.cooldowns.lock().unwrap();
        cooldowns.retain(|_, paths| {
            paths.retain(|_, expires| *expires > now);
            !paths.is_empty()
        });
        let entry = cooldowns
            .entry(host.to_owned())
            .or_default()
            .entry(url.path().to_owned())
            .or_insert(expires);
        *entry = (*entry).max(expires);
    }

    fn check_status(&self, response: Response) -> Result<Response, HttpError> {
        let status = response.status();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS
            && bilibili_host(response.url()).is_some()
        {
            let delay = retry_after(&response).unwrap_or(DEFAULT_COOLDOWN);
            self.cool_down(response.url(), delay);
            Err(HttpError::RateLimited(delay))
        } else if status.is_client_error() || status.is_server_error() {
            Err(HttpError::StatusCode(status.as_u16()))
        } else {
            Ok(response)
        }
    }

    pub(super) fn get(&self, url: impl IntoUrl) -> Request<'_> {
        self.request(Method::GET, url, Route::FollowRedirects)
    }

    pub(super) fn post(&self, url: impl IntoUrl) -> Request<'_> {
        self.request(Method::POST, url, Route::Direct)
    }

    pub(super) fn verified_get(&self, url: impl IntoUrl) -> Request<'_> {
        self.request(Method::GET, url, Route::Verified)
    }

    pub(super) fn verified_post(&self, url: impl IntoUrl) -> Request<'_> {
        self.request(Method::POST, url, Route::Verified)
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
    Verified,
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
            Route::Verified => &self.transport.verified,
            Route::Grpc => &self.transport.grpc,
        };
        let attempts = if self.retry {
            self.transport.retry_count
        } else {
            0
        };
        for attempt in 1..=attempts {
            self.transport.check_cooldown(request.url())?;
            let Some(next) = request.try_clone() else {
                break;
            };
            let delay = match client.execute(next) {
                Ok(response)
                    if retry_status(response.status().as_u16())
                        || (response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS
                            && bilibili_host(response.url()).is_none()) =>
                {
                    let delay = retry_after(&response).unwrap_or_default();
                    if delay > REQUEST_TIMEOUT {
                        return self.transport.check_status(response);
                    }
                    delay
                }
                Err(error) if retry_error(&error) => Duration::ZERO,
                result => return self.transport.check_status(result?),
            };
            thread::sleep(delay.max(self.transport.retry_delay * u32::from(attempt)));
        }
        self.transport.check_cooldown(request.url())?;
        self.transport.check_status(client.execute(request)?)
    }
}

fn bilibili_host(url: &Url) -> Option<&str> {
    url.host_str()
        .filter(|host| *host == "bilibili.com" || host.ends_with(".bilibili.com"))
}

pub(super) fn api_rate_limited(code: i32) -> bool {
    matches!(code, -352 | -412 | -429 | -509)
}

fn retry_status(code: u16) -> bool {
    matches!(code, 408 | 500 | 502 | 503 | 504)
}

fn retry_after(response: &Response) -> Option<Duration> {
    let value = response
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())?;
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    httpdate::parse_http_date(value)
        .ok()
        .map(|date| date.duration_since(SystemTime::now()).unwrap_or_default())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooldown_covers_other_queries_to_the_same_endpoint() {
        let transport = Transport::new(&NetworkPrefs::default()).unwrap();
        let first = Url::parse("https://api.bilibili.com/x/feed?number=1").unwrap();
        let second = Url::parse("https://api.bilibili.com/x/feed?number=2").unwrap();
        let other_path = Url::parse("https://api.bilibili.com/x/other").unwrap();
        let other_host = Url::parse("https://app.bilibili.com/x/feed").unwrap();
        transport.observe_api_code(&first, -352);

        assert!(matches!(
            transport.clone().check_cooldown(&second),
            Err(HttpError::RateLimited(_))
        ));
        assert!(transport.check_cooldown(&other_path).is_ok());
        assert!(transport.check_cooldown(&other_host).is_ok());

        transport.cool_down(&other_path, Duration::ZERO);
        assert!(transport.check_cooldown(&other_path).is_ok());
    }
}
