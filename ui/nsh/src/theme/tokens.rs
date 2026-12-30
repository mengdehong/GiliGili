pub use ui_nsh_widgets::tokens::*;
pub mod player {
    use nsh_core::prelude::{Rgba, rgb};
    pub use ui_nsh_widgets::tokens::player::*;

    pub use ui_model::design::player::{BORDER, CANVAS, HOVER, INK, PRESSED, STRIP, TRACK};
    pub const MUTED: u32 = 0xa8b2bf;
    /// Cover duration badge backing.
    pub const COVER_BADGE: u32 = ui_model::design::COVER_TIME >> 8;
    pub const COVER_BADGE_ALPHA: f32 = (ui_model::design::COVER_TIME & 255) as f32 / 255.;
    /// Deep edge opacity for top/bottom video scrims so white text stays crisp over white frames.
    pub const HUD_BAR_ALPHA: f32 = 0.83;
    /// Backward-compatible alias for [`TV_DRAWER_ALPHA`].
    pub const DRAWER_ALPHA: f32 = TV_DRAWER_ALPHA;
    /// Floating circular overlay button fill (`rgba(15, 18, 22, 0.76)`).
    pub const FLOATING_BTN_BG: u32 = 0x0f1216;
    pub const FLOATING_BTN_ALPHA: f32 = 0.76;

    /// Translucent obsidian fill for floating overlay buttons (`rgba(15, 18, 22, 0.76)`).
    pub fn floating_btn_bg() -> Rgba {
        rgb(FLOATING_BTN_BG).opacity(FLOATING_BTN_ALPHA)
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

        use ui_model::motion as model;
        use ui_nsh_widgets::tokens::motion as nsh;
        assert_eq!(nsh::CHEVRON_TURN_MS, model::CHEVRON_TURN_MS as f32);
        assert_eq!(nsh::CONFIRM_POP_UP_MS, model::CONFIRM_POP_UP_MS as f32);
        assert_eq!(
            nsh::CONFIRM_POP_SETTLE_MS,
            model::CONFIRM_POP_SETTLE_MS as f32
        );
        assert_eq!(nsh::CONFIRM_POP_START_SCALE, model::CONFIRM_POP_START_SCALE);
        assert_eq!(nsh::CONFIRM_POP_PEAK_SCALE, model::CONFIRM_POP_PEAK_SCALE);
        assert_eq!(
            nsh::TOGGLE_PULSE_START_SCALE,
            model::TOGGLE_PULSE_START_SCALE
        );
        assert_eq!(nsh::TOGGLE_PULSE_PEAK_SCALE, model::TOGGLE_PULSE_PEAK_SCALE);
        assert_eq!(
            nsh::TOGGLE_PULSE_UP_MS + nsh::TOGGLE_PULSE_SETTLE_MS,
            model::TOGGLE_PULSE_MS as f32
        );
        assert_eq!(
            nsh::REJECT_SHAKE_STEP_MS * 4.,
            model::REJECT_SHAKE_MS as f32
        );
        assert_eq!(nsh::REJECT_SHAKE_PX, model::REJECT_SHAKE_PX);
    }
}
