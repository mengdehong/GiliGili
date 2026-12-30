//! Unified multi-platform UI policy for Android TV, Apple TV, Tablet, and Phone.
//!
//! Replaces scattered `tv` / `compact` / `landscape` / magic-number checks with
//! a single reactive [`UiContext`] derived from device kind, active input mode,
//! safe viewport dimensions, and host `smallest_width_dp`.

use nsh_client::preferences::SidebarWidths;
use nsh_core::prelude::*;
use ui_model::grid::CardDensity;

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
}

pub use ui_nsh_widgets::tokens::ViewingDistance;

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
        } else if w >= 600. && h < 480. && sw.is_none_or(|s| s < 600.) {
            Self::ShortWide
        } else if w >= 600. {
            Self::Medium
        } else {
            Self::Compact
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiFamily {
    Phone,
    LargeScreen,
}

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
    pub sidebars: SidebarWidths,
    pub multi_window: bool,
    pub card_overflow_button: bool,
}

impl ui_nsh_widgets::tokens::ControlContext for UiContext {
    fn controls(self) -> ui_nsh_widgets::tokens::ControlStyle {
        use ui_nsh_widgets::tokens::{ControlLayout, ControlStyle};
        let layout = match self.experience {
            Experience::Phone => ControlLayout::Phone,
            Experience::Tablet => ControlLayout::Desktop,
            Experience::Tv => ControlLayout::Tv,
        };
        ControlStyle {
            layout,
            radii: Default::default(),
            typography: crate::tokens::TypeScale::for_distance(self.distance),
            scale: crate::tokens::ControlScale::for_distance(self.distance),
            focus_visible: self.shows_focus_ring(),
            safe_width: self.safe_width(),
            sheet_row_height: self.sheet_row_height(),
        }
    }

    fn tabs(self) -> ui_nsh_widgets::tabs::TabStyle {
        use ui_nsh_widgets::tabs::TabStyle;
        TabStyle {
            fit_touch_tabs: self.detail_two_pane(),
            ..TabStyle::new(self.controls())
        }
    }

