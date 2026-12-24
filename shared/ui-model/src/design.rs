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

pub fn feed_scales(width: f32, scale: f32) -> (f32, f32) {
    let growth = (width / (280. * scale)).sqrt().clamp(1., 1.65) - 1.;
    (scale * (1. + 0.75 * growth), scale * (1. + growth))
}

pub fn grid_columns(width: f32, minimum: f32, gap: f32) -> u16 {
    ((width + gap) / (minimum + gap)).floor().clamp(1., f32::from(u16::MAX)) as u16
}

pub const PLAYER_SIDEBAR_MIN: f32 = 240.;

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
