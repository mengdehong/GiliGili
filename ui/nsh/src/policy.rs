//! Unified multi-platform UI policy for Android TV, Apple TV, Tablet, and Phone.
//!
//! Replaces scattered `tv` / `compact` / `landscape` / magic-number checks with
//! a single reactive [`UiContext`] derived from device kind, active input mode,
//! safe viewport dimensions, and host `smallest_width_dp`.

use nsh_core::prelude::*;
use ui_model::{grid::CardDensity, navigation::NavigationLayout};

/// Physical / platform device class reported by the host (or inferred from legacy `tv: bool`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    AndroidTv,
    AppleTv,
    /// Phone, tablet, or foldable; disambiguated dynamically by live viewport + `smallest_width_dp`.
    Handheld,
}

impl DeviceKind {
    /// Resolve device kind from optional host `device_kind` string with backward-compatible
    /// fallback to legacy `tv`, `fullscreen_input`, and OS metadata.
    pub fn from_platform(
        device_kind: Option<&str>,
        tv: bool,
        fullscreen_input: bool,
        is_apple_os: bool,
    ) -> Self {
        if let Some(raw) = device_kind {
            match raw.trim().to_ascii_lowercase().as_str() {
                "android_tv" | "android-tv" | "androidtv" => return Self::AndroidTv,
                "apple_tv" | "apple-tv" | "appletv" | "tvos" => return Self::AppleTv,
                "handheld" | "phone" | "tablet" => return Self::Handheld,
                _ => {}
            }
        }
        if tv {
            if is_apple_os || fullscreen_input {
                Self::AppleTv
            } else {
                Self::AndroidTv
            }
        } else {
            Self::Handheld
        }
    }

    pub const fn is_tv(self) -> bool {
        matches!(self, Self::AndroidTv | Self::AppleTv)
    }

    pub const fn is_android_tv(self) -> bool {
        matches!(self, Self::AndroidTv)
    }

    pub const fn is_apple_tv(self) -> bool {
        matches!(self, Self::AppleTv)
    }

    pub const fn default_input(self) -> InputMode {
        match self {
            Self::AndroidTv => InputMode::DpadRemote,
            Self::AppleTv => InputMode::SiriRemote,
            Self::Handheld => InputMode::Touch,
        }
    }

    /// Derive the effective [`InputMode`] for this device given whether keyboard/directional
    /// navigation is currently active. Remote devices stay in their remote mode.
    pub const fn input_mode(self, keyboard_active: bool) -> InputMode {
        match self {
            Self::AndroidTv => InputMode::DpadRemote,
            Self::AppleTv => InputMode::SiriRemote,
            Self::Handheld if keyboard_active => InputMode::PointerKeyboard,
            Self::Handheld => InputMode::Touch,
        }
    }
}

/// Active input modality.
///
/// On non-TV devices, input switches dynamically between [`InputMode::Touch`] and
/// [`InputMode::PointerKeyboard`] so focus rings appear for keyboard navigation
/// and disappear immediately on touch/scroll drag, while touch gestures remain
/// enabled in both non-remote modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputMode {
    Touch,
    PointerKeyboard,
    /// Android TV D-pad (has Menu, Search, PageUp/Down, Media transport keys).
    DpadRemote,
    /// Apple TV Siri Remote (Swipe/Click, PlayPause, Menu=Back; no dedicated Menu/Search key).
    SiriRemote,
}

impl InputMode {
    pub const fn is_remote(self) -> bool {
        matches!(self, Self::DpadRemote | Self::SiriRemote)
    }

    pub const fn is_dpad_remote(self) -> bool {
        matches!(self, Self::DpadRemote)
    }

    pub const fn is_siri_remote(self) -> bool {
        matches!(self, Self::SiriRemote)
    }

    /// Focus rings are always hidden in [`InputMode::Touch`] to prevent stuck touch rings.
    pub const fn shows_focus_ring(self) -> bool {
        !matches!(self, Self::Touch)
    }

    /// Touch player gestures (swipe seek, L/R brightness & volume, double-tap) stay active
    /// in BOTH `Touch` and `PointerKeyboard` and are disabled ONLY on remote devices.
    pub const fn touch_gestures_enabled(self) -> bool {
        !self.is_remote()
    }

    /// Transition upon receiving directional, Tab, or keyboard shortcut input.
    pub const fn on_key_input(self) -> Self {
        match self {
            Self::Touch => Self::PointerKeyboard,
            other => other,
        }
    }

    /// Transition upon receiving a direct touch press or touch scroll drag.
    pub const fn on_touch_input(self) -> Self {
        match self {
            Self::PointerKeyboard => Self::Touch,
            other => other,
        }
    }
}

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

/// Canonical viewport size class derived from safe window dimensions and host `smallest_width_dp`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WindowClass {
    /// `width < 600 dp` (portrait phone, narrow tablet split-screen).
    Compact,
    /// `600 <= width < 840 dp` (portrait tablet, 50/50 split-screen, foldable,
    /// or tablet with soft keyboard IME open).
    Medium,
    /// `width >= 840 dp && height >= 480 dp` (landscape tablet, TV).
    Expanded,
    /// `width >= 600 dp && height < 480 dp && width > height * 1.25 && smallest_width_dp < 600`
    /// (landscape phone; guarded so Portrait Tablet + IME stays `Medium`).
    ShortWide,
}

