use super::*;
use crate::features::account::Entry as AccountEntry;
use crate::kit::{
    controls::{RowNote, control_row, switch_indicator, switch_state},
    sheet::{confirmation_dialog, confirmation_key},
};
use crate::picker::{Choice, Picker};
use app_core::{
    accounts::{Account, Identity, Purpose},
    space::account::{Membership, PrivacySetting, ProfileSummary},
};
use mobile_client::{
    account::{self, AccountSnapshot, notifications},
    creator::Section as SpaceSection,
    history,
    library::Folder,
};
use std::{collections::HashMap, num::NonZeroU64};
use ui_model::messages::{badge::BadgeSource, inbox_summary, keyword_summary};

#[derive(Clone, Default)]
struct AccountMeta {
    level: Option<ui_nsh_widgets::space::Level>,
    avatar: Option<String>,
    subtitle: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AccountAction {
    SetMain,
    Profile,
    Security,
    CopyUid,
    CheckSession,
    RefreshSession,
    ForgetLocal,
    LogoutCloud,
}

#[derive(Clone, Copy)]
pub(super) struct Panel {
    picker: Picker,
    profile: Signal<Option<Result<AccountSnapshot, RequestError>>>,
    choices: Signal<Vec<Folder>>,
    folders: Task,
    loading: Signal<bool>,
    summaries: Signal<HashMap<NonZeroU64, AccountMeta>>,
    summaries_task: Task,
    scenarios_open: Signal<bool>,
    action_picker: Picker,
    action_account: Signal<Option<Account>>,
    action_items: Stored<Vec<AccountAction>>,
    purpose_picker: Picker,
    purpose_target: Signal<Option<Purpose>>,
    purpose_options: Stored<Vec<Identity>>,
    remove_confirm: Signal<Option<(Account, bool)>>,
    remove_yes: Signal<bool>,
    session_status: Signal<HashMap<NonZeroU64, (String, bool)>>,
    session_task: Task,
    cloud_history: Signal<Option<Result<(NonZeroU64, bool), RequestError>>>,
    cloud_history_task: Task,
    cloud_history_busy: Signal<bool>,
    cloud_privacy: Signal<Option<Result<String, ()>>>,
    cloud_privacy_task: Task,
    cloud_inbox: Signal<Option<Result<String, ()>>>,
    cloud_inbox_task: Task,
    cloud_keywords: Signal<Option<Result<String, ()>>>,
    cloud_keywords_task: Task,
}

impl Panel {
    pub(super) fn new(shell: Shell) -> Self {
        Self {
            picker: Picker::for_shell(shell).searchable("搜索收藏夹"),
            profile: signal_with(None, SignalEquals::Never),
            choices: signal_with(vec![], SignalEquals::Never),
            folders: Task::new(),
            loading: signal(false),
            summaries: signal_with(HashMap::new(), SignalEquals::Never),
            summaries_task: Task::new(),
            scenarios_open: signal(false),
            action_picker: Picker::for_shell(shell),
            action_account: signal_with(None, SignalEquals::Never),
            action_items: stored(Vec::new()),
            purpose_picker: Picker::for_shell(shell),
            purpose_target: signal(None),
            purpose_options: stored(Vec::new()),
            remove_confirm: signal_with(None, SignalEquals::Never),
            remove_yes: signal(false),
            session_status: signal_with(HashMap::new(), SignalEquals::Never),
            session_task: Task::new(),
            cloud_history: signal_with(None, SignalEquals::Never),
            cloud_history_task: Task::new(),
            cloud_history_busy: signal(false),
            cloud_privacy: signal_with(None, SignalEquals::Never),
            cloud_privacy_task: Task::new(),
            cloud_inbox: signal_with(None, SignalEquals::Never),
            cloud_inbox_task: Task::new(),
            cloud_keywords: signal_with(None, SignalEquals::Never),
            cloud_keywords_task: Task::new(),
        }
    }

    pub(super) fn main(self) -> Option<NonZeroU64> {
        self.selected_uid(Purpose::Main)
    }

    pub(super) fn selected_uid(self, purpose: Purpose) -> Option<NonZeroU64> {
        self.profile.with(|state| {
            let profile = state.as_ref()?.as_ref().ok()?;
            match profile.selected[purpose.index()].1 {
                Identity::Saved(id) => Some(id),
                Identity::Guest => None,
            }
        })
    }

    pub(super) fn reset(self) {
        self.folders.cancel();
        self.loading.set(false);
        self.picker.set("", Vec::new(), None);
    }

    pub(super) fn reset_account_overlays(self) {
        self.action_account.set(None);
        self.action_items.replace(Vec::new());
        self.action_picker.set("", Vec::new(), None);
        self.purpose_target.set(None);
        self.purpose_options.replace(Vec::new());
        self.purpose_picker.set("", Vec::new(), None);
        self.remove_confirm.set(None);
        self.remove_yes.set(false);
    }

    fn reset_cloud(self) {
        self.summaries_task.cancel();
        self.session_task.cancel();
        self.cloud_history_task.cancel();
        self.cloud_privacy_task.cancel();
        self.cloud_inbox_task.cancel();
        self.cloud_keywords_task.cancel();
        self.cloud_history_busy.set(false);
        self.cloud_history.set(None);
        self.cloud_privacy.set(None);
        self.cloud_inbox.set(None);
        self.cloud_keywords.set(None);
    }

    pub(super) fn name(self) -> String {
        self.profile.with(|state| match state {
            None => "正在读取".to_owned(),
            Some(Err(_)) => "读取失败".to_owned(),
            Some(Ok(snapshot)) => {
                let main = snapshot.selected[Purpose::Main.index()].1;
                let name = snapshot
                    .accounts
                    .iter()
                    .find(|a| main == Identity::Saved(a.mid))
                    .map_or("游客", |a| a.name.as_str());
                if snapshot.accounts.len() > 1 {
                    format!("{name} · {} 个账号", snapshot.accounts.len())
                } else {
                    name.to_owned()
                }
            }
        })
    }

