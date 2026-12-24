//! Semantic design tokens for GiliGili's restrained obsidian cinema language,
//! aligned with desktop GiliGili without pulling `ui-kit` or GPUI into the mobile workspace.

use nsh_core::prelude::*;

use crate::policy::ViewingDistance;

// ---- Surface tiers (calm deep obsidian canvas) ----

/// Primary page canvas.
pub const BG: u32 = 0x0f1216;
/// Edge-to-edge navigation chrome (rail, top bar, bottom bar, drawer surface).
pub const CHROME: u32 = 0x14181e;
/// Card and grouped settings surface.
pub const SURFACE: u32 = 0x1a1f27;
/// Raised container, chip, and quick-action tile surface.
pub const RAISED: u32 = 0x212732;
/// Elevated modal / sheet / popover panel.
pub const POPOVER: u32 = 0x1e242d;
/// Pointer hover fill.
pub const HOVER: u32 = 0x262d38;
/// Active press fill.
pub const PRESSED: u32 = 0x2e3643;
/// Whisper-thin opaque hairline fallback (use [`hairline`] for translucent surfaces).
pub const BORDER: u32 = 0x252b35;
/// Translucent white hairline base color (`8–10%` alpha over obsidian).
pub const HAIRLINE_COLOR: u32 = 0xffffff;
/// Standard whisper hairline opacity (~9% white).
pub const HAIRLINE_ALPHA: f32 = 0.09;
/// Stronger subtle edge ring opacity (~14% white) for floating overlays.
pub const HAIRLINE_STRONG_ALPHA: f32 = 0.14;
/// Text input outline / scrollbar track accent.
pub const INPUT: u32 = 0x677280;

// ---- Typography & brand accent ----

/// Primary readable foreground ink.
pub const INK: u32 = 0xf0f3f7;
/// Secondary / descriptive text.
pub const MUTED: u32 = 0x9aa4b2;
/// Quiet metadata (timestamps, counts, badges).
pub const META: u32 = 0x7d8796;
/// Primary GiliGili brand accent (Dark Blue).
pub const ACCENT: u32 = 0x5ab8ff;
pub const ACCENT_HOVER: u32 = 0x6cc4ff;
pub const ACCENT_ACTIVE: u32 = 0x489bd9;
/// Whisper-soft selected list / tab surface tint (opaque fallback).
pub const SELECTION: u32 = 0x1c2f40;
/// High-contrast foreground rendered on top of solid [`ACCENT`] fills.
pub const ON_ACCENT: u32 = 0x0c1b29;

// ---- Distinct Focus Ring vs Active Toggle tokens ----

/// Crisp keyboard/remote focus outline (`2.5dp` on TV, `2dp` on pointer/keyboard).
pub const FOCUS_RING: u32 = 0x6cc4ff;
/// Gentle neutral surface lift for focused items (never a loud blue spreadsheet fill).
pub const FOCUS_SURFACE: u32 = 0x222936;
/// Backward-compatible alias for [`FOCUS_SURFACE`].
pub const FOCUS_FILL: u32 = FOCUS_SURFACE;
/// Subtle opaque fallback for an active / toggled-ON control when unfocused
/// (prefer [`active_fill_rgba`] for borderless `~13%` accent tint).
pub const ACTIVE_FILL: u32 = 0x192836;
/// Quiet border token retained for compatibility; active controls are borderless by default.
pub const ACTIVE_BORDER: u32 = 0x252b35;

/// Focus ring and active-toggle dimension/alpha constants.
pub mod focus {
    pub const RING: u32 = super::FOCUS_RING;
    pub const SURFACE: u32 = super::FOCUS_SURFACE;
    pub const FILL: u32 = super::FOCUS_FILL;
    pub const ACTIVE_FILL: u32 = super::ACTIVE_FILL;
    pub const ACTIVE_BORDER: u32 = super::ACTIVE_BORDER;
    /// Whisper-soft borderless accent fill alpha for active/selected unfocused controls.
    pub const ACTIVE_FILL_ALPHA: f32 = 0.13;
    /// 10-foot TV focus outline width (dp).
    pub const TV_BORDER: f32 = 2.5;
    /// Tablet / pointer-keyboard focus outline width (dp).
    pub const POINTER_BORDER: f32 = 2.;
    /// Legacy indicator dot diameter (dp); kept for compatibility.
    pub const ACTIVE_DOT: f32 = 4.;
    pub const SHADOW_ALPHA_TV: f32 = 0.42;
    pub const SHADOW_ALPHA_POINTER: f32 = 0.22;
}

