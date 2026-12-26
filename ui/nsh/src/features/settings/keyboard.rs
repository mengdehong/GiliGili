use super::*;
use crate::features::shortcuts::{display, label, summary};
use crate::picker::{Choice, Picker};
use mobile_client::preferences::keyboard::{self, Edit};
use ui_model::shortcuts::Shortcut;

pub(super) const GROUPS: &[Group] = {
    use Setting::{Binding, ResetKeys, Shortcuts};
    use Shortcut::*;
    &[
        ("键盘操作", &[Shortcuts, ResetKeys]),
        (
            "应用",
            &[
                Binding(Search, "settings-key-search"),
                Binding(OpenLink, "settings-key-open"),
                Binding(RefreshPage, "settings-key-refresh"),
                Binding(ToggleSidebar, "settings-key-sidebar"),
                Binding(PlayerSettings, "settings-key-settings"),
                Binding(Help, "settings-key-help"),
            ],
        ),
        (
            "播放与进度",
            &[
                Binding(Mute, "settings-key-mute"),
                Binding(SkipSegment, "settings-key-skip"),
                Binding(RateDown, "settings-key-slower"),
                Binding(RateUp, "settings-key-faster"),
                Binding(RateNormal, "settings-key-normal"),
                Binding(AudioOnly, "settings-key-audio"),
                Binding(Repeat, "settings-key-repeat"),
                Binding(PreviousEpisode, "settings-key-previous"),
                Binding(NextEpisode, "settings-key-next"),
            ],
        ),
        (
            "画面与字幕",
            &[
                Binding(Fullscreen, "settings-key-fullscreen"),
                Binding(PlayerSidebar, "settings-key-player-sidebar"),
                Binding(Theater, "settings-key-theater"),
                Binding(Pip, "settings-key-pip"),
                Binding(Quality, "settings-key-quality"),
                Binding(Rotate, "settings-key-rotate"),
                Binding(Lock, "settings-key-lock"),
                Binding(Danmaku, "settings-key-danmaku"),
                Binding(Captions, "settings-key-captions"),
            ],
        ),
        (
            "详情与分享",
            &[
                Binding(VideoDetails, "settings-key-details"),
                Binding(ComposeDanmaku, "settings-key-compose"),
                Binding(Like, "settings-key-like"),
                Binding(Coin, "settings-key-coin"),
                Binding(Favorite, "settings-key-favorite"),
                Binding(ToggleOwnerFollow, "settings-key-follow"),
                Binding(WatchLater, "settings-key-watch-later"),
                Binding(OwnerProfile, "settings-key-profile"),
                Binding(CopyTimeLink, "settings-key-copy"),
                Binding(Stats, "settings-key-stats"),
            ],
        ),
    ]
};

pub(super) fn title(action: Shortcut) -> &'static str {
    keyboard::spec(action).map_or("快捷键", label)
}

pub(super) fn value(p: &Preferences, action: Shortcut) -> String {
    keyboard::spec(action).map_or_else(|| "不可用".into(), |spec| summary(&p.shortcuts, spec))
}

#[derive(Clone, Copy)]
pub(super) struct Panel {
    picker: Picker,
}

impl Panel {
    pub(super) fn new(shell: Shell) -> Self {
        Self {
            picker: Picker::for_shell(shell),
        }
    }
}

impl Editor {
    pub(super) fn bind(self, action: Shortcut, error: Option<String>) {
        let Some(spec) = keyboard::spec(action) else {
            return;
        };
        let rows = self.shell.preferences.with_untracked(|p| {
            let keys = &p.shortcuts;
            let mut rows = vec![
                Choice::new("恢复默认", summary(&Default::default(), spec), false),
                Choice::new("解除绑定", "", keys.keys(action, spec.2).next().is_none()),
            ];
            rows.extend(keyboard::choices().map(|key| {
                Choice::new(
                    display(&key),
                    keys.conflict(action, &key).unwrap_or_default(),
                    keys.keys(action, spec.2).any(|current| current == key),
                )
            }));
            rows
        });
        let index = error
            .as_ref()
            .map_or(0, |_| self.keyboard.picker.focus.get_untracked());
        self.keyboard.picker.set(
            error.unwrap_or_else(|| format!("{} · 按键或选择", label(spec))),
            rows,
            Some(index),
        );
        self.open_overlay(Overlay::Keyboard(action));
    }

    pub(super) fn capture(self, key: &str) {
        if matches!(self.overlay.get_untracked(), Some(Overlay::Keyboard(_)))
            && lifecycle() != Lifecycle::Background
        {
            self.shell.note_key_input();
            self.save_key(Edit::Bind(key));
        }
    }

    fn save_key(self, edit: Edit<'_>) {
        if self.busy.get_untracked() {
            return;
        }
        let Some(Overlay::Keyboard(action)) = self.overlay.get_untracked() else {
            return;
        };
        let mut next = self.shell.preferences.get_untracked();
        if let Err(reason) = next.shortcuts.edit(action, edit) {
            self.bind(action, Some(reason));
            return;
        }
        self.persist_then(next, move || self.close_overlay());
    }

    fn pick_key(self, index: usize) {
        match index {
            0 => self.save_key(Edit::Reset),
            1 => self.save_key(Edit::Clear),
            n => {
                if let Some(key) = keyboard::choices().nth(n - 2) {
                    self.save_key(Edit::Bind(&key));
                }
            }
        }
    }

    pub(super) fn binding_key(self, key: &str) {
        self.keyboard.picker.key(
            key,
            move || self.dismiss_overlay(),
            move |i| self.pick_key(i),
        );
    }

    pub(super) fn binding_picker(self) -> View {
        self.keyboard
            .picker
            .view(move || self.dismiss_overlay(), move |i| self.pick_key(i))
            .test_id("settings-bind")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn non_editable_keys_have_no_binding_to_display() {
        assert_eq!(title(Shortcut::PlayPause), "快捷键");
        assert_eq!(
            value(&Preferences::default(), Shortcut::PlayPause),
            "不可用"
        );
    }

    #[test]
    fn editable_chords_have_one_searchable_row_each() {
        let mut actions = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for setting in Category::Keys.items(Experience::Tablet) {
            assert!(ids.insert(setting.id()));
            if let Setting::Binding(action, _) = setting {
                assert!(actions.insert(action));
                assert!(!setting.title().is_empty());
            }
        }
        assert_eq!(actions, keyboard::specs().map(|s| s.0).collect());
    }
}
