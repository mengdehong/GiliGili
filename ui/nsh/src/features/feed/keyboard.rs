use super::*;
use crate::picker::{Choice, Picker};
use ui_model::shortcuts::{self, Shortcut, ShortcutSpec};

impl Browser {
    pub(super) fn listen_for_shortcuts(self) {
        on_host_event("lab.shortcut", move |e| {
            if self.detail.current.get_untracked().is_some()
                || self.gallery.visible()
                || self.search.get_untracked()
                || self.history.editing.get_untracked()
                || untracked(|| self.history.confirming() || lifecycle() == Lifecycle::Background)
            {
                return;
            }
            self.confirm.cancel();
            if e.as_str() == Some("alt-right")
                && self.shell.family == UiFamily::LargeScreen
                && self.sheet.get_untracked().is_none()
            {
                self.shell.note_key_input();
                self.travel(true);
                return;
            }
            let Some(action) = e.as_str().and_then(shortcuts::default_app) else {
                return;
            };
            if let Some(sheet) = self.sheet.get_untracked() {
                if sheet == Sheet::Shortcuts && action == Shortcut::Help {
                    self.sheet.set(None);
                }
                return;
            }
            self.shell.note_key_input();
            match action {
                Shortcut::Search => self.key("search"),
                Shortcut::OpenLink => self.search.set(true),
                Shortcut::Help => self.sheet.set(Some(Sheet::Shortcuts)),
                Shortcut::RefreshPage => self.select_tool(REFRESH_TOOL),
                Shortcut::PlayerSettings => self.sheet.set(Some(Sheet::Settings)),
                _ => {
                    if let Some(index) = action.primary_index()
                        && let Some(item) = self
                            .chrome
                            .with_untracked(|nav| nav.primary.get(index).copied())
                    {
                        self.select_rail(item);
                    }
                }
            }
        });
    }
}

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

pub(super) fn help(b: Browser) -> View {
    use shortcuts::app;
    let mut rows = vec![
        item(app::FIND),
        item(app::OPEN),
        item(app::REFRESH),
        item(app::SETTINGS),
        if b.shell.family == UiFamily::LargeScreen {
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
                Shortcut::Pip => b.shell.pip,
                Shortcut::AudioOnly => b.shell.online_audio,
                Shortcut::CopyTimeLink => b.shell.clipboard,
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
                | Shortcut::OwnerProfile
                | Shortcut::PreviousEpisode
                | Shortcut::NextEpisode => true,
                _ => false,
            })
            .map(item),
    );
    let picker = Picker::for_shell(b.shell);
    picker.set("键盘快捷键", rows, Some(0));
    let close = move || b.sheet.set(None);
    on_host_event("lab.key", move |e| {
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
