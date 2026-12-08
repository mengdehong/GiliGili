use std::time::{Duration, Instant};

use app_core::updates::{Check, DownloadProgress, Release, check_update};
use chrono::{DateTime, Local};
use gpui_kit::{
    App, Div, Global, Task,
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
        progress::Progress,
    },
    div,
    prelude::*,
    rems,
};
use platform::updates::{Handoff, UpdateTarget};
use tempfile::NamedTempFile;

use crate::{
    MainView, application, local_data,
    ui::{
        settings::{hint, row_inset},
        tabular_numbers,
    },
};

use super::about;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const BUILT_WITH: &str = "基于 Rust 与 GPUI 构建";
const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);
const BYTES_PER_MB: f64 = 1_000_000.;

#[derive(Default)]
pub(crate) struct AppUpdate(State);

impl Global for AppUpdate {}

#[cfg(target_os = "macos")]
impl AppUpdate {
    pub(super) fn installing(cx: &App) -> bool {
        matches!(
            cx.global::<Self>().0,
            State::Installing { .. } | State::Restart(_)
        )
    }
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Checking {
        _task: Task<()>,
    },
    Checked {
        result: Check,
        at: DateTime<Local>,
    },
    Transferring {
        version: String,
        total: u64,
        transfer: Transfer,
        _task: Task<()>,
    },
    Ready {
        release: Release,
        target: UpdateTarget,
        file: NamedTempFile,
    },
    Installing {
        version: String,
        _task: Task<()>,
    },
    Failed {
        detail: String,
        retry: Retry,
    },
    #[cfg(target_os = "macos")]
    Restart(std::path::PathBuf),
}

enum Transfer {
    SelectingSource,
    Downloading { received: u64, rate: f64 },
    Verifying,
}

enum Retry {
    Check,
    Download(Release),
}

enum Bar {
    Download(f64),
    Busy,
}

struct Card {
    status: String,
    action: Option<Button>,
    notes: Option<Button>,
    bar: Option<Bar>,
}

impl Card {
    fn new(status: impl Into<String>) -> Self {
        Self {
            status: status.into(),
            action: None,
            notes: None,
            bar: None,
        }
    }

    fn for_state(state: &State) -> Self {
        match state {
            State::Idle => Self {
                action: Some(check_button()),
                ..Self::new(format!("尚未检查更新 · {BUILT_WITH}"))
            },
            State::Checking { .. } => Self {
                action: Some(
                    check_button()
                        .label("检查中")
                        .icon(IconName::RefreshCw)
                        .disabled(true),
                ),
                ..Self::new("正在检查更新")
            },
            State::Checked { result, at } => match result {
                Check::Current | Check::Unpublished => {
                    let status = match result {
                        Check::Current => "已是最新版本",
                        _ => "暂无正式发布",
                    };
                    let format = if at.date_naive() == Local::now().date_naive() {
                        "%H:%M"
                    } else {
                        "%Y-%m-%d %H:%M"
                    };
                    Self {
                        action: Some(check_button()),
                        ..Self::new(format!(
                            "{status} · {BUILT_WITH} · 上次检查于 {}",
                            at.format(format)
                        ))
                    }
                }
                Check::Available(release) => {
                    let (detail, action) = if release.package.is_some() {
                        (
                            "下载完成后可选择何时重启安装",
                            update_button()
                                .primary()
                                .label("下载更新")
                                .on_click(|_, _, cx| download_update(cx)),
                        )
                    } else {
                        let detail = if UpdateTarget::detect().is_some() {
                            "该版本尚未提供适用的安装包"
                        } else if cfg!(target_os = "linux") {
                            "请通过系统包管理器更新，或安装 AppImage"
                        } else {
                            "请通过正式发布的安装包更新"
                        };
                        (detail, check_button())
                    };
                    let url = release.notes_url.clone();
                    Self {
                        action: Some(action),
                        notes: Some(
                            Button::new("app-update-notes")
                                .xsmall()
                                .link()
                                .label("更新日志")
                                .child(IconName::ExternalLink)
                                .on_click(move |_, _, cx| cx.open_url(url.as_str())),
                        ),
                        ..Self::new(format!("发现新版本 v{} · {detail}", release.version))
                    }
                }
            },
            State::Transferring {
                version,
                total,
                transfer,
                ..
            } => match transfer {
                Transfer::SelectingSource => Self {
                    bar: Some(Bar::Busy),
                    ..Self::new(format!("正在为 v{version} 选择下载线路"))
                },
                Transfer::Downloading { received, rate } => {
                    let percent = 100. * *received as f64 / *total as f64;
                    Self {
                        bar: Some(Bar::Download(percent)),
                        ..Self::new(format!(
                            "正在下载 v{version} · {:.1} / {:.1} MB · {:.1} MB/s",
                            *received as f64 / BYTES_PER_MB,
                            *total as f64 / BYTES_PER_MB,
                            rate / BYTES_PER_MB
                        ))
                    }
                }
                Transfer::Verifying => Self {
                    bar: Some(Bar::Busy),
                    ..Self::new(format!("正在校验 v{version} · 校验完成后可以重启安装"))
                },
            },
            State::Ready { release, .. } => Self {
                action: Some(
                    update_button()
                        .primary()
                        .label("重启并安装")
                        .on_click(|_, _, cx| install_update(cx)),
                ),
                ..Self::new(format!("v{} 已就绪", release.version))
            },
            State::Installing { version, .. } => Self {
                bar: Some(Bar::Busy),
                ..Self::new(format!("正在安装 v{version} · 完成后将自动重启应用"))
            },
            State::Failed { detail, .. } => Self {
                action: Some(
                    update_button()
                        .secondary()
                        .outline()
                        .label("重试")
                        .on_click(|_, _, cx| retry_update(cx)),
                ),
                ..Self::new(format!("更新失败 · {}", detail.trim_end_matches('。')))
            },
            #[cfg(target_os = "macos")]
            State::Restart(_) => Self {
                action: Some(
                    update_button()
                        .primary()
                        .label("重启应用")
                        .on_click(|_, _, cx| restart(cx)),
                ),
                ..Self::new("更新已安装 · 重启后生效")
            },
        }
    }

