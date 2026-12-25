use super::*;
use crate::kit::sheet::confirmation_dialog;
use mobile_client::backup::{self, Operation};
use nsh_core::picker::{FilePickRequest, PickedStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Confirm {
    Cache,
    SearchHistory,
    Block(mobile_client::blocks::Scope, std::num::NonZeroU64),
    Reset,
    Bindings,
    Wallpaper,
    Font,
    Upload,
    Restore,
}

#[derive(Clone, Copy)]
pub(super) struct Panel {
    pub(super) address: Signal<String>,
    pub(super) user: Signal<String>,
    password: Stored<String>,
    has_password: Signal<bool>,
    candidate: Stored<Option<(Preferences, Preferences)>>,
}

impl Panel {
    pub(super) fn new() -> Self {
        Self {
            address: signal(String::new()),
            user: signal(String::new()),
            password: stored(String::new()),
            has_password: signal(false),
            candidate: stored(None),
        }
    }

    pub(super) fn clear(self) {
        self.clear_candidate();
        self.address.set(String::new());
        self.user.set(String::new());
        self.set_password("");
    }

    pub(super) fn clear_candidate(self) {
        self.candidate.replace(None);
    }

    fn set_password(self, value: &str) {
        self.password.replace(value.to_owned());
        self.has_password.set(!value.is_empty());
    }

    pub(super) fn summary(self, setting: Setting) -> String {
        let filled = match setting {
            Setting::WebAddress => self.address.with(|s| !s.is_empty()),
            Setting::WebUser => self.user.with(|s| !s.is_empty()),
            Setting::WebPassword => self.has_password.get(),
            _ => false,
        };
        if filled {
            "已填写"
        } else if setting == Setting::WebAddress {
            "未配置"
        } else {
            "可选"
        }
        .into()
    }

    pub(super) fn input(self, setting: Setting, value: &str) -> Result<(), &'static str> {
        match setting {
            Setting::WebAddress => {
                let address = value.trim();
                if !address.is_empty() {
                    backup::server(address, "", "")?;
                }
                if address != self.address.get_untracked() {
                    self.clear();
                    self.address.set(address.into());
                }
            }
            Setting::WebUser => {
                if value.contains(':') || value.chars().any(char::is_control) {
                    return Err("用户名不能包含冒号或控制字符。");
                }
                if value.trim() != self.user.get_untracked() {
                    self.set_password("");
                    self.user.set(value.trim().into());
                }
            }
            Setting::WebPassword => self.set_password(value),
            _ => {}
        }
        Ok(())
    }
}

impl Editor {
    pub(super) fn ask(self, confirm: Confirm) {
        self.yes.set(false);
        self.open_overlay(Overlay::Confirm(confirm));
    }

    pub(super) fn confirm_dialog(self, confirm: Confirm) -> View {
        let (id, title, message, action) = match confirm {
            Confirm::Block(scope, uid) => {
                let group = blocks::kind(scope);
                return confirmation_dialog(
                    self.shell,
                    format!("{}？", group.info(true).1),
                    Some(format!("UID {uid}\n{}", group.description()).into()),
                    "确认添加",
                    true,
                    self.yes,
                    move || !self.busy.get(),
                    move |yes| self.confirm_action(yes),
                )
                .test_id("settings-confirm-block");
            }
            Confirm::SearchHistory => (
                "settings-confirm-search",
                "清空本机搜索记录？",
                "仅清除本机搜索词，保留观看历史和搜索偏好。",
                "清空",
            ),
            Confirm::Cache => (
                "settings-confirm-cache",
                "清理请求与页面缓存？",
                "保留离线下载、账号、观看记录和设置。",
                "清理",
            ),
            Confirm::Wallpaper => (
                "settings-confirm-wallpaper",
                "移除壁纸？",
                "仅移除应用内的副本，原图会保留。",
                "移除",
            ),
            Confirm::Font => (
                "settings-confirm-font",
                "恢复系统字体？",
                "将移除应用内的字体副本，保留文字大小设置。",
                "恢复",
            ),
            Confirm::Bindings => (
                "settings-confirm-keys",
                "恢复默认快捷键？",
                "移除自定义绑定，重新启用已解除的快捷键。",
                "恢复",
            ),
            Confirm::Reset => (
                "settings-confirm-reset",
                "恢复默认设置？",
                "将重置设置并移除应用内的字体和壁纸。保留账号、记录与同步偏好、收藏夹关联和离线下载。",
                "重置",
            ),
            Confirm::Upload => (
                "settings-confirm-upload",
                "上传到 WebDAV？",
                "将覆盖目录中的 giligili-mobile-settings.json。文件包含外观、导航、播放和屏蔽规则，不含账号或历史。",
                "上传",
            ),
            Confirm::Restore => (
                "settings-confirm-restore",
                "应用备份中的设置？",
                "将替换外观、导航、播放和屏蔽规则。保留本机账号、记录与同步偏好、网络配置和下载。",
                "恢复",
            ),
        };
        confirmation_dialog(
            self.shell,
            title,
            Some(message.into()),
            action,
            true,
            self.yes,
            move || !self.busy.get(),
            move |yes| self.confirm_action(yes),
        )
        .test_id(id)
    }

