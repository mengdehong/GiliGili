//! GiliGili shortcut identities and default player bindings.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shortcut {
    PlayPause,
    Fullscreen,
    #[serde(rename = "fullscreen_sidebar")]
    PlayerSidebar,
    Theater,
    VolumeUp,
    VolumeDown,
    SeekBackward,
    SeekForward,
    RateDown,
    RateUp,
    RateNormal,
    Danmaku,
    Mute,
    Pip,
    Screenshot,
    Quality,
    Rotate,
    Repeat,
    AudioOnly,
    Stats,
    CopyTimeLink,
    Lock,
    #[serde(alias = "skip_or_compose")]
    ComposeDanmaku,
    SkipSegment,
    Captions,
    Coin,
    Favorite,
    ToggleOwnerFollow,
    OwnerProfile,
    VideoDetails,
    WatchLater,
    PreviousEpisode,
    NextEpisode,
    #[serde(alias = "triple_or_refresh")]
    Like,
    Back,
    Forward,
    Search,
    #[serde(rename = "home")]
    FirstPrimary,
    #[serde(rename = "dynamics")]
    SecondPrimary,
    #[serde(rename = "live")]
    ThirdPrimary,
    #[serde(rename = "anime")]
    FourthPrimary,
    #[serde(rename = "film")]
    FifthPrimary,
    SixthPrimary,
    SeventhPrimary,
    EighthPrimary,
    NinthPrimary,
    NewWindow,
    DuplicatePage,
    OpenLink,
    OpenLocalFile,
    CloseWindow,
    MinimizeWindow,
    PinWindow,
    ToggleWindowFullscreen,
    HideApp,
    HideOtherApps,
    ToggleSidebar,
    ToggleSidebarVisibility,
    Quit,
    #[serde(alias = "refresh_recommendations")]
    RefreshPage,
    CommandPalette,
    Help,
    PlayerSettings,
    ScaleUp,
    ScaleDown,
    ResetScale,
    #[serde(
        rename = "in_app_fullscreen",
        alias = "player_sidebar",
        alias = "toggle_right_sidebar",
        alias = "rate_double",
        alias = "follow",
        alias = "reload_video",
        skip_serializing
    )]
    Retired,
}

