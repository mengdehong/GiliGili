mod host;
use ui_core::network::ReadExecutor;
mod login;
mod switcher;
pub use switcher::switcher;
pub mod privacy;

use std::{
    collections::BTreeMap,
    num::NonZeroU64,
    time::{Duration, Instant},
};

use app_core::{
    Application, RequestError,
    accounts::{Account, Accounts, Buvid, Identity, LoginTarget, Purpose},
    snapshots,
    space::account::{Membership, MembershipTier, ProfileSummary},
};
use gpui_kit::{
    App, ClipboardItem, Context, Div, EntityId, Pixels, RenderOnce, Subscription, Task, Window,
    assets::IconName,
    component::{Icon, WindowExt},
    div,
    prelude::*,
    rgb,
};
use ui_nsh_widgets::{
    account::{self, Manager, Profile, Role, Action, Prompt, AuthGate},
    tokens::ControlStyle,
};
use nsh_core::prelude::{Memo, View};
use host::{surface, Scene};
use ui_core::{
    accounts::AccountChanges,
    services::application,
    snapshot::{LoadMode, SnapshotRead},
};
use ui_kit::ui::{self, DialogSize, Palette};
use login::LoginIntent;

pub const GUEST_MODE: &str = account::GUEST;
const PROFILE_REFRESH_INTERVAL: Duration = Duration::from_secs(60);

pub struct SavedAccounts {
    pub accounts: Vec<Account>,
    assignments: [Identity; Purpose::ALL.len()],
}

impl SavedAccounts {
    pub fn read(store: &dyn Accounts) -> Result<Self, String> {
        let [main, history, recommendations, playback] = Purpose::ALL;
        Ok(Self {
            accounts: store.accounts()?,
            assignments: [
                store.selected(main)?,
                store.selected(history)?,
                store.selected(recommendations)?,
                store.selected(playback)?,
            ],
        })
    }

    pub fn selected(&self, purpose: Purpose) -> Identity {
        self.assignments[purpose.index()]
    }

    pub fn selected_account(&self, purpose: Purpose) -> Option<&Account> {
        let Identity::Saved(uid) = self.selected(purpose) else {
            return None;
        };
        self.accounts.iter().find(|account| account.mid == uid)
    }

    pub fn assignments(&self) -> impl Iterator<Item = (Purpose, Identity)> + '_ {
        Purpose::ALL
            .into_iter()
            .map(|purpose| (purpose, self.selected(purpose)))
    }

    pub fn history_sync_hint(&self) -> Option<String> {
        let history = self.selected(Purpose::History);
        match history {
            Identity::Guest => Some("游客模式下暂停同步".into()),
            _ if history == self.selected(Purpose::Main) => None,
            Identity::Saved(_) => Some(format!("同步至 {}", self.label(history))),
        }
    }

    fn scenario_summary(&self) -> String {
        let main = self.selected(Purpose::Main);
        if main == Identity::Guest {
            return "尚未设置主账号".into();
        }
        let mut overrides = self.assignments().filter(|(_, id)| *id != main);
        let Some((purpose, id)) = overrides.next() else {
            return "全部跟随主账号".into();
        };
        let count = 1 + overrides.count();
        if count > 1 {
            return format!("{count} 个场景未跟随主账号");
        }
        let label = match purpose {
            Purpose::Playback => "取流",
            _ => purpose.label(),
        };
        match id {
            Identity::Guest => format!("{label}使用{GUEST_MODE}"),
            Identity::Saved(_) => format!("{label}使用 {}", self.label(id)),
        }
    }

    pub fn label(&self, identity: Identity) -> String {
        match identity {
            Identity::Guest => GUEST_MODE.into(),
            Identity::Saved(uid) => self
                .accounts
                .iter()
                .find(|account| account.mid == uid)
                .map_or_else(|| format!("UID {uid}"), |account| account.name.clone()),
        }
    }
}

pub fn membership_status(summary: Option<&ProfileSummary>) -> Membership {
    summary.map_or(Membership::Unknown, |profile| profile.membership.at(chrono::Utc::now()))
}

