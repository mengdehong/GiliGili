use std::{collections::HashSet, num::NonZeroU64};
use http::HeaderValue;

use crate::{
    Application, RequestError,
    history::BlockedCreators,
    links::Bvid,
    accounts::{Buvid, Purpose, Session},
};
use super::{
    Card, Page, PageRequest, RankCategory, Source,
    preferences::{Filters, Scope},
};

#[derive(Clone)]
pub struct Reader {
    pub session: Option<Session>,
    pub buvid: Option<Buvid>,
}

impl Reader {
    pub fn selected(api: &Application, purpose: Purpose) -> Result<Self, RequestError> {
        let (session, buvid) = api
            .read_account(purpose, crate::accounts::AccountScope::IncludeGuest)
            .and_then(|account| account.require_saved("所选账号已退出，请重试。"))
            .map_err(|reason| RequestError::Retryable(format!("无法读取账号。{reason}")))?;
        Ok(Self { session, buvid })
    }

    pub fn uid(&self) -> Option<NonZeroU64> {
        self.session.as_ref().map(|session| session.account().mid)
    }

    pub fn cookie(&self) -> Option<HeaderValue> {
        crate::accounts::account_cookie(self.session.as_ref(), self.buvid.as_ref())
    }

    /// The recommendation reader supplies content. As on the home page, the
    /// online block list belongs to the main account, even with a separate
    /// recommendation account. Local blocks also apply to followed creators.
    pub fn related(
        &self,
        api: &Application,
        bvid: &Bvid,
        filters: &Filters,
        local: &BlockedCreators,
    ) -> Result<Vec<Card>, RequestError> {
        let platform = Self::selected(api, Purpose::Main)?.blocked_creators(api)?;
        let mut cards = api.feeds().related_cards(bvid, self.cookie().as_ref())?;
        cards.retain(|card| filters.visible(card, Scope::Related, local, &platform));
        Ok(cards)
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Listing {
    Recommended(Source),
    Popular,
    Ranking(RankCategory),
    Weekly { number: u32, uid: Option<NonZeroU64> },
    Classics,
}

impl Listing {
    pub fn scope(self) -> Scope {
        match self {
            Self::Recommended(source) => Scope::Recommendation(source),
            _ => Scope::Browse,
        }
    }

    pub fn fetch(
        self,
        api: &Application,
        operation: PageRequest,
        reader: &Reader,
    ) -> Result<Page, RequestError> {
        let cookie = reader.cookie();
        let cookie = cookie.as_ref();
        let unpaged = |cards| Page { cards, next: None };
        let page = match operation {
            PageRequest::More(page) => page,
            _ => 1,
        };
        match self {
            Self::Recommended(source) => api.feeds().recommendations(
                source,
                operation,
                cookie,
                reader.session.as_ref().and_then(|session| session.access_key()),
                reader.buvid.as_ref(),
            ),
            Self::Popular => api.feeds().popular_page(page, cookie),
            Self::Ranking(category) => api.feeds().ranking_cards(category, cookie).map(unpaged),
            Self::Weekly { number, uid } => {
                if reader.uid() != uid {
                    return Err(RequestError::Retryable("推荐账号已切换，请重新加载。".into()));
                }
                api.feeds().weekly(number, cookie).map(unpaged)
            }
            Self::Classics => api.feeds().classics(page, cookie),
        }
    }
}
