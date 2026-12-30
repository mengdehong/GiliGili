use media_core::playback::SubtitleOptions;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CaptionStyle {
    pub weight: u16,
    pub outline: u16,
    pub opacity: u16,
    pub side_margin: u16,
    pub bottom_margin: u16,
}

impl Default for CaptionStyle {
    fn default() -> Self {
        Self {
            weight: 600,
            outline: 1,
            opacity: 35,
            side_margin: 5,
            bottom_margin: 0,
        }
    }
}

impl CaptionStyle {
    pub const WEIGHTS: [u16; 9] = [100, 200, 300, 400, 500, 600, 700, 800, 900];
    pub const OPACITIES: [u16; 9] = [0, 15, 25, 35, 50, 65, 78, 90, SubtitleOptions::MAX_OPACITY];
    pub const SIDE_MARGINS: [u16; 6] = [2, 5, 8, 12, 16, 20];
    pub const BOTTOM_MARGINS: [u16; 7] = [0, 2, 4, 6, 8, 10, 15];

    pub(super) fn normalize(&mut self) {
        let default = Self::default();
        if !Self::WEIGHTS.contains(&self.weight) {
            self.weight = default.weight;
        }
        self.outline = self.outline.min(SubtitleOptions::MAX_OUTLINE);
        if !Self::OPACITIES.contains(&self.opacity) {
            self.opacity = default.opacity;
        }
        if !Self::SIDE_MARGINS.contains(&self.side_margin) {
            self.side_margin = default.side_margin;
        }
        if !Self::BOTTOM_MARGINS.contains(&self.bottom_margin) {
            self.bottom_margin = default.bottom_margin;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scales {
    pub window: u16,
    pub fullscreen: Option<u16>,
}

impl Scales {
    pub fn current(self, fullscreen: bool) -> u16 {
        if fullscreen {
            self.fullscreen.unwrap_or(self.window)
        } else {
            self.window
        }
    }

    pub fn set(&mut self, fullscreen: bool, scale: u16) {
        if fullscreen {
            self.fullscreen = Some(scale);
        } else {
            self.window = scale;
        }
    }
}

impl crate::Client {
    pub async fn save_caption_position(&self, percent: u8) -> Result<(), app_core::RequestError> {
        let state = self.preferences.clone();
        let store = self.store.clone();
        self.write(move |_| {
            let mut latest = state.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let position = super::CaptionPosition::Custom(percent.min(100));
            if !latest.drag_captions || latest.caption_position == position {
                return Ok(());
            }
            latest.caption_position = position;
            latest.save_to(store.as_ref())?;
            *state.lock().unwrap_or_else(|e| e.into_inner()) = latest;
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullscreen_follows_the_window_until_it_is_customized() {
        let mut scales = Scales {
            window: 120,
            fullscreen: None,
        };
        assert_eq!(scales.current(true), 120);
        scales.set(true, 140);
        scales.set(false, 80);
        assert_eq!(scales.current(false), 80);
        assert_eq!(scales.current(true), 140);
    }
}
