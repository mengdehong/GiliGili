use super::*;
use crate::kit::{
    controls::{ButtonVariant, button},
    focus::{focus_border_width, focus_chrome, shows_focus},
};
use account::LoginAction;
use app_core::accounts::auth::{
    AuthError,
    native::{
        Attempt, CaptchaChallenge, PasswordCredentials, PhoneChallenge, SmsCode, SmsRequest, Step,
        Ticket,
    },
};
use nsh_core::canvas::{LineCap, LineJoin, svg_path};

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
    editing: Signal<Option<Item>>,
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
            editing: signal(None),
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
            ("up", Item::Refresh | Item::Country | Item::Account) => match f.method.get_untracked()
            {
                Method::Qr => Item::Qr,
                Method::Sms => Item::Sms,
                Method::Password => Item::Password,
            },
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

    fn enabled(self, item: Item) -> bool {
        !self.form.busy.get()
            && self.phase.get() != Phase::Saving
            && (item != Item::Send || self.form.cooldown.get() == 0)
    }

    fn focused(self, item: Item) -> bool {
        self.shell.keys.get() && self.form.item.get() == item
    }

    fn control(
        self,
        item: Item,
        name: &'static str,
        selected: impl Fn() -> bool + Copy + 'static,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(item);
        let target = view()
            .flex_row()
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .label(name)
            .disabled(move || !self.enabled(item))
            .accessibility_state(move || AccessibilityState {
                selected: selected() || shows_focus(ctx.get(), focused()),
                disabled: !self.enabled(item),
                ..Default::default()
            })
            .on_press(move || {
                self.shell.note_touch_input();
                self.activate_login(item);
            });
        focus_chrome(target, ctx, focused, || false, tokens::radius::SM)
    }

    fn tabs(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .w_full()
            .max_w(px(420.))
            .flex_row()
            .border_b_1()
            .border_color(tokens::hairline())
            .children(self.methods().map(move |(item, name, method)| {
                let active = move || self.form.method.get() == method;
                self.control(item, name, active)
                    .flex_1()
                    .min_w_0()
                    .h(move || px(if ctx.get().is_tv() { 54. } else { 48. }))
                    .test_id(match method {
                        Method::Sms => "login-sms",
                        Method::Qr => "login-qr",
                        Method::Password => "login-password",
                    })
                    .child(
                        text(name)
                            .text_size(move || {
                                px(TypeScale::for_distance(ctx.get().distance).body + 1.)
                            })
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || {
                                rgb(if active() {
                                    tokens::ACCENT
                                } else {
                                    tokens::MUTED
                                })
                            }),
                    )
                    .child(when(active, || {
                        view()
                            .absolute()
                            .bottom(px(-2.))
                            .w(px(32.))
                            .h(px(3.))
                            .rounded(px(2.))
                            .bg(rgb(tokens::ACCENT))
                    }))
            }))
    }

    fn field_row(self, leading: Item, trailing: Item) -> View {
        let f = self.form;
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focused(trailing);
        view()
            .flex_row()
            .items_center()
            .w_full()
            .gap(px(10.))
            .px(px(12.))
            .h(move || px(if ctx.get().is_tv() { 60. } else { 54. }))
            .bg(rgb(tokens::CHROME))
            .rounded(px(tokens::radius::LG))
            .border(move || {
                px(if shows_focus(ctx.get(), focused()) {
                    focus_border_width(ctx.get())
                } else {
                    1.
                })
            })
            .border_color(move || {
                if shows_focus(ctx.get(), focused()) {
                    rgb(tokens::FOCUS_RING)
                } else if f
                    .editing
                    .get()
                    .is_some_and(|it| it == leading || it == trailing)
                {
                    rgb(tokens::ACCENT).opacity(0.85)
                } else {
                    tokens::hairline_strong()
                }
            })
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
        nsh_core::element::input()
            .flex_1()
            .min_w_0()
            .h(move || {
                px(if self.shell.ui_ctx.get().is_tv() {
                    50.
                } else {
                    46.
                })
            })
            .text_color(rgb(tokens::INK))
            .selection_color(Hsla::from(rgb(tokens::ACCENT)))
            .caret_color(Hsla::from(rgb(tokens::ACCENT)))
            .text_size(move || {
                px(TypeScale::for_distance(self.shell.ui_ctx.get().distance).body + 2.)
            })
            .max_length(limit)
            .placeholder(placeholder)
            .placeholder_color(Hsla::from(rgb(tokens::META)))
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
                f.editing.set(Some(item));
            })
            .on_blur(move || {
                if f.editing.get_untracked() == Some(item) {
                    f.editing.set(None);
                }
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

    fn agreement(self) -> View {
        let f = self.form;
        let ctx = self.shell.ui_ctx;
        let size = move || px(TypeScale::for_distance(ctx.get().distance).meta + 1.);
        let link = move |item, name| {
            self.control(item, name, || false)
                .h(px(42.))
                .px(px(1.))
                .child(text(name).text_size(size).text_color(rgb(tokens::ACCENT)))
        };
        view()
            .flex_row()
            .items_center()
            .justify_center()
            .child(
                self.control(
                    Item::Agree,
                    "同意用户协议和隐私政策",
                    move || f.agreed.get(),
                )
                .test_id("login-agree")
                .h(px(42.))
                .gap(px(7.))
                .child(
                    view()
                        .size(move || px(if ctx.get().is_tv() { 22. } else { 17. }))
                        .items_center()
                        .justify_center()
                        .rounded(px(tokens::radius::XS))
                        .border_1()
                        .border_color(move || {
                            rgb(if f.agreed.get() {
                                tokens::ACCENT
                            } else {
                                tokens::INPUT
                            })
                        })
                        .bg(move || {
                            if f.agreed.get() {
                                tokens::active_fill_rgba()
                            } else {
                                tokens::transparent()
                            }
                        })
                        .child(when(f.agreed, || icon(DONE, 15., || rgb(tokens::ACCENT)))),
                )
                .child(
                    text("我已阅读并同意")
                        .text_size(size)
                        .text_color(rgb(tokens::MUTED)),
                ),
            )
            .child(link(Item::Terms, "用户协议"))
            .child(text("和").text_color(rgb(tokens::MUTED)).text_size(size))
            .child(link(Item::Privacy, "隐私政策"))
    }

    fn fields(self) -> View {
        let f = self.form;
        let ctx = self.shell.ui_ctx;
        let password = computed(move || f.password());
        let divider = || view().w(px(1.)).h(px(21.)).bg(tokens::hairline_strong());
        let message = move || {
            if f.method.get() == Method::Qr {
                String::new()
            } else {
                self.message.get()
            }
        };
        view()
            .flex_1()
            .min_w_0()
            .max_w(px(420.))
            .gap(px(12.))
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
                    self.field_row(Item::Country, Item::Account)
                        .child(when(
                            move || !password.get(),
                            move || {
                                view()
                                    .w(px(62.))
                                    .rounded(px(tokens::radius::SM))
                                    .bg(move || {
                                        if self.focused(Item::Country) {
                                            tokens::active_fill_rgba()
                                        } else {
                                            tokens::transparent()
                                        }
                                    })
                                    .flex_row()
                                    .items_center()
                                    .gap(px(3.))
                                    .child(
                                        text("+").text_size(px(16.)).text_color(rgb(tokens::INK)),
                                    )
                                    .child(self.field(
                                        Item::Country,
                                        "区号",
                                        f.country,
                                        3,
                                        KeyboardType::Number,
                                    ))
                                    .child(divider())
                            },
                        ))
                        .child(when(password, || icon(PROFILE, 21., || rgb(tokens::MUTED))))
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
                                    "请输入手机号",
                                    f.account,
                                    15,
                                    KeyboardType::Number,
                                )
                            }
                        }))
                },
            ))
            .child(
                self.field_row(Item::Secret, Item::Secret)
                    .child(dynamic(move || {
                        icon(
                            if password.get() {
                                tokens::icons::LOCK
                            } else {
                                SHIELD
                            },
                            21.,
                            || rgb(tokens::MUTED),
                        )
                    }))
                    .child(dynamic(move || {
                        if password.get() {
                            self.field(
                                Item::Secret,
                                "请输入密码",
                                f.secret,
                                256,
                                KeyboardType::Default,
                            )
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
                    .child(when(password, move || {
                        self.control(Item::Reveal, "显示或隐藏密码", move || {
                            f.reveal.get()
                        })
                        .size(px(40.))
                        .test_id("login-reveal")
                        .child(dynamic(move || {
                            icon(if f.reveal.get() { EYE } else { HIDDEN }, 21., move || {
                                rgb(if f.reveal.get() {
                                    tokens::ACCENT
                                } else {
                                    tokens::MUTED
                                })
                            })
                        }))
                    }))
                    .child(when(
                        move || !password.get(),
                        move || {
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .child(divider())
                                .child(
                                    self.control(Item::Send, "获取验证码", || false)
                                        .test_id("login-send")
                                        .h(px(42.))
                                        .px(px(2.))
                                        .child(
                                            text(move || match f.cooldown.get() {
                                                0 => "获取验证码".to_owned(),
                                                left => format!("{left}s 重发"),
                                            })
                                            .text_size(move || {
                                                px(TypeScale::for_distance(ctx.get().distance).body)
                                            })
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(move || {
                                                rgb(if self.enabled(Item::Send) {
                                                    tokens::ACCENT
                                                } else {
                                                    tokens::META
                                                })
                                            }),
                                        ),
                                )
                        },
                    )),
            )
            .child(
                view().w_full().min_h(px(24.)).child(
                    text(move || {
                        let note = message();
                        if !note.is_empty() {
                            note
                        } else if !password.get() && f.masked.get().is_empty() {
                            "未注册的手机号验证后将自动注册。".into()
                        } else {
                            String::new()
                        }
                    })
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                    .text_color(move || {
                        rgb(if message().is_empty() {
                            tokens::META
                        } else {
                            tokens::INK
                        })
                    }),
                ),
            )
            .child(self.agreement())
            .child(
                button(
                    ctx,
                    None,
                    move || {
                        if f.busy.get() {
                            "验证中…"
                        } else {
                            "登录"
                        }
                    },
                    ButtonVariant::Primary,
                    move || self.focused(Item::Submit),
                    || false,
                    move || self.enabled(Item::Submit),
                    move || {
                        self.shell.note_touch_input();
                        self.activate_login(Item::Submit);
                    },
                )
                .test_id("login-submit")
                .self_center()
                .w_full()
                .max_w(move || px(if ctx.get().is_tv() { 240. } else { 200. }))
                .h(move || px(if ctx.get().is_tv() { 58. } else { 50. }))
                .rounded(px(tokens::radius::MD)),
            )
    }

    fn login_header(self, first: Stored<bool>) -> View {
        let ctx = self.shell.ui_ctx;
        let tall = move || ctx.get().content_height() >= 630. && !ctx.get().is_tv();
        view()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .style_when(move || !tall(), |s| s.flex_row())
            .child(when(tall, move || login_mark(84., first.replace(false))))
            .child(when(
                move || !tall(),
                move || login_mark(40., first.replace(false)),
            ))
            .child(
                text("登录哔哩哔哩")
                    .text_size(move || {
                        px(if ctx.get().is_tv() {
                            28.
                        } else if tall() {
                            24.
                        } else {
                            20.
                        })
                    })
                    .text_color(rgb(tokens::INK))
                    .font_weight(FontWeight::SEMIBOLD),
            )
    }

    fn login_qr(self) -> View {
        let ctx = self.shell.ui_ctx;
        let size = move || {
            let ctx = ctx.get();
            let target = if ctx.is_tv() { 300. } else { 216. };
            (ctx.content_height() - 282.).clamp(154., target)
        };
        view()
            .items_center()
            .gap(px(8.))
            .max_w(px(320.))
            .child(
                view()
                    .size(move || px(size() + 8.))
                    .rounded(px(tokens::radius::LG))
                    .bg(move || {
                        if self.image.get().is_some() {
                            rgb(0xffffff)
                        } else {
                            rgb(tokens::CHROME)
                        }
                    })
                    .items_center()
                    .justify_center()
                    .child(dynamic(move || {
                        self.image
                            .get()
                            .map(|source| image(source).size(px(size())))
                    }))
                    .child(when(
                        move || self.image.get().is_none(),
                        move || {
                            icon(
                                if self.phase.get_untracked() == Phase::Preparing {
                                    CLOCK
                                } else {
                                    REFRESH
                                },
                                32.,
                                || rgb(tokens::MUTED),
                            )
                        },
                    )),
            )
            .child(
                text(move || self.message.get())
                    .text_center()
                    .text_color(rgb(tokens::MUTED))
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body)),
            )
            .child(button(
                ctx,
                Some(REFRESH),
                "刷新二维码",
                ButtonVariant::Ghost,
                move || self.focused(Item::Refresh),
                || false,
                move || self.enabled(Item::Refresh),
                move || {
                    self.shell.note_touch_input();
                    self.activate_login(Item::Refresh);
                },
            ))
    }

    pub(super) fn login_view(self) -> impl IntoElement {
        let f = self.form;
        let ctx = self.shell.ui_ctx;
        let first = stored(true);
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
                                    move || self.login_header(first),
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
                                            view().w(px(1.)).h(px(236.)).bg(tokens::hairline())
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

fn login_mark(size: f32, animate: bool) -> View {
    let mark = view()
        .size(px(size))
        .pointer_events(PointerEvents::None)
        .child(icon(BRAND_MARK, size, || rgb(tokens::INK)));
    if !animate || reduce_motion() {
        return mark;
    }

    let progress = animated_value(0.);
    let running = signal(true);
    let finished = progress.timing(1., 1080., Easing::Linear);
    spawn(async move {
        finished.await;
        running.set(false);
    });
    mark.child(when(
        move || running.get(),
        move || {
            canvas(move || paint_login_mark(size, progress))
                .absolute()
                .inset_0()
        },
    ))
}

fn paint_login_mark(size: f32, progress: AnimatedValue) -> Painter {
    let spine = svg_path(
        "M65 63.5H101Q106 63.5 103 68L81 94Q79 96 76 96H42Q40 96 38 94\
         L23 74Q21 71 23 68L46 35Q48 32 52 32H123",
    );
    let inner = svg_path(
        "M63 63L58.5 69Q57 72 60 72H80Q83 72 81 75L72 86Q71 87 70 87H45Q44 87 43 86\
         L32 71Q31 70 32 69L52 42Q53 41 54 41H95Q96 41 97 40L103 32",
    );
    let outer = svg_path(
        "M63 63L68 56Q69 55 70 55H115Q117 55 117 57V69Q117 70 116.5 70.5L88 104\
         Q87 105 86 105H36Q35 105 34 104L11 73Q10 72 11 71L42 24Q43 23 44 23H107Q112 23 109 26L103 32",
    );
    let scale = size / 128.;
    let mut painter = Painter::new()
        .scale(scale, scale)
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round)
        .stroke_color(rgb(tokens::BG).opacity(0.94))
        .line_width(35.)
        .line_dash(&[px(300.), px(300.)])
        .line_dash_offset(&progress.interpolate(
            &[0., 0.1, 0.26, 0.39, 0.5, 0.6, 0.74, 0.94, 1.],
            &[0., -4., -49., -90., -128., -159., -206., -260., -268.],
        ))
        .stroke_path(&spine)
        .global_alpha(&progress.interpolate(&[0., 0.06, 0.78, 0.96, 1.], &[0., 1., 1., 0., 0.]));

    let corners = [0., 0.06, 0.2, 0.33, 0.44, 0.54, 0.68, 0.88, 1.];
    for (edge, distances, tail) in [
        (inner, [0., 5., 34., 51., 79., 100., 136., 190., 200.], 44.),
        (
            outer,
            [0., 5., 64., 112., 162., 203., 262., 333., 348.],
            70.,
        ),
    ] {
        for (length, width, color) in [
            (tail, 1.6, rgb(tokens::ACCENT)),
            (tail * 0.52, 5., rgb(tokens::ACCENT).opacity(0.18)),
            (tail * 0.24, 1.7, rgb(tokens::INK)),
        ] {
            painter = painter
                .stroke_color(color)
                .line_width(width)
                .line_dash(&[px(length), px(380.)])
                .line_dash_offset(&progress.interpolate(&corners, &distances.map(|d| length - d)))
                .stroke_path(&edge);
        }
    }
    painter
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