    pub(super) fn folder(self, p: &Preferences) -> String {
        let Some(main) = self.main() else {
            return "未登录".into();
        };
        let Some(&selected) = p.video.default_folders.get(&main) else {
            return "每次选择".into();
        };
        self.choices.with(|folders| {
            folders
                .iter()
                .find(|f| f.key.account == main && f.key.id == selected)
                .map_or_else(|| "已设置".to_owned(), |f| f.title.clone())
        })
    }
}

fn identity_label(snapshot: &AccountSnapshot, identity: Identity) -> String {
    match identity {
        Identity::Guest => "游客模式".into(),
        Identity::Saved(uid) => snapshot
            .accounts
            .iter()
            .find(|a| a.mid == uid)
            .map_or_else(|| format!("UID {uid}"), |a| a.name.clone()),
    }
}

fn scenario_summary(snapshot: &AccountSnapshot) -> String {
    let main = snapshot.selected[Purpose::Main.index()].1;
    if main == Identity::Guest {
        return "尚未设置主账号".into();
    }
    let mut overrides = snapshot
        .selected
        .iter()
        .copied()
        .filter(|(purpose, id)| *purpose != Purpose::Main && *id != main);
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
        Identity::Guest => format!("{label}使用游客模式"),
        Identity::Saved(_) => format!("{label}使用 {}", identity_label(snapshot, id)),
    }
}

fn history_sync_hint(snapshot: &AccountSnapshot) -> Option<String> {
    let history = snapshot.selected[Purpose::History.index()].1;
    let main = snapshot.selected[Purpose::Main.index()].1;
    match history {
        Identity::Guest => Some("游客模式下暂停同步".into()),
        _ if history == main => None,
        Identity::Saved(_) => Some(format!("同步至 {}", identity_label(snapshot, history))),
    }
}

fn account_subtitle(uid: NonZeroU64, summary: Option<&ProfileSummary>) -> String {
    let mut parts = Vec::with_capacity(2);
    if let Some(summary) = summary
        && let Membership::Active { expires_at, .. } = summary.membership.at(chrono::Utc::now())
    {
        let vip = match expires_at {
            Some(date) => format!(
                "大会员（{} 到期）",
                date.with_timezone(&chrono::Local).format("%Y-%m-%d")
            ),
            None => "大会员".into(),
        };
        parts.push(vip);
    }
    parts.push(format!("UID {uid}"));
    parts.join(" · ")
}

fn privacy_summary(settings: &[PrivacySetting]) -> String {
    if settings.is_empty() {
        return "暂无可编辑项".into();
    }
    let enabled = settings.iter().filter(|s| s.enabled).count();
    format!("已开启 {enabled} / {} 项", settings.len())
}

impl Editor {
    pub(super) fn observe_accounts(self) {
        if !self.shell.secure_storage {
            return;
        }
        let request = Task::new();
        effect(move || {
            let epoch = self.shell.identity_epoch.get();
            self.cloud.reset();
            let dropped_feed = self.feed.drop_platform();
            match self.overlay.get_untracked() {
                Some(
                    Overlay::Cloud
                    | Overlay::Folders
                    | Overlay::AccountAction
                    | Overlay::AccountPurpose
                    | Overlay::AccountRemove,
                ) => self.close_overlay(),
                Some(Overlay::Feed) if dropped_feed => self.close_overlay(),
                Some(Overlay::Text(Setting::AddBlock(blocks::Kind::Platform))) => {
                    self.close_overlay();
                }
                Some(
                    Overlay::Picker(_)
                    | Overlay::Navigation
                    | Overlay::Confirm(_)
                    | Overlay::Messages(_)
                    | Overlay::Shortcuts
                    | Overlay::Account(_)
                    | Overlay::Text(_)
                    | Overlay::Search
                    | Overlay::Rules
                    | Overlay::Feed
                    | Overlay::ErrorLog,
                )
                | None => {}
            }
            self.accounts.profile.set(None);
            self.accounts.choices.set(vec![]);
            self.accounts.reset();
            self.accounts.reset_cloud();
            self.accounts.session_status.set(HashMap::new());
            self.shell.load(
                request,
                Priority::Interactive,
                |app| {
                    mobile_client::account::snapshot(app)
                        .map_err(|_| RequestError::Retryable("无法读取账号".into()))
                },
                move |result| {
                    if self.shell.identity_epoch.get_untracked() == epoch {
                        if let Ok(snapshot) = &result {
                            let mids: Vec<NonZeroU64> =
                                snapshot.accounts.iter().map(|a| a.mid).collect();
                            self.accounts.summaries.update(|map| {
                                map.retain(|uid, _| mids.contains(uid));
                            });
                            if self.shell.policy_untracked().is_tablet() {
                                self.load_account_summaries(epoch, mids);
                            }
                        }
                        self.accounts.profile.set(Some(result));
                    }
                },
            );
        });
        effect(move || {
            let epoch = self.shell.identity_epoch.get();
            let on_accounts = self.category.get() == Category::Accounts;
            let tablet = self.shell.ui_ctx.get().is_tablet();
            let loaded_profile = self
                .accounts
                .profile
                .with(|state| matches!(state, Some(Ok(_))));
            if !tablet || !on_accounts || !loaded_profile {
                return;
            }
            untracked(|| self.load_tablet_cloud_summaries(epoch));
        });
    }

    fn load_account_summaries(self, epoch: u64, mids: Vec<NonZeroU64>) {
        if mids.is_empty() {
            return;
        }
        self.shell.load(
            self.accounts.summaries_task,
            Priority::Background,
            move |app| {
                let mut loaded = HashMap::with_capacity(mids.len());
                for mid in mids {
                    if let Ok(summary) = app.account_summary(mid) {
                        loaded.insert(
                            mid,
                            AccountMeta {
                                level: summary.level.and_then(crate::kit::user_level),
                                subtitle: account_subtitle(mid, Some(&summary)),
                                avatar: summary.avatar,
                            },
                        );
                    }
                }
                Ok(loaded)
            },
            move |result| {
                if self.shell.identity_epoch.get_untracked() == epoch
                    && let Ok(loaded) = result
                {
                    self.accounts.summaries.update(|map| map.extend(loaded));
                }
            },
        );
    }

