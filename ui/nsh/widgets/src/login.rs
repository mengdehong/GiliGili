use crate::{
    controls::{ButtonVariant, button},
    focus::{focus_border_width, focus_chrome, shows_focus},
    icons::*,
    tokens::{self, ControlContext, ControlLayout, ControlStyle},
};
use nsh_core::{element::ImageSrc, prelude::*};
use std::{fmt::Write, sync::Arc};

#[derive(Clone, PartialEq)]
pub struct Matrix {
    modules: usize,
    markup: Arc<str>,
}

impl Matrix {
    pub fn from_rgba(width: u32, height: u32, pixels: &[u8]) -> Option<Self> {
        let side = width as usize;
        if width != height || !(29..=384).contains(&side) || pixels.len() != side * side * 4 {
            return None;
        }
        let dark = |x: usize, y: usize| pixels[4 * (side * y + x)] == 0;
        let quiet = (0..side).find(|&i| dark(i, i))?;
        if quiet == 0 || !quiet.is_multiple_of(4) {
            return None;
        }
        let unit = quiet / 4;
        let modules = side / unit;
        if !side.is_multiple_of(unit) || !(29..=185).contains(&modules) || modules % 4 != 1 {
            return None;
        }
        let mut path = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{modules}" height="{modules}" viewBox="0 0 {modules} {modules}"><path shape-rendering="crispEdges" d=""#
        );
        for y in 4..modules - 4 {
            let mut x = 4;
            while x < modules - 4 {
                if !dark(x * unit, y * unit) {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < modules - 4 && dark(x * unit, y * unit) {
                    x += 1;
                }
                write!(path, "M{start} {y}h{}v1H{start}Z", x - start).ok()?;
            }
        }
        path.push_str(r#""/></svg>"#);
        Some(Self {
            modules,
            markup: path.into(),
        })
    }

    pub fn modules(&self) -> usize {
        self.modules
    }

    pub fn markup(&self) -> &str {
        &self.markup
    }
    pub fn size(&self, limit: f32) -> f32 {
        let modules = self.modules as f32;
        (limit / modules).floor().max(1.) * modules
    }
    pub fn view(&self, limit: f32) -> View {
        view().size(px(self.size(limit))).bg(rgb(0xffffff)).child(
            svg(ImageSrc::svg_markup(&self.markup))
                .size_full()
                .text_color(rgb(0)),
        )
    }
}

#[derive(Clone, PartialEq)]
pub enum Qr {
    Loading,
    Ready(Matrix),
    Scanned,
    Expired,
    Error(String),
    Saving,
}

impl Qr {
    pub fn message(&self) -> &str {
        match self {
            Self::Loading => "正在生成登录二维码…",
            Self::Ready(_) => "请用哔哩哔哩 App 扫码",
            Self::Scanned => "已扫码，请在手机确认登录。",
            Self::Expired => "二维码已过期，请重新生成。",
            Self::Error(message) => message,
            Self::Saving => "已确认，正在安全保存账号…",
        }
    }
}

pub fn qr_panel(
    ctx: Memo<impl ControlContext>,
    state: impl Fn() -> Qr + Copy + 'static,
    size: impl Fn() -> f32 + Copy + 'static,
    focused: impl Fn() -> bool + Copy + 'static,
    refresh: impl Fn() + 'static,
    context: Option<impl Fn() + Copy + 'static>,
) -> View {
    let card = view()
        .size(move || px(size() + 8.))
        .rounded(px(tokens::radius::LG))
        .items_center()
        .justify_center()
        .bg(move || {
            if matches!(state(), Qr::Ready(_)) {
                rgb(0xffffff)
            } else {
                tokens::CHROME.rgba()
            }
        })
        .child(dynamic(move || {
            let glyph = match state() {
                Qr::Ready(matrix) => {
                    return matrix
                        .view(size())
                        .label("登录二维码")
                        .role(AccessibilityRole::Image);
                }
                Qr::Loading | Qr::Saving => CLOCK,
                Qr::Scanned => DONE,
                _ => REFRESH,
            };
            view().child(icon(glyph, 36., || tokens::ACCENT.rgba()))
        }));
    let card = if let Some(menu) = context {
        card.focusable(move || matches!(state(), Qr::Ready(_)))
            .focus_visible(|s| s.border(px(2.)).border_color(tokens::ACCENT))
            .on_context_menu(move |_: &ContextMenuEvent| {
                if matches!(state(), Qr::Ready(_)) {
                    menu()
                }
            })
    } else {
        card
    };
    view()
        .items_center()
        .gap(px(8.))
        .max_w(px(320.))
        .child(card)
        .child(
            text(move || state().message().to_owned())
                .text_center()
                .text_color(tokens::MUTED)
                .text_size(move || px(ctx.get().controls().typography.body)),
        )
        .child(
            button(
                ctx,
                Some(REFRESH),
                "刷新二维码",
                ButtonVariant::Ghost,
                focused,
                || false,
                move || !matches!(state(), Qr::Saving),
                refresh,
            )
            .test_id("login-refresh"),
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Qr,
    Sms,
    Password,
    Cookie,
}

pub fn tabs(
    ctx: Memo<impl ControlContext>,
    modes: &[Method],
    mode: Signal<Method>,
    enabled: impl Fn() -> bool + Copy + 'static,
    focused: impl Fn(Method) -> bool + Copy + 'static,
    select: impl Fn(Method) + Copy + 'static,
) -> View {
    view()
        .w_full()
        .max_w(px(420.))
        .flex_row()
        .border_b_1()
        .border_color(tokens::hairline)
        .children(modes.iter().copied().map(move |method| {
            let (id, name) = match method {
                Method::Sms => ("login-sms", "短信登录"),
                Method::Password => ("login-password", "密码登录"),
                Method::Qr => ("login-qr", "扫码登录"),
                Method::Cookie => ("login-cookie", "Cookie"),
            };
            let active = move || mode.get() == method;
            let tab = view()
                .items_center()
                .justify_center()
                .flex_1()
                .min_w_0()
                .h(move || px(ctx.get().controls().scale.tab_height))
                .role(AccessibilityRole::Tab)
                .label(name)
                .test_id(id)
                .disabled(move || !enabled())
                .accessibility_state(move || AccessibilityState {
                    selected: active(),
                    disabled: !enabled(),
                    ..Default::default()
                })
                .on_press(move || {
                    if enabled() {
                        select(method)
                    }
                })
                .child(
                    text(name)
                        .text_size(move || px(ctx.get().controls().typography.body + 1.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            if active() {
                                tokens::ACCENT.rgba()
                            } else {
                                tokens::MUTED.rgba()
                            }
                        }),
                )
                .child(when(active, || {
                    view()
                        .absolute()
                        .bottom(px(-2.))
                        .w(px(32.))
                        .h(px(3.))
                        .rounded(px(2.))
                        .bg(tokens::ACCENT)
                }));
            focus_chrome(
                tab,
                ctx,
                move || focused(method),
                || false,
                tokens::radius::SM,
            )
        }))
}

pub fn cookie_form(
    ctx: Memo<impl ControlContext>,
    busy: impl Fn() -> bool + Copy + 'static,
    submit: impl Fn(String) + Copy + 'static,
) -> View {
    let value = signal(String::new());
    let invalid = signal(false);
    let send = move || {
        if busy() {
            return;
        }
        let cookie = value.get_untracked();
        let cookie = cookie.trim();
        if cookie.is_empty() {
            invalid.set(true);
            return;
        }
        submit(cookie.to_owned());
    };
    let warning =
        "导入 Cookie 后可按账号获取 Web 和桌面端推荐。要使用账号的 App 端推荐，请扫码登录。";
    let input = nsh_core::element::input()
        .test_id("bilibili-cookie")
        .auto_focus(true)
        .placeholder("粘贴 B 站 Cookie")
        .placeholder_color(Hsla::from(tokens::META.rgba()))
        .text_size(px(14.))
        .text_color(tokens::INK)
        .bg(tokens::CHROME)
        .rounded(px(6.))
        .px(px(10.))
        .h(px(38.))
        .auto_correct(false)
        .auto_capitalize(AutoCapitalize::None)
        .masked(true)
        .disabled(busy)
        .value(move || value.get())
        .on_change(move |v: &str| {
            invalid.set(false);
            value.set(v.to_owned())
        })
        .on_submit(move |v: &str| {
            value.set(v.to_owned());
            send()
        });
    view()
        .w_full()
        .gap(px(12.))
        .child(
            view()
                .p(px(10.))
                .rounded(px(6.))
                .bg(tokens::status::WARNING_TINT)
                .child(
                    text(warning)
                        .text_color(tokens::status::WARNING)
                        .text_size(px(13.)),
                ),
        )
        .child(input)
        .child(when(invalid, || {
            text("请先粘贴 Cookie").text_color(tokens::status::DANGER)
        }))
        .child(
            button(
                ctx,
                None,
                move || {
                    if busy() {
                        "正在验证 Cookie…"
                    } else {
                        "验证并登录"
                    }
                },
                ButtonVariant::Primary,
                || false,
                || false,
                move || !busy(),
                send,
            )
            .self_end(),
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Cookie,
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

#[derive(Clone, Copy)]
pub struct Fields {
    pub method: Signal<Method>,
    pub item: Signal<Item>,
    pub editing: Signal<Option<Item>>,
    pub country: Signal<String>,
    pub account: Signal<String>,
    pub secret: Signal<String>,
    pub reveal: Signal<bool>,
    pub agreed: Signal<bool>,
    pub masked: Signal<String>,
    pub busy: Signal<bool>,
    pub cooldown: Signal<u64>,
    pub country_input: ElementRef,
    pub account_input: ElementRef,
    pub secret_input: ElementRef,
}
impl Fields {
    pub fn new(method: Method) -> Self {
        Self {
            method: signal(method),
            item: signal(method.item()),
            editing: signal(None),
            country: signal("86".into()),
            account: signal(String::new()),
            secret: signal(String::new()),
            reveal: signal(false),
            agreed: signal(false),
            masked: signal(String::new()),
            busy: signal(false),
            cooldown: signal(0),
            country_input: element_ref(),
            account_input: element_ref(),
            secret_input: element_ref(),
        }
    }
    pub fn password(self) -> bool {
        self.method.get() == Method::Password && self.masked.get().is_empty()
    }
}
impl Method {
    pub fn item(self) -> Item {
        match self {
            Self::Sms => Item::Sms,
            Self::Qr => Item::Qr,
            Self::Password => Item::Password,
            Self::Cookie => Item::Cookie,
        }
    }
}
#[derive(Clone, Copy)]
pub enum FieldEvent {
    Activate(Item),
    Manual,
    InvalidateTicket,
    Touch,
}
#[derive(Clone, Copy)]
pub struct Manual<F> {
    pub ctx: Memo<ControlStyle>,
    pub form: Fields,
    pub message: Signal<String>,
    pub keys: Signal<bool>,
    pub saving: Memo<bool>,
    pub event: F,
}
impl<F: Fn(FieldEvent) + Copy + 'static> Manual<F> {
    fn enabled(self, item: Item) -> bool {
        !self.form.busy.get()
            && !self.saving.get()
            && (item != Item::Send || self.form.cooldown.get() == 0)
    }

    fn focused(self, item: Item) -> bool {
        self.keys.get() && self.form.item.get() == item
    }

    fn control(
        self,
        item: Item,
        name: &'static str,
        selected: impl Fn() -> bool + Copy + 'static,
    ) -> View {
        let ctx = self.ctx;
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
                (self.event)(FieldEvent::Touch);
                self.activate(item);
            });
        focus_chrome(target, ctx, focused, || false, tokens::radius::SM)
    }

    fn field_row(self, leading: Item, trailing: Item) -> View {
        let f = self.form;
        let ctx = self.ctx;
        let focused = move || self.focused(trailing);
        view()
            .flex_row()
            .items_center()
            .w_full()
            .gap(px(10.))
            .px(px(12.))
            .h(move || {
                px(if ctx.get().layout == ControlLayout::Tv {
                    60.
                } else {
                    54.
                })
            })
            .bg(tokens::CHROME)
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
                    tokens::FOCUS_RING.rgba()
                } else if f
                    .editing
                    .get()
                    .is_some_and(|it| it == leading || it == trailing)
                {
                    tokens::ACCENT.rgba().opacity(0.85)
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
                px(if self.ctx.get().layout == ControlLayout::Tv {
                    50.
                } else {
                    46.
                })
            })
            .text_color(tokens::INK)
            .selection_color(Hsla::from(tokens::ACCENT.rgba()))
            .caret_color(Hsla::from(tokens::ACCENT.rgba()))
            .text_size(move || px(self.ctx.get().typography.body + 2.))
            .max_length(limit)
            .placeholder(placeholder)
            .placeholder_color(Hsla::from(tokens::META.rgba()))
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
            .disabled(move || f.busy.get() || self.saving.get())
            .value(move || value.get())
            .on_focus(move || {
                (self.event)(FieldEvent::Manual);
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
                    (self.event)(FieldEvent::InvalidateTicket);
                    if !f.password() {
                        f.secret.set(String::new());
                    }
                }
                value.set(s.to_owned());
            })
            .on_submit(move |s: &str| {
                value.set(s.to_owned());
                self.activate(match item {
                    Item::Country => Item::Account,
                    Item::Account => Item::Secret,
                    _ => Item::Submit,
                });
            })
    }

    fn agreement(self) -> View {
        let f = self.form;
        let ctx = self.ctx;
        let size = move || px(ctx.get().typography.meta + 1.);
        let link = move |item, name| {
            self.control(item, name, || false)
                .h(px(42.))
                .px(px(1.))
                .child(text(name).text_size(size).text_color(tokens::ACCENT))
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
                        .size(move || {
                            px(if ctx.get().layout == ControlLayout::Tv {
                                22.
                            } else {
                                17.
                            })
                        })
                        .items_center()
                        .justify_center()
                        .rounded(px(tokens::radius::XS))
                        .border_1()
                        .border_color(move || {
                            (if f.agreed.get() {
                                tokens::ACCENT
                            } else {
                                tokens::INPUT
                            })
                            .rgba()
                        })
                        .bg(move || {
                            if f.agreed.get() {
                                tokens::active_fill_rgba()
                            } else {
                                tokens::transparent()
                            }
                        })
                        .child(when(f.agreed, || icon(DONE, 15., || tokens::ACCENT.rgba()))),
                )
                .child(
                    text("我已阅读并同意")
                        .text_size(size)
                        .text_color(tokens::MUTED),
                ),
            )
            .child(link(Item::Terms, "用户协议"))
            .child(text("和").text_color(tokens::MUTED).text_size(size))
            .child(link(Item::Privacy, "隐私政策"))
    }

    pub fn fields(self) -> View {
        let f = self.form;
        let ctx = self.ctx;
        let password = computed(move || f.password());
        let divider = || view().w(px(1.)).h(px(21.)).bg(tokens::hairline_strong);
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
                    text(move || format!("绑定手机  {}", f.masked.get())).text_color(tokens::INK)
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
                                    .child(text("+").text_size(px(16.)).text_color(tokens::INK))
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
                        .child(when(password, || {
                            icon(PROFILE, 21., || tokens::MUTED.rgba())
                        }))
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
                            || tokens::MUTED.rgba(),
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
                                (if f.reveal.get() {
                                    tokens::ACCENT
                                } else {
                                    tokens::MUTED
                                })
                                .rgba()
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
                                            .text_size(move || px(ctx.get().typography.body))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(move || {
                                                (if self.enabled(Item::Send) {
                                                    tokens::ACCENT
                                                } else {
                                                    tokens::META
                                                })
                                                .rgba()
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
                            "未注册号码验证后自动注册".into()
                        } else {
                            String::new()
                        }
                    })
                    .text_size(move || px(ctx.get().typography.meta))
                    .text_color(move || {
                        (if message().is_empty() {
                            tokens::META
                        } else {
                            tokens::INK
                        })
                        .rgba()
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
                        (self.event)(FieldEvent::Touch);
                        self.activate(Item::Submit);
                    },
                )
                .test_id("login-submit")
                .self_center()
                .w_full()
                .max_w(move || {
                    px(if ctx.get().layout == ControlLayout::Tv {
                        240.
                    } else {
                        200.
                    })
                })
                .h(move || {
                    px(if ctx.get().layout == ControlLayout::Tv {
                        58.
                    } else {
                        50.
                    })
                })
                .rounded(px(tokens::radius::MD)),
            )
    }

    fn activate(self, item: Item) {
        (self.event)(FieldEvent::Activate(item));
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Export {
    CopyImage,
    Save,
    CopyLink,
}

pub enum LoginEvent {
    Select(Method),
    Refresh,
    Import(String),
    WatchSync(bool),
    Export(Export),
}

#[derive(PartialEq)]
pub struct LoginPanel {
    pub method: Method,
    pub hint: Option<String>,
    pub qr: Qr,
    pub deadline: Option<std::time::Instant>,
    pub saving: bool,
    pub sync: Option<bool>,
}

impl LoginPanel {
    pub fn view(
        &self,
        ctx: Memo<impl ControlContext>,
        busy: Signal<bool>,
        notice: Signal<Option<String>>,
        send: impl Fn(LoginEvent) + Copy + 'static,
    ) -> View {
        let mode = signal(self.method);

        let root = view()
            .w_full()
            .gap(px(12.))
            .children(
                self.hint
                    .clone()
                    .map(|hint| text(hint).text_size(px(12.)).text_color(tokens::MUTED)),
            )
            .child(tabs(
                ctx,
                &[Method::Qr, Method::Cookie],
                mode,
                move || !busy.get(),
                |_| false,
                move |method| {
                    if mode.get_untracked() != method {
                        send(LoginEvent::Select(method));
                    }
                },
            ));
        let content = if self.method == Method::Cookie {
            cookie_form(
                ctx,
                move || busy.get(),
                move |value| send(LoginEvent::Import(value)),
            )
        } else {
            let state = signal(self.qr.clone());
            let remaining = signal(0u64);
            if let Some(deadline) = self.deadline {
                spawn(async move {
                    loop {
                        let seconds = deadline
                            .saturating_duration_since(std::time::Instant::now())
                            .as_secs_f32()
                            .ceil() as u64;
                        remaining.set(seconds);
                        if seconds == 0 {
                            state.set(Qr::Expired);
                            break;
                        }
                        timer(std::time::Duration::from_secs(1)).await;
                    }
                });
            }
            let saving = self.saving;
            let menu = move || {
                use nsh_core::element::desktop::{MenuItem, popup_menu};
                if !matches!(state.get_untracked(), Qr::Ready(_)) {
                    return;
                }
                let item = move |label: &'static str, action| {
                    MenuItem::new(label).on_select(move || send(LoginEvent::Export(action)))
                };
                drop(popup_menu(vec![
                    item("复制二维码图片", Export::CopyImage),
                    item("保存二维码图片…", Export::Save).disabled(saving),
                    MenuItem::separator(),
                    item("复制登录链接", Export::CopyLink),
                ]));
            };
            let mut body = view()
                .items_center()
                .gap(px(6.))
                .child(
                    text("扫码后可使用 Web、桌面端与 App 个性推荐")
                        .text_size(px(12.))
                        .text_color(tokens::MUTED),
                )
                .child(qr_panel(
                    ctx,
                    move || state.get(),
                    || 204.,
                    || false,
                    move || send(LoginEvent::Refresh),
                    Some(menu),
                ))
                .child(when(
                    move || remaining.get() > 0,
                    move || {
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                text(move || format!("剩余 {}s", remaining.get()))
                                    .text_size(px(12.))
                                    .text_color(tokens::MUTED),
                            )
                            .child(when(
                                move || matches!(state.get(), Qr::Ready(_)),
                                move || {
                                    button(
                                        ctx,
                                        None,
                                        "复制或保存",
                                        ButtonVariant::Subtle,
                                        || false,
                                        || false,
                                        || true,
                                        menu,
                                    )
                                },
                            ))
                    },
                ));
            if let Some(enabled) = self.sync {
                body = body.child(
                    crate::settings::desktop_switch(
                        ctx,
                        "同步播放进度到 B 站观看记录",
                        Some("从下次播放生效，不补传旧记录，可随时关闭".into()),
                        enabled,
                        true,
                        move || send(LoginEvent::WatchSync(!enabled)),
                    )
                    .test_id("watch-sync"),
                );
            }
            body
        };
        root.child(content)
            .child(dynamic(move || {
                notice.get().map(|s| {
                    text(s)
                        .text_color(tokens::status::DANGER)
                        .text_size(px(13.))
                })
            }))
            .child(
                text("Esc 关闭")
                    .text_size(px(11.))
                    .text_color(tokens::META)
                    .self_end(),
            )
    }
}
