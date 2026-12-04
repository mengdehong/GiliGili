use app_core::updates::UpdatePrefs;
pub mod danmaku;
pub mod feed;
pub mod media;

use std::{collections::BTreeMap, num::NonZeroU64, path::PathBuf};

use app_core::NetworkPrefs;
use app_core::backup::{BackupSettings, WebDavPrefs};
use gpui_kit::{Window, component::ThemeMode};
use serde::{Deserialize, Serialize};

use crate::{
    navigation::{Destination, HomeTab, Library, MineTab},
    shortcuts::ShortcutBindings,
    webview::BrowserMode,
};
use platform::desktop::WindowPrefs;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NavigationLayout {
    #[default]
    Sidebar,
    Bottom,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Placement<T> {
    pub item: T,
    pub visible: bool,
}

impl<T: Copy + PartialEq> Placement<T> {
    fn normalize(items: &mut Vec<Self>, defaults: &[T]) {
        let mut seen = Vec::new();
        items.retain(|entry| {
            if seen.contains(&entry.item) {
                return false;
            }
            seen.push(entry.item);
            true
        });
        for &item in defaults {
            if !seen.contains(&item) {
                items.push(Self {
                    item,
                    visible: true,
                });
            }
        }
    }

    fn defaults(items: &[T]) -> Vec<Self> {
        items
            .iter()
            .map(|&item| Self {
                item,
                visible: true,
            })
            .collect()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct NavigationPrefs {
    pub layout: NavigationLayout,
    pub destinations: Vec<Placement<Destination>>,
    pub home_views: Vec<Placement<HomeTab>>,
    pub startup: Destination,
    pub(crate) mine_start: MineTab,
}

impl Default for NavigationPrefs {
    fn default() -> Self {
        Self {
            layout: NavigationLayout::Sidebar,
            destinations: Placement::defaults(&Destination::ALL),
            home_views: Placement::defaults(&HomeTab::ALL),
            startup: Destination::Home,
            mine_start: MineTab::Library(Library::History),
        }
    }
}

impl NavigationPrefs {
    pub fn normalize(&mut self) {
        Placement::normalize(&mut self.destinations, &Destination::ALL);
        Placement::normalize(&mut self.home_views, &HomeTab::ALL);
        for entry in &mut self.destinations {
            if entry.item == Destination::Settings {
                entry.visible = true;
            }
        }
        if !self.home_views.iter().any(|entry| entry.visible) {
            self.home_views[0].visible = true;
        }
    }

    pub fn first_home_tab(&self) -> HomeTab {
        if self
            .home_views
            .iter()
            .any(|entry| entry.visible && entry.item == HomeTab::Recommend)
        {
            return HomeTab::Recommend;
        }
        self.home_views
            .iter()
            .find(|entry| entry.visible)
            .map(|entry| entry.item)
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
    Black,
}

impl Appearance {
    pub const ALL: [(Self, &'static str); 4] = [
        (Self::System, "跟随系统"),
        (Self::Light, "浅色"),
        (Self::Dark, "深色"),
        (Self::Black, "纯黑"),
    ];

    pub fn mode(self, window: &Window) -> ThemeMode {
        match self {
            Self::System => ThemeMode::from(window.appearance()),
            Self::Light => ThemeMode::Light,
            Self::Dark | Self::Black => ThemeMode::Dark,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct CommentPrefs {
    pub show_video: bool,
    pub show_bangumi: bool,
    pub fold_lines: u16,
    pub fold_depth: u16,
    pub emote_hints: bool,
    pub export_footer: bool,
    pub check_after_send: bool,
    pub record_sent: bool,
    pub keywords: Vec<String>,
    pub hide_commercial: bool,
    pub hide_description: bool,
    pub mention_limit: u16,
    pub hide_mentions_only: bool,
}

impl Default for CommentPrefs {
    fn default() -> Self {
        Self {
            show_video: true,
            show_bangumi: true,
            fold_lines: 6,
            fold_depth: 3,
            emote_hints: true,
            export_footer: true,
            check_after_send: false,
            record_sent: true,
            keywords: Vec::new(),
            hide_commercial: false,
            hide_description: false,
            mention_limit: 0,
            hide_mentions_only: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct VideoPrefs {
    pub quick_favorite: bool,
    pub default_folders: BTreeMap<NonZeroU64, NonZeroU64>,
    pub ai_summary: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct MessagePrefs {
    pub private: bool,
    pub reply: bool,
    pub mention: bool,
    pub like: bool,
    pub system: bool,
    pub hide_likes: bool,
    pub notification_preview: bool,
}

impl Default for MessagePrefs {
    fn default() -> Self {
        Self {
            private: true,
            reply: true,
            mention: true,
            like: true,
            system: true,
            hide_likes: false,
            notification_preview: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct DynamicsPrefs {
    pub export_footer: bool,
    pub check_after_publish: bool,
    pub keywords: Vec<String>,
    pub hide_commercial: bool,
    pub(crate) feed_width: Option<BrowseWidth>,
    pub(crate) detail_width: Option<BrowseWidth>,
}

impl Default for DynamicsPrefs {
    fn default() -> Self {
        Self {
            export_footer: true,
            check_after_publish: false,
            keywords: Vec::new(),
            hide_commercial: false,
            feed_width: None,
            detail_width: None,
        }
    }
}

pub fn parse_keywords(input: &str) -> Vec<String> {
    input
        .split([',', '，', '\n'])
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

pub fn contains_keyword(keywords: &[String], text: &str) -> bool {
    if keywords.is_empty() {
        return false;
    }
    let text = text.to_lowercase();
    keywords.iter().any(|keyword| text.contains(keyword))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LivePhotoPreview {
    #[default]
    Video,
    Still,
}

impl LivePhotoPreview {
    pub const ALL: [(Self, &'static str); 2] = [(Self::Video, "视频"), (Self::Still, "静态图片")];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct BrowseWidth(u16);

impl BrowseWidth {
    const FULL: u16 = 10_000;

    pub(crate) const FILL: Self = Self(Self::FULL);

    pub(crate) fn from_fraction(fraction: f32) -> Self {
        Self(((fraction * f32::from(Self::FULL)).round() as u16).clamp(1, Self::FULL - 1))
    }

    fn normalize(&mut self) {
        self.0 = self.0.clamp(1, Self::FULL);
    }

    pub(crate) fn fraction(self) -> f32 {
        f32::from(self.0) / f32::from(Self::FULL)
    }
}

impl Default for BrowseWidth {
    fn default() -> Self {
        Self(7000)
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub(crate) window: WindowPrefs,
    pub(crate) shortcuts: ShortcutBindings,
    pub(crate) navigation: NavigationPrefs,
    pub(crate) library: Vec<Placement<Library>>,
    pub(crate) appearance: Appearance,
    pub(crate) font_family: Option<String>,
    pub(crate) reduce_motion: bool,
    pub(crate) scale: u16,
    pub(crate) wide_layout: bool,
    pub(crate) browse_width: BrowseWidth,
    pub(crate) home_card_width: u16,
    pub(crate) list_card_width: u16,
    pub(crate) home_refresh: bool,
    pub(crate) hide_top_on_scroll: bool,
    pub(crate) hide_bottom_on_scroll: bool,
    pub(crate) comments: CommentPrefs,
    pub(crate) dynamics: DynamicsPrefs,
    pub(crate) video: VideoPrefs,
    pub(crate) messages: MessagePrefs,
    pub(crate) live_photo: LivePhotoPreview,
    pub(crate) browser: BrowserMode,
    pub(crate) danmaku: danmaku::Prefs,
    pub(crate) feed: feed::FeedPrefs,
    pub(crate) media: media::MediaPrefs,
    pub(crate) segments: app_core::segments::Preferences,
    pub(crate) offline_cache_path: Option<PathBuf>,
    pub(crate) persistent_incognito: bool,
    pub(crate) webdav: WebDavPrefs,
    pub(crate) network: NetworkPrefs,
    pub(crate) updates: UpdatePrefs,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            window: WindowPrefs::default(),
            shortcuts: ShortcutBindings::default(),
            navigation: NavigationPrefs::default(),
            library: Placement::defaults(&Library::ALL),
            appearance: Appearance::default(),
            font_family: None,
            reduce_motion: false,
            scale: Self::DEFAULT_SCALE,
            wide_layout: true,
            browse_width: BrowseWidth::default(),
            home_card_width: 232,
            list_card_width: 260,
            home_refresh: true,
            hide_top_on_scroll: false,
            hide_bottom_on_scroll: false,
            comments: CommentPrefs::default(),
            dynamics: DynamicsPrefs::default(),
            video: VideoPrefs::default(),
            messages: MessagePrefs::default(),
            live_photo: LivePhotoPreview::default(),
            browser: BrowserMode::default(),
            danmaku: danmaku::Prefs::default(),
            feed: feed::FeedPrefs::default(),
            media: media::MediaPrefs::default(),
            segments: Default::default(),
            offline_cache_path: None,
            persistent_incognito: false,
            webdav: WebDavPrefs::default(),
            network: NetworkPrefs::default(),
            updates: UpdatePrefs::default(),
        }
    }
}

impl Settings {
    pub(crate) const DEFAULT_SCALE: u16 = 100;
    pub(crate) const SCALE_RANGE: std::ops::RangeInclusive<u16> = 50..=200;

    pub(crate) fn normalize(&mut self) {
        self.navigation.normalize();
        self.shortcuts.normalize();
        Placement::normalize(&mut self.library, &Library::ALL);
        self.scale = self
            .scale
            .clamp(*Self::SCALE_RANGE.start(), *Self::SCALE_RANGE.end());
        self.browse_width.normalize();
        for width in [&mut self.dynamics.feed_width, &mut self.dynamics.detail_width]
            .into_iter()
            .flatten()
        {
            width.normalize();
        }
        self.home_card_width = self.home_card_width.clamp(160, 520);
        self.list_card_width = self.list_card_width.clamp(160, 520);
        self.comments.fold_lines = self.comments.fold_lines.min(30);
        self.comments.fold_depth = self.comments.fold_depth.min(30);
        self.comments.mention_limit = self.comments.mention_limit.min(30);
        self.danmaku.normalize();
        self.feed.filters.min_like_percent = self.feed.filters.min_like_percent.min(100);
        self.media.normalize();
        self.network.retry_count = self.network.retry_count.min(NetworkPrefs::MAX_RETRY_COUNT);
        self.network.retry_delay_ms = self
            .network
            .retry_delay_ms
            .min(NetworkPrefs::MAX_RETRY_DELAY_MS);
        self.network.cache_max_bytes = self
            .network
            .cache_max_bytes
            .min(NetworkPrefs::MAX_CACHE_BYTES);
    }

    pub fn scale(&self) -> f32 {
        f32::from(self.scale) / 100.
    }

    pub fn network(&self) -> &NetworkPrefs {
        &self.network
    }
}

impl BackupSettings for Settings {
    fn normalize_backup(&mut self) {
        self.normalize();
    }

    fn retain_webdav(&mut self, current: &Self) {
        self.webdav = current.webdav.clone();
    }
}