pub fn membership_label(summary: Option<&ProfileSummary>) -> Option<String> {
    let Membership::Active { tier, expires_at } = membership_status(summary) else {
        return None;
    };
    let label = match tier {
        MembershipTier::Monthly => "月度大会员",
        MembershipTier::Annual => "年度大会员",
        MembershipTier::Other => "大会员",
    };
    Some(membership_with_expiry(label, expires_at))
}

fn membership_with_expiry(label: &str, expires_at: Option<chrono::DateTime<chrono::Utc>>) -> String {
    match expires_at {
        Some(date) => {
            format!("{label}（{} 到期）", date.with_timezone(&chrono::Local).format("%Y-%m-%d"))
        }
        None => label.to_owned(),
    }
}

fn account_status(summary: Option<&ProfileSummary>) -> String {
    let mut parts = Vec::with_capacity(2);
    if let Some(level) = summary.and_then(|profile| profile.level) {
        parts.push(format!("Lv.{level}"));
    }
    if let Membership::Active { expires_at, .. } = membership_status(summary) {
        parts.push(membership_with_expiry("大会员", expires_at));
    }
    parts.join(" · ")
}

pub fn avatar(url: Option<&String>, diameter: Pixels, palette: Palette) -> Div {
    div()
        .size(diameter)
        .flex_none()
        .rounded_full()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .bg(palette.selection_fill())
        .text_color(rgb(palette.selection_ink()))
        .child(match url {
            Some(url) => ui::avatar(Some(url)).into_any_element(),
            None => Icon::new(IconName::User).size(diameter * 0.56).into_any_element(),
        })
}

fn log_summary_error(uid: NonZeroU64, error: &RequestError) {
    let reason = error.diagnostic();
    eprintln!("无法读取已保存账号的资料（UID {uid}）：{reason}");
}

pub fn composer_account(account: Option<&Account>) -> String {
    account.map_or_else(
        || "当前账号 · 未登录".into(),
        |account| format!("当前账号 · {}（UID {}）", account.name, account.mid),
    )
}

type Resume = Box<dyn FnOnce(&mut Window, &mut App)>;

pub fn offer_login<T: 'static>(
    target: LoginTarget,
    window: &mut Window,
    cx: &mut Context<T>,
    resume: impl FnOnce(&mut T, &mut Window, &mut Context<T>) + 'static,
) {
    let weak = cx.weak_entity();

    confirm(
        "需要重新登录哔哩哔哩",
        Prompt::SignIn,
        window,
        cx,
        move |window, cx| {
            let _ = weak.update(cx, |_, cx| login_and_resume(target, window, cx, resume));
        },
    );
}

impl Scene for Prompt {
    type Event = bool;
    fn body(&self, ctx: Memo<ControlStyle>, send: impl Fn(bool) + Copy + 'static) -> View {
        account::prompt(ctx, self.clone(), send)
    }
}

fn confirm(
    title: &'static str,
    prompt: Prompt,
    window: &mut Window,
    cx: &mut App,
    accept: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    let accept = std::rc::Rc::new(std::cell::RefCell::new(Some(accept)));
    window.open_dialog(cx, move |dialog, window, _| {
        let accept = accept.clone();
        ui::dialog(dialog, window, DialogSize::Small)
            .title(title)
            .close_button(false)
            .overlay_closable(false)
            .on_ok(|_, _, _| false)
            .child(surface("account-confirm", prompt.clone(), move |confirmed, window, cx| {
                let Some(accept) = accept.take() else {
                    return;
                };
                window.close_dialog(cx);
                if confirmed {
                    accept(window, cx);
                }
            }))
    });
}

pub fn login_and_resume<T: 'static>(
    target: LoginTarget,
    window: &mut Window,
    cx: &mut Context<T>,
    resume: impl FnOnce(&mut T, &mut Window, &mut Context<T>) + 'static,
) {
    let view = cx.weak_entity();
    login::open(
        LoginIntent::ForPurpose(
            target,
            Some(Box::new(move |window, cx| {
                let _ = view.update(cx, |view, cx| resume(view, window, cx));
            })),
        ),
        window,
        cx,
    );
}

type LoginAction = Box<dyn Fn(&mut Window, &mut App) -> Result<(), String>>;

#[derive(IntoElement)]
pub struct LoginButton {
    id: &'static str,
    owner: EntityId,
    secondary: bool,
    login: LoginAction,
}

