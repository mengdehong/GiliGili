use std::{rc::Rc, time::Duration};

use mobile_client::{
    catalog::Target,
    incoming::{self, Incoming},
    web::{
        AuthMode, Route, SessionKey, clear_host_payload, host_label, is_allowed_url,
        is_http_scheme, main_session,
    },
};
use nsh_core::{element::WebNavigation, prelude::*};
use serde_json::Value;

use crate::{
    Shell, Task,
    kit::{
        sheet::{SheetConfig, adaptive_sheet, sheet_row},
        status::{Notice, copy_text},
        style::*,
    },
    spawn_in, tokens,
};

pub(crate) type ErrorHook = Rc<dyn Fn(&str)>;
type TargetHook = Rc<dyn Fn(Target)>;
type NotifyHook = Rc<dyn Fn(String)>;

#[derive(Clone)]
pub(crate) struct WebRequest {
    pub url: String,
    pub title: Option<String>,
    pub auth: AuthMode,
    pub allow_native_intercept: bool,
    pub on_close: Option<Rc<dyn Fn()>>,
    pub on_error: Option<ErrorHook>,
}

impl WebRequest {
    pub fn bilibili(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            title: None,
            auth: AuthMode::MainAccount,
            allow_native_intercept: false,
            on_close: None,
            on_error: None,
        }
    }

    pub fn anonymous(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            title: None,
            auth: AuthMode::Anonymous,
            allow_native_intercept: false,
            on_close: None,
            on_error: None,
        }
    }

    pub fn link(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            title: None,
            auth: AuthMode::MainAccount,
            allow_native_intercept: true,
            on_close: None,
            on_error: None,
        }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn on_close(mut self, hook: impl Fn() + 'static) -> Self {
        self.on_close = Some(Rc::new(hook));
        self
    }

    pub fn on_error(mut self, hook: impl Fn(&str) + 'static) -> Self {
        self.on_error = Some(Rc::new(hook));
        self
    }
}

#[derive(Clone)]
struct ActivePage {
    id: u64,
    initial_url: String,
    fallback_title: String,
    auth: AuthMode,
    on_close: Option<Rc<dyn Fn()>>,
    on_error: Option<ErrorHook>,
}

#[derive(Clone, Default, PartialEq, Eq)]
struct NavState {
    url: String,
    title: String,
    loading: bool,
    can_go_back: bool,
    can_go_forward: bool,
}

#[derive(Clone, PartialEq, Eq)]
enum LoadError {
    Network(String),
    Terminated(String),
}

#[derive(Clone, Copy)]
pub(crate) struct WebOverlay {
    owner: Owner,
    active: Signal<Option<ActivePage>>,
    syncing: Signal<bool>,
    nav: Signal<NavState>,
    error: Signal<Option<LoadError>>,
    blocked_external: Signal<Option<String>>,
    menu_open: Signal<bool>,
    toast: Signal<Option<SharedString>>,
    synced_session: Stored<Option<SessionKey>>,
    open_task: Task,
    clear_task: Task,
    toast_task: Task,
    web_ref: Stored<ElementRef>,
    generation: Stored<u64>,
    target_handler: Stored<Option<TargetHook>>,
    notify_handler: Stored<Option<NotifyHook>>,
}

impl WebOverlay {
    pub(crate) fn new() -> Self {
        Self {
            owner: Owner::current(),
            active: signal_with(None, SignalEquals::Never),
            syncing: signal(false),
            nav: signal(NavState::default()),
            error: signal(None),
            blocked_external: signal(None),
            menu_open: signal(false),
            toast: signal(None),
            synced_session: stored(None),
            open_task: Task::new(),
            clear_task: Task::new(),
            toast_task: Task::new(),
            web_ref: stored(element_ref()),
            generation: stored(0),
            target_handler: stored(None),
            notify_handler: stored(None),
        }
    }

    pub(crate) fn bind_handlers(
        self,
        on_target: impl Fn(Target) + 'static,
        on_notify: impl Fn(String) + 'static,
    ) {
        self.target_handler.replace(Some(Rc::new(on_target)));
        self.notify_handler.replace(Some(Rc::new(on_notify)));
    }

    pub(crate) fn visible(self) -> bool {
        self.active.with(Option::is_some)
    }

    pub(crate) fn visible_untracked(self) -> bool {
        self.active.with_untracked(Option::is_some)
    }

    fn next_generation(self) -> u64 {
        self.generation.with(|current| {
            *current = current.wrapping_add(1).max(1);
            *current
        })
    }

