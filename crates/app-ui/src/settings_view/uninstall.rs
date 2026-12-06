use std::io;

use app_core::backup::UninstallData;
use gpui_kit::{
    App, Div, FocusHandle, Window,
    component::{
        ActiveTheme, Disableable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
    },
    div,
    prelude::*,
    px,
};
use platform::uninstall::{Cleanup, Removal, Target};

use super::{AppUpdate, DataSettings};
use crate::{
    local_data,
    ui::{
        self, DialogSize,
        settings::{CONTROL_RADIUS, control_border, hint},
    },
};

pub(super) const TITLE: &str = "卸载 GiliGili";
pub(super) const BUTTON_LABEL: &str = "卸载应用";

pub(super) fn description(removal: Removal) -> &'static str {
    match removal {
        Removal::Trash => "将应用移至废纸篓，并可选择清理本地缓存与配置数据",
        Removal::Reveal => "在访达中定位应用以手动移除，并可选择清理本地数据",
    }
}

pub(super) fn button(target: Target, cx: &App) -> Button {
    Button::new("uninstall-app")
        .danger()
        .outline()
        .small()
        .label(BUTTON_LABEL)
        .disabled(busy(cx))
        .on_click(move |_, window, cx| {
            if !busy(cx) {
                open(target.clone(), window, cx);
            }
        })
}

fn busy(cx: &App) -> bool {
    DataSettings::busy(cx) || AppUpdate::installing(cx)
}

struct Dialog {
    target: Target,
    cleanup: Cleanup,
    sizes: Option<Sizes>,
    handoff: Handoff,
    cancel: FocusHandle,
}

struct Sizes {
    logs: io::Result<u64>,
    configuration: io::Result<u64>,
}

enum Handoff {
    Ready,
    Starting,
    Failed(String),
}

