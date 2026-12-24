use std::{
    num::NonZeroU64,
    time::{Duration, Instant},
};

use app_core::accounts::{Identity, LoginRequest, Purpose};
use mobile_client::account::{self, AccountSnapshot, QrForeground, QrLogin, QrStatus};
use nsh_core::element::ImageSrc;

use super::*;
use crate::{
    kit::{
        controls::icon_button,
        focus::{focus_chrome, shows_focus},
    },
    policy::{UiFamily, WindowClass},
    tokens::{self, TypeScale},
};

#[derive(Clone)]
enum Command {
    Login,
    Scope(Option<Purpose>),
    Select(Identity),
    Remove(NonZeroU64),
    ConfirmRemove(NonZeroU64),
}

#[derive(Clone)]
struct Row {
    label: String,
    detail: String,
    command: Command,
    selected: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Preparing,
    Waiting,
    Scanned,
    Expired,
    Saving,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoginDisplay {
    Unavailable,
    Protected,
    #[cfg(debug_assertions)]
    EmulatorPreview,
}

#[derive(Clone, Copy)]
struct AccountPage<C: Fn() + Copy + 'static> {
    shell: Shell,
    close: C,
    owner: Owner,
    snapshot: Stored<Option<AccountSnapshot>>,
    rows: Signal<Vec<Row>>,
    scope: Signal<Option<Purpose>>,
    remove: Signal<Option<NonZeroU64>>,
    focus: Signal<usize>,
    message: Signal<String>,
    reading: Signal<bool>,
    phase: Signal<Phase>,
    image: Signal<Option<ImageSrc>>,
    flow: Stored<Option<QrLogin>>,
    foreground: Stored<Option<QrForeground>>,
    display: Signal<LoginDisplay>,
    request: Task,
    polling: Task,
    expiry: Task,
    list: ElementRef,
}