    fn emit_notice(self, message: String, on_error: Option<&ErrorHook>) {
        if let Some(hook) = on_error {
            hook(&message);
        } else if let Some(notify) = self.notify_handler.get() {
            notify(message);
        }
    }

    fn show_toast(self, message: impl Into<SharedString>) {
        self.toast.set(Some(message.into()));
        self.toast_task.start(async move {
            timer(Duration::from_secs(2)).await;
            self.toast.set(None);
        });
    }

    pub(crate) fn open_external(self, url: String, on_error: Option<ErrorHook>) {
        spawn_in(self.owner, async move {
            if !open_url(url).await {
                self.emit_notice("无法打开浏览器".into(), on_error.as_ref());
            }
        });
    }

    pub(crate) fn on_identity_changed(self, shell: Shell) {
        self.close_internal(false);
        self.synced_session.replace(None);
        if shell.tv {
            return;
        }
        self.clear_task.start(async move {
            let _ = host_call("giligili.webSession", clear_host_payload()).await;
        });
    }

    pub(crate) fn close(self) {
        self.close_internal(true);
    }

    fn close_internal(self, run_hook: bool) {
        self.open_task.cancel();
        self.next_generation();
        self.syncing.set(false);
        self.menu_open.set(false);
        self.blocked_external.set(None);
        self.error.set(None);
        self.toast.set(None);
        self.toast_task.cancel();
        let previous = self.active.with_untracked(Clone::clone);
        self.active.set(None);
        self.nav.set(NavState::default());
        if run_hook
            && let Some(page) = previous
            && let Some(on_close) = page.on_close
        {
            on_close();
        }
    }

    pub(crate) fn open(self, shell: Shell, req: WebRequest) {
        let trimmed = req.url.trim().to_owned();
        if trimmed.is_empty() {
            self.emit_notice("链接无效".into(), req.on_error.as_ref());
            return;
        }
        if req.allow_native_intercept {
            match mobile_client::web::classify(&trimmed) {
                Route::Native(target) => {
                    if let Some(open_target) = self.target_handler.get() {
                        open_target(target);
                        return;
                    }
                }
                Route::Short(short) => {
                    let on_error = req.on_error.clone();
                    let client = shell.client.get();
                    self.open_task.start(async move {
                        let resolved = client
                            .read(app_core::network::Priority::Interactive, move |app| {
                                short.resolve(app)
                            })
                            .await;
                        if let Ok(target) = resolved
                            && let Some(open_target) = self.target_handler.get()
                        {
                            open_target(target);
                            return;
                        }
                        self.open_external(trimmed, on_error);
                    });
                    return;
                }
                Route::External(url) => {
                    if !shell.tv && !shell.policy_untracked().is_tv() {
                        self.open_external(url, req.on_error);
                    }
                    return;
                }
                Route::Rejected => {
                    self.emit_notice("无法打开链接".into(), req.on_error.as_ref());
                    return;
                }
                Route::InApp(_) => {}
            }
        } else if !is_allowed_url(&trimmed) {
            if !shell.tv && !shell.policy_untracked().is_tv() {
                self.open_external(trimmed, req.on_error);
            }
            return;
        }

        if shell.tv || shell.policy_untracked().is_tv() {
            return;
        }

        let id = self.next_generation();
        let fallback_title = req
            .title
            .filter(|t| !t.trim().is_empty())
            .or_else(|| host_label(&trimmed))
            .unwrap_or_else(|| "网页".into());
        let auth = req.auth;
        let on_error = req.on_error.clone();
        self.web_ref.replace(element_ref());
        self.menu_open.set(false);
        self.blocked_external.set(None);
        self.error.set(None);
        self.toast.set(None);
        self.nav.set(NavState {
            url: trimmed.clone(),
            title: String::new(),
            loading: true,
            can_go_back: false,
            can_go_forward: false,
        });
        self.active.set(Some(ActivePage {
            id,
            initial_url: trimmed.clone(),
            fallback_title,
            auth,
            on_close: req.on_close,
            on_error: req.on_error,
        }));
        self.syncing.set(true);

        let client = shell.client.get();
        self.open_task.start(async move {
            let available = web_view_available().await;
            if self.generation.get() != id {
                return;
            }
            if !available {
                self.close_internal(false);
                spawn_in(self.owner, async move {
                    if open_url(trimmed).await {
                        self.emit_notice(
                            "当前设备不支持应用内网页，已使用浏览器打开".into(),
                            on_error.as_ref(),
                        );
                    } else {
                        self.emit_notice("无法打开链接".into(), on_error.as_ref());
                    }
                });
                return;
            }
            if auth == AuthMode::MainAccount
                && let Ok(session) = client
                    .read(app_core::network::Priority::Interactive, main_session)
                    .await
            {
                if self.generation.get() != id {
                    return;
                }
                let target_key = session.key;
                let needs_sync = match self.synced_session.get() {
                    Some(previous) => previous != target_key,
                    None => !session.is_guest(),
                };
                if needs_sync {
                    let payload = session.into_host_payload();
                    if matches!(
                        host_call("giligili.webSession", payload).await,
                        Ok(Value::Bool(true))
                    ) {
                        if self.generation.get() != id {
                            return;
                        }
                        self.synced_session.replace(Some(target_key));
                    }
                }
            }
            if self.generation.get() != id {
                return;
            }
            self.syncing.set(false);
        });
    }

