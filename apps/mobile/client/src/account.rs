pub mod notifications;

use std::{
    fmt,
    num::NonZeroU64,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use app_core::accounts::auth::{
    authorize::{DeviceAuthError, DeviceLoginConfirmation, DeviceLoginScene, DeviceLoginTarget},
    native::{Attempt, CaptchaProof, SmsCode, Step, Ticket},
};
use app_core::{
    Application,
    accounts::{
        Account, Identity, LoginRequest, Purpose, QrChallenge, QrPoll, Session, auth::AuthError,
    },
};
use ui_model::qr;

pub use app_core::accounts::auth::authorize::{
    DeviceAuthError as AuthorizeError, DeviceLoginConfirmation as AuthorizeDecision,
    DeviceLoginScene as AuthorizeScene, DeviceLoginTarget as AuthorizeTarget,
    LoginEnvironmentOption as AuthorizeEnvironment,
};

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

pub fn cached_avatar(app: &Application, mid: NonZeroU64) -> Option<String> {
    use app_core::snapshots::{account_profile, mine_profile};

    let store = app.snapshots();
    account_profile(mid)
        .read(store)
        .into_value()
        .and_then(|profile| profile.avatar)
        .or_else(|| {
            mine_profile(mid)
                .read(store)
                .into_value()
                .filter(|profile| profile.uid == mid)
                .and_then(|profile| profile.avatar)
        })
}

pub fn refresh_avatar(
    app: &Application,
    mid: NonZeroU64,
) -> Result<Option<String>, app_core::RequestError> {
    let store = app.snapshots();
    let revision = store.revision();
    let summary = app.account_summary(mid)?;
    app_core::snapshots::account_profile(mid).write_at(store, revision, &summary);
    Ok(summary.avatar)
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

pub fn parse_device_login(raw: &str) -> Result<DeviceLoginTarget, DeviceAuthError> {
    DeviceLoginTarget::parse(raw).ok_or(DeviceAuthError::InvalidQr)
}

pub fn decode_qr_image_bytes(bytes: &[u8]) -> Option<String> {
    qr::decode_image_bytes(bytes)
}

pub fn inspect_device_login(
    app: &Application,
    mid: NonZeroU64,
    target: &DeviceLoginTarget,
) -> Result<DeviceLoginScene, DeviceAuthError> {
    let (session, buvid) = saved_session(app, mid)?;
    let auth = app
        .authentication()
        .device_authorization()
        .ok_or(AuthError::InvalidResponse)?;
    auth.inspect_device_login(target, &session, buvid.as_ref())
}

pub fn confirm_device_login(
    app: &Application,
    mid: NonZeroU64,
    target: &DeviceLoginTarget,
    decision: &DeviceLoginConfirmation,
) -> Result<(), DeviceAuthError> {
    let (session, buvid) = saved_session(app, mid)?;
    let auth = app
        .authentication()
        .device_authorization()
        .ok_or(AuthError::InvalidResponse)?;
    auth.confirm_device_login(target, decision, &session, buvid.as_ref())
}

pub fn cancel_device_login(
    app: &Application,
    mid: NonZeroU64,
    target: &DeviceLoginTarget,
) -> Result<(), DeviceAuthError> {
    let (session, buvid) = saved_session(app, mid)?;
    let auth = app
        .authentication()
        .device_authorization()
        .ok_or(AuthError::InvalidResponse)?;
    auth.cancel_device_login(target, &session, buvid.as_ref())
}

fn saved_session(
    app: &Application,
    mid: NonZeroU64,
) -> Result<(Session, Option<app_core::accounts::Buvid>), DeviceAuthError> {
    let store = app.accounts().map_err(|_| AuthError::Expired)?;
    let session = store
        .session(mid)
        .map_err(|_| AuthError::Expired)?
        .ok_or(AuthError::Expired)?;
    let buvid = store
        .buvid(Identity::Saved(mid))
        .map_err(|_| AuthError::Expired)?;
    Ok((session, buvid))
}

pub fn recheck_session(app: &Application, mid: NonZeroU64) -> Result<Account, AccountError> {
    let store = app.accounts().map_err(|_| AccountError::Storage)?;
    let session = store
        .session(mid)
        .map_err(|_| AccountError::Storage)?
        .ok_or(AccountError::State)?;
    let buvid = store
        .buvid(Identity::Saved(mid))
        .map_err(|_| AccountError::Storage)?;
    let checked = app
        .authentication()
        .recheck_session(&session, buvid.as_ref())
        .map_err(AccountError::Authentication)?;
    Ok(checked.account().clone())
}

pub fn logout_cloud(app: &Application, mid: NonZeroU64) -> Result<bool, app_core::RequestError> {
    let store = app
        .accounts()
        .map_err(|_| app_core::RequestError::Unavailable(AccountError::Storage.to_string()))?;
    let session = store
        .session(mid)
        .map_err(|_| app_core::RequestError::Unavailable(AccountError::Storage.to_string()))?
        .ok_or_else(|| app_core::RequestError::Unavailable("本机未找到该账号凭据。".into()))?;
    let buvid = store
        .buvid(Identity::Saved(mid))
        .map_err(|_| app_core::RequestError::Unavailable(AccountError::Storage.to_string()))?;
    let removed = app
        .logout(&session, buvid.as_ref())
        .map_err(app_core::RequestError::Unavailable)?;
    crate::history::invalidate();
    crate::snapshots::invalidate();
    Ok(removed)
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
    state: QrFlowState,
}

#[derive(Default)]
enum QrFlowState {
    #[default]
    Idle,
    Active(Box<QrActive>),
    Closed,
}

struct QrActive {
    request: LoginRequest,
    challenge: QrChallenge,
    pending: QrPending,
}

enum QrPending {
    Waiting { next_poll: Instant },
    Polling { next_poll: Instant },
    Confirmed(Session),
}

impl Flow {
    fn reserve_generation(&mut self) -> Result<u64, AccountError> {
        match self.state {
            QrFlowState::Closed => Err(AccountError::Cancelled),
            QrFlowState::Idle | QrFlowState::Active(_) => {
                self.generation = self.generation.wrapping_add(1);
                self.state = QrFlowState::Idle;
                Ok(self.generation)
            }
        }
    }

    fn take_confirmed(&mut self, now: Instant) -> Result<(LoginRequest, Session), AccountError> {
        match std::mem::replace(&mut self.state, QrFlowState::Idle) {
            QrFlowState::Idle => Err(AccountError::Cancelled),
            QrFlowState::Closed => {
                self.state = QrFlowState::Closed;
                Err(AccountError::Cancelled)
            }
            QrFlowState::Active(active) => {
                if now >= active.challenge.expires_at() {
                    return Err(AccountError::Expired);
                }
                match active.pending {
                    QrPending::Confirmed(session) => Ok((active.request, session)),
                    QrPending::Waiting { .. } | QrPending::Polling { .. } => {
                        self.state = QrFlowState::Active(active);
                        Err(AccountError::State)
                    }
                }
            }
        }
    }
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
        if let Ok(mut flow) = self.flow.lock() {
            flow.generation = flow.generation.wrapping_add(1);
            flow.state = QrFlowState::Closed;
        }
    }

    pub fn begin(&self, app: &Application, request: LoginRequest) -> Result<QrImage, AccountError> {
        let generation = self.state()?.reserve_generation()?;
        app.accounts()
            .map_err(|_| AccountError::Storage)?
            .preview_login(request)
            .map_err(|_| AccountError::Storage)?;
        let challenge = app
            .authentication()
            .begin_qr()
            .map_err(AccountError::Authentication)?;
        let image = qr_image(challenge.url().as_str(), challenge.expires_at())?;
        let mut flow = self.state()?;
        if flow.generation != generation || matches!(flow.state, QrFlowState::Closed) {
            return Err(AccountError::Cancelled);
        }
        if Instant::now() >= challenge.expires_at() {
            return Err(AccountError::Expired);
        }
        flow.state = QrFlowState::Active(Box::new(QrActive {
            request,
            challenge,
            pending: QrPending::Waiting {
                next_poll: Instant::now(),
            },
        }));
        Ok(image)
    }

    pub fn poll(&self, app: &Application) -> Result<QrStatus, AccountError> {
        let (generation, challenge) = {
            let mut flow = self.state()?;
            let generation = flow.generation;
            let now = Instant::now();
            match &mut flow.state {
                QrFlowState::Idle | QrFlowState::Closed => return Err(AccountError::Cancelled),
                QrFlowState::Active(active) => {
                    if now >= active.challenge.expires_at() {
                        flow.state = QrFlowState::Idle;
                        return Ok(QrStatus::Expired);
                    }
                    match active.pending {
                        QrPending::Confirmed(_) => return Ok(QrStatus::Confirmed),
                        QrPending::Polling { .. } => return Err(AccountError::Busy),
                        QrPending::Waiting { next_poll } if now < next_poll => {
                            return Err(AccountError::Busy);
                        }
                        QrPending::Waiting { .. } => {
                            active.pending = QrPending::Polling {
                                next_poll: now + Duration::from_secs(2),
                            };
                            (generation, active.challenge.clone())
                        }
                    }
                }
            }
        };
        let response = app.authentication().poll_qr(&challenge);
        let mut flow = self.state()?;
        if flow.generation != generation {
            return Err(AccountError::Cancelled);
        }
        match &mut flow.state {
            QrFlowState::Idle | QrFlowState::Closed => Err(AccountError::Cancelled),
            QrFlowState::Active(active) => {
                let next_poll = match active.pending {
                    QrPending::Polling { next_poll } | QrPending::Waiting { next_poll } => {
                        next_poll
                    }
                    QrPending::Confirmed(_) => return Ok(QrStatus::Confirmed),
                };
                if Instant::now() >= active.challenge.expires_at() {
                    flow.state = QrFlowState::Idle;
                    return Ok(QrStatus::Expired);
                }
                match response {
                    Ok(QrPoll::WaitingForScan) => {
                        active.pending = QrPending::Waiting { next_poll };
                        Ok(QrStatus::WaitingForScan)
                    }
                    Ok(QrPoll::WaitingForConfirmation) => {
                        active.pending = QrPending::Waiting { next_poll };
                        Ok(QrStatus::WaitingForConfirmation)
                    }
                    Ok(QrPoll::Expired) => {
                        flow.state = QrFlowState::Idle;
                        Ok(QrStatus::Expired)
                    }
                    Err(error) => {
                        flow.state = QrFlowState::Idle;
                        Err(AccountError::Authentication(error))
                    }
                    Ok(QrPoll::Confirmed(session)) => {
                        active.pending = QrPending::Confirmed(session);
                        Ok(QrStatus::Confirmed)
                    }
                }
            }
        }
    }

    pub fn finish(&self, app: &Application) -> Result<Account, AccountError> {
        let (request, session) = self.state()?.take_confirmed(Instant::now())?;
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
        assert!(matches!(flow.state()?.state, QrFlowState::Closed));
        Ok(())
    }

    #[test]
    fn closing_foreground_invalidates_in_flight_results() -> Result<(), AccountError> {
        let flow = QrLogin::default();
        let generation = flow.state()?.generation;
        let foreground = flow.foreground();
        drop(foreground);
        assert_ne!(flow.state()?.generation, generation);
        assert!(matches!(flow.state()?.state, QrFlowState::Closed));
        Ok(())
    }

    #[test]
    fn qr_flow_state_rejects_finish_when_idle_or_closed_and_blocks_restart_after_close()
    -> Result<(), AccountError> {
        let flow = QrLogin::default();
        assert_eq!(
            flow.state()?.take_confirmed(Instant::now()).err(),
            Some(AccountError::Cancelled)
        );
        let gen1 = flow.state()?.reserve_generation()?;
        let gen2 = flow.state()?.reserve_generation()?;
        assert_ne!(gen1, gen2);
        flow.cancel();
        assert_eq!(
            flow.state()?.reserve_generation().err(),
            Some(AccountError::Cancelled)
        );
        assert_eq!(
            flow.state()?.take_confirmed(Instant::now()).err(),
            Some(AccountError::Cancelled)
        );
        assert!(matches!(flow.state()?.state, QrFlowState::Closed));
        Ok(())
    }
}
