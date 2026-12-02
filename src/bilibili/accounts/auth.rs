use std::{
    fmt,
    num::NonZeroU64,
    time::{Duration, Instant},
};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::value::RawValue;
use reqwest::{blocking::Response, header::{self, HeaderValue}};
use url::Url;

use crate::bilibili::network::{HttpError, ResponseRead};
use crate::bilibili::{API, Api, Envelope, SITE, https_url, signing::sign_app_query};

use super::{Account, Buvid, Cookies, LoginMethod, Session};

const QR_GENERATE: &str = "https://passport.bilibili.com/x/passport-tv-login/qrcode/auth_code";
const QR_POLL: &str = "https://passport.bilibili.com/x/passport-tv-login/qrcode/poll";
const LOGOUT: &str = "https://passport.bilibili.com/login/exit/v2";
const QR_VALIDITY: Duration = Duration::from_secs(180);

#[derive(Clone)]
pub struct QrChallenge {
    url: Url,
    key: String,
    expires_at: Instant,
}

impl QrChallenge {
    pub fn url(&self) -> &Url {
        &self.url
    }

    pub fn expires_at(&self) -> Instant {
        self.expires_at
    }
}

pub enum QrPoll {
    WaitingForScan,
    WaitingForConfirmation,
    Expired,
    Confirmed(Session),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthError {
    InvalidCookie,
    Expired,
    MissingCsrf,
    AccountChanged,
    Network,
    RiskControl,
    InvalidResponse,
    Http(u16),
    Rejected(i32),
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCookie => f.write_str("Cookie 格式无效或缺少 SESSDATA。"),
            Self::Expired => f.write_str("哔哩哔哩登录会话已失效，请重新登录。"),
            Self::MissingCsrf => {
                f.write_str("平台注销需要 bili_jct，请重新登录或导入完整 Cookie。")
            }
            Self::AccountChanged => f.write_str("哔哩哔哩返回的账号与已保存的账号不一致。"),
            Self::Network => f.write_str("无法连接哔哩哔哩，请稍后重试。"),
            Self::RiskControl => f.write_str("哔哩哔哩限制了请求，请稍后重试。"),
            Self::InvalidResponse => f.write_str("哔哩哔哩返回的数据不完整或格式有误。"),
            Self::Http(status) => write!(f, "哔哩哔哩返回 HTTP {status}。"),
            Self::Rejected(code) => write!(f, "哔哩哔哩拒绝了请求（{code}）。"),
        }
    }
}

impl std::error::Error for AuthError {}

impl Api {
    pub fn begin_qr(&self) -> Result<QrChallenge, AuthError> {
        let started_at = Instant::now();
        let mut response = self.qr_request(
            QR_GENERATE,
            [
                ("local_id", "0"),
                ("platform", "android"),
                ("mobi_app", "android_hd"),
            ],
        )?;
        let qr: QrData = read_data(&mut response)?;
        let url = https_url(&qr.url)
            .filter(|url| url.host_str() == Some("passport.bilibili.com") && url.port().is_none())
            .ok_or(AuthError::InvalidResponse)?;
        if qr.auth_code.trim().is_empty() {
            return Err(AuthError::InvalidResponse);
        }
        Ok(QrChallenge {
            url,
            key: qr.auth_code,
            expires_at: started_at + QR_VALIDITY,
        })
    }

    pub fn poll_qr(&self, challenge: &QrChallenge) -> Result<QrPoll, AuthError> {
        if Instant::now() >= challenge.expires_at {
            return Ok(QrPoll::Expired);
        }
        let mut response = self.qr_request(
            QR_POLL,
            [("auth_code", challenge.key.as_str()), ("local_id", "0")],
        )?;
        let poll: Envelope<Box<RawValue>> = response
            .read_json_limited(256 * 1024)
            .map_err(http_error)?;
        if let Some(status) = qr_pending(poll.code)? {
            return Ok(status);
        }
        let data = poll.data.ok_or(AuthError::InvalidResponse)?;
        let login: AppLogin =
            serde_json::from_str(data.get()).map_err(|_| AuthError::InvalidResponse)?;
        let pairs: Vec<_> = login
            .cookie_info
            .cookies
            .into_iter()
            .map(|cookie| format!("{}={}", cookie.name, cookie.value))
            .collect();
        let cookies = Cookies::from_pairs(pairs.iter().map(String::as_str))
            .ok_or(AuthError::InvalidResponse)?;
        let mut session = self.verify_cookies(cookies, LoginMethod::Qr)?;
        if session.account.mid != login.mid {
            return Err(AuthError::AccountChanged);
        }
        if login.access_token.is_empty()
            || login
                .access_token
                .bytes()
                .any(|byte| !byte.is_ascii_graphic())
        {
            return Err(AuthError::InvalidResponse);
        }
        session.access_key = Some(login.access_token);
        Ok(QrPoll::Confirmed(session))
    }