    pub(crate) fn key(self, key: &str) -> bool {
        if !self.visible_untracked() {
            return false;
        }
        if matches!(key, "back" | "escape" | "esc" | "GoBack" | "BrowserBack") {
            if self.menu_open.get_untracked() {
                self.menu_open.set(false);
                return true;
            }
            if self.blocked_external.with_untracked(Option::is_some) {
                self.blocked_external.set(None);
                return true;
            }
            if self.error.with_untracked(Option::is_none)
                && self.nav.with_untracked(|nav| nav.can_go_back)
                && !self.syncing.get_untracked()
            {
                self.web_ref.with(|r| r.go_back());
                return true;
            }
            self.close();
            return true;
        }
        true
    }

    fn handle_error(self, page_id: u64, message: &str) {
        if self.generation.get() != page_id {
            return;
        }
        if let Some(blocked) = parse_blocked_navigation(message) {
            if is_http_scheme(blocked) {
                self.blocked_external.set(Some(blocked.to_owned()));
            }
            return;
        }
        if self
            .error
            .with_untracked(|e| matches!(e, Some(LoadError::Terminated(_))))
        {
            return;
        }
        self.nav.update(|nav| nav.loading = false);
        self.error.set(Some(LoadError::Network(message.to_owned())));
    }

    fn handle_unavailable(self, page_id: u64) {
        if self.generation.get() != page_id {
            return;
        }
        let Some(page) = self.active.with_untracked(Clone::clone) else {
            return;
        };
        let url = self.nav.with_untracked(|nav| {
            if nav.url.is_empty() {
                page.initial_url.clone()
            } else {
                nav.url.clone()
            }
        });
        self.close_internal(false);
        let on_error = page.on_error;
        spawn_in(self.owner, async move {
            if open_url(url).await {
                self.emit_notice(
                    "当前设备不支持应用内网页，已使用浏览器打开".into(),
                    on_error.as_ref(),
                );
            } else {
                self.emit_notice("无法打开链接".into(), on_error.as_ref());
            }
        });
    }

    fn handle_terminated(self, page_id: u64, message: &str) {
        if self.generation.get() != page_id {
            return;
        }
        self.nav.update(|nav| nav.loading = false);
        let detail = if message.trim().is_empty() {
            "网页进程已中断".to_owned()
        } else {
            message.to_owned()
        };
        self.error.set(Some(LoadError::Terminated(detail)));
    }

    fn current_url(self, fallback: &str) -> String {
        self.nav.with_untracked(|nav| {
            if nav.url.is_empty() {
                fallback.to_owned()
            } else {
                nav.url.clone()
            }
        })
    }