/// Semantic status colors (matching desktop `StatusColors::DARK`).
pub mod status {
    pub const DANGER: u32 = 0xf39c9d;
    pub const DANGER_TINT: u32 = 0x3b282d;
    pub const DANGER_ON_FILL: u32 = 0x291316;

    pub const WARNING: u32 = 0xe9bd73;
    pub const WARNING_TINT: u32 = 0x392f21;
    pub const WARNING_ON_FILL: u32 = 0x2b2012;

    pub const SUCCESS: u32 = 0x90c5a1;
    pub const SUCCESS_TINT: u32 = 0x26382f;
    pub const SUCCESS_ON_FILL: u32 = 0x12261a;

    pub const INFO: u32 = 0x96bede;
    pub const INFO_TINT: u32 = 0x253644;
    pub const INFO_ON_FILL: u32 = 0x142331;
}

/// Shared VOD and Live player surfaces, scrims, pills, and track tokens.
pub mod player {
    use nsh_core::prelude::{Rgba, rgb};

    pub const CANVAS: u32 = 0x090b0e;
    pub const STRIP: u32 = 0x101318;
    pub const SCRIM: u32 = 0x080a0d;
    pub const INK: u32 = 0xf7f8fa;
    pub const MUTED: u32 = 0xa8b2bf;
    pub const TRACK: u32 = 0x434a55;
    pub const BUFFERED: u32 = 0x677180;
    pub const HOVER: u32 = 0x3b424d;
    pub const PRESSED: u32 = 0x495260;
    pub const BORDER: u32 = 0x252b35;
    /// Cover duration badge backing.
    pub const COVER_BADGE: u32 = 0x0d1014;
    pub const COVER_BADGE_ALPHA: f32 = 0.82;
    /// Deep edge opacity for top/bottom video scrims so white text stays crisp over white frames.
    pub const HUD_BAR_ALPHA: f32 = 0.88;
    /// Smooth mid-stop opacity for multi-layer top/bottom player scrims.
    pub const HUD_SCRIM_MID_ALPHA: f32 = 0.48;
    /// High-opacity surface alpha for Phone/Portrait Bottom Sheets so background never bleeds through.
    pub const SHEET_OPAQUE_ALPHA: f32 = 0.98;
    /// High-opacity surface alpha for TV/Landscape Right Drawers.
    pub const TV_DRAWER_ALPHA: f32 = 0.95;
    /// Backward-compatible alias for [`TV_DRAWER_ALPHA`].
    pub const DRAWER_ALPHA: f32 = TV_DRAWER_ALPHA;
    /// Modal backdrop dimming alpha.
    pub const BACKDROP_ALPHA: f32 = 0.62;
    /// Translucent subtle waveform / high-energy heatmap alpha (never an opaque cyan slab).
    pub const HEATMAP_ALPHA: f32 = 0.22;
    /// Subtle bottom cover gradient scrim alpha for duration badge legibility on bright thumbnails.
    pub const COVER_SCRIM_ALPHA: f32 = 0.68;
    /// Obsidian glass resting HUD pill fill (`rgba(15, 18, 22, 0.62)`).
    /// Stays razor-sharp over both dark video frames and bright burned-in subtitles.
    pub const HUD_PILL_BG: u32 = 0x0f1216;
    pub const HUD_PILL_ALPHA: f32 = 0.62;
    pub const HUD_PILL_BORDER_ALPHA: f32 = 0.14;
    pub const HUD_PILL_HOVER_ALPHA: f32 = 0.84;
    pub const HUD_PILL_ACTIVE_ALPHA: f32 = 0.18;
    /// Floating circular overlay button fill (`rgba(15, 18, 22, 0.76)`).
    pub const FLOATING_BTN_BG: u32 = 0x0f1216;
    pub const FLOATING_BTN_ALPHA: f32 = 0.76;
    pub const FLOATING_BTN_BORDER_ALPHA: f32 = 0.14;