impl LoginButton {
    pub fn secondary(mut self) -> Self {
        self.secondary = true;
        self
    }
}

impl RenderOnce for LoginButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let error = window.use_keyed_state((self.id, self.owner), cx, |_, _| None::<String>);
        let model = AuthGate {
            secondary: self.secondary,
            error: error.read(cx).clone(),
        };
        div()
            .w(gpui::px(if model.error.is_some() { 300. } else { 96. }))
            .max_w_full()
            .child(surface(("account-auth", error.entity_id()), model, move |(), window, cx| {
                let result = (self.login)(window, cx);
                error.update(cx, |error, cx| {
                    *error = result.err();
                    cx.notify();
                });
            }))
    }
}

impl Scene for AuthGate {
    type Event = ();
    fn body(&self, ctx: Memo<ControlStyle>, send: impl Fn(()) + Copy + 'static) -> View {
        self.view(ctx, move || send(()))
    }
}

pub fn login_button<T: 'static>(
    id: &'static str,
    purpose: Purpose,
    cx: &Context<T>,
    resume: impl Fn(&mut T, &mut Window, &mut Context<T>) + Clone + 'static,
) -> LoginButton {
    let view = cx.weak_entity();
    LoginButton {
        id,
        owner: cx.entity_id(),
        secondary: false,
        login: Box::new(move |window, cx| {
            let target = LoginTarget::selected(&application(cx), purpose)?;
            let _ = view.update(cx, |_, cx| login_and_resume(target, window, cx, resume.clone()));
            Ok(())
        }),
    }
}

pub fn open_add_account(window: &mut Window, cx: &mut App) {
    login::open(LoginIntent::Add, window, cx);
}

pub fn open_guest_login(purpose: Purpose, window: &mut Window, cx: &mut App) {
    login_for_purpose(LoginTarget::for_account(purpose, None), window, cx);
}

pub fn login_for_purpose(target: LoginTarget, window: &mut Window, cx: &mut App) {
    login::open(LoginIntent::ForPurpose(target, None), window, cx);
}

#[derive(Default)]
struct AccountProfile {
    summary: SnapshotRead<ProfileSummary>,
    requested_at: Option<Instant>,
}

pub struct AccountView {
    saved: Result<SavedAccounts, String>,
    profiles: BTreeMap<NonZeroU64, AccountProfile>,
    profiles_revision: u64,
    scenarios_open: bool,
    palette: Palette,
    row_notice: Option<(NonZeroU64, String, bool)>,
    device_input: String,
    device: Option<Identity>,
    pending: Option<(&'static str, Task<()>)>,
    notice: Option<String>,
    _account_events: Subscription,
}

impl AccountView {
    pub fn new(
        saved: Result<SavedAccounts, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let view = cx.weak_entity();
        ui::after_next_draw(window, move |_, cx| {
            let _ = view.update(cx, Self::refresh_memberships);
        });
        Self {
            saved,
            profiles: BTreeMap::new(),
            profiles_revision: Self::profiles_revision(cx),
            scenarios_open: false,
            palette: Palette::current(window, cx),
            row_notice: None,
            device_input: String::new(),
            device: None,
            pending: None,
            notice: None,
            _account_events: cx.observe_global::<AccountChanges>(Self::refresh),
        }
    }

    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
    }

    pub fn snapshot(&self) -> Result<&SavedAccounts, &str> {
        self.saved.as_ref().map_err(String::as_str)
    }

    pub fn summary(&self, identity: Identity) -> Option<&ProfileSummary> {
        match identity {
            Identity::Guest => None,
            Identity::Saved(uid) => self.profiles.get(&uid)?.summary.ready(),
        }
    }

    pub fn refresh_memberships(&mut self, cx: &mut Context<Self>) {
        self.refresh_profiles(false, cx);
    }

    fn read_saved(cx: &App) -> Result<SavedAccounts, String> {
        Self::with_accounts(cx, SavedAccounts::read)
    }

