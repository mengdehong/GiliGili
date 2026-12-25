use super::*;
use crate::{
    kit::sheet::{confirmation_dialog, confirmation_key},
    picker::{Choice, Picker},
};
use app_core::danmaku::{BlockRule, RuleChange};
use mobile_client::comments::{Rule, cloud::CloudRules};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) struct Panel {
    pub(super) open: Signal<bool>,
    picker: Picker,
    source: Stored<Option<Arc<CloudRules>>>,
    actions: Stored<Vec<Action>>,
    confirm: Signal<Option<usize>>,
    yes: Signal<bool>,
}

#[derive(Clone)]
enum Action {
    Copy(Rule),
    Change(RuleChange),
    Unavailable(&'static str),
}

impl Panel {
    pub(super) fn new(shell: Shell) -> Self {
        Self {
            open: signal(false),
            picker: Picker::for_shell(shell).searchable("搜索规则内容或用户标识"),
            source: stored(None),
            actions: stored(Vec::new()),
            confirm: signal(None),
            yes: signal(false),
        }
    }

    pub(super) fn close(self) {
        if !self.open.get_untracked() {
            return;
        }
        self.open.set(false);
        self.confirm.set(None);
        self.source.replace(None);
        self.actions.replace(Vec::new());
        self.picker.set("", Vec::new(), None);
    }

    fn show(self, setting: Setting, prefs: &Preferences, cloud: Arc<CloudRules>) -> bool {
        let mut entries = Vec::new();
        let mut actions = Vec::new();
        let local = prefs.danmaku.rules();
        if setting == Setting::CloudUpload {
            for rule in local {
                let (kind, text) = rule.parts();
                let (hint, action) = if cloud.contains(rule) {
                    ("云端已有", Action::Unavailable("云端已有此规则"))
                } else if let Some(change) = CloudRules::copy_change(rule) {
                    (kind.label(), Action::Change(change))
                } else {
                    ("仅限本机", Action::Unavailable("该规则无法复制到云端"))
                };
                entries.push(Choice::new(text, hint, false));
                actions.push(action);
            }
        } else {
            for (index, entry) in cloud.data.rules.iter().enumerate() {
                let (kind, text) = match &entry.value {
                    BlockRule::Keyword(text) => ("关键词", text.clone()),
                    BlockRule::Regex(text) => ("正则", text.clone()),
                    BlockRule::User(hash) => ("用户", format!("用户标识 {hash}")),
                };
                let (hint, action) = if setting == Setting::CloudRemove {
                    match entry.id {
                        Some(id) => (kind, Action::Change(RuleChange::Remove(id))),
                        None => ("需要刷新", Action::Unavailable("请先刷新云端规则")),
                    }
                } else {
                    match cloud.local_rule(index) {
                        Some(rule) if local.contains(&rule) => {
                            ("本机已有", Action::Unavailable("本机已有此规则"))
                        }
                        Some(rule) => (kind, Action::Copy(rule)),
                        None if cloud.unsupported.contains(&index) => {
                            ("不兼容", Action::Unavailable("该正则表达式不兼容"))
                        }
                        None => ("仅限云端", Action::Unavailable("无法从用户标识还原 UID")),
                    }
                };
                entries.push(Choice::new(text, hint, false));
                actions.push(action);
            }
        }
        if entries.is_empty() {
            return false;
        }
        self.source.replace(Some(cloud));
        self.actions.replace(actions);
        self.picker.set(setting.title(), entries, None);
        self.open.set(true);
        true
    }
}

impl Editor {
    pub(super) fn open_cloud(self, setting: Setting) {
        let prefs = self.shell.preferences.get_untracked();
        let state = self.shell.cloud;
        if !prefs.danmaku.sync_rules() {
            self.message.set("请先开启同步".into());
            self.focus_item(Setting::CloudSync);
            self.highlight.set(Some(Setting::CloudSync));
        } else if state.guest() {
            self.account_open.set(true);
        } else if state.busy() {
            self.message.set(state.summary());
        } else if setting == Setting::CloudRefresh || state.rules.with_untracked(Option::is_none) {
            self.message.set(String::new());
            self.shell.refresh_cloud(true);
        } else if let Some(cloud) = state.rules.get_untracked() {
            self.message.set(String::new());
            if !self.cloud.show(setting, &prefs, cloud) {
                self.message.set(
                    if setting == Setting::CloudUpload {
                        "暂无本机规则"
                    } else {
                        "暂无云端规则"
                    }
                    .into(),
                );
            }
        }
    }