pub(super) fn page(
    shell: Shell,
    login: bool,
    close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let page = AccountPage {
        shell,
        close,
        owner: Owner::current(),
        snapshot: stored(None),
        rows: signal_with(Vec::new(), SignalEquals::Never),
        scope: signal(None),
        remove: signal(None),
        focus: signal(2),
        message: signal(String::new()),
        reading: signal(true),
        phase: signal(Phase::Idle),
        image: signal_with(None, SignalEquals::Never),
        flow: stored(None),
        foreground: stored(None),
        display: signal(LoginDisplay::Unavailable),
        request: Task::new(),
        polling: Task::new(),
        expiry: Task::new(),
        list: element_ref(),
    };
    page.rebuild();
    page.reload();
    if login {
        let pending = stored(true);
        effect(move || {
            if lifecycle() != Lifecycle::Active || page.phase.get() != Phase::Idle {
                pending.replace(false);
            } else if !page.reading.get()
                && page.display.get() == LoginDisplay::Protected
                && pending.replace(false)
                && page
                    .snapshot
                    .with(|s| s.as_ref().is_some_and(|s| s.accounts.is_empty()))
            {
                untracked(|| page.begin());
            }
        });
    }
    spawn(async move {
        let display = match host_call("lab.secure", Value::Bool(true)).await {
            Ok(Value::Bool(true)) => LoginDisplay::Protected,
            #[cfg(debug_assertions)]
            Ok(Value::String(mode)) if mode == "emulator-preview" => LoginDisplay::EmulatorPreview,
            _ => LoginDisplay::Unavailable,
        };
        page.display.set(display);
        if display == LoginDisplay::Unavailable {
            page.message
                .set("无法保护登录画面，二维码登录暂不可用。".into());
        }
    });
    effect(move || {
        if lifecycle() != Lifecycle::Active
            && matches!(
                page.phase.get(),
                Phase::Preparing | Phase::Waiting | Phase::Scanned
            )
        {
            page.stop_qr();
            page.message
                .set("登录已取消，请在前台重新生成二维码。".into());
        }
    });
    cleanup(move || {
        host_post("lab.secure", Value::Bool(false));
    });
    on_host_event("lab.key", move |event| {
        let Some(key) = event.as_str() else {
            return;
        };
        let key = step_key(key, false);
        page.shell.note_key_event(key);
        if key == "back" {
            page.leave();
            return;
        }
        if key == "ok" {
            page.activate(page.focus.get_untracked());
            return;
        }
        let count = page.rows.with(|rows| rows.len()) + 2;
        let at = page.focus.get_untracked();
        let next = match key {
            "up" if at <= 2 => 0,
            "down" if at < 2 => 2,
            "up" | "left" => at.saturating_sub(1),
            "down" | "right" => (at + 1).min(count.saturating_sub(1)),
            "pageUp" => at.saturating_sub(5),
            "pageDown" => (at + 5).min(count.saturating_sub(1)),
            _ => return,
        };
        page.focus.set(next);
        page.list.scroll_to_index(
            next.saturating_sub(2) as u32,
            Percentage(0.5),
            px(0.),
            false,
        );
    });
    on_back_press(move || {
        page.leave();
        true
    });
    let ctx = shell.ui_ctx;
    let wide_qr = move || ctx.get().window != WindowClass::Compact;
    view()
        .absolute()
        .inset_0()
        .bg(rgb(tokens::BG))
        .child(
            view()
                .flex_none()
                .w_full()
                .bg(rgb(tokens::CHROME))
                .border_b_1()
                .border_color(tokens::hairline())
                .pt(move || px(ctx.get().overscan_padding().top))
                .pl(move || px(ctx.get().overscan_padding().left + tokens::space::SM))
                .pr(move || px(ctx.get().overscan_padding().right + tokens::space::SM))
                .child(
                    view()
                        .h(move || px(ctx.get().top_bar_height()))
                        .flex_row()
                        .items_center()
                        .gap(px(tokens::space::SM))
                        .child(
                            icon_button(
                                ctx,
                                BACK,
                                "返回",
                                move || shell.keys.get() && page.focus.get() == 0,
                                || false,
                                move || {
                                    shell.note_touch_input();
                                    page.leave();
                                },
                            )
                            .test_id("account-back"),
                        )
                        .child(
                            text("账号管理")
                                .flex_1()
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).section)
                                })
                                .text_color(rgb(tokens::INK))
                                .font_weight(FontWeight::SEMIBOLD)
                                .number_of_lines(1),
                        )
                        .child(
                            icon_button(
                                ctx,
                                REFRESH,
                                "刷新账号",
                                move || shell.keys.get() && page.focus.get() == 1,
                                || false,
                                move || {
                                    shell.note_touch_input();
                                    page.activate(1);
                                },
                            )
                            .test_id("account-refresh"),
                        ),
                ),
        )
        .child(when(
            move || page.reading.get() || !page.message.get().is_empty(),
            move || {
                view()
                    .pl(move || px(ctx.get().overscan_padding().left + tokens::space::LG))
                    .pr(move || px(ctx.get().overscan_padding().right + tokens::space::SM))
                    .py(px(tokens::space::SM))
                    .child(
                        text(move || {
                            if page.reading.get() && page.message.get().is_empty() {
                                "正在读取本机账号…".to_owned()
                            } else {
                                page.message.get()
                            }
                        })
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                        .text_color(rgb(tokens::MUTED)),
                    )
            },
        ))
        .child(
            view()
                .flex_1()
                .min_h_0()
                .pl(move || px(ctx.get().overscan_padding().left))
                .pr(move || px(ctx.get().overscan_padding().right))
                .pb(move || px(ctx.get().overscan_padding().bottom))
                .style_when(wide_qr, |style| style.flex_row().justify_center())
                .child(when(
                    move || page.image.get().is_some(),
                    move || {
                        view()
                            .p(px(tokens::space::LG))
                            .items_center()
                            .justify_center()
                            .flex_none()
                            .child(dynamic(move || {
                                page.image.get().map(|source| {
                                    image(source).size(px(if wide_qr() { 270. } else { 190. }))
                                })
                            }))
                    },
                ))
                .child(
                    list(
                        move || page.rows.with(|rows| rows.len()),
                        move |at| page.row(at),
                    )
                    .element_ref(&page.list)
                    .style_when(wide_qr, |s| s.max_w(px(tokens::space::SETTINGS_MAX_WIDTH)))
                    .flex_1()
                    .estimated_item_size(move || px(if ctx.get().is_tv() { 62. } else { 50. }))
                    .content_padding(px(tokens::space::SM))
                    .row_gap(px(tokens::space::XS))
                    .on_scroll_drag_start(move |_: &Point<Points>| page.shell.note_touch_input()),
                ),
        )
}

fn account_error(error: account::AccountError) -> RequestError {
    RequestError::Unavailable(error.to_string())
}
fn message(error: &RequestError) -> String {
    match error {
        RequestError::Unavailable(text) => text.clone(),
        _ => describe(error),
    }
}

