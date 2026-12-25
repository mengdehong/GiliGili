use crate::{
    controls::{ButtonVariant, button, grouped_row, render_icon_button},
    focus::focus_chrome,
    icons::{self, icon},
    sheet::option_row,
    tokens::{self, ControlContext},
};
use nsh_core::prelude::*;
use std::num::NonZeroU64;

pub type Identity = Option<NonZeroU64>;
pub const GUEST: &str = "游客模式";
pub const PRIVACY: &str = "个人空间隐私";

#[derive(Clone, PartialEq)]
pub struct Profile {
    pub uid: NonZeroU64,
    pub name: String,
    pub avatar: Option<String>,
    pub status: String,
    pub membership: Option<String>,
    pub notice: Option<(String, bool)>,
}

impl Profile {
    pub fn new(uid: NonZeroU64, name: String) -> Self {
        Self {
            uid,
            name,
            avatar: None,
            status: String::new(),
            membership: None,
            notice: None,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Role<P> {
    pub key: P,
    pub primary: bool,
    pub label: &'static str,
    pub description: &'static str,
    pub selected: Identity,
}

#[derive(Clone, PartialEq)]
pub struct Manager<P> {
    pub profiles: Vec<Profile>,
    pub roles: Vec<Role<P>>,
    pub summary: String,
    pub expanded: bool,
    pub notice: Option<String>,
    pub error: Option<String>,
    pub busy: bool,
    pub device: Option<(NonZeroU64, String)>,
}
impl<P> Default for Manager<P> {
    fn default() -> Self {
        Self {
            profiles: Vec::new(),
            roles: Vec::new(),
            summary: String::new(),
            expanded: false,
            notice: None,
            error: None,
            busy: false,
            device: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action<P> {
    Add,
    Manage,
    Expand(bool),
    Switch(Identity),
    Assign(P, Identity),
    Copy(NonZeroU64),
    Check(NonZeroU64),
    Refresh(NonZeroU64),
    Remove(NonZeroU64, bool),
    Device(NonZeroU64),
    Generate(NonZeroU64),
    Save(NonZeroU64, String),
}

fn note(value: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(value).text_size(px(12.)).text_color(tokens::MUTED)
}

fn avatar(url: Option<String>, size: f32) -> View {
    let frame = view()
        .size(px(size))
        .flex_none()
        .rounded(px(size / 2.))
        .overflow_hidden()
        .items_center()
        .justify_center()
        .bg(tokens::SELECTION)
        .child(icon(icons::PROFILE, size * 0.7, || tokens::MUTED.rgba()));
    frame.children(url.map(|url| image(url).absolute().inset_0().size_full()))
}

fn choice(
    ctx: Memo<impl ControlContext>,
    profile: Option<&Profile>,
    selected: bool,
    focused: impl Fn() -> bool + Copy + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    let name = profile.map_or_else(|| GUEST.to_owned(), |p| p.name.clone());
    let membership = profile.and_then(|p| p.membership.clone());
    let label = membership
        .as_ref()
        .map_or_else(|| name.clone(), |m| format!("{name}，{m}"));
    let row = view()
        .w_full()
        .flex_row()
        .items_center()
        .min_h(move || px(ctx.get().controls().sheet_row_height))
        .py(px(4.))
        .gap(px(8.))
        .px(px(8.))
        .role(AccessibilityRole::Button)
        .focusable(true)
        .label(label)
        .disabled(move || !enabled())
        .accessibility_state(move || AccessibilityState {
            selected,
            disabled: !enabled(),
            ..Default::default()
        })
        .on_press(move || {
            if enabled() {
                press()
            }
        })
        .child(avatar(profile.and_then(|p| p.avatar.clone()), 26.))
        .child(
            view()
                .flex_1()
                .min_w_0()
                .child(
                    text(name)
                        .number_of_lines(1)
                        .text_color(tokens::INK)
                        .text_size(move || px(ctx.get().controls().typography.body)),
                )
                .children(
                    profile.map(|p| note(membership.unwrap_or_else(|| format!("UID {}", p.uid)))),
                ),
        )
        .children(selected.then(|| icon(icons::DONE, 16., || tokens::ACCENT.rgba())));
    focus_chrome(row, ctx, focused, move || selected, tokens::radius::SM)
}

impl<P: Copy + Eq + 'static> Manager<P> {
    fn label(&self, uid: Identity) -> String {
        match uid {
            None => GUEST.to_owned(),
            Some(uid) => self
                .profiles
                .iter()
                .find(|p| p.uid == uid)
                .map_or_else(|| format!("UID {uid}"), |p| p.name.clone()),
        }
    }

    fn choices(
        &self,
        ctx: Memo<impl ControlContext>,
        selected: Option<Identity>,
        press: impl Fn(Identity) + Copy + 'static,
    ) -> View {
        let enabled = !self.busy;
        view().children(
            self.profiles
                .iter()
                .map(Some)
                .chain([None])
                .map(move |profile| {
                    let id = profile.map(|p| p.uid);
                    choice(
                        ctx,
                        profile,
                        selected == Some(id),
                        || false,
                        move || enabled,
                        move || press(id),
                    )
                }),
        )
    }

    pub fn switcher(
        &self,
        ctx: Memo<impl ControlContext>,
        send: impl Fn(Action<P>) + Copy + 'static,
    ) -> View {
        let main = self
            .roles
            .iter()
            .find(|r| r.primary)
            .and_then(|role| role.selected);
        let split = self
            .roles
            .iter()
            .filter(|role| role.selected != main)
            .collect::<Vec<_>>();
        let body = if self.error.is_some() {
            view().child(note("无法读取已保存账号"))
        } else {
            view()
                .child(
                    self.choices(ctx, split.is_empty().then_some(main), move |uid| {
                        send(Action::Switch(uid))
                    }),
                )
                .children((!split.is_empty()).then(|| {
                    view()
                        .gap(px(4.))
                        .p(px(8.))
                        .border_t_1()
                        .border_color(tokens::hairline)
                        .child(note("当前分流状态"))
                        .children(split.into_iter().map(|role| {
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(10.))
                                .child(note(role.label))
                                .child(
                                    text(self.label(role.selected))
                                        .min_w_0()
                                        .number_of_lines(1)
                                        .text_color(tokens::INK)
                                        .text_size(px(12.)),
                                )
                        }))
                }))
        };
        view()
            .w_full()
            .gap(px(4.))
            .child(note("切换当前账号（全部用途）"))
            .child(body)
            .child(grouped_row(
                ctx,
                Some(icons::PLUS),
                "添加新账号…",
                None,
                view(),
                false,
                0.,
                || false,
                move || send(Action::Add),
            ))
            .child(grouped_row(
                ctx,
                Some(icons::SETTINGS),
                "管理账号与用途",
                None,
                view(),
                false,
                0.,
                || false,
                move || send(Action::Manage),
            ))
    }

    pub fn manager(
        &self,
        ctx: Memo<impl ControlContext>,
        send: impl Fn(Action<P>) + Copy + 'static,
    ) -> View {
        let busy = self.busy;
        let enabled = move || !busy;
        let root = view()
            .w_full()
            .gap(px(8.))
            .children(self.notice.clone().map(note));
        if let Some(error) = &self.error {
            return root
                .child(text(format!("无法读取账号：{error}")).text_color(tokens::status::DANGER));
        }
        let root = root.child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(4.))
                .child(
                    text("账号管理")
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens::MUTED),
                )
                .child(
                    button(
                        ctx,
                        Some(icons::PLUS),
                        "添加账号",
                        ButtonVariant::Primary,
                        || false,
                        || false,
                        enabled,
                        move || send(Action::Add),
                    )
                    .focusable(true)
                    .px(px(7.))
                    .gap(px(4.))
                    .max_h(px(26.)),
                ),
        );

        let open = signal(None);
        let expanded = signal(self.expanded);
        let picker = signal(None);
        let mut body = view()
            .w_full()
            .bg(tokens::SURFACE)
            .border_1()
            .border_color(tokens::BORDER)
            .rounded(px(6.));
        if self.profiles.is_empty() {
            return root.child(
                body.px(px(16.))
                    .min_h(px(44.))
                    .justify_center()
                    .child(note("添加账号后可分场景指定账号")),
            );
        }
        for profile in &self.profiles {
            let uid = profile.uid;
            let selected = Some(uid);
            let main = self
                .roles
                .iter()
                .any(|role| role.primary && role.selected == selected);
            let title = view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(
                    text(profile.name.clone())
                        .test_id("account-name")
                        .flex_shrink(1.)
                        .min_w_0()
                        .number_of_lines(1)
                        .text_color(tokens::INK)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(14.)),
                )
                .children(
                    self.roles
                        .iter()
                        .filter(|role| role.selected == selected && (role.primary || !main))
                        .map(|role| {
                            view()
                                .test_id(if main {
                                    "main-account-badge"
                                } else {
                                    "role-badge"
                                })
                                .flex_none()
                                .rounded(px(4.))
                                .px(px(5.))
                                .py(px(1.))
                                .bg(tokens::active_fill_rgba)
                                .child(
                                    text(role.label)
                                        .text_color(tokens::ACCENT)
                                        .text_size(px(11.)),
                                )
                        }),
                );
            let copied = signal(false);
            let has_status = !profile.status.is_empty();
            let details = view()
                .test_id("account-details")
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(5.))
                .children(has_status.then(|| {
                    text(profile.status.clone())
                        .max_w_full()
                        .min_w_0()
                        .number_of_lines(1)
                        .text_size(px(12.))
                        .text_color(tokens::MUTED)
                }))
                .children(has_status.then(|| note("·")))
                .child(
                    view()
                        .focusable(true)
                        .flex_none()
                        .min_w_0()
                        .max_w_full()
                        .role(AccessibilityRole::Button)
                        .label(format!("复制 UID {uid}"))
                        .test_id(&format!("account-uid-{uid}"))
                        .on_press(move || {
                            send(Action::Copy(uid));
                            if !copied.get_untracked() {
                                copied.set(true);
                                spawn(async move {
                                    timer(std::time::Duration::from_millis(1400)).await;
                                    copied.set(false);
                                });
                            }
                        })
                        .hover(|s| s.bg(tokens::HOVER))
                        .child(note(format!("UID {uid}")))
                        .child(when(copied, || {
                            view()
                                .absolute()
                                .inset_0()
                                .bg(tokens::SURFACE)
                                .child(note("已复制"))
                        })),
                );
            let active = move || open.get() == selected;
            let mut actions = vec![("设备标识", Action::Device(uid))];
            if !main && let Some(role) = self.roles.iter().find(|r| r.primary) {
                actions.push(("设为主账号", Action::Assign(role.key, selected)));
            }
            actions.extend([
                ("刷新会话", Action::Refresh(uid)),
                ("检查登录", Action::Check(uid)),
                ("仅移除本机信息", Action::Remove(uid, false)),
                ("注销平台会话", Action::Remove(uid, true)),
            ]);
            body = body.child(
                view()
                    .px(px(16.))
                    .py(px(6.))
                    .gap(px(6.))
                    .border_b_1()
                    .border_color(tokens::BORDER)
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(avatar(profile.avatar.clone(), 36.))
                            .child(
                                view()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(1.))
                                    .child(title)
                                    .child(details),
                            )
                            .child(render_icon_button(
                                ctx,
                                icons::MORE_HORIZ,
                                "账号操作",
                                Some(32.),
                                || false,
                                active,
                                enabled,
                                move || open.set(if active() { None } else { selected }),
                            )),
                    )
                    .children(profile.notice.clone().map(|(msg, failed)| {
                        text(msg).text_size(px(12.)).text_color(if failed {
                            tokens::status::DANGER
                        } else {
                            tokens::ACCENT
                        })
                    }))
                    .child(when(active, move || {
                        view().flex_row().flex_wrap().gap(px(4.)).children(
                            actions.clone().into_iter().map(move |(name, action)| {
                                button(
                                    ctx,
                                    None,
                                    name,
                                    ButtonVariant::Ghost,
                                    || false,
                                    || false,
                                    enabled,
                                    move || {
                                        open.set(None);
                                        send(action.clone())
                                    },
                                )
                            }),
                        )
                    }))
                    .children(self.device.as_ref().filter(|(id, _)| *id == uid).map(
                        |(_, value)| {
                            let value = signal(value.clone());
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    nsh_core::element::input()
                                        .placeholder("buvid3")
                                        .value(move || value.get())
                                        .text_color(tokens::INK)
                                        .bg(tokens::CHROME)
                                        .h(px(34.))
                                        .px(px(8.))
                                        .rounded(px(6.))
                                        .flex_1()
                                        .min_w(px(158.))
                                        .disabled(busy)
                                        .on_change(move |s: &str| value.set(s.to_owned())),
                                )
                                .child(button(
                                    ctx,
                                    None,
                                    "随机生成",
                                    ButtonVariant::Ghost,
                                    || false,
                                    || false,
                                    enabled,
                                    move || send(Action::Generate(uid)),
                                ))
                                .child(button(
                                    ctx,
                                    None,
                                    "保存",
                                    ButtonVariant::Primary,
                                    || false,
                                    || false,
                                    enabled,
                                    move || send(Action::Save(uid, value.get_untracked())),
                                ))
                        },
                    )),
            );
        }
        let accounts = self.clone();
        body = body
            .child(
                grouped_row(
                    ctx,
                    None,
                    "分场景指定账号",
                    None,
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(note(self.summary.clone()))
                        .child(dynamic(move || {
                            icon(
                                if expanded.get() {
                                    icons::CHEVRON_UP
                                } else {
                                    icons::CHEVRON_DOWN
                                },
                                12.,
                                || tokens::MUTED.rgba(),
                            )
                        })),
                    false,
                    0.,
                    || false,
                    move || {
                        let next = !expanded.get_untracked();
                        expanded.set(next);
                        send(Action::Expand(next));
                    },
                )
                .px(px(14.))
                .focusable(true)
                .focus_visible(|s| s.border_color(tokens::FOCUS_RING)),
            )
            .child(when(expanded, move || {
                view().children(
                    accounts
                        .roles
                        .iter()
                        .filter(|role| !role.primary)
                        .map(|role| {
                            let key = role.key;
                            let selected = role.selected;
                            let name = accounts.label(selected);
                            let choices = accounts.clone();
                            view()
                                .child(grouped_row(
                                    ctx,
                                    None,
                                    role.label,
                                    Some(role.description.into()),
                                    note(name),
                                    false,
                                    0.,
                                    || false,
                                    move || {
                                        if !busy {
                                            picker.set(if picker.get_untracked() == Some(key) {
                                                None
                                            } else {
                                                Some(key)
                                            })
                                        }
                                    },
                                ))
                                .child(when(
                                    move || picker.get() == Some(key),
                                    move || {
                                        choices.choices(ctx, Some(selected), move |uid| {
                                            picker.set(None);
                                            send(Action::Assign(key, uid));
                                        })
                                    },
                                ))
                        }),
                )
            }));
        root.child(body)
    }
}