    pub(crate) fn view(self, shell: Shell) -> View {
        let ctx = shell.ui_ctx;
        view()
            .absolute()
            .inset_0()
            .pointer_events(move || {
                if self.visible() {
                    PointerEvents::Auto
                } else {
                    PointerEvents::None
                }
            })
            .child(dynamic(move || {
                let page = self.active.get()?;
                let page_id = page.id;
                let initial_url = page.initial_url.clone();
                let fallback_title = page.fallback_title.clone();
                let auth = page.auth;
                let on_error = page.on_error.clone();
                let web_handle = self.web_ref.get();

                let header = self.header(shell, initial_url.clone(), fallback_title, web_handle);
                let body = view()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .relative()
                    .bg(BG)
                    .child(dynamic(move || {
                        if self.syncing.get() {
                            return Notice::Loading
                                .panel(ctx, "正在准备网页…", None)
                                .into_element();
                        }
                        let web = web_view(initial_url.clone())
                            .element_ref(&web_handle)
                            .flex_1()
                            .w_full()
                            .h_full()
                            .min_h_0()
                            .incognito(auth == AuthMode::Anonymous)
                            .back_forward_gestures(true)
                            .test_id("in-app-webview")
                            .on_load_start(move |nav: &WebNavigation| {
                                if self.generation.get() != page_id {
                                    return;
                                }
                                self.error.set(None);
                                self.blocked_external.set(None);
                                self.nav.set(NavState {
                                    url: nav.url.clone(),
                                    title: nav.title.clone(),
                                    loading: true,
                                    can_go_back: nav.can_go_back,
                                    can_go_forward: nav.can_go_forward,
                                });
                            })
                            .on_load(move |nav: &WebNavigation| {
                                if self.generation.get() != page_id {
                                    return;
                                }
                                self.nav.set(NavState {
                                    url: nav.url.clone(),
                                    title: nav.title.clone(),
                                    loading: false,
                                    can_go_back: nav.can_go_back,
                                    can_go_forward: nav.can_go_forward,
                                });
                            })
                            .on_navigation_state_change(move |nav: &WebNavigation| {
                                if self.generation.get() != page_id {
                                    return;
                                }
                                self.nav.set(NavState {
                                    url: nav.url.clone(),
                                    title: nav.title.clone(),
                                    loading: nav.loading,
                                    can_go_back: nav.can_go_back,
                                    can_go_forward: nav.can_go_forward,
                                });
                            })
                            .on_error(move |msg: &str| self.handle_error(page_id, msg))
                            .on_unavailable(move |_: &str| self.handle_unavailable(page_id))
                            .on_process_terminated(move |msg: &str| {
                                self.handle_terminated(page_id, msg)
                            });
                        web.into_element()
                    }))
                    .child(self.error_overlay(ctx, page.initial_url.clone(), on_error.clone()))
                    .child(self.blocked_banner(ctx, on_error.clone()))
                    .child(self.toast_pill());

                let container = view()
                    .test_id("web-overlay")
                    .flex_col()
                    .bg(BG)
                    .overflow_hidden()
                    .when(!ctx.get().is_tablet(), |v| {
                        v.size_full()
                            .pt(move || safe_area().top)
                            .pb(move || px(safe_area().bottom.0.max(keyboard_height().0)))
                    })
                    .when(ctx.get().is_tablet(), |v| {
                        v.w(move || px((ctx.get().viewport.width.0 - 64.).clamp(360., 960.)))
                            .h(move || {
                                let kb = keyboard_height().0;
                                px((ctx.get().viewport.height.0 - 48. - kb).clamp(320., 860.))
                            })
                            .rounded(px(tokens::radius::LG))
                            .border_1()
                            .border_color(tokens::BORDER)
                    })
                    .child(header)
                    .child(self.progress_bar())
                    .child(body);

                let root = if ctx.get().is_tablet() {
                    view()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .bg(move || rgb(0).opacity(0.56))
                        .child(
                            view()
                                .absolute()
                                .inset_0()
                                .test_id("web-backdrop")
                                .on_press(move || self.close()),
                        )
                        .child(container)
                } else {
                    view().size_full().child(container)
                };

                Some(
                    root.child(self.more_menu(ctx, page.initial_url, on_error))
                        .into_element(),
                )
            }))
    }