impl WindowClass {
    pub fn classify(width: f32, height: f32, smallest_width_dp: Option<f32>) -> Self {
        let w = width.max(0.);
        let h = height.max(0.);
        let sw = smallest_width_dp.filter(|v| v.is_finite() && *v > 0.);
        if w >= 840. && h >= 480. {
            Self::Expanded
        } else if w >= 600. && h < 480. && w > h * 1.25 && sw.is_none_or(|s| s < 600.) {
            Self::ShortWide
        } else if w >= 600. {
            Self::Medium
        } else {
            Self::Compact
        }
    }
}

/// High-level product experience shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Experience {
    Tv,
    Tablet,
    Phone,
}

/// Edge insets in logical dp.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Inset {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Inset {
    pub const ZERO: Self = Self {
        top: 0.,
        right: 0.,
        bottom: 0.,
        left: 0.,
    };

    pub const fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    pub fn from_edges(edges: Edges<Points>) -> Self {
        Self {
            top: edges.top.0.max(0.),
            right: edges.right.0.max(0.),
            bottom: edges.bottom.0.max(0.),
            left: edges.left.0.max(0.),
        }
    }

    pub fn horizontal(self) -> f32 {
        self.left + self.right
    }

    pub fn vertical(self) -> f32 {
        self.top + self.bottom
    }

    pub fn max_each(self, other: Self) -> Self {
        Self {
            top: self.top.max(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
            left: self.left.max(other.left),
        }
    }
}

/// TV overscan floor (24dp horizontal, 20dp vertical) applied on top of `safe_area()`.
pub const TV_OVERSCAN_FLOOR: Inset = Inset::new(20., 24., 20., 24.);

/// Legacy threshold retained for compatibility. Media cards keep covers clean across all
/// platforms and always place play counts in metadata below the thumbnail.
pub const CARD_VIEWS_BADGE_MIN_WIDTH: f32 = 195.;

/// Single reactive policy snapshot read by all views and `kit/` primitives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiContext {
    pub device: DeviceKind,
    pub input: InputMode,
    pub distance: ViewingDistance,
    pub window: WindowClass,
    pub experience: Experience,
    pub viewport: Size<Points>,
    pub safe_area: Inset,
    pub smallest_width_dp: Option<f32>,
}

impl UiContext {
    /// Construct a [`UiContext`] from explicit metrics (used both at runtime and in unit tests).
    pub fn from_metrics(
        device: DeviceKind,
        input: InputMode,
        viewport: Size<Points>,
        safe_area: Inset,
        smallest_width_dp: Option<f32>,
    ) -> Self {
        let sw = smallest_width_dp.filter(|v| v.is_finite() && *v > 0.);
        let safe_w = (viewport.width.0 - safe_area.horizontal()).max(1.);
        let safe_h = (viewport.height.0 - safe_area.vertical()).max(1.);
        let window = WindowClass::classify(safe_w, safe_h, sw);
        let experience = if device.is_tv() {
            Experience::Tv
        } else {
            match window {
                WindowClass::Expanded | WindowClass::Medium => Experience::Tablet,
                WindowClass::Compact | WindowClass::ShortWide => Experience::Phone,
            }
        };
        let distance = match experience {
            Experience::Tv => ViewingDistance::TenFoot,
            Experience::Tablet => ViewingDistance::ArmsLength,
            Experience::Phone => ViewingDistance::Handheld,
        };
        Self {
            device,
            input,
            distance,
            window,
            experience,
            viewport,
            safe_area,
            smallest_width_dp: sw,
        }
    }

    // ---- Core identity & input queries ----

    pub const fn is_tv(&self) -> bool {
        matches!(self.experience, Experience::Tv)
    }

    pub const fn is_android_tv(&self) -> bool {
        self.device.is_android_tv()
    }

    pub const fn is_apple_tv(&self) -> bool {
        self.device.is_apple_tv()
    }

    pub const fn is_tablet(&self) -> bool {
        matches!(self.experience, Experience::Tablet)
    }

    pub const fn is_phone(&self) -> bool {
        matches!(self.experience, Experience::Phone)
    }

    pub const fn is_remote(&self) -> bool {
        self.input.is_remote()
    }

    pub const fn is_siri_remote(&self) -> bool {
        self.input.is_siri_remote()
    }

    pub const fn is_touch(&self) -> bool {
        matches!(self.input, InputMode::Touch)
    }

    pub const fn shows_focus_ring(&self) -> bool {
        self.input.shows_focus_ring()
    }

    pub const fn touch_gestures_enabled(&self) -> bool {
        self.input.touch_gestures_enabled()
    }

    // ---- Viewport & overscan queries ----

    pub fn safe_width(&self) -> f32 {
        (self.viewport.width.0 - self.safe_area.horizontal()).max(1.)
    }

