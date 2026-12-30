mod authorize;
mod login;
mod phone;
#[cfg(test)]
mod tests;

use authorize::Authorize;
use login::Form;
use std::{collections::HashMap, num::NonZeroU64, rc::Rc, time::Duration};

use app_core::accounts::{Identity, LoginRequest, Purpose};
use nsh_client::account::{self, AccountSnapshot, QrForeground, QrLogin, QrStatus};
use ui_nsh_widgets::login::{Matrix, Method, Progress};

use super::feed::{Browser, PageRail};
use super::*;
use crate::{
    kit::navigation::{toolbar, toolbar_button},
    policy::{UiFamily, WindowClass},
    tokens::{self, TypeScale},
};

use ui_nsh_widgets::account::{Command, Manager, Profile, Role, Row};

#[derive(Clone, Copy, PartialEq, Eq)]
enum QrStage {
    Idle,
    Preparing,
    Waiting,
    Scanned,
    Expired,
}

#[derive(Clone, PartialEq, Eq)]
enum NativeStep {
    Input,
    PhoneConfirm(String),
    Sending { phone_confirm: Option<String> },
    Submitting { phone_confirm: Option<String> },
    Captcha { phone_confirm: Option<String> },
}

impl NativeStep {
    fn phone_confirm(&self) -> Option<&str> {
        match self {
            Self::Input => None,
            Self::PhoneConfirm(masked) => Some(masked.as_str()),
            Self::Sending { phone_confirm }
            | Self::Submitting { phone_confirm }
            | Self::Captcha { phone_confirm } => phone_confirm.as_deref(),
        }
    }

    fn is_captcha(&self) -> bool {
        matches!(self, Self::Captcha { .. })
    }
}