    fn header(
        self,
        shell: Shell,
        initial_url: String,
        fallback_title: String,
        web_handle: ElementRef,
    ) -> View {
        let ctx = shell.ui_ctx;
        let reload_ref = web_handle;
        let back_ref = web_handle;
        let title_fallback = fallback_title;
        let url_fallback = initial_url;
        view()
            .flex_none()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .h(px(52.))
            .bg(BAR)
            .border_b_1()
            .border_color(tokens::hairline)
            .child(header_icon_button(
                ctx,
                "web-close",
                "关闭网页",
                CLOSE,
                || true,
                move || self.close(),
            ))
            .child(dynamic(move || {
                let can_back = self.nav.with(|n| n.can_go_back) && !self.syncing.get();
                can_back.then(|| {
                    header_icon_button(
                        ctx,
                        "web-back",
                        "后退",
                        BACK,
                        || true,
                        move || back_ref.go_back(),
                    )
                })
            }))
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .flex_col()
                    .justify_center()
                    .px(px(4.))
                    .child(
                        text(move || {
                            let current = self.nav.with(|n| n.title.clone());
                            let value = current.trim();
                            if value.is_empty() {
                                SharedString::from(title_fallback.clone())
                            } else {
                                SharedString::from(value.to_owned())
                            }
                        })
                        .test_id("web-title")
                        .text_size(px(15.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(PRIMARY)
                        .number_of_lines(1),
                    )
                    .child(
                        text(move || {
                            let current = self.nav.with(|n| {
                                if n.url.is_empty() {
                                    url_fallback.clone()
                                } else {
                                    n.url.clone()
                                }
                            });
                            SharedString::from(host_label(&current).unwrap_or_default())
                        })
                        .test_id("web-host")
                        .text_size(px(11.))
                        .text_color(MUTED)
                        .number_of_lines(1),
                    ),
            )
            .child(dynamic(move || {
                let loading = self.syncing.get() || self.nav.with(|n| n.loading);
                header_icon_button(
                    ctx,
                    "web-reload",
                    if loading { "停止加载" } else { "刷新" },
                    if loading { CLOSE } else { REFRESH },
                    move || !self.syncing.get(),
                    move || {
                        if loading {
                            reload_ref.stop_loading();
                            self.nav.update(|n| n.loading = false);
                        } else {
                            self.error.set(None);
                            self.blocked_external.set(None);
                            reload_ref.reload();
                        }
                    },
                )
            }))
            .child(header_icon_button(
                ctx,
                "web-menu",
                "更多网页操作",
                MORE_HORIZ,
                || true,
                move || self.menu_open.set(true),
            ))
    }

    fn progress_bar(self) -> View {
        view().flex_none().w_full().h(px(2.)).bg(move || {
            if self.syncing.get() || self.nav.with(|n| n.loading) {
                tokens::ACCENT.rgba()
            } else {
                transparent()
            }
        })
    }

    fn error_overlay(
        self,
        ctx: Memo<crate::policy::UiContext>,
        initial_url: String,
        on_error: Option<ErrorHook>,
    ) -> View {
        view()
            .absolute()
            .inset_0()
            .pointer_events(move || {
                if self.error.with(Option::is_some) {
                    PointerEvents::Auto
                } else {
                    PointerEvents::None
                }
            })
            .child(dynamic(move || {
                let err = self.error.get()?;
                let (title, detail) = match err {
                    LoadError::Terminated(_) => (
                        "网页进程已回收",
                        "系统释放了网页渲染进程，可重新加载或在外部浏览器打开。",
                    ),
                    LoadError::Network(_) => (
                        "页面加载失败",
                        "请检查网络连接，或改用外部浏览器打开此页面。",
                    ),
                };
                let url_for_external = self.current_url(&initial_url);
                let on_error_ext = on_error.clone();
                Some(
                    view()
                        .test_id("web-error")
                        .size_full()
                        .bg(BG)
                        .items_center()
                        .justify_center()
                        .px(px(24.))
                        .gap(px(14.))
                        .child(
                            text(title)
                                .text_size(px(16.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(PRIMARY),
                        )
                        .child(text(detail).text_size(px(13.)).text_color(MUTED))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(10.))
                                .child(
                                    crate::kit::controls::pill_button(
                                        ctx,
                                        Some(REFRESH),
                                        "重试",
                                        || false,
                                        || false,
                                        move || {
                                            self.error.set(None);
                                            self.nav.update(|n| n.loading = true);
                                            self.web_ref.with(|r| r.reload());
                                        },
                                    )
                                    .test_id("web-error-retry"),
                                )
                                .child(
                                    crate::kit::controls::pill_button(
                                        ctx,
                                        Some(EXTERNAL),
                                        "在浏览器打开",
                                        || false,
                                        || false,
                                        move || {
                                            self.open_external(
                                                url_for_external.clone(),
                                                on_error_ext.clone(),
                                            );
                                        },
                                    )
                                    .test_id("web-error-external"),
                                ),
                        ),
                )
            }))
    }

    fn blocked_banner(
        self,
        ctx: Memo<crate::policy::UiContext>,
        on_error: Option<ErrorHook>,
    ) -> View {
        view()
            .absolute()
            .left(px(12.))
            .right(px(12.))
            .bottom(px(12.))
            .pointer_events(move || {
                if self.blocked_external.with(Option::is_some) {
                    PointerEvents::Auto
                } else {
                    PointerEvents::None
                }
            })
            .child(dynamic(move || {
                let target_url = self.blocked_external.get()?;
                let host = host_label(&target_url).unwrap_or_else(|| "外部网站".into());
                let open_url_copy = target_url.clone();
                let on_error_copy = on_error.clone();
                Some(
                    view()
                        .test_id("web-external-prompt")
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(px(tokens::radius::MD))
                        .bg(RAISED)
                        .border_1()
                        .border_color(tokens::BORDER)
                        .child(
                            view()
                                .flex_1()
                                .min_w_0()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    text("外部链接需在浏览器打开")
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(PRIMARY)
                                        .number_of_lines(1),
                                )
                                .child(
                                    text(host)
                                        .text_size(px(12.))
                                        .text_color(MUTED)
                                        .number_of_lines(1),
                                ),
                        )
                        .child(
                            crate::kit::controls::pill_button(
                                ctx,
                                Some(EXTERNAL),
                                "打开",
                                || false,
                                || false,
                                move || {
                                    self.blocked_external.set(None);
                                    self.open_external(
                                        open_url_copy.clone(),
                                        on_error_copy.clone(),
                                    );
                                },
                            )
                            .test_id("web-external-open"),
                        )
                        .child(header_icon_button(
                            ctx,
                            "web-external-dismiss",
                            "关闭提示",
                            CLOSE,
                            || true,
                            move || self.blocked_external.set(None),
                        )),
                )
            }))
    }