    fn load_tablet_cloud_summaries(self, epoch: u64) {
        self.load_cloud_history(epoch);
        let Some(main_uid) = self.accounts.main() else {
            return;
        };
        self.shell.load(
            self.accounts.cloud_privacy_task,
            Priority::Background,
            move |app| {
                let settings = app.own_space_client(main_uid)?.privacy()?;
                Ok(privacy_summary(&settings))
            },
            move |result| {
                if self.shell.identity_epoch.get_untracked() == epoch {
                    self.accounts
                        .cloud_privacy
                        .set(Some(result.map_err(|_| ())));
                }
            },
        );
        self.shell.load(
            self.accounts.cloud_inbox_task,
            Priority::Background,
            |app| {
                let snapshot = notifications::read(app, notifications::Section::Inbox)?;
                Ok(match &snapshot.options {
                    notifications::Options::Inbox(items) if !items.is_empty() => {
                        inbox_summary(items)
                    }
                    _ => "查看设置".into(),
                })
            },
            move |result| {
                if self.shell.identity_epoch.get_untracked() == epoch {
                    self.accounts.cloud_inbox.set(Some(result.map_err(|_| ())));
                }
            },
        );
        self.shell.load(
            self.accounts.cloud_keywords_task,
            Priority::Background,
            |app| {
                let snapshot = notifications::read(app, notifications::Section::Keywords)?;
                Ok(snapshot
                    .keywords()
                    .map_or_else(|| "未设置".into(), |w| keyword_summary(w.words.len())))
            },
            move |result| {
                if self.shell.identity_epoch.get_untracked() == epoch {
                    self.accounts
                        .cloud_keywords
                        .set(Some(result.map_err(|_| ())));
                }
            },
        );
    }

    fn load_cloud_history(self, epoch: u64) {
        if self.accounts.selected_uid(Purpose::History).is_none() {
            self.accounts.cloud_history.set(None);
            return;
        }
        self.shell.load(
            self.accounts.cloud_history_task,
            Priority::Background,
            history::cloud_paused,
            move |result| {
                if self.shell.identity_epoch.get_untracked() == epoch {
                    self.accounts.cloud_history.set(Some(result));
                }
            },
        );
    }

    fn toggle_cloud_history_pause(self, uid: NonZeroU64, paused: bool) {
        if self.accounts.cloud_history_busy.get_untracked() || self.busy.get_untracked() {
            return;
        }
        self.accounts.cloud_history_busy.set(true);
        self.message.set(String::new());
        let client = self.shell.client.get();
        let epoch = self.shell.identity_epoch.get_untracked();
        spawn_in(self.save.owner, async move {
            let result = client
                .write(move |app| history::set_cloud_paused(app, uid, paused))
                .await;
            if self.shell.identity_epoch.get_untracked() != epoch {
                return;
            }
            self.accounts.cloud_history_busy.set(false);
            match result {
                Ok(next) => {
                    self.accounts.cloud_history.set(Some(Ok((uid, next))));
                    self.message.set("已保存".into());
                }
                Err(error) => {
                    self.message
                        .set(format!("无法更改 B 站观看记录状态。{}", describe(&error)));
                }
            }
        });
    }

    fn can_authorize_device(self) -> bool {
        !self.shell.tv && (self.shell.qr_scan || self.shell.clipboard)
    }

    fn open_account_actions(self, account: Account) {
        let is_main = self.accounts.main() == Some(account.mid);
        let mut actions = Vec::new();
        let mut choices = Vec::new();
        if !is_main {
            actions.push(AccountAction::SetMain);
            choices.push(Choice::new(
                "设为主账号",
                "设为默认主账号，并同步跟随主账号的场景",
                false,
            ));
        }
        if self.rail.has_browser() {
            actions.push(AccountAction::Profile);
            choices.push(Choice::new(
                "账号资料",
                "编辑昵称、简介、性别与出生日期",
                false,
            ));
            actions.push(AccountAction::Security);
            choices.push(Choice::new(
                "登录与安全",
                "查看已登录设备与近期登录记录",
                false,
            ));
        }
        if self.shell.clipboard {
            actions.push(AccountAction::CopyUid);
            choices.push(
                Choice::new("复制 UID", format!("UID {}", account.mid), false)
                    .icon(tokens::icons::COPY),
            );
        }
        actions.push(AccountAction::CheckSession);
        choices.push(Choice::new(
            "检查登录状态",
            "验证当前登录会话是否有效",
            false,
        ));
        actions.push(AccountAction::RefreshSession);
        choices.push(Choice::new("刷新会话", "重新登录以更新该账号凭据", false));
        actions.push(AccountAction::ForgetLocal);
        choices.push(Choice::new(
            "仅移除本机信息",
            "删除本机登录信息，不注销 B 站会话",
            false,
        ));
        actions.push(AccountAction::LogoutCloud);
        choices.push(Choice::new(
            "注销平台会话",
            "注销 B 站会话并删除本机登录信息",
            false,
        ));

        let title = format!("{}（UID {}）", account.name, account.mid);
        self.close_overlay();
        self.accounts.action_account.set(Some(account));
        self.accounts.action_items.replace(actions);
        self.accounts.action_picker.set(title, choices, None);
        self.open_overlay(Overlay::AccountAction);
    }

    fn choose_account_action(self, index: usize) {
        let Some(account) = self.accounts.action_account.get_untracked() else {
            return self.close_overlay();
        };
        let Some(action) = self
            .accounts
            .action_items
            .with(|items| items.get(index).copied())
        else {
            return;
        };
        self.close_overlay();
        match action {
            AccountAction::SetMain => {
                self.switch_account_purpose(Purpose::Main, Identity::Saved(account.mid));
            }
            AccountAction::Profile => {
                self.rail.open_space(account.mid, SpaceSection::Profile);
            }
            AccountAction::Security => {
                self.rail.open_space(account.mid, SpaceSection::Security);
            }
            AccountAction::CopyUid => {
                let answer = set_clipboard_text(account.mid.to_string());
                self.copy_task.start(async move {
                    self.message.set(
                        match answer.await {
                            ClipboardWrite::Written => "已复制 UID",
                            ClipboardWrite::Requested => "已请求复制 UID",
                            ClipboardWrite::Failed => "复制 UID 失败",
                        }
                        .into(),
                    );
                });
            }
            AccountAction::CheckSession => self.check_account_session(account.mid),
            AccountAction::RefreshSession => {
                self.open_overlay(Overlay::Account(AccountEntry::RefreshLogin(account.mid)));
            }
            AccountAction::ForgetLocal => {
                self.accounts.remove_yes.set(false);
                self.accounts.remove_confirm.set(Some((account, false)));
                self.open_overlay(Overlay::AccountRemove);
            }
            AccountAction::LogoutCloud => {
                self.accounts.remove_yes.set(false);
                self.accounts.remove_confirm.set(Some((account, true)));
                self.open_overlay(Overlay::AccountRemove);
            }
        }
    }