    fn tab_min_width(self, label: &str) -> f32 {
        ui_model::design::toolbar_tab_width(label) * self.rail_scale()
    }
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
        } else if sw.map_or(
            matches!(window, WindowClass::Expanded | WindowClass::Medium),
            |v| v >= 600.,
        ) {
            Experience::Tablet
        } else {
            Experience::Phone
        };
        let input = if experience == Experience::Phone {
            InputMode::Touch
        } else {
            input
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
            sidebars: Default::default(),
            multi_window: false,
            card_overflow_button: !device.is_tv(),
        }
    }

    pub const fn with_multi_window(mut self, multi_window: bool) -> Self {
        self.multi_window = multi_window;
        self
    }

    pub const fn with_card_overflow_button(mut self, card_overflow_button: bool) -> Self {
        self.card_overflow_button = card_overflow_button;
        self
    }

    // ---- Core identity & input queries ----

    pub const fn is_tv(&self) -> bool {
        matches!(self.experience, Experience::Tv)
    }

    pub const fn is_apple_tv(&self) -> bool {
        self.device.is_apple_tv()
    }

    pub const fn is_tablet(&self) -> bool {
        matches!(self.experience, Experience::Tablet)
    }

    pub const fn family(&self) -> UiFamily {
        match self.experience {
            Experience::Phone => UiFamily::Phone,
            Experience::Tablet | Experience::Tv => UiFamily::LargeScreen,
        }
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

    pub const fn supports_keyboard_navigation(&self) -> bool {
        !self.is_phone()
    }

    pub const fn supports_shortcuts(&self) -> bool {
        self.is_tablet()
    }

    pub const fn supports_playback_wheel(&self) -> bool {
        !self.is_phone()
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

    pub fn overscan_padding(&self) -> Inset {
        match self.experience {
            Experience::Tv => self.safe_area.max_each(TV_OVERSCAN_FLOOR),
            Experience::Tablet | Experience::Phone => self.safe_area,
        }
    }

    pub fn fullscreen_hud_insets(&self) -> Inset {
        match self.experience {
            Experience::Tv => self.overscan_padding(),
            Experience::Tablet => self.safe_area.max_each(Inset::new(12., 16., 12., 16.)),
            Experience::Phone => self.safe_area.max_each(Inset::new(8., 12., 8., 12.)),
        }
    }

    pub fn playback_hud_insets(&self) -> Inset {
        let safe = self.safe_area;
        match self.experience {
            Experience::Tv => self.fullscreen_hud_insets(),
            Experience::Tablet => Inset::new(
                safe.top + 16.,
                safe.right + 18.,
                safe.bottom + 16.,
                safe.left + 18.,
            ),
            Experience::Phone => Inset::new(
                safe.top + 10.,
                safe.right + 18.,
                safe.bottom + 10.,
                safe.left + 18.,
            ),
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
    pub fn uses_bottom_nav(&self) -> bool {
        !self.uses_side_rail()
    }

    pub(crate) fn rail_scale(&self) -> f32 {
        match self.experience {
            Experience::Tv => 1.2,
            Experience::Tablet | Experience::Phone => 1.,
        }
    }

    pub(crate) fn rail_limit(&self) -> f32 {
        (self.content_width() * 0.2 / self.rail_scale())
            .floor()
            .min(f32::from(SidebarWidths::RAIL_MAX))
    }

    pub fn rail_width(&self) -> f32 {
        let base = self.metrics().rail_width;
        if self.is_tablet()
            && let Some(width) = self.sidebars.navigation
            && self.rail_limit() >= f32::from(SidebarWidths::RAIL_MIN)
        {
            return (f32::from(width).min(self.rail_limit()) * self.rail_scale())
                .round()
                .max(base);
        }
        base
    }

    pub const fn bottom_nav_height(&self) -> f32 {
        58.
    }

    pub(crate) fn rail_label_reveal(&self) -> f32 {
        match self.experience {
            Experience::Tablet => {
                let base = self.metrics().rail_width;
                ((self.rail_width() - base) / (f32::from(SidebarWidths::RAIL_MIN) - base))
                    .clamp(0., 1.)
            }
            Experience::Tv | Experience::Phone => {
                if self.shows_rail_labels() {
                    1.
                } else {
                    0.
                }
            }
        }
    }

    pub fn shows_rail_labels(&self) -> bool {
        self.is_tablet()
            && self.rail_width() > self.metrics().rail_width
            && self
                .sidebars
                .navigation
                .is_some_and(|width| width >= SidebarWidths::RAIL_MIN)
    }

    /// Height of the browse top tab bar (in dp).
    pub const fn top_bar_height(&self) -> f32 {
        self.metrics().bar_height
    }

    pub const fn shows_top_bar_refresh(&self) -> bool {
        matches!(self.family(), UiFamily::LargeScreen)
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
        let raw = usize::from(ui_model::design::grid_columns(usable, preferred, spacing));
        raw.clamp(grid.min_columns, grid.max_columns)
    }

    pub const fn card_shows_overflow_button(&self) -> bool {
        !self.is_tv() && self.card_overflow_button
    }

    // ---- Detail & player queries ----

    /// Two-pane Detail layout requires [`WindowClass::Expanded`] (`width >= 840 && height >= 480`),
    /// preventing cramped two-pane layouts in portrait tablet split-screen (e.g. 800x600).
    pub(crate) fn workspace_width(&self) -> f32 {
        (self.content_width() - self.rail_width()).max(1.)
    }

    pub(crate) fn comment_width(&self) -> f32 {
        ui_model::design::COMMENT_WIDTH * self.rail_scale()
    }

    pub fn detail_two_pane(&self) -> bool {
        self.expanded()
            && self.detail_content_width()
                >= self.stage_minimum() + self.sidebar_minimum() + self.detail_gap()
    }

    pub(crate) fn expanded(&self) -> bool {
        !self.is_phone() && self.window == WindowClass::Expanded
    }

    fn stage_minimum(&self) -> f32 {
        match self.experience {
            Experience::Tv => 400.,
            Experience::Tablet | Experience::Phone => ui_model::design::VIDEO_STAGE_MIN,
        }
    }

    fn sidebar_minimum(&self) -> f32 {
        match self.experience {
            Experience::Tv => 312.,
            Experience::Tablet | Experience::Phone => ui_model::design::PLAYER_SIDEBAR_MIN,
        }
    }

    pub(crate) fn detail_inset(&self) -> f32 {
        use ui_model::design;
        match self.experience {
            Experience::Tv => 0.,
            Experience::Tablet | Experience::Phone => {
                let room = self.workspace_width()
                    - self.stage_minimum()
                    - self.sidebar_minimum()
                    - self.detail_gap();
                (room * 0.5).clamp(design::ITEM_GAP, design::PAGE_INSET)
            }
        }
    }

    pub(crate) fn detail_content_width(&self) -> f32 {
        self.content_width() - self.rail_width() - 2. * self.detail_inset()
    }

    pub(crate) fn detail_vertical_inset(&self) -> f32 {
        self.detail_inset().min(ui_model::design::ITEM_GAP)
    }

    pub(crate) fn detail_content_height(&self) -> f32 {
        self.content_height() - self.top_bar_height() - 1. - 2. * self.detail_vertical_inset()
    }

    pub(crate) fn detail_limits(&self, content: f32) -> (f32, f32) {
        use ui_model::design;
        let min = self.sidebar_minimum();
        let max = design::player_sidebar_limit(content, self.detail_gap(), self.stage_minimum());
        let max = match self.experience {
            Experience::Tv => max.min(content * 0.48),
            Experience::Tablet | Experience::Phone => max,
        };
        (min, max.max(min).floor())
    }

    pub(crate) fn inline_stage_height_limit(&self) -> f32 {
        let room = self.detail_content_height();
        match self.experience {
            Experience::Tv => (room - 138.).max(room * 0.45),
            Experience::Tablet | Experience::Phone => {
                let height = room + 2. * self.detail_vertical_inset();
                let toolbar_limit = (room - 160.).max(room * 0.45);
                toolbar_limit.min(height * ui_model::design::INLINE_STAGE_HEIGHT_SHARE)
            }
        }
    }

    pub fn detail_right_pane_width(&self, content: f32) -> f32 {
        let (min, max) = self.detail_limits(content);
        let width =
            self.is_tablet()
                .then_some(self.sidebars.detail)
                .flatten()
                .map(f32::from)
                .unwrap_or_else(|| match self.experience {
                    Experience::Tv => ((content + self.rail_width()) * 0.35).min(464.),
                    Experience::Tablet | Experience::Phone => (content * 0.30)
                        .clamp(300., 380.)
                        .max(ui_model::design::player_sidebar_width(
                            content,
                            self.inline_stage_height_limit() * media_core::playback::ASPECT_RATIO,
                        )),
                });
        width.clamp(min, max)
    }

    pub const fn detail_gap(&self) -> f32 {
        match self.experience {
            Experience::Tv => ui_model::design::ITEM_GAP,
            Experience::Tablet | Experience::Phone => ui_model::design::PAGE_INSET,
        }
    }

    /// TV opens videos fullscreen-first.
    pub const fn player_starts_fullscreen(&self) -> bool {
        self.is_tv()
    }

    pub fn floating_player_only(&self) -> bool {
        if !self.multi_window || self.is_tv() || self.detail_two_pane() {
            return false;
        }
        let w = self.safe_width();
        let h = self.safe_height();
        if h >= 480. {
            return false;
        }
        let video_h = w / media_core::playback::ASPECT_RATIO;
        w >= h || h - video_h < 180.
    }

    /// On Phone with rotation available, entering fullscreen on a landscape video (`aspect >= 1.15`)
    /// automatically requests landscape orientation while keeping portrait videos upright.
    pub fn auto_landscape_fullscreen(&self, can_rotate: bool, source_aspect: f32) -> bool {
        self.is_phone()
            && !self.multi_window
            && can_rotate
            && source_aspect.is_finite()
            && source_aspect >= 1.15
    }

    pub fn auto_fullscreen_on_landscape(&self, can_rotate: bool, source_aspect: f32) -> bool {
        self.window == WindowClass::ShortWide
            && self.auto_landscape_fullscreen(can_rotate, source_aspect)
    }

    pub(crate) fn portrait_player(&self, aspect: f32) -> bool {
        self.is_phone() && !self.multi_window && !self.is_landscape() && aspect > 0. && aspect < 1.
    }

    pub(crate) fn auto_fullscreen_on_portrait(&self, aspect: f32) -> bool {
        self.portrait_player(aspect) && aspect <= 0.65
    }

    pub fn auto_exit_fullscreen_on_portrait(&self, can_rotate: bool, source_aspect: f32) -> bool {
        self.window == WindowClass::Compact
            && !self.is_landscape()
            && self.auto_landscape_fullscreen(can_rotate, source_aspect)
    }

    pub const fn return_portrait_on_exit_fullscreen(&self, can_rotate: bool) -> bool {
        self.is_phone()
            && !self.multi_window
            && can_rotate
            && matches!(self.window, WindowClass::ShortWide)
    }

    pub const fn supports_orientation_controls(&self, can_rotate: bool) -> bool {
        !self.is_tv() && !self.multi_window && can_rotate
    }

    /// Whether the inline/fullscreen HUD has room for +/-15s skip buttons.
    pub fn player_shows_skip_buttons(&self, stage_width: f32) -> bool {
        !self.is_phone() && stage_width >= 680.
    }

    pub(crate) fn phone_landscape_player_width(&self) -> f32 {
        let w = self.content_width();
        (w * 0.54).round().clamp(260., (w - 240.).max(260.))
    }

    pub(crate) fn phone_landscape_drawer_width(&self) -> f32 {
        let pad = self.overscan_padding();
        (self.content_width() - self.phone_landscape_player_width()).max(240.) + pad.right
    }

    pub(crate) fn playback_panel_insets(&self) -> Inset {
        let w = self.viewport.width.0;
        let h = self.viewport.height.0;
        match self.experience {
            Experience::Phone if self.window == WindowClass::ShortWide => {
                Inset::new(0., self.phone_landscape_drawer_width(), 0., 0.)
            }
            Experience::Phone => Inset::ZERO,
            Experience::Tablet if !self.expanded() => {
                let video =
                    (w * 9. / 16.).clamp(h * (1. - self.sheet_max_height_ratio()), h * 0.52);
                Inset::new(0., 0., h - video, 0.)
            }
            Experience::Tablet | Experience::Tv => {
                let preferred = self
                    .is_tablet()
                    .then_some(self.sidebars.fullscreen)
                    .flatten()
                    .map(f32::from)
                    .unwrap_or_else(|| self.sheet_drawer_width());
                let width = (preferred + self.overscan_padding().right).min(w * 0.48);
                Inset::new(0., width, 0., 0.)
            }
        }
    }

    pub(crate) fn drawer_related_columns(&self) -> usize {
        if self.is_tablet() && self.playback_panel_insets().bottom - self.safe_area.bottom >= 400. {
            if self.safe_width() >= 640. { 2 } else { 1 }
        } else {
            1
        }
    }

    // ---- Sheet, Search & Settings queries ----

    pub const fn prefers_bottom_sheet(&self) -> bool {
        matches!(self.family(), UiFamily::Phone) && !matches!(self.window, WindowClass::ShortWide)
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

    /// Never auto-focus the search input on full-screen native keyboard hosts (Apple TV),
    /// keeping Search History and Hot Search visible until the user explicitly activates input.
    pub const fn search_auto_focus(&self, fullscreen_input: bool) -> bool {
        !fullscreen_input && !self.is_tv()
    }
}

/// Create a reactive [`Memo<UiContext>`] driven by NSH's live `window()`, `safe_area()`,
/// and `keyboard_active` signal.
pub fn reactive_context(
    device: DeviceKind,
    keyboard_active: Signal<bool>,
    smallest_width_dp: Option<f32>,
) -> Memo<UiContext> {
    let smallest_width_dp = smallest_width_dp
        .filter(|s| s.is_finite() && *s > 0.)
        .or_else(|| {
            let initial = untracked(window);
            match WindowClass::classify(initial.width.0, initial.height.0, None) {
                WindowClass::Expanded | WindowClass::Medium => Some(initial.width.0),
                WindowClass::ShortWide | WindowClass::Compact => {
                    Some(initial.width.0.min(initial.height.0))
                }
            }
        });
    computed(move || {
        let input = device.input_mode(keyboard_active.get());
        let viewport = window();
        let safe = Inset::from_edges(safe_area());
        UiContext::from_metrics(device, input, viewport, safe, smallest_width_dp)
    })
}

pub fn reactive_window_context(
    device: DeviceKind,
    keyboard_active: Signal<bool>,
    smallest_width_dp: Memo<Option<f32>>,
) -> Memo<UiContext> {
    computed(move || {
        let input = device.input_mode(keyboard_active.get());
        let viewport = window();
        let safe = Inset::from_edges(safe_area());
        UiContext::from_metrics(device, input, viewport, safe, smallest_width_dp.get())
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
        assert!(!c.is_apple_tv());
        assert!(!c.is_siri_remote());
        assert!(c.shows_focus_ring());
        assert!(!c.touch_gestures_enabled());
        assert_eq!(c.overscan_padding(), TV_OVERSCAN_FLOOR);
        assert_eq!(c.fullscreen_hud_insets(), TV_OVERSCAN_FLOOR);
        assert!(c.uses_side_rail());
        assert!(!c.uses_bottom_nav());
        assert_eq!(c.rail_width(), 68.);
        assert!(!c.shows_rail_labels());
        assert!(!c.card_shows_overflow_button());
        assert!(c.detail_two_pane());
        assert!((c.detail_right_pane_width(844.) - 319.2).abs() < 0.01);
        assert!(c.player_starts_fullscreen());
        assert!(!c.prefers_bottom_sheet());
        assert_eq!(c.sheet_drawer_width(), 380.);
        assert!(c.shows_top_bar_refresh());
        assert!(!c.search_auto_focus(false));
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
        assert_eq!(c.rail_width(), 68.);
        assert!(!c.shows_rail_labels());
        assert!(c.detail_two_pane());
        assert!((c.detail_right_pane_width(844.) - 319.2).abs() < 0.01);
        assert!(c.shows_top_bar_refresh());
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
        assert_eq!(c.playback_hud_insets(), Inset::new(40., 18., 40., 18.));
        assert_eq!(c.window, WindowClass::Expanded);
        assert_eq!(c.distance, ViewingDistance::ArmsLength);
        assert!(c.is_tablet());
        assert!(!c.shows_focus_ring());
        assert!(c.touch_gestures_enabled());
        assert!(c.uses_side_rail());
        assert!(!c.uses_bottom_nav());
        assert_eq!(c.rail_width(), 56.);
        assert!(!c.shows_rail_labels());
        assert!(c.detail_two_pane());
        assert_eq!(c.detail_right_pane_width(1176.).round(), 353.);
        assert!(!c.prefers_bottom_sheet());
        assert_eq!(c.sheet_drawer_width(), 340.);
        assert!(c.card_shows_overflow_button());
        assert!(c.shows_top_bar_refresh());
        assert!(!c.player_starts_fullscreen());
        assert!(!c.auto_landscape_fullscreen(true, 16. / 9.));
        assert!(c.search_auto_focus(false));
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
        assert_eq!(c.rail_width(), 56.);
        assert!(!c.shows_rail_labels());
        assert!(!c.prefers_bottom_sheet());
        assert!(c.uses_side_rail());
        assert!(!c.uses_bottom_nav());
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
        assert!(!split_a.shows_rail_labels());
        assert!(!split_a.prefers_bottom_sheet());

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
        assert!(split_b.uses_side_rail());
        assert!(split_b.shows_top_bar_refresh());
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
        assert!(!ime.prefers_bottom_sheet());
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
    fn same_window_keeps_distinct_device_families() {
        for (w, h) in [(640., 360.), (412., 915.), (960., 540.)] {
            let context = |sw| {
                ctx(
                    DeviceKind::Handheld,
                    InputMode::Touch,
                    w,
                    h,
                    Inset::ZERO,
                    Some(sw),
                )
            };
            assert_eq!(context(412.).family(), UiFamily::Phone);
            assert!(!context(412.).detail_two_pane());
            let tablet = context(800.);
            assert_eq!(tablet.family(), UiFamily::LargeScreen);
            assert_eq!(tablet.distance, ViewingDistance::ArmsLength);
            assert!(tablet.uses_side_rail());
        }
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
        assert!(!c.supports_keyboard_navigation());
        assert!(!c.supports_playback_wheel());
        assert!(c.touch_gestures_enabled());
        let forced_kb = ctx(
            DeviceKind::Handheld,
            InputMode::PointerKeyboard,
            412.,
            915.,
            Inset::new(36., 0., 24., 0.),
            Some(412.),
        );
        assert_eq!(forced_kb.input, InputMode::Touch);
        assert!(!forced_kb.shows_focus_ring());
        assert!(!forced_kb.supports_keyboard_navigation());
        assert!(!forced_kb.supports_playback_wheel());
        assert!(c.uses_bottom_nav());
        assert!(!c.detail_two_pane());
        assert!(c.prefers_bottom_sheet());
        assert!(!c.shows_top_bar_refresh());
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
        assert_eq!(c.playback_hud_insets(), Inset::new(10., 54., 26., 54.));
        assert_eq!(c.window, WindowClass::ShortWide);
        assert_eq!(c.distance, ViewingDistance::Handheld);
        assert!(c.is_phone());
        // Landscape phone uses compact 52dp icon-only left rail to preserve vertical height.
        assert!(c.uses_side_rail());
        assert_eq!(c.rail_width(), 52.);
        assert!(!c.shows_rail_labels());
        assert_eq!(c.top_bar_height(), 44.);
        // Landscape phone uses right drawer rather than tall bottom sheet.
        assert!(!c.prefers_bottom_sheet());
        assert_eq!(c.sheet_drawer_width(), 320.);
        assert!(!c.detail_two_pane());
        assert!(!c.shows_top_bar_refresh());
        assert_eq!(c.grid_columns(767., false, CardDensity::Standard), 3);
    }

    #[test]
    fn dynamic_touch_and_pointer_keyboard_switching() {
        assert!(!InputMode::Touch.shows_focus_ring());
        assert!(InputMode::Touch.touch_gestures_enabled());
        assert!(InputMode::PointerKeyboard.shows_focus_ring());
        assert!(InputMode::PointerKeyboard.touch_gestures_enabled());

        for remote in [InputMode::DpadRemote, InputMode::SiriRemote] {
            assert!(remote.shows_focus_ring());
            assert!(!remote.touch_gestures_enabled());
        }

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
        assert!(tablet(412., 915.).bottom > 0.);
    }

    #[test]
    fn short_wide_aspect_ratio_guard_without_smallest_width() {
        assert_eq!(WindowClass::classify(600., 480., None), WindowClass::Medium);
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

    #[test]
    fn orientation_controls_and_auto_landscape_policy() {
        let phone = ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            390.,
            844.,
            Inset::ZERO,
            Some(390.),
        );
        let tablet = ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            800.,
            1280.,
            Inset::ZERO,
            Some(800.),
        );
        let tv = ctx(
            DeviceKind::AndroidTv,
            InputMode::DpadRemote,
            960.,
            540.,
            Inset::ZERO,
            Some(540.),
        );
        assert!(phone.supports_orientation_controls(true));
        assert!(!phone.supports_orientation_controls(false));
        assert!(phone.auto_landscape_fullscreen(true, 16. / 9.));
        assert!(!phone.auto_landscape_fullscreen(true, 9. / 16.));
        assert!(!phone.auto_fullscreen_on_landscape(true, 16. / 9.));
        assert!(phone.auto_exit_fullscreen_on_portrait(true, 16. / 9.));
        assert!(phone.auto_fullscreen_on_portrait(9. / 16.));
        assert!(phone.auto_fullscreen_on_portrait(9. / 20.));
        assert!(phone.portrait_player(3. / 4.));
        assert!(!phone.auto_fullscreen_on_portrait(3. / 4.));
        assert!(!phone.portrait_player(1.));
        assert!(!phone.with_multi_window(true).portrait_player(9. / 16.));
        assert!(!phone.auto_exit_fullscreen_on_portrait(true, 9. / 16.));
        assert!(!phone.auto_exit_fullscreen_on_portrait(false, 16. / 9.));
        assert!(!phone.return_portrait_on_exit_fullscreen(true));

        let phone_land = ctx(
            DeviceKind::Handheld,
            InputMode::Touch,
            844.,
            390.,
            Inset::ZERO,
            Some(390.),
        );
        assert!(phone_land.auto_fullscreen_on_landscape(true, 16. / 9.));
        assert!(!phone_land.auto_fullscreen_on_landscape(false, 16. / 9.));
        assert!(!phone_land.auto_fullscreen_on_landscape(true, 9. / 16.));
        assert!(!phone_land.auto_exit_fullscreen_on_portrait(true, 16. / 9.));
        assert!(!phone_land.portrait_player(9. / 16.));
        assert!(phone_land.return_portrait_on_exit_fullscreen(true));
        assert!(!phone_land.return_portrait_on_exit_fullscreen(false));

        let mw_phone_land = phone_land.with_multi_window(true);
        assert!(!mw_phone_land.auto_fullscreen_on_landscape(true, 16. / 9.));
        assert!(!mw_phone_land.return_portrait_on_exit_fullscreen(true));

        assert!(tablet.supports_orientation_controls(true));
        assert!(!tablet.supports_orientation_controls(false));
        assert!(!tablet.auto_landscape_fullscreen(true, 16. / 9.));
        assert!(!tablet.auto_fullscreen_on_landscape(true, 16. / 9.));
        assert!(!tablet.auto_exit_fullscreen_on_portrait(true, 16. / 9.));
        assert!(!tablet.portrait_player(9. / 16.));
        assert!(!tablet.return_portrait_on_exit_fullscreen(true));

        assert!(!tv.supports_orientation_controls(true));
        assert!(!tv.auto_landscape_fullscreen(true, 16. / 9.));
        assert!(!tv.auto_fullscreen_on_landscape(true, 16. / 9.));
        assert!(!tv.auto_exit_fullscreen_on_portrait(true, 16. / 9.));
        assert!(!tv.portrait_player(9. / 16.));
        assert!(!tv.return_portrait_on_exit_fullscreen(true));
    }

    #[test]
    fn floating_player_only_policy_across_multi_window_shapes() {
        let phone = |w, h, safe, multi| {
            ctx(
                DeviceKind::Handheld,
                InputMode::Touch,
                w,
                h,
                safe,
                Some(390.),
            )
            .with_multi_window(multi)
        };
        let tablet = |w, h, multi| {
            ctx(
                DeviceKind::Handheld,
                InputMode::Touch,
                w,
                h,
                Inset::ZERO,
                Some(800.),
            )
            .with_multi_window(multi)
        };

        assert!(!phone(390., 844., Inset::ZERO, false).floating_player_only());
        assert!(!phone(915., 412., Inset::ZERO, false).floating_player_only());
        assert!(!phone(360., 203., Inset::ZERO, false).floating_player_only());

        for (w, h) in [
            (320., 180.),
            (360., 203.),
            (360., 240.),
            (360., 270.),
            (300., 300.),
            (360., 360.),
            (320., 340.),
            (412., 300.),
            (640., 360.),
        ] {
            assert!(
                phone(w, h, Inset::ZERO, true).floating_player_only(),
                "expected floating_player_only for phone {w}x{h}"
            );
        }

        for (w, h) in [
            (280., 520.),
            (300., 560.),
            (320., 460.),
            (390., 420.),
            (412., 440.),
        ] {
            assert!(
                !phone(w, h, Inset::ZERO, true).floating_player_only(),
                "expected detail visible for tall/split phone {w}x{h}"
            );
        }

        assert!(phone(360., 240., Inset::new(28., 0., 0., 0.), true).floating_player_only());
        assert!(!phone(320., 480., Inset::new(28., 0., 0., 0.), true).floating_player_only());

        for (w, h) in [(480., 270.), (640., 360.), (420., 420.), (800., 450.)] {
            assert!(
                tablet(w, h, true).floating_player_only(),
                "expected floating_player_only for tablet {w}x{h}"
            );
        }
        for (w, h) in [
            (800., 600.),
            (640., 744.),
            (400., 700.),
            (960., 600.),
            (1280., 800.),
        ] {
            assert!(
                !tablet(w, h, true).floating_player_only(),
                "expected detail visible for tablet {w}x{h}"
            );
        }

        let tv = ctx(
            DeviceKind::AndroidTv,
            InputMode::DpadRemote,
            360.,
            203.,
            Inset::ZERO,
            Some(540.),
        )
        .with_multi_window(true);
        assert!(!tv.floating_player_only());

        let mw_phone = phone(360., 203., Inset::ZERO, true);
        assert!(!mw_phone.supports_orientation_controls(true));
        assert!(!mw_phone.auto_landscape_fullscreen(true, 16. / 9.));
    }
}
