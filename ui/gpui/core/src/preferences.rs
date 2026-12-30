pub mod changes;
pub use danmaku_core::preferences as danmaku;
pub use app_core::feed::preferences::{self as feed, append_keywords, contains_keyword, parse_keywords};
pub mod media;
pub use ui_model::messages::{badge as message_badge, badge::MessagePrefs};

use std::{collections::BTreeMap, path::PathBuf};
use ui_model::design::theme::wallpaper;

use app_core::{NetworkPrefs, updates::UpdateChannel};
use app_core::backup::{BackupSettings, WebDavPrefs};
use app_core::pgc_browse::FollowFilter;
use chrono::{DateTime, Utc};
use gpui_kit::{WindowAppearance, component::ThemeMode};
use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    navigation::{Destination, FeedTab, FilmTab, HomeTab, LiveTab, MineTab, PgcMode},
    shortcuts::ShortcutBindings,
};
use platform::desktop::{SidebarPrefs, WindowPrefs};
pub use platform::desktop::{BackdropCapabilities, BackdropStyle, WindowBackdrop};
pub use ui_model::grid::{CardDensity, DynamicsGrid, GridKind};
pub use ui_model::navigation::{NavigationLayout, Placement};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(from = "StoredNavigationPrefs")]
pub struct NavigationPrefs {
    pub layout: NavigationLayout,
    pub destinations: Vec<Placement<Destination>>,
    pub home_views: Vec<Placement<HomeTab>>,
    pub startup: Destination,
    pub resume_session: bool,
    pub home_start: Option<HomeTab>,
    pub search_start: app_core::search::Category,
    pub dynamics_start: Option<FeedTab>,
    pub live_start: Option<LiveTab>,
    pub anime_start: Option<PgcMode>,
    pub film_start: Option<FilmTab>,
    pub mine_start: MineTab,
}

#[derive(Deserialize)]
#[serde(default)]
struct StoredNavigationPrefs {
    layout: NavigationLayout,
    destinations: Vec<Placement<Destination>>,
    home_views: Vec<Placement<StoredHomeTab>>,
    startup: Destination,
    resume_session: bool,
    home_start: Option<HomeTab>,
    search_start: app_core::search::Category,
    dynamics_start: Option<FeedTab>,
    live_start: Option<LiveTab>,
    anime_start: Option<PgcMode>,
    film_start: Option<FilmTab>,
    mine_start: MineTab,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StoredHomeTab {
    Recommend,
    Popular,
    Ranking,
    Weekly,
    Classics,
    Film,
}

impl Default for StoredNavigationPrefs {
    fn default() -> Self {
        let defaults = NavigationPrefs::default();
        Self {
            layout: defaults.layout,
            destinations: Vec::new(),
            home_views: Vec::new(),
            startup: defaults.startup,
            resume_session: defaults.resume_session,
            home_start: defaults.home_start,
            search_start: defaults.search_start,
            dynamics_start: defaults.dynamics_start,
            live_start: defaults.live_start,
            anime_start: defaults.anime_start,
            film_start: defaults.film_start,
            mine_start: defaults.mine_start,
        }
    }
}

impl From<StoredNavigationPrefs> for NavigationPrefs {
    fn from(stored: StoredNavigationPrefs) -> Self {
        let film_visible = !stored
            .home_views
            .iter()
            .any(|entry| matches!(entry.item, StoredHomeTab::Film) && !entry.visible);
        let home_views = stored
            .home_views
            .into_iter()
            .filter_map(|Placement { item, visible }| {
                let item = match item {
                    StoredHomeTab::Recommend => HomeTab::Recommend,
                    StoredHomeTab::Popular => HomeTab::Popular,
                    StoredHomeTab::Ranking => HomeTab::Ranking,
                    StoredHomeTab::Weekly => HomeTab::Weekly,
                    StoredHomeTab::Classics => HomeTab::Classics,
                    StoredHomeTab::Film => return None,
                };
                Some(Placement { item, visible })
            })
            .collect();
        let mut prefs = Self {
            layout: stored.layout,
            destinations: stored.destinations,
            home_views,
            startup: stored.startup,
            resume_session: stored.resume_session,
            home_start: stored.home_start,
            search_start: stored.search_start,
            dynamics_start: stored.dynamics_start,
            live_start: stored.live_start,
            anime_start: stored.anime_start,
            film_start: stored.film_start,
            mine_start: stored.mine_start.primary(),
        };
        prefs.normalize_placements(film_visible);
        prefs
    }
}

impl Default for NavigationPrefs {
    fn default() -> Self {
        Self {
            layout: NavigationLayout::Sidebar,
            destinations: Destination::ALL
                .into_iter()
                .map(|item| Placement { item, visible: item.default_visible() })
                .collect(),
            home_views: Placement::defaults(&HomeTab::ALL),
            startup: Destination::Home,
            resume_session: false,
            home_start: Some(HomeTab::default()),
            search_start: Default::default(),
            dynamics_start: Some(FeedTab::default()),
            live_start: Some(LiveTab::default()),
            anime_start: Some(PgcMode::default()),
            film_start: Some(FilmTab::Featured),
            mine_start: MineTab::Media,
        }
    }
}

impl NavigationPrefs {
    pub fn normalize(&mut self) {
        self.normalize_placements(true);
    }

    fn normalize_placements(&mut self, film_visible: bool) {
        if !self.startup.can_start() {
            self.startup = Destination::Home;
        }
        if self.live_start == Some(LiveTab::Following) {
            self.live_start = Some(LiveTab::Hot);
        }
        if matches!(
            self.anime_start,
            Some(PgcMode::Schedule | PgcMode::Cards(crate::navigation::PgcCardList::Follows))
        ) {
            self.anime_start = Some(PgcMode::default());
        }
        if self.film_start == Some(FilmTab::Following) {
            self.film_start = Some(FilmTab::Featured);
        }
        if matches!(self.film_start, Some(FilmTab::Category(_))) {
            self.film_start = Some(FilmTab::Category(FilmTab::DEFAULT_CATEGORY));
        }
        let existing: Vec<_> = self.destinations.iter().map(|entry| entry.item).collect();
        let missing_film = !existing.contains(&Destination::Film);
        Placement::normalize(&mut self.destinations, &Destination::ALL);
        for entry in &mut self.destinations {
            if !existing.contains(&entry.item) && !entry.item.default_visible() {
                entry.visible = false;
            }
        }
        if missing_film
            && let Some(film) = self
                .destinations
                .iter()
                .position(|entry| entry.item == Destination::Film)
            && let Some(anime) = self
                .destinations
                .iter()
                .position(|entry| entry.item == Destination::Anime)
        {
            let mut entry = self.destinations.remove(film);
            entry.visible = film_visible;
            self.destinations.insert(anime + 1, entry);
        }
        Placement::normalize_tabs(&mut self.home_views, &HomeTab::ALL);
        self.home_start = self.home_start.map(|tab| self.available_home_tab(tab));
        for entry in &mut self.destinations {
            if entry.item.is_fixed() {
                entry.visible = true;
            }
        }
    }

    pub fn editable_destinations(&self) -> impl Iterator<Item = &Placement<Destination>> {
        let entries = self
            .destinations
            .iter()
            .filter(|entry| entry.item.editable_in(self.layout));
        let sidebar = self.layout == NavigationLayout::Sidebar;
        entries
            .clone()
            .filter(move |entry| {
                entry.item.reorderable_in(self.layout) && (!sidebar || !entry.item.is_library())
            })
            .chain(entries.clone().filter(move |entry| {
                sidebar && entry.item.is_library() && entry.item.reorderable_in(self.layout)
            }))
            .chain(entries.filter(|entry| !entry.item.reorderable_in(self.layout)))
    }

    pub fn toggle_destination(&mut self, item: Destination) {
        if item.editable_in(self.layout)
            && let Some(entry) = self.destinations.iter_mut().find(|entry| entry.item == item)
        {
            entry.visible = !entry.visible;
        }
    }

    pub fn move_destination(&mut self, source: Destination, target: Destination) {
        Placement::move_to(&mut self.destinations, source, target, |item| {
            source.can_move_with(item, self.layout)
        });
    }

    pub fn move_home_tab(&mut self, source: HomeTab, target: HomeTab) {
        Placement::move_to(&mut self.home_views, source, target, |_| true);
    }

    pub fn can_toggle_home_tab(&self, item: HomeTab) -> bool {
        Placement::can_toggle(&self.home_views, item)
    }

    pub fn toggle_home_tab(&mut self, item: HomeTab) {
        Placement::toggle(&mut self.home_views, item);
    }

