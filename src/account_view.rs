mod login;

use std::num::NonZeroU64;

use giligili::bilibili::{
    Api, RequestError,
    accounts::{
        Account, AccountStore, AuthError, Buvid, Identity, LoginMethod, Purpose, Session,
        StoreError,
    },
};
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Context, Div, ElementId, Entity, FontWeight, Global, PromptLevel,
    Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowOptions,
    base::input::InputState,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
    },
    div,
    prelude::*,
    px, rgb, size,
};

use crate::ui::{BACKGROUND, BORDER, INK, MUTED};
use login::Login;
use ureq::http::HeaderValue;

#[derive(Clone, Copy, Default)]
pub(crate) struct AccountChanges([u64; Purpose::ALL.len()]);

impl Global for AccountChanges {}

impl AccountChanges {
    pub(crate) fn revision(cx: &App, purpose: Purpose) -> u64 {
        let changes = cx.try_global::<Self>().copied().unwrap_or_default();
        Purpose::ALL
            .into_iter()
            .zip(changes.0)
            .find_map(|(item, revision)| (item == purpose).then_some(revision))
            .expect("all account purposes have a revision")
    }

    pub(crate) fn notify(cx: &mut App, purpose: Option<Purpose>) {
        Self::publish(cx, |item| purpose.is_none_or(|purpose| purpose == item));
    }

    fn publish(cx: &mut App, changed: impl Fn(Purpose) -> bool) {
        let mut changes = cx.try_global::<Self>().copied().unwrap_or_default();
        let mut any_changed = false;
        for (revision, item) in changes.0.iter_mut().zip(Purpose::ALL) {
            if changed(item) {
                *revision = revision.wrapping_add(1);
                any_changed = true;
            }
        }
        if any_changed {
            cx.set_global(changes);
        }
    }
}

pub(crate) fn composer_account(account: Option<&Account>) -> String {
    account.map_or_else(
        || "当前账号 · 未登录".into(),
        |account| format!("当前账号 · {}（UID {}）", account.name, account.mid),
    )
}

#[derive(Clone, Copy)]
pub(crate) struct LoginTarget {
    purpose: Purpose,
    identity: Identity,
}

impl LoginTarget {
    pub(crate) fn for_account(purpose: Purpose, uid: Option<NonZeroU64>) -> Self {
        Self {
            purpose,
            identity: uid.map_or(Identity::Guest, Identity::Saved),
        }
    }

    pub(crate) fn selected(purpose: Purpose) -> Result<Self, String> {
        Ok(Self {
            purpose,
            identity: open_store()?.selected(purpose).map_err(|error| error.to_string())?,
        })
    }
}

type Resume = Box<dyn FnOnce(&mut Window, &mut App)>;

struct Recovery {
    target: LoginTarget,
    origin: AnyWindowHandle,
    resume: Resume,
}

pub(crate) fn offer_login<T: 'static>(
    target: LoginTarget,
    window: &mut Window,
    cx: &mut Context<T>,
    resume: impl FnOnce(&mut T, &mut Window, &mut Context<T>) + 'static,
) {
    let prompt = window.prompt(
        PromptLevel::Warning,
        "需要有效的哔哩哔哩登录",
        Some("登录后将继续刚才的操作。"),
        &["重新登录", "取消"],
        cx,
    );
    cx.spawn_in(window, async move |view, cx| {
        if prompt.await.ok() == Some(0) {
            let _ = view.update_in(cx, |_, window, cx| login_and_resume(target, window, cx, resume));
        }
    })
    .detach();
}

pub(crate) fn login_and_resume<T: 'static>(
    target: LoginTarget,
    window: &Window,
    cx: &mut Context<T>,
    resume: impl FnOnce(&mut T, &mut Window, &mut Context<T>) + 'static,
) {
    let view = cx.weak_entity();
    open_account_window(
        Some(Recovery {
            target,
            origin: window.window_handle(),
            resume: Box::new(move |window, cx| {
                let _ = view.update(cx, |view, cx| resume(view, window, cx));
            }),
        }),
        cx,
    );
}

