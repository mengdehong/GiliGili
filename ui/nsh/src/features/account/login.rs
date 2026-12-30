use super::*;
use account::LoginAction;
use app_core::accounts::auth::{
    AuthError,
    native::{
        Attempt, CaptchaChallenge, PasswordCredentials, PhoneChallenge, SmsCode, SmsRequest, Step,
        Ticket,
    },
};
use ui_nsh_widgets::icons::Brand;
use ui_nsh_widgets::login::{self, FieldEvent, Fields, Item, Manual, Method, Qr};
use ui_nsh_widgets::tokens::ControlContext;

struct Challenge {
    attempt: Attempt,
    captcha: CaptchaChallenge,
}

#[derive(Clone, Copy)]
pub(super) struct Form {
    fields: Fields,
    phone: Stored<Option<PhoneChallenge>>,
    ticket: Stored<Option<Ticket>>,
    challenge: Stored<Option<Challenge>>,
    work: Task,
    timer: Task,
    scroll: ElementRef,
}

impl std::ops::Deref for Form {
    type Target = Fields;
    fn deref(&self) -> &Fields {
        &self.fields
    }
}
impl Form {
    pub(super) fn new() -> Self {
        Self {
            fields: Fields::new(Method::Sms),
            phone: stored(None),
            ticket: stored(None),
            challenge: stored(None),
            work: Task::new(),
            timer: Task::new(),
            scroll: element_ref(),
        }
    }

    fn blur(self) {
        self.country_input.blur();
        self.account_input.blur();
        self.secret_input.blur();
    }

    pub(super) fn hide_sensitive(self) {
        self.reveal.set(false);
    }

    fn reset(self) {
        self.work.cancel();
        self.editing.set(None);
        self.challenge.replace(None);
        self.phone.replace(None);
        self.ticket.replace(None);
        self.secret.set(String::new());
        self.reveal.set(false);
    }

    pub(super) fn close(self) {
        self.reset();
        self.account.set(String::new());
        self.agreed.set(false);
    }

    fn countdown(self) {
        let end = nsh_core::time::now() + Duration::from_secs(60);
        self.timer.start(async move {
            loop {
                let left = end
                    .saturating_duration_since(nsh_core::time::now())
                    .as_secs_f32()
                    .ceil() as u64;
                self.cooldown.set(left);
                if left == 0 {
                    break;
                }
                timer(Duration::from_secs(1)).await;
            }
        });
    }
}

impl AccountPage {
    fn password_input(self) -> bool {
        self.form.method.get_untracked() == Method::Password
            && self.mode.with_untracked(|m| m.phone_confirm().is_none())
    }

    pub(super) fn step_back_native(self, step: NativeStep) -> bool {
        let f = self.form;
        match step {
            NativeStep::Captcha { phone_confirm } => {
                f.challenge.replace(None);
                self.mode.set(AccountMode::Login(LoginState::Native(
                    match phone_confirm {
                        Some(masked) => NativeStep::PhoneConfirm(masked),
                        None => NativeStep::Input,
                    },
                )));
                true
            }
            NativeStep::PhoneConfirm(_) => {
                f.reset();
                f.method.set(Method::Password);
                f.item.set(Item::Password);
                self.mode
                    .set(AccountMode::Login(LoginState::Native(NativeStep::Input)));
                true
            }
            NativeStep::Input | NativeStep::Sending { .. } | NativeStep::Submitting { .. } => false,
        }
    }

    pub(super) fn select_method(self, method: Method) {
        let f = self.form;
        if self.mode.with_untracked(AccountMode::is_busy) {
            return;
        }
        let method = if self.shell.tv { Method::Qr } else { method };
        self.stop_qr();
        f.reset();
        f.method.set(method);
        f.item.set(if self.shell.tv {
            Item::Refresh
        } else {
            method.item()
        });
        self.message.set(String::new());
        if method == Method::Qr {
            self.begin_qr();
        } else {
            self.mode
                .set(AccountMode::Login(LoginState::Native(NativeStep::Input)));
            if method == Method::Sms && f.account.get_untracked().contains('@') {
                f.account.set(String::new());
            }
        }
    }

    fn wide_login(self) -> bool {
        let ctx = self.shell.ui_ctx.get();
        ctx.is_tablet() && self.rail.content_width(ctx) >= 680.
    }

    fn manual(self) {
        if self.form.method.get_untracked() == Method::Qr {
            self.select_method(Method::Sms);
        }
    }