    fn switch_account_purpose(self, purpose: Purpose, identity: Identity) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.message.set("正在保存账号选择…".into());
        let client = self.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| {
                        account::select(app, Some(purpose), identity)
                            .map(|_| ())
                            .map_err(|e| RequestError::Unavailable(e.to_string()))
                    })
                    .await;
                if let Some(epoch) = self.shell.identity_epoch.try_get() {
                    self.shell.identity_epoch.try_set(epoch.wrapping_add(1));
                }
                if self.busy.try_set(false) {
                    self.message.set(match result {
                        Ok(()) => "账号选择已保存".into(),
                        Err(e) => format_settings_error(e),
                    });
                }
            });
        });
    }

    fn check_account_session(self, mid: NonZeroU64) {
        self.accounts.session_status.update(|map| {
            map.insert(mid, ("正在检查登录状态…".into(), false));
        });
        let epoch = self.shell.identity_epoch.get_untracked();
        self.shell.load(
            self.accounts.session_task,
            Priority::Interactive,
            move |app| {
                account::recheck_session(app, mid)
                    .map_err(|e| RequestError::Unavailable(e.to_string()))
            },
            move |result| {
                if self.shell.identity_epoch.get_untracked() != epoch {
                    return;
                }
                let status = match result {
                    Ok(_) => ("登录仍然有效".into(), false),
                    Err(e) => (format_settings_error(e), true),
                };
                self.accounts.session_status.update(|map| {
                    map.insert(mid, status);
                });
            },
        );
    }

    fn confirm_remove_account(self, confirmed: bool) {
        let Some((account, logout_cloud)) = self.accounts.remove_confirm.get_untracked() else {
            return self.close_overlay();
        };
        self.close_overlay();
        if !confirmed || self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.message.set(
            if logout_cloud {
                "正在注销平台会话…"
            } else {
                "正在移除本机信息…"
            }
            .into(),
        );
        let mid = account.mid;
        let name = account.name.clone();
        let client = self.shell.client.get();
        Owner::detached().run(|| {
            spawn(async move {
                let result = if logout_cloud {
                    client
                        .write(move |app| account::logout_cloud(app, mid))
                        .await
                } else {
                    client
                        .write(move |app| {
                            account::forget_local(app, mid)
                                .map(|()| true)
                                .map_err(|e| RequestError::Unavailable(e.to_string()))
                        })
                        .await
                };
                if let Some(epoch) = self.shell.identity_epoch.try_get() {
                    self.shell.identity_epoch.try_set(epoch.wrapping_add(1));
                }
                if self.busy.try_set(false) {
                    match result {
                        Ok(true) => self.message.set(if logout_cloud {
                            format!("已退出并移除 {name}")
                        } else {
                            format!("已在本机移除 {name}")
                        }),
                        Ok(false) => self.message.set(format!("{name} 的之前会话已退出")),
                        Err(e) => self.message.set(format_settings_error(e)),
                    }
                }
            });
        });
    }

    fn open_purpose_picker(self, purpose: Purpose) {
        let Some((options, choices)) = self.accounts.profile.with_untracked(|state| {
            let snapshot = state.as_ref()?.as_ref().ok()?;
            let current = snapshot.selected[purpose.index()].1;
            let mut options = Vec::with_capacity(snapshot.accounts.len() + 1);
            let mut choices = Vec::with_capacity(snapshot.accounts.len() + 1);
            for account in &snapshot.accounts {
                let id = Identity::Saved(account.mid);
                options.push(id);
                choices.push(Choice::new(
                    &account.name,
                    format!("UID {}", account.mid),
                    current == id,
                ));
            }
            options.push(Identity::Guest);
            choices.push(Choice::new(
                "游客模式",
                "不携带账号凭据",
                current == Identity::Guest,
            ));
            Some((options, choices))
        }) else {
            return;
        };
        self.close_overlay();
        self.accounts.purpose_target.set(Some(purpose));
        self.accounts.purpose_options.replace(options);
        self.accounts
            .purpose_picker
            .set(format!("{}账号", purpose.label()), choices, None);
        self.open_overlay(Overlay::AccountPurpose);
    }

    fn choose_purpose_identity(self, index: usize) {
        let Some(purpose) = self.accounts.purpose_target.get_untracked() else {
            return self.close_overlay();
        };
        let Some(identity) = self
            .accounts
            .purpose_options
            .with(|items| items.get(index).copied())
        else {
            return;
        };
        self.close_overlay();
        self.switch_account_purpose(purpose, identity);
    }

    pub(super) fn account_action_key(self, key: &str) {
        self.accounts.action_picker.key(
            key,
            || self.close_overlay(),
            |i| self.choose_account_action(i),
        );
    }

    pub(super) fn account_action_view(self) -> View {
        self.accounts
            .action_picker
            .view(
                move || self.close_overlay(),
                move |i| self.choose_account_action(i),
            )
            .test_id("settings-account-actions")
    }

    pub(super) fn account_purpose_key(self, key: &str) {
        self.accounts.purpose_picker.key(
            key,
            || self.close_overlay(),
            |i| self.choose_purpose_identity(i),
        );
    }

    pub(super) fn account_purpose_view(self) -> View {
        self.accounts
            .purpose_picker
            .view(
                move || self.close_overlay(),
                move |i| self.choose_purpose_identity(i),
            )
            .test_id("settings-purpose-picker")
    }

    pub(super) fn account_remove_key(self, key: &str) {
        confirmation_key(key, self.accounts.remove_yes, move |yes| {
            self.confirm_remove_account(yes);
        });
    }

    pub(super) fn account_remove_view(self) -> View {
        let (title, body, confirm_label) = self
            .accounts
            .remove_confirm
            .with_untracked(|target| match target {
                Some((account, true)) => (
                    "注销平台会话",
                    format!(
                        "{}（UID {}）。此操作会注销 B 站会话并删除本机信息，使用此账号的场景将切换到游客模式。",
                        account.name, account.mid
                    ),
                    "注销平台会话",
                ),
                Some((account, false)) => (
                    "移除本机信息",
                    format!(
                        "{}（UID {}）。此操作会删除本机登录信息，使用此账号的场景将切换到游客模式。",
                        account.name, account.mid
                    ),
                    "移除本机信息",
                ),
                None => ("移除账号", String::new(), "确认"),
            });
        confirmation_dialog(
            self.shell,
            title,
            Some(body.into()),
            confirm_label,
            true,
            self.accounts.remove_yes,
            move || !self.busy.get(),
            move |yes| self.confirm_remove_account(yes),
        )
        .test_id("settings-account-remove-confirm")
    }

    pub(super) fn tablet_accounts_view(self) -> View {
        view()
            .w_full()
            .items_center()
            .child(self.tablet_accounts_section())
            .child(self.tablet_privacy_section())
            .child(self.tablet_cloud_section())
    }

    fn tablet_accounts_section(self) -> View {
        let ctx = self.shell.ui_ctx;
        let can_authorize = self.can_authorize_device();
        let aside = view()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .child(when(
                move || {
                    can_authorize
                        && self
                            .accounts
                            .profile
                            .with(|state| matches!(state, Some(Ok(s)) if !s.accounts.is_empty()))
                },
                move || {
                    view()
                        .test_id("settings-authorize-device")
                        .role(AccessibilityRole::Button)
                        .label(ui_model::device_login::TITLE)
                        .w(px(tokens::MIN_TOUCH_TARGET))
                        .h(px(32.))
                        .hit_slop(EdgeInsets {
                            top: px(6.),
                            bottom: px(6.),
                            ..EdgeInsets::default()
                        })
                        .rounded(px(tokens::radius::SM))
                        .hover(|v| v.bg(tokens::HOVER))
                        .active(|v| v.bg(tokens::PRESSED))
                        .items_center()
                        .justify_center()
                        .disabled(move || self.busy.get())
                        .on_press(move || {
                            self.shell.note_touch_input();
                            self.open_overlay(Overlay::Account(AccountEntry::Authorize));
                        })
                        .child(icon(SCAN_LINE, 20., || tokens::INK.rgba()))
                },
            ))
            .child(
                view()
                    .test_id("settings-manage-accounts")
                    .role(AccessibilityRole::Button)
                    .label("添加账号")
                    .h(px(30.))
                    .hit_slop(EdgeInsets::all(px(6.)))
                    .px(px(10.))
                    .rounded(px(tokens::radius::SM))
                    .bg(tokens::SELECTION)
                    .hover(|v| v.bg(move || tokens::ACCENT.rgba().opacity(0.22)))
                    .active(|v| v.opacity(0.8))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .disabled(move || self.busy.get())
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.open_overlay(Overlay::Account(AccountEntry::AddLogin));
                    })
                    .child(icon(PLUS, 13., || tokens::ACCENT.rgba()))
                    .child(
                        text("添加账号")
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens::ACCENT)
                            .number_of_lines(1),
                    ),
            );

        let body = view().w_full().flex_col().child(dynamic(move || {
            let pad = settings::row_padding(ctx.get());
            let scale = TypeScale::for_distance(ctx.get().distance);
            let snapshot = self.accounts.profile.with(|state| match state {
                None => None,
                Some(Err(_)) => Some(Err(())),
                Some(Ok(s)) => Some(Ok((s.accounts.clone(), s.selected))),
            });
            match snapshot {
                None => view()
                    .w_full()
                    .min_h(px(52.))
                    .px(px(pad))
                    .justify_center()
                    .child(
                        text("正在读取本机账号…")
                            .text_size(px(scale.meta))
                            .text_color(tokens::MUTED),
                    ),
                Some(Err(())) => view()
                    .w_full()
                    .min_h(px(52.))
                    .px(px(pad))
                    .justify_center()
                    .child(
                        text("无法读取账号")
                            .text_size(px(scale.meta))
                            .text_color(tokens::status::DANGER),
                    ),
                Some(Ok((accounts, _))) if accounts.is_empty() => view()
                    .w_full()
                    .min_h(px(52.))
                    .px(px(pad))
                    .justify_center()
                    .role(AccessibilityRole::Button)
                    .label("添加账号后可分场景指定账号")
                    .hover(|v| v.bg(tokens::HOVER))
                    .active(|v| v.bg(tokens::PRESSED))
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.open_overlay(Overlay::Account(AccountEntry::AddLogin));
                    })
                    .child(
                        text("添加账号后可分场景指定账号")
                            .text_size(px(scale.meta))
                            .text_color(tokens::MUTED),
                    ),
                Some(Ok((accounts, selected))) => {
                    let snapshot = AccountSnapshot { accounts, selected };
                    let main = snapshot.selected[Purpose::Main.index()].1;
                    let scenarios_summary = scenario_summary(&snapshot);
                    let summaries = self.accounts.summaries.get();
                    let statuses = self.accounts.session_status.get();
                    let mut list = view().w_full().flex_col();
                    for account in &snapshot.accounts {
                        let is_main = main == Identity::Saved(account.mid);
                        let meta = summaries.get(&account.mid);
                        let subtitle = meta
                            .map(|m| m.subtitle.clone())
                            .unwrap_or_else(|| account_subtitle(account.mid, None));
                        let level = meta.and_then(|m| m.level);
                        let avatar_url = meta.and_then(|m| m.avatar.as_deref());
                        let status = statuses.get(&account.mid).cloned();
                        let click_account = account.clone();
                        list = list
                            .child(
                                view()
                                    .test_id(&format!("settings-account-row-{}", account.mid))
                                    .w_full()
                                    .min_h(px(64.))
                                    .px(px(pad))
                                    .py(px(10.))
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.))
                                    .role(AccessibilityRole::Button)
                                    .label(match level {
                                        Some(level) => format!(
                                            "{}，{}，{}",
                                            account.name, level.label, subtitle
                                        ),
                                        None => format!("{}，{}", account.name, subtitle),
                                    })
                                    .hover(|v| v.bg(tokens::HOVER))
                                    .active(|v| v.bg(tokens::PRESSED))
                                    .on_press(move || {
                                        self.shell.note_touch_input();
                                        self.open_account_actions(click_account.clone());
                                    })
                                    .child(crate::kit::media::avatar(avatar_url, 38.))
                                    .child(
                                        view()
                                            .flex_1()
                                            .min_w_0()
                                            .gap(px(3.))
                                            .child(
                                                view()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.))
                                                    .min_w_0()
                                                    .child(
                                                        text(account.name.clone())
                                                            .text_size(px(scale.body))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(tokens::INK)
                                                            .number_of_lines(1)
                                                            .flex_shrink(1.)
                                                            .min_w_0(),
                                                    )
                                                    .children(is_main.then(|| {
                                                        view()
                                                            .flex_none()
                                                            .px(px(6.))
                                                            .py(px(2.))
                                                            .rounded(px(tokens::radius::XS))
                                                            .bg(tokens::SELECTION)
                                                            .child(
                                                                text("主账号")
                                                                    .text_size(px(11.))
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(tokens::ACCENT)
                                                                    .number_of_lines(1),
                                                            )
                                                    })),
                                            )
                                            .child(
                                                view()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(6.))
                                                    .child(
                                                        level.map(|level| level.view(scale.meta)),
                                                    )
                                                    .child(
                                                        text(subtitle)
                                                            .text_size(px(scale.meta))
                                                            .text_color(tokens::MUTED)
                                                            .min_w_0()
                                                            .flex_shrink(1.)
                                                            .number_of_lines(1),
                                                    ),
                                            )
                                            .children(status.map(|(msg, is_error)| {
                                                view().mt(px(2.)).flex_row().child(
                                                    view()
                                                        .px(px(6.))
                                                        .py(px(2.))
                                                        .rounded(px(tokens::radius::XS))
                                                        .bg(if is_error {
                                                            tokens::status::DANGER_TINT
                                                        } else {
                                                            tokens::SELECTION
                                                        })
                                                        .child(
                                                            text(msg)
                                                                .text_size(px(11.))
                                                                .text_color(if is_error {
                                                                    tokens::status::DANGER
                                                                } else {
                                                                    tokens::status::SUCCESS
                                                                })
                                                                .number_of_lines(1),
                                                        ),
                                                )
                                            })),
                                    )
                                    .child(icon(MORE_HORIZ, 18., || tokens::MUTED.rgba())),
                            )
                            .child(settings_divider());
                    }

                    let open = self.accounts.scenarios_open.get();
                    list = list.child(
                        view()
                            .test_id("settings-account-scenarios")
                            .w_full()
                            .min_h(px(48.))
                            .px(px(pad))
                            .py(px(6.))
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(10.))
                            .role(AccessibilityRole::Button)
                            .label(format!("分场景指定账号，{scenarios_summary}"))
                            .hover(|v| v.bg(tokens::HOVER))
                            .active(|v| v.bg(tokens::PRESSED))
                            .on_press(move || {
                                self.shell.note_touch_input();
                                self.accounts.scenarios_open.update(|v| *v = !*v);
                            })
                            .child(
                                text("分场景指定账号")
                                    .text_size(px(scale.body))
                                    .text_color(tokens::INK)
                                    .number_of_lines(1),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        text(scenarios_summary)
                                            .text_size(px(scale.label))
                                            .text_color(tokens::MUTED)
                                            .number_of_lines(1),
                                    )
                                    .child(icon(
                                        if open { CHEVRON_UP } else { CHEVRON_DOWN },
                                        16.,
                                        || tokens::META.rgba(),
                                    )),
                            ),
                    );

                    if open {
                        let purposes = [
                            Purpose::History,
                            Purpose::Recommendations,
                            Purpose::Playback,
                        ];
                        list = list.child(settings_divider()).child(
                            view()
                                .w_full()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(12.))
                                .px(px(pad))
                                .py(px(12.))
                                .children(purposes.into_iter().map(|purpose| {
                                    let assigned = identity_label(
                                        &snapshot,
                                        snapshot.selected[purpose.index()].1,
                                    );
                                    view()
                                        .flex_1()
                                        .min_w(px(180.))
                                        .gap(px(6.))
                                        .child(
                                            view()
                                                .gap(px(2.))
                                                .child(
                                                    text(purpose.label())
                                                        .text_size(px(scale.label))
                                                        .text_color(tokens::INK)
                                                        .number_of_lines(1),
                                                )
                                                .child(
                                                    text(purpose.description())
                                                        .text_size(px(scale.meta))
                                                        .text_color(tokens::MUTED)
                                                        .number_of_lines(1),
                                                ),
                                        )
                                        .child(
                                            view()
                                                .test_id(&format!(
                                                    "settings-purpose-{}",
                                                    purpose.index()
                                                ))
                                                .w_full()
                                                .h(px(34.))
                                                .px(px(10.))
                                                .rounded(px(tokens::radius::SM))
                                                .border_1()
                                                .border_color(tokens::hairline_strong)
                                                .bg(tokens::BG)
                                                .hover(|v| v.bg(tokens::HOVER))
                                                .active(|v| v.bg(tokens::PRESSED))
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(6.))
                                                .role(AccessibilityRole::Button)
                                                .label(format!("{}，{}", purpose.label(), assigned))
                                                .on_press(move || {
                                                    self.shell.note_touch_input();
                                                    self.open_purpose_picker(purpose);
                                                })
                                                .child(
                                                    text(assigned)
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_size(px(scale.label))
                                                        .text_color(tokens::INK)
                                                        .number_of_lines(1),
                                                )
                                                .child(icon(CHEVRON_DOWN, 14., || {
                                                    tokens::META.rgba()
                                                })),
                                        )
                                })),
                        );
                    }
                    list
                }
            }
        }));

        settings::section_with_aside(ctx, Some("账号管理"), Some(aside), [body], None, raised)
    }

    fn tablet_privacy_section(self) -> View {
        let ctx = self.shell.ui_ctx;

        let incognito_checked = move || {
            self.shell
                .preferences
                .with(|p| p.history_mode != HistoryMode::Remember)
        };
        let incognito_row = settings::row(
            ctx,
            Setting::Remember.id(),
            self.setting_target(Setting::Remember),
            move || self.highlight.get() == Some(Setting::Remember),
            true,
            switch_row(
                ctx,
                None,
                "启动时开启无痕模式",
                None,
                move || self.focused(FocusArea::Item(Setting::Remember)),
                incognito_checked,
                move || !self.busy.get(),
                move || {
                    self.shell.note_touch_input();
                    self.focus_item(Setting::Remember);
                    let mut prefs = self.shell.preferences.get_untracked();
                    prefs.history_mode = if prefs.history_mode == HistoryMode::Remember {
                        HistoryMode::Disabled
                    } else {
                        HistoryMode::Remember
                    };
                    self.persist(prefs);
                },
            ),
        );

        let watch_sync_checked = move || self.shell.preferences.with(|p| p.watch_sync);
        let watch_sync_trailing = view()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .child(dynamic(move || {
                if !watch_sync_checked() {
                    return None;
                }
                let hint = self.accounts.profile.with(|state| {
                    let snapshot = state.as_ref()?.as_ref().ok()?;
                    history_sync_hint(snapshot)
                })?;
                Some(
                    text(hint)
                        .max_w(px(160.))
                        .number_of_lines(1)
                        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                        .text_color(tokens::MUTED),
                )
            }))
            .child(switch_indicator(ctx, watch_sync_checked));
        let watch_sync_row = settings::row(
            ctx,
            Setting::WatchSync.id(),
            self.setting_target(Setting::WatchSync),
            move || self.highlight.get() == Some(Setting::WatchSync),
            true,
            control_row(
                ctx,
                None,
                Setting::WatchSync.title(),
                self.setting_help(Setting::WatchSync, ctx.get().input).1,
                watch_sync_trailing,
                move || self.focused(FocusArea::Item(Setting::WatchSync)),
                false,
            )
            .role(AccessibilityRole::Switch)
            .accessibility_state(move || {
                switch_state(
                    watch_sync_checked(),
                    self.focused(FocusArea::Item(Setting::WatchSync)),
                    !self.busy.get(),
                )
            })
            .disabled(move || self.busy.get())
            .on_press(move || {
                self.shell.note_touch_input();
                self.focus_item(Setting::WatchSync);
                let mut prefs = self.shell.preferences.get_untracked();
                prefs.watch_sync = !prefs.watch_sync;
                self.persist(prefs);
            }),
        );

        let cloud_pause_row = settings::row(
            ctx,
            "settings-cloud-history-pause",
            element_ref(),
            || false,
            true,
            control_row(
                ctx,
                None,
                "关闭 B 站历史记录",
                RowNote::Help(
                    "settings-cloud-history-pause",
                    "关闭后，B 站将不再保存该账号在所有设备上的新观看记录。",
                ),
                view().child(dynamic(move || {
                    let meta_size = TypeScale::for_distance(ctx.get().distance).meta;
                    let history_account = self.accounts.profile.with(|state| {
                        let snapshot = state.as_ref()?.as_ref().ok()?;
                        let id = snapshot.selected[Purpose::History.index()].1;
                        match id {
                            Identity::Saved(uid) => Some((uid, identity_label(snapshot, id))),
                            Identity::Guest => None,
                        }
                    });
                    let Some((uid, name)) = history_account else {
                        return text("未登录观看记录账号")
                            .text_size(px(meta_size))
                            .text_color(tokens::MUTED)
                            .into_element();
                    };
                    let state = self.accounts.cloud_history.with(|s| match s {
                        None => None,
                        Some(Ok((loaded_uid, paused))) if *loaded_uid == uid => Some(Ok(*paused)),
                        Some(Ok(_)) => None,
                        Some(Err(_)) => Some(Err(())),
                    });
                    let mut row = view().flex_row().items_center().gap(px(10.)).child(
                        text(name)
                            .max_w(px(140.))
                            .number_of_lines(1)
                            .text_size(px(meta_size))
                            .text_color(tokens::MUTED),
                    );
                    row = match state {
                        None => row.child(
                            text("查询中…")
                                .text_size(px(meta_size))
                                .text_color(tokens::MUTED),
                        ),
                        Some(Err(())) => row.child(
                            view()
                                .role(AccessibilityRole::Button)
                                .label("查询失败，重试")
                                .px(px(8.))
                                .py(px(4.))
                                .rounded(px(tokens::radius::SM))
                                .hover(|v| v.bg(tokens::HOVER))
                                .on_press(move || {
                                    self.shell.note_touch_input();
                                    let epoch = self.shell.identity_epoch.get_untracked();
                                    self.load_cloud_history(epoch);
                                })
                                .child(
                                    text("查询失败，重试")
                                        .text_size(px(meta_size))
                                        .text_color(tokens::ACCENT),
                                ),
                        ),
                        Some(Ok(paused)) => {
                            let busy =
                                move || self.accounts.cloud_history_busy.get() || self.busy.get();
                            row.child(
                                view()
                                    .role(AccessibilityRole::Switch)
                                    .label("关闭 B 站历史记录")
                                    .accessibility_state(move || {
                                        switch_state(paused, false, !busy())
                                    })
                                    .hit_slop(EdgeInsets::all(px(8.)))
                                    .disabled(busy)
                                    .opacity(move || if busy() { 0.5_f32 } else { 1. })
                                    .on_press(move || {
                                        self.shell.note_touch_input();
                                        self.toggle_cloud_history_pause(uid, !paused);
                                    })
                                    .child(switch_indicator(ctx, move || paused)),
                            )
                        }
                    };
                    row.into_element()
                })),
                || false,
                false,
            ),
        );

        let stacked_badges = self.row_usable_width() < 560.;
        let badge_pills = view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .when(stacked_badges, |v| v.w_full())
            .children(BadgeSource::ALL.map(|source| {
                let checked = move || self.shell.preferences.with(|p| source.enabled(p.badges));
                view()
                    .test_id(Setting::Badge(source).id())
                    .role(AccessibilityRole::Switch)
                    .label(source.label())
                    .accessibility_state(move || switch_state(checked(), false, !self.busy.get()))
                    .h(px(28.))
                    .hit_slop(EdgeInsets {
                        top: px(8.),
                        bottom: px(8.),
                        left: px(2.),
                        right: px(2.),
                    })
                    .px(px(10.))
                    .rounded(px(tokens::radius::SM))
                    .border_1()
                    .border_color(move || {
                        if checked() {
                            tokens::transparent()
                        } else {
                            tokens::hairline_strong()
                        }
                    })
                    .bg(move || {
                        if checked() {
                            tokens::SELECTION.rgba()
                        } else {
                            tokens::transparent()
                        }
                    })
                    .hover(|v| v.bg(tokens::HOVER))
                    .active(|v| v.opacity(0.8))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .disabled(move || self.busy.get())
                    .on_press(move || {
                        self.shell.note_touch_input();
                        let mut prefs = self.shell.preferences.get_untracked();
                        let flag = source.flag(&mut prefs.badges);
                        *flag = !*flag;
                        self.persist(prefs);
                    })
                    .child(
                        text(source.short_label())
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || {
                                if checked() {
                                    tokens::ACCENT.rgba()
                                } else {
                                    tokens::MUTED.rgba()
                                }
                            })
                            .number_of_lines(1),
                    )
                    .child(when(checked, move || {
                        icon(DONE, 12., || tokens::ACCENT.rgba())
                    }))
            }));

        let badges_row = settings::row(
            ctx,
            Setting::More(Detail::Badges).id(),
            self.setting_target(Setting::More(Detail::Badges)),
            move || self.highlight.get() == Some(Setting::More(Detail::Badges)),
            false,
            control_row(
                ctx,
                None,
                "未读红点标记",
                None,
                badge_pills,
                move || self.focused(FocusArea::Item(Setting::More(Detail::Badges))),
                stacked_badges,
            ),
        );

        settings::section(
            ctx,
            Some("隐私与消息入口"),
            [incognito_row, watch_sync_row, cloud_pause_row, badges_row],
            None,
            raised,
        )
    }

    fn tablet_cloud_section(self) -> View {
        let ctx = self.shell.ui_ctx;
        let aside = view().child(dynamic(move || {
            let main_name = self.accounts.profile.with(|state| {
                let snapshot = state.as_ref()?.as_ref().ok()?;
                let main = snapshot.selected[Purpose::Main.index()].1;
                (main != Identity::Guest).then(|| identity_label(snapshot, main))
            })?;
            Some(
                text(format!("同步至 {main_name}"))
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                    .text_color(tokens::MUTED)
                    .number_of_lines(1),
            )
        }));

        let cloud_row = |setting: Setting,
                         title: &'static str,
                         value: Box<dyn Fn() -> String>,
                         show_divider: bool| {
            let value = stored(value);
            settings::row(
                ctx,
                setting.id(),
                self.setting_target(setting),
                move || self.highlight.get() == Some(setting),
                show_divider,
                control_row(
                    ctx,
                    None,
                    title,
                    None,
                    value_indicator(ctx, move || value.with(|f| f()), false),
                    move || self.focused(FocusArea::Item(setting)),
                    false,
                )
                .role(AccessibilityRole::Button)
                .accessibility_state(move || {
                    crate::style::selection(self.focused(FocusArea::Item(setting)))
                })
                .label(move || format!("{title}，{}", value.with(|f| f())))
                .disabled(move || self.busy.get())
                .on_press(move || {
                    self.shell.note_touch_input();
                    self.focus_item(setting);
                    self.activate(setting);
                }),
            )
        };

        let privacy_row = cloud_row(
            Setting::Space(SpaceSection::Privacy),
            "个人空间隐私",
            Box::new(move || {
                if self.accounts.main().is_none() {
                    return "登录主账号".into();
                }
                self.accounts.cloud_privacy.with(|state| match state {
                    None => "加载中…".into(),
                    Some(Ok(summary)) => summary.clone(),
                    Some(Err(())) => "读取失败，点击查看".into(),
                })
            }),
            true,
        );

        let inbox_row = cloud_row(
            Setting::More(Detail::Inbox),
            "互动提醒与私信拦截",
            Box::new(move || {
                if self.accounts.main().is_none() {
                    return "登录主账号".into();
                }
                self.accounts.cloud_inbox.with(|state| match state {
                    None => "加载中…".into(),
                    Some(Ok(summary)) => summary.clone(),
                    Some(Err(())) => "加载失败，点击查看".into(),
                })
            }),
            true,
        );

        let keywords_row = cloud_row(
            Setting::More(Detail::Keywords),
            "消息屏蔽词",
            Box::new(move || {
                if self.accounts.main().is_none() {
                    return "登录主账号".into();
                }
                self.accounts.cloud_keywords.with(|state| match state {
                    None => "加载中…".into(),
                    Some(Ok(summary)) => summary.clone(),
                    Some(Err(())) => "加载失败，点击查看".into(),
                })
            }),
            false,
        );

        settings::section_with_aside(
            ctx,
            Some("B 站云端设置"),
            Some(aside),
            [privacy_row, inbox_row, keywords_row],
            None,
            raised,
        )
    }

    pub(super) fn open_folders(self) {
        let panel = self.accounts;
        let Some(main) = panel.main() else {
            self.focus.set(FocusArea::Item(Setting::FavoriteFolder));
            self.open_overlay(Overlay::Account(AccountEntry::Directory));
            return;
        };
        let selected = self
            .shell
            .preferences
            .with_untracked(|p| p.video.default_folders.get(&main).copied());
        self.close_overlay();
        panel.loading.set(true);
        panel.choices.set(vec![]);
        panel.picker.set(
            "默认收藏夹",
            vec![Choice::new("正在读取收藏夹…", "", false)],
            Some(0),
        );
        self.open_overlay(Overlay::Folders);
        self.shell.load(
            panel.folders,
            Priority::Interactive,
            mobile_client::library::folders,
            move |result| {
                if self.overlay.get_untracked() != Some(Overlay::Folders)
                    || panel.main() != Some(main)
                {
                    return;
                }
                panel.loading.set(false);
                let mut entries = vec![Choice::new("每次选择", "", selected.is_none())];
                match result {
                    Ok(folders) if folders.iter().all(|f| f.key.account == main) => {
                        entries.extend(folders.iter().map(|f| {
                            Choice::new(
                                &f.title,
                                format!("{} 个视频", f.count),
                                Some(f.key.id) == selected,
                            )
                        }));
                        panel.choices.set(folders);
                        entries.push(Choice::new("刷新收藏夹", "", false));
                    }
                    _ => entries.push(Choice::new("无法读取收藏夹", "重试", false)),
                }
                panel.picker.set("默认收藏夹", entries, None);
            },
        )
    }

    pub(super) fn close_folders(self) {
        if self.busy.get_untracked() {
            return;
        }
        self.close_overlay();
    }

    fn choose_folder(self, index: usize) {
        let panel = self.accounts;
        if panel.loading.get_untracked() || self.busy.get_untracked() {
            return;
        }
        let Some(main) = panel.main() else {
            return self.close_folders();
        };
        let mut prefs = self.shell.preferences.get_untracked();
        if index == 0 {
            prefs.video.default_folders.remove(&main);
        } else if let Some(key) = panel
            .choices
            .with_untracked(|v| v.get(index - 1).map(|f| f.key))
            .filter(|k| k.account == main)
        {
            prefs.video.default_folders.insert(main, key.id);
        } else {
            return self.open_folders();
        }
        self.persist_then(prefs, move || self.close_folders())
    }

    pub(super) fn folder_key(self, key: &str) {
        self.accounts
            .picker
            .key(key, || self.close_folders(), |i| self.choose_folder(i))
    }

    pub(super) fn folder_view(self) -> View {
        self.accounts
            .picker
            .view(move || self.close_folders(), move |i| self.choose_folder(i))
            .test_id("settings-folders")
    }
}
