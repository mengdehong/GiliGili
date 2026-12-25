pub mod notifications;

use std::{
    fmt,
    num::NonZeroU64,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use app_core::accounts::auth::native::{Attempt, CaptchaProof, SmsCode, Step, Ticket};
use app_core::{
    Application,
    accounts::{
        Account, Identity, LoginRequest, Purpose, QrChallenge, QrPoll, Session, auth::AuthError,
    },
};
use ui_model::qr;

pub enum LoginAction {
    Start(Attempt, Option<CaptchaProof>),
    Verify(Ticket, SmsCode),
}

pub fn authenticate(app: &Application, action: LoginAction) -> Result<Step, AccountError> {
    let login = app
        .authentication()
        .native_login()
        .ok_or(AccountError::State)?;
    match action {
        LoginAction::Start(attempt, proof) => login.start(attempt, proof),
        LoginAction::Verify(ticket, code) => login.verify(&ticket, &code).map(Step::SignedIn),
    }
    .map_err(AccountError::Authentication)
}

pub struct AccountSnapshot {
    pub accounts: Vec<Account>,
    pub selected: [(Purpose, Identity); 4],
}

pub fn snapshot(app: &Application) -> Result<AccountSnapshot, AccountError> {
    let store = app.accounts().map_err(|_| AccountError::Storage)?;
    let accounts = store.accounts().map_err(|_| AccountError::Storage)?;
    let mut selected = Purpose::ALL.map(|purpose| (purpose, Identity::Guest));
    for (purpose, identity) in &mut selected {
        *identity = store
            .selected(*purpose)
            .map_err(|_| AccountError::Storage)?;
    }
    Ok(AccountSnapshot { accounts, selected })
}

pub fn select(
    app: &Application,
    purpose: Option<Purpose>,
    identity: Identity,
) -> Result<Vec<Purpose>, AccountError> {
    let changed = app
        .accounts()
        .map_err(|_| AccountError::Storage)?
        .select_identity(purpose, identity)
        .map_err(|_| AccountError::Storage)?;
    if changed.contains(&Purpose::History) {
        crate::history::invalidate();
    }
    if changed.contains(&Purpose::Recommendations) {
        crate::snapshots::invalidate();
    }
    Ok(changed)
}

pub fn forget_local(app: &Application, mid: NonZeroU64) -> Result<(), AccountError> {
    app.forget_account(mid).map_err(|_| AccountError::Storage)?;
    crate::history::invalidate();
    crate::snapshots::invalidate();
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountError {
    Cancelled,
    Busy,
    Expired,
    Authentication(AuthError),
    Storage,
    Image,
    State,
}

impl fmt::Display for AccountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("登录已取消。"),
            Self::Busy => f.write_str("正在等待登录结果。"),
            Self::Expired => f.write_str("二维码已过期，请重新生成。"),
            Self::Authentication(error) => error.fmt(f),
            Self::Storage => f.write_str("无法更新本机账号，请重试。"),
            Self::Image => f.write_str("无法生成登录二维码，请重试。"),
            Self::State => f.write_str("登录状态已失效，请重新开始。"),
        }
    }
}

impl std::error::Error for AccountError {}

pub struct QrImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub expires_at: Instant,
}

pub enum QrStatus {
    WaitingForScan,
    WaitingForConfirmation,
    Expired,
    Confirmed,
}

#[derive(Clone, Default)]
pub struct QrLogin {
    flow: Arc<Mutex<Flow>>,
}

pub struct QrForeground {
    login: QrLogin,
}

impl Drop for QrForeground {
    fn drop(&mut self) {
        self.login.cancel();
    }
}

#[derive(Default)]
struct Flow {
    generation: u64,
    active: Option<Pending>,
    closed: bool,
}

struct Pending {
    request: LoginRequest,
    challenge: QrChallenge,
    next_poll: Instant,
    polling: bool,
    confirmed: Option<Session>,
}

impl QrLogin {
    pub fn foreground(&self) -> QrForeground {
        QrForeground {
            login: self.clone(),
        }
    }

