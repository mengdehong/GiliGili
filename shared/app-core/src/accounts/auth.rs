pub mod authorize;
pub mod native;

use std::fmt;

use media_core::time::Instant;

use url::Url;

use super::{Buvid, Session};

#[derive(Clone)]
pub struct QrChallenge {
    url: Url,
    key: String,
    expires_at: Instant,
}

impl QrChallenge {
    pub fn new(url: Url, key: String, expires_at: Instant) -> Self {
        Self { url, key, expires_at }
    }

    pub fn key(&self) -> &str {
        &self.key
    }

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
    InvalidAccount,
    InvalidPassword,
    PasswordTooLong,
    IncorrectCredentials,
    PhoneUnavailable,
    InvalidSmsCode,
    SmsExpired,
    SmsLimit,
    InvalidPhone,
    IncorrectCode,
    Expired,
    MissingCsrf,
    AccountChanged,
    Network(crate::network::NetworkFailure),
    RiskControl,
    InvalidResponse,
    Http(u16),
    Rejected(i32),
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidAccount => f.write_str("请输入有效的邮箱或手机号。"),
            Self::InvalidPassword => f.write_str("请输入密码。"),
            Self::PasswordTooLong => f.write_str("密码超过哔哩哔哩登录接口支持的长度。"),
            Self::IncorrectCredentials => f.write_str("邮箱、手机号或密码有误。"),
            Self::PhoneUnavailable => f.write_str("哔哩哔哩要求验证手机号，但该账号无法接收验证码。"),
            Self::InvalidSmsCode => f.write_str("请输入六位短信验证码。"),
            Self::InvalidPhone => f.write_str("请检查区号和手机号。"),
            Self::SmsLimit => f.write_str("短信请求过于频繁，请稍后重试。"),
            Self::IncorrectCode => f.write_str("短信验证码有误，请重新输入。"),
            Self::SmsExpired => f.write_str("短信验证码已过期，请重新获取。"),
            Self::InvalidCookie => f.write_str("Cookie 格式无效或缺少 SESSDATA。"),
            Self::Expired => f.write_str("哔哩哔哩登录会话已失效，请重新登录。"),
            Self::MissingCsrf => f.write_str("平台注销需要 bili_jct，请重新登录或导入完整 Cookie。"),
            Self::AccountChanged => f.write_str("哔哩哔哩返回的账号与已保存的账号不一致。"),
            Self::Network(failure) => f.write_str(failure.explanation()),
            Self::Http(403) | Self::Rejected(-403) => f.write_str("当前账号没有操作权限。"),
            Self::RiskControl => f.write_str("哔哩哔哩限制了请求，请稍后重试。"),
            Self::InvalidResponse => f.write_str("哔哩哔哩返回的数据不完整或格式有误。"),
            Self::Http(status) => write!(f, "哔哩哔哩返回 HTTP {status}。"),
            Self::Rejected(code) => write!(f, "哔哩哔哩拒绝了请求（{code}）。"),
        }
    }
}

impl std::error::Error for AuthError {}

pub trait Authentication {
    fn native_login(&self) -> Option<&dyn native::NativeLogin> {
        None
    }

    fn device_authorization(&self) -> Option<&dyn authorize::DeviceAuthorization> {
        None
    }

    fn begin_qr(&self) -> Result<QrChallenge, AuthError>;

    fn poll_qr(&self, challenge: &QrChallenge) -> Result<QrPoll, AuthError>;

    fn import_cookie(&self, cookie: &str) -> Result<Session, AuthError>;

    fn recheck_session(&self, session: &Session, buvid: Option<&Buvid>) -> Result<Session, AuthError>;

    fn logout_session(&self, session: &Session, buvid: Option<&Buvid>) -> Result<(), AuthError>;

    fn random_buvid(&self) -> Result<Buvid, AuthError>;
}

#[derive(Default)]
pub enum QrState<T> {
    #[default]
    Idle,
    Loading,
    Ready {
        content: T,
        expires_at: Instant,
        scanned: bool,
    },
    Expired(T),
}

pub enum QrProgress {
    Waiting,
    Expired,
    Confirmed(Session),
    Failed(AuthError),
}

impl<T> QrState<T> {
    pub fn ready(content: T, expires_at: Instant) -> Self {
        Self::Ready { content, expires_at, scanned: false }
    }

    pub fn advance(&mut self, result: Result<QrPoll, AuthError>) -> QrProgress {
        match result {
            Ok(QrPoll::WaitingForScan | QrPoll::WaitingForConfirmation) => {
                if let Self::Ready { scanned, .. } = self {
                    *scanned = matches!(result, Ok(QrPoll::WaitingForConfirmation));
                }
                QrProgress::Waiting
            }
            Ok(QrPoll::Expired) => {
                if let Self::Ready { content, .. } = std::mem::take(self) {
                    *self = Self::Expired(content);
                }
                QrProgress::Expired
            }
            Ok(QrPoll::Confirmed(session)) => {
                *self = Self::Idle;
                QrProgress::Confirmed(session)
            }
            Err(error) => {
                *self = Self::Idle;
                QrProgress::Failed(error)
            }
        }
    }
}
