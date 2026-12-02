mod password;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use app_core::accounts::{
    QrChallenge, Session,
    auth::{QrProgress, QrState},
};
use gpui_kit::{
    ClipboardItem, Context, Div, Entity, RenderImage, Task, Window,
    base::input::InputState,
    component::{
        WindowExt,
        alert::Alert,
        button::Button,
        input::Input,
        tab::{Tab, TabBar},
    },
    div, img,
    prelude::*,
    px, rgb,
};
use image::{DynamicImage, Frame, GrayImage, ImageFormat, Luma};
use qrcode::QrCode;
use smallvec::smallvec;

use crate::{
    application,
    ui::{self, DialogSize, Palette},
    web_login,
};

use super::{AccountView, button, muted};
use password::PasswordLogin;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Method {
    #[default]
    Qr,
    Sms,
    Password,
    Cookie,
}

impl Method {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Qr, "扫码"),
        (Self::Sms, "短信"),
        (Self::Password, "密码"),
        (Self::Cookie, "Cookie"),
    ];
}

pub(super) struct Login {
    method: Method,
    cookie: Entity<InputState>,
    password: PasswordLogin,
    qr: QrState<QrImage>,
    polling: Option<Task<()>>,
}

struct QrImage {
    link: String,
    image: Arc<RenderImage>,
    pixels: Arc<GrayImage>,
}

impl Login {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AccountView>) -> Self {
        Self {
            method: Method::Qr,
            cookie: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("粘贴 B 站 Cookie")
                    .masked(true)
            }),
            password: PasswordLogin::new(window, cx),
            qr: QrState::Idle,
            polling: None,
        }
    }

    fn cancel_qr(&mut self) {
        self.polling = None;
        self.qr = QrState::Idle;
    }
}

impl QrImage {
    fn new(challenge: &QrChallenge) -> Result<Self, String> {
        let link = challenge.url().to_string();
        let pixels = QrCode::new(link.as_bytes())
            .map_err(|_| "无法绘制登录二维码".to_owned())?
            .render::<Luma<u8>>()
            .min_dimensions(204, 204)
            .build();
        let render = DynamicImage::ImageLuma8(pixels.clone()).into_rgba8();
        Ok(Self {
            link,
            image: Arc::new(RenderImage::new(smallvec![Frame::new(render)])),
            pixels: Arc::new(pixels),
        })
    }
}

impl AccountView {
    fn store_session(&mut self, session: &Session, cx: &mut Context<Self>) -> bool {
        if let Some(recovery) = &self.recovery {
            let target = recovery.target;
            match self.with_accounts(|store| target.renew(store, session)) {
                Ok(true) => {
                    let recovery = self.recovery.take().unwrap();
                    let login_window = self.window;
                    super::AccountChanges::notify(cx, None);
                    cx.defer(move |cx| {
                        let _ = login_window.update(cx, |_, window, _| window.remove_window());
                        let _ = recovery.origin.update(cx, |_, window, cx| {
                            window.activate_window();
                            (recovery.resume)(window, cx);
                        });
                    });
                    return true;
                }
                Ok(false) => self.notice = Some("账号用途已切换，请返回原页面重试。".into()),
                Err(error) => self.notice = Some(error),
            }
            return false;
        }
        let saved = self.with_accounts(|store| store.save(session));
        let success = saved.is_ok();
        if success {
            super::AccountChanges::notify(cx, None);
        }
        self.report(
            saved,
            format!("已保存 {}，可为该账号选择用途", session.account().name),
        );
        success
    }

    fn login_with_cookie(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        self.login.cancel_qr();
        let cookie = self.login.cookie.read(cx).value().to_string();
        self.request(
            "正在验证 Cookie…",
            window,
            cx,
            move |api| api.authentication().import_cookie(&cookie),
            |this, result, window, cx| match result {
                Ok(session) => {
                    if this.store_session(&session, cx) {
                        this.login
                            .cookie
                            .update(cx, |input, cx| input.set_value("", window, cx));
                    }
                }
                Err(error) => this.notice = Some(error.to_string()),
            },
        );
    }