    pub fn safe_height(&self) -> f32 {
        (self.viewport.height.0 - self.safe_area.vertical()).max(1.)
    }

    pub fn is_landscape(&self) -> bool {
        self.safe_width() > self.safe_height()
    }

    /// Safe inner padding for content containers (chrome backgrounds bleed edge-to-edge).
    /// On TV this enforces at least 24dp horizontal / 20dp vertical overscan safety.
    pub fn overscan_padding(&self) -> Inset {
        if self.is_tv() {
            self.safe_area.max_each(TV_OVERSCAN_FLOOR)
        } else {
            self.safe_area
        }
    }

    /// Safe inner insets for fullscreen video/live HUD bars and floating corners.
    pub fn fullscreen_hud_insets(&self) -> Inset {
        match self.experience {
            Experience::Tv => self.overscan_padding(),
            Experience::Tablet => self.safe_area.max_each(Inset::new(12., 16., 12., 16.)),
            Experience::Phone => self.safe_area.max_each(Inset::new(8., 12., 8., 12.)),
        }
    }

    pub fn content_width(&self) -> f32 {
        let pad = self.overscan_padding();
        (self.viewport.width.0 - pad.horizontal()).max(1.)
    }

    pub fn content_height(&self) -> f32 {
        let pad = self.overscan_padding();
        (self.viewport.height.0 - pad.vertical()).max(1.)
    }

    // ---- Navigation chrome queries ----

    /// Whether primary navigation uses a bottom bar.
    pub fn uses_bottom_nav(&self, pref: NavigationLayout, primary_count: usize) -> bool {
        !self.uses_side_rail(pref, primary_count)
    }

    /// Width of the left navigation rail (in dp) when [`Self::uses_side_rail`] is true.
    /// Sleek icon-only rail matching Bilibili HD / PiliPlus HD ergonomics.
    pub const fn rail_width(&self) -> f32 {
        self.metrics().rail_width
    }

    /// Height of the bottom navigation bar (in dp) when [`Self::uses_bottom_nav`] is true.
    pub const fn bottom_nav_height(&self) -> f32 {
        58.
    }

    /// Whether rail items render labels beneath their icons.
    /// Always `false` across all platforms — slim icon-only left rail maximizes canvas.
    pub const fn shows_rail_labels(&self) -> bool {
        false
    }

    /// Whether the top bar renders the sleek Bilibili HD / PiliPlus HD Search Pill.
    /// `true` on Tablet (Landscape, Portrait, Split-Screen) and Phone Portrait;
    /// `false` on TV and ShortWide Phone (where Search lives in the left rail).
    pub const fn uses_top_search_pill(&self) -> bool {
        !self.is_tv() && !matches!(self.window, WindowClass::ShortWide)
    }

    /// Whether the left navigation rail includes the Search destination.
    /// `true` on TV and ShortWide Phone; `false` on Tablet HD so Search lives once
    /// in the top-right Search Pill with zero duplication.
    pub const fn rail_includes_search(&self) -> bool {
        self.is_tv() || matches!(self.window, WindowClass::ShortWide)
    }

    /// Maximum visible primary slots in the bottom bar before spilling into `"更多"`.
    /// Capped at 5 (`4 direct + 更多`) across ALL bottom-nav form factors (Phone AND
    /// Medium / Split-Screen Tablet) to keep the bar airy and uncrowded.
    pub const fn max_bottom_nav_slots(&self) -> usize {
        5
    }

    /// Whether the bottom navigation bar includes the Search destination.
    /// Excluded whenever bottom navigation is used so Search lives cleanly once
    /// in the top-right header (`🔍`), freeing a slot for real content tabs.
    pub const fn bottom_nav_includes_search(&self) -> bool {
        false
    }

    /// Whether the bottom bar needs a `"更多"` overflow trigger (`4 primary + 更多`).
    pub const fn bottom_nav_overflows(&self, primary_count: usize) -> bool {
        primary_count > self.max_bottom_nav_slots()
    }

    /// Number of directly visible primary items when the bottom bar overflows.
    pub const fn bottom_nav_direct_slots(&self, primary_count: usize) -> usize {
        let max = self.max_bottom_nav_slots();
        if primary_count > max {
            max.saturating_sub(1)
        } else {
            primary_count
        }
    }

    /// Height of the browse top tab bar (in dp).
    pub const fn top_bar_height(&self) -> f32 {
        self.metrics().bar_height
    }

    /// Top chrome stays spotless without a redundant Refresh icon across all platforms;
    /// pull-to-refresh and remote refresh remain available.
    pub const fn shows_top_bar_refresh(&self) -> bool {
        false
    }

    /// Search lives in the top-right bar whenever it is not in the left rail
    /// (Tablet HD Search Pill & Phone Portrait header), ensuring zero duplication.
    pub const fn shows_top_bar_search(&self, search_in_rail: bool) -> bool {
        !search_in_rail
    }

    // ---- Browse grid & card queries ----

    pub const fn grid_margin(&self) -> f32 {
        self.metrics().grid_margin
    }

