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
pub const RAIL_EXPANDED_MIN: u16 = 104;
pub const RAIL_EXPANDED_DEFAULT: u16 = 110;
pub const RAIL_EXPANDED_MAX: u16 = 144;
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

pub const SEARCH_USER_MIN: f32 = 273.;
pub const SEARCH_USER_COLUMNS: u16 = 3;

pub fn grid_columns(width: f32, minimum: f32, gap: f32) -> u16 {
    ((width + gap) / (minimum + gap)).floor().clamp(1., f32::from(u16::MAX)) as u16
}

pub const EPISODE_COLUMNS: usize = 3;
pub const VIDEO_STAGE_MIN: f32 = 600.;
pub const LIVE_STAGE_MIN: f32 = 440.;
pub const PLAYER_SIDEBAR_MIN: f32 = 240.;
pub const PLAYER_SIDEBAR_MAX: f32 = 480.;
pub const PLAYER_DRAWER_MIN: u16 = 320;
pub const PLAYER_DRAWER_MAX: u16 = 520;

pub const RELATED_GRID_MIN_WIDTH: f32 = 560.;
pub const INLINE_STAGE_HEIGHT_SHARE: f32 = 0.75;

pub fn player_sidebar_limit(content: f32, gap: f32, stage_minimum: f32) -> f32 {
    (content - gap - stage_minimum).min(PLAYER_SIDEBAR_MAX)
}

pub fn player_sidebar_width(content: f32, main_limit: f32) -> f32 {
    let preferred = (content * 0.28).clamp(PLAYER_SIDEBAR_MIN, 320.);
    preferred.max(content - PAGE_INSET - main_limit)
}

#[derive(Debug, PartialEq, Eq)]
pub struct VideoActionLayout {
    pub inline: bool,
    pub compact: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ActionLeading {
    Owner,
    Season,
    Instructor,
}

impl VideoActionLayout {
    const OWNER_INLINE_WIDTH: f32 = 680.;
    const SEASON_INLINE_WIDTH: f32 = 520.;
    const INSTRUCTOR_INLINE_WIDTH: f32 = 340.;
    const INLINE_EXPANDED_WIDTH: f32 = 820.;
    const STACKED_EXPANDED_WIDTH: f32 = 600.;

    pub fn new(logical_width: f32, leading: Option<ActionLeading>) -> Self {
        let inline = leading.is_some_and(|leading| {
            logical_width
                >= match leading {
                    ActionLeading::Owner => Self::OWNER_INLINE_WIDTH,
                    ActionLeading::Season => Self::SEASON_INLINE_WIDTH,
                    ActionLeading::Instructor => Self::INSTRUCTOR_INLINE_WIDTH,
                }
        });
        let expanded_width = if inline {
            Self::INLINE_EXPANDED_WIDTH
        } else {
            Self::STACKED_EXPANDED_WIDTH
        };
        Self {
            inline,
            compact: leading == Some(ActionLeading::Season) || logical_width < expanded_width,
        }
    }
}

pub fn browse_columns(width: f32, minimum: f32, gap: f32, previous: Option<u16>, scale: f32) -> u16 {
    let columns = grid_columns(width, minimum, gap);
    if previous.is_some_and(|count| count > columns)
        && width > f32::from(columns + 1) * (minimum + gap) - gap - 28. * scale
    {
        columns + 1
    } else {
        columns
    }
}

pub fn browse_grid_fit(
    width: f32,
    tile: f32,
    minimum: f32,
    density: f32,
    gap: f32,
    posters: bool,
    adaptive: bool,
) -> (f32, f32) {
    let (columns, tolerance) = if posters { (7., 0.92) } else { (4., 0.88) };
    let columns = (columns * density).round();
    let stage = if adaptive {
        width.min(columns * (tile + gap) - gap)
    } else {
        width
    };
    let available = ((stage + gap) / columns - gap).max(0.);
    let preferred = (tile * available).sqrt().min(tile) * tolerance;
    (stage, preferred.max(minimum))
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
pub const COMMENT_WIDTH: f32 = 900.;
pub const COMMENT_BODY_WIDTH: f32 = 720.;
pub fn reading_scale(viewport: f32, scale: f32) -> f32 {
    let extra = (viewport / scale - 1200.) / 6000.;
    scale * (1. + extra.clamp(0., 0.2))
}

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

pub mod finished {
    pub const MAX_FINISHED_RECOMMENDATIONS: usize = 3;
    pub const CARD_GAP: f32 = 12.;
    pub const WINDOWED_MAX_CARD_WIDTH: f32 = 206.;
    pub const HEADER_HEIGHT: f32 = 32.;
    pub const TITLE_LINE_HEIGHT: f32 = 17.;
    pub const META_LINE_HEIGHT: f32 = 16.;

    pub struct RecommendationRow {
        pub count: usize,
        pub card_width: f32,
    }

    impl RecommendationRow {
        pub fn fit([width, height]: [f32; 2], fullscreen: bool, available: usize) -> Option<Self> {
            const MIN_CARD_WIDTH: f32 = 128.;
            const FULLSCREEN_MAX_CARD_WIDTH: f32 = 240.;
            const VIEWPORT_INSETS: f32 = 40.;
            const VERTICAL_INSETS: f32 =
                HEADER_HEIGHT + CARD_GAP + 2. * TITLE_LINE_HEIGHT + META_LINE_HEIGHT + VIEWPORT_INSETS;

            let row_width = (width - VIEWPORT_INSETS).max(0.);
            let count = (((row_width + CARD_GAP) / (MIN_CARD_WIDTH + CARD_GAP)) as usize)
                .min(MAX_FINISHED_RECOMMENDATIONS)
                .min(available);
            let width_limit = if fullscreen {
                FULLSCREEN_MAX_CARD_WIDTH
            } else {
                WINDOWED_MAX_CARD_WIDTH
            };
            let max_width =
                ((height - VERTICAL_INSETS) * media_core::playback::ASPECT_RATIO).min(width_limit);
            if count == 0 || max_width < MIN_CARD_WIDTH {
                return None;
            }
            let card_width = ((row_width - (count - 1) as f32 * CARD_GAP) / count as f32).min(max_width);
            Some(Self { count, card_width })
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_actions_share_the_byline_only_at_inline_width() {
        for (width, byline, inline, compact) in [
            (599.5, true, false, true),
            (600., true, false, false),
            (679.9, true, false, false),
            (680., true, true, true),
            (819.9, true, true, true),
            (820., true, true, false),
            (680., false, false, false),
        ] {
            assert_eq!(
                VideoActionLayout::new(width, byline.then_some(ActionLeading::Owner)),
                VideoActionLayout { inline, compact }
            );
        }
    }

    #[test]
    fn season_actions_fit_inline_earlier_without_expanding_reactions() {
        let season = Some(ActionLeading::Season);
        assert!(!VideoActionLayout::new(519., season).inline);
        assert!(VideoActionLayout::new(520., season).inline);
        assert!(VideoActionLayout::new(900., season).compact);
        let instructor = Some(ActionLeading::Instructor);
        assert!(!VideoActionLayout::new(339., instructor).inline);
        assert!(VideoActionLayout::new(340., instructor).inline);
    }
}
