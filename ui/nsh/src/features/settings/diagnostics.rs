use super::*;
use crate::{
    kit::{
        controls::{ButtonVariant, button},
        sheet::{SheetConfig, adaptive_sheet},
    },
    policy::DeviceKind,
};
use ui_model::format::format_bytes;

#[derive(Clone, Copy)]
pub(super) struct Panel {
    size: Signal<Option<Result<u64, ()>>>,
    content: Signal<Option<Result<String, ()>>>,
    query: Task,
    viewer: Task,
}

impl Panel {
    pub(super) fn new() -> Self {
        Self {
            size: signal(None),
            content: signal(None),
            query: Task::new(),
            viewer: Task::new(),
        }
    }

    pub(super) fn size_summary(self) -> String {
        match self.size.get() {
            None => "正在读取".into(),
            Some(Err(())) => "读取失败".into(),
            Some(Ok(bytes)) => format_bytes(bytes),
        }
    }

    pub(super) fn clear_state(self) {
        self.query.cancel();
        self.viewer.cancel();
        self.size.set(Some(Ok(0)));
        self.content.set(Some(Ok(String::new())));
    }

    pub(super) fn reset_viewer(self) {
        self.viewer.cancel();
    }

    pub(super) fn enter(self, shell: Shell, page: Category) {
        self.query.cancel();
        if page == Category::Detail(Detail::Diagnostics) && shell.caps.error_log {
            self.size.set(None);
            let client = shell.client.get();
            shell.load(
                self.query,
                Priority::Interactive,
                move |_| client.diagnostics().error_log_size(),
                move |result| {
                    self.size.set(Some(result.map_err(|_| ())));
                },
            );
        }
    }
}