pub(crate) fn login_button<T: 'static>(
    id: &'static str,
    purpose: Purpose,
    cx: &Context<T>,
    resume: impl Fn(&mut T, &mut Window, &mut Context<T>) + Clone + 'static,
) -> Button {
    Button::new(id).primary().label("重新登录").on_click(cx.listener(move |_, _, window, cx| {
        match LoginTarget::selected(purpose) {
            Ok(target) => login_and_resume(target, window, cx, resume.clone()),
            Err(error) => {
                let _ = window.prompt(PromptLevel::Warning, "无法读取登录账号", Some(&error), &["关闭"], cx);
            }
        }
    }))
}

pub struct PlaybackAccount {
    pub authenticated: bool,
    pub uid: Option<NonZeroU64>,
    pub cookie: Option<HeaderValue>,
}

pub fn playback_account() -> Result<PlaybackAccount, RequestError> {
    playback_reader(Purpose::Playback)
}

pub(crate) fn playback_reader(purpose: Purpose) -> Result<PlaybackAccount, RequestError> {
    let (session, buvid) = selected_session(purpose)?;
    Ok(match session {
        Some(session) => PlaybackAccount {
            authenticated: true,
            uid: Some(session.account().mid),
            cookie: Some(session.cookie_header(buvid.as_ref())),
        },
        None => PlaybackAccount {
            authenticated: false,
            uid: None,
            cookie: buvid.map(|buvid| {
                HeaderValue::from_str(&format!("buvid3={}", buvid.as_str()))
                    .expect("validated buvid")
            }),
        },
    })
}

pub(crate) fn selected_session(
    purpose: Purpose,
) -> Result<(Option<Session>, Option<Buvid>), RequestError> {
    let error = |details| {
        RequestError::Retryable(format!("无法读取账号用途「{}」。{details}", purpose.label()))
    };
    let store = AccountStore::open(crate::data_dir().map_err(error)?.join(AccountStore::FILENAME))
        .map_err(|reason| error(reason.to_string()))?;
    let identity = store.selected(purpose).map_err(|reason| error(reason.to_string()))?;
    let buvid = store.buvid(identity).map_err(|reason| error(reason.to_string()))?;
    let session = match identity {
        Identity::Saved(mid) => Some(
            store
                .session(mid)
                .map_err(|reason| error(reason.to_string()))?
                .ok_or_else(|| error("账号已从本机移除。".into()))?,
        ),
        Identity::Guest => None,
    };
    Ok((session, buvid))
}

pub fn open_or_focus(slot: &mut Option<AnyWindowHandle>, cx: &mut App) {
    if slot.is_some_and(|handle| {
        handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    }) {
        return;
    }
    *slot = open_account_window(None, cx);
}

fn open_account_window(recovery: Option<Recovery>, cx: &mut App) -> Option<AnyWindowHandle> {
    let bounds = Bounds::centered(None, size(px(700.), px(760.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(420.), px(400.))),
        titlebar: Some(TitlebarOptions {
            title: Some("账号与登录".into()),
            ..Default::default()
        }),
        app_id: Some("giligili".into()),
        ..Default::default()
    };
    match gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| AccountView::new(recovery, window, cx))
    }) {
        Ok((handle, _)) => Some(handle),
        Err(error) => {
            eprintln!("无法打开账号窗口：{error}");
            None
        }
    }
}

struct AccountView {
    store: Result<AccountStore, String>,
    login: Login,
    recovery: Option<Recovery>,
    window: AnyWindowHandle,
    purpose_details_open: bool,
    device_input: Entity<InputState>,
    device: Option<Identity>,
    pending: Option<(&'static str, Task<()>)>,
    notice: Option<String>,
    _account_events: Subscription,
}

impl AccountView {
    fn new(recovery: Option<Recovery>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            store: open_store(),
            login: Login::new(window, cx),
            recovery,
            window: window.window_handle(),
            purpose_details_open: false,
            device_input: cx.new(|cx| InputState::new(window, cx).placeholder("buvid3")),
            device: None,
            pending: None,
            notice: None,
            _account_events: cx.observe_global::<AccountChanges>(|_, cx| cx.notify()),
        }
    }