    fn login_with_sms(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        self.login.cancel_qr();
        self.notice = None;
        let app = application(cx);
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = match web_login::authenticate_sms().await {
                Ok(Some(cookie)) => cx
                    .background_executor()
                    .spawn(async move { app.authentication().import_cookie(&cookie).map(Some) })
                    .await
                    .map_err(|error| error.to_string()),
                Ok(None) => Ok(None),
                Err(error) => Err(error),
            };
            let _ = view.update_in(cx, |this, _, cx| {
                this.pending = None;
                match result {
                    Ok(Some(session)) => {
                        this.store_session(&session, cx);
                    }
                    Ok(None) => {}
                    Err(error) => this.notice = Some(error),
                }
                cx.notify();
            });
        });
        self.pending = Some(("请在哔哩哔哩登录窗口切换到短信标签并输入手机号。", task));
        cx.notify();
    }

    fn start_qr(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        self.login.cancel_qr();
        self.login.qr = QrState::Loading;
        self.notice = None;
        let app = application(cx);
        self.login.polling = Some(cx.spawn_in(window, async move |view, cx| {
            let executor = cx.background_executor().clone();
            let begin_app = app.clone();
            let begin = executor
                .spawn(async move {
                    let challenge = begin_app
                        .authentication()
                        .begin_qr()
                        .map_err(|error| error.to_string())?;
                    let image = QrImage::new(&challenge)?;
                    Ok::<_, String>((Arc::new(challenge), image))
                })
                .await;
            let (challenge, image) = match begin {
                Ok(value) => value,
                Err(error) => {
                    let _ = view.update_in(cx, |this, _, cx| {
                        this.login.cancel_qr();
                        this.notice = Some(error);
                        cx.notify();
                    });
                    return;
                }
            };
            if view
                .update_in(cx, |this, _, cx| {
                    this.login.qr = QrState::ready(image, challenge.expires_at());
                    cx.notify();
                })
                .is_err()
            {
                return;
            }
            loop {
                executor.timer(Duration::from_secs(2)).await;
                let poll_app = app.clone();
                let challenge = challenge.clone();
                let result = executor
                    .spawn(async move { poll_app.authentication().poll_qr(&challenge) })
                    .await;
                let waiting = view.update_in(cx, |this, window, cx| {
                    let waiting = match this.login.qr.advance(result) {
                        QrProgress::Waiting => true,
                        QrProgress::Expired => false,
                        QrProgress::Confirmed(session) => {
                            let normal_login = this.recovery.is_none();
                            if this.store_session(&session, cx) && normal_login {
                                window.close_dialog(cx);
                            }
                            false
                        }
                        QrProgress::Failed(error) => {
                            this.notice = Some(error.to_string());
                            false
                        }
                    };
                    if !waiting {
                        this.login.polling = None;
                    }
                    cx.notify();
                    waiting
                });
                if !matches!(waiting, Ok(true)) {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn save_qr(pixels: Arc<GrayImage>, cx: &mut Context<Self>) {
        let directory = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
        let path = cx.prompt_for_new_path(&directory, Some("bilibili-login.png"));
        cx.spawn(async move |view, cx| {
            let result = match path.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move {
                            pixels
                                .save_with_format(path, ImageFormat::Png)
                                .map_err(|error| format!("无法保存二维码：{error}"))
                        })
                        .await
                }
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(_)) => Err("无法打开保存对话框".into()),
            };
            let _ = view.update(cx, |this, cx| {
                this.report(result, "已保存二维码");
                cx.notify();
            });
        })
        .detach();
    }

    fn close_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.login.cancel_qr();
        self.login.password.reset(window, cx);
        cx.notify();
    }

    pub(super) fn open_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.login.password.reset(window, cx);
        self.login.method = Method::Qr;
        self.start_qr(window, cx);
        let weak = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, cx| {
            let body = weak
                .update(cx, |view, cx| view.render_login(window, cx))
                .ok();
            let on_close = weak.clone();
            let close_button = weak.clone();
            ui::dialog(dialog, window, DialogSize::Medium)
                .title("登录哔哩哔哩")
                .close_button(false)
                .on_ok(|_, _, _| false)
                .children(body)
                .footer(div().flex().justify_end().child(
                    Button::new("close-login-dialog").label("关闭").on_click(
                        move |_, window, cx| {
                            let _ =
                                close_button.update(cx, |view, cx| view.close_login(window, cx));
                            window.close_dialog(cx);
                        },
                    ),
                ))
                .on_close(move |_, window, cx| {
                    let _ = on_close.update(cx, |view, cx| view.close_login(window, cx));
                })
        });
    }

    fn render_login(&self, window: &Window, cx: &Context<Self>) -> Div {
        let palette = Palette::current(window, cx);
        let busy = self.pending.is_some();
        let active = Method::ALL
            .iter()
            .position(|(method, _)| *method == self.login.method)
            .unwrap();
        let tab = TabBar::new("login-method")
            .underline()
            .w_full()
            .selected_index(active)
            .children(
                Method::ALL
                    .into_iter()
                    .map(|(_, label)| Tab::new().label(label)),
            )
            .on_click(cx.listener(|view, index: &usize, window, cx| {
                let Some(&(method, _)) = Method::ALL.get(*index) else {
                    return;
                };
                if method == view.login.method {
                    return;
                }
                if view.login.method == Method::Password {
                    view.login.password.reset(window, cx);
                }
                view.login.method = method;
                view.notice = None;
                if method == Method::Qr {
                    view.start_qr(window, cx);
                } else {
                    view.login.cancel_qr();
                }
                match method {
                    Method::Cookie => view
                        .login
                        .cookie
                        .update(cx, |input, cx| input.focus(window, cx)),
                    Method::Password if view.pending.is_none() => {
                        view.login.password.focus(window, cx)
                    }
                    _ => {}
                }
                cx.notify();
            }));
        let content = match self.login.method {
            Method::Qr => self.qr_form(palette, busy, cx),
            Method::Cookie => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    Alert::warning(
                        "cookie-login-warning",
                        "Cookie 登录功能受限，只能获取 Web 会话。使用扫码或密码登录即可提交推荐反馈。",
                    )
                    .banner()
                    .bg(rgb(palette.warning.tint))
                    .border_0()
                    .border_l_1()
                    .border_color(rgb(palette.warning.ink))
                    .rounded(px(0.))
                    .px(px(12.))
                    .py(px(8.))
                    .text_color(rgb(palette.warning.ink))
                    .text_size(px(14.))
                    .line_height(px(22.)),
                )
                .child(
                    Input::new(&self.login.cookie)
                        .disabled(busy)
                        .accessibility_id("bilibili-cookie"),
                )
                .child(div().flex().justify_end().child(
                    button("cookie-login", "验证并登录", true, busy).on_click(
                        cx.listener(|view, _, window, cx| view.login_with_cookie(window, cx)),
                    ),
                )),
            Method::Sms => div()
                .flex()
                .flex_col()
                .gap_3()
                .child("在哔哩哔哩登录窗口输入手机号和验证码。")
                .child(div().flex().justify_end().child(
                    button("login-in-browser", "短信登录", true, busy)
                        .on_click(cx.listener(|view, _, window, cx| view.login_with_sms(window, cx))),
                )),
            Method::Password => self.password_form(busy, cx),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .min_h_0()
            .children(self.recovery.as_ref().map(|recovery| {
                let purpose = recovery.target.purpose.label();
                muted(
                    palette,
                    match recovery.target.identity {
                        app_core::accounts::Identity::Guest => {
                            format!("登录后将此账号用于「{purpose}」，并继续原操作。")
                        }
                        app_core::accounts::Identity::Saved(uid) => {
                            format!("请为「{purpose}」重新登录 UID {uid}，以继续原操作。")
                        }
                    },
                )
            }))
            .child(tab)
            .child(
                div()
                    .id("login-form")
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(content),
            )
            .children(
                self.pending
                    .as_ref()
                    .map(|(status, _)| muted(palette, *status)),
            )
            .children(
                self.login
                    .password
                    .status()
                    .map(|status| muted(palette, status)),
            )
            .children(
                self.notice
                    .as_ref()
                    .map(|status| muted(palette, status.clone())),
            )
    }

    fn qr_form(&self, palette: Palette, busy: bool, cx: &Context<Self>) -> Div {
        let size = px(204.);
        let placeholder = || {
            div()
                .size(size)
                .rounded(px(4.))
                .bg(rgb(palette.hover))
                .flex()
                .items_center()
                .justify_center()
        };
        let mut qr = div().flex().flex_col().items_center().gap(px(8.));
        qr = match &self.login.qr {
            QrState::Idle => qr.child(placeholder().child("二维码不可用")),
            QrState::Loading => qr.child(placeholder().child("正在获取二维码…")),
            QrState::Expired => qr.child(placeholder().child("二维码已过期")),
            QrState::Ready {
                content: image,
                expires_at,
                scanned,
            } => {
                let link = image.link.clone();
                let pixels = image.pixels.clone();
                let remaining = expires_at
                    .saturating_duration_since(Instant::now())
                    .as_secs();
                let status = if *scanned {
                    "已扫码，请在哔哩哔哩 App 确认"
                } else {
                    "请用哔哩哔哩 App 扫码"
                };
                qr.child(img(image.image.clone()).size(size))
                    .child(muted(palette, format!("{status} · 剩余 {remaining} 秒")))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                button("copy-login-link", "复制链接", false, false).on_click(
                                    move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            link.clone(),
                                        ));
                                    },
                                ),
                            )
                            .child(
                                button("save-login-qr", "保存二维码", false, false).on_click(
                                    cx.listener(move |_, _, _, cx| {
                                        Self::save_qr(pixels.clone(), cx)
                                    }),
                                ),
                            ),
                    )
            }
        };
        qr.child(
            button(
                "refresh-login-code",
                "刷新二维码",
                false,
                busy || matches!(self.login.qr, QrState::Loading),
            )
            .on_click(cx.listener(|view, _, window, cx| view.start_qr(window, cx))),
        )
    }
}
