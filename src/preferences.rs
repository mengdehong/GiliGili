pub mod danmaku;
pub mod feed;
pub mod media;

use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    num::NonZeroU64,
    path::PathBuf,
};

use giligili::bilibili::NetworkPrefs;
use gpui_kit::{Window, component::ThemeMode};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::{
    backup::WebDavPrefs,
    desktop::WindowPrefs,
    diagnostics::UpdatePrefs,
    navigation::{Destination, HomeTab, Library},
    shortcuts::ShortcutBindings,
    webview::BrowserMode,
};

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
    pub sidebar_icons_only: bool,
    pub destinations: Vec<Placement<Destination>>,
    pub home_tabs: Vec<Placement<HomeTab>>,
    pub startup: Destination,
}

impl Default for NavigationPrefs {
    fn default() -> Self {
        Self {
            layout: NavigationLayout::Sidebar,
            sidebar_icons_only: false,
            destinations: Placement::defaults(&Destination::ALL),
            home_tabs: Placement::defaults(&HomeTab::ALL),
            startup: Destination::Home,
        }
    }
}

impl NavigationPrefs {
    pub fn normalize(&mut self) {
        Placement::normalize(&mut self.destinations, &Destination::ALL);
        Placement::normalize(&mut self.home_tabs, &HomeTab::ALL);
        for entry in &mut self.destinations {
            if entry.item == Destination::Settings {
                entry.visible = true;
            }
        }
        if !self.home_tabs.iter().any(|entry| entry.visible) {
            self.home_tabs[0].visible = true;
        }
    }

    pub fn first_home_tab(&self) -> HomeTab {
        if self
            .home_tabs
            .iter()
            .any(|entry| entry.visible && entry.item == HomeTab::Popular)
        {
            return HomeTab::Popular;
        }
        self.home_tabs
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
        (Self::Light, "亮色"),
        (Self::Dark, "暗色"),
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
}

impl Default for DynamicsPrefs {
    fn default() -> Self {
        Self {
            export_footer: true,
            check_after_publish: false,
            keywords: Vec::new(),
            hide_commercial: false,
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

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub window: WindowPrefs,
    pub shortcuts: ShortcutBindings,
    pub navigation: NavigationPrefs,
    pub library: Vec<Placement<Library>>,
    pub appearance: Appearance,
    pub scale: u16,
    pub wide_layout: bool,
    pub home_card_width: u16,
    pub list_card_width: u16,
    pub home_refresh: bool,
    pub hide_top_on_scroll: bool,
    pub hide_bottom_on_scroll: bool,
    pub comments: CommentPrefs,
    pub dynamics: DynamicsPrefs,
    pub video: VideoPrefs,
    pub messages: MessagePrefs,
    pub live_photo: LivePhotoPreview,
    pub browser: BrowserMode,
    pub danmaku: danmaku::Prefs,
    pub feed: feed::FeedPrefs,
    pub media: media::MediaPrefs,
    pub segments: giligili::bilibili::segments::Preferences,
    pub offline_cache_path: Option<PathBuf>,
    pub persistent_incognito: bool,
    pub webdav: WebDavPrefs,
    pub network: NetworkPrefs,
    pub updates: UpdatePrefs,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            window: WindowPrefs::default(),
            shortcuts: ShortcutBindings::default(),
            navigation: NavigationPrefs::default(),
            library: Placement::defaults(&Library::ALL),
            appearance: Appearance::default(),
            scale: 100,
            wide_layout: true,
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
    pub fn cache_path(&self) -> Result<PathBuf, String> {
        self.offline_cache_path.clone().map_or_else(crate::downloads::default_path, Ok)
    }

    pub fn load() -> io::Result<Self> {
        let mut settings = match fs::read(settings_path()?) {
            Ok(data) => serde_json::from_slice::<Self>(&data)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(error),
        };
        settings.normalize();
        Ok(settings)
    }

    pub(crate) fn normalize(&mut self) {
        self.navigation.normalize();
        self.shortcuts.normalize();
        Placement::normalize(&mut self.library, &Library::ALL);
        self.scale = self.scale.clamp(50, 200);
        self.home_card_width = self.home_card_width.clamp(160, 520);
        self.list_card_width = self.list_card_width.clamp(160, 520);
        self.comments.fold_lines = self.comments.fold_lines.min(30);
        self.comments.fold_depth = self.comments.fold_depth.min(30);
        self.comments.mention_limit = self.comments.mention_limit.min(30);
        self.danmaku.normalize();
        self.feed.filters.min_like_percent = self.feed.filters.min_like_percent.min(100);
        self.media.normalize();
        self.network.retry_count = self.network.retry_count.min(NetworkPrefs::MAX_RETRY_COUNT);
        self.network.retry_delay_ms = self.network.retry_delay_ms.min(NetworkPrefs::MAX_RETRY_DELAY_MS);
        self.network.cache_max_bytes = self.network.cache_max_bytes.min(NetworkPrefs::MAX_CACHE_BYTES);
    }

    pub fn save(&self) -> io::Result<()> {
        let path = settings_path()?;
        let directory = path.parent().expect("settings path has a parent");
        fs::create_dir_all(directory)?;
        let mut file = NamedTempFile::new_in(directory)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist(path).map_err(|error| error.error)?;
        Ok(())
    }

    pub fn scale(&self) -> f32 {
        f32::from(self.scale) / 100.
    }
}

pub(crate) fn config_dir() -> io::Result<PathBuf> {
    let root = dirs::config_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "找不到应用配置目录"))?;
    Ok(root.join("giligili"))
}

fn settings_path() -> io::Result<PathBuf> {
    Ok(config_dir()?.join("settings.json"))
}
