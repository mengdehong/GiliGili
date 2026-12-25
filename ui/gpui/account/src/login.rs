use std::{
    io::Cursor,
    num::NonZeroU64,
    sync::Arc,
    time::{Duration, Instant},
};

use app_core::accounts::{
    Identity, LoginRequest, LoginTarget, Purpose, QrChallenge, Session,
    auth::{QrProgress, QrState},
};
use gpui_kit::{
    App, ClipboardItem, Context, Image, ImageFormat, Subscription, Task, Window,
    component::{
        WindowExt,
        button::Button,
        notification::{Notification, NotificationDelivery},
    },
    div,
    prelude::*,
    px, rgb,
};
use ui_nsh_widgets::login::{LoginPanel, LoginEvent, Matrix, Method, Qr, Export};
use super::host::{Scene, surface};
use ui_core::{
    accounts::AccountChanges,
    services::{CurrentSettings, application},
    watch_sync,
};
use ui_kit::ui::{self, DialogSize};

use super::Resume;
pub(super) enum LoginIntent {
    Add,
    Refresh(NonZeroU64),
    ForPurpose(LoginTarget, Option<Resume>),
}

impl LoginIntent {
    fn request(&self) -> LoginRequest {
        match self {
            Self::Add => LoginRequest::Add,
            Self::Refresh(uid) => LoginRequest::Refresh(*uid),
            Self::ForPurpose(target, _) => LoginRequest::ForPurpose(*target),
        }
    }
}

pub(super) fn open(intent: LoginIntent, window: &mut Window, cx: &mut App) {
    let login = cx.new(|cx| Login::new(intent, window, cx));
    window.open_dialog(cx, move |dialog, window, cx| {
        let on_close = login.downgrade();
        let palette = ui::Palette::current(window, cx);
        ui::dialog(dialog, window, DialogSize::Small)
            .max_w(ui::rem(352.).to_pixels(window.rem_size()))
            .bg(rgb(palette.popover))
            .border_color(palette.panel_border())
            .text_color(rgb(palette.panel_ink()))
            .px(ui::rem(16.))
            .pt(ui::rem(14.))
            .pb_0()
            .rounded(ui::rem(12.))
            .title("登录哔哩哔哩")
            .on_ok(|_, _, _| false)
            .child(login.clone())
            .on_close(move |_, _, cx| {
                let _ = on_close.update(cx, |login, _| login.cancel());
            })
    });
}

pub(super) struct Login {
    intent: Option<LoginIntent>,
    method: Method,
    qr: QrState<QrImage>,
    polling: Option<Task<()>>,
    importing_cookie: Option<Task<()>>,
    saving_qr: Option<Task<()>>,
    watch_sync_choice: Option<bool>,
    notice: Option<String>,
    _watch_sync_events: [Subscription; 2],
}

struct QrImage {
    link: String,
    matrix: Matrix,
    png: Arc<Image>,
}

impl Login {
    fn new(intent: LoginIntent, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut login = Self {
            intent: Some(intent),
            method: Method::Qr,
            qr: QrState::Idle,
            polling: None,
            importing_cookie: None,
            saving_qr: None,
            watch_sync_choice: None,
            notice: None,
            _watch_sync_events: [
                cx.observe_global::<AccountChanges>(Self::clear_stale_watch_sync_offer),
                cx.observe_global::<CurrentSettings>(Self::clear_stale_watch_sync_offer),
            ],
        };
        login.start_qr(window, cx);
        login
    }

    fn offers_watch_sync(&self, cx: &App) -> bool {
        watch_sync::onboarding_pending(cx)
            && self.intent.as_ref().is_some_and(|intent| {
                application(cx)
                    .accounts()
                    .and_then(|store| store.preview_login(intent.request()))
                    .is_ok_and(|assignment| assignment.binds_guest_history())
            })
    }

    fn clear_stale_watch_sync_offer(&mut self, cx: &mut Context<Self>) {
        if self.watch_sync_choice.is_some() && !self.offers_watch_sync(cx) {
            self.watch_sync_choice = None;
            cx.notify();
        }
    }

    fn cancel_qr(&mut self) {
        self.polling = None;
        self.qr = QrState::Idle;
    }

