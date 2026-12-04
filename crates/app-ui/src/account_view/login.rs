mod password;

use std::{
    num::NonZeroU64,
    sync::Arc,
    time::{Duration, Instant},
};

use app_core::accounts::{
    Identity, LoginTarget, QrChallenge, Session,
    auth::{QrProgress, QrState},
};
use gpui_kit::{
    App, ClipboardItem, Context, Div, Entity, RenderImage, Task, Window,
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

use super::{AccountChanges, Resume, button, muted};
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

pub(super) enum LoginIntent {
    Add,
    Refresh(NonZeroU64),
    ForPurpose(LoginTarget, Option<Resume>),
}

pub(super) fn open(intent: LoginIntent, window: &mut Window, cx: &mut App) {
    let login = cx.new(|cx| Login::new(intent, window, cx));
    window.open_dialog(cx, move |dialog, window, _| {
        let close_button = login.downgrade();
        let on_close = close_button.clone();
        ui::dialog(dialog, window, DialogSize::Small)
            .title("登录哔哩哔哩")
            .close_button(false)
            .on_ok(|_, _, _| false)
            .child(login.clone())
            .footer(
                div().flex().justify_end().child(
                    Button::new("close-login-dialog").label("关闭").on_click(
                        move |_, window, cx| {
                            let _ = close_button.update(cx, |login, cx| login.cancel(window, cx));
                            window.close_dialog(cx);
                        },
                    ),
                ),
            )
            .on_close(move |_, window, cx| {
                let _ = on_close.update(cx, |login, cx| login.cancel(window, cx));
            })
    });
}

pub(super) struct Login {
    intent: Option<LoginIntent>,
    method: Method,
    cookie: Entity<InputState>,
    password: PasswordLogin,
    qr: QrState<QrImage>,
    polling: Option<Task<()>>,
    pending: Option<(&'static str, Task<()>)>,
    saving_qr: Option<Task<()>>,
    notice: Option<String>,
}

struct QrImage {
    link: String,
    image: Arc<RenderImage>,
    pixels: Arc<GrayImage>,
}

impl Login {
    fn new(intent: LoginIntent, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut login = Self {
            intent: Some(intent),
            method: Method::Qr,
            cookie: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("粘贴 B 站 Cookie")
                    .masked(true)
            }),
            password: PasswordLogin::new(window, cx),
            qr: QrState::Idle,
            polling: None,
            pending: None,
            saving_qr: None,
            notice: None,
        };
        login.start_qr(window, cx);
        login
    }

    fn cancel_qr(&mut self) {
        self.polling = None;
        self.qr = QrState::Idle;
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.intent = None;
        self.cancel_qr();
        self.pending = None;
        self.saving_qr = None;
        self.password.reset(window, cx);
        self.cookie
            .update(cx, |input, cx| input.set_value("", window, cx));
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

impl Login {
    fn store_session(&mut self, session: &Session, window: &mut Window, cx: &mut Context<Self>) {
        let Some(intent) = self.intent.as_ref() else {
            return;
        };
        let saved = application(cx).accounts().and_then(|store| match intent {
            LoginIntent::Add => store.save(session),
            LoginIntent::Refresh(uid) => {
                if *uid != session.account().mid {
                    return Err(format!("请登录原账号 UID {uid}。"));
                }
                if store.session(*uid)?.is_none() {
                    return Err("此账号已移除，请使用「添加账号」重新登录。".into());
                }
                store.save(session)
            }
            LoginIntent::ForPurpose(target, _) => {
                if target.renew(store.as_ref(), session)? {
                    Ok(())
                } else {
                    Err("账号用途已切换，请返回原页面重试。".into())
                }
            }
        });
        if let Err(error) = saved {
            self.notice = Some(error);
            return;
        }

        let intent = self.intent.take();
        self.cancel(window, cx);
        AccountChanges::notify(cx, None);
        window.close_dialog(cx);
        match intent {
            Some(LoginIntent::Add) => {
                window.push_notification(format!("已保存 {}", session.account().name), cx);
            }
            Some(LoginIntent::Refresh(_)) => {
                window.push_notification(format!("已刷新 {} 的会话", session.account().name), cx);
            }
            Some(LoginIntent::ForPurpose(_, Some(resume))) => window.defer(cx, resume),
            Some(LoginIntent::ForPurpose(_, None)) => {
                window.push_notification(format!("已登录 {}", session.account().name), cx);
            }
            None => {}
        }
    }

    fn login_with_cookie(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        self.notice = None;
        let cookie = self.cookie.read(cx).value().to_string();
        let app = application(cx);
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { app.authentication().import_cookie(&cookie) })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.pending = None;
                match result {
                    Ok(session) => view.store_session(&session, window, cx),
                    Err(error) => view.notice = Some(error.to_string()),
                }
                cx.notify();
            });
        });
        self.pending = Some(("正在验证 Cookie…", task));
        cx.notify();
    }

    fn login_with_sms(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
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
            let _ = view.update_in(cx, |this, window, cx| {
                this.pending = None;
                match result {
                    Ok(Some(session)) => this.store_session(&session, window, cx),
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
        self.cancel_qr();
        self.qr = QrState::Loading;
        self.notice = None;
        let app = application(cx);
        self.polling = Some(cx.spawn_in(window, async move |view, cx| {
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
                        this.cancel_qr();
                        this.notice = Some(error);
                        cx.notify();
                    });
                    return;
                }
            };
            if view
                .update_in(cx, |this, _, cx| {
                    this.qr = QrState::ready(image, challenge.expires_at());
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
                    let waiting = match this.qr.advance(result) {
                        QrProgress::Waiting => true,
                        QrProgress::Expired => false,
                        QrProgress::Confirmed(session) => {
                            this.store_session(&session, window, cx);
                            false
                        }
                        QrProgress::Failed(error) => {
                            this.notice = Some(error.to_string());
                            false
                        }
                    };
                    if !waiting {
                        this.polling = None;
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

    fn save_qr(&mut self, pixels: Arc<GrayImage>, window: &Window, cx: &mut Context<Self>) {
        let directory = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
        let path = cx.prompt_for_new_path(&directory, Some("bilibili-login.png"));
        self.saving_qr = Some(cx.spawn_in(window, async move |view, cx| {
            let result = match path.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move {
                            pixels
                                .save_with_format(&path, ImageFormat::Png)
                                .map(|()| path)
                                .map_err(|error| format!("无法保存二维码：{error}"))
                        })
                        .await
                }
                Ok(Ok(None)) | Err(_) => {
                    let _ = view.update_in(cx, |this, _, cx| {
                        this.saving_qr = None;
                        cx.notify();
                    });
                    return;
                }
                Ok(Err(_)) => Err("无法打开保存对话框".into()),
            };
            let _ = view.update_in(cx, |this, window, cx| {
                this.saving_qr = None;
                match result {
                    Ok(path) => {
                        this.notice = None;
                        window.push_notification(format!("二维码已保存到 {}", path.display()), cx);
                    }
                    Err(error) => this.notice = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

impl Render for Login {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::current(window, cx);
        let busy = self.pending.is_some();
        let active = Method::ALL
            .iter()
            .position(|(method, _)| *method == self.method)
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
                if method == view.method {
                    return;
                }
                if view.method == Method::Password {
                    view.password.reset(window, cx);
                }
                view.method = method;
                view.pending = None;
                view.notice = None;
                if method == Method::Qr {
                    view.start_qr(window, cx);
                } else {
                    view.cancel_qr();
                }
                match method {
                    Method::Cookie => view.cookie.update(cx, |input, cx| input.focus(window, cx)),
                    Method::Password if view.pending.is_none() => view.password.focus(window, cx),
                    _ => {}
                }
                cx.notify();
            }));
        let content = match self.method {
            Method::Qr => self.qr_form(palette, busy, cx),
            Method::Cookie => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    Alert::warning(
                        "cookie-login-warning",
                        "粘贴浏览器里的 B 站 Cookie 可登录。要对 App 推荐提交「不感兴趣」等反馈，请使用扫码登录。",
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
                    Input::new(&self.cookie)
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
            .children(self.intent.as_ref().and_then(|intent| match intent {
                LoginIntent::Add => None,
                LoginIntent::Refresh(uid) => {
                    Some(muted(palette, format!("请重新登录 UID {uid}。")))
                }
                LoginIntent::ForPurpose(target, resume) => {
                    let purpose = target.purpose.label();
                    Some(muted(
                        palette,
                        match target.identity {
                            Identity::Guest if resume.is_some() => {
                                format!("登录后将此账号用于「{purpose}」，并继续原操作。")
                            }
                            Identity::Guest => format!("登录后将此账号用于「{purpose}」。"),
                            Identity::Saved(uid) => {
                                format!("请为「{purpose}」重新登录 UID {uid}，以继续原操作。")
                            }
                        },
                    ))
                }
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
            .children(self.password.status().map(|status| muted(palette, status)))
            .children(
                self.notice
                    .as_ref()
                    .map(|status| muted(palette, status.clone())),
            )
    }
}

impl Login {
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
        qr = match &self.qr {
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
                                button(
                                    "save-login-qr",
                                    "保存二维码",
                                    false,
                                    self.saving_qr.is_some(),
                                )
                                .on_click(cx.listener(
                                    move |view, _, window, cx| {
                                        view.save_qr(pixels.clone(), window, cx)
                                    },
                                )),
                            ),
                    )
            }
        };
        qr.child(
            button(
                "refresh-login-code",
                "刷新二维码",
                false,
                busy || matches!(self.qr, QrState::Loading),
            )
            .on_click(cx.listener(|view, _, window, cx| view.start_qr(window, cx))),
        )
    }
}
