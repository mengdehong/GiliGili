use serde::{Deserialize, Serialize};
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
}

impl Appearance {
    pub(super) fn normalize(&mut self) {
        if !LightTheme::ALL.contains(&self.light) {
            self.light = LightTheme::default();
        }
        if !DarkTheme::ALL.contains(&self.dark) {
            self.dark = DarkTheme::default();
        }
        self.font_scale = self.font_scale.filter(|s| FONT_SCALES.contains(s));
    }
}