    pub fn import_cookie(&self, cookie: &str) -> Result<Session, AuthError> {
        let cookies = Cookies::parse(cookie).ok_or(AuthError::InvalidCookie)?;
        self.verify_cookies(cookies, LoginMethod::Cookie)
    }

    pub fn recheck_session(
        &self,
        session: &Session,
        buvid: Option<&Buvid>,
    ) -> Result<Session, AuthError> {
        let account = self.nav(session.cookie_header(buvid), session.account.method)?;
        if account.mid != session.account.mid {
            return Err(AuthError::AccountChanged);
        }
        Ok(Session {
            account,
            cookies: session.cookies.clone(),
            access_key: session.access_key.clone(),
        })
    }

    pub fn logout_session(
        &self,
        session: &Session,
        buvid: Option<&Buvid>,
    ) -> Result<(), AuthError> {
        let csrf = session
            .cookies
            .get("bili_jct")
            .ok_or(AuthError::MissingCsrf)?;
        let mut response = checked_response(
            self.transport
                .post(LOGOUT)
                .header(header::COOKIE, session.cookie_header(buvid))
                .header(header::ORIGIN, SITE.trim_end_matches('/'))
                .header(header::REFERER, SITE)
                .header(header::ACCEPT, "application/json")
                .send_form([("biliCSRF", csrf)]),
        )?;
        read_envelope(&mut response)?;
        Ok(())
    }

    pub fn random_buvid(&self) -> Result<Buvid, AuthError> {
        let mut response = self.auth_get(&format!("{API}/x/frontend/finger/spi"), &[], None)?;
        let data: Fingerprint = read_data(&mut response)?;
        Buvid::parse(&data.b_3).ok_or(AuthError::InvalidResponse)
    }

    fn verify_cookies(&self, cookies: Cookies, method: LoginMethod) -> Result<Session, AuthError> {
        let account = self.nav(cookies.header(None), method)?;
        Ok(Session {
            account,
            cookies,
            access_key: None,
        })
    }

    fn nav(&self, cookie: HeaderValue, method: LoginMethod) -> Result<Account, AuthError> {
        let mut response =
            self.auth_get(&format!("{API}/x/web-interface/nav"), &[], Some(cookie))?;
        let data: Nav = read_data(&mut response)?;
        data.into_account(method)
    }

    fn auth_get(
        &self,
        url: &str,
        query: &[(&str, &str)],
        cookie: Option<HeaderValue>,
    ) -> Result<Response, AuthError> {
        let mut request = self
            .transport
            .get(url)
            .no_redirect()
            .query_pairs(query.iter().copied())
            .header(header::REFERER, SITE)
            .header(header::ACCEPT, "application/json");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        checked_response(request.call())
    }

    fn qr_request<'a>(
        &self,
        url: &str,
        params: impl IntoIterator<Item = (&'static str, &'a str)>,
    ) -> Result<Response, AuthError> {
        let params = sign_app_query(params).map_err(|_| AuthError::InvalidResponse)?;
        checked_response(
            self.transport
                .post(url)
                .query_pairs(params)
                .header(header::ACCEPT, "application/json")
                .send_form([] as [(&str, &str); 0]),
        )
    }
}

#[derive(Deserialize)]
struct QrData {
    url: String,
    auth_code: String,
}

#[derive(Deserialize)]
struct AppLogin {
    mid: NonZeroU64,
    access_token: String,
    cookie_info: AppCookies,
}

#[derive(Deserialize)]
struct AppCookies {
    cookies: Vec<AppCookie>,
}