    fn send(self) -> Result<LoginAction, AuthError> {
        let f = self.form;
        let attempt = match f.phone.with(|p| p.clone()) {
            Some(phone) => Attempt::Confirm(phone),
            None => Attempt::Sms(SmsRequest::new(
                &f.country.get_untracked(),
                &f.account.get_untracked(),
            )?),
        };
        Ok(LoginAction::Start(attempt, None))
    }

    fn submit(self) -> Result<LoginAction, String> {
        let f = self.form;
        let secret = f.secret.get_untracked();
        if self.password_input() {
            let password = PasswordCredentials::parse(&f.account.get_untracked(), &secret)
                .map_err(|e| e.to_string())?;
            return Ok(LoginAction::Start(Attempt::Password(password), None));
        }
        let ticket = f.ticket.with(|t| t.clone()).ok_or("请先获取短信验证码。")?;
        let code = SmsCode::parse(&secret).map_err(|e| e.to_string())?;
        Ok(LoginAction::Verify(ticket, code))
    }

    fn run_login(self, action: LoginAction) {
        let f = self.form;
        let current = self.mode.get_untracked();
        if current.is_busy() || lifecycle() != Lifecycle::Active || !current.is_login() {
            return;
        }
        let phone_confirm = current.phone_confirm();
        self.stop_qr();
        let step = if matches!(
            action,
            LoginAction::Start(Attempt::Sms(_) | Attempt::Confirm(_), _)
        ) {
            f.secret.set(String::new());
            self.message.set(String::new());
            NativeStep::Sending {
                phone_confirm: phone_confirm.clone(),
            }
        } else {
            f.blur();
            self.message.set("正在验证…".into());
            NativeStep::Submitting {
                phone_confirm: phone_confirm.clone(),
            }
        };
        self.mode.set(AccountMode::Login(LoginState::Native(step)));
        f.reveal.set(false);
        let client = self.shell.client.get();
        f.work.start(async move {
            let result = client
                .read(Priority::Interactive, move |app| {
                    account::authenticate(app, action).map_err(account_error)
                })
                .await;
            let unavailable = matches!(result, Ok(Step::Captcha(..)))
                && (self.shell.ui_ctx.get_untracked().is_apple_tv() || !web_view_available().await);
            let restore_step = || match phone_confirm.clone() {
                Some(masked) => NativeStep::PhoneConfirm(masked),
                None => NativeStep::Input,
            };
            match result {
                Ok(Step::Captcha(captcha, attempt)) => {
                    if unavailable {
                        self.mode
                            .set(AccountMode::Login(LoginState::Native(restore_step())));
                        self.message
                            .set("此设备无法显示安全验证，请改用扫码登录。".into());
                        return;
                    }
                    f.blur();
                    f.challenge.replace(Some(Challenge { captcha, attempt }));
                    self.message.set(String::new());
                    self.mode.set(AccountMode::Login(LoginState::Native(
                        NativeStep::Captcha { phone_confirm },
                    )));
                }
                Ok(Step::Phone(phone)) => {
                    f.secret.set(String::new());
                    let masked = phone.masked_number.clone();
                    f.phone.replace(Some(phone));
                    f.ticket.replace(None);
                    f.item.set(Item::Send);
                    self.mode.set(AccountMode::Login(LoginState::Native(
                        NativeStep::PhoneConfirm(masked),
                    )));
                    self.message.set("请验证绑定的手机号。".into());
                }
                Ok(Step::Sent(ticket)) => {
                    f.ticket.replace(Some(ticket));
                    f.countdown();
                    self.mode
                        .set(AccountMode::Login(LoginState::Native(restore_step())));
                    self.message.set("短信已发送，请输入验证码。".into());
                    if !self.shell.ui_ctx.get_untracked().is_phone()
                        && lifecycle() == Lifecycle::Active
                    {
                        f.item.set(Item::Secret);
                        f.secret_input.focus();
                    }
                }
                Ok(Step::SignedIn(session)) => {
                    f.secret.set(String::new());
                    let request = self.login_request();
                    self.save(move |app| account::save_login(app, request, session));
                }
                Err(error) => {
                    self.mode
                        .set(AccountMode::Login(LoginState::Native(restore_step())));
                    self.message.set(message(&error));
                }
            }
        });
    }