    fn toast_pill(self) -> View {
        view()
            .absolute()
            .left(px(16.))
            .right(px(16.))
            .bottom(px(20.))
            .items_center()
            .pointer_events(PointerEvents::None)
            .child(dynamic(move || {
                let message = self.toast.get()?;
                Some(
                    view()
                        .px(px(14.))
                        .py(px(8.))
                        .rounded(px(tokens::radius::MD))
                        .bg(RAISED)
                        .border_1()
                        .border_color(tokens::BORDER)
                        .child(text(message).text_size(px(13.)).text_color(PRIMARY)),
                )
            }))
    }

    fn more_menu(
        self,
        ctx: Memo<crate::policy::UiContext>,
        initial_url: String,
        on_error: Option<ErrorHook>,
    ) -> View {
        view()
            .absolute()
            .inset_0()
            .pointer_events(move || {
                if self.menu_open.get() {
                    PointerEvents::Auto
                } else {
                    PointerEvents::None
                }
            })
            .child(when(self.menu_open, move || {
                let current = self.current_url(&initial_url);
                let can_forward = self.nav.with_untracked(|n| n.can_go_forward);
                let native_target = incoming::parse(&current).and_then(|parsed| match parsed {
                    Incoming::Content(target) => Some(target),
                    Incoming::Short(_) => None,
                });
                let copy_url = current.clone();
                let external_url = current;
                let on_error_ext = on_error.clone();
                adaptive_sheet(
                    ctx,
                    SheetConfig::new("web-actions-menu", "网页操作"),
                    move || self.menu_open.set(false),
                    view()
                        .flex_col()
                        .children(can_forward.then(|| {
                            sheet_row(
                                ctx,
                                Some(CHEVRON_RIGHT),
                                "前进",
                                None,
                                || false,
                                || false,
                                false,
                                true,
                                move || {
                                    self.menu_open.set(false);
                                    self.web_ref.with(|r| r.go_forward());
                                },
                            )
                        }))
                        .children(native_target.and_then(|target| {
                            let open_target = self.target_handler.get()?;
                            Some(sheet_row(
                                ctx,
                                Some(PLAY),
                                "在应用内打开此内容",
                                None,
                                || false,
                                || false,
                                false,
                                true,
                                move || {
                                    self.menu_open.set(false);
                                    self.close_internal(false);
                                    open_target(target.clone());
                                },
                            ))
                        }))
                        .child(sheet_row(
                            ctx,
                            Some(COPY),
                            "复制链接",
                            None,
                            || false,
                            || false,
                            false,
                            true,
                            move || {
                                self.menu_open.set(false);
                                let answer = copy_text(copy_url.clone(), "已复制链接");
                                spawn_in(self.owner, async move {
                                    self.show_toast(answer.await);
                                });
                            },
                        ))
                        .child(sheet_row(
                            ctx,
                            Some(EXTERNAL),
                            "在浏览器打开",
                            None,
                            || false,
                            || false,
                            false,
                            true,
                            move || {
                                self.menu_open.set(false);
                                self.open_external(external_url.clone(), on_error_ext.clone());
                            },
                        )),
                )
            }))
    }
}

