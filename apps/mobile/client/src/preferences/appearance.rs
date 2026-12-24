use serde::{Deserialize, Serialize};

mod assets;
pub use assets::{EDGE, FONT_LIMIT, Import, Local, Picture};
pub use ui_model::design::theme::{AccentChoice, AppearanceMode, DarkTheme, LightTheme};

pub const FONT_SCALES: &[u16] = &[85, 90, 95, 100, 105, 110, 115, 120, 125];

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub mode: AppearanceMode,
    pub light: LightTheme,
    pub dark: DarkTheme,
    pub accent: AccentChoice,
    pub font_scale: Option<u16>,
    pub source: Source,
    pub seed: Option<[u8; 3]>,
    pub backdrop: Backdrop,
}

impl Appearance {
    pub fn active_seed(self, local: Local) -> Option<[u8; 3]> {
        match self.source {
            Source::Preset => None,
            Source::Generated => self.seed,
            Source::Wallpaper => local.seed(),
        }
    }

    pub(super) fn normalize(&mut self, local: Local) {
        if self.active_seed(local).is_none() {
            self.source = Source::Preset;
        }
        self.backdrop.normalize();
        if !LightTheme::ALL.contains(&self.light) {
            self.light = LightTheme::default();
        }
        if !DarkTheme::ALL.contains(&self.dark) {
            self.dark = DarkTheme::default();
        }
        self.font_scale = self.font_scale.filter(|s| FONT_SCALES.contains(s));
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    #[default]
    Preset,
    Generated,
    Wallpaper,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::Preset => "预设",
            Self::Generated => "主色生成",
            Self::Wallpaper => "跟随壁纸",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Backdrop {
    pub blur: u8,
    pub mask: u8,
    pub surface: u8,
    pub chrome: u8,
}

impl Default for Backdrop {
    fn default() -> Self {
        Self {
            blur: 8,
            mask: 75,
            surface: 85,
            chrome: 90,
        }
    }
}

impl Backdrop {
    pub const BLUR: [u8; 6] = [0, 4, 8, 12, 16, 24];
    pub const MASK: [u8; 7] = [65, 70, 75, 80, 85, 90, 95];
    pub const OPACITY: [u8; 7] = [70, 75, 80, 85, 90, 95, 100];

    fn normalize(&mut self) {
        let defaults = Self::default();
        if !Self::BLUR.contains(&self.blur) {
            self.blur = defaults.blur;
        }
        if !Self::MASK.contains(&self.mask) {
            self.mask = defaults.mask;
        }
        if !Self::OPACITY.contains(&self.surface) {
            self.surface = defaults.surface;
        }
        if !Self::OPACITY.contains(&self.chrome) {
            self.chrome = defaults.chrome;
        }
    }
}
