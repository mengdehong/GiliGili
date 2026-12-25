use gpui_kit::{App, Context, Task, prelude::*};
use platform::desktop::shortcut;
use crate::{Section, Form, Row, Control, SettingsView, local_data};

pub(super) const TITLE: &str = "桌面图标";

enum Status {
    Ready(bool),
    Pending { checked: bool, _task: Task<()> },
    Failed { change: Option<bool>, message: String },
}

impl gpui_kit::Global for Status {}

pub(super) fn search_matches(query: &str) -> bool {
    [
        "添加到桌面",
        "从桌面移除",
        "桌面快捷方式",
        "添加桌面图标",
        "移除桌面图标",
    ]
    .iter()
    .any(|label| label.contains(query))
}

pub(super) fn controls(form: &mut Form, cx: &Context<SettingsView>) {
    let (present, busy) = match cx.try_global::<Status>() {
        None => (false, true),
        Some(Status::Ready(present)) => (*present, false),
        Some(Status::Pending { checked, .. }) => (*checked, true),
        Some(Status::Failed { message, .. }) => {
            let mut row = Row::new(TITLE, Control::Actions(vec!["重试"]));
            row.status = Some(message.clone());
            form.bind(row, cx, |_, _, _, cx| {
                if let Some(Status::Failed { change, .. }) = cx.try_global::<Status>() {
                    refresh(*change, cx);
                }
            });
            return;
        }
    };
    let mut row = Row::new(TITLE, Control::Toggle(present));
    row.enabled = !busy;
    form.bind(row, cx, |_, i, _, cx| {
        let checked = i != 0;
        if let Some(Status::Ready(present)) = cx.try_global::<Status>()
            && checked != *present
        {
            refresh(Some(checked), cx);
        }
    });
}

fn refresh(change: Option<bool>, cx: &mut App) {
    let operation = match change {
        Some(true) => "启用",
        Some(false) => "停用",
        None => "读取",
    };
    let data = local_data(cx);
    let task = cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                match change {
                    Some(enabled) => shortcut::set_present(enabled),
                    None => shortcut::present(),
                }
            })
            .await;
        let status = match result {
            Ok(present) => Status::Ready(present),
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
    cx.set_global(Status::Pending {
        checked: change.is_some_and(|checked| !checked),
        _task: task,
    });
    cx.refresh_windows();
}

pub(super) fn refresh_on_entry(section: Section, cx: &mut App) {
    match cx.try_global::<Status>() {
        None => refresh(None, cx),
        Some(Status::Ready(_) | Status::Failed { .. }) if section == Section::General => {
            refresh(None, cx)
        }
        _ => {}
    }
}
