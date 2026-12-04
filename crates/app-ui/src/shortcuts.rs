use std::{collections::BTreeMap, mem};

use gpui_kit::{Action, App, KeyBinding, KeyBindingContextPredicate, Keystroke, OperatingSystem};
use serde::{Deserialize, Serialize};

use crate::{
    Back, CurrentSettings, Dismiss, FocusSettingsSearch, Forward, NavigatePrimary, NewWindow, Quit,
    Search, ToggleSidebar, navigation::PrimaryNavigationPosition,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Shortcut {
    PlayPause,
    Fullscreen,
    InAppFullscreen,
    Theater,
    VolumeUp,
    VolumeDown,
    SeekBackward,
    SeekForward,
    RateDown,
    RateUp,
    RateNormal,
    RateDouble,
    Danmaku,
    Mute,
    Pip,
    Screenshot,
    Rotate,
    Repeat,
    Stats,
    CopyTimeLink,
    Lock,
    SkipOrCompose,
    Coin,
    Favorite,
    WatchLater,
    Follow,
    PreviousEpisode,
    NextEpisode,
    TripleOrRefresh,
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
    NewWindow,
    ToggleSidebar,
    Quit,
    RefreshRecommendations,
}

type ShortcutSpec = (Shortcut, &'static str, &'static [&'static str]);

pub(crate) const THEATER_KEYS: &[&str] = &["t"];

pub(crate) const PLAYER: &[ShortcutSpec] = &[
    (Shortcut::PlayPause, "播放／暂停", &["space"]),
    (Shortcut::Fullscreen, "切换全屏", &["f"]),
    (Shortcut::InAppFullscreen, "切换应用内全屏", &["shift-f"]),
    (Shortcut::Theater, "切换影院模式", THEATER_KEYS),
    (Shortcut::VolumeUp, "提高音量（可长按）", &["up"]),
    (Shortcut::VolumeDown, "降低音量（可长按）", &["down"]),
    (Shortcut::SeekBackward, "回退（可长按）", &["left"]),
    (Shortcut::SeekForward, "快进（长按临时加速）", &["right"]),
    (Shortcut::RateDown, "降低倍速", &[","]),
    (Shortcut::RateUp, "提高倍速", &["."]),
    (Shortcut::RateNormal, "切换到 1 倍速", &["shift-1"]),
    (Shortcut::RateDouble, "切换到 2 倍速", &["shift-2"]),
    (Shortcut::Danmaku, "切换弹幕", &["d"]),
    (Shortcut::Mute, "切换静音", &["m"]),
    (Shortcut::Pip, "切换画中画", &["p"]),
    (Shortcut::Screenshot, "截图／保存截图", &["s"]),
    (Shortcut::Rotate, "顺时针旋转画面", &["shift-r"]),
    (Shortcut::Repeat, "切换单集循环", &["shift-l"]),
    (Shortcut::Stats, "视频统计信息", &["shift-i"]),
    (Shortcut::CopyTimeLink, "复制当前时间点链接", &["shift-c"]),
    (Shortcut::Lock, "锁定或解锁全屏／画中画控件", &["l"]),
    (
        Shortcut::SkipOrCompose,
        "跳过片段／编辑弹幕／保存截图",
        &["enter"],
    ),
    (Shortcut::Coin, "投币", &["w"]),
    (Shortcut::Favorite, "收藏", &["e"]),
    (Shortcut::WatchLater, "稍后再看", &["v"]),
    (Shortcut::Follow, "切换关注", &["g"]),
    (Shortcut::PreviousEpisode, "上一集", &["["]),
    (Shortcut::NextEpisode, "下一集", &["]"]),
    (Shortcut::TripleOrRefresh, "三连／刷新直播", &["q", "r"]),
];

macro_rules! command_key {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

const QUIT: &str = if cfg!(target_os = "macos") {
    "cmd-q"
} else {
    "ctrl-q"
};
const SEARCH: &str = command_key!("f");
pub(crate) const SETTINGS_SEARCH: &str = SEARCH;
pub(crate) const PLAYER_SETTINGS: &str = command_key!(",");
const NEW_WINDOW: &str = if cfg!(target_os = "macos") {
    "cmd-n"
} else {
    "ctrl-n"
};
const TOGGLE_SIDEBAR: &str = if cfg!(target_os = "macos") {
    "cmd-\\"
} else {
    "ctrl-\\"
};
pub(crate) const DISMISS: &str = "escape";

pub(crate) const RESERVED: &[(&str, &str)] = &[
    ("搜索设置", SETTINGS_SEARCH),
    ("打开全部播放器设置", PLAYER_SETTINGS),
    ("关闭当前面板／返回", DISMISS),
    ("下一个控件", "tab"),
    ("上一个控件", "shift-tab"),
    (
        "复制",
        if cfg!(target_os = "macos") {
            "cmd-c"
        } else {
            "ctrl-c"
        },
    ),
];

struct ApplicationShortcut {
    spec: ShortcutSpec,
    action: fn() -> Box<dyn Action>,
    global: bool,
}

const APPLICATION: &[ApplicationShortcut] = &[
    ApplicationShortcut {
        spec: (Shortcut::Back, "后退", &["alt-left"]),
        action: || Box::new(Back),
        global: false,
    },
    ApplicationShortcut {
        spec: (Shortcut::Forward, "前进", &["alt-right"]),
        action: || Box::new(Forward),
        global: false,
    },
    ApplicationShortcut {
        spec: (Shortcut::Search, "搜索", &[SEARCH]),
        action: || Box::new(Search),
        global: false,
    },
    ApplicationShortcut {
        spec: (
            Shortcut::FirstPrimary,
            "切换到第 1 个主入口",
            &[command_key!("1")],
        ),
        action: || Box::new(NavigatePrimary(PrimaryNavigationPosition::First)),
        global: false,
    },
    ApplicationShortcut {
        spec: (
            Shortcut::SecondPrimary,
            "切换到第 2 个主入口",
            &[command_key!("2")],
        ),
        action: || Box::new(NavigatePrimary(PrimaryNavigationPosition::Second)),
        global: false,
    },
    ApplicationShortcut {
        spec: (
            Shortcut::ThirdPrimary,
            "切换到第 3 个主入口",
            &[command_key!("3")],
        ),
        action: || Box::new(NavigatePrimary(PrimaryNavigationPosition::Third)),
        global: false,
    },
    ApplicationShortcut {
        spec: (
            Shortcut::FourthPrimary,
            "切换到第 4 个主入口",
            &[command_key!("4")],
        ),
        action: || Box::new(NavigatePrimary(PrimaryNavigationPosition::Fourth)),
        global: false,
    },
    ApplicationShortcut {
        spec: (Shortcut::NewWindow, "新窗口", &[NEW_WINDOW]),
        action: || Box::new(NewWindow),
        global: false,
    },
    ApplicationShortcut {
        spec: (Shortcut::ToggleSidebar, "展开／收起侧栏", &[TOGGLE_SIDEBAR]),
        action: || Box::new(ToggleSidebar),
        global: false,
    },
    ApplicationShortcut {
        spec: (Shortcut::Quit, "退出应用", &[QUIT]),
        action: || Box::new(Quit),
        global: true,
    },
    #[cfg(target_os = "macos")]
    ApplicationShortcut {
        spec: (Shortcut::RefreshRecommendations, "刷新首页推荐", &["cmd-r"]),
        action: || Box::new(crate::RefreshRecommendations),
        global: false,
    },
];

pub(crate) fn application_shortcuts() -> impl Iterator<Item = ShortcutSpec> {
    APPLICATION.iter().map(|shortcut| shortcut.spec)
}

pub(crate) fn bind_application_keys(cx: &mut App) {
    use crate::settings_view::{OpenSettings, Section};

    let player_settings = OpenSettings(Section::Playback);
    let app = &*cx;
    let bindings = &app.global::<CurrentSettings>().0.shortcuts;
    let actions = APPLICATION
        .iter()
        .map(|shortcut| (shortcut.action)())
        .collect::<Vec<_>>();
    let retained = cx
        .key_bindings()
        .borrow()
        .bindings()
        .filter(|binding| {
            !actions
                .iter()
                .any(|action| binding.action().partial_eq(action.as_ref()))
                && !binding.action().partial_eq(&FocusSettingsSearch)
                && !binding.action().partial_eq(&player_settings)
        })
        .cloned()
        .collect::<Vec<_>>();
    let keys = APPLICATION
        .iter()
        .flat_map(|shortcut| {
            let (action, _, defaults) = shortcut.spec;
            let context = match (shortcut.global, bindings.0.contains_key(&action)) {
                (true, false) => None,
                (false, false) => Some("GiliGili"),
                (true, true) => Some("!Input"),
                (false, true) => Some("GiliGili && !Input"),
            };
            let context =
                context.map(|context| KeyBindingContextPredicate::parse(context).unwrap().into());
            bindings
                .keys(action, defaults)
                .flat_map(native_binding_keys)
                .map(move |key| {
                    KeyBinding::load(&key, (shortcut.action)(), context.clone(), false, None, app)
                        .expect("快捷键已通过验证")
                })
        })
        .collect::<Vec<_>>();
    cx.clear_key_bindings();
    cx.bind_keys(retained.into_iter().chain(keys).chain([
        KeyBinding::new(SETTINGS_SEARCH, FocusSettingsSearch, Some("Settings")),
        KeyBinding::new(PLAYER_SETTINGS, player_settings, Some("GiliGili")),
    ]));
}

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(DISMISS, Dismiss, Some("GiliGili"))]);
    bind_application_keys(cx);
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(transparent)]
pub(crate) struct ShortcutBindings(BTreeMap<Shortcut, String>);

impl ShortcutBindings {
    pub(crate) fn keys<'a>(
        &'a self,
        action: Shortcut,
        defaults: &'a [&str],
    ) -> impl Iterator<Item = &'a str> {
        let custom = self.0.get(&action).map(String::as_str);
        let defaults = if custom.is_some() { &[] } else { defaults };
        custom.into_iter().chain(defaults.iter().copied())
    }

    pub(crate) fn resolve(event: &Keystroke, cx: &App) -> Option<Shortcut> {
        let key = canonical_key(event)?;
        let bindings = &cx.global::<CurrentSettings>().0.shortcuts;
        PLAYER.iter().find_map(|&(action, _, defaults)| {
            bindings
                .keys(action, defaults)
                .any(|bound| bound == key)
                .then_some(action)
        })
    }

    pub(crate) fn conflict(&self, action: Shortcut, key: &str) -> Option<&'static str> {
        RESERVED
            .iter()
            .find_map(|&(label, reserved)| {
                (reserved == key && (action != Shortcut::Search || key != SETTINGS_SEARCH))
                    .then_some(label)
            })
            .or_else(|| {
                PLAYER
                    .iter()
                    .copied()
                    .chain(application_shortcuts())
                    .find_map(|(other, label, defaults)| {
                        (other != action && self.keys(other, defaults).any(|bound| bound == key))
                            .then_some(label)
                    })
            })
            .or_else(|| {
                (matches!(key, "space" | "enter")
                    && application_shortcuts().any(|(other, _, _)| other == action))
                .then_some("激活当前控件")
            })
    }

    pub(crate) fn assign(&mut self, action: Shortcut, key: String) {
        self.0.insert(action, key);
    }

    pub(crate) fn is_default(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn application_changed(&self, previous: &Self) -> bool {
        application_shortcuts().any(|(action, _, _)| self.0.get(&action) != previous.0.get(&action))
    }

    pub(crate) fn normalize(&mut self) {
        self.0 = mem::take(&mut self.0)
            .into_iter()
            .filter_map(|(action, raw)| {
                let key =
                    canonical_key(&Keystroke::parse_with_os(&raw, OperatingSystem::Mac).ok()?)?;
                Some((action, key))
            })
            .collect();
        while let Some(action) = self
            .0
            .iter()
            .find_map(|(&action, key)| self.conflict(action, key).is_some().then_some(action))
        {
            self.0.remove(&action);
        }
    }
}

