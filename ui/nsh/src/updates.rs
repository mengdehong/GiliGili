use std::{sync::Arc, time::Duration};

use app_core::updates::{
    Check, DownloadProgress, Package, PackageKind, Release, UpdateChannel, UpdatePlatform,
};
use chrono::{DateTime, Local};
use nsh_client::updates::{CancelHandle, StagedPackage};
use nsh_core::{platform::Lifecycle, prelude::*, time::now};
use serde_json::{Value, json};

use crate::{Shell, Task, host, policy::DeviceKind};

pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");
const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);
const BYTES_PER_MB: f64 = 1_000_000.;

#[derive(Clone)]
pub(crate) struct ReleaseInfo {
    pub(crate) version: String,
    pub(crate) notes_url: String,
    package: PackageSlot,
}

#[derive(Clone)]
enum PackageSlot {
    None,
    Available(Box<Package>),
    #[cfg(test)]
    Stub,
}

impl ReleaseInfo {
    fn from_release(release: Release) -> Self {
        Self {
            version: release.version.to_string(),
            notes_url: release.notes_url.to_string(),
            package: match release.package {
                Some(pkg) => PackageSlot::Available(pkg),
                None => PackageSlot::None,
            },
        }
    }

    fn has_package(&self) -> bool {
        !matches!(self.package, PackageSlot::None)
    }

    fn package(&self) -> Option<&Package> {
        match &self.package {
            PackageSlot::Available(pkg) => Some(pkg),
            PackageSlot::None => None,
            #[cfg(test)]
            PackageSlot::Stub => None,
        }
    }
}

#[derive(Clone)]
pub(crate) enum CheckOutcome {
    Unpublished,
    Current,
    WaitingForStable,
    Available(ReleaseInfo),
}

