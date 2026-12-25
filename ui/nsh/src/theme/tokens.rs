pub use ui_nsh_widgets::tokens::*;
pub mod player {
    use nsh_core::prelude::{Rgba, rgb};
    pub use ui_nsh_widgets::tokens::player::*;

    pub use ui_model::design::player::{BORDER, CANVAS, HOVER, INK, PRESSED, STRIP, TRACK};
    pub const MUTED: u32 = 0xa8b2bf;
    pub const BUFFERED: u32 = 0x677180;
    /// Cover duration badge backing.
    pub const COVER_BADGE: u32 = ui_model::design::COVER_TIME >> 8;
    pub const COVER_BADGE_ALPHA: f32 = (ui_model::design::COVER_TIME & 255) as f32 / 255.;
    /// Deep edge opacity for top/bottom video scrims so white text stays crisp over white frames.
    pub const HUD_BAR_ALPHA: f32 = 0.83;
    /// Smooth mid-stop opacity for multi-layer top/bottom player scrims.
    pub const HUD_SCRIM_MID_ALPHA: f32 = 0.43;
    /// Backward-compatible alias for [`TV_DRAWER_ALPHA`].
    pub const DRAWER_ALPHA: f32 = TV_DRAWER_ALPHA;
    /// Translucent subtle waveform / high-energy heatmap alpha (never an opaque cyan slab).
    pub const HEATMAP_ALPHA: f32 = 0.22;
    /// Floating circular overlay button fill (`rgba(15, 18, 22, 0.76)`).
    pub const FLOATING_BTN_BG: u32 = 0x0f1216;
    pub const FLOATING_BTN_ALPHA: f32 = 0.76;
    pub const FLOATING_BTN_BORDER_ALPHA: f32 = 0.14;

    /// Translucent obsidian fill for floating overlay buttons (`rgba(15, 18, 22, 0.76)`).
    pub fn floating_btn_bg() -> Rgba {
        rgb(FLOATING_BTN_BG).opacity(FLOATING_BTN_ALPHA)
    }

    /// Subtle white ring for floating overlay buttons (`rgba(255, 255, 255, 0.14)`).
    pub fn floating_btn_border() -> Rgba {
        rgb(0xffffff).opacity(FLOATING_BTN_BORDER_ALPHA)
    }

    /// Hover fill for floating overlay buttons.
    pub fn floating_btn_hover() -> Rgba {
        rgb(ui_model::design::POPOVER).opacity(0.86)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui_model::design;

    #[test]
    fn shared_metrics_match_design() {
        assert_eq!(TITLE_WEIGHT.0, design::TITLE_WEIGHT);
        assert_eq!(radius::SM, design::TAB_RADIUS);
        assert_eq!(TypeScale::HANDHELD.label, design::TAB_FONT);
        let desktop_tabs = ControlStyle::default().tabs();
        assert_eq!(desktop_tabs.height, design::TAB_HEIGHT);
        assert_eq!(desktop_tabs.font, design::TAB_FONT);
        assert_eq!(space::SM, design::SMALL_GAP);
        assert_eq!(space::MD, design::ITEM_GAP);
        assert_eq!(space::LG, design::GUTTER);
        assert_eq!(space::XXL, design::PAGE_INSET);
        assert_eq!(space::SETTINGS_MAX_WIDTH, design::SETTINGS_WIDTH);
        const {
            assert!(player::HEATMAP_ALPHA <= 0.25);
        }
    }
}