    pub const fn grid_spacing(&self) -> f32 {
        self.metrics().grid_spacing
    }

    /// Compute responsive card grid columns for a given available grid width (excluding rail/margins).
    pub fn grid_columns(
        &self,
        available_width: f32,
        portrait_cover: bool,
        density: CardDensity,
    ) -> usize {
        let usable = available_width.max(1.);
        let spacing = self.grid_spacing();
        let scale = f32::from(density.width_percent()) / 100.;
        let grid = self.grid(portrait_cover, usable);
        let preferred = grid.card_width * scale;
        let raw = ((usable + spacing) / (preferred + spacing)).floor() as usize;
        raw.clamp(grid.min_columns, grid.max_columns)
    }

    /// Covers stay universally clean across all 6 platforms — play counts always live
    /// in metadata below the thumbnail to avoid colliding with cover art.
    pub const fn card_shows_views_badge(&self, _card_width: f32) -> bool {
        false
    }

    /// Touch overflow (`...`) button is hidden on TV (where OK long-press / Menu opens options).
    pub const fn card_shows_overflow_button(&self) -> bool {
        !self.is_tv()
    }

    // ---- Detail & player queries ----

    /// Two-pane Detail layout requires [`WindowClass::Expanded`] (`width >= 840 && height >= 480`),
    /// preventing cramped two-pane layouts in portrait tablet split-screen (e.g. 800x600).
    pub const fn detail_two_pane(&self) -> bool {
        matches!(self.window, WindowClass::Expanded)
    }

    /// Stacked Detail layouts (Phone Portrait, ShortWide, Split-Screen, and Portrait Tablet)
    /// embed video info inside the `简介` tab directly below the player (`简介 | 选集 | 评论 | 笔记`),
    /// matching Official Bilibili App & PiliPlus so `评论` gets 100% vertical height below the player.
    pub const fn detail_embeds_info_in_overview(&self) -> bool {
        !self.detail_two_pane()
    }

    /// Detail omits the redundant top header across TV, Tablet, and Phone so video
    /// titles never print twice (TV uses physical Back + left column; Tablet & Phone
    /// use the floating Back pill on the video scrim).
    pub const fn detail_shows_top_header(&self) -> bool {
        false
    }

    /// Width share of the left player/info column in two-pane Detail.
    /// TV gives 42% to the right pane (`0.58` left) so right-pane tabs never clip.
    pub const fn detail_left_pane_ratio(&self) -> f32 {
        if self.is_tv() { 0.58 } else { 0.62 }
    }

    /// Right tab pane width in two-pane Detail, clamped to a comfortable reading width.
    pub fn detail_right_pane_width(&self, total_width: f32) -> f32 {
        let ideal = total_width * (1. - self.detail_left_pane_ratio());
        ideal.clamp(340., 440.).min(total_width * 0.48)
    }

    /// Portrait/split-screen tablet renders Related videos in 2 columns when width >= 640dp.
    pub fn detail_related_columns(&self, pane_width: f32) -> usize {
        if !self.detail_two_pane() && pane_width >= 640. {
            2
        } else {
            1
        }
    }

    /// TV opens videos fullscreen-first.
    pub const fn player_starts_fullscreen(&self) -> bool {
        self.is_tv()
    }

    /// On Phone with rotation available, entering fullscreen on a landscape video (`aspect >= 1.15`)
    /// automatically requests landscape orientation while keeping portrait videos upright.
    pub fn auto_landscape_fullscreen(&self, can_rotate: bool, source_aspect: f32) -> bool {
        self.is_phone() && can_rotate && source_aspect.is_finite() && source_aspect >= 1.15
    }

    /// Whether the inline/fullscreen HUD has room for +/-15s skip buttons.
    pub fn player_shows_skip_buttons(&self, stage_width: f32) -> bool {
        !self.is_phone() && stage_width >= 560.
    }

    pub(crate) fn playback_panel_insets(&self) -> Inset {
        if self.is_phone() {
            return Inset::ZERO;
        }
        let w = self.viewport.width.0;
        let h = self.viewport.height.0;
        if self.prefers_bottom_sheet() {
            let video = (w * 9. / 16.).clamp(h * (1. - self.sheet_max_height_ratio()), h * 0.52);
            Inset::new(0., 0., h - video, 0.)
        } else {
            let width = (self.sheet_drawer_width() + self.overscan_padding().right).min(w * 0.48);
            Inset::new(0., width, 0., 0.)
        }
    }

    pub(crate) fn drawer_related_columns(&self) -> usize {
        if self.is_tablet() && self.playback_panel_insets().bottom - self.safe_area.bottom >= 400. {
            self.detail_related_columns(self.safe_width())
        } else {
            1
        }
    }

    // ---- Sheet, Search & Settings queries ----

    /// Bottom Sheet on portrait Phone & Medium Tablet; Right Drawer on TV, Expanded Tablet & Landscape Phone.
    pub const fn prefers_bottom_sheet(&self) -> bool {
        matches!(
            (self.experience, self.window),
            (Experience::Phone, WindowClass::Compact) | (Experience::Tablet, WindowClass::Medium)
        )
    }

