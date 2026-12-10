use std::{
    collections::{BTreeMap, HashSet},
    num::NonZeroU64,
};

use app_core::{
    Application, RequestError,
    accounts::{Buvid, Purpose, Session},
};
use gpui_kit::App;
use http::HeaderValue;

use crate::services::LocalHistory;

#[derive(Clone)]
pub struct Reader {
    pub session: Option<Session>,
    pub buvid: Option<Buvid>,
}

impl Reader {
    pub fn selected(api: &Application, purpose: Purpose) -> Result<Self, RequestError> {
        let (session, buvid) = api
            .read_account(purpose, app_core::accounts::AccountScope::IncludeGuest)
            .and_then(|account| account.require_saved("所选账号已退出，请重试。"))
            .map_err(|reason| RequestError::Retryable(format!("无法读取账号。{reason}")))?;
        Ok(Self { session, buvid })
    }

    pub fn uid(&self) -> Option<NonZeroU64> {
        self.session.as_ref().map(|session| session.account().mid)
    }

    pub fn cookie(&self) -> Option<HeaderValue> {
        app_core::accounts::account_cookie(self.session.as_ref(), self.buvid.as_ref())
    }

    pub fn write_credentials(&self) -> Result<(HeaderValue, &str), RequestError> {
        let session = self.session.as_ref().ok_or_else(login_required)?;
        let csrf = session.csrf().ok_or_else(|| {
            RequestError::Unavailable("请重新登录或导入包含 bili_jct 的 Cookie。".into())
        })?;
        Ok((session.cookie_header(self.buvid.as_ref()), csrf))
    }

    pub fn access_key(&self) -> Result<&str, RequestError> {
        self.session
            .as_ref()
            .ok_or_else(login_required)?
            .access_key()
            .ok_or_else(|| {
                RequestError::Unavailable("请在账号窗口用哔哩哔哩 App 扫码登录，以使用推荐反馈。".into())
            })
    }

    pub fn blocked_creators(&self, api: &Application) -> Result<HashSet<NonZeroU64>, RequestError> {
        match &self.session {
            Some(session) => api
                .feed_actions()
                .blocked_creators(&session.cookie_header(self.buvid.as_ref())),
            None => Ok(HashSet::new()),
        }
    }
}

fn login_required() -> RequestError {
    RequestError::Unavailable("请先登录并选择对应账号用途。".into())
}

pub fn platform_blocks(api: &Application) -> Result<HashSet<NonZeroU64>, RequestError> {
    Reader::selected(api, Purpose::Main)?.blocked_creators(api)
}

pub fn local_blocks(cx: &App) -> Result<BTreeMap<NonZeroU64, String>, RequestError> {
    let blocked = cx
        .global::<LocalHistory>()
        .store()
        .and_then(|store| store.blocked_authors().map_err(|error| error.to_string()))
        .map_err(RequestError::Retryable)?;
    Ok(blocked.into_iter().map(|entry| (entry.uid, entry.label())).collect())
}
