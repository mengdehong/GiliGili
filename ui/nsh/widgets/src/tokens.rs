pub use crate::palette::{Tone, UiPalette, provide_palette};
use nsh_core::prelude::*;

/// Ergonomic viewing distance driving typography and control sizing scales.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewingDistance {
    /// 10-foot living-room UI (Android TV & Apple TV).
    TenFoot,
    /// Arm's-length UI (landscape & portrait tablets, foldables).
    ArmsLength,
    /// Close-range one- or two-handed UI (portrait & landscape phones).
    Handheld,
}

pub use Tone::{
    Accent as ACCENT, AccentActive as ACCENT_ACTIVE, AccentHover as ACCENT_HOVER, Background as BG,
    Border as BORDER, Chrome as CHROME, Divider as HAIRLINE_COLOR, Hover as HOVER, Ink as INK,
    Input as INPUT, Meta as META, Muted as MUTED, OnAccent as ON_ACCENT,
    PlayerAccent as PLAYER_ACCENT, Popover as POPOVER, Pressed as PRESSED, Selection as SELECTION,
    Surface as SURFACE,
};
pub const TITLE_WEIGHT: FontWeight = FontWeight(500);
pub const RAISED: Tone = POPOVER;

/// Standard whisper hairline opacity (~9% white).
pub const HAIRLINE_ALPHA: f32 = 0.09;
/// Stronger subtle edge ring opacity (~14% white) for floating overlays.
pub const HAIRLINE_STRONG_ALPHA: f32 = 0.14;

// ---- Distinct Focus Ring vs Active Toggle tokens ----

/// Crisp keyboard/remote focus outline (`2.5dp` on TV, `2dp` on pointer/keyboard).
pub const FOCUS_RING: Tone = ACCENT_HOVER;
/// Gentle neutral surface lift for focused items (never a loud blue spreadsheet fill).
pub const FOCUS_SURFACE: Tone = HOVER;
/// Backward-compatible alias for [`FOCUS_SURFACE`].
pub const FOCUS_FILL: Tone = FOCUS_SURFACE;
/// Subtle opaque fallback for an active / toggled-ON control when unfocused
/// (prefer [`active_fill_rgba`] for borderless `~13%` accent tint).
pub const ACTIVE_FILL: Tone = SELECTION;
/// Quiet border token retained for compatibility; active controls are borderless by default.
pub const ACTIVE_BORDER: Tone = BORDER;

/// Focus ring and active-toggle dimension/alpha constants.
pub mod focus {
    use super::Tone;
    pub const RING: Tone = super::FOCUS_RING;
    pub const SURFACE: Tone = super::FOCUS_SURFACE;
    pub const FILL: Tone = super::FOCUS_FILL;
    pub const ACTIVE_FILL: Tone = super::ACTIVE_FILL;
    pub const ACTIVE_BORDER: Tone = super::ACTIVE_BORDER;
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
    pub use super::Tone::{
        Danger as DANGER, DangerTint as DANGER_TINT, InfoTint as INFO_TINT, Warning as WARNING,
        WarningTint as WARNING_TINT,
    };
}

/// Shared VOD and Live player surfaces, scrims, pills, and track tokens.
pub mod player {
    pub const SCRIM: u32 = 0x080a0d;
    pub const SHEET_OPAQUE_ALPHA: f32 = 0.98;
    pub const TV_DRAWER_ALPHA: f32 = 0.95;
    pub const BACKDROP_ALPHA: f32 = 0.62;
    pub const COVER_SCRIM_ALPHA: f32 = 0.68;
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
        label: 13. + 1.,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlLayout {
    Phone,
    Desktop,
    Tv,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlRadii {
    pub small: f32,
    pub medium: f32,
}

impl Default for ControlRadii {
    fn default() -> Self {
        Self {
            small: radius::SM,
            medium: radius::MD,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ControlStyle {
    pub radii: ControlRadii,
    pub layout: ControlLayout,
    pub typography: TypeScale,
    pub scale: ControlScale,
    pub focus_visible: bool,
    pub safe_width: f32,
    pub sheet_row_height: f32,
}

impl Default for ControlStyle {
    fn default() -> Self {
        Self {
            layout: ControlLayout::Desktop,
            radii: ControlRadii::default(),
            typography: TypeScale::ARMS_LENGTH,
            scale: ControlScale::ARMS_LENGTH,
            focus_visible: true,
            safe_width: f32::INFINITY,
            sheet_row_height: 48.,
        }
    }
}

pub trait ControlContext: Copy + 'static {
    fn controls(self) -> ControlStyle;

    fn tabs(self) -> crate::tabs::TabStyle {
        crate::tabs::TabStyle::new(self.controls())
    }

    fn tab_min_width(self, _label: &str) -> f32 {
        0.
    }
}

impl ControlContext for ControlStyle {
    fn controls(self) -> Self {
        self
    }
}

/// Whisper-thin translucent hairline divider/outline (`~9%` white).
pub fn hairline() -> Rgba {
    HAIRLINE_COLOR.rgba().opacity(HAIRLINE_ALPHA)
}

/// Slightly stronger translucent overlay ring (`~14%` white).
pub fn hairline_strong() -> Rgba {
    HAIRLINE_COLOR.rgba().opacity(HAIRLINE_STRONG_ALPHA)
}

/// Whisper-soft borderless accent tint for active/selected unfocused controls (`~13%` accent).
pub fn active_fill_rgba() -> Rgba {
    ACCENT.rgba().opacity(focus::ACTIVE_FILL_ALPHA)
}

pub fn transparent() -> Rgba {
    rgb(0).opacity(0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obsidian_surfaces_and_focus_tokens_are_distinct() {
        {
            assert!(BG != CHROME);
            assert!(CHROME != SURFACE);
            assert!(SURFACE != RAISED);
            assert!(FOCUS_SURFACE == FOCUS_FILL);
            assert!(FOCUS_FILL != ACTIVE_FILL);
            assert!(FOCUS_RING != ACTIVE_BORDER);
        }
        const {
            assert!(focus::TV_BORDER > focus::POINTER_BORDER);
            assert!(focus::TV_BORDER >= 2.5 && focus::TV_BORDER <= 3.);
            assert!(focus::POINTER_BORDER == 2.);
            assert!(focus::ACTIVE_FILL_ALPHA >= 0.12 && focus::ACTIVE_FILL_ALPHA <= 0.14);
            assert!(player::SHEET_OPAQUE_ALPHA >= 0.98);
            assert!(player::TV_DRAWER_ALPHA >= 0.95);
        }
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