    fn cancel(&mut self) {
        self.intent = None;
        self.cancel_qr();
        self.importing_cookie = None;
        self.saving_qr = None;
        self.watch_sync_choice = None;
    }
}

impl QrImage {
    fn new(challenge: &QrChallenge) -> Result<Self, String> {
        let link = challenge.url().to_string();
        let error = || "无法绘制登录二维码".to_owned();
        let code = ui_core::qr::render(&link, ui_core::qr::Size::Large).ok_or_else(error)?;
        let matrix = Matrix::from_rgba(code.side, code.side, &code.rgba).ok_or_else(error)?;
        let render = image::RgbaImage::from_raw(code.side, code.side, code.rgba).ok_or_else(error)?;
        let mut png = Cursor::new(Vec::new());
        render
            .write_to(&mut png, image::ImageFormat::Png)
            .map_err(|_| "无法编码登录二维码".to_owned())?;
        Ok(Self {
            link,
            matrix,
            png: Arc::new(Image::from_bytes(ImageFormat::Png, png.into_inner())),
        })
    }
}

impl Login {
    fn store_session(
        &mut self,
        session: &Session,
        watch_sync_choice: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(intent) = self.intent.as_ref() else {
            return;
        };
        let saved = application(cx).accounts().and_then(|store| {
            let outcome = store.login(intent.request(), session)?;
            Ok((store, outcome))
        });
        let (store, outcome) = match saved {
            Ok(saved) => saved,
            Err(error) => {
                self.notice = Some(error);
                return;
            }
        };

        let intent = self.intent.take();
        self.cancel();
        AccountChanges::notify(cx, None);
        let watch_sync_save_failed = watch_sync_choice
            .filter(|_| outcome.bound_guest_history && watch_sync::onboarding_pending(cx))
            .is_some_and(|enabled| watch_sync::set_enabled(enabled, cx).is_err());
        window.close_dialog(cx);
        match intent {
            Some(LoginIntent::Add) => {
                let account = session.account();
                let identity = Identity::Saved(account.mid);
                let offer_recommendations = store
                    .selected(Purpose::Recommendations)
                    .is_ok_and(|selected| selected != identity);
                window.push_notification(
                    Notification::success(format!("已保存 {}", account.name))
                        .delivery(NotificationDelivery::InApp)
                        .when(offer_recommendations, |notification| {
                            notification.action(move |_, _, cx| {
                                Button::new("use-saved-recommendation-account")
                                    .label("用于推荐与搜索")
                                    .on_click(cx.listener(move |notification, _, window, cx| {
                                        let result = application(cx).accounts().and_then(|store| {
                                            AccountChanges::switch(
                                                store.as_ref(),
                                                Some(Purpose::Recommendations),
                                                identity,
                                                cx,
                                            )
                                        });
                                        match result {
                                            Ok(()) => {
                                                notification.dismiss(window, cx);
                                                window.push_notification("已切换推荐与搜索账号", cx);
                                            }
                                            Err(error) => window.push_notification(
                                                format!("无法切换推荐与搜索账号。{error}"),
                                                cx,
                                            ),
                                        }
                                    }))
                            })
                        }),
                    cx,
                );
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
        if watch_sync_save_failed {
            window.push_notification(
                Notification::warning("已登录，但无法保存观看记录同步设置。请在设置中重试。")
                    .delivery(NotificationDelivery::InApp),
                cx,
            );
        }
    }

    fn login_with_cookie(&mut self, cookie: String, window: &Window, cx: &mut Context<Self>) {
        if self.importing_cookie.is_some() {
            return;
        }
        self.notice = None;

        let app = application(cx);
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { app.authentication().import_cookie(&cookie) })
                .await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.importing_cookie = None;
                match result {
                    Ok(session) => view.store_session(&session, None, window, cx),
                    Err(error) => view.notice = Some(error.to_string()),
                }
                cx.notify();
            });
        });
        self.importing_cookie = Some(task);
        cx.notify();
    }

    fn start_qr(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.cancel_qr();
        self.qr = QrState::Loading;
        self.notice = None;
        let app = application(cx);
        self.watch_sync_choice = self
            .offers_watch_sync(cx)
            .then_some(self.watch_sync_choice.unwrap_or(true));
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
            let deadline = challenge.expires_at();
            if view
                .update(cx, |this, cx| {
                    this.qr = QrState::ready(image, deadline);
                    cx.notify();
                })
                .is_err()
            {
                return;
            }
            loop {
                executor
                    .timer(
                        Duration::from_secs(2).min(deadline.saturating_duration_since(Instant::now())),
                    )
                    .await;
                if Instant::now() >= deadline {
                    let _ = view.update(cx, |this, cx| {
                        this.qr.advance(Ok(app_core::accounts::auth::QrPoll::Expired));
                        this.polling = None;
                        cx.notify();
                    });
                    break;
                }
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
                            this.store_session(&session, this.watch_sync_choice, window, cx);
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

    fn save_qr(&mut self, png: Arc<Image>, window: &Window, cx: &mut Context<Self>) {
        let directory = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
        let path = cx.prompt_for_new_path(&directory, Some("bilibili-login.png"));
        self.saving_qr = Some(cx.spawn_in(window, async move |view, cx| {
            let result = match path.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move {
                            std::fs::write(&path, png.bytes())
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

const IMPORT: &str = "account-cookie-status";

#[derive(PartialEq)]
struct Panel {
    form: LoginPanel,
    busy: bool,
    notice: Option<String>,
}

impl Scene for Panel {
    type Event = LoginEvent;
    fn body(
        &self,
        ctx: super::Memo<super::ControlStyle>,
        send: impl Fn(LoginEvent) + Copy + 'static,
    ) -> super::View {
        use nsh_core::prelude::{signal, on_host_event};
        let busy = signal(self.busy);
        let notice = signal(self.notice.clone());
        on_host_event(IMPORT, move |status| {
            busy.set(status.as_bool().unwrap_or(false));
            notice.set(status.as_str().map(str::to_owned));
        });
        self.form.view(ctx, busy, notice, send)
    }

    fn update(&self, previous: &Self, app: &nsh_platform_gpui::AppView) -> bool {
        if self.form.method != Method::Cookie || previous.form.method != Method::Cookie {
            return false;
        }
        let value = self
            .notice
            .clone()
            .map_or_else(|| nsh_core::JsonValue::Bool(self.busy), nsh_core::JsonValue::String);
        app.send_host_event_now(IMPORT, value).is_ok()
    }
}

impl Login {
    fn hint(&self) -> Option<String> {
        match self.intent.as_ref()? {
            LoginIntent::Add => None,
            LoginIntent::Refresh(uid) => Some(format!("请重新登录 UID {uid}。")),
            LoginIntent::ForPurpose(target, resume) => {
                let purpose = target.purpose.label();
                Some(match target.identity {
                    Identity::Guest if resume.is_some() => {
                        format!("登录后将此账号用于「{purpose}」，并继续原操作。")
                    }
                    Identity::Guest => format!("登录后将此账号用于「{purpose}」。"),
                    Identity::Saved(uid) => {
                        format!("请为「{purpose}」重新登录 UID {uid}，以继续原操作。")
                    }
                })
            }
        }
    }
    fn event(&mut self, event: LoginEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.intent.is_none() || self.importing_cookie.is_some() {
            return;
        }
        match event {
            LoginEvent::Select(method) => {
                self.method = method;
                self.notice = None;
                if method == Method::Qr {
                    self.start_qr(window, cx);
                } else {
                    self.cancel_qr();
                }
            }
            LoginEvent::Refresh => self.start_qr(window, cx),
            LoginEvent::Import(cookie) => self.login_with_cookie(cookie, window, cx),
            LoginEvent::WatchSync(value) => {
                if self.offers_watch_sync(cx) {
                    self.watch_sync_choice = Some(value);
                }
            }
            LoginEvent::Export(action) => {
                let QrState::Ready { content, expires_at, scanned: false } = &self.qr else {
                    return;
                };
                if *expires_at <= Instant::now() {
                    return;
                }
                match action {
                    Export::CopyImage => cx.write_to_clipboard(ClipboardItem::new_image(&content.png)),
                    Export::CopyLink => {
                        cx.write_to_clipboard(ClipboardItem::new_string(content.link.clone()))
                    }
                    Export::Save if self.saving_qr.is_none() => {
                        self.save_qr(content.png.clone(), window, cx)
                    }
                    Export::Save => {}
                }
            }
        }
        cx.notify();
    }
}

impl Render for Login {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (qr, deadline) = match &self.qr {
            QrState::Idle => (Qr::Error("二维码不可用".into()), None),
            QrState::Loading => (Qr::Loading, None),
            QrState::Ready { content, expires_at, scanned } if *expires_at > Instant::now() => (
                if *scanned {
                    Qr::Scanned
                } else {
                    Qr::Ready(content.matrix.clone())
                },
                Some(*expires_at),
            ),
            _ => (Qr::Expired, None),
        };
        let model = Panel {
            form: LoginPanel {
                method: self.method,
                hint: self.hint(),
                qr,
                deadline,
                saving: self.saving_qr.is_some(),
                sync: self.watch_sync_choice.filter(|_| watch_sync::onboarding_pending(cx)),
            },
            busy: self.importing_cookie.is_some(),
            notice: self.notice.clone(),
        };
        let weak = cx.weak_entity();
        div()
            .id("login-form")
            .w_full()
            .min_h_0()
            .overflow_y_scroll()
            .max_h((window.viewport_size().height - px(128. * ui::scale(window))).max(px(120.)))
            .child(surface(("login", cx.entity_id()), model, move |event, window, cx| {
                let _ = weak.update(cx, |view, cx| view.event(event, window, cx));
            }))
    }
}

#[cfg(all(test, debug_assertions))]
pub(super) mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, component::Root};
    use std::{rc::Rc, cell::RefCell};
    use ui_kit::ui::Palette;

    pub(crate) fn watch_sync(app: &mut TestAppContext) {
        crate::host::verify_switch(
            app,
            "watch-sync",
            |enabled| Panel {
                form: LoginPanel {
                    method: Method::Qr,
                    hint: None,
                    qr: Qr::Loading,
                    deadline: None,
                    saving: false,
                    sync: Some(enabled),
                },
                busy: false,
                notice: None,
            },
            |event| matches!(event, LoginEvent::WatchSync(true)),
        );
    }

    pub(crate) fn cookie_can_be_corrected_and_resubmitted_after_rejection(app: &mut TestAppContext) {
        let submitted = Rc::new(RefCell::new(Vec::new()));
        let mut surface_app = None;
        let (_root, cx) = app.add_window_view(|window, cx| {
            let panel = Panel {
                form: LoginPanel {
                    method: Method::Cookie,
                    hint: None,
                    qr: Qr::Loading,
                    deadline: None,
                    saving: false,
                    sync: None,
                },
                busy: false,
                notice: None,
            };
            let received = submitted.clone();
            let mount = surface("cookie", panel, move |event, _, _| {
                if let LoginEvent::Import(value) = event {
                    received.borrow_mut().push(value);
                }
            })
            .mount(Palette::DARK, window, cx);
            struct Form(crate::host::Mounted<Panel>);
            impl Render for Form {
                fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                    div().w(px(320.)).child(self.0.app.clone())
                }
            }
            surface_app = Some(mount.app.clone());
            let form = cx.new(|_| Form(mount));
            Root::new(form, window, cx)
        });
        let surface_app = surface_app.unwrap();
        cx.run_until_parked();
        let field = cx.update(|_, cx| {
            let mut field = None;
            surface_app.read(cx).visit_element_bounds(|name, bounds| {
                if name == "bilibili-cookie" {
                    field = Some(bounds.center());
                }
            });
            field.unwrap()
        });
        cx.simulate_click(field, gpui::Modifiers::default());
        cx.simulate_input("sample");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(*submitted.borrow(), ["sample"]);
        for status in [
            nsh_core::JsonValue::Bool(true),
            nsh_core::JsonValue::String("请重试".into()),
        ] {
            cx.update(|_, cx| surface_app.read(cx).send_host_event_now(IMPORT, status).unwrap());
            cx.run_until_parked();
        }
        cx.simulate_click(field, gpui::Modifiers::default());
        cx.simulate_keystrokes("end");
        cx.simulate_input("2");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(*submitted.borrow(), ["sample", "sample2"]);
    }
}