#[derive(Deserialize)]
struct AppCookie {
    name: String,
    value: String,
}

fn qr_pending(code: i32) -> Result<Option<QrPoll>, AuthError> {
    match code {
        0 => Ok(None),
        86039 => Ok(Some(QrPoll::WaitingForScan)),
        86090 => Ok(Some(QrPoll::WaitingForConfirmation)),
        86038 => Ok(Some(QrPoll::Expired)),
        code => Err(platform_error(code)),
    }
}

#[derive(Deserialize)]
struct Nav {
    #[serde(rename = "isLogin")]
    is_login: bool,
    mid: Option<u64>,
    uname: Option<String>,
}

impl Nav {
    fn into_account(self, method: LoginMethod) -> Result<Account, AuthError> {
        if !self.is_login {
            return Err(AuthError::Expired);
        }
        let mid = self
            .mid
            .and_then(NonZeroU64::new)
            .ok_or(AuthError::InvalidResponse)?;
        let name = self
            .uname
            .filter(|name| !name.trim().is_empty())
            .ok_or(AuthError::InvalidResponse)?;
        Ok(Account { mid, name, method })
    }
}

#[derive(Deserialize)]
struct Fingerprint {
    b_3: String,
}

fn read_data<T: DeserializeOwned>(response: &mut Response) -> Result<T, AuthError> {
    let data = read_envelope(response)?.ok_or(AuthError::InvalidResponse)?;
    serde_json::from_str(data.get()).map_err(|_| AuthError::InvalidResponse)
}

fn read_envelope(response: &mut Response) -> Result<Option<Box<RawValue>>, AuthError> {
    let envelope: Envelope<Box<RawValue>> = response
        .read_json_limited(256 * 1024)
        .map_err(http_error)?;
    if envelope.code != 0 {
        return Err(platform_error(envelope.code));
    }
    Ok(envelope.data)
}

fn checked_response(
    result: Result<Response, HttpError>,
) -> Result<Response, AuthError> {
    let response = result.map_err(http_error)?;
    if !response.status().is_success() {
        return Err(AuthError::Http(response.status().as_u16()));
    }
    Ok(response)
}

fn http_error(error: HttpError) -> AuthError {
    match error {
        HttpError::StatusCode(401) => AuthError::Expired,
        HttpError::StatusCode(412 | 429) => AuthError::RiskControl,
        HttpError::StatusCode(status) => AuthError::Http(status),
        HttpError::InvalidResponse => AuthError::InvalidResponse,
        _ => AuthError::Network,
    }
}

fn platform_error(code: i32) -> AuthError {
    match code {
        -101 | -401 => AuthError::Expired,
        -352 | -412 | -429 | -509 => AuthError::RiskControl,
        _ => AuthError::Rejected(code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_uses_the_app_login_status() {
        assert!(matches!(
            qr_pending(86039),
            Ok(Some(QrPoll::WaitingForScan))
        ));
        assert!(matches!(
            qr_pending(86090),
            Ok(Some(QrPoll::WaitingForConfirmation))
        ));
        assert!(matches!(qr_pending(86038), Ok(Some(QrPoll::Expired))));
        assert!(matches!(qr_pending(0), Ok(None)));
        assert!(matches!(qr_pending(-352), Err(AuthError::RiskControl)));
    }

    #[test]
    fn nav_rejects_signed_out_or_missing_account_data() {
        let signed_out: Nav = serde_json::from_str(r#"{"isLogin":false}"#).unwrap();
        assert_eq!(
            signed_out.into_account(LoginMethod::Cookie),
            Err(AuthError::Expired)
        );

        let malformed: Nav =
            serde_json::from_str(r#"{"isLogin":true,"mid":0,"uname":"name"}"#).unwrap();
        assert_eq!(
            malformed.into_account(LoginMethod::Qr),
            Err(AuthError::InvalidResponse)
        );

        let signed_in: Nav =
            serde_json::from_str(r#"{"isLogin":true,"mid":123,"uname":"name"}"#).unwrap();
        let account = signed_in.into_account(LoginMethod::Qr).unwrap();
        assert_eq!(account.mid.get(), 123);
        assert_eq!(account.name, "name");
        assert_eq!(account.method, LoginMethod::Qr);
    }
}