fn open(target: Target, window: &mut Window, cx: &mut App) {
    let cancel = cx.focus_handle().tab_stop(true);
    let state = cx.new(|_| Dialog {
        target,
        cleanup: Cleanup {
            cache_and_logs: true,
            configuration: false,
        },
        sizes: None,
        handoff: Handoff::Ready,
        cancel: cancel.clone(),
    });
    let loading = state.downgrade();
    let local = local_data(cx);
    let sizes = cx.background_executor().spawn(async move {
        Sizes {
            logs: local.uninstall_data_size(UninstallData::CacheAndLogs),
            configuration: local.uninstall_data_size(UninstallData::Configuration),
        }
    });
    cx.spawn(async move |cx| {
        let sizes = sizes.await;
        let _ = loading.update(cx, |state, cx| {
            state.sizes = Some(sizes);
            cx.notify();
        });
    })
    .detach();

    window.open_dialog(cx, move |dialog, window, cx| {
        let model = state.read(cx);
        let starting = matches!(model.handoff, Handoff::Starting);
        let (intro, action, bundle_action) = match model.target.removal() {
            Removal::Trash => (
                format!("将退出应用并把 {} 移至废纸篓。", model.target.name()),
                "卸载并退出",
                "移至废纸篓",
            ),
            Removal::Reveal => (
                "当前应用位置不可写。将清理所选数据，并在访达中定位应用以手动移除。".to_owned(),
                "退出并在访达中显示",
                "手动移除",
            ),
        };
        let sizes = model.sizes.as_ref();
        let cache = state.downgrade();
        let config = state.downgrade();
        let submit = state.downgrade();
        let options = [
            option(
                Checkbox::new("uninstall-bundle")
                    .label("应用程序本体（必选）")
                    .checked(true)
                    .disabled(true),
                model.target.name(),
                bundle_action.to_owned(),
                cx,
            ),
            option(
                Checkbox::new("uninstall-cache")
                    .label("缓存与运行日志")
                    .checked(model.cleanup.cache_and_logs)
                    .disabled(starting)
                    .on_click(move |checked, _, cx| {
                        let _ = cache.update(cx, |model, cx| {
                            model.cleanup.cache_and_logs = *checked;
                            cx.notify();
                        });
                    }),
                "清理错误日志。图片与网络缓存随退出释放",
                size_label(sizes.map(|sizes| &sizes.logs)),
                cx,
            ),
            option(
                Checkbox::new("uninstall-config")
                    .label("用户配置与登录数据")
                    .checked(model.cleanup.configuration)
                    .disabled(starting)
                    .on_click(move |checked, _, cx| {
                        let _ = config.update(cx, |model, cx| {
                            model.cleanup.configuration = *checked;
                            cx.notify();
                        });
                    }),
                "账号凭证、偏好设置、过滤规则与本地历史",
                size_label(sizes.map(|sizes| &sizes.configuration)),
                cx,
            ),
        ];
        ui::dialog(dialog, window, DialogSize::Uninstall)
            .title(TITLE)
            .close_button(!starting)
            .overlay_closable(false)
            .keyboard(!starting)
            .on_ok(|_, _, _| false)
            .child(div().text_sm().child(intro))
            .child(
                div()
                    .mt_3()
                    .rounded(CONTROL_RADIUS)
                    .border_1()
                    .border_color(control_border(cx))
                    .children(options.into_iter().enumerate().map(|(index, row)| {
                        row.when(index > 0, |row| {
                            row.border_t_1().border_color(control_border(cx))
                        })
                    })),
            )
            .child(
                div()
                    .min_h(px(33.))
                    .pt_2()
                    .when(model.cleanup.configuration, |note| {
                        note.child(hint("清理后无法恢复，可在「数据」页先导出 ZIP 备份。", cx))
                    })
                    .when(busy(cx), |note| {
                        note.child(hint("请等待更新或数据操作完成后再卸载。", cx))
                    })
                    .when_some(
                        match &model.handoff {
                            Handoff::Failed(error) => Some(error),
                            _ => None,
                        },
                        |note, error| {
                            note.child(hint(error.clone(), cx).text_color(cx.theme().danger))
                        },
                    ),
            )
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel-uninstall")
                            .label("取消")
                            .track_focus(&model.cancel)
                            .disabled(starting)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("confirm-uninstall")
                            .danger()
                            .label(if starting { "正在准备" } else { action })
                            .disabled(starting || busy(cx))
                            .on_click(move |_, _, cx| {
                                let _ = submit.update(cx, |model, cx| {
                                    if busy(cx) || matches!(model.handoff, Handoff::Starting) {
                                        return;
                                    }
                                    model.handoff = Handoff::Starting;
                                    cx.notify();
                                    let target = model.target.clone();
                                    let cleanup = model.cleanup;
                                    let launch = cx
                                        .background_executor()
                                        .spawn(async move { target.launch(cleanup) });
                                    cx.spawn(async move |state, cx| match launch.await {
                                        Ok(()) => cx.update(|cx| cx.quit()),
                                        Err(error) => {
                                            let _ = state.update(cx, |model, cx| {
                                                model.handoff = Handoff::Failed(format!(
                                                    "无法启动卸载进程。{error}"
                                                ));
                                                cx.notify();
                                            });
                                        }
                                    })
                                    .detach();
                                });
                            }),
                    ),
            )
    });
    window.defer(cx, move |window, cx| window.focus(&cancel, cx));
}

fn size_label(size: Option<&io::Result<u64>>) -> String {
    match size {
        None => "正在计算".to_owned(),
        Some(Ok(bytes)) => ui::format_bytes(*bytes),
        Some(Err(_)) => "无法读取大小".to_owned(),
    }
}

fn option(
    checkbox: Checkbox,
    detail: impl Into<gpui_kit::SharedString>,
    status: String,
    cx: &App,
) -> Div {
    div()
        .flex()
        .justify_between()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .child(
            div()
                .min_w_0()
                .child(checkbox.small())
                .child(hint(detail, cx).pl(px(24.))),
        )
        .child(
            hint(status, cx)
                .flex_none()
                .font_features(ui::tabular_numbers()),
        )
}