    fn activate_login(self, item: Item) {
        let f = self.form;
        if self.mode.with_untracked(AccountMode::is_busy) {
            return;
        }
        if !matches!(item, Item::Qr | Item::Refresh | Item::Sms | Item::Password) {
            self.manual();
        }
        f.item.set(item);
        match item {
            Item::Qr | Item::Refresh => self.select_method(Method::Qr),
            Item::Sms if f.method.get_untracked() != Method::Sms => self.select_method(Method::Sms),
            Item::Password if !self.password_input() => self.select_method(Method::Password),
            Item::Sms | Item::Password | Item::Cookie => {}
            Item::Country => f.country_input.focus(),
            Item::Account => f.account_input.focus(),
            Item::Secret => f.secret_input.focus(),
            Item::Reveal => f.reveal.set(!f.reveal.get_untracked()),
            Item::Agree => {
                f.agreed.set(!f.agreed.get_untracked());
                self.message.set(String::new());
            }
            Item::Submit | Item::Send => {
                if !f.agreed.get_untracked() {
                    self.message
                        .set("请先阅读并同意用户协议和隐私政策。".into());
                    f.item.set(Item::Agree);
                    return;
                }
                let action = if item == Item::Send {
                    if f.cooldown.get_untracked() > 0 {
                        return;
                    }
                    self.send().map_err(|e| e.to_string())
                } else {
                    self.submit()
                };
                match action {
                    Ok(action) => self.run_login(action),
                    Err(error) => self.message.set(error),
                }
            }
            Item::Terms | Item::Privacy => {
                let (title, url) = if item == Item::Terms {
                    (
                        "用户协议",
                        "https://www.bilibili.com/blackboard/account-useragreement.html",
                    )
                } else {
                    (
                        "隐私政策",
                        "https://www.bilibili.com/blackboard/privacy-h5.html",
                    )
                };
                if self.shell.ui_ctx.get_untracked().is_tv() {
                    self.message.set(format!("请在手机浏览器打开 {url}"));
                    return;
                }
                self.shell.open_web(
                    crate::features::web::WebRequest::anonymous(url)
                        .title(title)
                        .on_error(move |msg| self.message.set(msg.to_owned())),
                );
            }
        }
    }

    pub(super) fn login_key(self, key: &str) {
        let f = self.form;
        if self.mode.with_untracked(AccountMode::is_busy) {
            return;
        }
        if self.shell.tv {
            f.item.set(Item::Refresh);
            if key == "ok" {
                self.activate_login(Item::Refresh);
            }
            return;
        }
        let confirming_phone = self.mode.with_untracked(|m| m.phone_confirm().is_some());
        let password_input = self.password_input();
        let mut items = self.methods().map(Method::item).to_vec();
        if f.method.get_untracked() == Method::Qr {
            items.push(Item::Refresh);
        }
        if f.method.get_untracked() != Method::Qr || self.wide_login() {
            if !confirming_phone {
                if !password_input {
                    items.push(Item::Country);
                }
                items.push(Item::Account);
            }
            items.extend([
                Item::Secret,
                if password_input {
                    Item::Reveal
                } else {
                    Item::Send
                },
                Item::Agree,
                Item::Terms,
                Item::Privacy,
                Item::Submit,
            ]);
        }
        let at = items
            .iter()
            .position(|&i| i == f.item.get_untracked())
            .unwrap_or(0);
        let target = match (key, items[at]) {
            ("down", Item::Qr | Item::Sms | Item::Password) => match f.method.get_untracked() {
                Method::Qr => Item::Refresh,
                _ if confirming_phone => Item::Secret,
                _ => Item::Account,
            },
            ("up", Item::Refresh | Item::Country | Item::Account) => {
                f.method.get_untracked().item()
            }
            ("down", Item::Country | Item::Account) => Item::Secret,
            ("up", Item::Secret | Item::Send | Item::Reveal) if confirming_phone => Item::Password,
            ("up", Item::Secret | Item::Send | Item::Reveal) => Item::Account,
            ("down", Item::Secret | Item::Send | Item::Reveal) => Item::Agree,
            ("up", Item::Agree | Item::Terms | Item::Privacy) => Item::Secret,
            ("down", Item::Agree | Item::Terms | Item::Privacy) => Item::Submit,
            ("up", Item::Submit) => Item::Agree,
            ("left" | "up" | "shiftTab", _) => items[at.saturating_sub(1)],
            ("right" | "down" | "tab", _) => items[(at + 1).min(items.len() - 1)],
            ("ok", item) => return self.activate_login(item),
            _ => return,
        };
        f.blur();
        f.item.set(target);
        match target {
            Item::Qr | Item::Sms | Item::Password => f.scroll.scroll_to_offset(px(0.), false),
            Item::Submit => f.scroll.scroll_to_end(false),
            _ => {}
        }
    }

    fn methods(self) -> [Method; 3] {
        if self.shell.ui_ctx.get_untracked().is_phone() {
            [Method::Sms, Method::Password, Method::Qr]
        } else {
            [Method::Qr, Method::Sms, Method::Password]
        }
    }