    /// Obsidian glass resting HUD pill background (`rgba(15, 18, 22, 0.62)`).
    pub fn hud_pill_bg() -> Rgba {
        rgb(HUD_PILL_BG).opacity(HUD_PILL_ALPHA)
    }

    /// Subtle white rim for obsidian glass HUD pills (`rgba(255, 255, 255, 0.14)`).
    pub fn hud_pill_border() -> Rgba {
        rgb(0xffffff).opacity(HUD_PILL_BORDER_ALPHA)
    }

    /// Hover fill for obsidian glass HUD pills.
    pub fn hud_pill_hover() -> Rgba {
        rgb(super::POPOVER).opacity(HUD_PILL_HOVER_ALPHA)
    }

    /// Active borderless HUD pill background (`rgba(ACCENT, 0.18)`).
    pub fn hud_pill_active_bg() -> Rgba {
        rgb(super::ACCENT).opacity(HUD_PILL_ACTIVE_ALPHA)
    }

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
        rgb(super::POPOVER).opacity(0.86)
    }
}

/// Spacing scale (dp).
pub mod space {
    pub const XS: f32 = 4.;
    pub const SM: f32 = 8.;
    pub const MD: f32 = 12.;
    pub const LG: f32 = 16.;
    pub const XL: f32 = 20.;
    pub const XXL: f32 = 24.;
    /// Comfortable max reading width for grouped settings cards.
    pub const SETTINGS_MAX_WIDTH: f32 = 720.;
}

/// Corner radius scale (dp).
pub mod radius {
    pub const XS: f32 = 4.;
    pub const SM: f32 = 6.;
    pub const MD: f32 = 8.;
    pub const LG: f32 = 10.;
    pub const XL: f32 = 12.;
    pub const SHEET: f32 = 16.;
    pub const PILL: f32 = 999.;
}

/// Viewing-distance typography scale (dp / sp).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeScale {
    pub page_title: f32,
    pub section: f32,
    pub card_title: f32,
    pub body: f32,
    pub label: f32,
    pub meta: f32,
    pub badge: f32,
}

impl TypeScale {
    pub const TEN_FOOT: Self = Self {
        page_title: 24.,
        section: 20.,
        card_title: 18.,
        body: 18.,
        label: 16.,
        meta: 15.,
        badge: 14.,
    };

    pub const ARMS_LENGTH: Self = Self {
        page_title: 20.,
        section: 17.,
        card_title: 15.,
        body: 15.,
        label: 14.,
        meta: 13.,
        badge: 12.,
    };

    pub const HANDHELD: Self = Self {
        page_title: 18.,
        section: 16.,
        card_title: 14.,
        body: 14.,
        label: 13.,
        meta: 12.,
        badge: 11.,
    };

    pub const fn for_distance(distance: ViewingDistance) -> Self {
        match distance {
            ViewingDistance::TenFoot => Self::TEN_FOOT,
            ViewingDistance::ArmsLength => Self::ARMS_LENGTH,
            ViewingDistance::Handheld => Self::HANDHELD,
        }
    }
}

/// Viewing-distance interactive control sizing scale (dp).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlScale {
    pub button: f32,
    pub icon: f32,
    pub pill_height: f32,
    pub tab_height: f32,
    pub focus_border: f32,
}

impl ControlScale {
    pub const TEN_FOOT: Self = Self {
        button: 52.,
        icon: 24.,
        pill_height: 46.,
        tab_height: 46.,
        focus_border: focus::TV_BORDER,
    };