impl Editor {
    fn environment(self) -> [(&'static str, String); 7] {
        let ctx = self.shell.ui_ctx.get();
        let (major, minor) = os_version();
        let system = match (ctx.device, platform_name()) {
            (DeviceKind::AppleTv, _) => format!("tvOS {major}.{minor}"),
            (_, "ios") => format!("iOS {major}.{minor}"),
            (_, "android") if major > 0 => format!("Android API {major}"),
            (_, "android") => "Android".into(),
            (_, platform) => platform.to_owned(),
        };
        let input = match ctx.input {
            InputMode::Touch => "触控",
            InputMode::PointerKeyboard => "键盘与指针",
            InputMode::DpadRemote => "方向键遥控器",
            InputMode::SiriRemote => "Siri Remote",
        };
        let codecs = self.shell.codecs.with(|values| {
            values
                .iter()
                .map(|c| c.label())
                .collect::<Vec<_>>()
                .join(" / ")
        });
        [
            (app_core::APP_NAME, env!("CARGO_PKG_VERSION").into()),
            ("系统", system),
            ("架构", std::env::consts::ARCH.into()),
            (
                "窗口",
                format!(
                    "{:.0} × {:.0} pt",
                    ctx.viewport.width.0, ctx.viewport.height.0
                ),
            ),
            ("文字缩放", format!("{:.0}%", font_scale() * 100.)),
            ("输入方式", input.into()),
            ("候选视频编码", codecs),
        ]
    }

    pub(super) fn diagnostics(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .w_full()
            .items_center()
            .pt(px(tokens::space::MD))
            .child(settings_card(dynamic(move || {
                settings::diagnostics(ctx, self.environment())
            })))
    }

    pub(super) fn open_error_log(self) {
        if !self.shell.caps.error_log || self.busy.get_untracked() {
            return;
        }
        let panel = self.diagnostics;
        panel.content.set(None);
        self.open_overlay(Overlay::ErrorLog);
        let client = self.shell.client.get();
        self.shell.load(
            panel.viewer,
            Priority::Interactive,
            move |_| {
                let diag = client.diagnostics();
                Ok((diag.error_log_size()?, diag.read_error_log()?))
            },
            move |result| match result {
                Ok((bytes, text)) => {
                    panel.size.set(Some(Ok(bytes)));
                    panel.content.set(Some(Ok(text)));
                }
                Err(_) => {
                    panel.content.set(Some(Err(())));
                }
            },
        );
    }

    pub(super) fn clear_error_log(self) {
        if !self.shell.caps.error_log || self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.message.set("清理中…".into());
        let client = self.shell.client.get();
        let diag_client = client.clone();
        let panel = self.diagnostics;
        self.save.start(async move {
            let result = client
                .write(move |_| diag_client.diagnostics().clear_error_log())
                .await;
            self.busy.set(false);
            match result {
                Ok(()) => {
                    panel.size.set(Some(Ok(0)));
                    panel.content.set(Some(Ok(String::new())));
                    self.message.set("已清理运行日志".into());
                }
                Err(_) => self.message.set("清理运行日志失败，请重试".into()),
            }
        });
    }

    pub(super) fn copy_error_log(self) {
        if !self.shell.caps.clipboard {
            return;
        }
        let data = self
            .diagnostics
            .content
            .with_untracked(|entry| match entry {
                Some(Ok(text)) if !text.is_empty() => Some(text.clone()),
                _ => None,
            });
        let Some(data) = data else {
            return;
        };
        self.copy_setting(
            Setting::ErrorLog,
            data,
            "运行日志已复制",
            "已请求复制运行日志",
            "无法复制运行日志",
        );
    }

    pub(super) fn error_log_key(self, key: &str) {
        if key == "back" {
            self.dismiss_overlay();
        }
    }

    pub(super) fn error_log_view(self) -> View {
        let ctx = self.shell.ui_ctx;
        let panel = self.diagnostics;
        let dismiss = move || {
            self.shell.note_touch_input();
            self.dismiss_overlay();
        };
        let has_content = move || {
            panel
                .content
                .with(|entry| matches!(entry, Some(Ok(text)) if !text.is_empty()))
        };
        let has_bytes = move || {
            panel
                .size
                .with(|entry| matches!(entry, Some(Ok(n)) if *n > 0))
        };
        let actions = view()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(tokens::space::SM))
            .px(px(tokens::space::MD))
            .py(px(tokens::space::SM))
            .child(
                text(move || {
                    let size = panel.size_summary();
                    let note = self.message.get();
                    if note.is_empty() {
                        format!("日志占用：{size}")
                    } else {
                        format!("日志占用：{size} · {note}")
                    }
                })
                .min_w_0()
                .flex_shrink(1.)
                .number_of_lines(1)
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                .text_color(tokens::MUTED),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .children(self.shell.caps.clipboard.then(|| {
                        dynamic(move || {
                            let status = self.copied.get().and_then(|(item, status)| {
                                (item == Setting::ErrorLog).then_some(status)
                            });
                            let (glyph, caption, active) = match status {
                                Some(CopyStatus::Copied) => (tokens::icons::DONE, "已复制", true),
                                Some(CopyStatus::Failed) => {
                                    (tokens::icons::COPY, "复制失败", false)
                                }
                                None => (tokens::icons::COPY, "复制日志", false),
                            };
                            button(
                                ctx,
                                Some(glyph),
                                caption,
                                ButtonVariant::Outlined,
                                || false,
                                move || active,
                                move || !self.busy.get() && has_content(),
                                move || {
                                    self.shell.note_touch_input();
                                    self.copy_error_log();
                                },
                            )
                            .h(px(34.))
                            .test_id("settings-copy-error-log")
                        })
                    }))
                    .child(
                        button(
                            ctx,
                            None,
                            "清理运行日志",
                            ButtonVariant::Destructive,
                            || false,
                            || false,
                            move || !self.busy.get() && (has_bytes() || has_content()),
                            move || {
                                self.shell.note_touch_input();
                                self.clear_error_log();
                            },
                        )
                        .h(px(34.))
                        .test_id("settings-sheet-clear-error-log"),
                    ),
            );
        let body = view()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(actions)
            .child(settings_divider())
            .child(
                scroll()
                    .flex_1()
                    .min_h_0()
                    .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
                    .child(
                        view().w_full().p(px(tokens::space::MD)).child(dynamic(
                            move || match panel.content.get() {
                                None => view()
                                    .py(px(tokens::space::LG))
                                    .items_center()
                                    .child(
                                        text("正在读取运行日志…")
                                            .text_size(move || {
                                                px(TypeScale::for_distance(ctx.get().distance).body)
                                            })
                                            .text_color(tokens::MUTED),
                                    )
                                    .into_element(),
                                Some(Err(())) => view()
                                    .py(px(tokens::space::LG))
                                    .items_center()
                                    .child(
                                        text("无法读取运行日志，请稍后重试。")
                                            .text_size(move || {
                                                px(TypeScale::for_distance(ctx.get().distance).body)
                                            })
                                            .text_color(tokens::MUTED),
                                    )
                                    .into_element(),
                                Some(Ok(content)) if content.is_empty() => view()
                                    .test_id("settings-error-log-empty")
                                    .py(px(tokens::space::LG))
                                    .items_center()
                                    .child(
                                        text("暂无运行日志记录")
                                            .text_size(move || {
                                                px(TypeScale::for_distance(ctx.get().distance).body)
                                            })
                                            .text_color(tokens::MUTED),
                                    )
                                    .into_element(),
                                Some(Ok(content)) => view()
                                    .test_id("settings-error-log-content")
                                    .w_full()
                                    .p(px(tokens::space::MD))
                                    .rounded(px(tokens::radius::MD))
                                    .bg(tokens::SURFACE)
                                    .child(
                                        text(content)
                                            .text_size(move || {
                                                px(TypeScale::for_distance(ctx.get().distance).meta)
                                            })
                                            .text_color(tokens::INK),
                                    )
                                    .into_element(),
                            },
                        )),
                    ),
            );
        adaptive_sheet(
            ctx,
            SheetConfig::new("settings-error-log-sheet", "运行日志"),
            dismiss,
            body,
        )
    }

    pub(super) fn copy_info(self) {
        if !self.shell.caps.clipboard {
            return;
        }
        let data = self
            .environment()
            .map(|(key, value)| format!("{key}  {value}"))
            .join("\n");
        self.copy_setting(
            Setting::CopyInfo,
            data,
            "诊断信息已复制",
            "已请求复制诊断信息",
            "无法复制诊断信息",
        );
    }
}
