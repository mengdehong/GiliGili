#[cfg(not(target_arch = "wasm32"))]
use app_core::cli::DefaultLaunchMode;
#[cfg(not(target_arch = "wasm32"))]
use gpui_kit::{App, Task, prelude::*};
#[cfg(target_arch = "wasm32")]
use gpui_kit::App;

use super::Section;
#[cfg(not(target_arch = "wasm32"))]
use crate::{controls::segmented_control, desktop_shortcut, local_data};

pub(super) const TITLE: &str = "终端默认启动";

#[cfg(not(target_arch = "wasm32"))]
const AUTO_HELP: &str =
    "仅影响终端运行 gili 或 giligili。自动按环境选择桌面端或终端版，桌面图标与链接始终打开桌面端。";
#[cfg(not(target_arch = "wasm32"))]
const FIXED_HELP: &str =
    "仅影响终端运行 gili 或 giligili，也可用 gili default 修改。桌面图标与链接始终打开桌面端。";

#[cfg(not(target_arch = "wasm32"))]
enum Status {
    Ready(DefaultLaunchMode),
    Pending {
        current: Option<DefaultLaunchMode>,
        _task: Task<()>,
    },
    Failed {
        change: Option<DefaultLaunchMode>,
        message: String,
    },
}

#[cfg(not(target_arch = "wasm32"))]
impl gpui_kit::Global for Status {}

#[cfg(target_arch = "wasm32")]
pub(super) fn search_matches(_query: &str) -> bool {
    false
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn search_matches(query: &str) -> bool {
    [
        "终端默认启动",
        "默认启动",
        "终端",
        "命令行",
        "gili",
        "giligili",
        "default",
        "auto",
        "gui",
        "tui",
        "web",
        "桌面端",
        "终端版",
        "网页版",
    ]
    .iter()
    .any(|label| label.contains(query))
}

#[cfg(target_arch = "wasm32")]
pub(super) fn row(_cx: &App) -> Option<super::SettingRow> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn row(cx: &App) -> Option<super::SettingRow> {
    if !desktop_shortcut::terminal_available(cx) {
        return None;
    }
    let (current, busy) = match cx.try_global::<Status>() {
        None => return None,
        Some(Status::Ready(mode)) => (*mode, false),
        Some(Status::Pending { current, .. }) => ((*current)?, true),
        Some(Status::Failed { message, .. }) => {
            let retry = crate::controls::secondary_button("retry-cli-default-mode")
                .label("重试")
                .on_click(|_, _, cx| {
                    if let Some(Status::Failed { change, .. }) = cx.try_global::<Status>() {
                        refresh(*change, cx);
                    }
                });
            return Some(
                super::SettingRow::new(TITLE, retry.into_any_element())
                    .help(AUTO_HELP)
                    .status(Some(message.clone().into_any_element())),
            );
        }
    };
    let selected = DefaultLaunchMode::ALL.iter().position(|&mode| mode == current);
    let control = segmented_control(
        "cli-default-launch-mode",
        DefaultLaunchMode::ALL.map(DefaultLaunchMode::label),
        selected,
        busy,
        move |&index, _, cx| {
            let Some(&next) = DefaultLaunchMode::ALL.get(index) else {
                return;
            };
            if let Some(Status::Ready(current)) = cx.try_global::<Status>()
                && next != *current
            {
                refresh(Some(next), cx);
            }
        },
        cx,
    )
    .into_any_element();
    let help = if current == DefaultLaunchMode::Auto {
        AUTO_HELP
    } else {
        FIXED_HELP
    };
    Some(super::SettingRow::new(TITLE, control).help(help))
}

#[cfg(not(target_arch = "wasm32"))]
fn refresh(change: Option<DefaultLaunchMode>, cx: &mut App) {
    let operation = if change.is_some() { "保存" } else { "读取" };
    let data = local_data(cx);
    let io_data = data.clone();
    let task = cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                match change {
                    Some(mode) => io_data.save_default_launch_mode(mode).map(|()| mode),
                    None => io_data.load_default_launch_mode(),
                }
            })
            .await;
        let status = match result {
            Ok(mode) => Status::Ready(mode),
            Err(error) => {
                let operation = format!("无法{operation}{TITLE}");
                data.record_error(&operation, &error.to_string());
                Status::Failed { change, message: format!("{operation}。{error}") }
            }
        };
        cx.update(|cx| {
            cx.set_global(status);
            cx.refresh_windows();
        });
    });
    let current = match cx.try_global::<Status>() {
        Some(Status::Ready(mode)) => Some(*mode),
        Some(Status::Pending { current, .. }) => *current,
        _ => change,
    };
    cx.set_global(Status::Pending { current, _task: task });
    cx.refresh_windows();
}

#[cfg(target_arch = "wasm32")]
pub(super) fn refresh_on_entry(_section: Section, _cx: &mut App) {}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn refresh_on_entry(section: Section, cx: &mut App) {
    match cx.try_global::<Status>() {
        None => refresh(None, cx),
        Some(Status::Ready(_) | Status::Failed { .. }) if section == Section::General => {
            refresh(None, cx)
        }
        _ => {}
    }
}
