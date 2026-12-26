use serde::{Deserialize, Serialize};

use crate::design;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackLayout {
    #[default]
    Standard,
    Theater,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackSurface {
    Video,
    Bangumi,
    Live,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct PlaybackLayouts {
    pub video: PlaybackLayout,
    pub bangumi: PlaybackLayout,
    pub live: PlaybackLayout,
}

impl PlaybackLayouts {
    pub fn get(self, surface: PlaybackSurface) -> PlaybackLayout {
        match surface {
            PlaybackSurface::Video => self.video,
            PlaybackSurface::Bangumi => self.bangumi,
            PlaybackSurface::Live => self.live,
        }
    }

    pub fn set(&mut self, surface: PlaybackSurface, layout: PlaybackLayout) {
        match surface {
            PlaybackSurface::Video => self.video = layout,
            PlaybackSurface::Bangumi => self.bangumi = layout,
            PlaybackSurface::Live => self.live = layout,
        }
    }

    pub fn is_theater(self, surface: PlaybackSurface) -> bool {
        self.get(surface) == PlaybackLayout::Theater
    }

    pub fn set_theater(&mut self, surface: PlaybackSurface, theater: bool) {
        self.set(
            surface,
            if theater {
                PlaybackLayout::Theater
            } else {
                PlaybackLayout::Standard
            },
        );
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SidebarWidths {
    pub navigation: Option<u16>,
    pub detail: Option<u16>,
    pub fullscreen: Option<u16>,
}

impl SidebarWidths {
    pub const RAIL_MIN: u16 = design::RAIL_EXPANDED_MIN;
    pub const RAIL_DEFAULT: u16 = design::RAIL_EXPANDED_DEFAULT;
    pub const RAIL_MAX: u16 = design::RAIL_EXPANDED_MAX;

    pub fn normalize(&mut self) {
        self.navigation = self
            .navigation
            .filter(|w| (Self::RAIL_MIN..=Self::RAIL_MAX).contains(w));
        self.detail = self.detail.filter(|&w| {
            (design::PLAYER_SIDEBAR_MIN..=design::PLAYER_SIDEBAR_MAX).contains(&f32::from(w))
        });
        self.fullscreen = self
            .fullscreen
            .filter(|w| (design::PLAYER_DRAWER_MIN..=design::PLAYER_DRAWER_MAX).contains(w));
    }

    pub fn is_navigation_expanded(self) -> bool {
        self.navigation
            .is_some_and(|w| (Self::RAIL_MIN..=Self::RAIL_MAX).contains(&w))
    }

    pub fn toggle_navigation(&mut self) -> Option<u16> {
        self.navigation = if self.is_navigation_expanded() {
            None
        } else {
            Some(Self::RAIL_DEFAULT)
        };
        self.navigation
    }

    pub fn drawer_limit(viewport: f32) -> f32 {
        (viewport * 0.5).min(f32::from(design::PLAYER_DRAWER_MAX))
    }

    pub fn can_resize_drawer(viewport: f32) -> bool {
        Self::drawer_limit(viewport).floor() > f32::from(design::PLAYER_DRAWER_MIN)
    }

    pub fn fullscreen_width(self, viewport: f32, default: f32) -> f32 {
        let preferred = self.fullscreen.map_or(default, f32::from);
        preferred.min(Self::drawer_limit(viewport))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_layouts_round_trip_and_match_desktop_schema() -> Result<(), serde_json::Error> {
        let mut layouts: PlaybackLayouts = serde_json::from_str("{}")?;
        assert_eq!(layouts, PlaybackLayouts::default());
        assert!(!layouts.is_theater(PlaybackSurface::Video));

        layouts.set_theater(PlaybackSurface::Video, true);
        layouts.set_theater(PlaybackSurface::Live, true);
        let value = serde_json::to_value(layouts)?;
        assert_eq!(
            value,
            serde_json::json!({
                "video": "theater",
                "bangumi": "standard",
                "live": "theater"
            })
        );
        let restored: PlaybackLayouts = serde_json::from_value(value)?;
        assert_eq!(restored, layouts);
        assert!(restored.is_theater(PlaybackSurface::Video));
        assert!(!restored.is_theater(PlaybackSurface::Bangumi));
        assert!(restored.is_theater(PlaybackSurface::Live));
        Ok(())
    }

    #[test]
    fn sidebar_widths_normalize_toggle_and_clamp_drawer_to_viewport() -> Result<(), serde_json::Error> {
        let mut widths = SidebarWidths {
            navigation: Some(80),
            detail: Some(360),
            fullscreen: Some(700),
        };
        widths.normalize();
        assert_eq!(
            widths,
            SidebarWidths {
                navigation: None,
                detail: Some(360),
                fullscreen: None,
            }
        );
        assert!(!widths.is_navigation_expanded());
        assert_eq!(widths.toggle_navigation(), Some(SidebarWidths::RAIL_DEFAULT));
        assert!(widths.is_navigation_expanded());
        assert_eq!(widths.toggle_navigation(), None);
        assert!(!widths.is_navigation_expanded());

        widths.fullscreen = Some(480);
        assert_eq!(widths.fullscreen_width(640., 360.), 320.);
        assert_eq!(widths.fullscreen_width(1280., 360.), 480.);
        assert!(!SidebarWidths::can_resize_drawer(640.));
        assert!(SidebarWidths::can_resize_drawer(900.));

        let saved = serde_json::to_value(widths)?;
        let restored: SidebarWidths = serde_json::from_value(saved)?;
        assert_eq!(restored, widths);
        Ok(())
    }
}
