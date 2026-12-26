mod login;

use login::Form;
use std::{
    num::NonZeroU64,
    time::{Duration, Instant},
};

use app_core::accounts::{Identity, LoginRequest, Purpose};
use mobile_client::account::{self, AccountSnapshot, QrForeground, QrLogin, QrStatus};
use ui_nsh_widgets::login::{Matrix, Method};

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
    Submitting { phone_confirm: Option<String> },
    Captcha { phone_confirm: Option<String> },
}

impl NativeStep {
    fn phone_confirm(&self) -> Option<&str> {
        match self {
            Self::Input => None,
            Self::PhoneConfirm(masked) => Some(masked.as_str()),
            Self::Submitting { phone_confirm } | Self::Captcha { phone_confirm } => {
                phone_confirm.as_deref()
            }
        }
    }

    fn is_submitting(&self) -> bool {
        matches!(self, Self::Submitting { .. })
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

#[derive(Clone, PartialEq, Eq)]
enum AccountMode {
    Directory { remove: Option<NonZeroU64> },
    Login(LoginState),
    Saving,
}

impl AccountMode {
    fn is_login(&self) -> bool {
        matches!(self, Self::Login(_))
    }

    fn is_saving(&self) -> bool {
        matches!(self, Self::Saving)
    }

    fn is_busy(&self) -> bool {
        match self {
            Self::Saving => true,
            Self::Login(LoginState::Native(step)) => step.is_submitting() || step.is_captcha(),
            Self::Directory { .. } | Self::Login(LoginState::Qr(_)) => false,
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
            Self::Login(_) | Self::Saving => None,
        }
    }

    fn phone_confirm(&self) -> Option<String> {
        match self {
            Self::Login(LoginState::Native(step)) => step.phone_confirm().map(str::to_owned),
            Self::Directory { .. } | Self::Login(LoginState::Qr(_)) | Self::Saving => None,
        }
    }

    fn is_captcha(&self) -> bool {
        match self {
            Self::Login(LoginState::Native(step)) => step.is_captcha(),
            Self::Directory { .. } | Self::Login(LoginState::Qr(_)) | Self::Saving => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoginDisplay {
    Unavailable,
    Protected,
    PrivacyShield,
    #[cfg(any(debug_assertions, feature = "emulator-preview"))]
    EmulatorPreview,
}

#[derive(Clone, Copy)]
struct AccountPage<C: Fn() + Copy + 'static> {
    rail: PageRail,
    shell: Shell,
    close: C,
    from_prompt: Stored<bool>,
    owner: Owner,
    snapshot: Stored<Option<AccountSnapshot>>,
    rows: Signal<Vec<Row<Purpose>>>,
    scope: Signal<Option<Purpose>>,
    initial_scope: Option<Purpose>,
    mode: Signal<AccountMode>,
    focus: Signal<usize>,
    message: Signal<String>,
    reading: Signal<bool>,
    form: Form,
    image: Signal<Option<Matrix>>,
    flow: Stored<Option<QrLogin>>,
    foreground: Stored<Option<QrForeground>>,
    display: Signal<LoginDisplay>,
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

pub(super) fn scoped_page(
    shell: Shell,
    browser: Option<Browser>,
    login: bool,
    purpose: Option<Purpose>,
    close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let mode = signal(AccountMode::Directory { remove: None });
    let form = Form::new();
    let page = AccountPage {
        form,
        rail: PageRail::new(browser, Primary::Mine, move || {
            mode.with(AccountMode::is_busy)
        }),
        shell,
        close,
        from_prompt: stored(false),
        owner: Owner::current(),
        snapshot: stored(None),
        rows: signal_with(Vec::new(), SignalEquals::Never),
        scope: signal(purpose),
        initial_scope: purpose,
        mode,
        focus: signal(2),
        message: signal(String::new()),
        reading: signal(true),
        image: signal_with(None, SignalEquals::Never),
        flow: stored(None),
        foreground: stored(None),
        display: signal(LoginDisplay::Unavailable),
        request: Task::new(),
        polling: Task::new(),
        expiry: Task::new(),
        list: element_ref(),
    };
    page.rebuild();
    page.reload();
    if login {
        let pending = stored(true);
        effect(move || {
            if lifecycle() != Lifecycle::Active
                || page
                    .mode
                    .with(|m| !matches!(m, AccountMode::Directory { .. }))
            {
                pending.replace(false);
            } else if !page.reading.get()
                && page.display.get() != LoginDisplay::Unavailable
                && pending.replace(false)
                && page
                    .snapshot
                    .with(|s| s.as_ref().is_some_and(|s| s.accounts.is_empty()))
            {
                page.from_prompt.replace(true);
                untracked(|| page.begin());
            }
        });
    }
    spawn(async move {
        let display = match host_call("giligili.secure", Value::Bool(true)).await {
            Ok(Value::Bool(true)) => LoginDisplay::Protected,
            Ok(Value::String(mode)) if mode == "privacy-shield" => LoginDisplay::PrivacyShield,
            #[cfg(any(debug_assertions, feature = "emulator-preview"))]
            Ok(Value::String(mode)) if mode == "emulator-preview" => LoginDisplay::EmulatorPreview,
            _ => LoginDisplay::Unavailable,
        };
        page.display.set(display);
        if display == LoginDisplay::Unavailable {
            page.message.set("无法保护登录画面，登录暂不可用。".into());
        }
    });
    effect(move || {
        if lifecycle() != Lifecycle::Active {
            form.hide_sensitive();
        }
        if lifecycle() != Lifecycle::Active && page.mode.with(AccountMode::is_qr_live) {
            page.stop_qr();
            page.message
                .set("登录已取消，请在前台重新生成二维码。".into());
        }
    });
    cleanup(move || {
        host_post("giligili.secure", Value::Bool(false));
    });
    on_host_event("giligili.key", move |event| {
        let Some(key) = event.as_str() else {
            return;
        };
        let key = step_key(key, false);
        page.shell.note_key_event(key);
        if key == "back" {
            page.leave();
            return;
        }
        if page.mode.with_untracked(AccountMode::is_login) {
            page.login_key(key);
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
    on_back_press(move || {
        page.leave();
        true
    });
    let ctx = shell.ui_ctx;
    let in_login = move || page.mode.with(AccountMode::is_login);

    view()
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
                    text("账号管理")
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
                    .flex_1()
                    .min_h_0()
                    .child(when(
                        move || {
                            !in_login() && (page.reading.get() || !page.message.get().is_empty())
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
                                .child(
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
                                    .on_scroll_drag_start(
                                        move |_: &Point<Points>| page.shell.note_touch_input(),
                                    ),
                                )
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

impl<C: Fn() + Copy + 'static> AccountPage<C> {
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
                    (self.close)();
                    return;
                }
                self.message.set(String::new());
                self.focus.set(2);
            }
            AccountMode::Directory { remove } => {
                if self.rail.key("back", false) {
                    return;
                }
                if self.shell.family == UiFamily::LargeScreen && remove.is_some() {
                    self.mode.set(AccountMode::Directory { remove: None });
                    self.rebuild();
                    return;
                }
                self.stop_qr();
                (self.close)();
            }
        }
    }

    fn login_request(self) -> LoginRequest {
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
                        .map(|p| Profile::new(p.mid, p.name.clone()))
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
            Manager { profiles, roles }.rows(
                scope,
                self.mode.with_untracked(AccountMode::remove_target),
                self.shell.family == UiFamily::LargeScreen,
                saved.is_some(),
                target,
            )
        });
        self.focus
            .set(self.focus.get_untracked().min(rows.len() + 1));
        self.rows.set(rows);
    }

    fn reload(self) {
        self.shell.load(
            self.request,
            Priority::Interactive,
            |app| account::snapshot(app).map_err(account_error),
            move |result| {
                match result {
                    Ok(snapshot) => {
                        self.snapshot.replace(Some(snapshot));
                        self.rebuild();
                    }
                    Err(error) => self.message.set(message(&error)),
                }
                self.reading.set(false);
            },
        );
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
            self.reading.set(true);
            self.message.set(String::new());
            self.reload();
            return;
        }
        let Some(command) = self
            .rows
            .with(|rows| rows.get(at - 2).map(|row| row.command))
        else {
            return;
        };
        match command {
            Command::Login => self.begin(),
            Command::Scope(scope) => {
                self.scope.set(scope);
                self.message.set(match scope {
                    None => "更改所有用途的账号".into(),
                    Some(Purpose::Main) => "跟随原主账号的用途将同步切换".into(),
                    Some(purpose) => format!("仅更改「{}」的账号", purpose.label()),
                });
                self.mode.set(AccountMode::Directory { remove: None });
                self.rebuild();
            }
            Command::Select(uid) => {
                let identity = uid.map_or(Identity::Guest, Identity::Saved);
                let scope = self.scope.get_untracked();
                self.write(move |app| {
                    account::select(app, scope, identity)
                        .map(|_| ())
                        .map_err(account_error)
                });
            }
            Command::Remove(mid) => {
                self.stop_qr();
                self.mode.set(AccountMode::Directory { remove: Some(mid) });
                self.rebuild();
            }
            Command::ConfirmRemove(mid) => {
                self.write(move |app| account::forget_local(app, mid).map_err(account_error))
            }
        }
    }

    fn write(
        self,
        write: impl FnOnce(&app_core::Application) -> Result<(), RequestError> + Send + 'static,
    ) {
        self.stop_qr();
        self.mode.set(AccountMode::Saving);
        self.message.set("正在保存账号选择…".into());
        let client = self.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client.write(write).await;
                if let Some(epoch) = self.shell.identity_epoch.try_get() {
                    self.shell.identity_epoch.try_set(epoch.wrapping_add(1));
                }
                if self.owner.is_live() {
                    self.mode.set(AccountMode::Directory { remove: None });
                    self.message.set(
                        result
                            .as_ref()
                            .map_or_else(message, |_| "账号选择已保存。".into()),
                    );
                    self.reload();
                }
            });
        });
    }

    fn begin(self) {
        if lifecycle() != Lifecycle::Active
            || self.display.get_untracked() == LoginDisplay::Unavailable
            || !self.shell.secure_storage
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
                        timer(deadline.saturating_duration_since(Instant::now())).await;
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
        let client = self.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| save(app).map_err(account_error))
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
                        (self.close)();
                        return;
                    }
                    self.message.set(match result {
                        Ok(account) => format!("{} 已登录。", account.name),
                        Err(error) => message(&error),
                    });
                    self.reload();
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
                self.shell.family == UiFamily::LargeScreen,
                focused,
                enabled,
                press,
            );
            Some(item.bind_test_id(move || format!("account-row-{}", at.index())))
        }))
    }
}