    fn with_accounts<R>(
        cx: &App,
        run: impl FnOnce(&dyn Accounts) -> Result<R, String>,
    ) -> Result<R, String> {
        run(application(cx).accounts()?.as_ref())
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
        let api = application(cx);
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = cx.background_executor().spawn(async move { run(api) }).await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.pending = None;
                finish(this, result, window, cx);
                cx.notify();
            });
        });
        self.pending = Some((label, task));
        cx.notify();
    }

    fn switch(&mut self, purpose: Purpose, identity: Identity, cx: &mut Context<Self>) {
        let result = application(cx)
            .accounts()
            .and_then(|store| AccountChanges::switch(store.as_ref(), Some(purpose), identity, cx));
        self.notice = result.err();
        cx.notify();
    }

    fn profiles_revision(cx: &App) -> u64 {
        AccountChanges::profile_revision(cx)
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.saved = Self::read_saved(cx);
        let revision = Self::profiles_revision(cx);
        let sessions_changed = self.profiles_revision != revision;
        if sessions_changed {
            self.row_notice = None;
        }
        self.refresh_profiles(sessions_changed, cx);
        self.profiles_revision = revision;
        cx.notify();
    }

    fn refresh_profiles(&mut self, replace: bool, cx: &mut Context<Self>) {
        let Ok(saved) = &self.saved else {
            self.profiles.clear();
            return;
        };
        self.profiles
            .retain(|uid, _| saved.accounts.iter().any(|account| account.mid == *uid));
        if self.device.is_some_and(|identity| match identity {
            Identity::Saved(uid) => !self.profiles.contains_key(&uid),
            Identity::Guest => false,
        }) {
            self.device = None;
        }
        let now = Instant::now();
        let api = application(cx);
        let revision = api.snapshots().revision();
        for uid in saved.accounts.iter().map(|account| account.mid) {
            let profile = self.profiles.entry(uid).or_default();
            if !replace
                && profile
                    .requested_at
                    .is_some_and(|at| now.duration_since(at) < PROFILE_REFRESH_INTERVAL)
            {
                continue;
            }
            let mode = if replace {
                profile.summary.cancel();
                LoadMode::Refresh
            } else {
                LoadMode::Open
            };
            let snapshot = snapshots::account_profile(uid);
            let (hydrated, fetch) =
                profile
                    .summary
                    .begin(mode, || snapshot.read(api.snapshots()), |summary| summary);
            if hydrated {
                cx.notify();
            }
            if !fetch {
                continue;
            }
            profile.requested_at = Some(now);
            let api = application(cx);
            let task = cx.spawn(async move |view, cx| {
                let request = api.clone();
                let result = cx
                    .background_executor()
                    .spawn_read(ui_core::network::Priority::Background, async move {
                        request.account_summary(uid)
                    })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    let Some(profile) = view.profiles.get_mut(&uid) else {
                        return;
                    };
                    let fetched = result.is_ok();
                    match &result {
                        Ok(summary) => {
                            snapshot.write_at(api.snapshots(), revision, summary);
                        }
                        Err(error) => log_summary_error(uid, error),
                    }
                    if profile.summary.finish(result) && fetched {
                        cx.notify();
                    }
                });
            });
            profile.summary.track(task);
        }
    }

    fn check_or_logout(
        &mut self,
        account: Account,
        logout: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let saved = Self::with_accounts(cx, |store| {
            Ok((store.session(account.mid)?, store.buvid(Identity::Saved(account.mid))?))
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
                move |this, result, window, cx| {
                    let message = match result {
                        Ok(true) => {
                            AccountChanges::notify(cx, None);
                            if this.device == Some(Identity::Saved(account.mid)) {
                                this.device = None;
                            }
                            format!("已退出并移除 {}", account.name)
                        }
                        Ok(false) => format!("{} 的之前会话已退出", account.name),
                        Err(error) => {
                            this.row_notice =
                                Some((account.mid, format!("{}：{error}", account.name), true));
                            return;
                        }
                    };
                    this.row_notice = None;
                    window.push_notification(message, cx);
                },
            );
        } else {
            self.request(
                "正在检查登录状态…",
                window,
                cx,
                move |api| api.authentication().recheck_session(&session, buvid.as_ref()).map(drop),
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
        let title = if logout {
            "注销平台会话"
        } else {
            "移除本机信息"
        };
        let prompt = Prompt::Remove {
            uid: account.mid,
            name: account.name.clone(),
            logout,
        };
        let weak = cx.weak_entity();
        confirm(title, prompt, window, cx, move |window, cx| {
            let _ = weak.update(cx, |view, cx| {
                if logout {
                    view.check_or_logout(account.clone(), true, window, cx);
                } else {
                    view.forget(&account, window, cx);
                }
                cx.notify();
            });
        });
    }

    fn forget(&mut self, account: &Account, window: &mut Window, cx: &mut Context<Self>) {
        let result = application(cx)
            .forget_account(account.mid)
            .map_err(|error| format!("{}：{error}", account.name));
        match result {
            Ok(()) => {
                AccountChanges::notify(cx, None);
                if self.device == Some(Identity::Saved(account.mid)) {
                    self.device = None;
                }
                self.notice = None;
                window.push_notification(format!("已在本机移除 {}", account.name), cx);
            }
            Err(error) => self.row_notice = Some((account.mid, error, true)),
        }
    }

    fn edit_device(&mut self, identity: Identity, cx: &mut Context<Self>) {
        match Self::with_accounts(cx, |store| store.buvid(identity)) {
            Ok(value) => {
                self.device = (self.device != Some(identity)).then_some(identity);
                self.device_input = value.as_ref().map_or("", Buvid::as_str).to_owned();
            }
            Err(error) => self.notice = Some(error),
        }
        cx.notify();
    }

    fn save_device(&mut self, identity: Identity, cx: &mut Context<Self>) {
        let input = &self.device_input;
        let result = match input.trim() {
            "" => Self::with_accounts(cx, |store| store.set_buvid(identity, None)),
            value => Buvid::parse(value)
                .ok_or_else(|| "设备标识格式无效".into())
                .and_then(|buvid| {
                    Self::with_accounts(cx, |store| store.set_buvid(identity, Some(&buvid)))
                }),
        };
        self.notice = result.err();
        if self.notice.is_none() {
            self.device = None;
        }
        cx.notify();
    }

    fn random_device(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.request(
            "正在生成设备标识…",
            window,
            cx,
            |api| api.authentication().random_buvid(),
            |this, result, _, _| match result {
                Ok(buvid) => this.device_input = buvid.as_str().to_owned(),
                Err(error) => this.notice = Some(error.to_string()),
            },
        );
    }

    fn model(&self) -> Manager<Purpose> {
        let saved = match self.snapshot() {
            Ok(saved) => saved,
            Err(error) => return Manager { error: Some(error.into()), ..Default::default() },
        };
        let profiles = saved
            .accounts
            .iter()
            .map(|account| {
                let summary = self.summary(Identity::Saved(account.mid));
                Profile {
                    avatar: summary.and_then(|s| s.avatar.clone()),
                    status: account_status(summary),
                    membership: membership_label(summary),
                    notice: self
                        .row_notice
                        .as_ref()
                        .filter(|(id, _, _)| *id == account.mid)
                        .map(|(_, msg, error)| (msg.clone(), *error)),
                    ..Profile::new(account.mid, account.name.clone())
                }
            })
            .collect();
        Manager {
            profiles,
            roles: saved
                .assignments()
                .map(|(key, id)| Role {
                    key,
                    primary: key == Purpose::Main,
                    label: key.label(),
                    description: key.description(),
                    selected: match id {
                        Identity::Guest => None,
                        Identity::Saved(uid) => Some(uid),
                    },
                })
                .collect(),
            summary: saved.scenario_summary(),
            expanded: self.scenarios_open,
            notice: self
                .pending
                .as_ref()
                .map(|(msg, _)| (*msg).into())
                .or_else(|| self.notice.clone()),
            busy: self.pending.is_some(),
            device: self.device.and_then(|id| match id {
                Identity::Saved(uid) => Some((uid, self.device_input.clone())),
                Identity::Guest => None,
            }),
            error: None,
        }
    }
    fn dispatch(&mut self, action: Action<Purpose>, window: &mut Window, cx: &mut Context<Self>) {
        if let Action::Copy(uid) = action {
            cx.write_to_clipboard(ClipboardItem::new_string(uid.to_string()));
            return;
        }
        if self.pending.is_some() {
            return;
        }
        match action {
            Action::Add => open_add_account(window, cx),
            Action::Expand(open) => self.scenarios_open = open,
            Action::Assign(purpose, uid) => self.switch(purpose, identity(uid), cx),
            Action::Device(uid) => self.edit_device(Identity::Saved(uid), cx),
            Action::Save(uid, value) if self.device == Some(Identity::Saved(uid)) => {
                self.device_input = value;
                self.save_device(Identity::Saved(uid), cx);
            }
            Action::Generate(uid) if self.device == Some(Identity::Saved(uid)) => {
                self.random_device(window, cx)
            }
            Action::Refresh(uid) => login::open(LoginIntent::Refresh(uid), window, cx),
            Action::Remove(uid, _) | Action::Check(uid) => {
                let Some(account) = self
                    .snapshot()
                    .ok()
                    .and_then(|s| s.accounts.iter().find(|a| a.mid == uid))
                    .cloned()
                else {
                    return;
                };
                if let Action::Remove(_, logout) = action {
                    self.confirm_remove(account, logout, window, cx);
                } else {
                    self.check_or_logout(account, false, window, cx);
                }
            }
            _ => {}
        }
    }
}

fn identity(uid: account::Identity) -> Identity {
    uid.map_or(Identity::Guest, Identity::Saved)
}

impl Scene for Manager<Purpose> {
    type Event = Action<Purpose>;
    fn body(&self, ctx: Memo<ControlStyle>, send: impl Fn(Self::Event) + Copy + 'static) -> View {
        self.manager(ctx, send)
    }
    fn avatars(&self) -> bool {
        self.profiles.iter().any(|p| p.avatar.is_some())
    }
}
impl Render for AccountView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        div().w_full().child(
            surface(("accounts", cx.entity_id()), self.model(), move |action, window, cx| {
                let _ = weak.update(cx, |view, cx| view.dispatch(action, window, cx));
            })
            .palette(self.palette),
        )
    }
}