    fn state(&self) -> Result<MutexGuard<'_, Flow>, AccountError> {
        self.flow.lock().map_err(|_| AccountError::State)
    }

    pub fn cancel(&self) {
        if let Ok(mut state) = self.flow.lock() {
            state.generation = state.generation.wrapping_add(1);
            state.active = None;
            state.closed = true;
        }
    }

    pub fn begin(&self, app: &Application, request: LoginRequest) -> Result<QrImage, AccountError> {
        let generation = {
            let mut state = self.state()?;
            if state.closed {
                return Err(AccountError::Cancelled);
            }
            state.generation = state.generation.wrapping_add(1);
            state.active = None;
            state.generation
        };
        app.accounts()
            .map_err(|_| AccountError::Storage)?
            .preview_login(request)
            .map_err(|_| AccountError::Storage)?;
        let challenge = app
            .authentication()
            .begin_qr()
            .map_err(AccountError::Authentication)?;
        let image = qr_image(challenge.url().as_str(), challenge.expires_at())?;
        let mut state = self.state()?;
        if state.generation != generation {
            return Err(AccountError::Cancelled);
        }
        if Instant::now() >= challenge.expires_at() {
            return Err(AccountError::Expired);
        }
        state.active = Some(Pending {
            request,
            challenge,
            next_poll: Instant::now(),
            polling: false,
            confirmed: None,
        });
        Ok(image)
    }

    pub fn poll(&self, app: &Application) -> Result<QrStatus, AccountError> {
        let (generation, challenge) = {
            let mut state = self.state()?;
            let generation = state.generation;
            let pending = state.active.as_mut().ok_or(AccountError::Cancelled)?;
            let now = Instant::now();
            if now >= pending.challenge.expires_at() {
                state.active = None;
                return Ok(QrStatus::Expired);
            }
            if pending.confirmed.is_some() {
                return Ok(QrStatus::Confirmed);
            }
            if pending.polling || now < pending.next_poll {
                return Err(AccountError::Busy);
            }
            pending.polling = true;
            pending.next_poll = now + Duration::from_secs(2);
            (generation, pending.challenge.clone())
        };
        let response = app.authentication().poll_qr(&challenge);
        let mut state = self.state()?;
        if state.generation != generation {
            return Err(AccountError::Cancelled);
        }
        let Some(pending) = state.active.as_mut() else {
            return Err(AccountError::Cancelled);
        };
        pending.polling = false;
        if Instant::now() >= pending.challenge.expires_at() {
            state.active = None;
            return Ok(QrStatus::Expired);
        }
        match response {
            Ok(QrPoll::WaitingForScan) => Ok(QrStatus::WaitingForScan),
            Ok(QrPoll::WaitingForConfirmation) => Ok(QrStatus::WaitingForConfirmation),
            Ok(QrPoll::Expired) => {
                state.active = None;
                Ok(QrStatus::Expired)
            }
            Err(error) => {
                state.active = None;
                Err(AccountError::Authentication(error))
            }
            Ok(QrPoll::Confirmed(session)) => {
                pending.confirmed = Some(session);
                Ok(QrStatus::Confirmed)
            }
        }
    }

    pub fn finish(&self, app: &Application) -> Result<Account, AccountError> {
        let (request, session) = {
            let mut state = self.state()?;
            let pending = state.active.as_mut().ok_or(AccountError::Cancelled)?;
            if Instant::now() >= pending.challenge.expires_at() {
                state.active = None;
                return Err(AccountError::Expired);
            }
            let session = pending.confirmed.take().ok_or(AccountError::State)?;
            let request = pending.request;
            state.active = None;
            (request, session)
        };
        save_login(app, request, session)
    }
}

pub fn save_login(
    app: &Application,
    request: LoginRequest,
    session: Session,
) -> Result<Account, AccountError> {
    let account = session.account().clone();
    app.accounts()
        .map_err(|_| AccountError::Storage)?
        .login(request, &session)
        .map_err(|_| AccountError::Storage)?;
    crate::history::invalidate();
    crate::snapshots::invalidate();
    Ok(account)
}

fn qr_image(content: &str, expires_at: Instant) -> Result<QrImage, AccountError> {
    let code = qr::render(content, qr::Size::Large).ok_or(AccountError::Image)?;
    Ok(QrImage {
        width: code.side,
        height: code.side,
        rgba: code.rgba,
        expires_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_invalidates_every_clone() -> Result<(), AccountError> {
        let flow = QrLogin::default();
        let clone = flow.clone();
        let generation = flow.state()?.generation;
        clone.cancel();
        assert_ne!(flow.state()?.generation, generation);
        assert!(flow.state()?.active.is_none());
        Ok(())
    }

    #[test]
    fn closing_foreground_invalidates_in_flight_results() -> Result<(), AccountError> {
        let flow = QrLogin::default();
        let generation = flow.state()?.generation;
        let foreground = flow.foreground();
        drop(foreground);
        assert_ne!(flow.state()?.generation, generation);
        Ok(())
    }
}
