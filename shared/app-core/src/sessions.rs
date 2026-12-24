use std::num::NonZeroU64;

use crate::{
    Application, RequestError,
    accounts::{AccountScope, Buvid, Identity, Purpose, Session},
    live_interaction::LiveClient,
    messages::MessagesClient,
    space::{
        SpaceClient,
        account::{OwnSpace, ProfileSummary},
    },
};

pub trait Sessions: Send + Sync {
    fn messages(&self, session: Session, buvid: Option<Buvid>) -> MessagesClient;
    fn space(&self, session: Option<Session>, buvid: Option<Buvid>) -> SpaceClient;
    fn own_space(&self, session: Session, buvid: Option<Buvid>) -> OwnSpace;
    fn live(&self, session: Option<&Session>, buvid: Option<&Buvid>) -> LiveClient;
}

impl Application {
    /// Reject a result if the reader changed while the request was running.
    pub fn verify_reader(&self, purpose: Purpose, expected: Identity) -> Result<(), RequestError> {
        let current = self
            .accounts()
            .and_then(|accounts| accounts.selected(purpose))
            .map_err(|_| RequestError::Retryable("无法读取账号。".into()))?;
        if current != expected {
            return Err(RequestError::Unavailable("阅读账号已变更，请重新打开。".into()));
        }
        Ok(())
    }

    pub fn messages_client(&self) -> Result<MessagesClient, RequestError> {
        self.selected_messages_client()
            .map_err(|error| match error {
                RequestError::SignIn(message) => RequestError::Unavailable(message),
                error => error,
            })?
            .ok_or_else(|| RequestError::Unavailable("请先登录主账号。".into()))
    }

    pub fn selected_messages_client(&self) -> Result<Option<MessagesClient>, RequestError> {
        let accounts = self.accounts().map_err(main_account_error)?;
        let identity = accounts.selected(Purpose::Main).map_err(main_account_error)?;
        let Identity::Saved(owner) = identity else {
            return Ok(None);
        };
        let session = accounts
            .session(owner)
            .map_err(main_account_error)?
            .ok_or_else(|| RequestError::SignIn("请重新登录主账号。".into()))?;
        let buvid = accounts.buvid(identity).map_err(main_account_error)?;
        Ok(Some(self.remote.messages(session, buvid)))
    }

    pub fn space_client(&self) -> Result<SpaceClient, RequestError> {
        let (session, buvid) = self.space_account()?;
        Ok(self.remote.space(session, buvid))
    }

    pub fn own_space_client(&self, owner: NonZeroU64) -> Result<OwnSpace, RequestError> {
        let (session, buvid) = self.space_account()?;
        let session = session
            .filter(|session| session.account().mid == owner)
            .ok_or_else(|| RequestError::Unavailable("请使用当前主账号打开自己的空间。".into()))?;
        Ok(self.remote.own_space(session, buvid))
    }

    pub fn account_summary(&self, uid: NonZeroU64) -> Result<ProfileSummary, RequestError> {
        let account_error = |error| RequestError::Retryable(format!("无法读取已保存账号。{error}"));
        let accounts = self.accounts().map_err(account_error)?;
        let session = accounts
            .session(uid)
            .map_err(account_error)?
            .ok_or_else(|| RequestError::SignIn("请重新登录此账号。".into()))?;
        let buvid = accounts.buvid(Identity::Saved(uid)).map_err(account_error)?;
        self.remote.own_space(session, buvid).summary()
    }

    pub fn live_client(&self, purpose: Purpose) -> Result<LiveClient, RequestError> {
        let (session, buvid) = self.selected_session(purpose)?;
        Ok(self.remote.live(session.as_ref(), buvid.as_ref()))
    }

    fn space_account(&self) -> Result<(Option<Session>, Option<Buvid>), RequestError> {
        self.read_account(Purpose::Main, AccountScope::IncludeGuest)
            .and_then(|selection| selection.require_saved("请重新登录。"))
            .map_err(main_account_error)
    }
}

fn main_account_error(error: String) -> RequestError {
    RequestError::Retryable(format!("无法读取主账号。{error}"))
}
