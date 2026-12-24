//! Main-account selection shared by desktop and mobile video requests.
//! Keep the owning session within the operation that uses its borrowed account.
use std::num::NonZeroU64;
use http::HeaderValue;
use crate::{
    Application, RequestError,
    accounts::{Session, AccountScope, Purpose},
};
use super::VideoAccount;

pub struct VideoIdentity {
    session: Session,
    cookie: HeaderValue,
}

impl VideoIdentity {
    pub fn selected(api: &Application) -> Result<Option<Self>, RequestError> {
        let selection = api
            .read_account(Purpose::Main, AccountScope::SavedOnly)
            .map_err(|error| RequestError::Retryable(format!("无法读取互动账号。{error}")))?;
        let (session, buvid) = selection
            .require_saved("请重新登录互动使用的主账号。")
            .map_err(RequestError::SignIn)?;
        Ok(session.map(|session| Self {
            cookie: session.cookie_header(buvid.as_ref()),
            session,
        }))
    }

    pub fn mid(&self) -> NonZeroU64 {
        self.session.account().mid
    }

    pub fn account(&self) -> VideoAccount<'_> {
        VideoAccount {
            mid: self.mid(),
            cookie: &self.cookie,
            csrf: self.session.csrf(),
            access_key: self.session.access_key(),
        }
    }

    pub fn required(api: &Application) -> Result<Self, RequestError> {
        Self::selected(api)?
            .ok_or_else(|| RequestError::SignIn("请先登录并选择互动使用的主账号。".into()))
    }
}