#[derive(Clone, PartialEq)]
pub enum Prompt {
    Guest,
    SignIn,
    Remove {
        uid: NonZeroU64,
        name: String,
        logout: bool,
    },
}
pub fn prompt(
    ctx: Memo<impl ControlContext>,
    prompt: Prompt,
    answer: impl Fn(bool) + Copy + 'static,
) -> View {
    let (detail, action, variant) = match prompt {
        Prompt::Guest => (
            "所有用途将切换到游客模式，保留已登录账号。".into(),
            "切换到游客模式",
            ButtonVariant::Primary,
        ),
        Prompt::SignIn => (
            "登录后将继续刚才的操作。".into(),
            "重新登录",
            ButtonVariant::Primary,
        ),
        Prompt::Remove { uid, name, logout } => {
            let (message, action) = if logout {
                ("注销 B 站会话并删除本机信息", "注销平台会话")
            } else {
                ("删除本机登录信息", "移除本机信息")
            };
            (
                format!(
                    "{name}（UID {uid}）\n此操作会{message}。使用此账号的场景将切换到游客模式。"
                ),
                action,
                ButtonVariant::Destructive,
            )
        }
    };
    view()
        .w_full()
        .gap(px(16.))
        .child(text(detail).text_size(px(14.)).text_color(tokens::INK))
        .child(
            view()
                .flex_row()
                .justify_end()
                .gap(px(8.))
                .child(button(
                    ctx,
                    None,
                    "取消",
                    ButtonVariant::Ghost,
                    || false,
                    || false,
                    || true,
                    move || answer(false),
                ))
                .child(button(
                    ctx,
                    None,
                    action,
                    variant,
                    || false,
                    || false,
                    || true,
                    move || answer(true),
                )),
        )
}

