use super::*;
use crate::{
    host,
    kit::{
        controls::{ButtonVariant, button},
        sheet::{confirmation_dialog, confirmation_surface},
    },
};
use nsh_client::backup::{self, Operation};
use nsh_core::picker::{FilePickRequest, PickedStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Confirm {
    Cache,
    OfflineFiles,
    SearchHistory,
    Reset,
    ClearAllData,
    Wallpaper,
    Font,
    Upload,
    Restore,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResetChoice {
    Backup,
    Cancel,
    Reset,
}

#[derive(Clone, Copy)]
pub(super) struct Panel {
    pub(super) address: Signal<String>,
    pub(super) user: Signal<String>,
    password: Stored<String>,
    has_password: Signal<bool>,
    candidate: Stored<Option<(Preferences, Preferences)>>,
    reset_choice: Signal<ResetChoice>,
}

impl Panel {
    pub(super) fn new() -> Self {
        Self {
            address: signal(String::new()),
            user: signal(String::new()),
            password: stored(String::new()),
            has_password: signal(false),
            candidate: stored(None),
            reset_choice: signal(ResetChoice::Cancel),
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
    pub(super) fn tv_synced_summary(self) -> View {
        let ctx = self.shell.ui_ctx;
        let rows = move || {
            self.shell.preferences.with(|p| {
                let danmaku_rules = format!("{} 条", p.danmaku.rules().len());
                [
                    ("代理设置", Setting::Proxy.value(p)),
                    ("视频过滤", Detail::Video.summary(p)),
                    ("评论屏蔽", Detail::Comments.summary(p)),
                    ("弹幕屏蔽", danmaku_rules),
                    ("空降助手", Detail::Sponsor.summary(p)),
                ]
            })
        };
        view()
            .w_full()
            .items_center()
            .pt(px(tokens::space::MD))
            .child(settings_card(dynamic(move || {
                settings::diagnostics(ctx, rows())
            })))
            .test_id("tv-webdav-summary")
    }

    pub(super) fn ask(self, confirm: Confirm) {
        self.yes.set(false);
        if confirm == Confirm::Reset && !self.shell.tv {
            self.backup.reset_choice.set(ResetChoice::Cancel);
        }
        self.open_overlay(Overlay::Confirm(confirm));
    }

    fn choose_reset(self, choice: ResetChoice) {
        if self.busy.get_untracked()
            || self.overlay.get_untracked() != Some(Overlay::Confirm(Confirm::Reset))
        {
            return;
        }
        self.confirm_action(choice == ResetChoice::Reset);
        if choice == ResetChoice::Backup {
            self.open_detail(Detail::Backup);
        }
    }

    pub(super) fn reset_key(self, key: &str) {
        use ResetChoice::*;
        let selected = self.backup.reset_choice;
        let current = selected.get_untracked();
        match key {
            "left" | "shiftTab" => selected.set(if current == Reset { Cancel } else { Backup }),
            "right" | "tab" => selected.set(if current == Backup { Cancel } else { Reset }),
            "back" => self.choose_reset(Cancel),
            "ok" => self.choose_reset(current),
            _ => {}
        }
    }

    fn reset_dialog(
        self,
        title: &'static str,
        message: &'static str,
        action: &'static str,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let press = move |choice| {
            self.shell.note_touch_input();
            self.choose_reset(choice);
        };
        let item = |label: &'static str, variant, choice| {
            button(
                ctx,
                None,
                label,
                variant,
                move || self.shell.keys.get() && self.backup.reset_choice.get() == choice,
                || false,
                move || !self.busy.get(),
                move || press(choice),
            )
            .px(px(tokens::space::SM))
            .h(move || px(ControlScale::for_distance(ctx.get().distance).button))
        };
        let actions = view()
            .flex_row()
            .gap(px(tokens::space::SM))
            .child(
                item("先导出备份", ButtonVariant::Ghost, ResetChoice::Backup)
                    .test_id("settings-reset-backup"),
            )
            .child(item("取消", ButtonVariant::Outlined, ResetChoice::Cancel).flex_1())
            .child(item(action, ButtonVariant::Destructive, ResetChoice::Reset).flex_1());
        confirmation_surface(ctx, title, Some(message.into()), actions, move || {
            press(ResetChoice::Cancel)
        })
    }

    pub(super) fn confirm_dialog(self, confirm: Confirm) -> View {
        let (id, title, message, action) = match confirm {
            Confirm::SearchHistory => (
                "settings-confirm-search",
                "清空本机搜索记录？",
                "仅清除本机搜索词，保留观看历史和搜索偏好。",
                "清空",
            ),
            Confirm::Cache => (
                "settings-confirm-cache",
                "清理资源与页面缓存？",
                if self.shell.caps.offline {
                    "保留离线下载、账号、观看记录和设置。"
                } else {
                    "保留账号、观看记录和设置。"
                },
                "清理",
            ),
            Confirm::OfflineFiles => (
                "settings-confirm-offline-files",
                "清理已有离线文件？",
                "将删除本机残留的旧离线视频、音频与索引文件，不影响账号、观看记录和设置。",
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
            Confirm::Reset => (
                "settings-confirm-reset",
                "恢复默认设置？",
                if self.shell.caps.offline {
                    "将重置设置并移除应用内的字体和壁纸。保留账号、记录与同步偏好、收藏夹关联和离线下载。"
                } else {
                    "将重置设置并恢复默认配置。保留账号、记录与同步偏好和收藏夹关联。"
                },
                "重置",
            ),
            Confirm::ClearAllData => (
                "settings-confirm-clear-all-data",
                "清除全部数据？",
                "将删除本机所有账号与凭据、观看历史、搜索记录、偏好设置、壁纸与字体、运行日志、缓存及离线下载，且无法撤销。重启应用后将完全生效。",
                "清除全部数据",
            ),
            Confirm::Upload => (
                "settings-confirm-upload",
                "上传到 WebDAV？",
                "将覆盖目录中的 giligili-mobile-settings.json。文件包含外观、导航、播放、空降助手、过滤和代理设置，不含账号或历史。",
                "上传",
            ),
            Confirm::Restore => (
                "settings-confirm-restore",
                "应用备份中的设置？",
                if self.shell.tv {
                    "将同步播放、过滤规则、空降助手与代理设置；外观保持电视默认深色。保留本机账号和记录偏好。"
                } else {
                    "将替换外观、导航、播放、空降助手、过滤和代理设置。保留本机账号、记录与同步偏好和下载。"
                },
                "恢复",
            ),
        };
        if confirm == Confirm::Reset && !self.shell.tv {
            return self.reset_dialog(title, message, action).test_id(id);
        }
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
            Confirm::Cache => self.clear_cache(),
            Confirm::OfflineFiles => self.clear_residual_offline(),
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
            Confirm::Reset => {
                let defaults = self.shell.preferences.with_untracked(backup::reset);
                self.persist_then(defaults, move || self.message.set("已重置".into()));
            }
            Confirm::ClearAllData => self.clear_all_data(),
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

    fn clear_all_data(self) {
        if !self.shell.caps.clear_app_data || self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.message.set("正在清除全部数据…".into());
        let client = self.shell.client.get();
        let diagnostics = self.diagnostics;
        self.save.start(async move {
            let result = client.clear_all_data().await;
            let host = match &result {
                Ok(()) => Some(host::call(host::CLEAR_APP_DATA, Value::Null).await),
                Err(_) => None,
            };
            self.busy.set(false);
            match result {
                Ok(()) => {
                    self.shell.preferences.set(client.preferences());
                    self.shell
                        .identity_epoch
                        .update(|epoch| *epoch = epoch.wrapping_add(1));
                    diagnostics.clear_state();
                    self.network
                        .enter(self.shell, self.category.get_untracked());
                    let notice = match host {
                        Some(Ok(Value::Bool(false))) => {
                            client
                                .diagnostics()
                                .record_error("系统凭据清理失败", "clearAppData returned false");
                            "已安排清除本地数据，系统凭据清理失败，请重启应用"
                        }
                        _ => "已清除全部数据，重启应用后生效",
                    };
                    self.message.set(notice.into());
                }
                Err(error) => self.settings_error(error),
            }
        });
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
                        match host::call_unbounded(host::EXPORT_SETTINGS, Value::String(text)).await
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