impl<C: Fn() + Copy + 'static> AccountPage<C> {
    fn stop_qr(self) {
        self.foreground.replace(None);
        self.flow.with(|flow| {
            if let Some(flow) = flow.take() {
                flow.cancel();
            }
        });
        self.polling.cancel();
        self.expiry.cancel();
        self.image.set(None);
        if self.phase.get_untracked() != Phase::Saving {
            self.phase.set(Phase::Idle);
        }
    }

    fn leave(self) {
        self.stop_qr();
        (self.close)();
    }

    fn rebuild(self) {
        let scope = self.scope.get_untracked();
        let desktop = self.shell.family == UiFamily::LargeScreen;
        let empty = self
            .snapshot
            .with(|s| s.as_ref().is_some_and(|s| s.accounts.is_empty()));
        let mut rows = vec![
            Row {
                label: if desktop {
                    "添加账号"
                } else {
                    "扫码登录"
                }
                .into(),
                detail: match (desktop, empty) {
                    (true, true) => "添加账号后可分场景指定账号，首次登录用于所有用途".into(),
                    (false, true) => "首次登录用于所有用途".into(),
                    _ => String::new(),
                },
                command: Command::Login,
                selected: false,
            },
            Row {
                label: "所有用途".into(),
                detail: String::new(),
                command: Command::Scope(None),
                selected: scope.is_none(),
            },
        ];
        if desktop && empty {
            rows.truncate(1);
            self.focus.set(self.focus.get_untracked().min(2));
            self.rows.set(rows);
            return;
        }
        for purpose in Purpose::ALL {
            let selected = self
                .snapshot
                .with(|snapshot| {
                    snapshot.as_ref().map(|snapshot| {
                        let identity = snapshot.selected[purpose.index()].1;
                        match identity {
                            Identity::Guest => "游客".to_owned(),
                            Identity::Saved(mid) => snapshot
                                .accounts
                                .iter()
                                .find(|account| account.mid == mid)
                                .map_or_else(
                                    || "账号已移除".into(),
                                    |account| account.name.clone(),
                                ),
                        }
                    })
                })
                .unwrap_or_else(|| "正在读取".into());
            rows.push(Row {
                label: purpose.label().into(),
                detail: selected,
                command: Command::Scope(Some(purpose)),
                selected: scope == Some(purpose),
            });
        }
        rows.push(Row {
            label: "游客模式".into(),
            detail: "仅切换所选用途，保留已登录账号".into(),
            command: Command::Select(Identity::Guest),
            selected: false,
        });
        self.snapshot.with(|snapshot| {
            if let Some(snapshot) = snapshot {
                for account in &snapshot.accounts {
                    rows.push(Row {
                        label: format!("使用 {}", account.name),
                        detail: format!("UID {}", account.mid),
                        command: Command::Select(Identity::Saved(account.mid)),
                        selected: false,
                    });
                    let confirm = self.remove.get_untracked() == Some(account.mid);
                    rows.push(Row {
                        label: format!(
                            "{} {}",
                            if confirm {
                                "确认从本机移除"
                            } else {
                                "从本机移除"
                            },
                            account.name
                        ),
                        detail: if confirm {
                            "删除本机凭据和该账号的本机片单，相关用途切换到游客模式。".into()
                        } else {
                            String::new()
                        },
                        command: if confirm {
                            Command::ConfirmRemove(account.mid)
                        } else {
                            Command::Remove(account.mid)
                        },
                        selected: confirm,
                    });
                }
            }
        });
        self.focus
            .set(self.focus.get_untracked().min(rows.len() + 1));
        self.rows.set(rows);
    }

    fn reload(self) {
        self.shell.load(
            self.request,
            Priority::Interactive,
            |app| account::snapshot(app).map_err(account_error),
            move |result| {
                match result {
                    Ok(snapshot) => {
                        self.snapshot.replace(Some(snapshot));
                        self.rebuild();
                    }
                    Err(error) => self.message.set(message(&error)),
                }
                self.reading.set(false);
            },
        );
    }

    fn signing_in(self) -> bool {
        matches!(
            self.phase.get(),
            Phase::Preparing | Phase::Waiting | Phase::Scanned
        )
    }

    fn activate(self, at: usize) {
        if at == 0 {
            self.leave();
            return;
        }
        if self.phase.get_untracked() == Phase::Saving {
            return;
        }
        if at == 1 {
            if !self.signing_in() {
                self.reading.set(true);
                self.message.set(String::new());
            }
            self.reload();
            return;
        }
        let Some(command) = self
            .rows
            .with(|rows| rows.get(at - 2).map(|row| row.command.clone()))
        else {
            return;
        };
        match command {
            Command::Login if self.signing_in() => {
                self.stop_qr();
                self.message.set("登录已取消".into());
            }
            Command::Login => self.begin(),
            Command::Scope(scope) => {
                self.scope.set(scope);
                if !self.signing_in() {
                    self.message.set(match scope {
                        None => "更改所有用途的账号".into(),
                        Some(Purpose::Main) => "跟随原主账号的用途将同步切换".into(),
                        Some(purpose) => format!("仅更改「{}」的账号", purpose.label()),
                    });
                }
                self.remove.set(None);
                self.rebuild();
            }
            Command::Select(identity) => {
                let scope = self.scope.get_untracked();
                self.write(move |app| {
                    account::select(app, scope, identity)
                        .map(|_| ())
                        .map_err(account_error)
                });
            }
            Command::Remove(mid) => {
                self.stop_qr();
                self.remove.set(Some(mid));
                self.rebuild();
            }
            Command::ConfirmRemove(mid) => {
                self.write(move |app| account::forget_local(app, mid).map_err(account_error))
            }
        }
    }

    fn write(
        self,
        write: impl FnOnce(&app_core::Application) -> Result<(), RequestError> + Send + 'static,
    ) {
        self.stop_qr();
        self.phase.set(Phase::Saving);
        self.message.set("正在保存账号选择…".into());
        let client = self.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client.write(write).await;
                if let Some(epoch) = self.shell.identity_epoch.try_get() {
                    self.shell.identity_epoch.try_set(epoch.wrapping_add(1));
                }
                if self.owner.is_live() {
                    self.phase.set(Phase::Idle);
                    self.remove.set(None);
                    self.message.set(
                        result
                            .as_ref()
                            .map_or_else(message, |_| "账号选择已保存。".into()),
                    );
                    self.reload();
                }
            });
        });
    }

    fn begin(self) {
        if lifecycle() != Lifecycle::Active
            || self.display.get_untracked() == LoginDisplay::Unavailable
            || !self.shell.secure_storage
        {
            self.message
                .set("安全凭据存储或画面保护不可用，请稍后重试。".into());
            return;
        }
        self.stop_qr();
        let flow = QrLogin::default();
        self.foreground.replace(Some(flow.foreground()));
        self.flow.replace(Some(flow.clone()));
        self.phase.set(Phase::Preparing);
        self.message.set("正在生成登录二维码…".into());
        self.shell.load(
            self.polling,
            Priority::Interactive,
            move |app| flow.begin(app, LoginRequest::Add).map_err(account_error),
            move |result| match result {
                Ok(qr) => {
                    if lifecycle() != Lifecycle::Active {
                        self.stop_qr();
                        return;
                    }
                    self.image
                        .set(Some(ImageSrc::rgba(qr.width, qr.height, qr.rgba)));
                    self.phase.set(Phase::Waiting);
                    self.message.set(
                        match self.display.get_untracked() {
                            #[cfg(debug_assertions)]
                            LoginDisplay::EmulatorPreview => {
                                "模拟器可投屏，请在私密环境用哔哩哔哩 App 扫码"
                            }
                            _ => "请用哔哩哔哩 App 扫码",
                        }
                        .into(),
                    );
                    self.expiry.start(async move {
                        timer(qr.expires_at.saturating_duration_since(Instant::now())).await;
                        self.stop_qr();
                        self.phase.set(Phase::Expired);
                        self.message.set("二维码已过期，请重新生成。".into());
                    });
                    self.poll_later();
                }
                Err(error) => {
                    self.stop_qr();
                    self.message.set(message(&error));
                }
            },
        );
    }

    fn poll_later(self) {
        let client = self.shell.client.get();
        self.polling.start(async move {
            timer(Duration::from_secs(2)).await;
            if lifecycle() != Lifecycle::Active {
                self.stop_qr();
                return;
            }
            let Some(flow) = self.flow.with(|flow| flow.clone()) else {
                return;
            };
            let result = client
                .read(Priority::Interactive, move |app| {
                    flow.poll(app).map_err(account_error)
                })
                .await;
            match result {
                Ok(QrStatus::WaitingForScan) => self.poll_later(),
                Ok(QrStatus::WaitingForConfirmation) => {
                    self.phase.set(Phase::Scanned);
                    self.message.set("已扫码，请在手机确认登录。".into());
                    self.poll_later();
                }
                Ok(QrStatus::Confirmed) => self.finish(),
                Ok(QrStatus::Expired) => {
                    self.stop_qr();
                    self.phase.set(Phase::Expired);
                    self.message.set("二维码已过期，请重新生成。".into());
                }
                Ok(QrStatus::Saved { .. }) => {}
                Err(error) => {
                    self.stop_qr();
                    self.message.set(message(&error));
                }
            }
        });
    }

    fn finish(self) {
        if lifecycle() != Lifecycle::Active {
            self.stop_qr();
            return;
        }
        let Some(flow) = self.flow.with(|flow| flow.clone()) else {
            return;
        };
        self.image.set(None);
        self.expiry.cancel();
        self.phase.set(Phase::Saving);
        self.message.set("已确认，正在安全保存账号…".into());
        let client = self.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| flow.finish(app).map_err(account_error))
                    .await;
                if let Some(epoch) = self.shell.identity_epoch.try_get() {
                    self.shell.identity_epoch.try_set(epoch.wrapping_add(1));
                }
                if self.owner.is_live() {
                    self.phase.set(Phase::Idle);
                    self.flow.replace(None);
                    self.message.set(match result {
                        Ok(QrStatus::Saved { account, .. }) => format!("{} 已登录。", account.name),
                        Err(error) => message(&error),
                        _ => "登录未完成，请重试。".into(),
                    });
                    self.reload();
                }
            });
        });
    }

    fn row(self, at: Position) -> View {
        let ctx = self.shell.ui_ctx;
        let row = move || list_item(self.rows, at);
        let focused = move || self.shell.keys.get() && self.focus.get() == at.index() + 2;
        let selected = move || row().is_some_and(|row| row.selected);
        let cancel = move || at.index() == 0 && self.signing_in();
        let title = move || {
            if cancel() {
                "取消扫码登录".to_owned()
            } else {
                row().map_or(String::new(), |row| row.label)
            }
        };
        let detail = move || {
            if cancel() {
                String::new()
            } else {
                row().map_or(String::new(), |row| row.detail)
            }
        };
        let add =
            move || self.shell.family == UiFamily::LargeScreen && at.index() == 0 && !cancel();
        let side = move || {
            row().is_some_and(|r| {
                matches!(
                    r.command,
                    Command::Scope(_) | Command::Select(Identity::Saved(_))
                )
            })
        };

        let base =
            view()
                .bind_test_id(move || format!("account-row-{}", at.index()))
                .min_h(move || px(if ctx.get().is_tv() { 56. } else { 46. }))
                .justify_center()
                .style_when(side, |s| s.flex_row().items_center())
                .px(px(tokens::space::LG))
                .py(px(tokens::space::SM))
                .gap(px(4.))
                .label(title)
                .role(AccessibilityRole::Button)
                .accessibility_state(move || {
                    selection(selected() || shows_focus(ctx.get(), focused()))
                })
                .on_press(move || {
                    self.shell.note_touch_input();
                    let index = at.index() + 2;
                    self.focus.set(index);
                    self.activate(index);
                })
                .child(when(add, move || {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(tokens::space::SM))
                        .child(icon(PLUS, 16., || rgb(tokens::ACCENT)))
                        .child(text("添加账号").text_color(rgb(tokens::ACCENT)).text_size(
                            move || px(TypeScale::for_distance(ctx.get().distance).body),
                        ))
                }))
                .child(when(
                    move || !add(),
                    move || {
                        text(title)
                            .style_when(side, |s| s.flex_1().min_w_0())
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                            .text_color(move || {
                                let is_focused = shows_focus(ctx.get(), focused());
                                rgb(if is_focused {
                                    tokens::INK
                                } else if selected() {
                                    tokens::ACCENT
                                } else {
                                    tokens::INK
                                })
                            })
                            .number_of_lines(1)
                    },
                ))
                .child(when(
                    move || !detail().is_empty(),
                    move || {
                        text(detail)
                            .flex_shrink(1.)
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                            .text_color(rgb(tokens::MUTED))
                            .number_of_lines(2)
                    },
                ));
        focus_chrome(base, ctx, focused, selected, tokens::radius::MD)
    }
}