fn header_icon_button(
    _ctx: Memo<crate::policy::UiContext>,
    id: &'static str,
    title: &'static str,
    glyph: &'static str,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    view()
        .test_id(id)
        .group()
        .role(AccessibilityRole::Button)
        .label(title)
        .size(px(tokens::MIN_TOUCH_TARGET))
        .items_center()
        .justify_center()
        .disabled(move || !enabled())
        .on_press(move || {
            if enabled() {
                press();
            }
        })
        .child(
            view()
                .pointer_events(PointerEvents::None)
                .size(px(32.))
                .rounded(px(tokens::radius::SM))
                .items_center()
                .justify_center()
                .group_hover(move |s| {
                    s.bg(move || {
                        if enabled() {
                            tokens::HOVER.rgba()
                        } else {
                            tokens::transparent()
                        }
                    })
                })
                .group_active(move |s| {
                    s.bg(move || {
                        if enabled() {
                            tokens::PRESSED.rgba()
                        } else {
                            tokens::transparent()
                        }
                    })
                })
                .child(icon(glyph, 18., move || {
                    if enabled() {
                        tokens::INK.rgba()
                    } else {
                        tokens::MUTED.rgba()
                    }
                })),
        )
}

fn parse_blocked_navigation(message: &str) -> Option<&str> {
    message
        .trim()
        .strip_prefix("navigation to ")
        .and_then(|rest| rest.strip_suffix(" is not granted"))
        .map(str::trim)
        .filter(|url| !url.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::platform::Os;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn blocked_navigation_parser_extracts_denied_urls_only() {
        assert_eq!(
            parse_blocked_navigation("navigation to https://example.com/a is not granted"),
            Some("https://example.com/a")
        );
        assert_eq!(
            parse_blocked_navigation("navigation to bilibili://video/42 is not granted"),
            Some("bilibili://video/42")
        );
        assert_eq!(
            parse_blocked_navigation("net::ERR_INTERNET_DISCONNECTED"),
            None
        );
    }

    #[component]
    fn WebHarness() -> impl IntoElement {
        crate::with_shell(|shell| {
            let closed = signal(0usize);
            let native_hits = signal(0usize);
            let notices = signal(SharedString::from(""));
            shell.web.bind_handlers(
                move |_| native_hits.update(|n| *n += 1),
                move |msg| notices.set(msg.into()),
            );
            on_host_event("test.web", move |value| {
                let id = shell.web.generation.get();
                match value.as_str() {
                    Some("blocked_http") => shell
                        .web
                        .handle_error(id, "navigation to https://example.com/docs is not granted"),
                    Some("blocked_scheme") => shell
                        .web
                        .handle_error(id, "navigation to bilibili://video/42 is not granted"),
                    Some("switch") => shell
                        .identity_epoch
                        .update(|epoch| *epoch = epoch.wrapping_add(1)),
                    _ => {}
                }
            });
            view()
                .size_full()
                .flex_col()
                .child(view().size(px(44.)).test_id("open-note").on_press(move || {
                    shell.open_web(
                        WebRequest::bilibili("https://www.bilibili.com/h5/note-app?oid=42")
                            .title("新建/编辑笔记")
                            .on_close(move || closed.update(|n| *n += 1)),
                    );
                }))
                .child(
                    view()
                        .size(px(44.))
                        .test_id("open-native-link")
                        .on_press(move || {
                            shell.open_web(WebRequest::link(
                                "https://www.bilibili.com/video/BV17x411w7KC",
                            ));
                        }),
                )
                .child(
                    text(move || {
                        format!(
                            "closed={} native={} notice={}",
                            closed.get(),
                            native_hits.get(),
                            notices.get()
                        )
                    })
                    .test_id("web-harness-state"),
                )
                .child(shell.web.view(shell))
        })
    }

    fn start_harness(
        tv: bool,
        web_views: bool,
        width: f32,
        height: f32,
        session_calls: Arc<Mutex<Vec<String>>>,
    ) -> (mobile_client::IsolatedProcessGuard, Headless) {
        let dir = crate::fixture_root();
        let caps = json!({
            "host": [
                "giligili.environment",
                "giligili.getEnvironment",
                "giligili.key",
                "giligili.codecs",
                "giligili.webSession",
                "test.web"
            ],
            "webview": { "hosts": if tv { &[][..] } else { crate::webview_hosts() } },
            "openUrl": { "schemes": ["https"] }
        });
        let root = windowed_root::<WebHarness>()
            .app_id("io.github.giligili.web.test")
            .capabilities_json(&caps.to_string());
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.environment.web_views = web_views;
        cfg.viewport = Size {
            width: px(width),
            height: px(height),
        };
        cfg.support_dir = Some(dir.runtime());
        cfg.data_dir = Some(dir.state());
        cfg.host
            .send(
                "giligili.environment",
                json!({
                    "tv": tv,
                    "smallest_width_dp": width.min(height) as u32,
                    "secure_storage": false,
                    "offline_replay": true,
                    "files": dir.files(),
                    "cache": dir.cache()
                }),
            )
            .unwrap();
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        cfg.host.handle("giligili.webSession", move |call| {
            let action = call
                .data()
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            session_calls.lock().unwrap().push(action);
            call.resolve(Value::Bool(true));
        });
        let mut ui = Headless::start(cfg).unwrap();
        ui.first_render().unwrap();
        ui.wait_for_within("id:open-note", Duration::from_secs(5))
            .unwrap();
        (dir, ui)
    }

    #[test]
    fn web_overlay_opens_handles_navigation_prompts_closes_and_clears_on_account_switch()
    -> Result<(), String> {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (_dir, mut ui) = start_harness(false, true, 390., 780., calls.clone());

        ui.press("id:open-native-link")?;
        ui.wait_for_within("text:closed=0 native=1 notice=", Duration::from_secs(2))?;
        assert!(!ui.shows("新建/编辑笔记"));

        ui.press("id:open-note")?;
        ui.wait_for_within("id:in-app-webview", Duration::from_secs(3))?;
        assert!(ui.shows("新建/编辑笔记"));
        assert!(ui.shows("www.bilibili.com"));

        ui.send_host_event("test.web", json!("blocked_scheme"))
            .unwrap();
        assert!(!ui.shows("外部链接需在浏览器打开"));
        assert!(!ui.shows("页面加载失败"));

        ui.send_host_event("test.web", json!("blocked_http"))
            .unwrap();
        ui.wait_for_within("id:web-external-prompt", Duration::from_secs(2))?;
        assert!(ui.shows("example.com"));
        ui.press("id:web-external-dismiss")?;
        ui.wait_for_gone("id:web-external-prompt", Duration::from_secs(2))?;

        ui.press("id:web-menu")?;
        ui.wait_for_within("id:web-actions-menu", Duration::from_secs(2))?;
        assert!(ui.shows("复制链接"));
        assert!(ui.shows("在浏览器打开"));
        ui.send_host_event("giligili.key", json!("back")).unwrap();
        ui.wait_for_gone("id:web-actions-menu", Duration::from_secs(2))?;
        assert!(ui.shows("新建/编辑笔记"));

        ui.press("id:web-close")?;
        ui.wait_for_gone("id:web-overlay", Duration::from_secs(2))?;
        ui.wait_for_within("text:closed=1 native=1 notice=", Duration::from_secs(2))?;

        ui.press("id:open-note")?;
        ui.wait_for_within("id:in-app-webview", Duration::from_secs(3))?;
        ui.send_host_event("test.web", json!("switch")).unwrap();
        ui.wait_for_gone("id:web-overlay", Duration::from_secs(2))?;
        ui.wait_until("webSession clear recorded", Duration::from_secs(2), |_| {
            calls.lock().unwrap().iter().any(|action| action == "clear")
        })?;
        Ok(())
    }

    #[test]
    fn web_overlay_stays_disabled_on_tv_and_falls_back_when_unavailable() -> Result<(), String> {
        {
            let tv_calls = Arc::new(Mutex::new(Vec::new()));
            let (_tv_dir, mut tv_ui) = start_harness(true, false, 960., 540., tv_calls);
            tv_ui.press("id:open-note")?;
            assert!(!tv_ui.shows("新建/编辑笔记"));
        }

        let fallback_calls = Arc::new(Mutex::new(Vec::new()));
        let (_phone_dir, mut phone_ui) = start_harness(false, false, 390., 780., fallback_calls);
        phone_ui.press("id:open-note")?;
        phone_ui.wait_for_gone("id:web-overlay", Duration::from_secs(2))?;
        phone_ui.wait_until(
            "fallback external url opened",
            Duration::from_secs(2),
            |screen| {
                screen
                    .opened_urls()
                    .iter()
                    .any(|url| url == "https://www.bilibili.com/h5/note-app?oid=42")
                    && screen
                        .texts()
                        .iter()
                        .any(|text| text.contains("已使用浏览器打开"))
            },
        )?;
        Ok(())
    }
}