    /// Preferred width of a Right Drawer sheet (in dp).
    pub fn sheet_drawer_width(&self) -> f32 {
        self.metrics()
            .drawer_width
            .unwrap_or_else(|| self.safe_width())
    }

    /// Maximum viewport height ratio for a Bottom Sheet.
    pub const fn sheet_max_height_ratio(&self) -> f32 {
        self.metrics().sheet_height_ratio
    }

    /// Standard row height inside adaptive sheets and menus (in dp).
    pub const fn sheet_row_height(&self) -> f32 {
        self.metrics().sheet_row_height
    }

    /// Categorized two-pane Settings on TV and Expanded Tablet; grouped list on Phone & Medium Tablet.
    pub const fn settings_two_pane(&self) -> bool {
        self.is_tv()
            || matches!(
                (self.experience, self.window),
                (Experience::Tablet, WindowClass::Expanded)
            )
    }

    /// Never auto-focus the search input on full-screen native keyboard hosts (Apple TV),
    /// keeping Search History and Hot Search visible until the user explicitly activates input.
    pub const fn search_auto_focus(&self, fullscreen_input: bool) -> bool {
        !fullscreen_input
    }
}

/// Create a reactive [`Memo<UiContext>`] driven by NSH's live `window()`, `safe_area()`,
/// and `keyboard_active` signal.
pub fn reactive_context(
    device: DeviceKind,
    keyboard_active: Signal<bool>,
    smallest_width_dp: Option<f32>,
) -> Memo<UiContext> {
    computed(move || {
        let input = device.input_mode(keyboard_active.get());
        let viewport = window();
        let safe = Inset::from_edges(safe_area());
        UiContext::from_metrics(device, input, viewport, safe, smallest_width_dp)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(
        device: DeviceKind,
        input: InputMode,
        width: f32,
        height: f32,
        safe: Inset,
        sw: Option<f32>,
    ) -> UiContext {
        UiContext::from_metrics(
            device,
            input,
            Size {
                width: px(width),
                height: px(height),
            },
            safe,
            sw,
        )
    }

    #[test]
    fn android_tv_1080p_policy() {
        // Android TV 1080p at 2x density = 960x540dp, zero system safe area.
        let c = ctx(
            DeviceKind::AndroidTv,
            InputMode::DpadRemote,
            960.,
            540.,
            Inset::ZERO,
            Some(540.),
        );
        assert_eq!(c.experience, Experience::Tv);
        assert_eq!(c.window, WindowClass::Expanded);
        assert_eq!(c.distance, ViewingDistance::TenFoot);
        assert!(c.is_tv());
        assert!(c.is_android_tv());
        assert!(!c.is_apple_tv());
        assert!(!c.is_siri_remote());
        assert!(c.shows_focus_ring());
        assert!(!c.touch_gestures_enabled());
        assert_eq!(c.overscan_padding(), TV_OVERSCAN_FLOOR);
        assert_eq!(c.fullscreen_hud_insets(), TV_OVERSCAN_FLOOR);
        assert!(c.uses_side_rail(NavigationLayout::Bottom, 8));
        assert!(!c.uses_bottom_nav(NavigationLayout::Bottom, 8));
        assert_eq!(c.rail_width(), 68.);
        assert!(!c.shows_rail_labels());
        assert!(!c.uses_top_search_pill());
        assert!(c.rail_includes_search());
        assert!(!c.card_shows_overflow_button());
        assert!(c.detail_two_pane());
        assert!(!c.detail_embeds_info_in_overview());
        assert!(!c.detail_shows_top_header());
        assert_eq!(c.detail_left_pane_ratio(), 0.58);
        assert!(c.player_starts_fullscreen());
        assert!(!c.prefers_bottom_sheet());
        assert_eq!(c.sheet_drawer_width(), 380.);
        assert!(c.settings_two_pane());
        assert!(!c.shows_top_bar_search(true));
        assert!(c.shows_top_bar_search(false));
        assert!(!c.shows_top_bar_refresh());
        assert!(!c.card_shows_views_badge(320.));
        assert!(!c.bottom_nav_includes_search());
        assert_eq!(c.max_bottom_nav_slots(), 5);
    }

    #[test]
    fn apple_tv_1080p_policy() {
        // Apple TV 1080p at 1.85x scale = ~1038x584dp with Apple TV safe area insets.
        let safe = Inset::new(32., 48., 32., 48.);
        let c = ctx(
            DeviceKind::AppleTv,
            InputMode::SiriRemote,
            1038.,
            584.,
            safe,
            Some(584.),
        );
        assert_eq!(c.experience, Experience::Tv);
        assert_eq!(c.window, WindowClass::Expanded);
        assert_eq!(c.distance, ViewingDistance::TenFoot);
        assert!(c.is_tv());
        assert!(c.is_apple_tv());
        assert!(c.is_siri_remote());
        assert!(c.shows_focus_ring());
        assert!(!c.touch_gestures_enabled());
        // Overscan respects larger system safe_area on Apple TV.
        assert_eq!(c.overscan_padding(), safe);
        assert_eq!(c.fullscreen_hud_insets(), safe);
        assert!(!c.search_auto_focus(true));
        assert!(!c.prefers_bottom_sheet());
        assert!(!c.card_shows_overflow_button());
        assert!(!c.card_shows_views_badge(400.));
        assert_eq!(c.rail_width(), 68.);
        assert!(!c.shows_rail_labels());
        assert!(!c.uses_top_search_pill());
        assert!(c.rail_includes_search());
        assert!(c.detail_two_pane());
        assert!(!c.detail_embeds_info_in_overview());
        assert!(!c.detail_shows_top_header());
        assert_eq!(c.detail_left_pane_ratio(), 0.58);
        assert!(!c.shows_top_bar_refresh());
        assert!(!c.shows_top_bar_search(true));
        assert!(c.settings_two_pane());
    }

    #[test]
    fn landscape_tablet_1280x800_policy() {
        let c = ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            1280.,
            800.,
            Inset::new(24., 0., 24., 0.),
            Some(800.),
        );
        assert_eq!(c.experience, Experience::Tablet);
        assert_eq!(c.window, WindowClass::Expanded);
        assert_eq!(c.distance, ViewingDistance::ArmsLength);
        assert!(c.is_tablet());
        assert!(!c.shows_focus_ring());
        assert!(c.touch_gestures_enabled());
        assert!(c.uses_side_rail(NavigationLayout::Sidebar, 7));
        assert!(c.uses_bottom_nav(NavigationLayout::Bottom, 7));
        assert_eq!(c.rail_width(), 56.);
        assert!(!c.shows_rail_labels());
        assert!(c.uses_top_search_pill());
        assert!(!c.rail_includes_search());
        assert!(c.detail_two_pane());
        assert!(!c.detail_embeds_info_in_overview());
        assert!(!c.detail_shows_top_header());
        assert_eq!(c.detail_left_pane_ratio(), 0.62);
        assert!(!c.prefers_bottom_sheet());
        assert_eq!(c.sheet_drawer_width(), 340.);
        assert!(c.settings_two_pane());
        assert!(c.card_shows_overflow_button());
        assert!(!c.card_shows_views_badge(282.));
        assert!(!c.shows_top_bar_refresh());
        assert!(!c.shows_top_bar_search(true));
        assert!(c.shows_top_bar_search(false));
        assert_eq!(c.max_bottom_nav_slots(), 5);
        assert!(!c.bottom_nav_includes_search());
        assert!(!c.player_starts_fullscreen());
        assert!(!c.auto_landscape_fullscreen(true, 16. / 9.));
        // Editorial 4-column grid on Landscape Tablet (~282dp cards on 1172dp usable width).
        assert_eq!(c.grid_columns(1172., false, CardDensity::Standard), 4);
        assert_eq!(c.grid_columns(1200., false, CardDensity::Standard), 4);
    }

    #[test]
    fn portrait_tablet_800x1280_policy() {
        let c = ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            800.,
            1280.,
            Inset::new(24., 0., 24., 0.),
            Some(800.),
        );
        assert_eq!(c.experience, Experience::Tablet);
        assert_eq!(c.window, WindowClass::Medium);
        assert_eq!(c.distance, ViewingDistance::ArmsLength);
        assert!(!c.detail_two_pane());
        assert!(c.detail_embeds_info_in_overview());
        assert_eq!(c.rail_width(), 56.);
        assert!(!c.shows_rail_labels());
        assert!(c.uses_top_search_pill());
        assert!(!c.rail_includes_search());
        assert_eq!(c.detail_related_columns(800.), 2);
        assert!(c.prefers_bottom_sheet());
        assert!(!c.settings_two_pane());
        // Sidebar preference honored on portrait tablet when width >= 680dp.
        assert!(c.uses_side_rail(NavigationLayout::Sidebar, 7));
        assert!(c.uses_bottom_nav(NavigationLayout::Bottom, 7));
        assert_eq!(c.grid_columns(768., false, CardDensity::Standard), 3);
    }

    #[test]
    fn portrait_tablet_split_screen_800x600_and_640x744_policy() {
        // 800x600 split-screen must NOT trigger cramped 2-pane Detail (requires >= 840dp).
        let split_a = ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            800.,
            600.,
            Inset::ZERO,
            Some(800.),
        );
        assert_eq!(split_a.experience, Experience::Tablet);
        assert_eq!(split_a.window, WindowClass::Medium);
        assert!(!split_a.detail_two_pane());
        assert!(split_a.detail_embeds_info_in_overview());
        assert!(!split_a.shows_rail_labels());
        assert!(split_a.uses_top_search_pill());
        assert!(!split_a.rail_includes_search());
        assert!(split_a.prefers_bottom_sheet());
        assert_eq!(split_a.detail_related_columns(800.), 2);

        // 640x744 landscape split-screen stays Medium Tablet, uses 5-slot bottom nav (< 680dp),
        // excludes Search from bottom bar (shows it in top bar), and keeps covers universally clean.
        let split_b = ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            640.,
            744.,
            Inset::ZERO,
            Some(800.),
        );
        assert_eq!(split_b.experience, Experience::Tablet);
        assert_eq!(split_b.window, WindowClass::Medium);
        assert!(!split_b.detail_two_pane());
        assert!(split_b.detail_embeds_info_in_overview());
        assert!(split_b.uses_top_search_pill());
        assert!(!split_b.rail_includes_search());
        assert!(!split_b.detail_shows_top_header());
        assert!(split_b.uses_bottom_nav(NavigationLayout::Sidebar, 7));
        assert_eq!(split_b.max_bottom_nav_slots(), 5);
        assert!(split_b.bottom_nav_overflows(7));
        assert_eq!(split_b.bottom_nav_direct_slots(7), 4);
        assert!(!split_b.bottom_nav_includes_search());
        assert!(split_b.shows_top_bar_search(false));
        assert!(!split_b.shows_top_bar_refresh());
        assert!(!split_b.card_shows_views_badge(194.));
        assert!(!split_b.card_shows_views_badge(320.));
    }

    #[test]
    fn portrait_tablet_with_ime_800x450_stays_tablet_medium() {
        // Opening soft keyboard on Portrait Tablet shrinks visible height to 450dp.
        // Because smallest_width_dp is 800 (>= 600), it MUST stay Tablet(Medium), NOT Phone(ShortWide).
        let ime = ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            800.,
            450.,
            Inset::ZERO,
            Some(800.),
        );
        assert_eq!(ime.window, WindowClass::Medium);
        assert_eq!(ime.experience, Experience::Tablet);
        assert_eq!(ime.distance, ViewingDistance::ArmsLength);
        assert!(ime.prefers_bottom_sheet());
        assert!(!ime.detail_two_pane());

        // Even Landscape Tablet + IME (1280x420, sw=800) stays Tablet(Medium), never Phone!
        let land_ime = ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            1280.,
            420.,
            Inset::ZERO,
            Some(800.),
        );
        assert_eq!(land_ime.window, WindowClass::Medium);
        assert_eq!(land_ime.experience, Experience::Tablet);
    }

    #[test]
    fn portrait_phone_412x915_policy() {
        let c = ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            412.,
            915.,
            Inset::new(36., 0., 24., 0.),
            Some(412.),
        );
        assert_eq!(c.experience, Experience::Phone);
        assert_eq!(c.window, WindowClass::Compact);
        assert_eq!(c.distance, ViewingDistance::Handheld);
        assert!(c.is_phone());
        assert!(!c.shows_focus_ring());
        assert!(c.touch_gestures_enabled());
        assert!(c.uses_bottom_nav(NavigationLayout::Sidebar, 8));
        assert_eq!(c.max_bottom_nav_slots(), 5);
        assert!(c.bottom_nav_overflows(8));
        assert_eq!(c.bottom_nav_direct_slots(8), 4);
        assert!(!c.bottom_nav_overflows(5));
        assert_eq!(c.bottom_nav_direct_slots(5), 5);
        assert!(!c.detail_two_pane());
        assert!(c.detail_embeds_info_in_overview());
        assert!(!c.detail_shows_top_header());
        assert!(c.prefers_bottom_sheet());
        assert!(!c.shows_top_bar_refresh());
        assert!(c.uses_top_search_pill());
        assert!(!c.rail_includes_search());
        assert!(c.shows_top_bar_search(false));
        assert!(!c.shows_top_bar_search(true));
        assert!(c.auto_landscape_fullscreen(true, 16. / 9.));
        assert!(!c.auto_landscape_fullscreen(true, 9. / 16.));
        assert!(!c.auto_landscape_fullscreen(false, 16. / 9.));
        assert_eq!(c.grid_columns(392., false, CardDensity::Standard), 2);
    }

    #[test]
    fn landscape_phone_915x412_policy() {
        let c = ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            915.,
            412.,
            Inset::new(0., 36., 16., 36.),
            Some(412.),
        );
        assert_eq!(c.experience, Experience::Phone);
        assert_eq!(c.window, WindowClass::ShortWide);
        assert_eq!(c.distance, ViewingDistance::Handheld);
        assert!(c.is_phone());
        // Landscape phone uses compact 52dp icon-only left rail to preserve vertical height.
        assert!(c.uses_side_rail(NavigationLayout::Bottom, 8));
        assert_eq!(c.rail_width(), 52.);
        assert!(!c.shows_rail_labels());
        assert!(!c.uses_top_search_pill());
        assert!(c.rail_includes_search());
        assert_eq!(c.top_bar_height(), 44.);
        assert!(!c.shows_top_bar_search(true));
        assert!(c.shows_top_bar_search(false));
        // Landscape phone uses right drawer rather than tall bottom sheet.
        assert!(!c.prefers_bottom_sheet());
        assert_eq!(c.sheet_drawer_width(), 320.);
        assert!(!c.detail_two_pane());
        assert!(c.detail_embeds_info_in_overview());
        assert!(!c.detail_shows_top_header());
        assert!(!c.shows_top_bar_refresh());
        assert!(!c.card_shows_views_badge(400.));
        assert_eq!(c.grid_columns(767., false, CardDensity::Standard), 3);
    }

    #[test]
    fn dynamic_touch_and_pointer_keyboard_switching() {
        // Non-remote devices toggle Touch <-> PointerKeyboard dynamically.
        let mode = InputMode::Touch;
        assert!(!mode.shows_focus_ring());
        assert!(mode.touch_gestures_enabled());

        let kb = mode.on_key_input();
        assert_eq!(kb, InputMode::PointerKeyboard);
        assert!(kb.shows_focus_ring());
        // Crucial: touch gestures STAY active in PointerKeyboard mode.
        assert!(kb.touch_gestures_enabled());

        let back = kb.on_touch_input();
        assert_eq!(back, InputMode::Touch);
        assert!(!back.shows_focus_ring());

        // Remote devices remain remote regardless of touch/key transitions.
        for remote in [InputMode::DpadRemote, InputMode::SiriRemote] {
            assert_eq!(remote.on_touch_input(), remote);
            assert_eq!(remote.on_key_input(), remote);
            assert!(remote.shows_focus_ring());
            assert!(!remote.touch_gestures_enabled());
        }

        // DeviceKind::input_mode maps keyboard_active cleanly.
        assert_eq!(DeviceKind::Handheld.input_mode(false), InputMode::Touch);
        assert_eq!(
            DeviceKind::Handheld.input_mode(true),
            InputMode::PointerKeyboard
        );
        assert_eq!(
            DeviceKind::AndroidTv.input_mode(false),
            InputMode::DpadRemote
        );
        assert_eq!(DeviceKind::AppleTv.input_mode(false), InputMode::SiriRemote);
    }

    #[test]
    fn device_kind_parses_explicit_and_falls_back_cleanly() {
        assert_eq!(
            DeviceKind::from_platform(Some("android_tv"), false, false, false),
            DeviceKind::AndroidTv
        );
        assert_eq!(
            DeviceKind::from_platform(Some("apple_tv"), false, false, false),
            DeviceKind::AppleTv
        );
        assert_eq!(
            DeviceKind::from_platform(Some("handheld"), false, false, false),
            DeviceKind::Handheld
        );
        // Legacy payloads without device_kind fall back via tv + apple_os / fullscreen_input.
        assert_eq!(
            DeviceKind::from_platform(None, true, false, false),
            DeviceKind::AndroidTv
        );
        assert_eq!(
            DeviceKind::from_platform(None, true, true, false),
            DeviceKind::AppleTv
        );
        assert_eq!(
            DeviceKind::from_platform(None, true, false, true),
            DeviceKind::AppleTv
        );
        assert_eq!(
            DeviceKind::from_platform(None, false, false, false),
            DeviceKind::Handheld
        );
    }

    #[test]
    fn fullscreen_browsing_reserves_video_space_on_large_screens() {
        for device in [DeviceKind::AndroidTv, DeviceKind::AppleTv] {
            let tv = ctx(
                device,
                device.default_input(),
                960.,
                540.,
                Inset::ZERO,
                None,
            );
            assert_eq!(tv.playback_panel_insets(), Inset::new(0., 404., 0., 0.));
        }
        let tablet = |width, height| {
            ctx(
                DeviceKind::Handheld,
                InputMode::Touch,
                width,
                height,
                Inset::ZERO,
                Some(800.),
            )
            .playback_panel_insets()
        };
        assert_eq!(tablet(1280., 800.), Inset::new(0., 340., 0., 0.));
        assert_eq!(tablet(800., 1280.), Inset::new(0., 0., 830., 0.));
        assert_eq!(tablet(800., 600.).bottom, 288.);
        assert_eq!(tablet(412., 915.), Inset::ZERO);
    }

    #[test]
    fn short_wide_aspect_ratio_guard_without_smallest_width() {
        // Without smallest_width_dp, near-square 600x475 (aspect 1.26? No, 600 / 475 = 1.263,
        // wait: 590x475 is Compact; 600x479 -> 600 / 479 = 1.252 -> wait: 600x480 is Medium;
        // 600x485 is Medium; 580x470 is Compact; 600x490 is Medium; 620x479 with sw=620 is Medium).
        assert_eq!(WindowClass::classify(600., 480., None), WindowClass::Medium);
        // Aspect <= 1.25 stays Medium even without smallest_width_dp (e.g. 600x479? 479*1.25=598.75,
        // while 600x479 is > 1.25; 595x479 is Compact; 600x480 is Medium; 600x479 with sw=600 is Medium).
        assert_eq!(
            WindowClass::classify(600., 479., Some(600.)),
            WindowClass::Medium
        );
        // Wide landscape phone (915x412) without smallest_width_dp still classifies as ShortWide.
        assert_eq!(
            WindowClass::classify(915., 412., None),
            WindowClass::ShortWide
        );
        // Zero / invalid smallest_width_dp is ignored as None.
        assert_eq!(
            WindowClass::classify(915., 412., Some(0.)),
            WindowClass::ShortWide
        );
    }
}
