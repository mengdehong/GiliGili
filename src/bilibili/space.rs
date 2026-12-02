pub mod account;
pub mod content;
pub mod relations;

use std::num::NonZeroU64;

use serde::de::DeserializeOwned;
use ureq::http::{HeaderValue, header};

use crate::bilibili::network::ResponseRead;
use super::{
    API, Api, Envelope, RequestError, SITE,
    accounts::{AccountStore, Buvid, Identity, Purpose, Session},
    api_error, http_error,
    links::VideoId,
    signing::sign_app_query,
};

const SPACE: &str = "https://space.bilibili.com";
const APP_USER_AGENT: &str = "Mozilla/5.0 BiliDroid/8.43.0 (bbcallen@gmail.com) os/android model/android mobi_app/android build/8430300 channel/master innerVer/8430300 osVer/15 network/2";

#[derive(Clone)]
pub struct SpaceClient {
    api: Api,
    session: Option<Session>,
    cookie: Option<HeaderValue>,
    buvid: Option<Buvid>,
}

impl SpaceClient {
    pub fn new(api: Api, store: &AccountStore) -> Result<Self, RequestError> {
        let error = |reason| RequestError::Retryable(format!("无法读取主账号。{reason}"));
        let identity = store
            .selected(Purpose::Main)
            .map_err(|reason| error(reason.to_string()))?;
        let buvid = store
            .buvid(identity)
            .map_err(|reason| error(reason.to_string()))?;
        let session = match identity {
            Identity::Guest => None,
            Identity::Saved(uid) => Some(
                store
                    .session(uid)
                    .map_err(|reason| error(reason.to_string()))?
                    .ok_or_else(|| error("请重新登录。".into()))?,
            ),
        };
        let cookie = if let Some(session) = &session {
            Some(session.cookie_header(buvid.as_ref()))
        } else {
            buvid.as_ref().map(|id| {
                HeaderValue::from_str(&format!("buvid3={}", id.as_str())).expect("valid buvid")
            })
        };
        Ok(Self {
            api,
            session,
            cookie,
            buvid,
        })
    }

    pub fn uid(&self) -> Option<NonZeroU64> {
        self.session.as_ref().map(|session| session.account().mid)
    }

    pub fn add_watch_later(&self, video: &VideoId) -> Result<(), RequestError> {
        let csrf = self.csrf()?;
        let cookie = self.cookie.as_ref().expect("signed-in space clients have a cookie");
        self.api.watch_later(cookie, csrf, video)
    }

    fn auth(&self) -> Result<&Session, RequestError> {
        self.session
            .as_ref()
            .ok_or_else(|| RequestError::Unavailable("请先登录主账号。".into()))
    }

    fn csrf(&self) -> Result<&str, RequestError> {
        self.auth()?
            .csrf()
            .ok_or_else(|| RequestError::Unavailable("当前登录缺少操作凭据，请重新登录。".into()))
    }

    fn get<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        query: &[(&str, &str)],
    ) -> Result<T, RequestError> {
        self.get_for(endpoint, SPACE, query)
    }

    fn get_for<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        referer: &str,
        query: &[(&str, &str)],
    ) -> Result<T, RequestError> {
        let response = self.get_response(endpoint, referer, query, false)?;
        response_data(response)
    }

    fn get_app<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        query: &[(&str, &str)],
    ) -> Result<T, RequestError> {
        let response = self.get_response(endpoint, SITE, query, true)?;
        response_data(response)
    }

    fn get_response<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        referer: &str,
        query: &[(&str, &str)],
        app: bool,
    ) -> Result<T, RequestError> {
        let app_host = endpoint.starts_with("https://app.bilibili.com/");
        let mut request = self
            .api
            .transport
            .get(endpoint_url(endpoint))
            .no_redirect()
            .header(header::REFERER, referer)
            .header(header::ACCEPT, "application/json");
        request = if app_host {
            let access = self.session.as_ref().and_then(Session::access_key);
            let params = sign_app_query(
                query
                    .iter()
                    .copied()
                    .chain(access.map(|key| ("access_key", key))),
            )?;
            request.query_pairs(params)
        } else {
            request.query_pairs(query.iter().copied())
        };
        if app {
            request = request
                .header("bili-http-engine", "cronet")
                .header("env", "prod")
                .header("app-key", "android64")
                .header("x-bili-aurora-zone", "sh001")
                .header(header::USER_AGENT, APP_USER_AGENT);
        } else if referer.starts_with(SPACE) {
            request = request.header(header::ORIGIN, SPACE);
        }
        if !app_host && let Some(cookie) = &self.cookie {
            request = request.header(header::COOKIE, cookie);
        }
        request
            .call()
            .map_err(http_error)?
            .read_json()
            .map_err(http_error)
    }

    fn get_wbi<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        referer: &str,
        query: impl IntoIterator<Item = (&'static str, String)>,
    ) -> Result<T, RequestError> {
        let query = self.api.sign_wbi_query(query, self.cookie.as_ref())?;
        let query: Vec<_> = query
            .iter()
            .map(|(&name, value)| (name, value.as_str()))
            .collect();
        self.get_for(endpoint, referer, &query)
    }
}

fn endpoint_url(endpoint: &str) -> String {
    if endpoint.starts_with('/') {
        format!("{API}{endpoint}")
    } else {
        endpoint.into()
    }
}

fn checked<T>(response: Envelope<T>) -> Result<Option<T>, RequestError> {
    if response.code == 0 {
        Ok(response.data)
    } else {
        Err(api_error(response.code, response.message))
    }
}

fn response_data<T>(response: Envelope<T>) -> Result<T, RequestError> {
    checked(response)?.ok_or_else(|| RequestError::Retryable("哔哩哔哩未返回所需的数据。".into()))
}
