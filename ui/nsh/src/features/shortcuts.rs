use super::*;
use crate::picker::{Choice, Picker};
use ui_model::shortcuts::{self, Shortcut, ShortcutSpec};

fn item((shortcut, label, keys): ShortcutSpec) -> Choice {
    let label = if shortcut == Shortcut::Lock {
        "锁定或解锁全屏控件"
    } else {
        label
    };
    let key = keys.last().copied().unwrap_or_default();
    let key = match key {
        "space" => "空格".into(),
        "right" => "→".into(),
        "left" => "←".into(),
        "shift-right" => "Shift + →".into(),
        other => other
            .to_ascii_uppercase()
            .replace("SECONDARY-", "Ctrl + ")
            .replace("SHIFT-", "Shift + "),
    };
    Choice::new(label, key, false)
}

pub(super) fn help(shell: Shell, close: impl Fn() + Copy + 'static) -> View {
    use shortcuts::app;
    let mut rows = vec![
        item(app::FIND),
        item(app::OPEN),
        item(app::REFRESH),
        item(app::SETTINGS),
        if shell.family == UiFamily::LargeScreen {
            Choice::new("切换前五个侧栏入口", "Ctrl + 1–5", false)
        } else {
            Choice::new("切换首页、动态和我的", "Ctrl + 1–3", false)
        },
        Choice::new("打开投稿菜单", "长按 Enter", false),
        Choice::new("逐层返回", "Esc / Alt + ←", false),
        Choice::new("播放位置", "0–9", false),
    ];
    rows.extend(
        shortcuts::player_shortcuts()
            .filter(|&(action, _, _)| match action {
                Shortcut::Pip => shell.pip,
                Shortcut::AudioOnly => shell.online_audio,
                Shortcut::CopyTimeLink => shell.clipboard,
                Shortcut::PlayPause
                | Shortcut::Mute
                | Shortcut::RateDown
                | Shortcut::RateUp
                | Shortcut::RateNormal
                | Shortcut::SeekBackward
                | Shortcut::SeekForward
                | Shortcut::SkipSegment
                | Shortcut::Fullscreen
                | Shortcut::Lock
                | Shortcut::Rotate
                | Shortcut::Stats
                | Shortcut::Repeat
                | Shortcut::Quality
                | Shortcut::Danmaku
                | Shortcut::Captions
                | Shortcut::VideoDetails
                | Shortcut::OwnerProfile
                | Shortcut::PreviousEpisode
                | Shortcut::NextEpisode => true,
                _ => false,
            })
            .map(item),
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