    fn tabs(self) -> View {
        let f = self.form;
        let modes = self.methods();
        login::tabs(
            self.shell.ui_ctx,
            &modes,
            f.method,
            move || !self.mode.with(AccountMode::is_busy),
            move |m| self.shell.keys.get() && f.item.get() == m.item(),
            move |m| {
                self.shell.note_touch_input();
                self.activate_login(m.item())
            },
        )
    }
    fn fields(self) -> View {
        Manual {
            ctx: computed(move || self.shell.ui_ctx.get().controls()),
            form: self.form.fields,
            phone_confirm: computed(move || self.mode.with(AccountMode::phone_confirm)),
            progress: computed(move || self.mode.with(AccountMode::progress)),
            message: self.message,
            keys: self.shell.keys,
            event: move |event| match event {
                FieldEvent::Activate(item) => self.activate_login(item),
                FieldEvent::Manual => self.manual(),
                FieldEvent::Touch => self.shell.note_touch_input(),
                FieldEvent::InvalidateTicket => {
                    self.form.ticket.replace(None);
                    if self.mode.with_untracked(AccountMode::progress) == Progress::Sending {
                        self.form.work.cancel();
                        self.mode
                            .set(AccountMode::Login(LoginState::Native(NativeStep::Input)));
                    }
                }
            },
        }
        .fields()
    }
    fn login_header(self, brand: Brand) -> View {
        let ctx = self.shell.ui_ctx;
        view().items_center().child(dynamic(move || {
            let ctx = ctx.get();
            let size = if ctx.content_height() < 630. {
                40.
            } else if ctx.is_tv() {
                48.
            } else {
                80.
            };
            brand.login(size)
        }))
    }

    fn login_qr(self) -> View {
        let ctx = self.shell.ui_ctx;
        login::qr_panel(
            ctx,
            move || match self.mode.get() {
                AccountMode::Login(LoginState::Qr(QrStage::Waiting)) => self
                    .image
                    .get()
                    .map(Qr::Ready)
                    .unwrap_or_else(|| Qr::Error("无法绘制登录二维码".into())),
                AccountMode::Login(LoginState::Qr(QrStage::Preparing)) => Qr::Loading,
                AccountMode::Login(LoginState::Qr(QrStage::Scanned)) => Qr::Scanned,
                AccountMode::Login(LoginState::Qr(QrStage::Expired)) => Qr::Expired,
                AccountMode::Saving => Qr::Saving,
                AccountMode::Directory { .. }
                | AccountMode::Authorize
                | AccountMode::Login(LoginState::Qr(QrStage::Idle) | LoginState::Native(_)) => {
                    Qr::Error(self.message.get())
                }
            },
            move || {
                let ctx = ctx.get();
                (ctx.content_height() - 282.).clamp(154., if ctx.is_tv() { 300. } else { 216. })
            },
            move || self.shell.keys.get() && self.form.item.get() == Item::Refresh,
            move || {
                self.shell.note_touch_input();
                self.activate_login(Item::Refresh);
            },
        )
    }

    pub(super) fn login_view(self) -> impl IntoElement {
        let brand = Brand::refract();
        let f = self.form;
        let ctx = self.shell.ui_ctx;
        let in_captcha = move || self.mode.with(AccountMode::is_captcha);
        let expanded = move || self.wide_login() && f.method.get() == Method::Qr;
        let top = move || {
            let c = ctx.get();
            let h = c.content_height() - keyboard_height().0;
            if c.is_tv() {
                ((h - 610.) * 0.4).max(0.)
            } else if h < 630. {
                6.
            } else {
                ((h - 632.) * 0.32).clamp(8., 120.)
            }
        };
        let body = crate::kit::tabs::phone_swipe_tabs(self.shell, move |swipe| {
            if let Some(method) = swipe.neighbor(self.methods(), f.method.get_untracked()) {
                self.activate_login(method.item());
            }
        });
        body.flex_1()
            .pan_enabled(move || !self.mode.with(AccountMode::is_busy))
            .min_h_0()
            .pb(move || px(ctx.get().overscan_padding().bottom + keyboard_height().0))
            .pr(move || px(ctx.get().overscan_padding().right))
            .child(when(
                move || !in_captcha(),
                move || {
                    scroll()
                        .flex_1()
                        .element_ref(&f.scroll)
                        .keyboard_taps(KeyboardTaps::Handled)
                        .child(
                            view()
                                .w_full()
                                .items_center()
                                .gap(move || {
                                    px(if ctx.get().content_height() < 630. || ctx.get().is_tv() {
                                        12.
                                    } else {
                                        24.
                                    })
                                })
                                .px(move || {
                                    px(if self.rail.content_width(ctx.get()) < 360. {
                                        14.
                                    } else {
                                        24.
                                    })
                                })
                                .pt(move || px(top()))
                                .pb(px(20.))
                                .child(when(
                                    move || keyboard_height().0 == 0.,
                                    move || self.login_header(brand),
                                ))
                                .child((!self.shell.tv).then(|| self.tabs()))
                                .child(
                                    view()
                                        .flex_row()
                                        .w_full()
                                        .max_w(px(820.))
                                        .justify_center()
                                        .items_center()
                                        .gap(move || px(if expanded() { 32. } else { 0. }))
                                        .child(when(
                                            move || self.shell.tv || f.method.get() == Method::Qr,
                                            move || self.login_qr(),
                                        ))
                                        .child(when(expanded, || {
                                            view().w(px(1.)).h(px(236.)).bg(tokens::hairline)
                                        }))
                                        .child(when(
                                            move || {
                                                !self.shell.tv
                                                    && (self.wide_login()
                                                        || f.method.get() != Method::Qr)
                                            },
                                            move || self.fields(),
                                        )),
                                ),
                        )
                },
            ))
            .child(when(
                move || !self.shell.tv && in_captcha(),
                move || self.captcha_view(),
            ))
    }
}