    fn with_store<R>(
        &self,
        run: impl FnOnce(&AccountStore) -> Result<R, StoreError>,
    ) -> Result<R, String> {
        let store = self.store.as_ref().map_err(String::clone)?;
        run(store).map_err(|error| error.to_string())
    }

    fn report(&mut self, result: Result<(), String>, success: impl Into<String>) {
        self.notice = Some(match result {
            Ok(()) => success.into(),
            Err(error) => error,
        });
    }

    fn request<R: Send + 'static, E: Send + 'static>(
        &mut self,
        label: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
        run: impl FnOnce(Api) -> Result<R, E> + Send + 'static,
        finish: impl FnOnce(&mut Self, Result<R, E>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.pending.is_some() {
            return;
        }
        self.notice = None;
        let api = cx.global::<Api>().clone();
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { run(api) })
                .await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.pending = None;
                finish(this, result, window, cx);
                cx.notify();
            });
        });
        self.pending = Some((label, task));
        cx.notify();
    }

    fn switch(&mut self, purpose: Option<Purpose>, identity: Identity, cx: &mut Context<Self>) {
        let result = self.with_store(|store| {
            let mut changed = Vec::new();
            for item in Purpose::ALL {
                if purpose.is_none_or(|purpose| purpose == item) && store.selected(item)? != identity {
                    changed.push(item);
                }
            }
            if !changed.is_empty() {
                match purpose {
                    Some(purpose) => store.switch(purpose, identity)?,
                    None => store.switch_all(identity)?,
                }
            }
            Ok(changed)
        });
        if let Ok(changed) = &result {
            AccountChanges::publish(cx, |purpose| changed.contains(&purpose));
        }
        self.report(result.map(|_| ()), "已保存账号用途");
        cx.notify();
    }

    fn check_or_logout(
        &mut self,
        account: Account,
        logout: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let saved = self.with_store(|store| {
            Ok((
                store.session(account.mid)?,
                store.buvid(Identity::Saved(account.mid))?,
            ))
        });
        let (session, buvid) = match saved {
            Ok((Some(session), buvid)) => (session, buvid),
            Ok((None, _)) => return,
            Err(error) => {
                self.notice = Some(error);
                cx.notify();
                return;
            }
        };
        if logout {
            self.request(
                "正在退出账号…",
                window,
                cx,
                move |api| {
                    let store = open_store()?;
                    match api.logout_session(&session, buvid.as_ref()) {
                        Ok(()) | Err(AuthError::Expired) => {}
                        Err(error) => return Err(error.to_string()),
                    }
                    store
                        .forget_session(&session)
                        .map_err(|error| error.to_string())
                },
                move |this, result, _, cx| {
                    this.notice = Some(match result {
                        Ok(true) => {
                            AccountChanges::notify(cx, None);
                            if this.device == Some(Identity::Saved(account.mid)) {
                                this.device = None;
                            }
                            format!("已退出并移除 {}", account.name)
                        }
                        Ok(false) => format!("{} 的之前会话已退出", account.name),
                        Err(error) => format!("{}：{error}", account.name),
                    });
                },
            );
        } else {
            self.request(
                "正在检查登录状态…",
                window,
                cx,
                move |api| api.recheck_session(&session, buvid.as_ref()).map(drop),
                move |this, result, _, _| {
                    this.notice = Some(match result {
                        Ok(()) => format!("{} 的登录仍然有效", account.name),
                        Err(error) => format!("{}：{error}", account.name),
                    });
                },
            );
        }
    }

    fn confirm_remove(
        &mut self,
        account: Account,
        logout: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending.is_some() {
            return;
        }
        let action = if logout {
            "退出并移除"
        } else {
            "仅在本机移除"
        };
        let prompt = window.prompt(
            PromptLevel::Warning,
            &format!("{action} {}？", account.name),
            Some("该账号的用途将切换为匿名。"),
            &[action, "取消"],
            cx,
        );
        let task = cx.spawn_in(window, async move |view, cx| {
            let confirmed = prompt.await == Ok(0);
            let _ = view.update_in(cx, |this, window, cx| {
                this.pending = None;
                if confirmed {
                    this.login.cancel_qr();
                    if logout {
                        this.check_or_logout(account, true, window, cx);
                    } else {
                        this.forget(&account, "已在本机移除", cx);
                    }
                }
                cx.notify();
            });
        });
        self.pending = Some(("等待确认…", task));
        cx.notify();
    }

    fn forget(&mut self, account: &Account, action: &str, cx: &mut Context<Self>) {
        let result = self
            .with_store(|store| store.forget(account.mid).map(|_| ()))
            .map_err(|error| format!("{}：{error}", account.name));
        if result.is_ok() {
            AccountChanges::notify(cx, None);
            if self.device == Some(Identity::Saved(account.mid)) {
                self.device = None;
            }
        }
        self.report(result, format!("{action} {}", account.name));
    }

    fn edit_device(&mut self, identity: Identity, window: &mut Window, cx: &mut Context<Self>) {
        match self.with_store(|store| store.buvid(identity)) {
            Ok(value) => {
                self.device = (self.device != Some(identity)).then_some(identity);
                self.device_input.update(cx, |input, cx| {
                    input.set_value(value.as_ref().map_or("", Buvid::as_str), window, cx);
                });
            }
            Err(error) => self.notice = Some(error),
        }
        cx.notify();
    }

    fn save_device(&mut self, identity: Identity, cx: &mut Context<Self>) {
        let input = self.device_input.read(cx).value();
        let result = match input.trim() {
            "" => self.with_store(|store| store.set_buvid(identity, None)),
            value => Buvid::parse(value)
                .ok_or_else(|| "设备标识格式无效".into())
                .and_then(|buvid| self.with_store(|store| store.set_buvid(identity, Some(&buvid)))),
        };
        self.report(result, "已保存设备标识");
        cx.notify();
    }

    fn random_device(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.request(
            "正在生成设备标识…",
            window,
            cx,
            |api| api.random_buvid(),
            |this, result, window, cx| match result {
                Ok(buvid) => this.device_input.update(cx, |input, cx| {
                    input.set_value(buvid.as_str(), window, cx);
                }),
                Err(error) => this.notice = Some(error.to_string()),
            },
        );
    }

    fn account_card(
        &self,
        account: Option<&Account>,
        selected: &[Identity],
        cx: &Context<Self>,
    ) -> Div {
        let identity = account.map_or(Identity::Guest, |account| Identity::Saved(account.mid));
        let name = account.map_or("匿名", |account| account.name.as_str());
        let busy = self.pending.is_some();
        let uses =
            Purpose::ALL
                .into_iter()
                .zip(selected.iter().copied())
                .map(|(purpose, current)| {
                    let label = purpose.label();
                    button(label, label, current == identity, busy).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.switch(Some(purpose), identity, cx);
                        },
                    ))
                });
        let use_all = button(
            "all",
            "用于全部",
            selected.iter().all(|current| *current == identity),
            busy,
        )
        .on_click(cx.listener(move |this, _, _, cx| this.switch(None, identity, cx)));
        section(name)
            .when_some(account, |section, account| {
                let method = match account.method {
                    LoginMethod::Qr => "扫码登录",
                    LoginMethod::Cookie => "Web 会话",
                };
                section.child(muted(format!("UID {} · {method}", account.mid)))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(use_all)
                    .children(uses),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        button("device", "设备标识", self.device == Some(identity), busy).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.edit_device(identity, window, cx)
                            }),
                        ),
                    )
                    .when_some(account.cloned(), |row, account| {
                        let checked = account.clone();
                        let removed = account.clone();
                        row.child(button("check-session", "检查登录", false, busy).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.check_or_logout(checked.clone(), false, window, cx);
                            }),
                        ))
                        .child(
                            button("forget-account", "仅本机移除", false, busy).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.confirm_remove(removed.clone(), false, window, cx);
                                }),
                            ),
                        )
                        .child(
                            button("logout-account", "退出并移除", false, busy).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.confirm_remove(account.clone(), true, window, cx);
                                }),
                            ),
                        )
                    }),
            )
            .when(self.device == Some(identity), |section| {
                section.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(180.))
                                .child(Input::new(&self.device_input).disabled(busy)),
                        )
                        .child(button("generate-buvid", "随机生成", false, busy).on_click(
                            cx.listener(|this, _, window, cx| this.random_device(window, cx)),
                        ))
                        .child(button("save-buvid", "保存", true, busy).on_click(
                            cx.listener(move |this, _, _, cx| this.save_device(identity, cx)),
                        )),
                )
            })
    }
}