    fn render(self, failed: bool, cx: &App) -> Div {
        let (progress, percent) = self.bar.map_or((None, None), |bar| {
            let (value, loading, percent, label) = match bar {
                Bar::Download(value) => (
                    value as f32,
                    false,
                    Some(hint(format!("{}%", value.floor() as u32), cx)),
                    "更新下载进度",
                ),
                Bar::Busy => (0., true, None, "正在处理更新"),
            };
            (
                Some(
                    Progress::new("app-update-progress")
                        .xsmall()
                        .rounded_full()
                        .mt_1p5()
                        .value(value)
                        .loading(loading)
                        .accessibility_label(label),
                ),
                percent,
            )
        });
        let title = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_2()
            .child(about::identity(format!("v{VERSION}"), cx))
            .children(self.notes);
        let status =
            hint(self.status, cx).when(failed, |status| status.text_color(cx.theme().danger));
        row_inset()
            .flex()
            .flex_col()
            .font_features(tabular_numbers())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_1()
                            .min_w(rems(12.))
                            .max_w_full()
                            .child(about::logo())
                            .child(div().min_w_0().child(title).child(status)),
                    )
                    .children(percent)
                    .children(self.action.map(|button| div().ml_auto().child(button))),
            )
            .children(progress)
    }
}

impl MainView {
    pub(super) fn update_card(&self, cx: &Context<Self>) -> Div {
        let state = &cx.global::<AppUpdate>().0;
        #[cfg(windows)]
        if platform::package::is_packaged().unwrap_or(false) {
            return Card {
                action: Some(check_button().label("打开 Microsoft Store")),
                ..Card::new("更新由 Microsoft Store 管理")
            }
            .render(false, cx);
        }
        Card::for_state(state).render(matches!(state, State::Failed { .. }), cx)
    }
}

fn update_button() -> Button {
    Button::new("app-update")
        .small()
        .font_features(tabular_numbers())
}

fn check_button() -> Button {
    update_button()
        .secondary()
        .outline()
        .label("检查更新")
        .on_click(|_, _, cx| check(cx))
}

pub(crate) fn check(cx: &mut App) {
    #[cfg(windows)]
    if platform::package::is_packaged().unwrap_or(false) {
        cx.open_url("ms-windows-store://downloadsandupdates");
        return;
    }

    if !matches!(
        cx.global::<AppUpdate>().0,
        State::Idle | State::Checked { .. } | State::Failed { .. }
    ) {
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
                Ok(result) => State::Checked {
                    result,
                    at: Local::now(),
                },
                Err(error) => failure("检查更新失败", error, Retry::Check, cx),
            };
            cx.set_global(AppUpdate(state));
        });
    });
    cx.set_global(AppUpdate(State::Checking { _task: task }));
}

