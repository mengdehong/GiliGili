pub use crate::palette::{Tone, UiPalette, palette_is_dark as is_dark, provide_palette};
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
    Accent as ACCENT, AccentActive as ACCENT_ACTIVE, AccentFill as ACCENT_FILL,
    AccentHover as ACCENT_HOVER, Background as BG, Border as BORDER, Chrome as CHROME,
    Divider as HAIRLINE_COLOR, Hover as HOVER, Ink as INK, Input as INPUT, Meta as META,
    Muted as MUTED, OnAccent as ON_ACCENT, PlayerAccent as PLAYER_ACCENT, Popover as POPOVER,
    Pressed as PRESSED, SegmentThumb as SEGMENT_THUMB, SegmentThumbBorder as SEGMENT_THUMB_BORDER,
    SegmentTrough as SEGMENT_TROUGH, Selection as SELECTION, Surface as SURFACE,
};
pub const MIN_TOUCH_TARGET: f32 = 44.;
pub const TITLE_WEIGHT: FontWeight = FontWeight(500);
pub const RAISED: Tone = POPOVER;

pub const HAIRLINE_ALPHA: f32 = 0.09;
pub const HAIRLINE_STRONG_ALPHA: f32 = 0.14;

// ---- Distinct Focus Ring vs Active Toggle tokens ----

/// Crisp keyboard/remote focus outline (`2.5dp` on TV, `2dp` on pointer/keyboard).
pub const FOCUS_RING: Tone = ACCENT_HOVER;
/// Gentle neutral surface lift for focused items (never a loud blue spreadsheet fill).
pub const FOCUS_SURFACE: Tone = HOVER;
/// Backward-compatible alias for [`FOCUS_SURFACE`].
pub const FOCUS_FILL: Tone = FOCUS_SURFACE;

/// Focus ring and active-toggle dimension/alpha constants.
pub mod focus {
    /// Whisper-soft borderless accent fill alpha for active/selected unfocused controls.
    pub const ACTIVE_FILL_ALPHA: f32 = 0.13;
    /// 10-foot TV focus outline width (dp).
    pub const TV_BORDER: f32 = 2.5;
    /// Tablet / pointer-keyboard focus outline width (dp).
    pub const POINTER_BORDER: f32 = 2.;
}

pub mod motion {
    pub fn selection() -> super::Spring {
        super::Spring::new(280.).damping_ratio(0.85)
    }

    pub fn follow_selection() -> Option<nsh_core::LayoutTransition> {
        (!super::reduce_motion()).then(|| nsh_core::LayoutTransition::spring(selection()))
    }

    pub const FEEDBACK_MS: f32 = 90.;
    pub const DECELERATE: super::Easing = super::Easing::Bezier(0.2, 0., 0., 1.);
    pub const TOP_TAB_MS: f32 = 95.;

    pub const CHEVRON_TURN_MS: f32 = 150.;
    pub const CONFIRM_POP_UP_MS: f32 = 65.;
    pub const CONFIRM_POP_SETTLE_MS: f32 = 85.;
    pub const CONFIRM_POP_START_SCALE: f32 = 0.86;
    pub const CONFIRM_POP_PEAK_SCALE: f32 = 1.18;
    pub const TOGGLE_PULSE_START_SCALE: f32 = 0.86;
    pub const TOGGLE_PULSE_PEAK_SCALE: f32 = 1.05;
    pub const TOGGLE_PULSE_UP_MS: f32 = 75.;
    pub const TOGGLE_PULSE_SETTLE_MS: f32 = 65.;
    pub const REJECT_SHAKE_STEP_MS: f32 = 45.;
    pub const REJECT_SHAKE_PX: f32 = 2.5;
}

/// Semantic status colors (matching desktop `StatusColors::DARK`).
pub mod status {
    pub use super::Tone::{
        Danger as DANGER, DangerTint as DANGER_TINT, InfoTint as INFO_TINT, Success as SUCCESS,
        Warning as WARNING, WarningTint as WARNING_TINT,
    };
}

