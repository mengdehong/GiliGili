use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitlePolicy {
    #[default]
    Off,
    PreferManual,
    SkipAutomatic,
    WhenMuted,
}

impl SubtitlePolicy {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::Off, "默认关闭"),
        (Self::PreferManual, "优先非 AI 字幕"),
        (Self::SkipAutomatic, "跳过 AI 字幕"),
        (Self::WhenMuted, "仅静音时允许 AI 字幕"),
    ];

    pub fn select(self, automatic: impl IntoIterator<Item = bool>, muted: bool) -> Option<usize> {
        if self == Self::Off {
            return None;
        }
        let mut tracks = automatic.into_iter();
        let first = tracks.next()?;
        if !first {
            return Some(0);
        }
        tracks
            .position(|automatic| !automatic)
            .map(|index| index + 1)
            .or_else(|| {
                (self == Self::PreferManual || self == Self::WhenMuted && muted).then_some(0)
            })
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SubtitleOptions {
    pub policy: SubtitlePolicy,
    pub window_size: u16,
    pub fullscreen_size: u16,
    pub weight: u16,
    pub outline: u16,
    pub opacity: u16,
    pub side_margin: u16,
    pub bottom_margin: u16,
    pub draggable: bool,
}

impl Default for SubtitleOptions {
    fn default() -> Self {
        Self {
            policy: SubtitlePolicy::Off,
            window_size: 20,
            fullscreen_size: 32,
            weight: 600,
            outline: 1,
            opacity: 35,
            side_margin: 30,
            bottom_margin: 24,
            draggable: false,
        }
    }
}

impl SubtitleOptions {
    pub const MAX_MARGIN: u16 = 200;

    pub(super) fn normalize(&mut self) {
        self.window_size = self.window_size.clamp(10, 64);
        self.fullscreen_size = self.fullscreen_size.clamp(10, 96);
        self.weight = self.weight.clamp(100, 900);
        self.outline = self.outline.min(4);
        self.opacity = self.opacity.min(100);
        self.side_margin = self.side_margin.min(Self::MAX_MARGIN);
        self.bottom_margin = self.bottom_margin.min(Self::MAX_MARGIN);
    }
}
