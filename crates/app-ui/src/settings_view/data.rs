use std::{fmt::Display, future::Future, path::PathBuf};

use app_core::backup::{BackupInput, FontChange, Format, PreparedImport, WebDavPrefs};
use gpui_kit::{
    Anchor, App, ClipboardItem, Context, Div, ElementId, Entity, Focusable, Global,
    PathPromptOptions, Subscription, Window,
    base::input::{InputEvent, InputState, TextareaState},
    component::{
        Disableable, Sizable, WindowExt,
        button::{Button, ButtonVariant, ButtonVariants},
        input::Textarea,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::*,
};

use crate::{
    CurrentSettings, InterfaceFonts, MainView, account_view::AccountChanges, local_data,
    preferences::Settings,
};

use crate::ui::settings::{action_footer, form_grid, form_status};

use super::{choices, input_field, settings_input};

const WEBDAV_FIELDS: [(&str, &str); 4] = [
    ("服务器地址", "webdav-address"),
    ("账号", "webdav-username"),
    ("密码", "webdav-password"),
    ("备份目录", "webdav-directory"),
];

struct DataWork;

impl Global for DataWork {}

#[derive(Clone, Copy)]
pub(crate) struct DataRestored {
    pub(crate) settings: bool,
    pub(crate) accounts: bool,
}

impl Global for DataRestored {}

pub(crate) struct DataSettings {
    webdav: [Entity<InputState>; WEBDAV_FIELDS.len()],
    manual: Option<(Format, Entity<TextareaState>)>,
    notice: Option<String>,
    _webdav_events: [Subscription; WEBDAV_FIELDS.len()],
}

impl DataSettings {
    pub(crate) fn new(
        prefs: &WebDavPrefs,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) -> Self {
        let webdav = [
            settings_input(&prefs.address, "https://…", false, window, cx),
            settings_input(&prefs.username, "", false, window, cx),
            settings_input(&prefs.password, "", true, window, cx),
            settings_input(&prefs.directory, "/", false, window, cx),
        ];
        let events = webdav.each_ref().map(|input| {
            cx.subscribe(input, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
        });
        Self {
            webdav,
            manual: None,
            notice: None,
            _webdav_events: events,
        }
    }

    pub(crate) fn busy(cx: &App) -> bool {
        cx.has_global::<DataWork>()
    }

    pub(super) fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub(super) fn editing_json(&self, format: Format) -> bool {
        self.manual
            .as_ref()
            .is_some_and(|(target, _)| *target == format)
    }

    fn webdav_draft(&self, cx: &App) -> WebDavPrefs {
        let [address, username, password, directory] = self
            .webdav
            .each_ref()
            .map(|input| input.read(cx).value().to_string());
        WebDavPrefs {
            address: address.trim().to_owned(),
            username,
            password,
            directory: directory.trim().to_owned(),
        }
    }

    pub(crate) fn sync(
        &self,
        prefs: &WebDavPrefs,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) {
        let values = [
            &prefs.address,
            &prefs.username,
            &prefs.password,
            &prefs.directory,
        ];
        for (field, value) in self.webdav.iter().zip(values) {
            field.update(cx, |field, cx| field.set_value(value.clone(), window, cx));
        }
    }
}

type BackupAction = fn(&mut MainView, Format, &mut Window, &mut Context<MainView>);

impl MainView {
    pub(super) fn json_backup_controls(
        &self,
        format: Format,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let manual = self
            .data_settings
            .manual
            .as_ref()
            .filter(|(target, _)| *target == format);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(choices([
                self.json_backup_menu(
                    "export-json",
                    "导出",
                    format,
                    &[
                        ("复制 JSON", Self::copy_backup),
                        ("导出到 JSON 文件…", Self::save_backup),
                    ],
                    cx,
                ),
                self.json_backup_menu(
                    "import-json",
                    "导入",
                    format,
                    &[
                        ("从剪贴板导入", Self::paste_backup),
                        ("从 JSON 文件导入…", Self::open_backup),
                        ("手动输入 JSON", Self::edit_backup_text),
                    ],
                    cx,
                ),
            ]))
            .children(manual.map(|(_, input)| {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Textarea::new(input).accessibility_id("backup-import-json"))
                    .child(choices([
                        self.data_button("dismiss-json", "取消", cx, |view, _, cx| {
                            view.data_settings.manual = None;
                            cx.notify();
                        })
                        .secondary()
                        .outline(),
                        self.data_button(
                            "parse-json",
                            "导入 JSON",
                            cx,
                            move |view, window, cx| {
                                let text = view
                                    .data_settings
                                    .manual
                                    .as_ref()
                                    .map(|(_, input)| input.read(cx).value().to_string());
                                view.read_backup_text(format, text, window, cx);
                            },
                        )
                        .secondary()
                        .outline(),
                    ]))
            }))
    }

    fn json_backup_menu(
        &self,
        id: &'static str,
        label: &'static str,
        format: Format,
        actions: &'static [(&'static str, BackupAction)],
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let view = cx.weak_entity();
        Button::new(id)
            .secondary()
            .outline()
            .small()
            .label(label)
            .dropdown_caret(true)
            .disabled(DataSettings::busy(cx))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                actions.iter().fold(menu, |menu, &(label, action)| {
                    let view = view.clone();
                    menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        if !DataSettings::busy(cx) {
                            let _ = view.update(cx, |view, cx| action(view, format, window, cx));
                        }
                    }))
                })
            })
    }

    fn paste_backup(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        self.read_backup_text(format, text, window, cx);
    }

    fn edit_backup_text(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        if !self.data_settings.editing_json(format) {
            let input = cx.new(|cx| TextareaState::new(window, cx).rows(5));
            self.data_settings.manual = Some((format, input));
        }
        if let Some((_, input)) = &self.data_settings.manual {
            let focus = input.read(cx).focus_handle(cx);
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        cx.notify();
    }

    pub(super) fn archive_controls(&self, cx: &Context<Self>) -> Div {
        choices([
            self.data_button("save-data-archive", "导出 ZIP", cx, |view, window, cx| {
                view.save_backup(Format::Archive, window, cx);
            })
            .secondary()
            .outline(),
            self.data_button(
                "open-data-archive",
                "从 ZIP 恢复",
                cx,
                |view, window, cx| {
                    view.open_backup(Format::Archive, window, cx);
                },
            )
            .secondary()
            .outline(),
        ])
    }

    pub(super) fn webdav_controls(&self, row_width: f32, cx: &Context<Self>) -> Div {
        let prefs = &self.settings.webdav;
        let unconfigured = prefs.address.is_empty();
        let changed = self.data_settings.webdav_draft(cx) != *prefs;
        let save_label = if changed {
            "保存并检查连接"
        } else {
            "检查连接"
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                form_grid(row_width).children(
                    WEBDAV_FIELDS
                        .iter()
                        .zip(&self.data_settings.webdav)
                        .map(|(&(label, id), input)| input_field(label, id, input, cx).w_full()),
                ),
            )
            .child(action_footer(
                Some(form_status(
                    changed,
                    None,
                    if unconfigured {
                        "未配置"
                    } else {
                        "已保存"
                    },
                    cx,
                )),
                choices([self
                    .data_button("check-webdav", save_label, cx, Self::save_webdav)
                    .secondary()
                    .outline()
                    .disabled(!changed && unconfigured || DataSettings::busy(cx))]),
            ))
            .child(choices([
                self.data_button("put-webdav", "备份至 WebDAV", cx, |view, window, cx| {
                    let prefs = view.settings.webdav.clone();
                    let settings = cx.global::<CurrentSettings>().0.clone();
                    let application = crate::application(cx);
                    let local = local_data(cx);
                    let worker = cx.background_executor().clone();
                    view.data_task(
                        window,
                        cx,
                        async move {
                            worker
                                .spawn(async move {
                                    application.upload_settings_backup(
                                        local.as_ref(),
                                        &prefs,
                                        &settings,
                                    )?;
                                    Ok(Some(()))
                                })
                                .await
                        },
                        |_, (), window, cx| window.push_notification("已备份至 WebDAV。", cx),
                    );
                })
                .secondary()
                .outline()
                .disabled(unconfigured || DataSettings::busy(cx)),
                self.data_button("get-webdav", "从 WebDAV 恢复", cx, |view, window, cx| {
                    let prefs = view.settings.webdav.clone();
                    let worker = cx.background_executor().clone();
                    let application = crate::application(cx);
                    let local = local_data(cx);
                    view.data_task(
                        window,
                        cx,
                        async move {
                            worker
                                .spawn(async move {
                                    application
                                        .prepare_webdav_restore(local.as_ref(), &prefs)
                                        .map(Some)
                                })
                                .await
                        },
                        Self::confirm_import,
                    );
                })
                .secondary()
                .outline()
                .disabled(unconfigured || DataSettings::busy(cx)),
            ]))
    }

    pub(super) fn reset_controls(&self, cx: &Context<Self>) -> Div {
        choices([
            self.data_button(
                "reset-exported-settings",
                "重置可导出的设置",
                cx,
                |view, window, cx| {
                    view.confirm_import(local_data(cx).prepare_settings_reset(), window, cx);
                },
            )
            .danger()
            .outline(),
            self.data_button(
                "reset-all-data",
                "重置全部应用数据",
                cx,
                Self::confirm_reset,
            )
            .danger()
            .outline(),
        ])
    }

    pub(super) fn data_button(
        &self,
        id: impl Into<ElementId>,
        label: &'static str,
        cx: &Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        Button::new(id)
            .small()
            .label(label)
            .disabled(DataSettings::busy(cx))
            .on_click(cx.listener(move |view, _, window, cx| {
                if !DataSettings::busy(cx) {
                    run(view, window, cx);
                }
            }))
    }

    fn data_task<T: 'static>(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        task: impl Future<Output = Result<Option<T>, String>> + 'static,
        finish: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if DataSettings::busy(cx) {
            return;
        }
        cx.set_global(DataWork);
        self.data_settings.notice = None;
        cx.refresh_windows();
        let handle = window.window_handle();
        cx.spawn(async move |view, cx| {
            let result = task.await;
            cx.update(|cx| {
                cx.remove_global::<DataWork>();
                if let Err(error) = &result {
                    local_data(cx).record_error("应用数据操作失败", error);
                }
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        match result {
                            Ok(Some(value)) => finish(view, value, window, cx),
                            Ok(None) => {}
                            Err(error) => view.data_settings.notice = Some(error),
                        }
                        cx.notify();
                    });
                });
                cx.refresh_windows();
            });
        })
        .detach();
    }

    fn run_data(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        run: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) {
        let worker = cx.background_executor().clone();
        self.data_task(
            window,
            cx,
            async move { worker.spawn(async move { run().map(Some) }).await },
            |view, message, _, _| view.data_settings.notice = Some(message),
        );
    }

    fn save_webdav(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prefs = self.data_settings.webdav_draft(cx);
        self.edit_settings(window, cx, |settings| settings.webdav = prefs.clone());
        if self.settings_error.is_none() {
            if prefs.address.is_empty() {
                self.data_settings.notice = Some("已停用 WebDAV。".into());
                return;
            }
            let application = crate::application(cx);
            self.run_data(window, cx, move || {
                application
                    .check_webdav(&prefs)
                    .map_err(|error| format!("已保存设置。{error}"))?;
                Ok("已保存设置，WebDAV 连接成功。".into())
            });
        }
    }

    fn copy_backup(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        let settings = cx.global::<CurrentSettings>().0.clone();
        let local = local_data(cx);
        let worker = cx.background_executor().clone();
        self.data_task(
            window,
            cx,
            async move {
                worker
                    .spawn(async move {
                        let data = local.encode_backup(format, &settings)?;
                        let text = String::from_utf8(data).map_err(|error| error.to_string())?;
                        Ok(Some(text))
                    })
                    .await
            },
            |_, text, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                window.push_notification("已复制 JSON 到剪贴板。", cx);
            },
        );
    }

    fn save_backup(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        let directory = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let prompt = cx.prompt_for_new_path(&directory, Some(format.filename()));
        let settings = cx.global::<CurrentSettings>().0.clone();
        let local = local_data(cx);
        let worker = cx.background_executor().clone();
        self.data_task(
            window,
            cx,
            async move {
                let Some(path) = selected(prompt.await)? else {
                    return Ok(None);
                };
                worker
                    .spawn(async move {
                        local.write_backup(format, &path, &settings)?;
                        Ok(Some(path))
                    })
                    .await
            },
            |_, path, window, cx| {
                window.push_notification(format!("备份已导出到 {}", path.display()), cx);
            },
        );
    }

    fn open_backup(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(file_picker("选择备份文件"));
        let local = local_data(cx);
        let worker = cx.background_executor().clone();
        self.data_task(
            window,
            cx,
            async move {
                let Some(path) = first_path(selected(prompt.await)?) else {
                    return Ok(None);
                };
                worker
                    .spawn(async move {
                        local
                            .prepare_backup(format, BackupInput::File(&path))
                            .map(Some)
                    })
                    .await
            },
            Self::confirm_import,
        );
    }

    fn read_backup_text(
        &mut self,
        format: Format,
        text: Option<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let local = local_data(cx);
        let worker = cx.background_executor().clone();
        self.data_task(
            window,
            cx,
            async move {
                let text = text
                    .filter(|text| !text.trim().is_empty())
                    .ok_or_else(|| "没有可导入的 JSON 文本。".to_owned())?;
                worker
                    .spawn(async move {
                        local
                            .prepare_backup(format, BackupInput::Bytes(text.as_bytes()))
                            .map(Some)
                    })
                    .await
            },
            Self::confirm_import,
        );
    }

    fn confirm_import(
        &mut self,
        import: Box<dyn PreparedImport<Settings>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if DataSettings::busy(cx) {
            return;
        }
        let message = import.confirmation();
        let prompt = confirmation(window, cx, "确认覆盖本地数据", message, "覆盖");
        self.data_task(
            window,
            cx,
            async move { Ok((prompt.recv().await == Ok(true)).then_some(import)) },
            Self::apply_import,
        );
    }

    fn apply_import(
        &mut self,
        import: Box<dyn PreparedImport<Settings>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.set_global(DataWork);
        self.data_settings.notice = Some("正在恢复应用数据…".into());
        self.data_settings.manual = None;
        cx.refresh_windows();
        let handle = window.window_handle();
        let settings = cx.global::<CurrentSettings>().0.clone();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { import.apply(&settings) })
                .await;
            cx.update(|cx| {
                cx.remove_global::<DataWork>();
                let (message, settings_changed, accounts_changed) = match result {
                    Ok(report) => {
                        let mut message = report.message();
                        if report.has_failures() {
                            local_data(cx).record_error("恢复应用数据失败", &message);
                        }
                        let settings_changed = report.settings.is_some();
                        if let Some(settings) = report.settings {
                            Self::publish_settings(settings, cx);
                            message.push_str("\n重启后应用全部设置。");
                        }
                        if let Some(change) = report.font_change {
                            InterfaceFonts::apply_change(change, cx);
                        }
                        (message, settings_changed, report.accounts_changed)
                    }
                    Err(error) => {
                        local_data(cx).record_error("恢复应用数据失败", &error);
                        (error, false, false)
                    }
                };
                cx.set_global(DataRestored {
                    settings: settings_changed,
                    accounts: accounts_changed,
                });
                let _ = handle.update(cx, |_, _, cx| {
                    let _ = view.update(cx, |view, cx| {
                        view.data_settings.notice = Some(message);
                        cx.notify();
                    });
                });
                if accounts_changed {
                    AccountChanges::notify(cx, None);
                }
                cx.refresh_windows();
            });
        })
        .detach();
    }

    pub(super) fn open_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(file_picker("选择字体文件"));
        let local = local_data(cx);
        let worker = cx.background_executor().clone();
        self.change_font(window, cx, async move {
            let Some(path) = first_path(selected(prompt.await)?) else {
                return Ok(None);
            };
            worker
                .spawn(async move {
                    local
                        .install_font(&path)
                        .map(|file| Some(FontChange::Installed(file)))
                })
                .await
        });
    }

    pub(super) fn remove_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let local = local_data(cx);
        let worker = cx.background_executor().clone();
        self.change_font(window, cx, async move {
            worker
                .spawn(async move { local.remove_font().map(|()| Some(FontChange::Removed)) })
                .await
        });
    }

    fn change_font(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        task: impl Future<Output = Result<Option<FontChange>, String>> + 'static,
    ) {
        let app = cx.to_async();
        self.data_task(
            window,
            cx,
            async move {
                if let Some(change) = task.await? {
                    app.update(|cx| InterfaceFonts::apply_change(change, cx));
                }
                Ok(None::<()>)
            },
            |_, _, _, _| {},
        );
    }

    fn confirm_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = confirmation(
            window,
            cx,
            "重置全部应用数据",
            "重启后将清除本机设置、登录信息、历史记录、黑名单、字体、日志及已下载的离线内容。"
                .into(),
            "重置并重启",
        );
        self.data_task(
            window,
            cx,
            async move { Ok((prompt.recv().await == Ok(true)).then_some(())) },
            |view, (), _, cx| match local_data(cx).schedule_reset() {
                Ok(()) => cx.restart(),
                Err(error) => {
                    local_data(cx).record_error("无法安排重置", &error.kind().to_string());
                    view.data_settings.notice = Some(format!("无法安排重置。{error}"));
                }
            },
        );
    }
}

