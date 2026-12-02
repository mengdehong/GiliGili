use app_core::{
    Application,
    accounts::{
        Session,
        auth::{
            AuthError, PasswordCredentials, PasswordOutcome, PhoneChallenge, PhoneVerification,
            SmsCode,
        },
    },
};
use gpui_kit::{
    BackgroundExecutor, Context, Div, Entity, Subscription, Task, Window,
    base::input::{InputEvent, InputState},
    component::input::{Input, InputContentType},
    div,
    prelude::*,
};
use platform::web_login::{PASSWORD_RECOVERY_URL, verify_captcha};

use crate::application;

use super::{AccountView, button};

pub(super) struct PasswordLogin {
    account: Entity<InputState>,
    password: Entity<InputState>,
    code: Entity<InputState>,
    phone: Option<PhoneStep>,
    pending: Option<(&'static str, Task<()>)>,
    _events: [Subscription; 3],
}

enum PhoneStep {
    Needed(PhoneChallenge),
    Sent(PhoneVerification),
}

impl PhoneStep {
    fn phone(&self) -> &PhoneChallenge {
        match self {
            Self::Needed(phone) => phone,
            Self::Sent(verification) => &verification.phone,
        }
    }
}

enum Action {
    SignIn(PasswordCredentials),
    SendCode(PhoneChallenge),
    VerifyCode(PhoneVerification, SmsCode),
}

enum Progress {
    SignedIn(Session),
    Phone(PhoneChallenge),
    Sent(PhoneVerification),
}

impl PasswordLogin {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AccountView>) -> Self {
        let account = cx.new(|cx| InputState::new(window, cx).placeholder("邮箱或手机号"));
        let password = cx.new(|cx| InputState::new(window, cx).placeholder("密码").masked(true));
        let code = cx.new(|cx| InputState::new(window, cx).placeholder("六位短信验证码"));
        let account_events = cx.subscribe_in(&account, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. })
                && view.password_idle()
                && view.login.password.phone.is_none()
            {
                view.login
                    .password
                    .password
                    .update(cx, |input, cx| input.focus(window, cx));
            }
        });
        let password_events = cx.subscribe_in(&password, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.submit_password(window, cx);
            }
        });
        let code_events = cx.subscribe_in(&code, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.verify_password_code(window, cx);
            }
        });
        Self {
            account,
            password,
            code,
            phone: None,
            pending: None,
            _events: [account_events, password_events, code_events],
        }
    }

    pub(super) fn reset(&mut self, window: &mut Window, cx: &mut Context<AccountView>) {
        self.pending = None;
        self.phone = None;
        self.clear_password(window, cx);
        self.code
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    fn clear_password(&self, window: &mut Window, cx: &mut Context<AccountView>) {
        self.password.update(cx, |input, cx| {
            input.set_masked(true, window, cx);
            input.set_value("", window, cx);
        });
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut Context<AccountView>) {
        self.account.update(cx, |input, cx| input.focus(window, cx));
    }

    pub(super) fn status(&self) -> Option<&'static str> {
        self.pending.as_ref().map(|(label, _)| *label)
    }
}

impl AccountView {
    fn password_idle(&self) -> bool {
        self.login.method == super::Method::Password
            && self.pending.is_none()
            && self.login.password.pending.is_none()
    }

