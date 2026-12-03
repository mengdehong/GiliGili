mod login;

use std::{collections::BTreeMap, num::NonZeroU64};

use app_core::{
    Application, RequestError,
    accounts::{Account, Accounts, Buvid, Identity, LoginMethod, LoginTarget, Purpose},
};
use gpui_kit::{
    Anchor, AnyWindowHandle, App, Bounds, Context, Div, ElementId, Entity, FontWeight, Global,
    Pixels, PromptLevel, ScrollHandle, Subscription, Task, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
    assets::IconName,
    base::input::InputState,
    component::{
        ActiveTheme, Disableable, Icon, WindowExt,
        button::{Button, ButtonVariants},
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
    px, rgb, size,
};

use crate::ui::{self, DialogSize, Palette, Read};
use login::Login;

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

    pub(crate) fn switch(
        store: &dyn Accounts,
        purpose: Option<Purpose>,
        identity: Identity,
        cx: &mut App,
    ) -> Result<(), String> {
        let changed = store.select_identity(purpose, identity)?;
        Self::publish(cx, |purpose| changed.contains(&purpose));
        Ok(())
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

pub(crate) struct SavedAccounts {
    pub(crate) accounts: Vec<Account>,
    pub(crate) assignments: Vec<(Purpose, Identity)>,
}

impl SavedAccounts {
    pub(crate) fn read(store: &dyn Accounts) -> Result<Self, String> {
        Ok(Self {
            accounts: store.accounts()?,
            assignments: Purpose::ALL
                .into_iter()
                .map(|purpose| store.selected(purpose).map(|identity| (purpose, identity)))
                .collect::<Result<_, _>>()?,
        })
    }

    pub(crate) fn selected(&self, purpose: Purpose) -> Identity {
        self.assignments
            .iter()
            .find_map(|&(item, identity)| (item == purpose).then_some(identity))
            .expect("every purpose has a saved assignment")
    }

    pub(crate) fn label(&self, identity: Identity) -> String {
        match identity {
            Identity::Guest => "匿名".into(),
            Identity::Saved(uid) => self
                .accounts
                .iter()
                .find(|account| account.mid == uid)
                .map_or_else(|| format!("UID {uid}"), |account| account.name.clone()),
        }
    }
}

pub(crate) fn identity_options(accounts: &[Account]) -> impl Iterator<Item = (Identity, String)> {
    std::iter::once((Identity::Guest, "匿名".to_owned())).chain(
        accounts
            .iter()
            .map(|account| (Identity::Saved(account.mid), account.name.clone())),
    )
}

pub(crate) fn avatar(url: Option<&String>, diameter: Pixels, palette: Palette) -> Div {
    div()
        .size(diameter)
        .flex_none()
        .rounded_full()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgb(palette.selection))
        .text_color(rgb(palette.accent))
        .child(match url {
            Some(url) => ui::avatar(Some(url)).into_any_element(),
            None => Icon::new(IconName::User)
                .size(diameter * 0.56)
                .into_any_element(),
        })
}

pub(crate) fn log_summary_error(uid: NonZeroU64, error: &RequestError) {
    let reason = match error {
        RequestError::Retryable(_) => "请求失败",
        RequestError::InvalidResponse(_) => "响应格式错误",
        RequestError::Unavailable(_) => "资料不可用",
        RequestError::SignIn(_) => "需要登录",
    };
    eprintln!("无法读取已保存账号的资料（UID {uid}）：{reason}");
}

pub(crate) fn composer_account(account: Option<&Account>) -> String {
    account.map_or_else(
        || "当前账号 · 未登录".into(),
        |account| format!("当前账号 · {}（UID {}）", account.name, account.mid),
    )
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
            let _ = view.update_in(cx, |_, window, cx| {
                login_and_resume(target, window, cx, resume)
            });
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
    Button::new(id)
        .primary()
        .label("重新登录")
        .on_click(cx.listener(move |_, _, window, cx| {
            match LoginTarget::selected(&crate::application(cx), purpose) {
                Ok(target) => login_and_resume(target, window, cx, resume.clone()),
                Err(error) => {
                    let _ = window.prompt(
                        PromptLevel::Warning,
                        "无法读取登录账号",
                        Some(&error),
                        &["关闭"],
                        cx,
                    );
                }
            }
        }))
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
    let bounds = Bounds::centered(None, size(px(768.), px(760.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(560.), px(620.))),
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
    accounts: Result<Box<dyn Accounts>, String>,
    avatars: BTreeMap<NonZeroU64, Read<Option<String>>>,
    login: Login,
    recovery: Option<Recovery>,
    window: AnyWindowHandle,
    scroll: ScrollHandle,
    row_notice: Option<(std::num::NonZeroU64, String, bool)>,
    device_input: Entity<InputState>,
    device: Option<Identity>,
    pending: Option<(&'static str, Task<()>)>,
    notice: Option<String>,
    _account_events: Subscription,
}

impl AccountView {
    fn new(recovery: Option<Recovery>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        if recovery.is_some() {
            cx.defer_in(window, |view, window, cx| view.open_login(window, cx));
        }
        cx.defer_in(window, |view, window, cx| view.refresh_avatars(window, cx));
        Self {
            accounts: crate::application(cx).accounts(),
            avatars: BTreeMap::new(),
            login: Login::new(window, cx),
            recovery,
            window: window.window_handle(),
            scroll: ScrollHandle::new(),
            row_notice: None,
            device_input: cx.new(|cx| InputState::new(window, cx).placeholder("buvid3")),
            device: None,
            pending: None,
            notice: None,
            _account_events: cx.observe_global_in::<AccountChanges>(window, |view, window, cx| {
                view.refresh_avatars(window, cx);
                cx.notify();
            }),
        }
    }

    fn with_accounts<R>(
        &self,
        run: impl FnOnce(&dyn Accounts) -> Result<R, String>,
    ) -> Result<R, String> {
        run(self.accounts.as_deref().map_err(String::clone)?)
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
        run: impl FnOnce(Application) -> Result<R, E> + Send + 'static,
        finish: impl FnOnce(&mut Self, Result<R, E>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.pending.is_some() {
            return;
        }
        self.notice = None;
        let api = crate::application(cx);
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
        let result =
            self.with_accounts(|store| AccountChanges::switch(store, purpose, identity, cx));
        self.report(result, "已保存账号用途");
        cx.notify();
    }

    fn refresh_avatars(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Ok(accounts) = self.with_accounts(|store| store.accounts()) else {
            return;
        };
        self.avatars
            .retain(|uid, _| accounts.iter().any(|account| account.mid == *uid));
        for uid in accounts.into_iter().map(|account| account.mid) {
            if matches!(
                self.avatars.get(&uid),
                Some(Read::Loading { .. } | Read::Ready(_))
            ) {
                continue;
            }
            let api = crate::application(cx);
            let task = cx.spawn_in(window, async move |view, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { api.account_summary(uid).map(|summary| summary.avatar) })
                    .await;
                let _ = view.update_in(cx, |view, window, cx| {
                    if let Err(error) = &result {
                        log_summary_error(uid, error);
                    }
                    view.avatars.insert(uid, result.into());
                    window.refresh();
                    cx.notify();
                });
            });
            self.avatars.insert(uid, Read::Loading { _task: task });
        }
    }

    fn check_or_logout(
        &mut self,
        account: Account,
        logout: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let saved = self.with_accounts(|store| {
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
                move |api| api.logout(&session, buvid.as_ref()),
                move |this, result, _, cx| {
                    let failed = result.is_err();
                    let message = match result {
                        Ok(true) => {
                            AccountChanges::notify(cx, None);
                            if this.device == Some(Identity::Saved(account.mid)) {
                                this.device = None;
                            }
                            format!("已退出并移除 {}", account.name)
                        }
                        Ok(false) => format!("{} 的之前会话已退出", account.name),
                        Err(error) => format!("{}：{error}", account.name),
                    };
                    this.row_notice = Some((account.mid, message, failed));
                    if !failed {
                        this.notice = this.row_notice.take().map(|(_, text, _)| text);
                    }
                },
            );
        } else {
            self.request(
                "正在检查登录状态…",
                window,
                cx,
                move |api| {
                    api.authentication()
                        .recheck_session(&session, buvid.as_ref())
                        .map(drop)
                },
                move |this, result, _, _| {
                    let failed = result.is_err();
                    let message = match result {
                        Ok(()) => "登录仍然有效".to_owned(),
                        Err(error) => error.to_string(),
                    };
                    this.row_notice = Some((account.mid, message, failed));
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
            "注销平台会话"
        } else {
            "移除本机信息"
        };
        let cancel = cx.focus_handle().tab_stop(true);
        let initial_focus = cancel.clone();
        let weak = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, _| {
            let weak = weak.clone();
            let account = account.clone();
            ui::dialog(dialog, window, DialogSize::Small)
                .close_button(false)
                .overlay_closable(false)
                .title(action)
                .child(
                    div()
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .child(format!("{}（UID {}）", account.name, account.mid))
                        .child(div().mt_2().child(if logout {
                            "此操作会注销 B 站会话并删除本机信息。此账号的用途将切换为匿名。"
                        } else {
                            "此操作会删除本机登录信息。此账号的用途将切换为匿名。"
                        })),
                )
                .footer(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            Button::new("cancel-account-removal")
                                .label("取消")
                                .track_focus(&cancel)
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("confirm-account-removal")
                                .label(action)
                                .when(logout, Button::danger)
                                .when(!logout, Button::primary)
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let _ = weak.update(cx, |view, cx| {
                                        if logout {
                                            view.check_or_logout(account.clone(), true, window, cx);
                                        } else {
                                            view.forget(&account, "已在本机移除", cx);
                                        }
                                        cx.notify();
                                    });
                                }),
                        ),
                )
        });
        window.defer(cx, move |window, cx| window.focus(&initial_focus, cx));
    }

    fn forget(&mut self, account: &Account, action: &str, cx: &mut Context<Self>) {
        let result = self
            .with_accounts(|store| store.forget(account.mid).map(|_| ()))
            .map_err(|error| format!("{}：{error}", account.name));
        if result.is_ok() {
            AccountChanges::notify(cx, None);
            if self.device == Some(Identity::Saved(account.mid)) {
                self.device = None;
            }
        }
        match result {
            Ok(()) => self.notice = Some(format!("{action} {}", account.name)),
            Err(error) => self.row_notice = Some((account.mid, error, true)),
        }
    }

    fn edit_device(&mut self, identity: Identity, window: &mut Window, cx: &mut Context<Self>) {
        match self.with_accounts(|store| store.buvid(identity)) {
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
            "" => self.with_accounts(|store| store.set_buvid(identity, None)),
            value => Buvid::parse(value)
                .ok_or_else(|| "设备标识格式无效".into())
                .and_then(|buvid| {
                    self.with_accounts(|store| store.set_buvid(identity, Some(&buvid)))
                }),
        };
        self.report(result, "已保存设备标识");
        cx.notify();
    }

    fn random_device(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.request(
            "正在生成设备标识…",
            window,
            cx,
            |api| api.authentication().random_buvid(),
            |this, result, window, cx| match result {
                Ok(buvid) => this.device_input.update(cx, |input, cx| {
                    input.set_value(buvid.as_str(), window, cx);
                }),
                Err(error) => this.notice = Some(error.to_string()),
            },
        );
    }

    fn account_row(
        &self,
        account: Option<&Account>,
        main: Identity,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let identity = account.map_or(Identity::Guest, |account| Identity::Saved(account.mid));
        let url = match account.and_then(|account| self.avatars.get(&account.mid)) {
            Some(Read::Ready(url)) => url.as_ref(),
            _ => None,
        };
        let name = account
            .map_or("匿名", |account| account.name.as_str())
            .to_owned();
        let busy = self.pending.is_some();
        let weak = cx.weak_entity();
        let more = Button::new("account-actions")
            .ghost()
            .icon(IconName::Ellipsis)
            .disabled(busy)
            .tooltip("账号操作")
            .accessibility_label("账号操作")
            .dropdown_menu_with_anchor(Anchor::TopRight, {
                let account = account.cloned();
                move |menu, _, _| {
                    let device = weak.clone();
                    let menu = menu.item(PopupMenuItem::new("设备标识").on_click(
                        move |_, window, cx| {
                            let _ = device
                                .update(cx, |view, cx| view.edit_device(identity, window, cx));
                        },
                    ));
                    let Some(account) = account.as_ref() else {
                        return menu;
                    };
                    let check = weak.clone();
                    let to_check = account.clone();
                    [false, true].into_iter().fold(
                        menu.item(
                            PopupMenuItem::new("检查登录").on_click(move |_, window, cx| {
                                let _ = check.update(cx, |view, cx| {
                                    view.check_or_logout(to_check.clone(), false, window, cx)
                                });
                            }),
                        ),
                        |menu, logout| {
                            let weak = weak.clone();
                            let account = account.clone();
                            menu.item(
                                PopupMenuItem::new(if logout {
                                    "注销平台会话"
                                } else {
                                    "仅移除本机信息"
                                })
                                .on_click(move |_, window, cx| {
                                    let _ = weak.update(cx, |view, cx| {
                                        view.confirm_remove(account.clone(), logout, window, cx)
                                    });
                                }),
                            )
                        },
                    )
                }
            });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .py_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .min_h(px(40.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .min_w_0()
                            .child(avatar(url, px(36.), palette))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(name),
                                    )
                                    .children(account.map(|account| {
                                        muted(palette, format!("UID {}", account.mid))
                                    })),
                            )
                            .child(ui::badge(
                                palette,
                                account.map_or("游客", |account| match account.method {
                                    LoginMethod::App => "App 会话",
                                    LoginMethod::Cookie => "Web 会话",
                                }),
                                None,
                                true,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_none()
                            .children(
                                (account.is_some() && identity == main).then(|| {
                                    ui::badge(palette, "主账号", Some(palette.info), true)
                                }),
                            )
                            .child(more),
                    ),
            )
            .children(
                account
                    .and_then(|account| {
                        self.row_notice
                            .as_ref()
                            .filter(|(uid, _, _)| *uid == account.mid)
                    })
                    .map(|(_, text, error)| {
                        ui::badge(
                            palette,
                            text.clone(),
                            Some(if *error {
                                palette.danger
                            } else {
                                palette.success
                            }),
                            true,
                        )
                    }),
            )
            .when(self.device == Some(identity), |row| {
                row.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(160.))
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

    fn purpose_picker(
        &self,
        purpose: Option<Purpose>,
        label: String,
        accounts: &[Account],
        current: Option<Identity>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let weak = cx.weak_entity();
        let options = identity_options(accounts).collect::<Vec<_>>();
        Button::new((
            "purpose-identity",
            purpose.map_or(4, |purpose| purpose as usize),
        ))
        .label(label)
        .dropdown_caret(true)
        .min_w(px(128.))
        .max_w(px(240.))
        .disabled(self.pending.is_some())
        .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
            for &(identity, ref name) in &options {
                let weak = weak.clone();
                menu = menu.item(
                    PopupMenuItem::new(name.clone())
                        .checked(current == Some(identity))
                        .on_click(move |_, _, cx| {
                            let _ = weak.update(cx, |view, cx| view.switch(purpose, identity, cx));
                        }),
                );
            }
            menu
        })
    }
}