pub fn privacy<K: Copy + 'static>(
    ctx: Memo<impl ControlContext>,
    items: Vec<(K, &'static str, bool)>,
    changed: bool,
    saving: bool,
    change: impl Fn(K, bool) + Copy + 'static,
    save: impl Fn() + Copy + 'static,
) -> View {
    view()
        .w_full()
        .gap(px(6.))
        .child(
            text(PRIVACY)
                .text_color(tokens::INK)
                .font_weight(FontWeight::SEMIBOLD),
        )
        .children(
            items
                .is_empty()
                .then(|| note("当前账号没有可编辑的空间隐私设置")),
        )
        .children((!items.is_empty()).then(|| {
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .child(note("保存后同步至 B 站个人空间"))
                .children((changed || saving).then(|| {
                    button(
                        ctx,
                        None,
                        if saving {
                            "保存中…"
                        } else {
                            "保存空间隐私"
                        },
                        ButtonVariant::Primary,
                        || false,
                        || false,
                        move || changed && !saving,
                        save,
                    )
                }))
        }))
        .children(items.into_iter().map(move |(key, label, value)| {
            crate::settings::desktop_switch(ctx, label, None, value, !saving, move || {
                change(key, !value)
            })
            .test_id(label)
        }))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Command<P> {
    Login,
    Scope(Option<P>),
    Select(Identity),
    Remove(NonZeroU64),
    ConfirmRemove(NonZeroU64),
}

#[derive(Clone)]
pub struct Row<P> {
    pub command: Command<P>,
    label: String,
    detail: String,
    selected: bool,
    profile: Option<Profile>,
}

impl<P: Copy + Eq + 'static> Manager<P> {
    pub fn rows(
        &self,
        scope: Option<P>,
        remove: Identity,
        large: bool,
        loaded: bool,
        target: Option<&str>,
    ) -> Vec<Row<P>> {
        let empty = loaded && self.profiles.is_empty();
        let mut rows = vec![Row {
            label: if empty {
                "登录哔哩哔哩"
            } else {
                "添加账号"
            }
            .into(),
            detail: match (large, empty) {
                (true, true) => "添加账号后可分场景指定账号，首次登录用于所有用途".into(),
                (_, true) => "首次登录用于所有用途".into(),
                _ => target.map_or_else(String::new, |label| format!("登录后用于「{label}」")),
            },
            command: Command::Login,
            selected: false,
            profile: None,
        }];
        if large && empty {
            return rows;
        }
        rows.push(Row {
            label: "所有用途".into(),
            detail: String::new(),
            command: Command::Scope(None),
            selected: scope.is_none(),
            profile: None,
        });
        for role in &self.roles {
            rows.push(Row {
                label: role.label.into(),
                detail: if loaded {
                    self.label(role.selected)
                } else {
                    "正在读取".into()
                },
                command: Command::Scope(Some(role.key)),
                selected: scope == Some(role.key),
                profile: None,
            });
        }
        let selected = |uid: Identity| {
            loaded
                && match scope {
                    Some(key) => self.roles.iter().any(|r| r.key == key && r.selected == uid),
                    None => !self.roles.is_empty() && self.roles.iter().all(|r| r.selected == uid),
                }
        };
        rows.push(Row {
            label: GUEST.into(),
            detail: "仅切换所选用途，保留已登录账号".into(),
            command: Command::Select(None),
            selected: selected(None),
            profile: None,
        });
        for profile in &self.profiles {
            let uid = profile.uid;
            let confirm = remove == Some(uid);
            rows.push(Row {
                command: Command::Select(Some(uid)),
                selected: selected(Some(uid)),
                profile: Some(profile.clone()),
                label: String::new(),
                detail: String::new(),
            });
            rows.push(Row {
                label: format!(
                    "{} {}",
                    if confirm {
                        "确认从本机移除"
                    } else {
                        "从本机移除"
                    },
                    profile.name
                ),
                detail: if confirm {
                    "删除本机凭据，相关用途切换到游客模式。".into()
                } else {
                    String::new()
                },
                command: if confirm {
                    Command::ConfirmRemove(uid)
                } else {
                    Command::Remove(uid)
                },
                selected: confirm,
                profile: None,
            });
        }
        rows
    }
}

