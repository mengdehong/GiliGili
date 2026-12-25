use super::*;
use account::LoginAction;
use app_core::accounts::auth::{
    AuthError,
    native::{
        Attempt, CaptchaChallenge, PasswordCredentials, PhoneChallenge, SmsCode, SmsRequest, Step,
        Ticket,
    },
};
use ui_nsh_widgets::login::{self, FieldEvent, Fields, Item, Manual, Method, Qr};
use ui_nsh_widgets::tokens::ControlContext;

struct Challenge {
    attempt: Attempt,
    captcha: CaptchaChallenge,
}

#[derive(Clone, Copy)]
pub(super) struct Form {
    fields: Fields,
    pub(super) open: Signal<bool>,
    phone: Stored<Option<PhoneChallenge>>,
    ticket: Stored<Option<Ticket>>,
    challenge: Stored<Option<Challenge>>,
    captcha: Signal<bool>,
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
            open: signal(false),
            phone: stored(None),
            ticket: stored(None),
            challenge: stored(None),
            captcha: signal(false),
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
        self.captcha.set(false);
        self.busy.set(false);
        self.phone.replace(None);
        self.masked.set(String::new());
        self.ticket.replace(None);
        self.secret.set(String::new());
        self.reveal.set(false);
    }

    pub(super) fn close(self) {
        self.reset();
        self.open.set(false);
        self.account.set(String::new());
        self.agreed.set(false);
    }

    pub(super) fn back(self) -> bool {
        if self.captcha.get_untracked() {
            self.challenge.replace(None);
            self.captcha.set(false);
        } else if !self.masked.get_untracked().is_empty() {
            self.reset();
            self.method.set(Method::Password);
            self.item.set(Item::Password);
        } else {
            return false;
        }
        true
    }

    fn countdown(self) {
        let end = Instant::now() + Duration::from_secs(60);
        self.timer.start(async move {
            loop {
                let left = end
                    .saturating_duration_since(Instant::now())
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

impl<C: Fn() + Copy + 'static> AccountPage<C> {
    pub(super) fn select_method(self, method: Method) {
        let f = self.form;
        if self.phase.get_untracked() == Phase::Saving || f.busy.get_untracked() {
            return;
        }
        self.stop_qr();
        f.reset();
        f.method.set(method);
        f.item.set(method.item());
        self.message.set(String::new());
        if method == Method::Qr {
            self.begin_qr();
        } else if method == Method::Sms && f.account.get_untracked().contains('@') {
            f.account.set(String::new());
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
        if f.password() {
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
        if f.busy.get_untracked()
            || lifecycle() != Lifecycle::Active
            || self.phase.get_untracked() == Phase::Saving
            || !f.open.get_untracked()
        {
            return;
        }
        self.stop_qr();
        f.blur();
        f.busy.set(true);
        f.reveal.set(false);
        self.message.set("正在验证…".into());
        let client = self.shell.client.get();
        f.work.start(async move {
            let result = client
                .read(Priority::Interactive, move |app| {
                    account::authenticate(app, action).map_err(account_error)
                })
                .await;
            let unavailable = matches!(result, Ok(Step::Captcha(..)))
                && (self.shell.ui_ctx.get_untracked().is_apple_tv() || !web_view_available().await);
            f.busy.set(false);
            match result {
                Ok(Step::Captcha(captcha, attempt)) => {
                    if unavailable {
                        self.message
                            .set("此设备无法显示安全验证，请改用扫码登录。".into());
                        return;
                    }
                    f.challenge.replace(Some(Challenge { captcha, attempt }));
                    self.message.set(String::new());
                    f.captcha.set(true);
                }
                Ok(Step::Phone(phone)) => {
                    f.secret.set(String::new());
                    f.masked.set(phone.masked_number.clone());
                    f.phone.replace(Some(phone));
                    f.ticket.replace(None);
                    f.item.set(Item::Send);
                    self.message.set("请验证绑定的手机号。".into());
                }
                Ok(Step::Sent(ticket)) => {
                    f.ticket.replace(Some(ticket));
                    f.secret.set(String::new());
                    f.countdown();
                    f.item.set(Item::Secret);
                    self.message.set("短信已发送，请输入验证码。".into());
                    if lifecycle() == Lifecycle::Active {
                        f.secret_input.focus();
                    }
                }
                Ok(Step::SignedIn(session)) => {
                    f.secret.set(String::new());
                    let request = self.login_request();
                    self.save(move |app| account::save_login(app, request, session));
                }
                Err(error) => self.message.set(message(&error)),
            }
        });
    }

    fn activate_login(self, item: Item) {
        let f = self.form;
        if f.busy.get_untracked()
            || self.phase.get_untracked() == Phase::Saving
            || f.captcha.get_untracked()
        {
            return;
        }
        if !matches!(item, Item::Qr | Item::Refresh | Item::Sms | Item::Password) {
            self.manual();
        }
        f.item.set(item);
        match item {
            Item::Qr | Item::Refresh => self.select_method(Method::Qr),
            Item::Sms if f.method.get_untracked() != Method::Sms => self.select_method(Method::Sms),
            Item::Password if !f.password() => self.select_method(Method::Password),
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
                let url = if item == Item::Terms {
                    "https://www.bilibili.com/blackboard/account-useragreement.html"
                } else {
                    "https://www.bilibili.com/blackboard/privacy-h5.html"
                };
                if self.shell.ui_ctx.get_untracked().is_tv() {
                    self.message.set(format!("请在手机浏览器打开 {url}"));
                    return;
                }
                spawn(async move {
                    if !open_url(url).await {
                        self.message.set("无法打开浏览器。".into());
                    }
                });
            }
        }
    }

    pub(super) fn login_key(self, key: &str) {
        let f = self.form;
        if f.captcha.get_untracked() || f.busy.get_untracked() {
            return;
        }
        let mut items = self.methods().map(Method::item).to_vec();
        if f.method.get_untracked() == Method::Qr {
            items.push(Item::Refresh);
        }
        if f.method.get_untracked() != Method::Qr || self.wide_login() {
            if f.masked.get_untracked().is_empty() {
                if !f.password() {
                    items.push(Item::Country);
                }
                items.push(Item::Account);
            }
            items.extend([
                Item::Secret,
                if f.password() {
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
                _ if !f.masked.get_untracked().is_empty() => Item::Secret,
                _ => Item::Account,
            },
            ("up", Item::Refresh | Item::Country | Item::Account) => {
                f.method.get_untracked().item()
            }
            ("down", Item::Country | Item::Account) => Item::Secret,
            ("up", Item::Secret | Item::Send | Item::Reveal)
                if !f.masked.get_untracked().is_empty() =>
            {
                Item::Password
            }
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
            move || !f.busy.get() && self.phase.get() != Phase::Saving,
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
            message: self.message,
            keys: self.shell.keys,
            saving: computed(move || self.phase.get() == Phase::Saving),
            event: move |event| match event {
                FieldEvent::Activate(item) => self.activate_login(item),
                FieldEvent::Manual => self.manual(),
                FieldEvent::Touch => self.shell.note_touch_input(),
                FieldEvent::InvalidateTicket => {
                    self.form.ticket.replace(None);
                }
            },
        }
        .fields()
    }
    fn login_header(self) -> View {
        let ctx = self.shell.ui_ctx;
        view().items_center().child(dynamic(move || {
            let ctx = ctx.get();
            let size = if ctx.content_height() >= 630. && !ctx.is_tv() {
                84.
            } else {
                40.
            };
            icon(BRAND_MARK, size, || tokens::INK.rgba())
        }))
    }

    fn login_qr(self) -> View {
        let ctx = self.shell.ui_ctx;
        login::qr_panel(
            ctx,
            move || match self.phase.get() {
                Phase::Waiting => self
                    .image
                    .get()
                    .map(Qr::Ready)
                    .unwrap_or_else(|| Qr::Error("无法绘制登录二维码".into())),
                Phase::Preparing => Qr::Loading,
                Phase::Scanned => Qr::Scanned,
                Phase::Expired => Qr::Expired,
                Phase::Saving => Qr::Saving,
                Phase::Idle => Qr::Error(self.message.get()),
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
            None::<fn()>,
        )
    }

    pub(super) fn login_view(self) -> impl IntoElement {
        let f = self.form;
        let ctx = self.shell.ui_ctx;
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
        view()
            .flex_1()
            .min_h_0()
            .pb(move || px(ctx.get().overscan_padding().bottom + keyboard_height().0))
            .pr(move || px(ctx.get().overscan_padding().right))
            .child(when(
                move || !f.captcha.get(),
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
                                    move || self.login_header(),
                                ))
                                .child(self.tabs())
                                .child(
                                    view()
                                        .flex_row()
                                        .w_full()
                                        .max_w(px(820.))
                                        .justify_center()
                                        .items_center()
                                        .gap(move || px(if expanded() { 32. } else { 0. }))
                                        .child(when(
                                            move || f.method.get() == Method::Qr,
                                            move || self.login_qr(),
                                        ))
                                        .child(when(expanded, || {
                                            view().w(px(1.)).h(px(236.)).bg(tokens::hairline)
                                        }))
                                        .child(when(
                                            move || {
                                                self.wide_login() || f.method.get() != Method::Qr
                                            },
                                            move || self.fields(),
                                        )),
                                ),
                        )
                },
            ))
            .child(when(move || f.captcha.get(), move || self.captcha_view()))
    }
}

#[derive(Deserialize)]
struct Answer {
    geetest_challenge: String,
    geetest_validate: String,
    geetest_seccode: String,
}

impl<C: Fn() + Copy + 'static> AccountPage<C> {
    fn captcha_view(self) -> impl IntoElement {
        let f = self.form;
        let page = f
            .challenge
            .with(|c| c.as_ref().map(|c| captcha_page(&c.captcha)))
            .unwrap_or_default();
        let fail = move || {
            if f.captcha.get_untracked() {
                f.back();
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
                f.captcha.set(false);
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