#[derive(Deserialize)]
struct Answer {
    geetest_challenge: String,
    geetest_validate: String,
    geetest_seccode: String,
}

impl AccountPage {
    fn captcha_view(self) -> impl IntoElement {
        let f = self.form;
        let page = f
            .challenge
            .with(|c| c.as_ref().map(|c| captcha_page(&c.captcha)))
            .unwrap_or_default();
        let fail = move || {
            if let AccountMode::Login(LoginState::Native(step @ NativeStep::Captcha { .. })) =
                self.mode.get_untracked()
            {
                self.step_back_native(step);
                self.message
                    .set("安全验证未完成，请重试或改用扫码登录。".into());
            }
        };
        spawn(async move {
            timer(Duration::from_secs(180)).await;
            fail();
        });
        web_view_html(page, None)
            .test_id("login-captcha")
            .flex_1()
            .incognito(true)
            .allow_navigation([] as [&str; 0])
            .on_error(move |_: &str| fail())
            .on_message(move |data: &str| {
                if data.len() > 4096 || lifecycle() != Lifecycle::Active {
                    return fail();
                }
                let Ok(answer) = serde_json::from_str::<Answer>(data) else {
                    return fail();
                };
                let Some(challenge) = f.challenge.replace(None) else {
                    return;
                };
                let Ok(proof) = challenge.captcha.solve(
                    answer.geetest_challenge,
                    answer.geetest_validate,
                    answer.geetest_seccode,
                ) else {
                    return fail();
                };
                let phone_confirm = self.mode.with_untracked(AccountMode::phone_confirm);
                self.mode.set(AccountMode::Login(LoginState::Native(
                    match phone_confirm {
                        Some(masked) => NativeStep::PhoneConfirm(masked),
                        None => NativeStep::Input,
                    },
                )));
                self.run_login(LoginAction::Start(challenge.attempt, Some(proof)));
            })
    }
}

fn captcha_page(challenge: &CaptchaChallenge) -> String {
    format!(
        r#"<!doctype html><html lang="zh-CN"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline' https://*.geetest.com; connect-src https://*.geetest.com; style-src 'unsafe-inline' https://*.geetest.com; img-src data: blob: https://*.geetest.com; font-src https://*.geetest.com; frame-src https://*.geetest.com; base-uri 'none'; form-action 'none'">
<style>body{{margin:0;display:grid;place-items:center;height:100vh;font:16px system-ui;background:white;color:#292929}}</style>
<body>请完成安全验证
<script>
const fail=()=>window.nsh.postMessage('failed');
const timer=setTimeout(fail,20000);
</script>
<script src="https://static.geetest.com/static/js/gt.0.5.0.js" onerror="fail()"></script>
<script>
initGeetest({{gt:"{}",challenge:"{}",offline:false,new_captcha:true,product:"bind",https:true,protocol:"https://"}},captcha=>{{
captcha.onReady(()=>{{clearTimeout(timer);captcha.verify()}});
captcha.onSuccess(()=>window.nsh.postMessage(JSON.stringify(captcha.getValidate())));
captcha.onError(fail);
captcha.onClose(fail);
}});
</script></body></html>"#,
        challenge.gt(),
        challenge.challenge()
    )
}
