use super::*;
use crate::kit::{
    controls::{ButtonVariant, button},
    search::search_field,
};
use account::LoginAction;
use app_core::accounts::auth::{
    AuthError,
    native::{
        Attempt, CaptchaChallenge, PasswordCredentials, PhoneChallenge, SmsCode, SmsRequest, Step,
        Ticket,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Method {
    Sms,
    Password,
    Qr,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Sms,
    Password,
    Qr,
    Country,
    Account,
    Secret,
    Send,
    Reveal,
    Agree,
    Submit,
    Terms,
    Privacy,
    Recover,
    Refresh,
}

struct Challenge {
    attempt: Attempt,
    captcha: CaptchaChallenge,
}

#[derive(Clone, Copy)]
pub(super) struct Form {
    pub(super) open: Signal<bool>,
    method: Signal<Method>,
    item: Signal<Item>,
    country: Signal<String>,
    account: Signal<String>,
    secret: Signal<String>,
    reveal: Signal<bool>,
    agreed: Signal<bool>,
    masked: Signal<String>,
    phone: Stored<Option<PhoneChallenge>>,
    ticket: Stored<Option<Ticket>>,
    challenge: Stored<Option<Challenge>>,
    captcha: Signal<bool>,
    busy: Signal<bool>,
    cooldown: Signal<u64>,
    work: Task,
    timer: Task,
    country_input: ElementRef,
    account_input: ElementRef,
    secret_input: ElementRef,
    scroll: ElementRef,
}

impl Form {
    pub(super) fn new() -> Self {
        Self {
            open: signal(false),
            method: signal(Method::Sms),
            item: signal(Item::Sms),
            country: signal("86".into()),
            account: signal(String::new()),
            secret: signal(String::new()),
            reveal: signal(false),
            agreed: signal(false),
            masked: signal(String::new()),
            phone: stored(None),
            ticket: stored(None),
            challenge: stored(None),
            captcha: signal(false),
            busy: signal(false),
            cooldown: signal(0),
            work: Task::new(),
            timer: Task::new(),
            country_input: element_ref(),
            account_input: element_ref(),
            secret_input: element_ref(),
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

    fn password(self) -> bool {
        self.method.get() == Method::Password && self.masked.get().is_empty()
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
        f.item.set(match method {
            Method::Qr => Item::Qr,
            Method::Sms => Item::Sms,
            Method::Password => Item::Password,
        });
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
                    self.save(move |app| account::save_login(app, LoginRequest::Add, session));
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
            Item::Sms | Item::Password => {}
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
            Item::Terms | Item::Privacy | Item::Recover => {
                let url = match item {
                    Item::Terms => "https://www.bilibili.com/blackboard/account-useragreement.html",
                    Item::Privacy => "https://www.bilibili.com/blackboard/privacy-h5.html",
                    _ => "https://passport.bilibili.com/pc/passport/findPassword",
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
        let mut items = self.methods().map(|(item, _, _)| item).to_vec();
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
                Item::Submit,
                Item::Terms,
                Item::Privacy,
            ]);
            if f.password() {
                items.push(Item::Recover);
            }
        }
        let at = items
            .iter()
            .position(|&i| i == f.item.get_untracked())
            .unwrap_or(0);
        let next = match key {
            "down" if at < 3 => 3,
            "up" if at == 3 => self
                .methods()
                .iter()
                .position(|(_, _, method)| *method == f.method.get_untracked())
                .unwrap_or(0),
            "left" | "up" | "shiftTab" => at.saturating_sub(1),
            "right" | "down" | "tab" => (at + 1).min(items.len() - 1),
            "ok" => return self.activate_login(items[at]),
            _ => return,
        };
        f.blur();
        f.item.set(items[next]);
        if next < 4 {
            f.scroll.scroll_to_offset(px(0.), false);
        }
        if next >= items.len().saturating_sub(4) {
            f.scroll.scroll_to_end(false);
        }
    }

    fn methods(self) -> [(Item, &'static str, Method); 3] {
        let sms = (Item::Sms, "短信登录", Method::Sms);
        let password = (Item::Password, "密码登录", Method::Password);
        let qr = (Item::Qr, "扫码登录", Method::Qr);
        if self.shell.ui_ctx.get_untracked().is_phone() {
            [sms, password, qr]
        } else {
            [qr, sms, password]
        }
    }

    fn login_button(
        self,
        item: Item,
        caption: impl IntoReactive<SharedString>,
        variant: ButtonVariant,
    ) -> View {
        let f = self.form;
        button(
            self.shell.ui_ctx,
            None,
            caption,
            variant,
            move || self.shell.keys.get() && f.item.get() == item,
            move || match item {
                Item::Qr => f.method.get() == Method::Qr,
                Item::Password => f.method.get() == Method::Password,
                Item::Sms => f.method.get() == Method::Sms,
                Item::Agree => f.agreed.get(),
                _ => false,
            },
            move || {
                !f.busy.get()
                    && self.phase.get() != Phase::Saving
                    && (item != Item::Send || f.cooldown.get() == 0)
            },
            move || {
                self.shell.note_touch_input();
                self.activate_login(item);
            },
        )
    }

    fn field(
        self,
        item: Item,
        placeholder: &'static str,
        value: Signal<String>,
        limit: u32,
        keyboard: KeyboardType,
    ) -> impl IntoElement {
        let f = self.form;
        let input = match item {
            Item::Country => f.country_input,
            Item::Account => f.account_input,
            _ => f.secret_input,
        };
        search_field(self.shell.ui_ctx, placeholder, limit, move || {
            f.item.get() == item
        })
        .element_ref(&input)
        .test_id(match item {
            Item::Country => "login-country",
            Item::Account => "login-account",
            _ => "login-secret",
        })
        .auto_capitalize(AutoCapitalize::None)
        .auto_correct(false)
        .select_text_on_focus(false)
        .keyboard_type(keyboard)
        .return_key_type(if item == Item::Secret {
            ReturnKeyType::Done
        } else {
            ReturnKeyType::Next
        })
        .masked(move || item == Item::Secret && f.password() && !f.reveal.get())
        .disabled(move || f.busy.get() || self.phase.get() == Phase::Saving)
        .value(move || value.get())
        .on_focus(move || {
            self.manual();
            f.item.set(item);
        })
        .on_change(move |s: &str| {
            if item != Item::Secret && value.get_untracked() != s {
                f.ticket.replace(None);
                if !f.password() {
                    f.secret.set(String::new());
                }
            }
            value.set(s.to_owned());
        })
        .on_submit(move |s: &str| {
            value.set(s.to_owned());
            self.activate_login(match item {
                Item::Country => Item::Account,
                Item::Account => Item::Secret,
                _ => Item::Submit,
            });
        })
    }

    fn fields(self) -> View {
        let f = self.form;
        let ctx = self.shell.ui_ctx;
        let password = computed(move || f.password());
        let row = || view().flex_row().items_center().gap(px(8.)).w_full();
        view()
            .flex_1()
            .min_w_0()
            .max_w(px(448.))
            .gap(px(14.))
            .child(when(
                move || !f.masked.get().is_empty(),
                move || {
                    text(move || format!("绑定手机  {}", f.masked.get()))
                        .text_color(rgb(tokens::INK))
                },
            ))
            .child(when(
                move || f.masked.get().is_empty(),
                move || {
                    row()
                        .child(when(
                            move || !password.get(),
                            move || {
                                view()
                                    .w(px(74.))
                                    .flex_row()
                                    .items_center()
                                    .child(text("+").text_color(rgb(tokens::MUTED)))
                                    .child(self.field(
                                        Item::Country,
                                        "区号",
                                        f.country,
                                        3,
                                        KeyboardType::Number,
                                    ))
                            },
                        ))
                        .child(dynamic(move || {
                            if password.get() {
                                self.field(
                                    Item::Account,
                                    "手机号或邮箱",
                                    f.account,
                                    254,
                                    KeyboardType::Email,
                                )
                            } else {
                                self.field(
                                    Item::Account,
                                    "手机号",
                                    f.account,
                                    15,
                                    KeyboardType::Number,
                                )
                            }
                        }))
                },
            ))
            .child(
                row()
                    .child(dynamic(move || {
                        if password.get() {
                            self.field(Item::Secret, "密码", f.secret, 256, KeyboardType::Default)
                        } else {
                            self.field(
                                Item::Secret,
                                "短信验证码",
                                f.secret,
                                6,
                                KeyboardType::Number,
                            )
                        }
                    }))
                    .child(when(
                        move || password.get(),
                        move || {
                            self.login_button(
                                Item::Reveal,
                                move || if f.reveal.get() { "隐藏" } else { "显示" },
                                ButtonVariant::Ghost,
                            )
                        },
                    ))
                    .child(when(
                        move || !password.get(),
                        move || {
                            self.login_button(
                                Item::Send,
                                move || match f.cooldown.get() {
                                    0 => "获取验证码".to_string(),
                                    left => format!("{left} 秒后重发"),
                                },
                                ButtonVariant::Outlined,
                            )
                            .test_id("login-send")
                        },
                    )),
            )
            .child(when(
                move || !password.get() && f.masked.get().is_empty(),
                move || {
                    text("未注册的手机号验证后将自动注册。")
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                        .text_color(rgb(tokens::MUTED))
                },
            ))
            .child(
                self.login_button(
                    Item::Agree,
                    move || {
                        if f.agreed.get() {
                            "☑  已同意用户协议和隐私政策"
                        } else {
                            "☐  同意用户协议和隐私政策"
                        }
                    },
                    ButtonVariant::Ghost,
                )
                .test_id("login-agree"),
            )
            .child(
                self.login_button(
                    Item::Submit,
                    move || {
                        if f.busy.get() {
                            "验证中…"
                        } else {
                            "登录"
                        }
                    },
                    ButtonVariant::Primary,
                )
                .test_id("login-submit")
                .h(px(46.)),
            )
            .child(
                row()
                    .justify_center()
                    .child(self.login_button(Item::Terms, "用户协议", ButtonVariant::Subtle))
                    .child(self.login_button(Item::Privacy, "隐私政策", ButtonVariant::Subtle)),
            )
            .child(when(
                move || password.get(),
                move || self.login_button(Item::Recover, "忘记密码", ButtonVariant::Subtle),
            ))
    }

    pub(super) fn login_view(self) -> impl IntoElement {
        let f = self.form;
        let ctx = self.shell.ui_ctx;
        view()
            .flex_1()
            .min_h_0()
            .pb(move || px(ctx.get().overscan_padding().bottom + keyboard_height().0))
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
                                .gap(px(22.))
                                .px(px(12.))
                                .py(px(18.))
                                .child(view().flex_row().justify_center().children(
                                    self.methods().map(|(item, label, method)| {
                                        self.login_button(item, label, ButtonVariant::Ghost)
                                            .test_id(match method {
                                                Method::Sms => "login-sms",
                                                Method::Qr => "login-qr",
                                                Method::Password => "login-password",
                                            })
                                    }),
                                ))
                                .child(
                                    view()
                                        .flex_row()
                                        .w_full()
                                        .justify_center()
                                        .items_center()
                                        .gap(px(20.))
                                        .child(when(
                                            move || f.method.get() == Method::Qr,
                                            move || {
                                                view()
                                                    .items_center()
                                                    .gap(px(12.))
                                                    .child(dynamic(move || {
                                                        self.image.get().map(|source| {
                                                            image(source).size(px(
                                                                if ctx.get().is_tv() {
                                                                    220.
                                                                } else {
                                                                    200.
                                                                },
                                                            ))
                                                        })
                                                    }))
                                                    .child(self.login_button(
                                                        Item::Refresh,
                                                        "刷新二维码",
                                                        ButtonVariant::Outlined,
                                                    ))
                                            },
                                        ))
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