/// Shared VOD and Live player surfaces, scrims, pills, and track tokens.
pub mod player {
    pub const SCRIM: u32 = 0x080a0d;
    pub const SHEET_OPAQUE_ALPHA: f32 = 1.;
    pub const TV_DRAWER_ALPHA: f32 = 0.95;
    pub const BACKDROP_ALPHA: f32 = 0.56;
    pub const LIGHT_BACKDROP_ALPHA: f32 = 0.36;
    pub const COVER_SCRIM_ALPHA: f32 = 0.68;
    pub const COVER_ICON_BG_ALPHA: f32 = 0.34;
    pub const COVER_ICON: u32 = 0xffffff;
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
    pub const SEGMENT: f32 = SM - 1.;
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

    pub fn body_line(self) -> Points {
        px(self.body + 6.)
    }

    pub fn meta_line(self) -> Points {
        px(self.meta + 5.)
    }

    pub fn heading_line(self) -> Points {
        px(self.section + 6.)
    }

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
        button: MIN_TOUCH_TARGET,
        icon: 21.,
        pill_height: 38.,
        tab_height: 42.,
        focus_border: focus::POINTER_BORDER,
    };

    pub const HANDHELD: Self = Self {
        button: 42.,
        icon: 20.,
        pill_height: 32.,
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

pub fn elevated_shadow(large: bool) -> [BoxShadow; 2] {
    let shadow = |y, blur, alpha| BoxShadow {
        offset_x: px(0.),
        offset_y: px(y),
        blur: px(blur),
        spread: px(0.),
        color: rgb(0).opacity(alpha).to_packed(),
        inset: false,
    };
    let dark = is_dark();
    [
        shadow(1., 3., if dark { 0.20 } else { 0.08 }),
        shadow(
            if large { 10. } else { 5. },
            if large { 28. } else { 16. },
            if dark { 0.25 } else { 0.12 },
        ),
    ]
}

pub fn hairline_width() -> Points {
    px(1. / pixel_ratio().max(1.))
}

pub fn cover_outline() -> Rgba {
    HAIRLINE_COLOR.rgba().opacity(0.06)
}

pub fn hairline() -> Rgba {
    HAIRLINE_COLOR.rgba().opacity(HAIRLINE_ALPHA)
}

pub fn hairline_strong() -> Rgba {
    HAIRLINE_COLOR.rgba().opacity(HAIRLINE_STRONG_ALPHA)
}

pub(crate) fn segment_fill(selected: bool, hovered: bool) -> Rgba {
    match (selected, hovered) {
        (true, true) => INK.rgba().opacity(0.13),
        (true, false) => INK.rgba().opacity(0.09),
        (false, true) => INK.rgba().opacity(0.045),
        (false, false) => transparent(),
    }
}

/// Whisper-soft borderless accent tint for active/selected unfocused controls (`~13%` accent).
pub fn active_fill_rgba() -> Rgba {
    crate::palette::with_palette(|p| {
        if p.accent_fill.is_some() {
            p.selection
        } else {
            p.accent.opacity(focus::ACTIVE_FILL_ALPHA)
        }
    })
}

pub fn overlay_text(text: Text) -> Text {
    text.text_shadow([TextShadow {
        offset_x: px(0.),
        offset_y: px(1.),
        radius: px(2.),
        color: rgb(0).opacity(0.8).into(),
    }])
}

pub fn transparent() -> Rgba {
    rgb(0).opacity(0.)
}

pub fn segment_thumb_shadow() -> BoxShadow {
    BoxShadow {
        offset_x: px(0.),
        offset_y: px(1.),
        blur: px(2.),
        spread: px(0.),
        color: rgb(0x000000)
            .opacity(if is_dark() { 0.24 } else { 0.08 })
            .to_packed(),
        inset: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