fn retry_update(cx: &mut App) {
    match &cx.global::<AppUpdate>().0 {
        State::Failed {
            retry: Retry::Check,
            ..
        } => check(cx),
        State::Failed {
            retry: Retry::Download(_),
            ..
        } => download_update(cx),
        _ => {}
    }
}

fn download_update(cx: &mut App) {
    let Some(release) =
        cx.update_global::<AppUpdate, _>(|state, _| match std::mem::take(&mut state.0) {
            State::Checked {
                result:
                    Check::Available(
                        release @ Release {
                            package: Some(_), ..
                        },
                    ),
                ..
            }
            | State::Failed {
                retry: Retry::Download(release),
                ..
            } => Some(release),
            previous => {
                state.0 = previous;
                None
            }
        })
    else {
        return;
    };
    let Some(total) = release.package.as_ref().map(|package| package.size) else {
        return;
    };
    let version = release.version.to_string();
    let app = application(cx);
    let task = cx.spawn(async move |cx| {
        let (tx, rx) = async_channel::bounded(1);
        let download = cx.background_executor().spawn(async move {
            let result = (|| {
                let target = UpdateTarget::detect().ok_or("找不到应用安装位置。")?;
                let package = release.package.as_ref().ok_or("没有适用的安装包。")?;
                let mut file = target.stage()?;
                let mut last_sample = Instant::now();
                let mut last_received = 0;
                app.updates()
                    .download_update(package, file.as_file_mut(), &mut |progress| {
                        let transfer = match progress {
                            DownloadProgress::Downloading { received } => {
                                let now = Instant::now();
                                let elapsed = now.duration_since(last_sample);
                                if elapsed < PROGRESS_INTERVAL {
                                    return;
                                }
                                let rate =
                                    (received - last_received) as f64 / elapsed.as_secs_f64();
                                last_sample = now;
                                last_received = received;
                                Transfer::Downloading { received, rate }
                            }
                            DownloadProgress::Restarting => {
                                last_sample = Instant::now();
                                last_received = 0;
                                Transfer::Downloading {
                                    received: 0,
                                    rate: 0.,
                                }
                            }
                            DownloadProgress::Verifying => Transfer::Verifying,
                        };
                        let _ = tx.force_send(transfer);
                    })?;
                Ok((target, file))
            })();
            (release, result)
        });
        while let Ok(next) = rx.recv().await {
            cx.update(|cx| {
                cx.update_global::<AppUpdate, _>(|state, _| {
                    if let State::Transferring { transfer, .. } = &mut state.0 {
                        *transfer = next;
                    }
                });
            });
        }
        let (release, result) = download.await;
        cx.update(|cx| {
            let state = match result {
                Ok((target, file)) => State::Ready {
                    release,
                    target,
                    file,
                },
                Err(error) => failure("下载更新失败", error, Retry::Download(release), cx),
            };
            cx.set_global(AppUpdate(state));
        });
    });
    cx.set_global(AppUpdate(State::Transferring {
        version,
        total,
        transfer: Transfer::SelectingSource,
        _task: task,
    }));
}

fn install_update(cx: &mut App) {
    let Some((release, target, file)) =
        cx.update_global::<AppUpdate, _>(|state, _| match std::mem::take(&mut state.0) {
            State::Ready {
                release,
                target,
                file,
            } => Some((release, target, file)),
            previous => {
                state.0 = previous;
                None
            }
        })
    else {
        return;
    };
    let version = release.version.to_string();
    let task = cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move { target.install(file) })
            .await;
        cx.update(|cx| match result {
            #[cfg(any(target_os = "linux", windows))]
            Ok(Handoff::Quit) => cx.quit(),
            #[cfg(target_os = "macos")]
            Ok(Handoff::Restart(path)) => {
                cx.set_global(AppUpdate(State::Restart(path)));
                restart(cx);
            }
            Err(error) => {
                let state = failure("安装更新失败", error, Retry::Download(release), cx);
                cx.set_global(AppUpdate(state));
            }
        });
    });
    cx.set_global(AppUpdate(State::Installing {
        version,
        _task: task,
    }));
}

fn failure(operation: &str, detail: String, retry: Retry, cx: &App) -> State {
    local_data(cx).record_error(operation, &detail);
    State::Failed { detail, retry }
}

#[cfg(target_os = "macos")]
fn restart(cx: &mut App) {
    if let State::Restart(path) = &cx.global::<AppUpdate>().0 {
        cx.set_restart_path(path.clone());
        cx.restart();
    }
}