pub type ShortcutSpec = (Shortcut, &'static str, &'static [&'static str]);

pub const PERCENT_KEYS: &[&str] = &["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
pub const PLAYBACK_SPACE: &str = "space";

pub const PLAYER_GROUPS: &[(&str, &[ShortcutSpec])] = &[
    ("播放与进度", PLAYBACK),
    ("画面与窗口", PICTURE),
    ("弹幕与互动", INTERACTION),
    ("列表与高级", ADVANCED),
];

const PLAYBACK: &[ShortcutSpec] = &[
    (Shortcut::PlayPause, "播放／暂停", &[PLAYBACK_SPACE]),
    (Shortcut::VolumeUp, "提高音量（可长按）", &["up"]),
    (Shortcut::VolumeDown, "降低音量（可长按）", &["down"]),
    (Shortcut::Mute, "切换静音", &["m"]),
    (Shortcut::SeekBackward, "回退（可长按）", &["left"]),
    (Shortcut::SeekForward, "快进（长按临时加速）", &["right"]),
    (Shortcut::SkipSegment, "跳过提示中的片段", &["shift-right"]),
    (Shortcut::RateDown, "降低倍速", &[","]),
    (Shortcut::RateUp, "提高倍速", &["."]),
    (Shortcut::RateNormal, "恢复 1 倍速", &["z"]),
    (Shortcut::AudioOnly, "仅播放音频／恢复画面", &["a"]),
    (Shortcut::Repeat, "切换单集循环", &["shift-l"]),
];

const PICTURE: &[ShortcutSpec] = &[
    (Shortcut::Fullscreen, "切换全屏", &["f"]),
    (Shortcut::PlayerSidebar, "切换播放器侧栏", &["b"]),
    (Shortcut::Theater, "切换影院模式", &["t"]),
    (Shortcut::Pip, "切换画中画", &["p"]),
    (Shortcut::Screenshot, "截图", &["s"]),
    (Shortcut::Quality, "切换清晰度", &["shift-q"]),
    (Shortcut::Rotate, "逆时针旋转画面", &["shift-r"]),
    (Shortcut::Lock, "锁定或解锁全屏／画中画控件", &["l"]),
];

const INTERACTION: &[ShortcutSpec] = &[
    (Shortcut::Danmaku, "切换弹幕", &["d"]),
    (Shortcut::Captions, "切换字幕", &["c"]),
    (Shortcut::ComposeDanmaku, "编辑弹幕", &["enter", "/"]),
    (Shortcut::Like, "点赞（长按三连）", &["q"]),
    (Shortcut::Coin, "投币", &["w"]),
    (Shortcut::Favorite, "收藏", &["e"]),
    (Shortcut::ToggleOwnerFollow, "关注／取消关注 UP 主", &["g"]),
    (Shortcut::OwnerProfile, "打开 UP 主主页", &["u"]),
    (Shortcut::VideoDetails, "展开／收起视频详情", &["o"]),
    (Shortcut::WatchLater, "加入或移除稍后再看", &["v"]),
    (Shortcut::CopyTimeLink, "复制当前时间点链接", &["shift-c"]),
];

pub const PREVIOUS_EPISODE: &str = if cfg!(target_os = "macos") {
    "cmd-["
} else {
    "ctrl-["
};
pub const NEXT_EPISODE: &str = if cfg!(target_os = "macos") {
    "cmd-]"
} else {
    "ctrl-]"
};

const ADVANCED: &[ShortcutSpec] = &[
    (Shortcut::PreviousEpisode, "上一集", &[PREVIOUS_EPISODE, "["]),
    (Shortcut::NextEpisode, "下一集", &[NEXT_EPISODE, "]"]),
    (Shortcut::Stats, "视频统计信息", &["shift-i"]),
];

pub fn player_shortcuts() -> impl Iterator<Item = ShortcutSpec> {
    PLAYER_GROUPS.iter().flat_map(|(_, group)| group.iter().copied())
}

pub const SEARCH: &str = "secondary-f";

/// A shared spec names an intent and its default chords. Availability,
/// remapping, modifier normalization and focus routing stay in each host.
pub mod app {
    use super::{SEARCH, Shortcut, ShortcutSpec};
    pub const HELP: ShortcutSpec = (Shortcut::Help, "打开快捷键速查", &["shift-/"]);
    pub const SETTINGS: ShortcutSpec = (Shortcut::PlayerSettings, "打开设置", &["secondary-,"]);
    pub const FIND: ShortcutSpec = (Shortcut::Search, "聚焦搜索", &[SEARCH]);
    pub const OPEN: ShortcutSpec = (Shortcut::OpenLink, "打开链接或 BV 号", &["secondary-o"]);
    pub const REFRESH: ShortcutSpec = (Shortcut::RefreshPage, "刷新当前页面", &["secondary-r"]);
    pub const TOGGLE_SIDEBAR: ShortcutSpec = (Shortcut::ToggleSidebar, "切换导航侧栏", &["secondary-b"]);
    pub const PRIMARY: [ShortcutSpec; 9] = [
        (Shortcut::FirstPrimary, "切换到第 1 个主入口", &["secondary-1"]),
        (Shortcut::SecondPrimary, "切换到第 2 个主入口", &["secondary-2"]),
        (Shortcut::ThirdPrimary, "切换到第 3 个主入口", &["secondary-3"]),
        (Shortcut::FourthPrimary, "切换到第 4 个主入口", &["secondary-4"]),
        (Shortcut::FifthPrimary, "切换到第 5 个主入口", &["secondary-5"]),
        (Shortcut::SixthPrimary, "切换到第 6 个主入口", &["secondary-6"]),
        (Shortcut::SeventhPrimary, "切换到第 7 个主入口", &["secondary-7"]),
        (Shortcut::EighthPrimary, "切换到第 8 个主入口", &["secondary-8"]),
        (Shortcut::NinthPrimary, "切换到第 9 个主入口", &["secondary-9"]),
    ];
}

impl Shortcut {
    /// Locking interactive controls never takes away the way out of the
    /// player. A host may support a subset of these commands.
    pub fn allowed_while_locked(self) -> bool {
        matches!(self, Self::Lock | Self::Fullscreen | Self::Screenshot)
    }

    pub fn primary_index(self) -> Option<usize> {
        app::PRIMARY.iter().position(|spec| spec.0 == self)
    }
}

pub fn keys<'a>(
    bindings: &'a std::collections::BTreeMap<Shortcut, Option<String>>,
    action: Shortcut,
    defaults: &'a [&str],
    same: impl Fn(&str, &str) -> bool + 'a,
) -> impl Iterator<Item = &'a str> {
    let custom = bindings.get(&action);
    let defaults = if custom.is_some() { &[] } else { defaults };
    let custom = custom.and_then(|key| key.as_deref());
    custom.into_iter().chain(
        defaults
            .iter()
            .copied()
            .filter(move |key| !bindings.values().flatten().any(|custom| same(custom, key))),
    )
}

pub fn default_player(key: &str) -> Option<Shortcut> {
    player_shortcuts().find_map(|(action, _, keys)| keys.contains(&key).then_some(action))
}

pub fn default_app(key: &str) -> Option<Shortcut> {
    [
        app::HELP,
        app::SETTINGS,
        app::FIND,
        app::OPEN,
        app::REFRESH,
        app::TOGGLE_SIDEBAR,
    ]
    .into_iter()
    .chain(app::PRIMARY)
    .find_map(|(action, _, keys)| keys.contains(&key).then_some(action))
}

pub fn seek_fraction(key: &str) -> Option<f64> {
    PERCENT_KEYS
        .iter()
        .position(|k| *k == key)
        .map(|i| i as f64 / PERCENT_KEYS.len() as f64)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SecondaryModifier {
    Control,
    Command,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeyMatch {
    Current,
    Default,
    Partial,
}

pub struct ShortcutQuery {
    name: String,
    key: String,
    secondary: SecondaryModifier,
}

impl ShortcutQuery {
    pub fn new(text: &str, secondary: SecondaryModifier) -> Self {
        Self {
            name: text.trim().to_lowercase(),
            key: searchable_key(text, secondary),
            secondary,
        }
    }

    pub fn matches<'a>(
        &self,
        label: &str,
        keys: impl Iterator<Item = &'a str>,
        caps: &[Vec<String>],
    ) -> bool {
        self.name.is_empty()
            || label.to_lowercase().contains(&self.name)
            || self.key_match(keys, &[]).is_some()
            || (!self.key.is_empty()
                && caps
                    .iter()
                    .any(|group| searchable_key(&group.join(""), self.secondary).contains(&self.key)))
    }

    pub fn key_match<'a>(
        &self,
        keys: impl Iterator<Item = &'a str>,
        defaults: &[&str],
    ) -> Option<KeyMatch> {
        if self.key.is_empty() {
            return None;
        }
        keys.map(|key| (key, KeyMatch::Current))
            .chain(defaults.iter().map(|&key| (key, KeyMatch::Default)))
            .filter_map(|(key, kind)| {
                let key = searchable_key(key, self.secondary);
                if key == self.key {
                    Some(kind)
                } else {
                    key.contains(&self.key).then_some(KeyMatch::Partial)
                }
            })
            .min()
    }
}

fn searchable_key(text: &str, secondary: SecondaryModifier) -> String {
    let mut text = text.to_lowercase();
    for (alias, name) in [
        ("secondary", "mod"),
        ("command", "platform"),
        ("cmd", "platform"),
        ("super", "platform"),
        ("meta", "platform"),
        ("win", "platform"),
        ("control", "ctrl"),
        ("option", "alt"),
        ("⌘", "platform"),
        ("⌃", "ctrl"),
        ("⌥", "alt"),
        ("⇧", "shift"),
        ("↩", "enter"),
        ("⇥", "tab"),
        ("⌫", "backspace"),
        ("⎋", "escape"),
        ("↑", "up"),
        ("↓", "down"),
        ("←", "left"),
        ("→", "right"),
        (
            "mod",
            if secondary == SecondaryModifier::Command {
                "platform"
            } else {
                "ctrl"
            },
        ),
    ] {
        text = text.replace(alias, name);
    }
    let mut characters = text.chars().filter(|c| !c.is_whitespace()).peekable();
    let mut key = String::new();
    while let Some(c) = characters.next() {
        if !matches!(c, '+' | '-' | '–') || characters.peek().is_none() {
            key.push(c);
        }
    }
    let order = ["ctrl", "alt", "platform", "shift", "fn"];
    let mut modifiers = [false; 5];
    let mut main_key = key.as_str();
    while let Some((index, suffix)) = order
        .iter()
        .enumerate()
        .find_map(|(index, &modifier)| main_key.strip_prefix(modifier).map(|suffix| (index, suffix)))
    {
        modifiers[index] = true;
        main_key = suffix;
    }
    order
        .into_iter()
        .zip(modifiers)
        .filter_map(|(modifier, used)| used.then_some(modifier))
        .chain(std::iter::once(main_key))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_search_resolves_secondary_by_platform_and_distinguishes_rebindings() {
        use SecondaryModifier::{Command, Control};
        let query = ShortcutQuery::new("Control + F", Control);
        assert_eq!(query.key_match([SEARCH].into_iter(), &[]), Some(KeyMatch::Current));
        assert_eq!(query.key_match(["shift-x"].into_iter(), &[SEARCH]), Some(KeyMatch::Default));
        assert_eq!(query.key_match(std::iter::empty(), &[SEARCH]), Some(KeyMatch::Default));
        assert_eq!(
            ShortcutQuery::new("Ctrl+F", Command).key_match([SEARCH].into_iter(), &[]),
            None
        );
        for term in ["⌘F", "Command+F", "Mod-F"] {
            let q = ShortcutQuery::new(term, Command);
            assert_eq!(q.key_match([SEARCH].into_iter(), &[]), Some(KeyMatch::Current));
        }
        for term in ["Shift + →", "⇧→", "Shift-Right"] {
            let q = ShortcutQuery::new(term, Control);
            assert_eq!(q.key_match(["shift-right"].into_iter(), &[]), Some(KeyMatch::Current));
        }
        let q = ShortcutQuery::new("Shift+Cmd+F", Command);
        assert_eq!(q.key_match(["secondary-shift-f"].into_iter(), &[]), Some(KeyMatch::Current));
        assert_eq!(
            ShortcutQuery::new("g g", Control).key_match(["g g"].into_iter(), &[]),
            Some(KeyMatch::Current)
        );
    }

    #[test]
    fn locked_player_shortcuts_leave_only_unlock_exit_and_capture() {
        let allowed: Vec<_> = player_shortcuts()
            .map(|(action, _, _)| action)
            .filter(|action| action.allowed_while_locked())
            .collect();
        assert_eq!(allowed, [Shortcut::Fullscreen, Shortcut::Screenshot, Shortcut::Lock]);
    }

    #[test]
    fn default_keys_and_primary_positions_are_unambiguous() {
        for (action, _, keys) in player_shortcuts() {
            for key in keys {
                assert_eq!(default_player(key), Some(action));
            }
        }
        for (index, (action, _, keys)) in app::PRIMARY.into_iter().enumerate() {
            assert_eq!(action.primary_index(), Some(index));
            assert_eq!(default_app(keys[0]), Some(action));
        }
        assert_eq!(default_player("shift-q"), Some(Shortcut::Quality));
        assert_eq!(default_player("b"), Some(Shortcut::PlayerSidebar));
        assert_eq!(default_player("M"), None);
        assert_eq!(default_app("secondary-f"), Some(Shortcut::Search));
        assert_eq!(default_app("secondary-b"), Some(Shortcut::ToggleSidebar));
        assert_eq!(default_app("f"), None);
        assert_eq!(seek_fraction("0"), Some(0.));
        assert_eq!(seek_fraction("9"), Some(0.9));
        assert_eq!(seek_fraction("10"), None);
    }
}