impl CheckOutcome {
    fn from_check(check: Check) -> Self {
        match check {
            Check::Unpublished => Self::Unpublished,
            Check::Current => Self::Current,
            Check::WaitingForStable => Self::WaitingForStable,
            Check::Available(release) => Self::Available(ReleaseInfo::from_release(release)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Transfer {
    SelectingSource,
    Downloading {
        received: u64,
        total: u64,
        rate: f64,
    },
    Verifying,
}

#[derive(Clone)]
pub(crate) enum Retry {
    Check,
    Download(ReleaseInfo),
}

pub(crate) enum State {
    Idle,
    Checking,
    Cancelled(Retry),
    Checked {
        result: CheckOutcome,
        at: DateTime<Local>,
    },
    Transferring {
        release: ReleaseInfo,
        transfer: Transfer,
    },
    Ready {
        release: ReleaseInfo,
        staged: Arc<StagedPackage>,
        notice: Option<String>,
    },
    Installing {
        release: ReleaseInfo,
        _staged: Arc<StagedPackage>,
    },
    Failed {
        detail: String,
        retry: Retry,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrimaryAction {
    Check,
    Download,
    Install,
    Retry,
}

impl PrimaryAction {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Check => "检查更新",
            Self::Download => "下载更新",
            Self::Install => "安装更新",
            Self::Retry => "重试",
        }
    }

    pub(crate) fn is_primary(self) -> bool {
        matches!(self, Self::Download | Self::Install)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ProgressBar {
    Download(f32),
    Busy,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CardSnapshot {
    pub(crate) status: String,
    pub(crate) failed: bool,
    pub(crate) action: Option<PrimaryAction>,
    pub(crate) cancel: Option<&'static str>,
    pub(crate) notes_url: Option<String>,
    pub(crate) bar: Option<ProgressBar>,
    pub(crate) percent: Option<String>,
}

impl CardSnapshot {
    fn plain(status: impl Into<String>) -> Self {
        Self {
            status: status.into(),
            failed: false,
            action: None,
            cancel: None,
            notes_url: None,
            bar: None,
            percent: None,
        }
    }
}

pub(crate) fn snapshot_for_state(
    state: &State,
    install_supported: bool,
    can_open_url: bool,
) -> CardSnapshot {
    match state {
        State::Idle => CardSnapshot {
            action: Some(PrimaryAction::Check),
            ..CardSnapshot::plain("尚未检查更新")
        },
        State::Checking => CardSnapshot {
            cancel: Some("取消检查"),
            ..CardSnapshot::plain("正在检查更新")
        },
        State::Cancelled(Retry::Check) => CardSnapshot {
            action: Some(PrimaryAction::Check),
            ..CardSnapshot::plain("已取消检查更新")
        },
        State::Checked {
            result:
                result @ (CheckOutcome::Current
                | CheckOutcome::Unpublished
                | CheckOutcome::WaitingForStable),
            at,
        } => {
            let status = match result {
                CheckOutcome::Current => "已是最新版本",
                CheckOutcome::WaitingForStable => "当前为预览版，等待更高版本的正式版",
                _ => "暂无正式发布",
            };
            let format = if at.date_naive() == Local::now().date_naive() {
                "%H:%M"
            } else {
                "%Y-%m-%d %H:%M"
            };
            CardSnapshot {
                action: Some(PrimaryAction::Check),
                ..CardSnapshot::plain(format!("{status} · 上次检查于 {}", at.format(format)))
            }
        }
        State::Checked {
            result: CheckOutcome::Available(release),
            ..
        }
        | State::Cancelled(Retry::Download(release)) => {
            let can_download = install_supported && release.has_package();
            let (detail, action) = if can_download {
                (
                    if matches!(state, State::Cancelled(_)) {
                        "已取消更新"
                    } else {
                        "下载完成后可选择何时安装"
                    },
                    PrimaryAction::Download,
                )
            } else if install_supported {
                ("该版本尚未提供适用的安装包", PrimaryAction::Check)
            } else {
                ("请从发布页下载新版安装包", PrimaryAction::Check)
            };
            CardSnapshot {
                action: Some(action),
                notes_url: can_open_url.then(|| release.notes_url.clone()),
                ..CardSnapshot::plain(format!("发现新版本 v{} · {detail}", release.version))
            }
        }
        State::Transferring { release, transfer } => {
            let version = &release.version;
            let mut card = match transfer {
                Transfer::SelectingSource => CardSnapshot {
                    bar: Some(ProgressBar::Busy),
                    ..CardSnapshot::plain(format!("正在为 v{version} 选择下载线路"))
                },
                Transfer::Downloading {
                    received,
                    total,
                    rate,
                } => {
                    let fraction = if *total > 0 {
                        (*received as f64 / *total as f64).clamp(0., 1.)
                    } else {
                        0.
                    };
                    let percent = (fraction * 100.).floor() as u32;
                    CardSnapshot {
                        bar: Some(ProgressBar::Download(fraction as f32)),
                        percent: Some(format!("{percent}%")),
                        ..CardSnapshot::plain(format!(
                            "正在下载 v{version} · {:.1} / {:.1} MB · {:.1} MB/s",
                            *received as f64 / BYTES_PER_MB,
                            *total as f64 / BYTES_PER_MB,
                            rate / BYTES_PER_MB,
                        ))
                    }
                }
                Transfer::Verifying => CardSnapshot {
                    bar: Some(ProgressBar::Busy),
                    ..CardSnapshot::plain(format!("正在校验 v{version} · 校验完成后可以安装"))
                },
            };
            card.cancel = Some("取消更新");
            card
        }
        State::Ready {
            release, notice, ..
        } => {
            let status = match notice {
                Some(note) if !note.is_empty() => {
                    format!(
                        "v{} 已就绪 · {}",
                        release.version,
                        note.trim_end_matches('。')
                    )
                }
                _ => format!("v{} 已就绪", release.version),
            };
            CardSnapshot {
                cancel: Some("丢弃安装包"),
                action: Some(PrimaryAction::Install),
                ..CardSnapshot::plain(status)
            }
        }
        State::Installing { release, .. } => CardSnapshot {
            bar: Some(ProgressBar::Busy),
            ..CardSnapshot::plain(format!(
                "正在安装 v{} · 请在系统提示中确认安装",
                release.version
            ))
        },
        State::Failed { detail, .. } => CardSnapshot {
            failed: true,
            action: Some(PrimaryAction::Retry),
            ..CardSnapshot::plain(format!("更新失败 · {}", detail.trim_end_matches('。')))
        },
    }
}

pub(crate) fn update_target(
    device: DeviceKind,
    install_supported: bool,
) -> (UpdatePlatform, Option<PackageKind>) {
    #[cfg(target_os = "android")]
    {
        let _ = install_supported;
        let kind = match (std::env::consts::ARCH, device.is_tv()) {
            ("aarch64", true) => PackageKind::AndroidTvArm64Apk,
            ("aarch64", false) => PackageKind::AndroidArm64Apk,
            ("x86_64", _) => PackageKind::AndroidX86_64Apk,
            _ => PackageKind::AndroidUniversalApk,
        };
        (UpdatePlatform::Android, Some(kind))
    }
    #[cfg(target_os = "ios")]
    {
        let _ = (device, install_supported);
        (UpdatePlatform::Ios, Some(PackageKind::IosArm64App))
    }
    #[cfg(target_os = "tvos")]
    {
        let _ = (device, install_supported);
        (UpdatePlatform::Tvos, Some(PackageKind::TvosArm64App))
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos")))]
    {
        if device == DeviceKind::AppleTv {
            (UpdatePlatform::Tvos, Some(PackageKind::TvosArm64App))
        } else if !install_supported {
            (UpdatePlatform::Ios, Some(PackageKind::IosArm64App))
        } else if device.is_tv() {
            (
                UpdatePlatform::Android,
                Some(PackageKind::AndroidTvArm64Apk),
            )
        } else {
            (UpdatePlatform::Android, Some(PackageKind::AndroidArm64Apk))
        }
    }
}

fn parse_install_reply(value: Value) -> InstallReply {
    let status = value
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("failed");
    let message = value
        .get("message")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned);
    match status {
        "installed" => InstallReply::Installed,
        "cancelled" => InstallReply::Cancelled(message),
        _ => InstallReply::Failed(message.unwrap_or_else(|| "系统安装失败。".to_owned())),
    }
}

enum InstallReply {
    Installed,
    Cancelled(Option<String>),
    Failed(String),
}

#[derive(Clone, Copy)]
pub(crate) struct Updates {
    state: Stored<State>,
    revision: Signal<u64>,
    generation: Stored<u64>,
    task: Task,
    cancel_handle: Stored<Option<CancelHandle>>,
}

impl Updates {
    pub(crate) fn new() -> Self {
        Self {
            state: stored(State::Idle),
            revision: signal(0),
            generation: stored(0),
            task: Task::new(),
            cancel_handle: stored(None),
        }
    }

    fn set_state(self, next: State) {
        self.state.replace(next);
        self.revision.update(|rev| *rev = rev.wrapping_add(1));
    }

    fn bump_generation(self) -> u64 {
        self.generation.with(|generation| {
            *generation = generation.wrapping_add(1);
            *generation
        })
    }

    fn is_generation(self, expected: u64) -> bool {
        self.generation.with(|generation| *generation == expected)
    }

    pub(crate) fn channel_locked(self) -> bool {
        let _ = self.revision.get();
        self.state.with(|state| {
            matches!(
                state,
                State::Transferring { .. } | State::Ready { .. } | State::Installing { .. }
            )
        })
    }

    pub(crate) fn snapshot(self, install_supported: bool, can_open_url: bool) -> CardSnapshot {
        let _ = self.revision.get();
        self.state
            .with(|state| snapshot_for_state(state, install_supported, can_open_url))
    }

    pub(crate) fn snapshot_untracked(
        self,
        install_supported: bool,
        can_open_url: bool,
    ) -> CardSnapshot {
        self.state
            .with(|state| snapshot_for_state(state, install_supported, can_open_url))
    }

    pub(crate) fn cancel(self) {
        let can_cancel = self.state.with(|state| {
            matches!(
                state,
                State::Checking | State::Transferring { .. } | State::Ready { .. }
            )
        });
        if !can_cancel {
            return;
        }
        self.bump_generation();
        if let Some(handle) = self.cancel_handle.replace(None) {
            handle.cancel();
        }
        self.task.cancel();
        let next = match self.state.replace(State::Idle) {
            State::Checking => State::Cancelled(Retry::Check),
            State::Transferring { release, .. } | State::Ready { release, .. } => {
                State::Cancelled(Retry::Download(release))
            }
            other => other,
        };
        self.set_state(next);
    }

    fn take_download_release(self) -> Option<ReleaseInfo> {
        match self.state.replace(State::Idle) {
            State::Checked {
                result: CheckOutcome::Available(release),
                ..
            } if release.has_package() => Some(release),
            State::Cancelled(Retry::Download(release))
            | State::Failed {
                retry: Retry::Download(release),
                ..
            } if release.has_package() => Some(release),
            other => {
                self.state.replace(other);
                None
            }
        }
    }

    fn record_failure(
        self,
        client: &nsh_client::Client,
        operation: &str,
        detail: String,
        retry: Retry,
    ) {
        client.diagnostics().record_error(operation, &detail);
        self.set_state(State::Failed { detail, retry });
    }
}

impl Shell {
    pub(super) fn observe_updates(self) {
        if !self.caps.update_check {
            return;
        }
        let initial_channel = self.preferences.with_untracked(|p| p.update_channel);
        let observed = stored(initial_channel);
        effect(move || {
            let next = self.preferences.with(|p| p.update_channel);
            let prev = observed.with(|value| *value);
            if next != prev {
                observed.replace(next);
                if !untracked(|| self.updates.channel_locked()) {
                    untracked(|| {
                        self.updates.bump_generation();
                        self.updates.task.cancel();
                        self.updates.set_state(State::Idle);
                        self.start_update_check();
                    });
                }
            }
        });
        if self.caps.auto_update_check && self.preferences.with_untracked(|p| p.auto_check_updates)
        {
            self.schedule_startup_update_check();
        }
    }

    fn schedule_startup_update_check(self) {
        let updates = self.updates;
        updates.task.start(async move {
            timer(Duration::from_secs(6)).await;
            let channel = self.preferences.with_untracked(|p| p.update_channel);
            let (platform, _) =
                update_target(self.ui_ctx.get_untracked().device, self.caps.app_update);
            let enabled = move || {
                lifecycle() != Lifecycle::Background
                    && self
                        .preferences
                        .with_untracked(|p| p.auto_check_updates && p.update_channel == channel)
                    && updates.state.with(|state| matches!(state, State::Idle))
            };
            if !enabled() {
                return;
            }
            let recent = self
                .client
                .get()
                .read_local(move |app| {
                    Ok(app_core::snapshots::update_check()
                        .read(app.snapshots())
                        .into_value()
                        .is_some_and(|(version, target, selected)| {
                            version == VERSION && target == platform && selected == channel
                        }))
                })
                .await
                .unwrap_or(false);
            if recent || !enabled() {
                return;
            }
            let generation = updates.bump_generation();
            updates.set_state(State::Checking);
            self.finish_update_check(generation).await;
        });
    }

    pub(crate) fn start_update_check(self) {
        if !self.caps.update_check {
            return;
        }
        let allowed = self.updates.state.with(|state| {
            matches!(
                state,
                State::Idle | State::Checked { .. } | State::Cancelled(_) | State::Failed { .. }
            )
        });
        if !allowed {
            return;
        }
        let generation = self.updates.bump_generation();
        self.updates.set_state(State::Checking);
        self.updates.task.start(async move {
            self.finish_update_check(generation).await;
        });
    }

    async fn finish_update_check(self, generation: u64) {
        let client = self.client.get();
        let channel = self.preferences.with_untracked(|p| p.update_channel);
        let device = self.ui_ctx.get_untracked().device;
        let (platform, package) = update_target(device, self.caps.app_update);
        let updates = self.updates;
        let result = client
            .check_update(VERSION.to_owned(), platform, channel, package)
            .await;
        if !updates.is_generation(generation) {
            return;
        }
        match result {
            Ok(check) => updates.set_state(State::Checked {
                result: CheckOutcome::from_check(check),
                at: Local::now(),
            }),
            Err(detail) => updates.record_failure(&client, "检查更新失败", detail, Retry::Check),
        }
    }

    pub(crate) fn start_update_download(self) {
        if !self.caps.app_update {
            return;
        }
        let Some(release) = self.updates.take_download_release() else {
            return;
        };
        let Some(package) = release.package().cloned() else {
            self.updates.set_state(State::Checked {
                result: CheckOutcome::Available(release),
                at: Local::now(),
            });
            return;
        };
        let total = package.size;
        let client = self.client.get();
        let transfer = match client.download_update(package) {
            Ok(transfer) => transfer,
            Err(detail) => {
                self.updates.record_failure(
                    &client,
                    "下载更新失败",
                    detail,
                    Retry::Download(release),
                );
                return;
            }
        };
        let generation = self.updates.bump_generation();
        self.updates.cancel_handle.replace(Some(transfer.cancel));
        self.updates.set_state(State::Transferring {
            release: release.clone(),
            transfer: Transfer::SelectingSource,
        });
        let updates = self.updates;
        let progress = transfer.progress;
        let result = transfer.result;
        updates.task.start(async move {
            let mut last_sample = now();
            let mut last_received = 0u64;
            while let Ok(next) = progress.recv().await {
                if !updates.is_generation(generation) {
                    return;
                }
                let next_transfer = match next {
                    DownloadProgress::Starting { received } => {
                        last_sample = now();
                        last_received = received;
                        Some(Transfer::Downloading {
                            received,
                            total,
                            rate: 0.,
                        })
                    }
                    DownloadProgress::Downloading { received } => {
                        let now = now();
                        let elapsed = now.duration_since(last_sample);
                        if elapsed < PROGRESS_INTERVAL {
                            None
                        } else {
                            let delta = received.saturating_sub(last_received);
                            let rate = delta as f64 / elapsed.as_secs_f64();
                            last_sample = now;
                            last_received = received;
                            Some(Transfer::Downloading {
                                received,
                                total,
                                rate,
                            })
                        }
                    }
                    DownloadProgress::Verifying => Some(Transfer::Verifying),
                };
                if let Some(next_transfer) = next_transfer {
                    updates.set_state(State::Transferring {
                        release: release.clone(),
                        transfer: next_transfer,
                    });
                }
            }
            let outcome = match result.await {
                Ok(outcome) => outcome,
                Err(_) => Err("下载任务异常中断。".to_owned()),
            };
            if !updates.is_generation(generation) {
                return;
            }
            updates.cancel_handle.replace(None);
            match outcome {
                Ok(Some(staged)) => updates.set_state(State::Ready {
                    release,
                    staged: Arc::new(staged),
                    notice: None,
                }),
                Ok(None) => updates.set_state(State::Cancelled(Retry::Download(release))),
                Err(detail) => updates.record_failure(
                    &client,
                    "下载更新失败",
                    detail,
                    Retry::Download(release),
                ),
            }
        });
    }

    pub(crate) fn install_update(self) {
        if !self.caps.app_update {
            return;
        }
        let ready = match self.updates.state.replace(State::Idle) {
            State::Ready {
                release, staged, ..
            } => Some((release, staged)),
            other => {
                self.updates.state.replace(other);
                None
            }
        };
        let Some((release, staged)) = ready else {
            return;
        };
        let path = staged.path().to_string_lossy().into_owned();
        let generation = self.updates.bump_generation();
        self.updates.set_state(State::Installing {
            release: release.clone(),
            _staged: staged.clone(),
        });
        let updates = self.updates;
        let client = self.client.get();
        updates.task.start(async move {
            let reply = host::call(host::INSTALL_UPDATE, json!({ "path": path })).await;
            if !updates.is_generation(generation) {
                return;
            }
            match reply {
                Ok(value) => match parse_install_reply(value) {
                    InstallReply::Installed => updates.set_state(State::Ready {
                        release,
                        staged,
                        notice: Some("已提交系统安装".to_owned()),
                    }),
                    InstallReply::Cancelled(notice) => updates.set_state(State::Ready {
                        release,
                        staged,
                        notice,
                    }),
                    InstallReply::Failed(detail) => updates.record_failure(
                        &client,
                        "安装更新失败",
                        detail,
                        Retry::Download(release),
                    ),
                },
                Err(_) => updates.record_failure(
                    &client,
                    "安装更新失败",
                    "无法调用系统安装程序。".to_owned(),
                    Retry::Download(release),
                ),
            }
        });
    }

    pub(crate) fn retry_update(self) {
        let retry = self.updates.state.with(|state| match state {
            State::Failed { retry, .. } => Some(retry.clone()),
            _ => None,
        });
        match retry {
            Some(Retry::Check) => self.start_update_check(),
            Some(Retry::Download(_)) => self.start_update_download(),
            None => {}
        }
    }

    pub(crate) fn run_update_primary_action(self) {
        let snapshot = self
            .updates
            .snapshot_untracked(self.caps.app_update, !self.tv);
        match snapshot.action {
            Some(PrimaryAction::Check) => self.start_update_check(),
            Some(PrimaryAction::Download) => self.start_update_download(),
            Some(PrimaryAction::Install) => self.install_update(),
            Some(PrimaryAction::Retry) => self.retry_update(),
            None if snapshot.cancel.is_some() => self.updates.cancel(),
            None => {}
        }
    }
}

pub(crate) fn channel_label(channel: UpdateChannel) -> &'static str {
    match channel {
        UpdateChannel::Stable => "正式版",
        UpdateChannel::Preview => "预览版",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_release(with_package: bool) -> ReleaseInfo {
        ReleaseInfo {
            version: "1.2.3".to_owned(),
            notes_url: "https://github.com/mengdehong/GiliGili/releases/tag/v1.2.3".to_owned(),
            package: if with_package {
                PackageSlot::Stub
            } else {
                PackageSlot::None
            },
        }
    }

    #[test]
    fn snapshot_reflects_install_capability_and_url_support() {
        let available = State::Checked {
            result: CheckOutcome::Available(sample_release(true)),
            at: Local::now(),
        };
        let android_phone = snapshot_for_state(&available, true, true);
        assert_eq!(android_phone.action, Some(PrimaryAction::Download));
        assert!(android_phone.notes_url.is_some());
        assert!(android_phone.status.contains("发现新版本 v1.2.3"));
        assert!(android_phone.status.contains("下载完成后可选择何时安装"));

        let android_tv = snapshot_for_state(&available, true, false);
        assert_eq!(android_tv.action, Some(PrimaryAction::Download));
        assert!(android_tv.notes_url.is_none());

        let ios = snapshot_for_state(&available, false, true);
        assert_eq!(ios.action, Some(PrimaryAction::Check));
        assert!(ios.notes_url.is_some());
        assert!(ios.status.contains("请从发布页下载新版安装包"));

        let missing_package = State::Checked {
            result: CheckOutcome::Available(sample_release(false)),
            at: Local::now(),
        };
        let android_missing = snapshot_for_state(&missing_package, true, true);
        assert_eq!(android_missing.action, Some(PrimaryAction::Check));
        assert!(
            android_missing
                .status
                .contains("该版本尚未提供适用的安装包")
        );
    }

    #[test]
    fn snapshot_formats_transfer_progress_and_failure_states() {
        let release = sample_release(true);
        let downloading = State::Transferring {
            release: release.clone(),
            transfer: Transfer::Downloading {
                received: 2_500_000,
                total: 10_000_000,
                rate: 1_500_000.,
            },
        };
        let card = snapshot_for_state(&downloading, true, true);
        assert_eq!(card.cancel, Some("取消更新"));
        assert_eq!(card.percent.as_deref(), Some("25%"));
        assert_eq!(card.bar, Some(ProgressBar::Download(0.25)));
        assert!(card.status.contains("2.5 / 10.0 MB"));
        assert!(card.status.contains("1.5 MB/s"));

        let failed = State::Failed {
            detail: "网络超时。".to_owned(),
            retry: Retry::Download(release),
        };
        let card = snapshot_for_state(&failed, true, true);
        assert!(card.failed);
        assert_eq!(card.action, Some(PrimaryAction::Retry));
        assert_eq!(card.status, "更新失败 · 网络超时");
    }

    #[test]
    fn parse_install_reply_distinguishes_cancelled_and_failed() {
        assert!(matches!(
            parse_install_reply(json!({"status": "installed"})),
            InstallReply::Installed
        ));
        assert!(matches!(
            parse_install_reply(json!({"status": "cancelled", "message": "未授予权限"})),
            InstallReply::Cancelled(Some(msg)) if msg == "未授予权限"
        ));
        assert!(matches!(
            parse_install_reply(json!({"status": "failed", "message": "签名冲突"})),
            InstallReply::Failed(msg) if msg == "签名冲突"
        ));
    }
}