impl Render for AccountView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(INK))
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::BOLD)
                    .child("账号与登录"),
            )
            .children(self.pending.as_ref().map(|(label, _)| muted(*label)))
            .children(self.notice.as_ref().map(|notice| muted(notice.clone())));
        if let Some(recovery) = &self.recovery {
            let purpose = recovery.target.purpose.label();
            let message = match recovery.target.identity {
                Identity::Guest => format!("登录后将此账号用于「{purpose}」，并继续原操作。"),
                Identity::Saved(uid) => format!("请为「{purpose}」重新登录 UID {uid}，以继续原操作。"),
            };
            return root.child(
                div().id("recover-session").flex_1().min_h_0().overflow_y_scroll()
                    .flex().flex_col().gap_3().child(muted(message)).child(self.render_login(cx)),
            );
        }
        let snapshot = self.with_store(|store| {
            let accounts = store.accounts()?;
            let selected = Purpose::ALL
                .into_iter()
                .map(|purpose| store.selected(purpose))
                .collect::<Result<Vec<_>, _>>()?;
            Ok((accounts, selected))
        });
        match snapshot {
            Ok((accounts, selected)) => root.child(
                div()
                    .id("account-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.render_login(cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div().font_weight(FontWeight::SEMIBOLD).child("账号用途"),
                                    )
                                    .child(
                                        Button::new("purpose-details")
                                            .small()
                                            .ghost()
                                            .label(if self.purpose_details_open {
                                                "收起用途说明"
                                            } else {
                                                "查看用途说明"
                                            })
                                            .on_click(cx.listener(|view, _, _, cx| {
                                                view.purpose_details_open =
                                                    !view.purpose_details_open;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .when(self.purpose_details_open, |details| {
                                details.children(Purpose::ALL.map(|purpose| {
                                    muted(format!(
                                        "{} · {}",
                                        purpose.label(),
                                        purpose.description()
                                    ))
                                }))
                            }),
                    )
                    .child(
                        div()
                            .id("guest-account")
                            .child(self.account_card(None, &selected, cx)),
                    )
                    .children(accounts.iter().map(|account| {
                        div()
                            .id(("saved-account", account.mid.get()))
                            .child(self.account_card(Some(account), &selected, cx))
                    })),
            ),
            Err(error) => root.child(muted(error)),
        }
    }
}

fn open_store() -> Result<AccountStore, String> {
    let path = crate::data_dir()?;
    AccountStore::open(path.join(AccountStore::FILENAME)).map_err(|error| error.to_string())
}

fn section(title: &str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(0xffffff))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_owned()),
        )
}

fn muted(text: impl Into<gpui_kit::SharedString>) -> Div {
    div().text_sm().text_color(rgb(MUTED)).child(text.into())
}

fn button(id: impl Into<ElementId>, text: &str, selected: bool, disabled: bool) -> Button {
    Button::new(id)
        .label(text.to_owned())
        .when(selected, Button::primary)
        .disabled(disabled)
}
