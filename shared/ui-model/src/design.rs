pub mod theme;

pub const BG: u32 = 0x202429;
pub const CHROME: u32 = 0x191d21;
pub const POPOVER: u32 = 0x292e34;
pub const SURFACE: u32 = 0x22272c;
pub const INPUT: u32 = 0x727b85;
pub const INK: u32 = 0xeceff1;
pub const MUTED: u32 = 0x9ca3af;
pub const META: u32 = 0x8b949f;
pub const BORDER: u32 = 0x343a42;
pub const HOVER: u32 = 0x2c3239;
pub const PRESSED: u32 = 0x383f47;
pub const SCROLLBAR_HOVER: u32 = 0xaab3bd;
pub const ACCENT: u32 = 0x5ab8ff;
pub const ACCENT_HOVER: u32 = 0x6cc4ff;
pub const ACCENT_ACTIVE: u32 = 0x489bd9;
pub const SELECTION: u32 = 0x243b4d;

pub const TITLE_WEIGHT: u16 = 500;
pub const RAIL_WIDTH: f32 = 56.;
pub const RAIL_BUTTON: f32 = 40.;
pub const RAIL_ICON: f32 = 20.;
pub const RAIL_SEPARATOR: f32 = 10.;
pub const TOOLBAR_BUTTON: f32 = 32.;
pub const TAB_HEIGHT: f32 = 28.;
pub const TAB_RADIUS: f32 = 6.;
pub const TAB_FONT: f32 = 13.;
pub const PAGE_INSET: f32 = 24.;
pub const SMALL_GAP: f32 = 8.;
pub const ITEM_GAP: f32 = 12.;
pub const GUTTER: f32 = 16.;

pub const CARD_WEIGHT: u16 = 600;
pub const COVER_RADIUS: f32 = 4.;
pub const CARD_TITLE: f32 = 15.;
pub const TITLE_GAP: f32 = 6.;
pub const TITLE_LINE: f32 = 22.;
pub const METADATA_HEIGHT: f32 = 28.;
pub const ROW_GAP: f32 = 24.;

pub const GRAIN_EDGE: u32 = 128;
pub const GRAIN_OPACITY: f32 = 0.024;

pub fn grain_pixels() -> impl FnMut() -> u8 {
    let mut state = 0x9e3779b9u32;
    move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 24) as u8
    }
}

pub fn mica_opacities(dark: bool, alpha: f32) -> [f32; 3] {
    let strength = 1. / alpha.sqrt().max(0.5);
    let (light, shade) = if dark { (0.085, 0.09) } else { (0.38, 0.045) };
    [light * strength, 0.035 * strength, shade * strength]
}

pub fn sidebar_icon(svg: &str) -> String {
    svg.replace(r#"stroke-width="1.5""#, r#"stroke-width="2""#)
}

pub fn toolbar_tab_width(label: &str) -> f32 {
    14. * label.chars().count() as f32 + 18.
}

#[derive(Clone, Copy, PartialEq)]
pub struct SidebarMetrics {
    pub button: f32,
    pub gap: f32,
    pub inset: f32,
}

pub fn sidebar_metrics(label_reveal: f32) -> SidebarMetrics {
    let reduction = 4. * label_reveal;
    SidebarMetrics {
        button: RAIL_BUTTON - reduction,
        gap: ITEM_GAP - reduction,
        inset: GUTTER - reduction,
    }
}

pub fn feed_scales(width: f32, scale: f32) -> (f32, f32) {
    let growth = (width / (280. * scale)).sqrt().clamp(1., 1.65) - 1.;
    (scale * (1. + 0.75 * growth), scale * (1. + growth))
}

pub fn resized_width(width: f32, minimum: f32, maximum: f32) -> (f32, bool) {
    let fill = width >= maximum - 16_f32.min((maximum - minimum) / 2.);
    (if fill { maximum } else { width.max(minimum) }, fill)
}

pub fn grid_columns(width: f32, minimum: f32, gap: f32) -> u16 {
    ((width + gap) / (minimum + gap)).floor().clamp(1., f32::from(u16::MAX)) as u16
}

pub const PLAYER_SIDEBAR_MIN: f32 = 240.;
pub const PLAYER_SIDEBAR_MAX: f32 = 480.;
pub const PLAYER_DRAWER_MIN: u16 = 320;
pub const PLAYER_DRAWER_MAX: u16 = 520;

pub fn player_sidebar_width(content: f32) -> f32 {
    (content * 0.28).clamp(PLAYER_SIDEBAR_MIN, 320.)
}

pub fn browse_tile_width(
    height: f32,
    minimum: f32,
    density: f32,
    posters: bool,
    stride: impl Fn(f32) -> f32,
) -> f32 {
    let rows = if posters { 3.2 } else { 3.5 };
    let target = height / (rows * density.sqrt());
    let mut low = minimum;
    let mut high = (target * 16. / 9.).max(low);
    for _ in 0..12 {
        let mid = (low + high) * 0.5;
        if stride(mid) < target {
            low = mid;
        } else {
            high = mid;
        }
    }
    low.round().max(minimum)
}

pub const SETTINGS_WIDTH: f32 = 720.;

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

pub mod player {
    pub const CANVAS: u32 = 0x0d0f11;
    pub const STRIP: u32 = 0x14171b;
    pub const OVERLAY: u32 = 0x14171bdb;
    pub const INK: u32 = 0xf7f7f8;
    pub const TRACK: u32 = 0x484f59;
    pub const HOVER: u32 = 0x424852;
    pub const PRESSED: u32 = 0x515963;
    pub const BORDER: u32 = 0x363d44;
}

pub const COVER_TIME: u32 = 0x111315d9;