    pub(super) fn confirm_action(self, yes: bool) {
        if self.busy.get_untracked() {
            return;
        }
        let Some(Overlay::Confirm(action)) = self.overlay.get_untracked() else {
            return;
        };
        let candidate = self.backup.candidate.replace(None);
        self.close_overlay();
        if !yes {
            return;
        }
        match action {
            Confirm::Block(scope, uid) => self.confirm_block(scope, uid),
            Confirm::Cache => self.clear_cache(),
            Confirm::SearchHistory => self.clear_search_history(),
            Confirm::Wallpaper | Confirm::Font => {
                let mut next = self.shell.preferences.get_untracked();
                if action == Confirm::Wallpaper {
                    next.visuals.clear_wallpaper();
                    self.focus_item(Setting::Visual(Visual::Wallpaper));
                } else {
                    next.visuals.clear_font();
                    self.focus_item(Setting::Visual(Visual::Font));
                }
                self.persist(next);
            }
            Confirm::Bindings => {
                let mut next = self.shell.preferences.get_untracked();
                next.shortcuts = Default::default();
                self.persist_then(next, move || self.message.set("已恢复默认快捷键".into()));
            }
            Confirm::Reset => {
                let defaults = self.shell.preferences.with_untracked(backup::reset);
                self.persist_then(defaults, move || self.message.set("已重置".into()));
            }
            Confirm::Upload => self.webdav(Operation::Upload),
            Confirm::Restore => {
                if let Some((expected, next)) = candidate
                    && self.shell.preferences.with_untracked(|p| *p == expected)
                {
                    self.persist_then(next, move || self.message.set("已恢复".into()));
                } else {
                    self.message.set("设置已变化，请重新选择备份".into());
                }
            }
        }
    }

    fn prepared(self, expected: Preferences, next: Preferences) {
        self.close_overlay();
        self.backup.candidate.replace(Some((expected, next)));
        self.ask(Confirm::Restore);
    }

    pub(super) fn transfer(self, setting: Setting) {
        if self.backup.address.get_untracked().is_empty() {
            self.edit_text(Setting::WebAddress);
            return;
        }
        match setting {
            Setting::WebCheck => self.webdav(Operation::Check),
            Setting::WebRestore => self.webdav(Operation::Download),
            Setting::WebUpload => self.ask(Confirm::Upload),
            _ => {}
        }
    }

    fn webdav(self, operation: Operation) {
        let server = backup::server(
            &self.backup.address.get_untracked(),
            &self.backup.user.get_untracked(),
            &self.backup.password.get(),
        );
        let server = match server {
            Ok(server) => server,
            Err(message) => return self.message.set(message.into()),
        };
        self.busy.set(true);
        self.message.set(String::new());
        let client = self.shell.client.get();
        let expected = self.shell.preferences.get_untracked();
        self.save.start(async move {
            let result = client.webdav(operation, server, expected.clone()).await;
            self.busy.set(false);
            match result {
                Ok(Some(next)) => self.prepared(expected, next),
                Ok(None) => self.message.set(
                    if matches!(operation, Operation::Check) {
                        "连接成功"
                    } else {
                        "已上传"
                    }
                    .into(),
                ),
                Err(e) => self.settings_error(e),
            }
        });
    }

    pub(super) fn document(self, setting: Setting) {
        self.busy.set(true);
        self.message.set(String::new());
        let expected = self.shell.preferences.get_untracked();
        let client = self.shell.client.get();
        self.save.start(async move {
            if setting == Setting::Export {
                let text = client
                    .read(Priority::Background, move |_| backup::export(&expected))
                    .await;
                match text {
                    Err(e) => self.settings_error(e),
                    Ok(text) => {
                        match host_call_with(
                            "giligili.exportSettings",
                            Value::String(text),
                            HostCallOptions::default().timeout(std::time::Duration::ZERO),
                        )
                        .await
                        {
                            Ok(Value::Bool(true)) => self.message.set("已导出".into()),
                            Ok(Value::Bool(false)) => {}
                            _ => self.message.set("无法写入备份文件，请重试".into()),
                        }
                    }
                }
            } else {
                let request = FilePickRequest::default()
                    .max_size(backup::MAX_BYTES as u64)
                    .filter(FileFilter::new("GiliGili 设置", ["json"]));
                if let Some(file) = pick_files(request).await.pop() {
                    if file.status == PickedStatus::Read {
                        let current = expected.clone();
                        let result = client
                            .read(Priority::Background, move |_| {
                                backup::restore(file.data.bytes(), &current)
                            })
                            .await;
                        match result {
                            Ok(next) => self.prepared(expected, next),
                            Err(error) => self.settings_error(error),
                        }
                    } else {
                        self.message.set("请选择不超过 1 MiB 的设置文件".into());
                    }
                }
            }
            self.busy.set(false);
        });
    }
}
