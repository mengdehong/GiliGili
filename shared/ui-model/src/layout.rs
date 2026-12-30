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

        let saved = serde_json::to_value(widths)?;
        let restored: SidebarWidths = serde_json::from_value(saved)?;
        assert_eq!(restored, widths);
        Ok(())
    }

    mod property_tests {
        use super::*;
        use proptest::prelude::*;

        fn arb_surface() -> impl Strategy<Value = PlaybackSurface> {
            prop_oneof![
                Just(PlaybackSurface::Video),
                Just(PlaybackSurface::Bangumi),
                Just(PlaybackSurface::Live),
            ]
        }

        fn arb_layout() -> impl Strategy<Value = PlaybackLayout> {
            prop_oneof![Just(PlaybackLayout::Standard), Just(PlaybackLayout::Theater)]
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 96,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn sidebar_widths_normalize_is_idempotent_and_toggle_flips_navigation(
                navigation in prop::option::of(any::<u16>()),
                detail in prop::option::of(any::<u16>()),
                fullscreen in prop::option::of(any::<u16>()),
            ) {
                let mut widths = SidebarWidths { navigation, detail, fullscreen };
                widths.normalize();
                let once = widths;
                widths.normalize();
                prop_assert_eq!(widths, once);

                if let Some(nav) = widths.navigation {
                    prop_assert!((SidebarWidths::RAIL_MIN..=SidebarWidths::RAIL_MAX).contains(&nav));
                }
                if let Some(det) = widths.detail {
                    prop_assert!(
                        (design::PLAYER_SIDEBAR_MIN..=design::PLAYER_SIDEBAR_MAX)
                            .contains(&f32::from(det))
                    );
                }
                if let Some(full) = widths.fullscreen {
                    prop_assert!(
                        (design::PLAYER_DRAWER_MIN..=design::PLAYER_DRAWER_MAX).contains(&full)
                    );
                }

                let was_expanded = widths.is_navigation_expanded();
                let toggled = widths.toggle_navigation();
                prop_assert_eq!(toggled, widths.navigation);
                prop_assert_eq!(widths.is_navigation_expanded(), !was_expanded);
                let toggled_back = widths.toggle_navigation();
                prop_assert_eq!(toggled_back, widths.navigation);
                prop_assert_eq!(widths.is_navigation_expanded(), was_expanded);
            }

            #[test]
            fn playback_layouts_updates_only_the_targeted_surface(
                video in arb_layout(),
                bangumi in arb_layout(),
                live in arb_layout(),
                surface in arb_surface(),
                theater in any::<bool>(),
            ) {
                let initial = PlaybackLayouts { video, bangumi, live };
                let mut updated = initial;
                updated.set_theater(surface, theater);
                prop_assert_eq!(updated.is_theater(surface), theater);
                for other in [PlaybackSurface::Video, PlaybackSurface::Bangumi, PlaybackSurface::Live] {
                    if other != surface {
                        prop_assert_eq!(updated.get(other), initial.get(other));
                    }
                }
            }
        }
    }
}