    pub const ARMS_LENGTH: Self = Self {
        button: 44.,
        icon: 21.,
        pill_height: 38.,
        tab_height: 42.,
        focus_border: focus::POINTER_BORDER,
    };

    pub const HANDHELD: Self = Self {
        button: 42.,
        icon: 20.,
        pill_height: 36.,
        tab_height: 40.,
        focus_border: focus::POINTER_BORDER,
    };

    pub const fn for_distance(distance: ViewingDistance) -> Self {
        match distance {
            ViewingDistance::TenFoot => Self::TEN_FOOT,
            ViewingDistance::ArmsLength => Self::ARMS_LENGTH,
            ViewingDistance::Handheld => Self::HANDHELD,
        }
    }
}

pub use super::icons;

/// Whisper-thin translucent hairline divider/outline (`~9%` white).
pub fn hairline() -> Rgba {
    rgb(HAIRLINE_COLOR).opacity(HAIRLINE_ALPHA)
}

/// Slightly stronger translucent overlay ring (`~14%` white).
pub fn hairline_strong() -> Rgba {
    rgb(HAIRLINE_COLOR).opacity(HAIRLINE_STRONG_ALPHA)
}

/// Whisper-soft borderless accent tint for active/selected unfocused controls (`~13%` accent).
pub fn active_fill_rgba() -> Rgba {
    rgb(ACCENT).opacity(focus::ACTIVE_FILL_ALPHA)
}

pub fn transparent() -> Rgba {
    rgb(0).opacity(0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obsidian_surfaces_and_focus_tokens_are_distinct() {
        const {
            assert!(BG != CHROME);
            assert!(CHROME != SURFACE);
            assert!(SURFACE != RAISED);
            assert!(FOCUS_SURFACE == FOCUS_FILL);
            assert!(FOCUS_FILL != ACTIVE_FILL);
            assert!(FOCUS_RING != ACTIVE_BORDER);
            assert!(focus::TV_BORDER > focus::POINTER_BORDER);
            assert!(focus::TV_BORDER >= 2.5 && focus::TV_BORDER <= 3.);
            assert!(focus::POINTER_BORDER == 2.);
            assert!(focus::ACTIVE_FILL_ALPHA >= 0.12 && focus::ACTIVE_FILL_ALPHA <= 0.14);
            assert!(player::SHEET_OPAQUE_ALPHA >= 0.98);
            assert!(player::TV_DRAWER_ALPHA >= 0.95);
            assert!(player::HEATMAP_ALPHA <= 0.25);
            assert!(player::HUD_PILL_BG == BG);
            assert!(player::HUD_PILL_ALPHA >= 0.60 && player::HUD_PILL_ALPHA <= 0.70);
            assert!(player::HUD_PILL_BORDER_ALPHA >= 0.12 && player::HUD_PILL_BORDER_ALPHA <= 0.18);
        }
        assert!(icons::LOCK.contains("viewBox=\"0 0 24 24\""));
        assert!(icons::UNLOCK.contains("viewBox=\"0 0 24 24\""));
        assert!(icons::SPEED.contains("viewBox=\"0 0 24 24\""));
        assert!(icons::BRAND_MARK.contains("viewBox=\"0 0 128 128\""));
        assert_ne!(icons::LOCK, icons::UNLOCK);
    }

    #[test]
    fn type_and_control_scales_monotonic_with_viewing_distance() {
        let tv = TypeScale::for_distance(ViewingDistance::TenFoot);
        let tab = TypeScale::for_distance(ViewingDistance::ArmsLength);
        let phone = TypeScale::for_distance(ViewingDistance::Handheld);
        assert!(tv.body > tab.body && tab.body >= phone.body);
        assert!(tv.page_title > tab.page_title && tab.page_title > phone.page_title);

        let tv_c = ControlScale::for_distance(ViewingDistance::TenFoot);
        let tab_c = ControlScale::for_distance(ViewingDistance::ArmsLength);
        let phone_c = ControlScale::for_distance(ViewingDistance::Handheld);
        assert!(tv_c.button > tab_c.button && tab_c.button > phone_c.button);
    }
}