#[cfg(test)]
mod tests {
    use app_core::space::account::CoinBalance;

    use ui_core::snapshot::fixtures::Snapshots;

    use super::*;

    #[test]
    fn history_hint_only_names_a_different_account() {
        let mut saved = SavedAccounts {
            accounts: vec![],
            assignments: [Identity::Saved(NonZeroU64::MIN); Purpose::ALL.len()],
        };
        assert_eq!(saved.history_sync_hint(), None);
        saved.assignments[Purpose::History.index()] = Identity::Saved(NonZeroU64::new(2).unwrap());
        assert_eq!(saved.history_sync_hint().as_deref(), Some("同步至 UID 2"));
        saved.assignments[Purpose::History.index()] = Identity::Guest;
        assert_eq!(saved.history_sync_hint().as_deref(), Some("游客模式下暂停同步"));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn embedded_account_surfaces_handle_uid_copy_and_cookie_retry() {
        let mut app = gpui_kit::TestAppContext::build(gpui_kit::TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        long_name_leaves_space_for_the_main_badge_and_details_below(&mut app);
        login::tests::cookie_can_be_corrected_and_resubmitted_after_rejection(&mut app);
    }

    #[cfg(debug_assertions)]
    fn long_name_leaves_space_for_the_main_badge_and_details_below(app: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{px, component::Root};
        let uid = NonZeroU64::new(3747581878340240).unwrap();
        let mut surface_app = None;
        let (_root, cx) = app.add_window_view(|window, cx| {
            let model = Manager {
                profiles: vec![Profile {
                    status: account_status(Some(&summary())),
                    ..Profile::new(uid, "长昵称".repeat(40))
                }],
                roles: vec![Role {
                    key: Purpose::Main,
                    primary: true,
                    label: "主账号",
                    description: "",
                    selected: Some(uid),
                }],
                ..Default::default()
            };
            let host = surface("test", model, |action, _, cx| {
                if let Action::Copy(uid) = action {
                    cx.write_to_clipboard(ClipboardItem::new_string(uid.to_string()));
                }
            })
            .mount(Palette::DARK, window, cx);
            struct Row(host::Mounted<Manager<Purpose>>);
            impl Render for Row {
                fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                    div().w(px(250.)).child(self.0.app.clone())
                }
            }
            let row = cx.new(|_| Row(host));
            surface_app = Some(row.read(cx).0.app.clone());
            Root::new(row, window, cx)
        });
        let surface_app = surface_app.unwrap();
        cx.run_until_parked();
        let layout = |cx: &App| {
            let mut bounds = BTreeMap::new();
            surface_app.read(cx).visit_element_bounds(|key, b| {
                bounds.insert(key.to_owned(), b);
            });
            bounds
        };
        let bounds = cx.update(|_, cx| layout(cx));
        let name = bounds["account-name"];
        let badge = bounds["main-account-badge"];
        let details = bounds["account-details"];
        assert!(name.right() <= badge.left());
        assert!(badge.right() <= px(250.));
        assert!(name.bottom() <= details.top() && badge.bottom() <= details.top());
        let target = bounds[&format!("account-uid-{uid}")];
        assert!(target.right() <= details.right(), "{target:?} exceeds {details:?}");
        cx.simulate_click(target.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
        assert_eq!(copied.as_deref(), Some("3747581878340240"));
        assert_eq!(cx.update(|_, cx| layout(cx))[&format!("account-uid-{uid}")], target);
    }

    #[test]
    fn secondary_line_only_includes_active_membership() {
        let mut profile = summary();
        assert_eq!(account_status(None), "");
        for membership in [Membership::Expired, Membership::Inactive, Membership::Unknown] {
            profile.membership = membership;
            assert_eq!(account_status(Some(&profile)), "Lv.5");
            assert_eq!(membership_label(Some(&profile)), None);
        }
        profile.membership = Membership::Active { tier: MembershipTier::Annual, expires_at: None };
        assert_eq!(account_status(Some(&profile)), "Lv.5 · 大会员");
    }

    #[test]
    fn scenario_summary_only_names_overrides() {
        let mut saved = SavedAccounts {
            accounts: vec![],
            assignments: [Identity::Saved(NonZeroU64::MIN); Purpose::ALL.len()],
        };
        assert_eq!(saved.scenario_summary(), "全部跟随主账号");
        saved.assignments[Purpose::Playback.index()] = Identity::Guest;
        assert_eq!(saved.scenario_summary(), "取流使用游客模式");
        saved.assignments[Purpose::Playback.index()] = Identity::Saved(NonZeroU64::new(2).unwrap());
        assert_eq!(saved.scenario_summary(), "取流使用 UID 2");
        saved.assignments[Purpose::Recommendations.index()] = Identity::Guest;
        assert_eq!(saved.scenario_summary(), "2 个场景未跟随主账号");
        saved.assignments[Purpose::History.index()] = Identity::Guest;
        assert_eq!(saved.scenario_summary(), "3 个场景未跟随主账号");
    }

    fn summary() -> ProfileSummary {
        ProfileSummary {
            membership: Membership::Active {
                tier: MembershipTier::Annual,
                expires_at: chrono::DateTime::from_timestamp(1_900_000_000, 0),
            },
            avatar: Some("https://i0.hdslb.com/avatar.jpg".into()),
            level: Some(5),
            coin_balance: CoinBalance::new(4.5),
            bcoin_balance: None,
        }
    }

    #[test]
    fn cached_summary_hydrates_before_request_and_silent_refresh_preserves_it() {
        let uid = NonZeroU64::MIN;
        let snapshot = snapshots::account_profile(uid);
        for (store, fetch) in [(Snapshots::default(), false), (Snapshots::stale(), true)] {
            snapshot.write(&store, &summary());
            let mut profile = AccountProfile::default();
            assert_eq!(
                profile
                    .summary
                    .begin(LoadMode::Open, || snapshot.read(&store), |summary| summary),
                (true, fetch)
            );
            assert_eq!(profile.summary.ready(), Some(&summary()));
            assert_eq!(
                profile
                    .summary
                    .begin(LoadMode::Refresh, || snapshot.read(&store), |summary| summary),
                (false, true)
            );
            assert!(!profile.summary.track(Task::ready(())));
            assert!(!profile.summary.finish(Ok(summary())));
            assert!(!profile.summary.finish(Err(RequestError::Retryable("offline".into()))));
            assert_eq!(profile.summary.ready(), Some(&summary()));
            assert!(
                snapshots::account_profile(NonZeroU64::new(2).unwrap())
                    .read(&store)
                    .into_value()
                    .is_none()
            );
        }
    }
}
