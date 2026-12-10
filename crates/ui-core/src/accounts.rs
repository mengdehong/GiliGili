use std::num::NonZeroU64;

use app_core::{
    Application, RequestError,
    accounts::{Accounts, Identity, Purpose, Session},
    video::VideoAccount,
};
use gpui_kit::{App, Global};
use http::HeaderValue;

#[derive(Clone, Copy, Default)]
pub struct AccountChanges {
    purposes: [u64; Purpose::ALL.len()],
    profiles: u64,
}

impl Global for AccountChanges {}

struct AccountChangeHandler(fn(&mut App));

impl Global for AccountChangeHandler {}

impl AccountChanges {
    pub fn on_publish(handler: fn(&mut App), cx: &mut App) {
        cx.set_global(AccountChangeHandler(handler));
    }

    pub fn profile_revision(cx: &App) -> u64 {
        cx.try_global::<Self>().map_or(0, |changes| changes.profiles)
    }

    pub fn revision(cx: &App, purpose: Purpose) -> u64 {
        let changes = cx.try_global::<Self>().copied().unwrap_or_default();
        Purpose::ALL
            .into_iter()
            .zip(changes.purposes)
            .find_map(|(item, revision)| (item == purpose).then_some(revision))
            .expect("all account purposes have a revision")
    }

    pub fn notify(cx: &mut App, purpose: Option<Purpose>) {
        Self::publish(cx, true, |item| purpose.is_none_or(|purpose| purpose == item));
    }

    pub fn switch(
        store: &dyn Accounts,
        purpose: Option<Purpose>,
        identity: Identity,
        cx: &mut App,
    ) -> Result<(), String> {
        let changed = store.select_identity(purpose, identity)?;
        Self::publish(cx, false, |purpose| changed.contains(&purpose));
        Ok(())
    }

    fn publish(cx: &mut App, refresh_profiles: bool, changed: impl Fn(Purpose) -> bool) {
        let mut changes = cx.try_global::<Self>().copied().unwrap_or_default();
        let mut any_changed = false;
        for (revision, item) in changes.purposes.iter_mut().zip(Purpose::ALL) {
            if changed(item) {
                *revision = revision.wrapping_add(1);
                any_changed = true;
            }
        }
        if any_changed {
            if refresh_profiles {
                changes.profiles = changes.profiles.wrapping_add(1);
            }
            cx.set_global(changes);
            if let Some(handler) = cx.try_global::<AccountChangeHandler>().map(|handler| handler.0) {
                handler(cx);
            }
        }
    }
}

pub struct VideoIdentity {
    session: Session,
    cookie: HeaderValue,
}

impl VideoIdentity {
    pub fn selected(api: &Application) -> Result<Option<Self>, RequestError> {
        let selection = api
            .read_account(Purpose::Main, app_core::accounts::AccountScope::SavedOnly)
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

pub fn numeric_uid(term: &str) -> Option<NonZeroU64> {
    if term.bytes().all(|byte| byte.is_ascii_digit()) {
        term.parse().ok()
    } else {
        None
    }
}