impl<P: Copy + 'static> Row<P> {
    pub fn view(
        self,
        ctx: Memo<impl ControlContext>,
        large: bool,
        focused: impl Fn() -> bool + Copy + 'static,
        enabled: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + Copy + 'static,
    ) -> View {
        match self.command {
            Command::Select(Some(_)) => choice(
                ctx,
                self.profile.as_ref(),
                self.selected,
                focused,
                enabled,
                press,
            ),
            Command::Scope(_) | Command::Select(None) => option_row(
                ctx,
                None,
                self.label,
                self.detail,
                focused,
                move || self.selected,
                false,
                enabled,
                press,
            ),
            _ => grouped_row(
                ctx,
                (large && matches!(self.command, Command::Login)).then_some(icons::PLUS),
                self.label,
                (!self.detail.is_empty()).then(|| self.detail.into()),
                view(),
                false,
                0.,
                focused,
                press,
            )
            .disabled(move || !enabled()),
        }
    }
}

#[derive(PartialEq)]
pub struct AuthGate {
    pub secondary: bool,
    pub error: Option<String>,
}
impl AuthGate {
    pub fn view(&self, ctx: Memo<impl ControlContext>, login: impl Fn() + 'static) -> View {
        let variant = if self.secondary {
            ButtonVariant::Outlined
        } else {
            ButtonVariant::Primary
        };
        view()
            .items_start()
            .gap(px(6.))
            .child(button(
                ctx,
                None,
                "重新登录",
                variant,
                || false,
                || false,
                || true,
                login,
            ))
            .children(self.error.as_ref().map(|err| {
                text(format!("无法读取登录账号：{err}"))
                    .text_color(tokens::status::DANGER)
                    .text_size(px(12.))
            }))
    }
}