impl Render for AccountView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::current(window, cx);
        let width = window.viewport_size().width;
        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(24.))
            .bg(rgb(palette.background))
            .text_color(rgb(palette.ink))
            .font_family(cx.theme().font_family.clone())
            .text_size(px(14.))
            .line_height(px(22.))
            .child(
                div().flex().items_center().justify_between().gap_3().child(
                    div()
                        .text_size(px(20.))
                        .line_height(px(30.))
                        .font_weight(FontWeight::MEDIUM)
                        .child("账号与用途"),
                ),
            )
            .children(
                self.pending
                    .as_ref()
                    .map(|(label, _)| muted(palette, *label)),
            )
            .children(
                self.notice
                    .as_ref()
                    .map(|notice| muted(palette, notice.clone())),
            );
        let snapshot = self.with_accounts(SavedAccounts::read);
        match snapshot {
            Ok(snapshot) => {
                let main = snapshot.selected(Purpose::Main);
                let accounts = &snapshot.accounts;
                let busy = self.pending.is_some();
                let heading = |name: &'static str| {
                    div()
                        .text_size(px(16.))
                        .line_height(px(24.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(name)
                };
                let groups = div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .max_w(px(720.))
                    .w_full()
                    .mx_auto()
                    .pr(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .pb(px(24.))
                            .border_b_1()
                            .border_color(rgb(palette.border))
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .items_center()
                                    .gap_3()
                                    .child(heading("已保存账号"))
                                    .when(!accounts.is_empty(), |heading| {
                                        heading.child(
                                            Button::new("open-login")
                                                .primary()
                                                .label("添加账号")
                                                .disabled(busy)
                                                .on_click(cx.listener(|view, _, window, cx| {
                                                    view.open_login(window, cx)
                                                })),
                                        )
                                    }),
                            )
                            .when(accounts.is_empty(), |group| {
                                group.child(
                                    ui::status(
                                        palette,
                                        ui::Notice::SignIn,
                                        "暂无已保存账号",
                                        Some("登录后可同步收藏与观看记录。"),
                                    )
                                    .child(
                                        Button::new("add-first-account")
                                            .primary()
                                            .label("登录 B 站")
                                            .disabled(busy)
                                            .on_click(cx.listener(|view, _, window, cx| {
                                                view.open_login(window, cx)
                                            })),
                                    ),
                                )
                            })
                            .children(accounts.iter().enumerate().map(|(index, account)| {
                                div()
                                    .id(("saved-account", account.mid.get()))
                                    .when(index + 1 < accounts.len(), |row| {
                                        row.border_b_1().border_color(rgb(palette.border))
                                    })
                                    .child(self.account_row(Some(account), main, palette, cx))
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .pb_2()
                                    .child(heading("账号用途"))
                                    .child(self.purpose_picker(
                                        None,
                                        "切换全部用途".to_owned(),
                                        accounts,
                                        None,
                                        cx,
                                    )),
                            )
                            .children(snapshot.assignments.iter().copied().enumerate().map(
                                |(index, (purpose, current))| {
                                    let label =
                                        if purpose == Purpose::Main && current == Identity::Guest {
                                            "游客".to_owned()
                                        } else {
                                            snapshot.label(current)
                                        };
                                    div()
                                        .flex()
                                        .min_h(px(48.))
                                        .gap_3()
                                        .py_2()
                                        .when(width < px(568.), |row| row.flex_col())
                                        .when(width >= px(568.), |row| {
                                            row.justify_between().items_center()
                                        })
                                        .when(index + 1 < Purpose::ALL.len(), |row| {
                                            row.border_b_1().border_color(rgb(palette.border))
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .min_w_0()
                                                .flex_col()
                                                .child(purpose.label())
                                                .child(muted(palette, purpose.description())),
                                        )
                                        .child(self.purpose_picker(
                                            Some(purpose),
                                            label,
                                            accounts,
                                            Some(current),
                                            cx,
                                        ))
                                },
                            )),
                    )
                    .child(
                        div()
                            .id("guest-account")
                            .border_t_1()
                            .border_color(rgb(palette.border))
                            .child(self.account_row(None, main, palette, cx)),
                    );
                root.child(ui::scroll_area(
                    &self.scroll,
                    div().id("account-list").child(groups),
                ))
            }
            Err(error) => root.child(ui::status(
                palette,
                ui::Notice::Error,
                "无法读取账号",
                Some(&error),
            )),
        }
    }
}

fn muted(palette: Palette, text: impl Into<gpui_kit::SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(rgb(palette.muted))
        .child(text.into())
}

fn button(id: impl Into<ElementId>, text: &str, selected: bool, disabled: bool) -> Button {
    Button::new(id)
        .label(text.to_owned())
        .when(selected, Button::primary)
        .disabled(disabled)
}
