use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use giligili::bilibili::{
    Api,
    accounts::{Identity, QrChallenge, QrPoll, Session},
};
use gpui_kit::{
    ClipboardItem, Context, Div, Entity, RenderImage, Task, Window, base::input::InputState,
    component::input::Input, div, img, prelude::*, px,
};
use image::{DynamicImage, Frame, GrayImage, ImageFormat, Luma};
use qrcode::QrCode;
use smallvec::smallvec;

use crate::web_login::{self, Entry};

use super::{AccountView, button, muted, section};

pub(super) struct Login {
    cookie: Entity<InputState>,
    qr: Qr,
    polling: Option<Task<()>>,
}

enum Qr {
    Idle,
    Loading,
    Ready(QrImage),
    Expired,
}

struct QrImage {
    link: String,
    expires_at: Instant,
    scanned: bool,
    image: Arc<RenderImage>,
    pixels: Arc<GrayImage>,
}

impl Login {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AccountView>) -> Self {
        Self {
            cookie: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("粘贴 B 站 Cookie")
                    .masked(true)
            }),
            qr: Qr::Idle,
            polling: None,
        }
    }

    pub(super) fn cancel_qr(&mut self) {
        self.polling = None;
        self.qr = Qr::Idle;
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
            expires_at: challenge.expires_at(),
            scanned: false,
            image: Arc::new(RenderImage::new(smallvec![Frame::new(render)])),
            pixels: Arc::new(pixels),
        })
    }
}

impl AccountView {
    fn store_session(&mut self, session: &Session, cx: &mut Context<Self>) -> bool {
        if let Some(recovery) = &self.recovery {
            let target = recovery.target;
            if let Identity::Saved(uid) = target.identity
                && session.account().mid != uid
            {
                self.notice = Some(format!("请登录原账号 UID {uid}。"));
                return false;
            }
            match self.with_store(|store| store.renew(session, target.purpose, target.identity)) {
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
        let saved = self.with_store(|store| store.save(session));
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
            move |api| api.import_cookie(&cookie),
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

    fn login_with_web(&mut self, entry: Entry, window: &Window, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        self.login.cancel_qr();
        self.notice = None;
        let api = cx.global::<Api>().clone();
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = match web_login::authenticate(entry).await {
                Ok(Some(cookie)) => cx
                    .background_executor()
                    .spawn(async move { api.import_cookie(&cookie).map(Some) })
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
        let hint = match entry {
            Entry::Password => "请在 B 站登录窗口输入账号和密码。",
            Entry::Sms => "请在 B 站登录窗口切换到短信标签并输入手机号。",
        };
        self.pending = Some((hint, task));
        cx.notify();
    }

    fn start_qr(&mut self, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        self.login.cancel_qr();
        self.login.qr = Qr::Loading;
        self.notice = None;
        let api = cx.global::<Api>().clone();
        self.login.polling = Some(cx.spawn(async move |view, cx| {
            let executor = cx.background_executor().clone();
            let begin_api = api.clone();
            let begin = executor
                .spawn(async move {
                    let challenge = begin_api.begin_qr().map_err(|error| error.to_string())?;
                    let image = QrImage::new(&challenge)?;
                    Ok::<_, String>((Arc::new(challenge), image))
                })
                .await;
            let (challenge, image) = match begin {
                Ok(value) => value,
                Err(error) => {
                    let _ = view.update(cx, |this, cx| {
                        this.login.cancel_qr();
                        this.notice = Some(error);
                        cx.notify();
                    });
                    return;
                }
            };
            if view
                .update(cx, |this, cx| {
                    this.login.qr = Qr::Ready(image);
                    cx.notify();
                })
                .is_err()
            {
                return;
            }
            loop {
                executor.timer(Duration::from_secs(2)).await;
                let poll_api = api.clone();
                let challenge = challenge.clone();
                let result = executor
                    .spawn(async move { poll_api.poll_qr(&challenge) })
                    .await;
                let waiting = view.update(cx, |this, cx| {
                    let waiting = match result {
                        Ok(QrPoll::WaitingForScan | QrPoll::WaitingForConfirmation) => {
                            if let Qr::Ready(image) = &mut this.login.qr {
                                image.scanned =
                                    matches!(result, Ok(QrPoll::WaitingForConfirmation));
                            }
                            true
                        }
                        Ok(QrPoll::Expired) => {
                            this.login.qr = Qr::Expired;
                            false
                        }
                        Ok(QrPoll::Confirmed(session)) => {
                            this.login.qr = Qr::Idle;
                            this.store_session(&session, cx);
                            false
                        }
                        Err(error) => {
                            this.login.qr = Qr::Idle;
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

    pub(super) fn render_login(&self, cx: &Context<Self>) -> Div {
        let busy = self.pending.is_some();
        let actions = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                button(
                    "login-qr",
                    if matches!(self.login.qr, Qr::Idle) {
                        "生成二维码"
                    } else {
                        "刷新二维码"
                    },
                    true,
                    busy,
                )
                .on_click(cx.listener(|this, _, _, cx| this.start_qr(cx))),
            )
            .children(Entry::ALL.map(|entry| {
                let id = match entry {
                    Entry::Password => "login-password",
                    Entry::Sms => "login-sms",
                };
                button(id, entry.label(), false, busy).on_click(
                    cx.listener(move |this, _, window, cx| this.login_with_web(entry, window, cx)),
                )
            }));
        let mut qr = div().flex().flex_col().items_start().gap_2().child(actions);
        qr = match &self.login.qr {
            Qr::Idle => qr,
            Qr::Loading => qr.child(muted("正在获取二维码…")),
            Qr::Expired => qr.child(muted("二维码已过期，请刷新")),
            Qr::Ready(image) => {
                let link = image.link.clone();
                let pixels = image.pixels.clone();
                let remaining = image
                    .expires_at
                    .saturating_duration_since(Instant::now())
                    .as_secs();
                let status = if image.scanned {
                    "已扫码，请在 B 站 App 确认"
                } else {
                    "请用 B 站 App 扫码"
                };
                qr.child(img(image.image.clone()).size(px(204.)))
                    .child(muted(format!("{status} · 剩余 {remaining} 秒")))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                button("copy-login-link", "复制登录链接", false, false).on_click(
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
                                        Self::save_qr(pixels.clone(), cx);
                                    }),
                                ),
                            ),
                    )
            }
        };
        section("登录 B 站")
            .child(qr)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.login.cookie).disabled(busy)),
                    )
                    .child(button("cookie-login", "Cookie 登录", false, busy).on_click(
                        cx.listener(|this, _, window, cx| this.login_with_cookie(window, cx)),
                    )),
            )
            .child(muted("用哔哩哔哩 App 扫码登录后可提交推荐反馈和点踩。密码、短信和 Cookie 登录仅获取 Web 会话。"))
    }
}