fn confirmation(
    window: &mut Window,
    cx: &mut App,
    title: &'static str,
    detail: String,
    action: &'static str,
) -> async_channel::Receiver<bool> {
    let (answer, receiver) = async_channel::bounded(1);
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let confirmed = answer.clone();
        let dismissed = answer.clone();
        dialog
            .confirm()
            .centered()
            .title(title)
            .description(detail.clone())
            .ok_text(action)
            .ok_variant(ButtonVariant::Danger)
            .cancel_text("取消")
            .on_ok(move |_, _, _| {
                let _ = confirmed.try_send(true);
                true
            })
            .on_close(move |_, _, _| {
                let _ = dismissed.try_send(false);
            })
    });
    receiver
}

fn file_picker(title: &'static str) -> PathPromptOptions {
    PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(title.into()),
    }
}

fn first_path(paths: Option<Vec<PathBuf>>) -> Option<PathBuf> {
    paths.and_then(|paths| paths.into_iter().next())
}

fn selected<T, E: Display, C>(
    result: Result<Result<Option<T>, E>, C>,
) -> Result<Option<T>, String> {
    match result {
        Ok(Ok(selection)) => Ok(selection),
        Ok(Err(error)) => Err(format!("无法打开文件对话框。{error}")),
        Err(_) => Ok(None),
    }
}
