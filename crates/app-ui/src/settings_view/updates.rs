use app_core::updates::{Check, check_update};
use gpui_kit::{
    AnyElement, App, Context, Global, IntoElement, Task,
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
    },
    prelude::*,
};
use platform::updates::{Handoff, UpdateTarget};

use crate::{MainView, application, local_data, ui::settings::hint};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
pub(crate) enum AppUpdate {
    #[default]
    Idle,
    Checking {
        _task: Task<()>,
    },
    Checked(Check),
    Installing {
        _task: Task<()>,
    },
    Failed(String),
    #[cfg(target_os = "macos")]
    Restart(std::path::PathBuf),
}

impl Global for AppUpdate {}

impl AppUpdate {
    fn busy(&self) -> bool {
        matches!(self, Self::Checking { .. } | Self::Installing { .. })
    }
}

impl MainView {
    pub(super) fn update_description(&self, cx: &Context<Self>) -> AnyElement {
        let version = format!("当前版本 v{VERSION}");
        let state = cx.global::<AppUpdate>();
        let status = match state {
            AppUpdate::Idle => return version.into_any_element(),
            AppUpdate::Checking { .. } => "正在检查更新…".into(),
            AppUpdate::Checked(Check::Unpublished) => "暂无正式发布。".into(),
            AppUpdate::Checked(Check::Current) => "已是最新版本。".into(),
            AppUpdate::Checked(Check::Available(release)) if release.package.is_some() => {
                format!("版本 {} 可用。安装后将重启应用。", release.version)
            }
            AppUpdate::Checked(Check::Available(release)) => {
                let detail = if UpdateTarget::detect().is_some() {
                    "该版本尚未提供适用的安装包。"
                } else if cfg!(target_os = "linux") {
                    "请使用系统包管理器更新，或安装 AppImage。"
                } else {
                    "请使用正式发布的安装包更新。"
                };
                format!("版本 {} 可用。{detail}", release.version)
            }
            AppUpdate::Installing { .. } => "正在下载、校验并安装更新…".into(),
            AppUpdate::Failed(error) => error.clone(),
            #[cfg(target_os = "macos")]
            AppUpdate::Restart(_) => "更新已安装。".into(),
        };
        hint(format!("{version} · {status}"), cx)
            .when(matches!(state, AppUpdate::Failed(_)), |description| {
                description.text_color(cx.theme().danger)
            })
            .into_any_element()
    }

    pub(super) fn update_controls(&self, cx: &Context<Self>) -> Button {
        let state = cx.global::<AppUpdate>();
        let button = Button::new("app-update").small();
        match state {
            AppUpdate::Checked(Check::Available(release)) if release.package.is_some() => button
                .primary()
                .label("下载并安装")
                .on_click(|_, _, cx| install_update(cx)),
            #[cfg(target_os = "macos")]
            AppUpdate::Restart(_) => button
                .primary()
                .label("重启应用")
                .on_click(|_, _, cx| restart(cx)),
            _ => button
                .secondary()
                .outline()
                .label("立即检查更新")
                .disabled(state.busy())
                .on_click(|_, _, cx| check(cx)),
        }
    }
}

pub(crate) fn check(cx: &mut App) {
    if cx.global::<AppUpdate>().busy() {
        return;
    }
    let app = application(cx);
    let task = cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                let kind = UpdateTarget::detect().map(|target| target.package_kind());
                check_update(app.updates(), VERSION, kind)
            })
            .await;
        cx.update(|cx| {
            let state = match result {
                Ok(check) => AppUpdate::Checked(check),
                Err(error) => failure("检查更新失败", error, cx),
            };
            cx.set_global(state);
        });
    });
    cx.set_global(AppUpdate::Checking { _task: task });
}

fn install_update(cx: &mut App) {
    let Some(target) = UpdateTarget::detect() else {
        let state = failure("安装更新失败", "找不到应用安装位置。".into(), cx);
        cx.set_global(state);
        return;
    };
    let Some(package) = cx.update_global::<AppUpdate, _>(|state, _| match state {
        AppUpdate::Checked(Check::Available(release)) => release.package.take(),
        _ => None,
    }) else {
        return;
    };
    let app = application(cx);
    let task = cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                let mut stage = target.stage()?;
                app.updates()
                    .download_update(&package, stage.as_file_mut())?;
                target.install(stage)
            })
            .await;
        cx.update(|cx| match result {
            #[cfg(any(target_os = "linux", windows))]
            Ok(Handoff::Quit) => cx.quit(),
            #[cfg(target_os = "macos")]
            Ok(Handoff::Restart(path)) => {
                cx.set_global(AppUpdate::Restart(path));
                restart(cx);
            }
            Err(error) => {
                let state = failure("安装更新失败", error, cx);
                cx.set_global(state);
            }
        });
    });
    cx.set_global(AppUpdate::Installing { _task: task });
}

fn failure(operation: &str, error: String, cx: &App) -> AppUpdate {
    local_data(cx).record_error(operation, &error);
    AppUpdate::Failed(format!("{operation}。{error}"))
}

#[cfg(target_os = "macos")]
fn restart(cx: &mut App) {
    if let AppUpdate::Restart(path) = cx.global::<AppUpdate>() {
        cx.set_restart_path(path.clone());
        cx.restart();
    }
}
