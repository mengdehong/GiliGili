use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};
use url::Url;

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

impl ProxyUrl {
    pub fn as_url(&self) -> &Url {
        &self.0
    }
}