    fn submit_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.password_idle() || self.login.password.phone.is_some() {
            return;
        }
        let login = &self.login.password;
        match PasswordCredentials::parse(
            login.account.read(cx).value().as_ref(),
            login.password.read(cx).value().as_ref(),
        ) {
            Ok(credentials) => {
                login.clear_password(window, cx);
                self.run_password(Action::SignIn(credentials), window, cx);
            }
            Err(error) => self.password_error(error, cx),
        }
    }

    fn send_password_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.password_idle() {
            return;
        }
        if let Some(step) = &self.login.password.phone {
            self.run_password(Action::SendCode(step.phone().clone()), window, cx);
        }
    }

    fn verify_password_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.password_idle() {
            return;
        }
        let login = &self.login.password;
        let Some(PhoneStep::Sent(verification)) = &login.phone else {
            return;
        };
        match SmsCode::parse(login.code.read(cx).value().as_ref()) {
            Ok(code) => {
                self.run_password(Action::VerifyCode(verification.clone(), code), window, cx)
            }
            Err(error) => self.password_error(error, cx),
        }
    }

    fn password_error(&mut self, error: AuthError, cx: &mut Context<Self>) {
        self.notice = Some(error.to_string());
        cx.notify();
    }

    fn run_password(&mut self, action: Action, window: &Window, cx: &mut Context<Self>) {
        self.notice = None;
        let label = match action {
            Action::SignIn(_) => "正在登录…",
            Action::SendCode(_) => "正在准备发送验证码…",
            Action::VerifyCode(..) => "正在验证短信验证码…",
        };
        let app = application(cx);
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = action.run(app, cx.background_executor().clone()).await;
            let _ = view.update_in(cx, |view, window, cx| {
                let login = &mut view.login.password;
                login.pending = None;
                match result {
                    Ok(Some(Progress::SignedIn(session))) => {
                        login.reset(window, cx);
                        if view.store_session(&session, cx) {
                            view.login.password.account.update(cx, |input, cx| {
                                input.set_value("", window, cx);
                            });
                        }
                    }
                    Ok(Some(Progress::Phone(phone))) => {
                        login.phone = Some(PhoneStep::Needed(phone));
                    }
                    Ok(Some(Progress::Sent(verification))) => {
                        login.phone = Some(PhoneStep::Sent(verification));
                        login
                            .code
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        cx.defer_in(window, |view, window, cx| {
                            if view.password_idle()
                                && matches!(view.login.password.phone, Some(PhoneStep::Sent(_)))
                            {
                                view.login
                                    .password
                                    .code
                                    .update(cx, |input, cx| input.focus(window, cx));
                            }
                        });
                        view.notice = Some("短信验证码已发送。".into());
                    }
                    Ok(None) => view.notice = Some("已取消安全验证。".into()),
                    Err(error) => view.notice = Some(error),
                }
                cx.notify();
            });
        });
        self.login.password.pending = Some((label, task));
        cx.notify();
    }

    pub(super) fn password_form(&self, busy: bool, cx: &Context<Self>) -> Div {
        let login = &self.login.password;
        let busy = busy || login.pending.is_some();
        let form = div().flex().flex_col().gap_3();
        if let Some(step) = &login.phone {
            let sent = matches!(step, PhoneStep::Sent(_));
            return form
                .child(format!(
                    "哔哩哔哩要求验证绑定手机号 {}",
                    step.phone().masked_number
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div().flex_1().child(
                                Input::new(&login.code)
                                    .disabled(busy || !sent)
                                    .accessibility_id("bilibili-password-sms-code"),
                            ),
                        )
                        .child(
                            button(
                                "send-password-code",
                                if sent {
                                    "重新发送"
                                } else {
                                    "发送验证码"
                                },
                                false,
                                busy,
                            )
                            .on_click(cx.listener(
                                |view, _, window, cx| view.send_password_code(window, cx),
                            )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(
                            button("cancel-password-code", "返回密码登录", false, false).on_click(
                                cx.listener(|view, _, window, cx| {
                                    view.login.password.reset(window, cx);
                                    view.login.password.focus(window, cx);
                                    view.notice = None;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            button("verify-password-code", "验证并登录", true, busy || !sent)
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.verify_password_code(window, cx)
                                })),
                        ),
                );
        }
        form.child(
            Input::new(&login.account)
                .disabled(busy)
                .accessibility_id("bilibili-password-account"),
        )
        .child(
            Input::new(&login.password)
                .when(!busy, |input| input.mask_toggle())
                .content_type(InputContentType::Password)
                .disabled(busy)
                .accessibility_id("bilibili-password-value"),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .child(
                    button("forgot-password", "找回密码", false, false)
                        .on_click(|_, _, cx| cx.open_url(PASSWORD_RECOVERY_URL)),
                )
                .child(
                    button("password-login", "登录", true, busy).on_click(
                        cx.listener(|view, _, window, cx| view.submit_password(window, cx)),
                    ),
                ),
        )
    }
}

impl Action {
    async fn run(
        self,
        app: Application,
        executor: BackgroundExecutor,
    ) -> Result<Option<Progress>, String> {
        match self {
            Self::SignIn(credentials) => {
                let first_app = app.clone();
                let (credentials, result) = executor
                    .spawn(async move {
                        let result = first_app
                            .authentication()
                            .login_with_password(&credentials, None);
                        (credentials, result)
                    })
                    .await;
                let outcome = match result.map_err(|error| error.to_string())? {
                    PasswordOutcome::Captcha(challenge) => {
                        let Some(captcha) = verify_captcha(challenge).await? else {
                            return Ok(None);
                        };
                        executor
                            .spawn(async move {
                                app.authentication()
                                    .login_with_password(&credentials, Some(&captcha))
                            })
                            .await
                            .map_err(|error| error.to_string())?
                    }
                    outcome => outcome,
                };
                match outcome {
                    PasswordOutcome::SignedIn(session) => Ok(Some(Progress::SignedIn(session))),
                    PasswordOutcome::Phone(phone) => Ok(Some(Progress::Phone(phone))),
                    PasswordOutcome::Captcha(_) => Err("安全验证未通过，请重新登录。".into()),
                }
            }
            Self::SendCode(phone) => {
                let prepare = app.clone();
                let challenge = executor
                    .spawn(async move { prepare.authentication().phone_captcha() })
                    .await
                    .map_err(|error| error.to_string())?;
                let Some(proof) = verify_captcha(challenge).await? else {
                    return Ok(None);
                };
                executor
                    .spawn(async move { app.authentication().send_phone_code(phone, &proof) })
                    .await
                    .map(|verification| Some(Progress::Sent(verification)))
                    .map_err(|error| error.to_string())
            }
            Self::VerifyCode(verification, code) => executor
                .spawn(async move { app.authentication().verify_phone_code(&verification, &code) })
                .await
                .map(|session| Some(Progress::SignedIn(session)))
                .map_err(|error| error.to_string()),
        }
    }
}