#[derive(Clone, PartialEq, Eq)]
enum LoginState {
    Qr(QrStage),
    Native(NativeStep),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum LoginHealth {
    #[default]
    Pending,
    Valid,
    SignIn,
    Unknown,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct ProfileState {
    avatar: Option<String>,
    health: LoginHealth,
}

impl ProfileState {
    fn refreshed(&mut self, result: Result<Option<String>, RequestError>) {
        self.health = match result {
            Ok(avatar) => {
                self.avatar = avatar
                    .as_deref()
                    .and_then(|raw| nsh_client::rich::thumbnail(raw, 96));
                LoginHealth::Valid
            }
            Err(error) => {
                log::warn!("account profile: {}", error.diagnostic());
                if error.needs_sign_in() {
                    LoginHealth::SignIn
                } else {
                    LoginHealth::Unknown
                }
            }
        };
    }
}

#[derive(Clone, PartialEq, Eq)]
enum AccountMode {
    Directory { remove: Option<NonZeroU64> },
    Login(LoginState),
    Authorize,
    Saving,
}

impl AccountMode {
    fn is_login(&self) -> bool {
        matches!(self, Self::Login(_))
    }

    fn is_authorize(&self) -> bool {
        matches!(self, Self::Authorize)
    }

    fn is_saving(&self) -> bool {
        matches!(self, Self::Saving)
    }

    fn is_busy(&self) -> bool {
        self.progress() != Progress::Ready
    }

    fn progress(&self) -> Progress {
        match self {
            Self::Login(LoginState::Native(NativeStep::Sending { .. })) => Progress::Sending,
            Self::Saving
            | Self::Login(LoginState::Native(
                NativeStep::Submitting { .. } | NativeStep::Captcha { .. },
            )) => Progress::Submitting,
            _ => Progress::Ready,
        }
    }

    fn is_qr_live(&self) -> bool {
        matches!(
            self,
            Self::Login(LoginState::Qr(
                QrStage::Preparing | QrStage::Waiting | QrStage::Scanned
            ))
        )
    }

    fn remove_target(&self) -> Option<NonZeroU64> {
        match self {
            Self::Directory { remove } => *remove,
            Self::Login(_) | Self::Authorize | Self::Saving => None,
        }
    }

    fn phone_confirm(&self) -> Option<String> {
        match self {
            Self::Login(LoginState::Native(step)) => step.phone_confirm().map(str::to_owned),
            Self::Directory { .. }
            | Self::Login(LoginState::Qr(_))
            | Self::Authorize
            | Self::Saving => None,
        }
    }

    fn is_captcha(&self) -> bool {
        match self {
            Self::Login(LoginState::Native(step)) => step.is_captcha(),
            Self::Directory { .. }
            | Self::Login(LoginState::Qr(_))
            | Self::Authorize
            | Self::Saving => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    Directory,
    AddLogin,
    RefreshLogin(NonZeroU64),
    Authorize,
}

#[derive(Clone, Copy)]
struct AccountPage {
    rail: PageRail,
    shell: Shell,
    close: Stored<Rc<dyn Fn()>>,
    from_prompt: Stored<bool>,
    refresh_target: Option<NonZeroU64>,
    owner: Owner,
    snapshot: Stored<Option<AccountSnapshot>>,
    rows: Signal<Vec<Row<Purpose>>>,
    revealed: Signal<Option<NonZeroU64>>,
    profiles: Signal<HashMap<NonZeroU64, ProfileState>>,
    profile_request: Task,
    scope: Signal<Option<Purpose>>,
    initial_scope: Option<Purpose>,
    mode: Signal<AccountMode>,
    focus: Signal<usize>,
    message: Signal<String>,
    reading: Signal<bool>,
    session_health: Stored<HashMap<NonZeroU64, String>>,
    check_request: Task,
    checking: Signal<Option<NonZeroU64>>,
    form: Form,
    authorize: Authorize,
    image: Signal<Option<Matrix>>,
    flow: Stored<Option<QrLogin>>,
    foreground: Stored<Option<QrForeground>>,
    display_ready: Signal<bool>,
    request: Task,
    polling: Task,
    expiry: Task,
    list: ElementRef,
}

pub(super) fn page(
    shell: Shell,
    browser: Option<Browser>,
    login: bool,
    close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    scoped_page(shell, browser, login, None, close)
}

pub(super) fn entry_page(
    shell: Shell,
    browser: Option<Browser>,
    entry: Entry,
    feedback: Signal<String>,
    close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    open_page(
        shell,
        browser,
        false,
        None,
        entry,
        Some(feedback),
        stored(Rc::new(close)),
    )
}

pub(super) fn scoped_page(
    shell: Shell,
    browser: Option<Browser>,
    login: bool,
    purpose: Option<Purpose>,
    close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    open_page(
        shell,
        browser,
        login,
        purpose,
        Entry::Directory,
        None,
        stored(Rc::new(close)),
    )
}

fn account_page(
    shell: Shell,
    browser: Option<Browser>,
    purpose: Option<Purpose>,
    entry: Entry,
    feedback: Option<Signal<String>>,
    close: Stored<Rc<dyn Fn()>>,
) -> AccountPage {
    let purpose = if shell.tv { None } else { purpose };
    let refresh_target = match entry {
        Entry::RefreshLogin(mid) => Some(mid),
        _ => None,
    };
    let mode = signal(AccountMode::Directory { remove: None });
    let form = Form::new();
    let authorize = Authorize::new(shell, feedback);
    AccountPage {
        form,
        authorize,
        rail: PageRail::new(browser, Primary::Mine, move || {
            mode.with(AccountMode::is_busy) || authorize.is_busy()
        }),
        shell,
        close,
        from_prompt: stored(false),
        refresh_target,
        owner: Owner::current(),
        snapshot: stored(None),
        rows: signal_with(Vec::new(), SignalEquals::Never),
        revealed: signal(None),
        profiles: signal(HashMap::new()),
        profile_request: Task::new(),
        scope: signal(purpose),
        initial_scope: purpose,
        mode,
        focus: signal(2),
        message: signal(String::new()),
        reading: signal(true),
        session_health: stored(HashMap::new()),
        check_request: Task::new(),
        checking: signal(None),
        image: signal_with(None, SignalEquals::Never),
        flow: stored(None),
        foreground: stored(None),
        display_ready: signal(false),
        request: Task::new(),
        polling: Task::new(),
        expiry: Task::new(),
        list: element_ref(),
    }
}

fn open_page(
    shell: Shell,
    browser: Option<Browser>,
    login: bool,
    purpose: Option<Purpose>,
    entry: Entry,
    feedback: Option<Signal<String>>,
    close: Stored<Rc<dyn Fn()>>,
) -> impl IntoElement {
    let page = account_page(shell, browser, purpose, entry, feedback, close);
    page.rebuild();
    page.reload(true);
    if login || entry != Entry::Directory {
        let pending = stored(true);
        effect(move || {
            if entry == Entry::Authorize && lifecycle() != Lifecycle::Active {
                return;
            }
            if lifecycle() != Lifecycle::Active
                || page
                    .mode
                    .with(|m| !matches!(m, AccountMode::Directory { .. }))
            {
                pending.replace(false);
                return;
            }
            if page.reading.get() {
                return;
            }
            match entry {
                Entry::Authorize => {
                    if pending.replace(false) {
                        page.from_prompt.replace(true);
                        untracked(|| page.begin_authorize());
                    }
                }
                Entry::AddLogin | Entry::RefreshLogin(_) => {
                    if page.display_ready.get() && pending.replace(false) {
                        page.from_prompt.replace(true);
                        untracked(|| page.begin());
                    }
                }
                Entry::Directory => {
                    if page.display_ready.get()
                        && pending.replace(false)
                        && page
                            .snapshot
                            .with(|s| s.as_ref().is_some_and(|s| s.accounts.is_empty()))
                    {
                        page.from_prompt.replace(true);
                        untracked(|| page.begin());
                    }
                }
            }
        });
    }
    spawn(async move {
        let ready = match crate::host::call(crate::host::SECURE, Value::Bool(true)).await {
            Ok(Value::Bool(true)) => true,
            Ok(Value::String(mode)) if mode == "privacy-shield" => true,
            #[cfg(any(debug_assertions, feature = "emulator-preview"))]
            Ok(Value::String(mode)) if mode == "emulator-preview" => true,
            _ => false,
        };
        page.display_ready.set(ready);
        if !ready {
            page.message.set("无法保护登录画面，登录暂不可用。".into());
        }
    });
    effect(move || {
        if lifecycle() != Lifecycle::Active {
            page.form.hide_sensitive();
        }
        if lifecycle() != Lifecycle::Active && page.mode.with(AccountMode::is_qr_live) {
            page.stop_qr();
            page.message
                .set("登录已取消，请在前台重新生成二维码。".into());
        }
    });
    cleanup(move || {
        crate::host::post(crate::host::SECURE, Value::Bool(false));
    });
    shell.on_key(move |key| {
        let key = step_key(key, false);
        page.shell.note_key_event(key);
        if page.authorize.picking.get_untracked() {
            page.authorize_picker_key(key);
            return;
        }
        if key == "back" {
            page.leave();
            return;
        }
        if page.mode.with_untracked(AccountMode::is_login) {
            page.login_key(key);
            return;
        }
        if page.mode.with_untracked(AccountMode::is_authorize) {
            return;
        }
        if page.rail.key(key, page.focus.get_untracked() == 0) {
            return;
        }
        if key == "ok" {
            page.activate(page.focus.get_untracked());
            return;
        }
        let count = page.rows.with(|rows| rows.len()) + 2;
        let at = page.focus.get_untracked();
        let next = match key {
            "up" if at <= 2 => 0,
            "down" if at < 2 => 2,
            "up" | "left" => at.saturating_sub(1),
            "down" | "right" => (at + 1).min(count.saturating_sub(1)),
            "pageUp" => at.saturating_sub(5),
            "pageDown" => (at + 5).min(count.saturating_sub(1)),
            _ => return,
        };
        page.focus.set(next);
        page.list.scroll_to_index(
            next.saturating_sub(2) as u32,
            Percentage(0.5),
            px(0.),
            false,
        );
    });
    page_view(page, entry)
}

fn page_view(page: AccountPage, entry: Entry) -> View {
    let shell = page.shell;
    on_back_press(move || {
        page.leave();
        true
    });
    let remove = move || page.mode.with(AccountMode::remove_target);
    let covered = move || {
        page.mode.with(AccountMode::is_authorize)
            || (shell.family == UiFamily::Phone && remove().is_some())
    };
    view()
        .absolute()
        .inset_0()
        .child(
            (entry != Entry::Authorize)
                .then(|| page_content(page).accessibility_elements_hidden(covered)),
        )
        .child(
            (shell.family == UiFamily::Phone)
                .then(|| dynamic(move || remove().map(|mid| page.confirm_removal(mid)))),
        )
        .child(when(
            move || page.mode.with(AccountMode::is_authorize),
            move || page.authorize_view(),
        ))
        .child(when(
            move || page.authorize.picking.get(),
            move || page.authorize_picker(),
        ))
}

fn page_content(page: AccountPage) -> View {
    let shell = page.shell;
    let ctx = shell.ui_ctx;
    let in_login = move || page.mode.with(AccountMode::is_login);

    kit::back::page(crate::kit::transition::page(ctx))
        .absolute()
        .inset_0()
        .bg(tokens::BG)
        .child(when(in_login, move || {
            view()
                .w_full()
                .flex_none()
                .flex_row()
                .pt(move || px(ctx.get().overscan_padding().top))
                .pl(move || px(ctx.get().overscan_padding().left + 8.))
                .child(
                    toolbar_button(
                        ctx,
                        BACK,
                        "返回",
                        || false,
                        || false,
                        move || {
                            shell.note_touch_input();
                            page.leave();
                        },
                    )
                    .test_id("account-back"),
                )
        }))
        .child(when(
            move || !in_login(),
            move || {
                toolbar(
                    ctx,
                    toolbar_button(
                        ctx,
                        BACK,
                        "返回",
                        move || shell.keys.get() && !page.rail.focused() && page.focus.get() == 0,
                        || false,
                        move || {
                            shell.note_touch_input();
                            page.leave();
                        },
                    )
                    .test_id("account-back"),
                    text(if shell.tv {
                        "切换成员与游客"
                    } else {
                        "账号管理"
                    })
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).section))
                    .text_color(tokens::INK)
                    .font_weight(FontWeight::SEMIBOLD)
                    .number_of_lines(1),
                    toolbar_button(
                        ctx,
                        REFRESH,
                        "刷新账号",
                        move || shell.keys.get() && !page.rail.focused() && page.focus.get() == 1,
                        || false,
                        move || {
                            shell.note_touch_input();
                            page.activate(1);
                        },
                    )
                    .test_id("account-refresh"),
                )
            },
        ))
        .child(
            page.rail.body(
                ctx,
                view()
                    .map(crate::kit::transition::changes(
                        ctx,
                        in_login,
                        crate::kit::transition::ordered,
                    ))
                    .flex_1()
                    .min_h_0()
                    .child(when(
                        move || {
                            shell.family != UiFamily::Phone
                                && !in_login()
                                && (page.reading.get() || !page.message.get().is_empty())
                        },
                        move || {
                            view()
                                .pl(px(tokens::space::LG))
                                .pr(move || {
                                    px(ctx.get().overscan_padding().right + tokens::space::SM)
                                })
                                .py(px(tokens::space::SM))
                                .child(
                                    text(move || {
                                        if page.reading.get() && page.message.get().is_empty() {
                                            "正在读取本机账号…".to_owned()
                                        } else {
                                            page.message.get()
                                        }
                                    })
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).meta)
                                    })
                                    .text_color(tokens::MUTED),
                                )
                        },
                    ))
                    .child(when(in_login, move || page.login_view()))
                    .child(when(
                        move || !in_login(),
                        move || {
                            view()
                                .flex_1()
                                .min_h_0()
                                .pr(move || px(ctx.get().overscan_padding().right))
                                .pb(move || px(ctx.get().overscan_padding().bottom))
                                .child(if shell.family == UiFamily::Phone {
                                    page.phone_directory().into_element()
                                } else {
                                    list(
                                        move || page.rows.with(|rows| rows.len()),
                                        move |at| page.row(at),
                                    )
                                    .element_ref(&page.list)
                                    .style_when(
                                        move || {
                                            ctx.get().window != WindowClass::Compact
                                                && page.rail.content_width(ctx.get()) >= 540.
                                        },
                                        |s| s.max_w(px(tokens::space::SETTINGS_MAX_WIDTH)),
                                    )
                                    .flex_1()
                                    .estimated_item_size(move || {
                                        px(if ctx.get().is_tv() { 62. } else { 50. })
                                    })
                                    .content_padding(px(tokens::space::SM))
                                    .row_gap(px(tokens::space::XS))
                                    .on_scroll_drag_start(move |_: &Point<Points>| {
                                        page.shell.note_touch_input()
                                    })
                                    .into_element()
                                })
                        },
                    )),
                || false,
            ),
        )
}