pub(crate) fn display_key(key: &str, os: OperatingSystem) -> String {
    Keystroke::parse_with_os(key, OperatingSystem::Mac)
        .map(|stroke| stroke.display(os).to_string())
        .unwrap_or_else(|_| key.to_owned())
}

pub(crate) fn canonical_key(event: &Keystroke) -> Option<String> {
    if event.is_modifier_key() || event.key.is_empty() || event.key.contains(char::is_whitespace) {
        return None;
    }
    let name = key_name(event);
    let alias = SHIFTED_DEFAULTS
        .iter()
        .find_map(|&(symbol, number)| (name == symbol).then_some(number));
    let mut key = Keystroke {
        key: alias.unwrap_or(name).to_owned(),
        modifiers: event.modifiers,
        key_char: None,
    };
    key.modifiers.shift |= alias.is_some();
    Some(key.unparse(OperatingSystem::Mac))
}

const SHIFTED_DEFAULTS: &[(&str, &str)] = &[("!", "1"), ("@", "2")];

fn native_binding_keys(key: &str) -> impl Iterator<Item = String> {
    let alias = Keystroke::parse_with_os(key, OperatingSystem::Mac)
        .ok()
        .and_then(|mut stroke| {
            if !stroke.modifiers.shift {
                return None;
            }
            let symbol = SHIFTED_DEFAULTS
                .iter()
                .find_map(|&(symbol, number)| (stroke.key == number).then_some(symbol))?;
            stroke.key = symbol.to_owned();
            stroke.modifiers.shift = false;
            Some(stroke.unparse(OperatingSystem::Mac))
        });
    std::iter::once(key.to_owned()).chain(alias)
}

fn key_name(event: &Keystroke) -> &str {
    match event.key.as_str() {
        "comma" => ",",
        "period" => ".",
        "bracketleft" => "[",
        "bracketright" => "]",
        key => key,
    }
}

pub(crate) fn release_key(event: &Keystroke) -> &str {
    match key_name(event) {
        "!" => "1",
        "@" => "2",
        "#" => "3",
        "$" => "4",
        "%" => "5",
        "^" => "6",
        "&" => "7",
        "*" => "8",
        "(" => "9",
        ")" => "0",
        "<" => ",",
        ">" => ".",
        "{" => "[",
        "}" => "]",
        ":" => ";",
        "\"" => "'",
        "?" => "/",
        "_" => "-",
        "+" => "=",
        "~" => "`",
        "|" => "\\",
        key => key,
    }
}

pub(crate) fn dismiss_key(event: &Keystroke) -> bool {
    event.key == DISMISS && !event.modifiers.modified()
}
