use std::{collections::HashSet, num::NonZeroU64};

use giligili::bilibili::{
    Api, RequestError,
    accounts::{AccountStore, Buvid, Identity, Purpose, Session},
};
use ureq::http::HeaderValue;

use crate::data_dir;

#[derive(Clone)]
pub(super) struct Reader {
    pub session: Option<Session>,
    pub buvid: Option<Buvid>,
}

impl Reader {
    pub fn selected(purpose: Purpose) -> Result<Self, RequestError> {
        let error = |reason| RequestError::Retryable(format!("无法读取账号。{reason}"));
        let store = AccountStore::open(data_dir().map_err(error)?.join(AccountStore::FILENAME))
            .map_err(|err| error(err.to_string()))?;
        let identity = store
            .selected(purpose)
            .map_err(|err| error(err.to_string()))?;
        let buvid = store
            .buvid(identity)
            .map_err(|err| error(err.to_string()))?;
        let session = match identity {
            Identity::Guest => None,
            Identity::Saved(uid) => Some(
                store
                    .session(uid)
                    .map_err(|err| error(err.to_string()))?
                    .ok_or_else(|| error("所选账号已退出，请重试。".into()))?,
            ),
        };
        Ok(Self { session, buvid })
    }

    pub fn uid(&self) -> Option<NonZeroU64> {
        self.session.as_ref().map(|session| session.account().mid)
    }

    pub fn cookie(&self) -> Option<HeaderValue> {
        match &self.session {
            Some(session) => Some(session.cookie_header(self.buvid.as_ref())),
            None => self.buvid.as_ref().map(|buvid| {
                HeaderValue::from_str(&format!("buvid3={}", buvid.as_str()))
                    .expect("validated buvid")
            }),
        }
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
                RequestError::Unavailable(
                    "请在账号窗口用哔哩哔哩 App 扫码登录，以使用推荐反馈。".into(),
                )
            })
    }

    pub fn blocked_creators(&self, api: &Api) -> Result<HashSet<NonZeroU64>, RequestError> {
        match &self.session {
            Some(session) => api.blocked_creators(&session.cookie_header(self.buvid.as_ref())),
            None => Ok(HashSet::new()),
        }
    }
}

fn login_required() -> RequestError {
    RequestError::Unavailable("请先登录并选择对应账号用途。".into())
}

pub(crate) fn platform_blocks(api: &Api) -> Result<HashSet<NonZeroU64>, RequestError> {
    Reader::selected(Purpose::Main)?.blocked_creators(api)
}