    pub fn available_home_tab(&self, preferred: HomeTab) -> HomeTab {
        Placement::available(&self.home_views, preferred, self.home_start)
    }

    pub fn first_home_tab(&self) -> HomeTab {
        Placement::first(&self.home_views, self.home_start)
    }
}

pub use ui_model::design::theme::{AppearanceMode, DarkTheme, LightTheme};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ThemePreset {
    Light(LightTheme),
    Dark(DarkTheme),
}

impl ThemePreset {
    pub fn generated(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => Self::Light(LightTheme::Generated),
            ThemeMode::Dark => Self::Dark(DarkTheme::Generated),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct ThemeColors {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<[u8; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<[u8; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chrome: Option<[u8; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ThemeSelection {
    System,
    #[serde(untagged)]
    Preset(ThemePreset),
}

impl Default for ThemeSelection {
    fn default() -> Self {
        Self::Preset(ThemePreset::Dark(DarkTheme::default()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct ThemeSettings {
    #[serde(rename = "appearance")]
    selection: ThemeSelection,
    #[serde(skip_serializing_if = "Option::is_none")]
    light_theme: Option<LightTheme>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dark_theme: Option<DarkTheme>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    theme_colors: BTreeMap<ThemePreset, ThemeColors>,
    #[serde(skip_serializing_if = "Option::is_none")]
    theme_seed: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_light_theme: Option<LightTheme>,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_dark_theme: Option<DarkTheme>,
}

impl ThemeSettings {
    pub fn mode(&self) -> AppearanceMode {
        match self.selection {
            ThemeSelection::System => AppearanceMode::System,
            ThemeSelection::Preset(ThemePreset::Light(_)) => AppearanceMode::Light,
            ThemeSelection::Preset(ThemePreset::Dark(_)) => AppearanceMode::Dark,
        }
    }

    pub fn effective_mode(&self, appearance: WindowAppearance) -> ThemeMode {
        match self.mode() {
            AppearanceMode::System => ThemeMode::from(appearance),
            AppearanceMode::Light => ThemeMode::Light,
            AppearanceMode::Dark => ThemeMode::Dark,
        }
    }

    pub fn light(&self) -> LightTheme {
        match self.selection {
            ThemeSelection::Preset(ThemePreset::Light(theme)) => theme,
            _ => self.light_theme.unwrap_or_default(),
        }
    }

    pub fn dark(&self) -> DarkTheme {
        match self.selection {
            ThemeSelection::Preset(ThemePreset::Dark(theme)) => theme,
            _ => self.dark_theme.unwrap_or_default(),
        }
    }

    pub fn preset(&self, mode: ThemeMode) -> ThemePreset {
        match mode {
            ThemeMode::Light => ThemePreset::Light(self.light()),
            ThemeMode::Dark => ThemePreset::Dark(self.dark()),
        }
    }

    pub fn seed(&self) -> Option<[u8; 3]> {
        self.theme_seed
    }

    pub fn use_preset(&mut self, mode: ThemeMode) {
        match mode {
            ThemeMode::Light if self.light() == LightTheme::Generated => {
                self.set_light(self.previous_light_theme.unwrap_or_default());
            }
            ThemeMode::Dark if self.dark() == DarkTheme::Generated => {
                self.set_dark(self.previous_dark_theme.unwrap_or_default());
            }
            _ => {}
        }
    }

    pub fn set_preset(&mut self, preset: ThemePreset) {
        match preset {
            ThemePreset::Light(light) => self.set_light(light),
            ThemePreset::Dark(dark) => self.set_dark(dark),
        }
    }

    pub fn generate(&mut self, seed: [u8; 3]) {
        let changed = self.theme_seed != Some(seed);
        self.theme_seed = Some(seed);
        self.set_light(LightTheme::Generated);
        self.set_dark(DarkTheme::Generated);
        if changed {
            self.theme_colors.remove(&ThemePreset::Light(LightTheme::Generated));
            self.theme_colors.remove(&ThemePreset::Dark(DarkTheme::Generated));
        }
    }

    pub fn colors(&self, preset: ThemePreset) -> ThemeColors {
        self.theme_colors.get(&preset).copied().unwrap_or_default()
    }

    pub fn set_colors(&mut self, preset: ThemePreset, colors: ThemeColors) {
        if colors == ThemeColors::default() {
            self.theme_colors.remove(&preset);
        } else {
            self.theme_colors.insert(preset, colors);
        }
    }

    pub fn set_mode(&mut self, mode: AppearanceMode) {
        if self.mode() == mode {
            return;
        }
        let light = self.light();
        let dark = self.dark();
        self.light_theme = (mode != AppearanceMode::Light).then_some(light);
        self.dark_theme = (mode != AppearanceMode::Dark).then_some(dark);
        self.selection = match mode {
            AppearanceMode::System => ThemeSelection::System,
            AppearanceMode::Light => ThemeSelection::Preset(ThemePreset::Light(light)),
            AppearanceMode::Dark => ThemeSelection::Preset(ThemePreset::Dark(dark)),
        };
    }

    pub fn set_light(&mut self, theme: LightTheme) {
        if theme == self.light() {
            return;
        }
        self.previous_light_theme = (theme == LightTheme::Generated).then(|| self.light());
        match &mut self.selection {
            ThemeSelection::Preset(ThemePreset::Light(active)) => *active = theme,
            _ => self.light_theme = Some(theme),
        }
    }

    pub fn set_dark(&mut self, theme: DarkTheme) {
        if theme == self.dark() {
            return;
        }
        self.previous_dark_theme = (theme == DarkTheme::Generated).then(|| self.dark());
        match &mut self.selection {
            ThemeSelection::Preset(ThemePreset::Dark(active)) => *active = theme,
            _ => self.dark_theme = Some(theme),
        }
    }
}

pub use app_core::comments::{InteractionPrefs, Preferences as CommentPrefs};
pub use ui_model::comments::FoldLimit;

pub use app_core::favorites::Preferences as VideoPrefs;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct DynamicsPrefs {
    #[serde(flatten)]
    pub filters: app_core::dynamics::Filters,
    pub feed_width: Option<BrowseWidth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_feed_width: Option<BrowseWidth>,
    pub detail_width: Option<BrowseWidth>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct BrowseWidth(u16);

impl BrowseWidth {
    const FULL: u16 = 10_000;

    pub const FILL: Self = Self(Self::FULL);

    pub fn from_fraction(fraction: f32) -> Self {
        Self(((fraction * f32::from(Self::FULL)).round() as u16).clamp(1, Self::FULL - 1))
    }

    fn normalize(&mut self) {
        self.0 = self.0.clamp(1, Self::FULL);
    }

    pub fn fraction(self) -> f32 {
        f32::from(self.0) / f32::from(Self::FULL)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub struct FeedWidth {
    auto: bool,
    custom_width: f32,
}

pub const DEFAULT_COMMENT_WIDTH: f32 = 900.;

impl FeedWidth {
    pub fn resized(self, value: Option<(f32, bool)>) -> Self {
        match value {
            None => self.with_auto(!self.is_auto()),
            Some((_, true)) => self.with_auto(true),
            Some((width, false)) => Self::fixed(width),
        }
    }

    const DEFAULT_WIDTH: f32 = 1100.;

    pub fn fixed(width: f32) -> Self {
        let mut preference = Self { auto: false, custom_width: width };
        preference.normalize(Self::DEFAULT_WIDTH);
        preference
    }

    pub fn custom_width(self) -> f32 {
        self.custom_width
    }

    pub fn is_auto(self) -> bool {
        self.auto
    }

    pub fn with_auto(self, auto: bool) -> Self {
        Self { auto, ..self }
    }

    fn normalize(&mut self, default: f32) {
        if !self.custom_width.is_finite() || self.custom_width <= 0. {
            self.custom_width = default;
        }
    }
}

impl Default for FeedWidth {
    fn default() -> Self {
        Self::fixed(Self::DEFAULT_WIDTH)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct GridWidth {
    #[serde(flatten)]
    shared: FeedWidth,
    adaptive_home: bool,
    posters: FeedWidth,
    adaptive_posters: bool,
}

impl Default for GridWidth {
    fn default() -> Self {
        Self {
            shared: FeedWidth::default(),
            adaptive_home: true,
            posters: FeedWidth::default(),
            adaptive_posters: true,
        }
    }
}

impl GridWidth {
    pub fn adaptive(self, kind: GridKind) -> bool {
        match kind {
            GridKind::Home | GridKind::Live => self.adaptive_home,
            GridKind::Posters => self.adaptive_posters,
            GridKind::Shared => false,
        }
    }

    pub fn manual(self, kind: GridKind) -> FeedWidth {
        match kind {
            GridKind::Posters => self.posters,
            GridKind::Home | GridKind::Live | GridKind::Shared => self.shared,
        }
    }

    pub fn resized(mut self, kind: GridKind, value: Option<(f32, bool)>) -> Self {
        let (width, adaptive) = match kind {
            GridKind::Posters => (&mut self.posters, &mut self.adaptive_posters),
            GridKind::Home | GridKind::Live | GridKind::Shared => {
                (&mut self.shared, &mut self.adaptive_home)
            }
        };
        if kind != GridKind::Shared && value.is_none() {
            *adaptive = !*adaptive;
        } else {
            *width = width.resized(value);
            *adaptive = false;
        }
        self
    }
}

fn deserialize_feed_width<'de, D: Deserializer<'de>>(deserializer: D) -> Result<GridWidth, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum SavedWidth {
        Grid {
            #[serde(flatten)]
            shared: FeedWidth,
            adaptive_home: Option<bool>,
            posters: Option<FeedWidth>,
            adaptive_posters: Option<bool>,
        },
        Browse(BrowseWidth),
    }

    let (shared, adaptive, posters, adaptive_posters) = match SavedWidth::deserialize(deserializer)? {
        SavedWidth::Grid { shared, adaptive_home, posters, adaptive_posters } => {
            (shared, adaptive_home, posters, adaptive_posters)
        }
        SavedWidth::Browse(width) => {
            (FeedWidth::default().with_auto(width == BrowseWidth::FILL), None, None, None)
        }
    };
    Ok(GridWidth {
        shared,
        adaptive_home: adaptive.unwrap_or_else(|| shared == FeedWidth::default()),
        posters: posters.unwrap_or(shared),
        adaptive_posters: adaptive_posters.unwrap_or_else(|| shared == FeedWidth::default()),
    })
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct WebDavSettings {
    #[serde(flatten)]
    pub prefs: WebDavPrefs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_backup_at: Option<DateTime<Utc>>,
}

impl WebDavSettings {
    pub fn set_prefs(&mut self, prefs: WebDavPrefs) {
        if self.prefs.address != prefs.address
            || self.prefs.username != prefs.username
            || self.prefs.directory != prefs.directory
        {
            self.last_backup_at = None;
        }
        self.prefs = prefs;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BackdropMode {
    #[default]
    Solid,
    Frosted,
    Wallpaper,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct BackdropSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<BackdropMode>,
    #[serde(skip_serializing_if = "is_default_backdrop_style")]
    pub style: BackdropStyle,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<u8>,
}

fn is_default_backdrop_style(style: &BackdropStyle) -> bool {
    *style == BackdropStyle::default()
}

impl BackdropSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn with_style(mut self, style: BackdropStyle) -> Self {
        self.style = style;
        self
    }

    pub fn opacity_value(self, dark: bool, system_blur: bool) -> u8 {
        self.opacity
            .unwrap_or_else(|| self.style.default_opacity(dark, system_blur))
            .min(100)
    }

    pub fn effect_value(self, dark: bool, system_blur: bool) -> u8 {
        self.effect
            .unwrap_or_else(|| self.style.default_effect(dark, system_blur))
            .min(100)
    }

    pub fn normalized(self) -> Self {
        Self {
            opacity: self.opacity.map(|value| value.min(100)),
            effect: self.effect.map(|value| value.min(100)),
            ..self
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Wallpaper {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub adjustments: WallpaperAdjustments,
}

impl Wallpaper {
    fn is_default(&self) -> bool {
        self == &Self::default()
    }

    fn deserialize_or_default<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Option::<Self>::deserialize(deserializer)?.unwrap_or_default())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct WallpaperAdjustments {
    pub follow_colors: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light_colors: Option<ThemeColors>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dark_colors: Option<ThemeColors>,
    pub blur: u8,
    pub mask: u8,
    #[serde(rename = "card_opacity", skip_serializing_if = "Option::is_none")]
    pub interface_opacity: Option<u8>,
    pub chrome_opacity: u8,
    pub chrome_divider: bool,
}

impl Default for WallpaperAdjustments {
    fn default() -> Self {
        Self {
            follow_colors: false,
            light_colors: None,
            dark_colors: None,
            blur: wallpaper::DEFAULT_BLUR,
            mask: wallpaper::DEFAULT_MASK,
            interface_opacity: None,
            chrome_opacity: wallpaper::DEFAULT_CHROME_OPACITY,
            chrome_divider: false,
        }
    }
}

impl WallpaperAdjustments {
    pub const BLUR: std::ops::RangeInclusive<u8> = wallpaper::BLUR;
    pub const MASK: std::ops::RangeInclusive<u8> = wallpaper::MASK;
    pub const OPACITY: std::ops::RangeInclusive<u8> = wallpaper::OPACITY;

    pub fn colors(self, mode: ThemeMode) -> ThemeColors {
        match mode {
            ThemeMode::Light => self.light_colors,
            ThemeMode::Dark => self.dark_colors,
        }
        .unwrap_or_default()
    }

    pub fn set_colors(&mut self, mode: ThemeMode, colors: ThemeColors) {
        let slot = match mode {
            ThemeMode::Light => &mut self.light_colors,
            ThemeMode::Dark => &mut self.dark_colors,
        };
        *slot = (colors != ThemeColors::default()).then_some(colors);
    }

    pub fn interface_opacity(self, dark: bool) -> u8 {
        wallpaper::interface_opacity(self.interface_opacity, dark)
    }

    pub fn normalized(self) -> Self {
        Self {
            blur: self.blur.clamp(*Self::BLUR.start(), *Self::BLUR.end()),
            mask: self.mask.clamp(*Self::MASK.start(), *Self::MASK.end()),
            interface_opacity: self.interface_opacity.map(|value| value.min(*Self::OPACITY.end())),
            chrome_opacity: self.chrome_opacity.min(*Self::OPACITY.end()),
            ..self
        }
    }

    pub fn opacity(self, playback: bool) -> f32 {
        let mask = self.normalized().mask;
        f32::from(if playback { (mask + 15).min(100) } else { mask }) / 100.
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub window: WindowPrefs,
    pub auto_check_updates: bool,
    pub update_channel: UpdateChannel,
    pub shortcuts: ShortcutBindings,
    pub navigation: NavigationPrefs,
    #[serde(flatten)]
    pub theme: ThemeSettings,
    #[serde(skip_serializing_if = "BackdropSettings::is_default")]
    pub backdrop: BackdropSettings,
    #[serde(
        deserialize_with = "Wallpaper::deserialize_or_default",
        skip_serializing_if = "Wallpaper::is_default"
    )]
    pub wallpaper: Wallpaper,
    pub font_family: Option<String>,
    pub scale: u16,
    #[serde(alias = "browse_width", deserialize_with = "deserialize_feed_width")]
    pub feed_max_width: GridWidth,
    pub player_comment_width: FeedWidth,
    pub dynamic_comment_width: FeedWidth,
    pub home_card_width: u16,
    pub list_card_width: u16,
    pub pgc_follow_filter: FollowFilter,
    pub hide_bottom_on_scroll: bool,
    pub interactions: InteractionPrefs,
    pub comments: CommentPrefs,
    pub dynamics: DynamicsPrefs,
    pub video: VideoPrefs,
    pub messages: MessagePrefs,
    pub danmaku: danmaku::Prefs,
    pub feed: feed::FeedPrefs,
    pub media: media::MediaPrefs,
    pub segments: app_core::segments::Preferences,
    pub offline_cache_path: Option<PathBuf>,
    pub persistent_incognito: bool,
    #[serde(default = "legacy_watch_sync_choice")]
    pub watch_sync_enabled: Option<bool>,
    pub webdav: WebDavSettings,
    pub network: NetworkPrefs,
}

fn legacy_watch_sync_choice() -> Option<bool> {
    Some(false)
}

static INSTALLED_CHANNEL: std::sync::OnceLock<UpdateChannel> = std::sync::OnceLock::new();

pub fn init_update_channel(version: &str) {
    INSTALLED_CHANNEL.get_or_init(|| UpdateChannel::installed(version));
}

impl Default for Settings {
    fn default() -> Self {
        let (home_card_width, list_card_width) = CardDensity::default().widths();
        Self {
            window: WindowPrefs::default(),
            auto_check_updates: true,
            update_channel: INSTALLED_CHANNEL.get().copied().unwrap_or(UpdateChannel::Stable),
            shortcuts: ShortcutBindings::default(),
            navigation: NavigationPrefs::default(),
            theme: ThemeSettings::default(),
            backdrop: BackdropSettings::default(),
            wallpaper: Wallpaper::default(),
            font_family: None,
            scale: Self::DEFAULT_SCALE,
            feed_max_width: GridWidth::default(),
            player_comment_width: FeedWidth::fixed(DEFAULT_COMMENT_WIDTH),
            dynamic_comment_width: FeedWidth::fixed(DEFAULT_COMMENT_WIDTH),
            home_card_width,
            list_card_width,
            pgc_follow_filter: FollowFilter::default(),
            hide_bottom_on_scroll: false,
            interactions: InteractionPrefs::default(),
            comments: CommentPrefs::default(),
            dynamics: DynamicsPrefs::default(),
            video: VideoPrefs::default(),
            messages: MessagePrefs::default(),
            danmaku: danmaku::Prefs::default(),
            feed: feed::FeedPrefs::default(),
            media: media::MediaPrefs::default(),
            segments: Default::default(),
            offline_cache_path: None,
            persistent_incognito: false,
            watch_sync_enabled: None,
            webdav: WebDavSettings::default(),
            network: NetworkPrefs::default(),
        }
    }
}

impl Settings {
    pub const DEFAULT_SCALE: u16 = 100;
    pub const SCALE_RANGE: std::ops::RangeInclusive<u16> = 50..=200;
    pub const SCALE_STEP: u16 = 10;

    pub fn watch_sync_enabled(&self) -> bool {
        self.watch_sync_enabled == Some(true)
    }

    pub fn backdrop_mode(&self) -> BackdropMode {
        match self.backdrop.mode {
            Some(BackdropMode::Wallpaper) if self.wallpaper.path.is_none() => BackdropMode::Solid,
            Some(mode) => mode,
            None if self.wallpaper.path.is_some() => BackdropMode::Wallpaper,
            None => BackdropMode::Solid,
        }
    }

    pub fn set_backdrop_mode(&mut self, mode: BackdropMode) {
        match mode {
            BackdropMode::Solid => {
                self.backdrop.mode = self.wallpaper.path.is_some().then_some(BackdropMode::Solid);
                self.wallpaper.adjustments.follow_colors = false;
            }
            BackdropMode::Frosted => {
                self.backdrop.mode = Some(BackdropMode::Frosted);
                self.wallpaper.adjustments.follow_colors = false;
            }
            BackdropMode::Wallpaper => {
                self.backdrop.mode = self.wallpaper.path.is_some().then_some(BackdropMode::Wallpaper);
            }
        }
    }

    pub fn wallpaper_active(&self) -> bool {
        self.backdrop_mode() == BackdropMode::Wallpaper && self.wallpaper.path.is_some()
    }

    pub fn window_backdrop(&self) -> WindowBackdrop {
        match self.backdrop_mode() {
            BackdropMode::Frosted => WindowBackdrop::Frosted(self.backdrop.style),
            BackdropMode::Solid | BackdropMode::Wallpaper => WindowBackdrop::Opaque,
        }
    }

    pub fn normalize(&mut self) {
        let sidebar = &mut self.window.sidebar;
        sidebar.width = sidebar.width.clamp(SidebarPrefs::MIN_WIDTH, SidebarPrefs::MAX_WIDTH);
        let heights = WindowPrefs::TOOLBAR_RANGE;
        self.window.toolbar_height = self.window.toolbar_height.clamp(*heights.start(), *heights.end());
        self.backdrop = self.backdrop.normalized();
        if self.wallpaper.path.is_none()
            && matches!(self.backdrop.mode, Some(BackdropMode::Wallpaper | BackdropMode::Solid))
        {
            self.backdrop.mode = None;
        }
        self.wallpaper.adjustments = self.wallpaper.adjustments.normalized();
        self.navigation.normalize();
        self.shortcuts.normalize();
        self.scale = self.scale.clamp(*Self::SCALE_RANGE.start(), *Self::SCALE_RANGE.end());
        self.feed_max_width.shared.normalize(FeedWidth::DEFAULT_WIDTH);
        self.feed_max_width.posters.normalize(FeedWidth::DEFAULT_WIDTH);
        self.player_comment_width.normalize(DEFAULT_COMMENT_WIDTH);
        self.dynamic_comment_width.normalize(DEFAULT_COMMENT_WIDTH);
        for width in [
            &mut self.dynamics.feed_width,
            &mut self.dynamics.previous_feed_width,
            &mut self.dynamics.detail_width,
        ]
        .into_iter()
        .flatten()
        {
            width.normalize();
        }
        let bounds = CardDensity::WIDTH_RANGE;
        for width in [&mut self.home_card_width, &mut self.list_card_width] {
            *width = (*width).clamp(*bounds.start(), *bounds.end());
        }
        self.comments.normalize();
        self.danmaku.normalize();
        self.feed.filters.min_like_percent = self.feed.filters.min_like_percent.min(100);
        self.media.normalize();
        self.network.retry_count = self.network.retry_count.min(NetworkPrefs::MAX_RETRY_COUNT);
        self.network.retry_delay_ms = self.network.retry_delay_ms.min(NetworkPrefs::MAX_RETRY_DELAY_MS);
        self.network.cache_max_bytes = self.network.cache_max_bytes.min(NetworkPrefs::MAX_CACHE_BYTES);
    }

    pub fn scale(&self) -> f32 {
        f32::from(self.scale) / 100.
    }
}

impl BackupSettings for Settings {
    fn normalize_backup(&mut self) {
        self.normalize();
    }

    fn retain_webdav(&mut self, current: &Self) {
        self.webdav = current.webdav.clone();
    }

    fn reset_preferences(&self) -> Self {
        Self {
            offline_cache_path: self.offline_cache_path.clone(),
            ..Self::default()
        }
    }
}

impl Settings {
    pub fn card_density(&self) -> Option<CardDensity> {
        CardDensity::ALL
            .into_iter()
            .find(|density| density.widths() == (self.home_card_width, self.list_card_width))
    }

    pub fn set_card_density(&mut self, density: CardDensity) {
        (self.home_card_width, self.list_card_width) = density.widths();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AppearanceMode, DarkTheme, Destination, FeedWidth, HomeTab, LightTheme, NavigationPrefs,
        Settings,
    };

    #[test]
    fn legacy_message_settings_keep_the_saved_like_badge_choice() {
        for like in [true, false] {
            let settings: Settings = serde_json::from_value(serde_json::json!({
                "messages": {"hide_likes": true, "like": like}
            }))
            .unwrap();
            assert_eq!(settings.messages.like, like);
            let saved = serde_json::to_value(settings).unwrap();
            assert!(saved["messages"].get("hide_likes").is_none());
        }
    }

    #[test]
    fn comment_info_defaults_on_for_existing_settings_and_saves_independent_choices() {
        let mut settings: Settings =
            serde_json::from_str(r#"{"comments":{"show_video":false}}"#).unwrap();
        let prefs = &mut settings.comments;
        assert!(!prefs.show_video);
        assert!(prefs.show_ip_location && prefs.show_vip && prefs.show_level && prefs.show_author_liked);
        prefs.show_author_liked = false;
        prefs.show_ip_location = false;
        let saved = serde_json::to_value(&settings).unwrap();
        let restored: Settings = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.comments, settings.comments);
    }

    #[test]
    fn window_preferences_preserve_hidden_sidebar_and_bound_toolbar_height() {
        use platform::desktop::WindowControls;
        let mut settings: Settings = serde_json::from_str(r#"{"window":{"tray":true}}"#).unwrap();
        assert_eq!(settings.window.toolbar_height, 42);
        assert_eq!(settings.window.controls, WindowControls::Auto);
        settings.window.toolbar_height = 80;
        settings.window.sidebar.hidden = true;
        settings.window.sidebar.expanded = true;
        assert_eq!(settings.window.sidebar.width, 110);
        settings.window.sidebar.width = 132;
        settings.window.controls = WindowControls::Hide;
        let mut restored: Settings =
            serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
        restored.normalize();
        assert_eq!(restored.window.sidebar, settings.window.sidebar);
        assert_eq!(restored.window.controls, WindowControls::Hide);
        assert_eq!(restored.window.toolbar_height, 56);
        restored.window.sidebar.width = 240;
        restored.window.toolbar_height = 0;
        restored.normalize();
        assert_eq!(restored.window.toolbar_height, 36);
        assert_eq!(restored.window.sidebar.width, 144);
    }

    #[test]
    fn dynamics_filters_keep_legacy_settings_and_round_trip_card_choices() {
        use app_core::dynamics::AttachmentKind;

        let mut settings: Settings = serde_json::from_value(serde_json::json!({
            "dynamics": {"hide_commercial": true, "keywords": ["旧关键词"]}
        }))
        .unwrap();
        let filters = &mut settings.dynamics.filters;
        assert!(filters.hide_commercial);
        assert!(filters.hidden_cards.is_empty());
        filters
            .hidden_cards
            .extend([AttachmentKind::Game, AttachmentKind::Product]);
        let saved = serde_json::to_value(&settings).unwrap();
        assert_eq!(saved["dynamics"]["hide_commercial"], true);
        let restored: Settings = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.dynamics, settings.dynamics);
        assert_eq!(restored.dynamics.filters.keywords, ["旧关键词"]);
    }

    #[test]
    fn mine_start_migrates_removed_destinations_and_keeps_visible_tabs() {
        use super::MineTab;
        assert_eq!(
            MineTab::all().map(MineTab::label).collect::<Vec<_>>(),
            ["媒体库", "收藏", "空间"]
        );
        use crate::navigation::Library;
        assert_eq!(NavigationPrefs::default().mine_start, MineTab::Media);
        for tab in MineTab::all()
            .chain([MineTab::Connections, MineTab::Blacklist])
            .chain(Library::ALL.map(MineTab::Library))
        {
            let prefs: NavigationPrefs =
                serde_json::from_value(serde_json::json!({"mine_start": tab})).unwrap();
            let expected = match tab {
                MineTab::Library(Library::Favorites | Library::Subscriptions) => {
                    MineTab::Library(Library::Favorites)
                }
                MineTab::Profile | MineTab::Connections | MineTab::Blacklist => MineTab::Profile,
                _ => MineTab::Media,
            };
            assert_eq!(prefs.mine_start, expected);
        }
    }

    #[test]
    fn legacy_ranking_keeps_its_placement_and_film_moves_to_destinations() {
        let mut navigation: NavigationPrefs = serde_json::from_value(serde_json::json!({
            "home_views": [
                { "item": "ranking", "visible": false },
                { "item": "film", "visible": true },
                { "item": "popular", "visible": false },
                { "item": "recommend", "visible": true }
            ]
        }))
        .unwrap();
        navigation.normalize();

        assert_eq!(
            navigation
                .home_views
                .iter()
                .map(|entry| (entry.item, entry.visible))
                .collect::<Vec<_>>(),
            [
                (HomeTab::Ranking, false),
                (HomeTab::Popular, false),
                (HomeTab::Recommend, true),
                (HomeTab::Weekly, true),
                (HomeTab::Classics, true),
            ],
        );
        assert_eq!(navigation.primary_destinations().last(), Some(Destination::Film));
    }

    #[test]
    fn old_hidden_film_becomes_a_hidden_destination_after_anime() {
        let mut navigation: NavigationPrefs = serde_json::from_value(serde_json::json!({
            "destinations": [
                { "item": "anime", "visible": true },
                { "item": "home", "visible": true }
            ],
            "home_views": [
                { "item": "film", "visible": false },
                { "item": "popular", "visible": true },
                { "item": "recommend", "visible": false }
            ]
        }))
        .unwrap();
        navigation.normalize();

        assert_eq!(
            navigation.destinations[..3]
                .iter()
                .map(|entry| (entry.item, entry.visible))
                .collect::<Vec<_>>(),
            [
                (Destination::Anime, true),
                (Destination::Film, false),
                (Destination::Home, true),
            ]
        );
        assert_eq!(navigation.first_home_tab(), HomeTab::Popular);
        let saved = serde_json::to_value(&navigation).unwrap();
        assert_eq!(
            saved["home_views"],
            serde_json::json!([
                { "item": "popular", "visible": true },
                { "item": "recommend", "visible": false },
                { "item": "ranking", "visible": true },
                { "item": "weekly", "visible": true },
                { "item": "classics", "visible": true }
            ]),
        );
        let restored: NavigationPrefs = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.destinations[1].item, Destination::Film);
        assert!(!restored.destinations[1].visible);
    }

    #[test]
    fn explicit_film_destination_overrides_the_legacy_visibility_and_position() {
        let navigation: NavigationPrefs = serde_json::from_value(serde_json::json!({
            "destinations": [
                { "item": "film", "visible": true },
                { "item": "anime", "visible": true }
            ],
            "home_views": [{ "item": "film", "visible": false }]
        }))
        .unwrap();

        assert_eq!(navigation.primary_destinations().next(), Some(Destination::Film),);
    }

    #[test]
    fn legacy_profiles_with_hidden_recommend_and_popular_start_at_ranking() {
        let navigation: NavigationPrefs = serde_json::from_value(serde_json::json!({
            "home_views": [
                { "item": "film", "visible": true },
                { "item": "popular", "visible": false },
                { "item": "recommend", "visible": false }
            ]
        }))
        .unwrap();

        assert_eq!(
            navigation
                .home_views
                .iter()
                .map(|entry| (entry.item, entry.visible))
                .collect::<Vec<_>>(),
            [
                (HomeTab::Popular, false),
                (HomeTab::Recommend, false),
                (HomeTab::Ranking, true),
                (HomeTab::Weekly, true),
                (HomeTab::Classics, true),
            ],
        );
        assert_eq!(navigation.first_home_tab(), HomeTab::Ranking);
    }

    #[test]
    fn removed_startup_destinations_fall_back_to_home_without_enabling_resume() {
        for startup in ["messages", "settings"] {
            let prefs: NavigationPrefs = serde_json::from_value(serde_json::json!({
                "startup": startup,
                "mine_start": "profile"
            }))
            .unwrap();
            assert_eq!(prefs.startup, Destination::Home);
            assert!(!prefs.resume_session);
            assert_eq!(prefs.mine_start, super::MineTab::Profile);
        }
    }

    #[test]
    fn missing_subpage_choices_use_fixed_tabs_and_explicit_last_choices_survive() {
        use crate::navigation::{FeedTab, FilmTab, LiveTab, PgcCardList, PgcMode};

        for prefs in [NavigationPrefs::default(), serde_json::from_str("{}").unwrap()] {
            assert_eq!(prefs.home_start, Some(HomeTab::Recommend));
            assert_eq!(prefs.dynamics_start, Some(FeedTab::All));
            assert_eq!(prefs.live_start, Some(LiveTab::Hot));
            let mut legacy = NavigationPrefs {
                live_start: Some(LiveTab::Following),
                ..Default::default()
            };
            legacy.normalize();
            assert_eq!(legacy.live_start, Some(LiveTab::Hot));
            assert_eq!(prefs.anime_start, Some(PgcMode::Cards(PgcCardList::Recommendations)));
            assert_eq!(prefs.film_start, Some(FilmTab::Featured));
        }

        let prefs = NavigationPrefs {
            home_start: None,
            dynamics_start: Some(FeedTab::Video),
            anime_start: Some(PgcMode::Cards(PgcCardList::Index)),
            film_start: None,
            ..Default::default()
        };
        let saved = serde_json::to_value(prefs).unwrap();
        let restored: NavigationPrefs = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.home_start, None);
        assert_eq!(restored.dynamics_start, Some(FeedTab::Video));
        assert_eq!(restored.anime_start, Some(PgcMode::Cards(PgcCardList::Index)));
        assert_eq!(restored.film_start, None);

        let mut legacy = NavigationPrefs {
            anime_start: Some(PgcMode::Schedule),
            film_start: Some(FilmTab::Following),
            ..Default::default()
        };
        legacy.normalize();
        assert_eq!(legacy.anime_start, Some(PgcMode::default()));
        assert_eq!(legacy.film_start, Some(FilmTab::Featured));
    }

    #[test]
    fn preferred_home_tab_must_be_visible() {
        let mut prefs: NavigationPrefs = serde_json::from_str(r#"{"home_start":"ranking"}"#).unwrap();
        assert_eq!(prefs.first_home_tab(), HomeTab::Ranking);
        prefs.toggle_home_tab(HomeTab::Ranking);
        prefs.normalize();
        assert_eq!(prefs.home_start, Some(HomeTab::Recommend));
        prefs.toggle_home_tab(HomeTab::Recommend);
        prefs.normalize();
        assert_eq!(prefs.home_start, Some(HomeTab::Popular));
    }

    #[test]
    fn startup_defaults_to_home_and_preserves_saved_choices() {
        for prefs in [
            NavigationPrefs::default(),
            serde_json::from_str(r#"{}"#).unwrap(),
            serde_json::from_str(r#"{"startup":"home"}"#).unwrap(),
        ] {
            assert_eq!(prefs.startup, Destination::Home);
            assert!(!prefs.resume_session);
        }
        let fixed: NavigationPrefs = serde_json::from_str(r#"{"startup":"dynamics"}"#).unwrap();
        assert!(!fixed.resume_session);
        assert_eq!(fixed.startup, Destination::Dynamics);
        for resume_session in [true, false] {
            let prefs = NavigationPrefs { resume_session, ..Default::default() };
            let restored: NavigationPrefs =
                serde_json::from_value(serde_json::to_value(prefs).unwrap()).unwrap();
            assert_eq!(restored.resume_session, resume_session);
            assert_eq!(restored.startup, Destination::Home);
        }
    }

    #[test]
    fn startup_prefers_recommend_then_the_first_visible_tab_then_recommend_as_fallback() {
        assert_eq!(NavigationPrefs::default().first_home_tab(), HomeTab::Recommend);
        let mut navigation: NavigationPrefs = serde_json::from_value(serde_json::json!({
            "home_views": [
                { "item": "classics", "visible": false },
                { "item": "weekly", "visible": true },
                { "item": "ranking", "visible": true },
                { "item": "popular", "visible": false },
                { "item": "recommend", "visible": true }
            ]
        }))
        .unwrap();
        assert_eq!(navigation.home_views[0].item, HomeTab::Classics);
        assert!(!navigation.home_views[0].visible);
        assert_eq!(navigation.home_views[1].item, HomeTab::Weekly);
        assert_eq!(navigation.first_home_tab(), HomeTab::Recommend);

        navigation.home_views[4].visible = false;
        assert_eq!(navigation.first_home_tab(), HomeTab::Weekly);

        for entry in &mut navigation.home_views {
            entry.visible = false;
        }
        assert_eq!(navigation.first_home_tab(), HomeTab::Recommend);
    }

    #[test]
    fn settings_without_appearance_use_default_dark_and_glacier() {
        for mut settings in [Settings::default(), serde_json::from_str("{}").unwrap()] {
            assert_eq!(settings.theme.mode(), AppearanceMode::Dark);
            assert_eq!(settings.theme.dark(), DarkTheme::Default);

            settings.theme.set_mode(AppearanceMode::Light);
            assert_eq!(settings.theme.light(), LightTheme::Glacier);
        }
    }

    #[test]
    fn watch_sync_distinguishes_a_new_profile_from_legacy_settings() {
        let new = Settings::default();
        let legacy: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(new.watch_sync_enabled, None);
        assert_eq!(legacy.watch_sync_enabled, Some(false));
        assert!(!new.watch_sync_enabled());
        assert!(!legacy.watch_sync_enabled());

        for choice in [None, Some(false), Some(true)] {
            let settings = Settings { watch_sync_enabled: choice, ..Settings::default() };
            let saved = serde_json::to_value(settings).unwrap();
            assert_eq!(saved.get("watch_sync_enabled"), Some(&serde_json::json!(choice)));
            let restored: Settings = serde_json::from_value(saved).unwrap();
            assert_eq!(restored.watch_sync_enabled, choice);
            assert_eq!(restored.watch_sync_enabled(), choice == Some(true));
        }
    }

    #[test]
    fn card_density_presets_update_both_grids_and_custom_pixels_round_trip() {
        use super::CardDensity;

        let mut settings = Settings::default();
        assert_eq!(settings.card_density(), Some(CardDensity::Standard));
        for (preset, widths) in [
            (CardDensity::Compact, (186, 208)),
            (CardDensity::Standard, (232, 260)),
            (CardDensity::Spacious, (278, 312)),
        ] {
            settings.set_card_density(preset);
            assert_eq!((settings.home_card_width, settings.list_card_width), widths);
            assert_eq!(settings.card_density(), Some(preset));
        }
        settings.home_card_width = 227;
        settings.list_card_width = 303;
        let mut restored: Settings =
            serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
        restored.normalize();
        assert_eq!(restored.card_density(), None);
        assert_eq!((restored.home_card_width, restored.list_card_width), (227, 303));
    }

    #[test]
    fn moving_navigation_chips_preserves_fixed_slots_and_hidden_items() {
        use super::NavigationLayout;

        let mut prefs: NavigationPrefs = serde_json::from_str(
            r#"{"destinations":[{"item":"me","visible":false},{"item":"settings","visible":false}]}"#,
        )
        .unwrap();
        prefs.toggle_destination(Destination::Me);
        prefs.toggle_destination(Destination::Settings);
        prefs.toggle_destination(Destination::Live);
        prefs.move_destination(Destination::Messages, Destination::Home);
        assert_eq!(
            prefs
                .editable_destinations()
                .map(|entry| entry.item)
                .collect::<Vec<_>>(),
            [
                Destination::Home,
                Destination::Dynamics,
                Destination::Live,
                Destination::Anime,
                Destination::Film,
                Destination::WatchLater,
                Destination::Favorites,
                Destination::History,
                Destination::Offline,
                Destination::Messages,
            ]
        );
        assert!(
            prefs.destinations[..2]
                .iter()
                .all(|entry| entry.visible && entry.item.is_fixed())
        );
        assert!(!prefs.primary_destinations().any(|item| item == Destination::Live));
        assert_eq!(prefs.destinations[3].item, Destination::Search);
        prefs.layout = NavigationLayout::Bottom;
        prefs.move_destination(Destination::Messages, Destination::Home);
        assert_eq!(prefs.editable_destinations().next().unwrap().item, Destination::Messages);
        prefs.move_destination(Destination::Search, Destination::Offline);
        assert_eq!(prefs.editable_destinations().last().unwrap().item, Destination::Search);
    }

    #[test]
    fn home_tabs_keep_one_entry_and_fall_back_from_hidden_tabs() {
        let mut prefs = NavigationPrefs::default();
        prefs.move_home_tab(HomeTab::Classics, HomeTab::Popular);
        assert_eq!(prefs.home_views[1].item, HomeTab::Classics);
        for tab in HomeTab::ALL {
            prefs.toggle_home_tab(tab);
        }
        assert_eq!(prefs.available_home_tab(HomeTab::Popular), HomeTab::Classics);
        assert!(!prefs.can_toggle_home_tab(HomeTab::Classics));
        prefs.home_views.iter_mut().for_each(|entry| entry.visible = false);
        prefs.normalize();
        assert!(
            prefs
                .home_views
                .iter()
                .any(|entry| entry.visible && entry.item == HomeTab::Recommend)
        );
    }

    #[test]
    fn retired_preferences_cannot_disable_responsive_layout_or_hide_the_library() {
        let settings: Settings = serde_json::from_str(r#"{"search_filters_open":false,"wide_layout":false,"reduce_motion":true,"library":[{"item":"history","visible":false}]}"#).unwrap();
        let saved = serde_json::to_value(settings).unwrap();
        for key in ["search_filters_open", "wide_layout", "reduce_motion", "library"] {
            assert!(saved.get(key).is_none());
        }
    }

    #[test]
    fn settings_remember_the_custom_feed_width_in_auto_mode() {
        let settings = Settings {
            feed_max_width: super::GridWidth::default()
                .resized(super::GridKind::Home, Some((1360., false)))
                .resized(super::GridKind::Home, Some((1920., true))),
            ..Settings::default()
        };
        let saved = serde_json::to_value(settings).unwrap();
        assert!(saved.get("feed_max_width").is_some());
        assert!(saved.get("browse_width").is_none());

        let restored: Settings = serde_json::from_value(saved).unwrap();
        assert!(restored.feed_max_width.shared.is_auto());
        assert_eq!(restored.feed_max_width.shared.custom_width(), 1360.);
        assert_eq!(restored.feed_max_width.shared.with_auto(false), FeedWidth::fixed(1360.));
    }

    #[test]
    fn comment_widths_keep_independent_manual_widths_when_filled() {
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.player_comment_width, FeedWidth::fixed(900.));
        assert_eq!(settings.dynamic_comment_width, FeedWidth::fixed(900.));
        settings.dynamic_comment_width = settings
            .dynamic_comment_width
            .resized(Some((624., false)))
            .resized(None);
        settings.player_comment_width = settings
            .player_comment_width
            .resized(Some((780., false)))
            .resized(Some((1080., true)));
        let restored: Settings =
            serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
        assert!(restored.dynamic_comment_width.is_auto());
        assert_eq!(restored.dynamic_comment_width.resized(None), FeedWidth::fixed(624.));
        assert!(restored.player_comment_width.is_auto());
        assert_eq!(restored.player_comment_width.resized(None), FeedWidth::fixed(780.));
        assert_eq!(restored.feed_max_width, super::GridWidth::default());
    }

    #[test]
    fn home_defaults_to_adaptive_without_overriding_manual_widths() {
        let defaults: Settings = serde_json::from_str("{}").unwrap();
        assert!(defaults.feed_max_width.adaptive_home);
        let manual = defaults
            .feed_max_width
            .resized(super::GridKind::Home, Some((1100., false)));
        let adaptive = manual.resized(super::GridKind::Home, None);
        assert!(!manual.adaptive_home);
        assert!(adaptive.adaptive_home);
        assert_eq!(adaptive.resized(super::GridKind::Home, None), manual);
        let saved = serde_json::json!({"feed_max_width": manual});
        assert_eq!(serde_json::from_value::<Settings>(saved).unwrap().feed_max_width, manual);
        for (width, auto, adaptive) in
            [(1100., false, true), (1313., false, false), (1100., true, false)]
        {
            let settings: Settings = serde_json::from_value(serde_json::json!({
                "feed_max_width": { "auto": auto, "custom_width": width }
            }))
            .unwrap();
            assert_eq!(settings.feed_max_width.adaptive_home, adaptive);
        }
    }

    #[test]
    fn poster_width_inherits_legacy_overrides_then_changes_independently() {
        use super::GridKind::{Home, Posters, Shared};

        let mut settings: Settings = serde_json::from_value(serde_json::json!({
            "feed_max_width": {"auto": false, "custom_width": 1762., "adaptive_home": true}
        }))
        .unwrap();
        let initial = settings.feed_max_width;
        assert!(initial.adaptive(Home));
        assert!(!initial.adaptive(Posters));
        assert_eq!(initial.manual(Posters), FeedWidth::fixed(1762.));
        settings.feed_max_width = initial.resized(Posters, Some((1360., false))).resized(Posters, None);
        let restored: Settings =
            serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
        let saved = restored.feed_max_width;
        assert!(saved.adaptive(Home) && saved.adaptive(Posters));
        assert_eq!(saved.manual(Shared), initial.manual(Shared));
        let resized = saved.resized(Home, Some((1240., false))).resized(Posters, None);
        assert!(!resized.adaptive(Posters));
        assert_eq!(resized.manual(Posters), FeedWidth::fixed(1360.));
        assert_eq!(resized.manual(Home), FeedWidth::fixed(1240.));
    }

    #[test]
    fn settings_migrate_legacy_browse_width() {
        let defaults: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(defaults.feed_max_width.shared, FeedWidth::fixed(1100.));

        for (browse_width, auto) in [(7000, false), (10_000, true)] {
            let settings: Settings =
                serde_json::from_value(serde_json::json!({ "browse_width": browse_width })).unwrap();
            assert_eq!(settings.feed_max_width.shared.is_auto(), auto);
            assert_eq!(settings.feed_max_width.shared.custom_width(), 1100.);
        }
    }

    #[test]
    fn settings_normalize_invalid_feed_width_without_changing_mode() {
        let mut settings: Settings = serde_json::from_value(serde_json::json!({
            "feed_max_width": { "auto": true, "custom_width": -1 }
        }))
        .unwrap();
        settings.normalize();

        assert!(settings.feed_max_width.shared.is_auto());
        assert_eq!(settings.feed_max_width.shared.custom_width(), 1100.);
    }

    #[test]
    fn settings_keep_saved_appearance() {
        for (name, mode, light, dark) in [
            ("cool", AppearanceMode::Light, LightTheme::Glacier, DarkTheme::Default),
            ("light", AppearanceMode::Light, LightTheme::Warm, DarkTheme::Default),
            ("dark", AppearanceMode::Dark, LightTheme::Glacier, DarkTheme::Default),
            ("black", AppearanceMode::Dark, LightTheme::Glacier, DarkTheme::Black),
            ("system", AppearanceMode::System, LightTheme::Glacier, DarkTheme::Default),
        ] {
            let settings: Settings =
                serde_json::from_value(serde_json::json!({"appearance": name})).unwrap();
            assert_eq!(settings.theme.mode(), mode);
            assert_eq!(settings.theme.light(), light);
            assert_eq!(settings.theme.dark(), dark);
            assert_eq!(serde_json::to_value(settings).unwrap()["appearance"], name);
        }
    }

    #[test]
    fn wallpaper_opacity_follows_appearance_until_customized() {
        use super::WallpaperAdjustments;
        let old: WallpaperAdjustments = serde_json::from_str(r#"{"blur":8,"mask":10}"#).unwrap();
        assert_eq!(old.chrome_opacity, 20);
        assert!(!old.chrome_divider);
        assert_eq!(old.interface_opacity(false), 30);
        assert_eq!(old.interface_opacity(true), 25);
        assert!(serde_json::to_value(old).unwrap().get("card_opacity").is_none());
        let custom: WallpaperAdjustments =
            serde_json::from_str(r#"{"blur":4,"mask":36,"card_opacity":42}"#).unwrap();
        assert_eq!(custom.interface_opacity(false), 42);
        assert_eq!(serde_json::to_value(custom).unwrap()["card_opacity"], 42);
        for value in [0, 55, 100, 255] {
            let prefs = WallpaperAdjustments { interface_opacity: Some(value), ..old }.normalized();
            assert_eq!(prefs.interface_opacity(false), value.min(100));
            assert_eq!(prefs.interface_opacity(true), value.min(100));
        }
    }

    #[test]
    fn wallpaper_defaults_limits_and_removal() {
        use super::WallpaperAdjustments;
        let mut settings: Settings =
            serde_json::from_str(r#"{"wallpaper":{"path":"photo.png"}}"#).unwrap();
        let wallpaper = &mut settings.wallpaper;
        assert_eq!(
            wallpaper.adjustments,
            WallpaperAdjustments {
                follow_colors: false,
                light_colors: None,
                dark_colors: None,
                blur: 24,
                mask: 65,
                interface_opacity: None,
                chrome_opacity: 20,
                chrome_divider: false,
            }
        );
        assert_eq!(wallpaper.adjustments.opacity(true), 0.8);
        wallpaper.adjustments = WallpaperAdjustments {
            follow_colors: true,
            blur: 200,
            chrome_opacity: 150,
            chrome_divider: true,
            mask: 0,
            interface_opacity: Some(0),
            ..Default::default()
        };
        settings.normalize();
        let saved = serde_json::to_value(&settings).unwrap();
        let restored: Settings = serde_json::from_value(saved).unwrap();
        let prefs = restored.wallpaper.adjustments;
        assert_eq!(
            prefs,
            WallpaperAdjustments {
                follow_colors: true,
                blur: 60,
                chrome_opacity: 100,
                chrome_divider: true,
                mask: 0,
                interface_opacity: Some(0),
                ..Default::default()
            }
        );
        assert_eq!(prefs.opacity(false), 0.);
        assert_eq!(prefs.opacity(true), 0.15);
        assert_eq!(WallpaperAdjustments { mask: 100, ..prefs }.opacity(false), 0.9);
        assert_eq!(WallpaperAdjustments { mask: 90, ..prefs }.opacity(true), 1.);
        settings.wallpaper.path = None;
        let saved = serde_json::to_value(settings).unwrap();
        assert!(saved["wallpaper"].get("path").is_none());
        let restored: Settings = serde_json::from_value(saved).unwrap();
        assert!(restored.wallpaper.path.is_none());
        assert_eq!(restored.wallpaper.adjustments, prefs);
    }

    #[test]
    fn wallpaper_adjustments_survive_removal_restart_and_replacement() {
        let mut settings: Settings = serde_json::from_str(
            r#"{"wallpaper":{"path":"first.jpg","adjustments":{"blur":4,"mask":36,"card_opacity":42,"follow_colors":true}}}"#,
        )
        .unwrap();
        let original = settings.wallpaper.adjustments;
        assert_eq!(original.interface_opacity, Some(42));
        settings.wallpaper.path = None;
        let bytes = serde_json::to_vec(&settings).unwrap();
        let mut next: Settings = serde_json::from_slice(&bytes).unwrap();
        next.normalize();
        next.wallpaper.path = Some("second.png".into());
        let saved = serde_json::to_value(next).unwrap();
        assert_eq!(saved["wallpaper"]["path"], "second.png");
        assert_eq!(saved["wallpaper"]["adjustments"]["card_opacity"], 42);
        let restored: Settings = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.wallpaper.adjustments, original);
    }

    #[test]
    fn missing_or_null_wallpaper_keeps_defaults_without_an_image() {
        for json in ["{}", r#"{"wallpaper":null}"#, r#"{"wallpaper":{"path":"old.png"}}"#] {
            let mut settings: Settings = serde_json::from_str(json).unwrap();
            settings.wallpaper.path = None;
            assert!(serde_json::to_value(settings).unwrap().get("wallpaper").is_none());
        }
    }

    #[test]
    fn theme_colors_follow_each_preset_and_reset_independently() {
        use super::{ThemeColors, ThemePreset};
        let mut settings = Settings::default();
        let light = ThemePreset::Light(LightTheme::Glacier);
        let dark = ThemePreset::Dark(DarkTheme::Default);
        let accent = ThemeColors {
            accent: Some([170, 30, 110, 255]),
            ..Default::default()
        };
        let background = ThemeColors {
            background: Some([10, 18, 20, 230]),
            ..Default::default()
        };
        settings.theme.set_colors(light, accent);
        settings.theme.set_colors(dark, background);
        settings.theme.set_mode(AppearanceMode::System);
        let saved = serde_json::to_value(settings).unwrap();
        assert_eq!(saved["theme_colors"]["cool"]["accent"][0], 170);
        let mut restored: Settings = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.theme.colors(light), accent);
        assert_eq!(
            restored.theme.colors(ThemePreset::Light(LightTheme::Warm)),
            ThemeColors::default()
        );
        restored.theme.set_colors(light, ThemeColors::default());
        assert_eq!(restored.theme.colors(dark), background);
        restored.theme.set_colors(dark, ThemeColors::default());
        assert!(serde_json::to_value(restored).unwrap().get("theme_colors").is_none());
    }

    #[test]
    fn generated_pair_preserves_mode_and_customizations_on_other_presets() {
        use super::{ThemeColors, ThemePreset};
        let custom = ThemeColors {
            accent: Some([50, 70, 90, 255]),
            ..Default::default()
        };
        for (mode, _) in AppearanceMode::ALL {
            let mut settings = Settings::default();
            let original = ThemePreset::Light(LightTheme::Mint);
            settings.theme.set_colors(original, custom);
            settings.theme.set_mode(mode);
            settings.theme.generate([12, 45, 78]);
            let light = ThemePreset::Light(LightTheme::Generated);
            let dark = ThemePreset::Dark(DarkTheme::Generated);
            settings.theme.set_colors(light, custom);
            let mut restored: Settings =
                serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
            let theme = &mut restored.theme;
            assert_eq!(theme.mode(), mode);
            assert_eq!(theme.seed(), Some([12, 45, 78]));
            assert_eq!(theme.light(), LightTheme::Generated);
            assert_eq!(theme.dark(), DarkTheme::Generated);
            assert_eq!(theme.colors(light), custom);
            assert_eq!(theme.colors(dark), ThemeColors::default());
            theme.set_light(LightTheme::Mint);
            assert_eq!(theme.colors(original), custom);
            theme.set_colors(dark, custom);
            theme.generate([120, 50, 80]);
            assert_eq!(theme.colors(light), ThemeColors::default());
            assert_eq!(theme.colors(dark), ThemeColors::default());
            assert_eq!(theme.colors(original), custom);
        }
    }

    #[test]
    fn returning_to_a_source_restores_each_modes_selection_and_tweaks() {
        use super::{ThemeColors, ThemeMode, ThemePreset};
        let mut settings = Settings::default();
        let light = ThemeMode::Light;
        let dark = ThemeMode::Dark;
        let custom = ThemeColors {
            accent: Some([30, 80, 110, 255]),
            ..Default::default()
        };
        let theme = &mut settings.theme;
        theme.set_light(LightTheme::Mint);
        theme.set_dark(DarkTheme::Pine);
        theme.generate([20, 130, 170]);
        theme.generate([60, 50, 80]);
        theme.set_colors(ThemePreset::generated(light), custom);
        theme.set_mode(AppearanceMode::System);
        settings.wallpaper.adjustments.set_colors(dark, custom);
        let mut restored: Settings =
            serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
        restored.normalize();
        let theme = &mut restored.theme;
        theme.use_preset(light);
        assert_eq!(theme.light(), LightTheme::Mint);
        assert_eq!(theme.dark(), DarkTheme::Generated);
        theme.set_preset(ThemePreset::generated(light));
        theme.use_preset(dark);
        assert_eq!(theme.colors(theme.preset(light)), custom);
        assert_eq!(theme.dark(), DarkTheme::Pine);
        assert_eq!(theme.mode(), AppearanceMode::System);
        let wallpaper = &mut restored.wallpaper.adjustments;
        assert_eq!(wallpaper.colors(light), ThemeColors::default());
        assert_eq!(wallpaper.colors(dark), custom);
        wallpaper.set_colors(dark, ThemeColors::default());
        assert_eq!(theme.colors(theme.preset(light)), custom);
        assert!(serde_json::to_value(restored).unwrap().get("wallpaper").is_none());
    }

    #[test]
    fn theme_pairs_survive_mode_changes_and_settings_round_trips() {
        for light in LightTheme::ALL {
            for dark in DarkTheme::ALL {
                let mut settings = Settings::default();
                settings.theme.set_light(light);
                settings.theme.set_dark(dark);
                for (mode, _) in AppearanceMode::ALL {
                    settings.theme.set_mode(mode);
                    settings = serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
                    assert_eq!(settings.theme.mode(), mode);
                    assert_eq!(settings.theme.light(), light);
                    assert_eq!(settings.theme.dark(), dark);
                }
            }
        }
    }

    #[test]
    fn screenshot_preferences_omit_defaults_and_normalize_custom_values() {
        let default_json = serde_json::to_value(Settings::default()).unwrap();
        assert!(default_json["media"].get("screenshot").is_none());

        let mut loaded: Settings = serde_json::from_value(serde_json::json!({
            "media": {
                "screenshot": {
                    "format": "webp",
                    "quality": 20,
                    "template": "  {time}_{id}  "
                }
            }
        }))
        .unwrap();
        loaded.normalize();
        assert_eq!(loaded.media.screenshot.format, super::media::ScreenshotFormat::Webp);
        assert_eq!(loaded.media.screenshot.quality, 60);
        assert_eq!(loaded.media.screenshot.template, "{time}_{id}");
    }

    #[test]
    fn backdrop_defaults_omit_field_and_preserve_legacy_wallpaper_mode() {
        use super::{BackdropMode, WindowBackdrop};

        let defaults = Settings::default();
        let json = serde_json::to_string(&defaults).unwrap();
        assert!(!json.contains("\"backdrop\""));
        assert_eq!(defaults.backdrop_mode(), BackdropMode::Solid);
        assert_eq!(defaults.window_backdrop(), WindowBackdrop::Opaque);
        assert!(!defaults.wallpaper_active());

        let legacy: Settings = serde_json::from_str(r#"{"wallpaper":{"path":"photo.png"}}"#).unwrap();
        assert_eq!(legacy.backdrop_mode(), BackdropMode::Wallpaper);
        assert_eq!(legacy.window_backdrop(), WindowBackdrop::Opaque);
        assert!(legacy.wallpaper_active());
    }

    #[test]
    fn switching_backdrop_mode_preserves_wallpaper_path_and_disables_follow_colors() {
        use super::{BackdropMode, BackdropStyle, WindowBackdrop};

        let mut settings: Settings = serde_json::from_str(
            r#"{"wallpaper":{"path":"photo.png","adjustments":{"follow_colors":true}}}"#,
        )
        .unwrap();
        settings.set_backdrop_mode(BackdropMode::Frosted);
        settings.backdrop.style = BackdropStyle::Rich;
        settings.backdrop.opacity = Some(140);
        settings.backdrop.effect = Some(35);
        settings.normalize();

        let saved = serde_json::to_string(&settings).unwrap();
        let loaded: Settings = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded.backdrop_mode(), BackdropMode::Frosted);
        assert_eq!(loaded.window_backdrop(), WindowBackdrop::Frosted(BackdropStyle::Rich));
        assert_eq!(loaded.wallpaper.path.as_deref(), Some(std::path::Path::new("photo.png")));
        assert!(!loaded.wallpaper.adjustments.follow_colors);
        assert!(!loaded.wallpaper_active());
        assert_eq!(loaded.backdrop.opacity, Some(100));
        assert_eq!(loaded.backdrop.effect, Some(35));

        let mut cleared = loaded;
        cleared.set_backdrop_mode(BackdropMode::Wallpaper);
        assert!(cleared.wallpaper_active());
        cleared.set_backdrop_mode(BackdropMode::Solid);
        assert_eq!(cleared.backdrop_mode(), BackdropMode::Solid);
        assert!(!cleared.wallpaper_active());
        assert_eq!(cleared.wallpaper.path.as_deref(), Some(std::path::Path::new("photo.png")));
    }
}