fn account_error(error: account::AccountError) -> RequestError {
    RequestError::Unavailable(error.to_string())
}
fn message(error: &RequestError) -> String {
    match error {
        RequestError::Unavailable(text) => text.clone(),
        _ => describe(error),
    }
}

impl AccountPage {
    fn stop_qr(self) {
        self.foreground.replace(None);
        self.flow.with(|flow| {
            if let Some(flow) = flow.take() {
                flow.cancel();
            }
        });
        self.polling.cancel();
        self.expiry.cancel();
        self.image.set(None);
        if matches!(
            self.mode.get_untracked(),
            AccountMode::Login(LoginState::Qr(_))
        ) {
            self.mode
                .set(AccountMode::Login(LoginState::Qr(QrStage::Idle)));
        }
    }

    fn leave(self) {
        match self.mode.get_untracked() {
            AccountMode::Saving => {}
            AccountMode::Login(state) => {
                if let LoginState::Native(step) = state
                    && self.step_back_native(step)
                {
                    self.message.set(String::new());
                    return;
                }
                self.stop_qr();
                self.form.close();
                self.mode.set(AccountMode::Directory { remove: None });
                if self.from_prompt.replace(false) {
                    self.close.get()();
                    return;
                }
                self.message.set(String::new());
                self.focus.set(2);
            }
            AccountMode::Authorize => {
                if self.authorize.picking.get_untracked() {
                    self.authorize.picking.set(false);
                } else if !self.authorize.is_busy() {
                    self.cancel_authorize();
                }
            }
            AccountMode::Directory { remove } => {
                if self.revealed.get_untracked().is_some() {
                    self.revealed.set(None);
                    return;
                }
                if self.rail.key("back", false) {
                    return;
                }
                if remove.is_some() {
                    self.mode.set(AccountMode::Directory { remove: None });
                    if self.shell.family != UiFamily::Phone {
                        self.rebuild();
                    }
                    return;
                }
                self.stop_qr();
                self.close.get()();
            }
        }
    }

