use serde::{Deserialize, Serialize};

use ui_model::design::theme::wallpaper;

mod assets;
pub use assets::{Asset, EDGE, FONT_LIMIT, Import, Local, Picture, Slot};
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface: Option<u8>,
    pub chrome: u8,
}

impl Default for Backdrop {
    fn default() -> Self {
        Self {
            blur: wallpaper::DEFAULT_BLUR,
            mask: wallpaper::DEFAULT_MASK,
            surface: None,
            chrome: wallpaper::DEFAULT_CHROME_OPACITY,
        }
    }
}

impl Backdrop {
    fn normalize(&mut self) {
        self.blur = self.blur.min(*wallpaper::BLUR.end());
        self.mask = self.mask.min(*wallpaper::MASK.end());
        self.surface = self.surface.map(|v| v.min(*wallpaper::OPACITY.end()));
        self.chrome = self.chrome.min(*wallpaper::OPACITY.end());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::Preferences;
    use image::{ImageFormat, Rgba, RgbaImage};
    use std::io::Cursor;

    fn image(width: u32, color: [u8; 4]) -> image::ImageResult<Vec<u8>> {
        let mut data = Cursor::new(Vec::new());
        RgbaImage::from_pixel(width, 4, Rgba(color)).write_to(&mut data, ImageFormat::Png)?;
        Ok(data.into_inner())
    }

    #[test]
    fn wallpaper_import_rejects_large_invalid_files_and_handles_transparency()
    -> image::ImageResult<()> {
        assert!(Import::wallpaper(&[]).is_err());
        assert!(Import::wallpaper(&[1, 2, 3]).is_err());
        assert!(Import::wallpaper(&image(EDGE + 1, [0; 4])?).is_err());
        assert!(Import::font(b"broken", |_| true).is_err());
        assert!(Import::font(b"OTTOjunk", |_| false).is_err());
        Ok(())
    }

    #[test]
    fn wallpaper_preserves_existing_overrides_and_clamps_the_old_mask_limit() {
        let prefs: Preferences = serde_json::from_str(
            r#"{"appearance":{"backdrop":{"blur":8,"mask":95,"surface":85,"chrome":90}}}"#,
        )
        .unwrap();
        let effect = prefs.normalized().appearance.backdrop;
        assert_eq!(effect.blur, 8);
        assert_eq!(effect.mask, 90);
        assert_eq!(effect.surface, Some(85));
        assert_eq!(effect.chrome, 90);
    }
}