    pub(super) fn cloud_back(self) {
        if self.busy.get_untracked() {
            return;
        }
        if self.cloud.confirm.get_untracked().is_some() {
            self.cloud.confirm.set(None);
        } else {
            self.cloud.close();
        }
    }

    fn choose_cloud(self, index: usize) {
        if self.busy.get_untracked() {
            return;
        }
        let panel = self.cloud;
        let Some(source) = panel.source.get() else {
            return;
        };
        if !self
            .shell
            .cloud
            .rules
            .with_untracked(|r| r.as_ref().is_some_and(|r| Arc::ptr_eq(r, &source)))
        {
            panel.close();
            self.message.set("规则已变化，请重新选择".into());
            return;
        }
        let action = panel.actions.with(|actions| actions.get(index).cloned());
        match action {
            Some(Action::Unavailable(reason)) => {
                panel.close();
                self.message.set(reason.into());
            }
            Some(Action::Change(_)) if panel.confirm.get_untracked() != Some(index) => {
                panel.yes.set(false);
                panel.confirm.set(Some(index));
            }
            Some(Action::Change(change)) => {
                panel.close();
                self.shell.change_cloud(source, change);
            }
            Some(Action::Copy(rule)) => {
                let client = self.shell.client.get();
                let expected = self.shell.preferences.with_untracked(|p| p.danmaku.clone());
                self.busy.set(true);
                panel.close();
                self.save.start(async move {
                    let result = client.edit_comment_rule(expected, None, Some(rule)).await;
                    self.busy.set(false);
                    match result {
                        Ok(prefs) => {
                            self.shell.preferences.set(prefs);
                            self.message.set("已复制到本机".into());
                        }
                        Err(reason) => self.message.set(reason.into()),
                    }
                });
            }
            None => {}
        }
    }

    pub(super) fn cloud_key(self, key: &str) {
        if let Some(index) = self.cloud.confirm.get_untracked() {
            confirmation_key(key, self.cloud.yes, |yes| {
                if yes {
                    self.choose_cloud(index)
                } else {
                    self.cloud_back()
                }
            });
        } else {
            self.cloud
                .picker
                .key(key, || self.cloud_back(), |i| self.choose_cloud(i))
        }
    }

    pub(super) fn cloud_view(self) -> View {
        let panel = self.cloud;
        view().absolute().inset_0().child(dynamic(move || {
            let Some(index) = panel.confirm.get() else {
                return panel
                    .picker
                    .view(move || self.cloud_back(), move |i| self.choose_cloud(i))
                    .test_id("cloud-picker");
            };
            let (title, value, destructive) =
                panel.actions.with(|actions| match actions.get(index) {
                    Some(Action::Change(RuleChange::Remove(_))) => {
                        let rule = panel.picker.choice(index).map(|row| row.label).unwrap_or_default();
                        (
                            "删除这条云端规则？",
                            format!("同一哔哩哔哩账号的其他设备也会失去这条规则。本机副本会保留。\n{rule}"),
                            true,
                        )
                    }
                    Some(Action::Change(
                        RuleChange::AddKeyword(text) | RuleChange::AddRegex(text),
                    )) => (
                        "复制到哔哩哔哩主账号？",
                        format!("将上传这条规则，供同一账号的设备使用。\n{text}"),
                        false,
                    ),
                    _ => ("规则已变化", "请返回后重新选择。".into(), false),
                });
            confirmation_dialog(
                self.shell,
                title,
                Some(value.into()),
                if destructive { "删除" } else { "复制" },
                destructive,
                panel.yes,
                move || !self.shell.cloud.busy(),
                move |yes| {
                    if yes {
                        self.choose_cloud(index)
                    } else {
                        self.cloud_back()
                    }
                },
            )
            .test_id("cloud-confirm")
        }))
    }
}
