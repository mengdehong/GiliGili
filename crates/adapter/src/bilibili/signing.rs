use std::{
    collections::BTreeMap,
    time::{SystemTime, UNIX_EPOCH},
};

use md5::{Digest, Md5};
use serde::Deserialize;
use ureq::http::{HeaderValue, header};
use url::{Url, form_urlencoded};

use crate::bilibili::network::ResponseRead;
use super::{API, Api, Envelope, RequestError, SITE, api_error, http_error};

impl Api {
    pub(super) fn sign_wbi_query(
        &self,
        params: impl IntoIterator<Item = (&'static str, String)>,
        cookie: Option<&HeaderValue>,
    ) -> Result<BTreeMap<&'static str, String>, RequestError> {
        let mut nav = self
            .transport
            .get(format!("{API}/x/web-interface/nav"))
            .no_redirect()
            .header(header::REFERER, SITE)
            .header(header::ACCEPT, "application/json");
        if let Some(cookie) = cookie {
            nav = nav.header(header::COOKIE, cookie);
        }
        let response: Envelope<Nav> = nav
            .call()
            .map_err(http_error)?
            .read_json()
            .map_err(http_error)?;
        if !matches!(response.code, 0 | -101) {
            return Err(api_error(response.code, response.message));
        }
        let images = response
            .data
            .ok_or_else(missing_keys)?
            .wbi_img
            .ok_or_else(missing_keys)?;
        let mut keys = String::with_capacity(64);
        for image in [images.img_url, images.sub_url] {
            let url = Url::parse(&image).map_err(|_| missing_keys())?;
            let key = url
                .path_segments()
                .and_then(|mut segments| segments.next_back())
                .and_then(|name| name.strip_suffix(".png"))
                .filter(|key| key.len() == 32 && key.bytes().all(|byte| byte.is_ascii_hexdigit()))
                .ok_or_else(missing_keys)?;
            keys.push_str(key);
        }
        Ok(signed_query(params, keys.as_bytes(), unix_time()?))
    }
}

#[derive(Deserialize)]
struct Nav {
    wbi_img: Option<Images>,
}

#[derive(Deserialize)]
struct Images {
    img_url: String,
    sub_url: String,
}

fn missing_keys() -> RequestError {
    RequestError::Retryable("哔哩哔哩未返回请求签名所需的数据。".into())
}

fn signed_query(
    params: impl IntoIterator<Item = (&'static str, String)>,
    keys: &[u8],
    now: u64,
) -> BTreeMap<&'static str, String> {
    const ORDER: [usize; 32] = [
        46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35, 27, 43, 5, 49, 33, 9, 42, 19,
        29, 28, 14, 39, 12, 38, 41, 13,
    ];
    let mut params: BTreeMap<_, _> = params.into_iter().collect();
    params.insert("wts", now.to_string());
    let mut encoder = form_urlencoded::Serializer::new(String::new());
    for (name, value) in &params {
        let filtered = value.replace(['!', '\'', '(', ')', '*'], "");
        encoder.append_pair(name, &filtered);
    }
    let query = encoder.finish().replace('+', "%20").replace("%7E", "~");
    let mix = ORDER.map(|index| keys[index]);
    let mut digest = Md5::new_with_prefix(query);
    digest.update(mix);
    params.insert("w_rid", format!("{:x}", digest.finalize()));
    params
}

pub(super) fn sign_app_query<'a, S: Into<String>>(
    params: impl IntoIterator<Item = (&'a str, S)>,
) -> Result<BTreeMap<&'a str, String>, RequestError> {
    const KEY: &str = "dfca71928277209b";
    const SECRET: &str = "b5475a8825547a4fc26c7d518eaaa02e";
    let mut params: BTreeMap<_, _> = params
        .into_iter()
        .map(|(key, value)| (key, value.into()))
        .collect();
    params.remove("sign");
    params.insert("appkey", KEY.into());
    params.insert("ts", unix_time()?.to_string());
    let query = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(&params)
        .finish()
        .replace('+', "%20")
        .replace("%21", "!")
        .replace("%27", "'")
        .replace("%28", "(")
        .replace("%29", ")")
        .replace("%7E", "~");
    params.insert("sign", format!("{:x}", Md5::digest(query + SECRET)));
    Ok(params)
}

fn unix_time() -> Result<u64, RequestError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| time.as_secs())
        .map_err(|_| RequestError::Retryable("系统时间无效，无法签名请求。".into()))
}