    fn login_request(self) -> LoginRequest {
        if let Some(mid) = self.refresh_target {
            return LoginRequest::Refresh(mid);
        }
        let Some(purpose) = self
            .initial_scope
            .filter(|p| self.scope.get_untracked() == Some(*p))
        else {
            return LoginRequest::Add;
        };
        if self.snapshot.with(|s| {
            s.as_ref()
                .is_some_and(|s| s.selected[purpose.index()].1 == Identity::Guest)
        }) {
            LoginRequest::ForPurpose(app_core::accounts::LoginTarget {
                purpose,
                identity: Identity::Guest,
            })
        } else {
            LoginRequest::Add
        }
    }

    fn rebuild(self) {
        let scope = self.scope.get_untracked();
        let target = match self.login_request() {
            LoginRequest::ForPurpose(target) => Some(target.purpose.label()),
            _ => None,
        };
        let rows = self.snapshot.with(|saved| {
            let profiles = saved
                .as_ref()
                .map(|s| {
                    s.accounts
                        .iter()
                        .map(|p| {
                            Profile::new(p.mid, p.name.clone())
                                .with_status(self.session_status(p.mid))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let roles = Purpose::ALL
                .map(|key| Role {
                    key,
                    label: key.label(),
                    selected: saved
                        .as_ref()
                        .and_then(|s| match s.selected[key.index()].1 {
                            Identity::Guest => None,
                            Identity::Saved(uid) => Some(uid),
                        }),
                })
                .to_vec();
            let manager = Manager { profiles, roles };
            let remove = self.mode.with_untracked(AccountMode::remove_target);
            if self.shell.family == UiFamily::Phone {
                if saved.is_some() {
                    manager.phone_rows(scope)
                } else {
                    Vec::new()
                }
            } else if self.shell.tv {
                manager.family_rows(remove, saved.is_some())
            } else {
                manager.rows(
                    scope,
                    remove,
                    saved.is_some(),
                    target,
                    self.can_authorize_device(),
                )
            }
        });
        self.focus
            .set(self.focus.get_untracked().min(rows.len() + 1));
        self.rows.set(rows);
    }

    fn avatar(self, mid: NonZeroU64, size: f32) -> View {
        ui_nsh_widgets::UserCard::reactive_avatar(
            move || {
                self.profiles
                    .with(|profiles| profiles.get(&mid)?.avatar.clone())
            },
            move || size,
        )
    }

    fn reload(self, refresh_profiles: bool) {
        self.revealed.set(None);
        self.profile_request.cancel();
        self.check_request.cancel();
        self.checking.set(None);
        self.reading.set(true);
        let mut previous = self.profiles.get_untracked();
        self.shell.load(
            self.request,
            Priority::Interactive,
            move |app| {
                let snapshot = account::snapshot(app).map_err(account_error)?;
                let mut profiles = HashMap::new();
                let mut mids = Vec::new();
                for account in &snapshot.accounts {
                    let mid = account.mid;
                    let mut profile = previous.remove(&mid).unwrap_or_else(|| ProfileState {
                        avatar: account::cached_avatar(app, mid)
                            .as_deref()
                            .and_then(|raw| nsh_client::rich::thumbnail(raw, 96)),
                        ..Default::default()
                    });
                    if refresh_profiles || profile.health == LoginHealth::Pending {
                        profile.health = LoginHealth::Pending;
                        mids.push(mid);
                    }
                    profiles.insert(mid, profile);
                }
                Ok((snapshot, profiles, mids))
            },
            move |result| {
                match result {
                    Ok((snapshot, profiles, mids)) => {
                        self.profiles.set(profiles);
                        self.snapshot.replace(Some(snapshot));
                        self.rebuild();
                        self.refresh_profiles(mids);
                    }
                    Err(error) => self.message.set(message(&error)),
                }
                self.reading.set(false);
            },
        );
    }

    fn refresh_profiles(self, mids: Vec<NonZeroU64>) {
        if mids.is_empty() {
            return;
        }
        let client = self.shell.client.get();
        self.profile_request.start(async move {
            for mid in mids {
                let result = client
                    .read(Priority::Background, move |app| {
                        account::refresh_avatar(app, mid)
                    })
                    .await;
                self.profiles.update(|profiles| {
                    if let Some(profile) = profiles.get_mut(&mid) {
                        profile.refreshed(result);
                    }
                });
            }
        });
    }

    fn activate(self, at: usize) {
        if at == 0 {
            self.leave();
            return;
        }
        if self.mode.with_untracked(AccountMode::is_saving) {
            return;
        }
        if at == 1 {
            self.message.set(String::new());
            self.reload(true);
            return;
        }
        let Some(command) = self
            .rows
            .with(|rows| rows.get(at - 2).map(|row| row.command))
        else {
            return;
        };
        self.perform(command);
    }

    fn perform(self, command: Command<Purpose>) {
        if self.mode.with_untracked(AccountMode::is_saving) {
            return;
        }
        self.revealed.set(None);
        match command {
            Command::Login => self.begin(),
            Command::AuthorizeDevice => self.begin_authorize(),
            Command::Scope(scope) => {
                self.scope.set(scope);
                self.message.set(match scope {
                    _ if self.shell.family == UiFamily::Phone => String::new(),
                    None => "更改所有用途的账号".into(),
                    Some(Purpose::Main) => "跟随原主账号的用途将同步切换".into(),
                    Some(purpose) => format!("仅更改「{}」的账号", purpose.label()),
                });
                self.mode.set(AccountMode::Directory { remove: None });
                self.rebuild();
            }
            Command::Select(uid) => {
                let identity = uid.map_or(Identity::Guest, Identity::Saved);
                let scope = if self.shell.tv {
                    None
                } else {
                    self.scope.get_untracked()
                };
                self.write(move |app| {
                    account::select(app, scope, identity)
                        .map(|_| ())
                        .map_err(account_error)
                });
            }
            Command::CheckSession(mid) => self.check_session(mid),
            Command::Remove(mid) => {
                self.stop_qr();
                self.mode.set(AccountMode::Directory { remove: Some(mid) });
                if self.shell.family != UiFamily::Phone {
                    self.rebuild();
                }
            }
            Command::ConfirmLocalRemove(mid) => {
                self.session_health.with(|health| {
                    health.remove(&mid);
                });
                self.write_with(
                    "正在移除本机凭据…",
                    "已移除本机凭据。",
                    move |app| account::forget_local(app, mid).map_err(account_error),
                );
            }
            Command::ConfirmCloudLogout(mid) => {
                self.logout_cloud(mid);
            }
        }
    }

    fn session_status(self, mid: NonZeroU64) -> Option<String> {
        if self.checking.get_untracked() == Some(mid) {
            Some("正在检查会话…".into())
        } else {
            self.session_health.with(|health| health.get(&mid).cloned())
        }
    }

    fn check_session(self, mid: NonZeroU64) {
        self.checking.set(Some(mid));
        self.message.set("正在检查登录会话…".into());
        self.rebuild();
        self.shell.load(
            self.check_request,
            Priority::Interactive,
            move |app| account::recheck_session(app, mid).map_err(account_error),
            move |result| {
                let status = match result {
                    Ok(checked) => format!("登录会话有效（{}）", checked.name),
                    Err(error) => format!("会话检查失败：{}", message(&error)),
                };
                self.message.set(status.clone());
                self.session_health.with(|health| {
                    health.insert(mid, status);
                });
                self.checking.set(None);
                self.rebuild();
            },
        );
    }

    fn logout_cloud(self, mid: NonZeroU64) {
        self.stop_qr();
        self.mode.set(AccountMode::Saving);
        self.message.set("正在同步云端登出…".into());
        let client = self.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| account::logout_cloud(app, mid))
                    .await;
                if let Some(epoch) = self.shell.identity_epoch.try_get() {
                    self.shell.identity_epoch.try_set(epoch.wrapping_add(1));
                }
                if self.owner.is_live() {
                    self.mode.set(AccountMode::Directory { remove: None });
                    match &result {
                        Ok(true) => {
                            self.session_health.with(|health| {
                                health.remove(&mid);
                            });
                            self.message.set("已同步云端登出并移除本机凭据。".into());
                        }
                        Ok(false) => {
                            self.session_health.with(|health| {
                                health.remove(&mid);
                            });
                            self.message.set("之前的登录会话已退出。".into());
                        }
                        Err(error) => {
                            let text = message(error);
                            self.session_health.with(|health| {
                                health.insert(mid, format!("云端登出失败：{text}"));
                            });
                            self.message.set(text);
                        }
                    }
                    self.reload(false);
                }
            });
        });
    }

    fn write(
        self,
        write: impl FnOnce(&app_core::Application) -> Result<(), RequestError> + Send + 'static,
    ) {
        if self.shell.family == UiFamily::Phone {
            self.write_with("正在切换…", "", write);
        } else {
            self.write_with("正在保存账号选择…", "账号选择已保存。", write);
        }
    }

    fn write_with(
        self,
        pending: &'static str,
        done: &'static str,
        write: impl FnOnce(&app_core::Application) -> Result<(), RequestError> + Send + 'static,
    ) {
        self.stop_qr();
        self.mode.set(AccountMode::Saving);
        self.message.set(pending.into());
        let client = self.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client.write(write).await;
                if let Some(epoch) = self.shell.identity_epoch.try_get() {
                    self.shell.identity_epoch.try_set(epoch.wrapping_add(1));
                }
                if self.owner.is_live() {
                    self.mode.set(AccountMode::Directory { remove: None });
                    self.message
                        .set(result.as_ref().map_or_else(message, |_| done.into()));
                    self.reload(false);
                }
            });
        });
    }

    fn begin(self) {
        if lifecycle() != Lifecycle::Active
            || !self.display_ready.get_untracked()
            || !self.shell.caps.secure_storage
        {
            self.message
                .set("安全凭据存储或画面保护不可用，请稍后重试。".into());
            return;
        }
        self.select_method(if self.shell.ui_ctx.get_untracked().is_phone() {
            Method::Sms
        } else {
            Method::Qr
        });
    }

    fn begin_qr(self) {
        self.stop_qr();
        let flow = QrLogin::default();
        self.foreground.replace(Some(flow.foreground()));
        self.flow.replace(Some(flow.clone()));
        self.mode
            .set(AccountMode::Login(LoginState::Qr(QrStage::Preparing)));
        let request = self.login_request();
        self.shell.load(
            self.polling,
            Priority::Interactive,
            move |app| {
                let qr = flow.begin(app, request).map_err(account_error)?;
                let image = Matrix::from_rgba(qr.width, qr.height, &qr.rgba)
                    .ok_or_else(|| account_error(account::AccountError::Image))?;
                Ok((image, qr.expires_at))
            },
            move |result| match result {
                Ok((matrix, deadline)) => {
                    if lifecycle() != Lifecycle::Active {
                        self.stop_qr();
                        return;
                    }
                    self.image.set(Some(matrix));
                    self.mode
                        .set(AccountMode::Login(LoginState::Qr(QrStage::Waiting)));
                    self.expiry.start(async move {
                        timer(deadline.saturating_duration_since(crate::media_now())).await;
                        self.stop_qr();
                        if matches!(
                            self.mode.get_untracked(),
                            AccountMode::Login(LoginState::Qr(_))
                        ) {
                            self.mode
                                .set(AccountMode::Login(LoginState::Qr(QrStage::Expired)));
                        }
                    });
                    self.poll_later();
                }
                Err(error) => {
                    self.stop_qr();
                    self.message.set(message(&error));
                }
            },
        );
    }

    fn poll_later(self) {
        let client = self.shell.client.get();
        self.polling.start(async move {
            timer(Duration::from_secs(2)).await;
            if lifecycle() != Lifecycle::Active {
                self.stop_qr();
                return;
            }
            let Some(flow) = self.flow.with(|flow| flow.clone()) else {
                return;
            };
            let result = client
                .read(Priority::Interactive, move |app| {
                    flow.poll(app).map_err(account_error)
                })
                .await;
            match result {
                Ok(QrStatus::WaitingForScan) => self.poll_later(),
                Ok(QrStatus::WaitingForConfirmation) => {
                    self.mode
                        .set(AccountMode::Login(LoginState::Qr(QrStage::Scanned)));
                    self.poll_later();
                }
                Ok(QrStatus::Confirmed) => self.finish(),
                Ok(QrStatus::Expired) => {
                    self.stop_qr();
                    if matches!(
                        self.mode.get_untracked(),
                        AccountMode::Login(LoginState::Qr(_))
                    ) {
                        self.mode
                            .set(AccountMode::Login(LoginState::Qr(QrStage::Expired)));
                    }
                }
                Err(error) => {
                    self.stop_qr();
                    self.message.set(message(&error));
                }
            }
        });
    }

    fn finish(self) {
        if lifecycle() != Lifecycle::Active {
            self.stop_qr();
            return;
        }
        let Some(flow) = self.flow.with(|flow| flow.clone()) else {
            return;
        };
        self.save(move |app| flow.finish(app));
    }

    fn save(
        self,
        save: impl FnOnce(
            &app_core::Application,
        ) -> Result<app_core::accounts::Account, account::AccountError>
        + Send
        + 'static,
    ) {
        self.image.set(None);
        self.expiry.cancel();
        self.mode.set(AccountMode::Saving);
        self.message.set("已确认，正在安全保存账号…".into());
        let tv = self.shell.tv;
        let client = self.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| {
                        let account = save(app).map_err(account_error)?;
                        if tv {
                            let _ = account::select(app, None, Identity::Saved(account.mid));
                        }
                        Ok(account)
                    })
                    .await;
                if let Some(epoch) = self.shell.identity_epoch.try_get() {
                    self.shell.identity_epoch.try_set(epoch.wrapping_add(1));
                }
                if self.owner.is_live() {
                    self.form.close();
                    self.mode.set(AccountMode::Directory { remove: None });
                    self.foreground.replace(None);
                    self.flow.replace(None);
                    if self.from_prompt.replace(false) && result.is_ok() {
                        self.close.get()();
                        return;
                    }
                    self.message.set(match result {
                        Ok(account) => format!("{} 已登录。", account.name),
                        Err(error) => message(&error),
                    });
                    self.reload(true);
                }
            });
        });
    }

    fn row(self, at: Position) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || {
            self.shell.keys.get() && !self.rail.focused() && self.focus.get() == at.index() + 2
        };
        let enabled = move || !self.mode.with(AccountMode::is_saving);
        let press = move || {
            self.shell.note_touch_input();
            let index = at.index() + 2;
            self.focus.set(index);
            self.activate(index);
        };
        view().child(dynamic(move || {
            let row = list_item(self.rows, at)?;
            let item = row.view(
                ctx,
                move |mid| self.avatar(mid, 26.),
                focused,
                enabled,
                press,
            );
            Some(item.bind_test_id(move || format!("account-row-{}", at.index())))
        }))
    }
}
