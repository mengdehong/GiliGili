use super::*;
use crate::picker::{Choice, Picker};
use ui_model::shortcuts::{self, Shortcut, ShortcutSpec};

use mobile_client::preferences::keyboard::{self, Bindings};

pub(super) fn label((action, name, _): ShortcutSpec) -> &'static str {
    if action == Shortcut::Lock {
        "锁定或解锁全屏控件"
    } else {
        name
    }
}

fn modifier() -> &'static str {
    if try_os() == Some(nsh_core::platform::Os::Ios) {
        "Cmd"
    } else {
        "Ctrl"
    }
}

pub(super) fn display(key: &str) -> String {
    match key {
        "space" => "空格".into(),
        "right" => "→".into(),
        "left" => "←".into(),
        "shift-right" => "Shift + →".into(),
        _ => key
            .to_ascii_uppercase()
            .replace("SECONDARY-", &format!("{} + ", modifier()))
            .replace("CTRL-", "Ctrl + ")
            .replace("CMD-", "Cmd + ")
            .replace("SHIFT-", "Shift + "),
    }
}

pub(super) fn summary(keys: &Bindings, (action, _, defaults): ShortcutSpec) -> String {
    let keys = keys.keys(action, defaults).map(display).collect::<Vec<_>>();
    if keys.is_empty() {
        "未绑定".into()
    } else {
        keys.join(" / ")
    }
}

pub(super) fn available(shell: Shell, action: Shortcut) -> bool {
    match action {
        Shortcut::Theater
        | Shortcut::ComposeDanmaku
        | Shortcut::Like
        | Shortcut::Coin
        | Shortcut::Favorite
        | Shortcut::ToggleOwnerFollow
        | Shortcut::WatchLater => shell.policy_untracked().is_tablet(),
        Shortcut::Pip => shell.pip,
        Shortcut::AudioOnly => shell.online_audio,
        Shortcut::CopyTimeLink => shell.clipboard,
        _ => keyboard::spec(action).is_some(),
    }
}

pub(super) fn help(shell: Shell, close: impl Fn() + Copy + 'static) -> View {
    use shortcuts::app;
    let keys = shell.preferences.with_untracked(|p| p.shortcuts.clone());
    let item = |spec: ShortcutSpec| Choice::new(label(spec), summary(&keys, spec), false);
    let modifier = modifier();
    let mut rows = vec![
        item(app::FIND),
        item(app::OPEN),
        item(app::REFRESH),
        item(app::SETTINGS),
        item(app::HELP),
        if shell.family == UiFamily::LargeScreen {
            Choice::new("切换前五个侧栏入口", format!("{modifier} + 1–5"), false)
        } else {
            Choice::new("切换首页、动态和我的", format!("{modifier} + 1–3"), false)
        },
        Choice::new("打开投稿菜单", "长按 Enter", false),
        Choice::new("逐层返回", "Esc / Alt + ←", false),
        Choice::new("播放位置", "0–9", false),
    ];
    rows.extend(
        shortcuts::player_shortcuts()
            .filter(|&(action, _, _)| {
                matches!(
                    action,
                    Shortcut::PlayPause | Shortcut::SeekBackward | Shortcut::SeekForward
                ) || available(shell, action)
            })
            .map(|spec| item(keyboard::spec(spec.0).unwrap_or(spec))),
    );
    let picker = Picker::for_shell(shell);
    picker.set("键盘快捷键", rows, Some(0));
    on_host_event("giligili.key", move |e| {
        if let Some(key) = e.as_str() {
            picker.key(key, close, |_| close());
        }
    });
    on_back_press(move || {
        close();
        true
    });
    picker.view(close, move |_| close()).test_id("keys-help")
}
