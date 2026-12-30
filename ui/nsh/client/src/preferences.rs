pub mod appearance;
pub mod feed;
pub mod keyboard;
pub mod navigation;
pub mod subtitles;
pub use ui_model::grid::{CardDensity, CardList, CardWidths, GridKind, GridWidth, GridWidths};
pub use ui_model::layout::{PlaybackLayout, PlaybackLayouts, PlaybackSurface, SidebarWidths};
pub use ui_model::player_sidebar::PlayerSidebarTab;
pub use ui_model::split_sidebar::SidebarMemory;

use app_core::{
    RequestError,
    feed::{RankCategory, preferences::FeedPrefs},
    segments::{self, Policy},
    streams::{
        AudioQuality, AudioQualityPreference, Codec, LiveQualityPreference, VideoQualityPreference,
        order_codecs,
    },
    updates::UpdateChannel,
};
use media_core::{
    playback::{
        Buffer, EnhancementPreset, EnhancementTier, HardwareDecode, HoldRate, PlayerOptions,
        ProgressStyle, SubtitlePolicy, SuperResolution, Volume, normalize_rates,
    },
    playlist::EndBehavior,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

const VERSION: u64 = 1;
pub const MAX_RANK_PINS: usize = 7;
pub const BUFFER_MIB: [u16; 6] = [8, 16, 32, 64, 96, 128];
pub const BUFFER_SECONDS: [u16; 11] = [3, 5, 8, 10, 12, 16, 20, 30, 45, 60, 90];
#[cfg(not(any(target_os = "ios", target_os = "tvos")))]
pub const SKIP_SECONDS: [u16; 3] = [5, 10, 15];
#[cfg(not(any(target_os = "ios", target_os = "tvos")))]
pub const HOLD_RATES: [u16; 3] = [150, 200, 300];
#[cfg(any(target_os = "ios", target_os = "tvos"))]
pub const SKIP_SECONDS: [u16; 4] = [5, 10, 15, 30];
#[cfg(any(target_os = "ios", target_os = "tvos"))]
pub const HOLD_RATES: [u16; 4] = [150, 200, 250, 300];
pub const RATE_PRESETS: [u16; 8] = [50, 75, 100, 125, 150, 200, 250, 300];
const MOBILE_SPEED_PRESETS: [u16; 7] = [50, 75, 100, 125, 150, 200, 300];

pub fn default_rates(tv: bool) -> &'static [u16] {
    if tv {
        &RATE_PRESETS
    } else {
        &MOBILE_SPEED_PRESETS
    }
}

pub fn rate_number(rate: u16) -> String {
    (f64::from(rate) / 100.).to_string()
}

pub fn format_rate(rate: u16) -> String {
    format!("{}×", rate_number(rate))
}

pub const CAPTION_SCALES: [u16; 4] = [80, 100, 120, 140];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuperResolutionMode {
    #[default]
    Off,
    Performance,
    Quality,
}

impl SuperResolutionMode {
    pub const ALL: [Self; 3] = [Self::Off, Self::Performance, Self::Quality];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::Performance => "性能",
            Self::Quality => "质量",
        }
    }

    pub fn preset(self, anime: bool) -> EnhancementPreset {
        match (self, anime) {
            (Self::Off, _) => EnhancementPreset::Original,
            (Self::Performance, true) => EnhancementPreset::Anime(EnhancementTier::Performance),
            (Self::Quality, true) => EnhancementPreset::Anime(EnhancementTier::Quality),
            (Self::Performance, false) => EnhancementPreset::General(EnhancementTier::Performance),
            (Self::Quality, false) => EnhancementPreset::General(EnhancementTier::Quality),
        }
    }

    pub fn resolve(self, anime: bool) -> SuperResolution {
        self.preset(anime).mode()
    }
}

pub fn hardware_decode_label(mode: HardwareDecode) -> &'static str {
    match mode {
        HardwareDecode::Auto => "自动硬解",
        HardwareDecode::AutoCopy => "兼容硬解",
        HardwareDecode::Off => "软件解码",
    }
}

pub fn hardware_decode_wire(mode: HardwareDecode) -> &'static str {
    match mode {
        HardwareDecode::Auto => "auto",
        HardwareDecode::AutoCopy => "compatible",
        HardwareDecode::Off => "software",
    }
}

pub fn super_resolution_wire(mode: SuperResolution) -> &'static str {
    match mode {
        SuperResolution::Anime4kS => "anime4k_s",
        SuperResolution::Anime4kM => "anime4k_m",
        SuperResolution::Fsrcnnx => "fsrcnnx",
        SuperResolution::ArtCnnC4F16 => "art_cnn_c4f16",
        SuperResolution::Fsr => "fsr",
        _ => "off",
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptionPosition {
    #[default]
    Bottom,
    Raised,
    Top,
    Custom(u8),
}

impl CaptionPosition {
    pub const ALL: [Self; 3] = [Self::Bottom, Self::Raised, Self::Top];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bottom => "底部",
            Self::Raised => "上移",
            Self::Top => "顶部",
            Self::Custom(_) => "自定义",
        }
    }

    pub fn choices(self) -> impl Iterator<Item = Self> {
        Self::ALL
            .into_iter()
            .chain(matches!(self, Self::Custom(_)).then_some(self))
    }

    pub fn fraction(self) -> Option<f32> {
        match self {
            Self::Custom(percent) => Some(f32::from(percent.min(100)) / 100.),
            _ => None,
        }
    }
}

/// The session pause lives in the process-wide Client. Only the choice for
/// the next launch belongs in the settings document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "bool", into = "bool")]
pub enum HistoryMode {
    #[default]
    Remember,
    Paused,
    Disabled,
}

impl HistoryMode {
    pub const ALL: [Self; 3] = [Self::Remember, Self::Paused, Self::Disabled];

    pub fn label(self) -> &'static str {
        match self {
            Self::Remember => "记住",
            Self::Paused => "本次不记",
            Self::Disabled => "始终不记",
        }
    }
}

impl From<bool> for HistoryMode {
    fn from(remember: bool) -> Self {
        if remember {
            Self::Remember
        } else {
            Self::Disabled
        }
    }
}

impl From<HistoryMode> for bool {
    fn from(mode: HistoryMode) -> Self {
        mode != HistoryMode::Disabled
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutPrefs {
    pub sidebars: SidebarWidths,
    pub grid_widths: GridWidths,
    pub playback_layouts: PlaybackLayouts,
    pub theater_sidebar_open: bool,
    pub theater_sidebar_tab: PlayerSidebarTab,
    pub split_sidebar: SidebarMemory,
}

impl LayoutPrefs {
    pub fn normalize(&mut self) {
        self.sidebars.normalize();
        self.split_sidebar.normalize();
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Network {
    pub proxy: app_core::network::ProxyMode,
}

impl Network {
    pub fn requests(&self) -> app_core::NetworkPrefs {
        app_core::NetworkPrefs {
            proxy: self.proxy.clone(),
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    #[serde(skip)]
    pub search: Option<crate::search::hints::Options>,
    pub video: app_core::favorites::Preferences,
    pub comments: app_core::comments::Preferences,
    pub interactions: app_core::comments::InteractionPrefs,
    pub badges: ui_model::messages::badge::MessagePrefs,
    pub system_notifications: bool,
    pub clipboard_links: bool,
    pub dynamics: app_core::dynamics::Filters,
    pub feed: FeedPrefs,
    pub navigation: navigation::Navigation,
    pub phone_rank_pins: Vec<RankCategory>,
    pub live_home: crate::live::discovery::Layout,
    pub anime_home: ui_model::pgc_home::PgcHomeLayout,
    pub film_home: ui_model::pgc_home::PgcHomeLayout,
    pub network: Network,
    pub appearance: appearance::Appearance,
    pub visuals: appearance::Local,
    pub card_density: CardDensity,
    pub card_widths: CardWidths,
    pub sidebars: SidebarWidths,
    pub grid_widths: GridWidths,
    pub playback_layouts: PlaybackLayouts,
    pub theater_sidebar_open: bool,
    pub theater_sidebar_tab: PlayerSidebarTab,
    pub split_sidebar: SidebarMemory,
    pub autoplay: bool,
    pub enter_fullscreen: bool,
    pub exit_fullscreen: bool,
    pub progress_style: ProgressStyle,
    pub volume_balance: bool,
    pub volume_level: u16,
    pub audio_delay_ms: i32,
    pub vod_buffer: Buffer,
    pub live_buffer: Buffer,
    pub muted: bool,
    pub system_media: app_core::system_media::SystemMedia,
    pub danmaku: crate::comments::Comments,
    pub subtitle_policy: SubtitlePolicy,
    pub caption_position: CaptionPosition,
    pub drag_captions: bool,
    pub caption_scale: u16,
    pub fullscreen_caption_scale: Option<u16>,
    pub caption_style: subtitles::CaptionStyle,
    pub rates: Option<Vec<u16>>,
    pub rate_percent: u16,
    pub hold_rate: HoldRate,
    pub quality: VideoQualityPreference,
    pub cellular_quality: VideoQualityPreference,
    pub audio_quality: AudioQualityPreference,
    pub live_quality: LiveQualityPreference,
    pub preferred_codec: Option<Codec>,
    pub hardware_decode: HardwareDecode,
    pub super_resolution: SuperResolutionMode,
    #[serde(rename = "remember")]
    pub history_mode: HistoryMode,
    pub watch_sync: bool,
    pub skip_seconds: u16,
    pub sponsor: crate::sponsor::Options,
    pub opening: Policy,
    pub ending: Policy,
    pub end_behavior: Option<EndBehavior>,
    pub watch_later_auto_remove: bool,
    pub wifi_only_download: bool,
    pub auto_check_updates: bool,
    pub update_channel: UpdateChannel,
}

impl Default for Preferences {
    fn default() -> Self {
        let player = PlayerOptions::default();
        Self {
            search: None,
            video: Default::default(),
            comments: Default::default(),
            interactions: Default::default(),
            badges: Default::default(),
            system_notifications: false,
            dynamics: Default::default(),
            feed: FeedPrefs::default(),
            navigation: navigation::Navigation::default(),
            phone_rank_pins: vec![
                RankCategory::Game,
                RankCategory::Tech,
                RankCategory::Knowledge,
            ],
            live_home: Default::default(),
            anime_home: ui_model::pgc_home::PgcHomeLayout::default_for(
                app_core::pgc_browse::BrowseKind::Anime,
            ),
            film_home: ui_model::pgc_home::PgcHomeLayout::default_for(
                app_core::pgc_browse::BrowseKind::Film,
            ),
            network: Network::default(),
            appearance: Default::default(),
            visuals: Default::default(),
            card_density: CardDensity::default(),
            card_widths: CardWidths::default(),
            sidebars: SidebarWidths::default(),
            grid_widths: GridWidths::default(),
            playback_layouts: PlaybackLayouts::default(),
            theater_sidebar_open: false,
            theater_sidebar_tab: PlayerSidebarTab::default(),
            split_sidebar: SidebarMemory::default(),
            autoplay: player.autoplay,
            enter_fullscreen: player.enter_fullscreen,
            exit_fullscreen: player.exit_fullscreen,
            progress_style: player.progress_style,
            volume_balance: Volume::default().balance,
            volume_level: Volume::default().level,
            audio_delay_ms: 0,
            vod_buffer: Buffer::VOD,
            live_buffer: Buffer::LIVE,
            muted: false,
            system_media: Default::default(),
            clipboard_links: false,
            danmaku: crate::comments::Comments::default(),
            subtitle_policy: SubtitlePolicy::default(),
            caption_position: CaptionPosition::default(),
            drag_captions: player.subtitles.draggable,
            caption_scale: 100,
            fullscreen_caption_scale: None,
            caption_style: Default::default(),
            rates: None,
            rate_percent: player.video.rate,
            hold_rate: player.hold_rate,
            quality: VideoQualityPreference::Automatic,
            cellular_quality: VideoQualityPreference::Automatic,
            audio_quality: AudioQualityPreference::Fixed(AudioQuality::Kbps192.code()),
            live_quality: LiveQualityPreference::Automatic,
            preferred_codec: None,
            hardware_decode: HardwareDecode::Auto,
            super_resolution: SuperResolutionMode::Off,
            history_mode: HistoryMode::default(),
            watch_sync: false,
            skip_seconds: 10,
            sponsor: Default::default(),
            opening: Policy::Manual,
            ending: Policy::Manual,
            end_behavior: player.end_behavior,
            watch_later_auto_remove: false,
            wifi_only_download: false,
            auto_check_updates: true,
            update_channel: UpdateChannel::installed(env!("CARGO_PKG_VERSION")),
        }
    }
}

fn file_error() -> RequestError {
    RequestError::Retryable("无法读取或保存本机设置，原有数据已保留。".into())
}

fn document(value: Value) -> Result<Map<String, Value>, RequestError> {
    let map = match value {
        Value::Null => Map::new(),
        Value::Object(map) => map,
        _ => return Err(file_error()),
    };
    if let Some(version) = map.get("version") {
        match version.as_u64() {
            Some(version) if version <= VERSION => {}
            Some(_) => {
                return Err(RequestError::Unavailable(
                    "设置由较新版本保存，请使用兼容版本打开。".into(),
                ));
            }
            None => return Err(file_error()),
        }
    }
    Ok(map)
}

fn field<T: DeserializeOwned>(map: &Map<String, Value>, key: &str, default: T) -> T {
    map.get(key)
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or(default)
}

impl Preferences {
    pub fn segments(&self) -> segments::Preferences {
        segments::Preferences {
            opening: self.opening,
            ending: self.ending,
            ..self.sponsor.settings()
        }
    }

    pub fn show_comments(&self, series: bool) -> bool {
        if series {
            self.comments.show_bangumi
        } else {
            self.comments.show_video
        }
    }

    pub fn publish_media_title(&self, records_progress: bool) -> bool {
        self.remember()
            && records_progress
            && self.system_media.enabled
            && !self.system_media.hide_metadata
    }

    pub fn remember(&self) -> bool {
        self.history_mode == HistoryMode::Remember
    }

    pub(crate) fn apply_history(&self, app: &app_core::Application) {
        let enabled = self.remember();
        crate::history::set_remember(enabled);
        app.set_browsing_persistence(enabled);
    }

    pub fn layout(&self) -> LayoutPrefs {
        LayoutPrefs {
            sidebars: self.sidebars,
            grid_widths: self.grid_widths,
            playback_layouts: self.playback_layouts,
            theater_sidebar_open: self.theater_sidebar_open,
            theater_sidebar_tab: self.theater_sidebar_tab,
            split_sidebar: self.split_sidebar,
        }
    }

    pub fn apply_layout(&mut self, mut layout: LayoutPrefs) {
        layout.normalize();
        self.sidebars = layout.sidebars;
        self.grid_widths = layout.grid_widths;
        self.playback_layouts = layout.playback_layouts;
        self.theater_sidebar_open = layout.theater_sidebar_open;
        self.theater_sidebar_tab = layout.theater_sidebar_tab;
        self.split_sidebar = layout.split_sidebar;
    }

    pub fn codecs(&self, supported: &[Codec]) -> Vec<Codec> {
        order_codecs(supported, self.preferred_codec)
    }

    pub fn video_quality(&self, network: crate::NetworkState) -> VideoQualityPreference {
        if network.allows_wifi_only() {
            self.quality
        } else {
            self.cellular_quality
        }
    }

    pub fn streams(&self, supported: &[Codec]) -> crate::playback::StreamOptions {
        self.streams_for(supported, crate::NetworkState::default())
    }

    pub fn streams_for(
        &self,
        supported: &[Codec],
        network: crate::NetworkState,
    ) -> crate::playback::StreamOptions {
        crate::playback::StreamOptions {
            video: self.video_quality(network),
            audio: self.audio_quality,
            codecs: self.codecs(supported),
        }
    }

    pub fn playback_rates(&self, tv: bool, active: u16) -> Vec<u16> {
        let mut rates = self
            .rates
            .as_deref()
            .unwrap_or_else(|| default_rates(tv))
            .to_vec();
        if active > 0
            && let Err(index) = rates.binary_search(&active)
        {
            rates.insert(index, active);
        }
        rates
    }

    pub fn caption_scales(&self) -> subtitles::Scales {
        subtitles::Scales {
            window: self.caption_scale,
            fullscreen: self.fullscreen_caption_scale,
        }
    }

    pub fn held_rate(&self, selected: u16) -> u16 {
        self.hold_rate.resolve(selected).clamp(25, 400)
    }

    pub fn has_custom_buffers(&self) -> bool {
        self.vod_buffer != Buffer::VOD || self.live_buffer != Buffer::LIVE
    }

    pub fn volume(&self) -> Volume {
        Volume {
            balance: self.volume_balance,
            level: self.volume_level.min(Volume::default().limit),
            ..Volume::default()
        }
    }

    pub fn reset_buffers(&mut self) {
        self.vod_buffer = Buffer::VOD;
        self.live_buffer = Buffer::LIVE;
    }

    pub fn card_width(&self, list: CardList) -> u16 {
        self.card_widths.resolve(self.card_density, list)
    }

    pub fn normalized(mut self) -> Self {
        self.card_widths.normalize();
        if matches!(self.caption_position, CaptionPosition::Custom(101..)) {
            self.caption_position = CaptionPosition::default();
        }
        for (buffer, default) in [
            (&mut self.vod_buffer, Buffer::VOD),
            (&mut self.live_buffer, Buffer::LIVE),
        ] {
            if !BUFFER_MIB.contains(&buffer.mib) {
                buffer.mib = default.mib;
            }
            if !BUFFER_SECONDS.contains(&buffer.seconds) {
                buffer.seconds = default.seconds;
            }
        }
        self.appearance.normalize(self.visuals);
        self.navigation.normalize();
        let mut pins = Vec::new();
        for rank in self.phone_rank_pins {
            if rank != RankCategory::All && !pins.contains(&rank) {
                pins.push(rank);
                if pins.len() == MAX_RANK_PINS {
                    break;
                }
            }
        }
        self.phone_rank_pins = pins;
        self.live_home.normalize();
        self.anime_home
            .normalize(app_core::pgc_browse::BrowseKind::Anime);
        self.film_home
            .normalize(app_core::pgc_browse::BrowseKind::Film);
        self.comments.normalize();
        self.sidebars.normalize();
        self.split_sidebar.normalize();
        self.feed.filters.min_like_percent = self.feed.filters.min_like_percent.min(100);
        if let AudioQualityPreference::Fixed(code) = self.audio_quality
            && AudioQuality::from_code(code).is_none()
        {
            self.audio_quality = Self::default().audio_quality;
        }
        if let Some(rates) = &mut self.rates {
            normalize_rates(rates);
            if rates.len() < 2 {
                self.rates = None;
            }
        }
        let rates = self.rates.as_deref().unwrap_or(&RATE_PRESETS);
        if !rates.contains(&self.rate_percent) {
            self.rate_percent = Self::default().rate_percent;
        }
        if let HoldRate::Fixed(rate) = self.hold_rate {
            if rate <= 100 {
                self.hold_rate = HoldRate::Fixed(200);
            } else if !HOLD_RATES.contains(&rate)
                && !rates.contains(&rate)
                && !matches!(rate, 200 | 400)
            {
                self.hold_rate = Self::default().hold_rate;
            }
        }
        if !SKIP_SECONDS.contains(&self.skip_seconds) {
            self.skip_seconds = Self::default().skip_seconds;
        }
        self.caption_style.normalize();
        self.fullscreen_caption_scale = self
            .fullscreen_caption_scale
            .filter(|v| CAPTION_SCALES.contains(v));
        if !CAPTION_SCALES.contains(&self.caption_scale) {
            self.caption_scale = Self::default().caption_scale;
        }
        self.volume_level = self.volume_level.min(Volume::default().limit);
        self.audio_delay_ms = media_core::playback::normalize_audio_delay_ms(self.audio_delay_ms);
        self
    }

    pub fn pgc_home(
        &self,
        kind: app_core::pgc_browse::BrowseKind,
    ) -> &ui_model::pgc_home::PgcHomeLayout {
        match kind {
            app_core::pgc_browse::BrowseKind::Anime => &self.anime_home,
            app_core::pgc_browse::BrowseKind::Film => &self.film_home,
        }
    }

    pub fn pgc_home_mut(
        &mut self,
        kind: app_core::pgc_browse::BrowseKind,
    ) -> &mut ui_model::pgc_home::PgcHomeLayout {
        match kind {
            app_core::pgc_browse::BrowseKind::Anime => &mut self.anime_home,
            app_core::pgc_browse::BrowseKind::Film => &mut self.film_home,
        }
    }

    fn decode(value: Value) -> Result<Self, RequestError> {
        let map = document(value)?;
        let default = Self::default();
        Ok(Self {
            search: None,
            video: field(&map, "video", default.video),
            comments: field(&map, "comments", default.comments),
            interactions: field(&map, "interactions", default.interactions),
            dynamics: field(&map, "dynamics", default.dynamics),
            feed: field(&map, "feed", default.feed),
            navigation: field(&map, "navigation", default.navigation),
            phone_rank_pins: field(&map, "phone_rank_pins", default.phone_rank_pins),
            live_home: field(&map, "live_home", default.live_home),
            anime_home: field(&map, "anime_home", default.anime_home),
            film_home: field(&map, "film_home", default.film_home),
            network: field(&map, "network", default.network),
            appearance: field(&map, "appearance", default.appearance),
            visuals: field(&map, "visuals", default.visuals),
            card_density: field(&map, "card_density", default.card_density),
            card_widths: field(&map, "card_widths", default.card_widths),
            sidebars: field(&map, "sidebars", default.sidebars),
            grid_widths: field(&map, "grid_widths", default.grid_widths),
            playback_layouts: field(&map, "playback_layouts", default.playback_layouts),
            theater_sidebar_open: field(&map, "theater_sidebar_open", default.theater_sidebar_open),
            theater_sidebar_tab: field(&map, "theater_sidebar_tab", default.theater_sidebar_tab),
            split_sidebar: field(&map, "split_sidebar", default.split_sidebar),
            autoplay: field(&map, "autoplay", default.autoplay),
            enter_fullscreen: field(&map, "enter_fullscreen", default.enter_fullscreen),
            exit_fullscreen: field(&map, "exit_fullscreen", default.exit_fullscreen),
            progress_style: field(&map, "progress_style", default.progress_style),
            volume_balance: field(&map, "volume_balance", default.volume_balance),
            volume_level: field(&map, "volume_level", default.volume_level),
            audio_delay_ms: field(&map, "audio_delay_ms", default.audio_delay_ms),
            vod_buffer: field(&map, "vod_buffer", default.vod_buffer),
            live_buffer: field(&map, "live_buffer", default.live_buffer),
            muted: field(&map, "muted", default.muted),
            badges: field(&map, "badges", default.badges),
            system_notifications: field(&map, "system_notifications", default.system_notifications),
            system_media: field(&map, "system_media", default.system_media),
            clipboard_links: field(&map, "clipboard_links", default.clipboard_links),
            danmaku: field(&map, "danmaku", default.danmaku),
            subtitle_policy: field(&map, "subtitle_policy", default.subtitle_policy),
            caption_position: field(&map, "caption_position", default.caption_position),
            drag_captions: field(&map, "drag_captions", default.drag_captions),
            caption_scale: field(&map, "caption_scale", default.caption_scale),
            fullscreen_caption_scale: field(&map, "fullscreen_caption_scale", None),
            caption_style: field(&map, "caption_style", default.caption_style),
            rates: field(&map, "rates", default.rates),
            rate_percent: field(&map, "rate_percent", default.rate_percent),
            hold_rate: field(&map, "hold_rate", default.hold_rate),
            quality: field(&map, "quality", default.quality),
            cellular_quality: field(&map, "cellular_quality", default.cellular_quality),
            audio_quality: field(&map, "audio_quality", default.audio_quality),
            live_quality: field(&map, "live_quality", default.live_quality),
            preferred_codec: field(&map, "preferred_codec", default.preferred_codec),
            hardware_decode: field(&map, "hardware_decode", default.hardware_decode),
            super_resolution: field(&map, "super_resolution", default.super_resolution),
            watch_sync: field(&map, "watch_sync", false),
            history_mode: if map.contains_key("remember") {
                field(&map, "remember", HistoryMode::Disabled)
            } else {
                default.history_mode
            },
            skip_seconds: field(&map, "skip_seconds", default.skip_seconds),
            sponsor: field(&map, "sponsor", default.sponsor),
            opening: field(&map, "opening", default.opening),
            ending: field(&map, "ending", default.ending),
            end_behavior: if map.contains_key("end_behavior") {
                field(&map, "end_behavior", None)
            } else {
                field(&map, "continuous", false).then_some(EndBehavior::Advance)
            },
            watch_later_auto_remove: field(
                &map,
                "watch_later_auto_remove",
                default.watch_later_auto_remove,
            ),
            wifi_only_download: field(&map, "wifi_only_download", default.wifi_only_download),
            auto_check_updates: field(&map, "auto_check_updates", default.auto_check_updates),
            update_channel: field(&map, "update_channel", default.update_channel),
        }
        .normalized())
    }

    fn encode(&self, existing: Value) -> Result<Value, RequestError> {
        let mut document = document(existing)?;
        let Value::Object(fields) =
            serde_json::to_value(self.clone().normalized()).map_err(|_| file_error())?
        else {
            return Err(file_error());
        };
        document.extend(fields);
        document.insert("version".into(), Value::from(VERSION));
        Ok(Value::Object(document))
    }

    pub(crate) fn encode_document(&self, existing: Value) -> Result<Value, RequestError> {
        self.encode(existing)
    }

    pub fn load_with(
        store: &dyn crate::LocalStore,
        repositories: &dyn app_core::Repositories,
    ) -> Result<Self, RequestError> {
        let mut prefs = Self::decode(store.load_settings()?)?;
        prefs.search = repositories
            .history()
            .ok()
            .and_then(|history| crate::search::hints::Options::read(history.as_ref()).ok());
        if prefs.search.is_none() {
            log::warn!("search preferences unavailable");
        }
        Ok(prefs)
    }

    pub fn save_to(&self, store: &dyn crate::LocalStore) -> Result<(), RequestError> {
        let existing = store.load_settings()?;
        let document = self.encode(existing)?;
        store.save_settings(&document)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::streams::VideoQuality;
    use serde_json::json;

    #[test]
    fn phone_rank_pins_preserve_custom_order_and_an_empty_selection() -> Result<(), RequestError> {
        use RankCategory::*;
        let mut prefs = Preferences::decode(json!({}))?;
        assert_eq!(prefs.phone_rank_pins, [Game, Tech, Knowledge]);
        prefs.phone_rank_pins = vec![Music, All, Game, Music, Food, Tech, Ent, Car, Tv, Movie];
        let saved = Preferences::decode(prefs.encode(json!({}))?)?;
        assert_eq!(
            saved.phone_rank_pins,
            [Music, Game, Food, Tech, Ent, Car, Tv]
        );
        prefs.phone_rank_pins.clear();
        assert!(
            Preferences::decode(prefs.encode(json!({}))?)?
                .phone_rank_pins
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn live_home_preserves_hidden_sources_and_order_on_restart() {
        use crate::live::discovery::Source;
        let mut prefs = Preferences::default();
        prefs.live_home.following = false;
        prefs.live_home.pins.reverse();
        prefs.live_home.blocks.reverse();
        for (source, count) in &mut prefs.live_home.blocks {
            if *source == Source::Platform {
                *count = 0
            }
        }
        let decoded = Preferences::decode(prefs.encode(json!({})).unwrap()).unwrap();
        assert_eq!(decoded.live_home, prefs.live_home);
        assert!(
            !decoded
                .live_home
                .visible()
                .any(|(source, _)| source == Source::Platform)
        );
    }

    #[test]
    fn pgc_home_preserves_hidden_fallback_and_block_order_on_restart() {
        use app_core::pgc_browse::BrowseKind;
        use ui_model::pgc_home::{ContinueStyle, PgcSelection, PgcSource};
        let mut prefs = Preferences::default();
        prefs.anime_home.continue_watching = false;
        prefs.anime_home.continue_style = ContinueStyle::Poster;
        prefs.anime_home.pins.reverse();
        prefs.anime_home.blocks.reverse();
        for (source, rows) in &mut prefs.anime_home.blocks {
            if *source == PgcSource::Fallback {
                *rows = 0;
            }
        }
        prefs.anime_home.fallback_order = PgcSelection::order("4", Some("0"));
        prefs.film_home.continue_watching = false;
        let decoded = Preferences::decode(prefs.encode(json!({})).unwrap())
            .unwrap()
            .normalized();
        assert_eq!(decoded.anime_home, prefs.anime_home);
        assert_eq!(decoded.film_home, prefs.film_home);
        assert!(
            !decoded
                .pgc_home(BrowseKind::Anime)
                .visible()
                .any(|(source, _)| *source == PgcSource::Fallback)
        );
    }

    #[test]
    fn cellular_quality_persists_and_selects_by_network_state() {
        use crate::{NetworkKind, NetworkState};

        let prefs = Preferences {
            quality: VideoQualityPreference::Fixed(VideoQuality::P1080),
            cellular_quality: VideoQualityPreference::Fixed(VideoQuality::P480),
            ..Preferences::default()
        };

        let encoded = prefs.encode(json!({})).unwrap();
        let decoded = Preferences::decode(encoded).unwrap();
        assert_eq!(
            decoded.quality,
            VideoQualityPreference::Fixed(VideoQuality::P1080)
        );
        assert_eq!(
            decoded.cellular_quality,
            VideoQualityPreference::Fixed(VideoQuality::P480)
        );
        assert_eq!(
            decoded.video_quality(NetworkState::new(NetworkKind::Wifi, false)),
            VideoQualityPreference::Fixed(VideoQuality::P1080)
        );
        assert_eq!(
            decoded.video_quality(NetworkState::new(NetworkKind::Cellular, true)),
            VideoQualityPreference::Fixed(VideoQuality::P480)
        );
        assert_eq!(
            decoded.video_quality(NetworkState::new(NetworkKind::Wifi, true)),
            VideoQualityPreference::Fixed(VideoQuality::P480)
        );
        assert_eq!(
            decoded.video_quality(NetworkState::default()),
            VideoQualityPreference::Fixed(VideoQuality::P1080)
        );
    }

    #[test]
    fn output_defaults_and_invalid_buffer_dimensions_are_isolated() {
        let defaults = Preferences::default();
        assert_eq!(defaults.volume_balance, Volume::default().balance);
        assert_eq!(defaults.volume_level, Volume::default().level);
        assert_eq!(defaults.volume().level, Volume::default().level);
        assert_eq!(defaults.audio_delay_ms, 0);
        assert_eq!(defaults.vod_buffer, Buffer::VOD);
        assert_eq!(defaults.live_buffer, Buffer::LIVE);
        assert!(!defaults.has_custom_buffers());
        let mut stored = Preferences::decode(json!({
            "volume_balance": false,
            "volume_level": 42,
            "audio_delay_ms": -163,
            "vod_buffer": {"mib": 512, "seconds": 30},
            "live_buffer": {"mib": 16, "seconds": 0}
        }))
        .unwrap();
        assert!(!stored.volume_balance);
        assert_eq!(stored.volume_level, 42);
        assert_eq!(stored.volume().level, 42);
        assert_eq!(stored.audio_delay_ms, -175);
        assert_eq!(
            Preferences::decode(json!({"volume_level": 250}))
                .unwrap()
                .volume_level,
            100
        );
        assert_eq!(
            Preferences::decode(json!({"volume_level": "invalid"}))
                .unwrap()
                .volume_level,
            100
        );
        assert_eq!(
            Preferences::decode(json!({"audio_delay_ms": 9999}))
                .unwrap()
                .audio_delay_ms,
            media_core::playback::AUDIO_DELAY_MAX_MS
        );
        assert_eq!(
            Preferences::decode(json!({"audio_delay_ms": "invalid"}))
                .unwrap()
                .audio_delay_ms,
            0
        );
        let saved = stored.encode(Value::Null).unwrap();
        assert_eq!(saved["volume_level"], 42);
        assert_eq!(Preferences::decode(saved.clone()).unwrap().volume_level, 42);
        assert_eq!(saved["audio_delay_ms"], -175);
        assert_eq!(Preferences::decode(saved).unwrap().audio_delay_ms, -175);
        assert_eq!(
            stored.vod_buffer,
            Buffer {
                mib: Buffer::VOD.mib,
                seconds: 30
            }
        );
        assert_eq!(
            stored.live_buffer,
            Buffer {
                mib: 16,
                seconds: Buffer::LIVE.seconds
            }
        );
        assert!(stored.has_custom_buffers());
        stored.reset_buffers();
        assert!(!stored.has_custom_buffers());
        assert_eq!(stored.vod_buffer, Buffer::VOD);
        assert_eq!(stored.live_buffer, Buffer::LIVE);
        assert!(!stored.volume_balance);
        let reloaded = Preferences::decode(stored.encode(Value::Null).unwrap()).unwrap();
        assert!(!reloaded.has_custom_buffers());
        assert!(!reloaded.volume_balance);
    }

    #[test]
    fn fullscreen_and_progress_settings_keep_shared_defaults_for_old_or_invalid_fields() {
        let desktop = PlayerOptions::default();
        let stored =
            Preferences::decode(json!({"exit_fullscreen": 1, "progress_style": "invalid"}))
                .unwrap();
        assert_eq!(stored.enter_fullscreen, desktop.enter_fullscreen);
        assert_eq!(stored.exit_fullscreen, desktop.exit_fullscreen);
        assert_eq!(stored.progress_style, desktop.progress_style);
        let stored = Preferences::decode(json!({
            "enter_fullscreen":true, "exit_fullscreen":false, "progress_style":"hidden"
        }))
        .unwrap();
        assert!(stored.enter_fullscreen && !stored.exit_fullscreen);
        assert_eq!(stored.progress_style, ProgressStyle::Hidden);
        let saved = stored.encode(json!({})).unwrap();
        assert_eq!(Preferences::decode(saved).unwrap(), stored);
    }

    #[test]
    fn clipboard_links_require_explicit_device_opt_in() {
        let mut prefs = Preferences::decode(json!({"clipboard_links":"true"})).unwrap();
        assert!(!prefs.clipboard_links);
        prefs.clipboard_links = true;
        assert!(
            Preferences::decode(prefs.encode(json!({})).unwrap())
                .unwrap()
                .clipboard_links
        );
    }

    #[test]
    fn system_media_controls_preserve_privacy_for_unrecorded_playback() {
        let mut prefs =
            Preferences::decode(json!({"system_media":{"track_buttons":"seek"}})).unwrap();
        assert!(prefs.system_media.enabled);
        assert!(prefs.system_media.pause_on_disconnect);
        assert!(prefs.publish_media_title(true));
        assert!(!prefs.publish_media_title(false));
        prefs.history_mode = HistoryMode::Paused;
        assert!(!prefs.publish_media_title(true));
        prefs.history_mode = HistoryMode::Remember;
        prefs.system_media.enabled = false;
        assert!(!prefs.publish_media_title(true));
        prefs.system_media.enabled = true;
        prefs.system_media.hide_metadata = true;
        prefs.system_media.pause_on_disconnect = false;
        let saved = Preferences::decode(prefs.encode(Value::Null).unwrap()).unwrap();
        assert!(!saved.publish_media_title(true));
        assert!(!saved.system_media.pause_on_disconnect);
        assert_eq!(
            saved.system_media.track_buttons,
            app_core::system_media::MediaTrackButtons::Seek
        );
    }

    #[test]
    fn temporary_history_pause_is_never_saved_as_a_permanent_choice() {
        let mut prefs = Preferences::default();
        for (mode, on_restart) in [
            (HistoryMode::Remember, HistoryMode::Remember),
            (HistoryMode::Paused, HistoryMode::Remember),
            (HistoryMode::Disabled, HistoryMode::Disabled),
        ] {
            prefs.history_mode = mode;
            assert_eq!(prefs.remember(), mode == HistoryMode::Remember);
            let document = prefs.encode(json!({"remember":false})).unwrap();
            assert_eq!(document["remember"], on_restart == HistoryMode::Remember);
            assert!(document.get("history_mode").is_none());
            assert_eq!(
                Preferences::decode(document).unwrap().history_mode,
                on_restart
            );
        }
        assert!(
            !Preferences::decode(json!({"remember":"invalid"}))
                .unwrap()
                .remember()
        );
    }

    #[test]
    fn card_widths_are_independent_and_ignore_invalid_or_absent_overrides() {
        let mut p = Preferences::decode(json!({
            "card_density": "compact",
            "card_widths": { "search": 520, "browse": 159 }
        }))
        .unwrap();
        let (browse, search) = CardDensity::Compact.widths();
        assert_eq!(p.card_width(CardList::Browse), browse);
        assert_eq!(p.card_width(CardList::Search), 520);
        for value in ["159", "521", "-200", "4.5", "99999999"] {
            assert!(p.card_widths.set(CardList::Search, value).is_err());
        }
        assert_eq!(p.card_width(CardList::Search), 520);
        p.card_widths.set(CardList::Search, "").unwrap();
        p.card_widths.set(CardList::Browse, "160").unwrap();
        let saved = Preferences::decode(p.encode(Value::Null).unwrap()).unwrap();
        assert_eq!(saved.card_width(CardList::Browse), 160);
        assert_eq!(saved.card_width(CardList::Search), search);
    }

    #[test]
    fn grid_widths_keep_the_manual_choice_across_adaptive_and_fill_modes()
    -> Result<(), RequestError> {
        let mut p = Preferences::decode(json!({}))?;
        let g = &mut p.grid_widths;
        assert_eq!(g.get(GridKind::Home).resolve(GridKind::Home, 1300.), None);
        g.shared = g.shared.resized(GridKind::Live, Some((864., false)));
        g.posters = g.posters.resized(GridKind::Posters, Some((700., false)));
        g.shared = g.shared.resized(GridKind::Home, None);
        assert_eq!(g.shared.resolve(GridKind::Shared, 1200.), Some(864.));
        assert_eq!(g.shared.resolve(GridKind::Live, 1200.), None);
        g.shared = g.shared.resized(GridKind::Shared, Some((1200., true)));
        let restored = Preferences::decode(p.encode(Value::Null)?)?.grid_widths;
        assert_eq!(restored.shared.resolve(GridKind::Home, 1500.), Some(1500.));
        assert_eq!(
            restored
                .shared
                .resized(GridKind::Shared, None)
                .resolve(GridKind::Home, 1500.),
            Some(864.)
        );
        assert_eq!(
            restored.posters.resolve(GridKind::Posters, 1200.),
            Some(700.)
        );
        Ok(())
    }

    #[test]
    fn stream_selection_prefers_supported_codecs_without_inventing_decoders() {
        let mut prefs = Preferences::default();
        let codecs = [Codec::Hevc, Codec::Avc];
        assert_eq!(prefs.codecs(&codecs), codecs);
        prefs.preferred_codec = Some(Codec::Av1);
        assert_eq!(prefs.codecs(&codecs), codecs);
        prefs.preferred_codec = Some(Codec::Avc);
        prefs.audio_quality = AudioQualityPreference::Fixed(AudioQuality::HiRes.code());
        prefs.live_quality = LiveQualityPreference::Fixed(app_core::streams::LiveQuality::Hd);
        let saved = Preferences::decode(prefs.encode(Value::Null).unwrap()).unwrap();
        assert_eq!(saved.streams(&codecs).codecs, [Codec::Avc, Codec::Hevc]);
        assert_eq!(saved.streams(&codecs).audio, prefs.audio_quality);
        assert_eq!(saved.live_quality.code(), Some(150));
        assert_eq!(
            Preferences::decode(json!({"audio_quality": {"fixed": 0}}))
                .unwrap()
                .audio_quality,
            Preferences::default().audio_quality
        );
    }

    #[test]
    fn custom_rates_round_trip_and_reset_to_device_defaults() {
        let mut prefs = Preferences::default();
        assert_eq!(prefs.playback_rates(false, 100), MOBILE_SPEED_PRESETS);
        assert_eq!(prefs.playback_rates(true, 100), RATE_PRESETS);
        prefs.rates = Some(RATE_PRESETS.to_vec());
        assert_eq!(prefs.playback_rates(false, 100), RATE_PRESETS);
        prefs.rates = Some(vec![400, 135, 25, 135]);
        prefs.rate_percent = 135;
        prefs.hold_rate = HoldRate::Fixed(400);
        let mut saved = Preferences::decode(prefs.encode(Value::Null).unwrap()).unwrap();
        assert_eq!(saved.rates, Some(vec![25, 100, 135, 400]));
        assert_eq!(saved.rate_percent, 135);
        saved.rates = None;
        let reset = saved.normalized();
        assert_eq!(reset.rates, None);
        assert_eq!(reset.rate_percent, 100);
        assert_eq!(reset.hold_rate, HoldRate::Fixed(400));
    }

    #[test]
    fn temporary_rate_uses_session_selection_and_respects_host_limit() {
        let mut options = Preferences::default();
        assert_eq!(options.held_rate(150), 200);
        options.hold_rate = HoldRate::Double;
        assert_eq!(options.held_rate(125), 250);
        assert_eq!(options.held_rate(300), 400);
        let saved = options.encode(Value::Null).unwrap();
        assert_eq!(Preferences::decode(saved).unwrap(), options);
        options.hold_rate = HoldRate::Fixed(65000);
        assert_eq!(options.clone().normalized().held_rate(100), 200);
        for legacy in [50, 75, 100] {
            let mut migrated = options.clone();
            migrated.hold_rate = HoldRate::Fixed(legacy);
            assert_eq!(migrated.normalized().hold_rate, HoldRate::Fixed(200));
        }
        assert_eq!(format_rate(50), "0.5×");
        assert_eq!(format_rate(75), "0.75×");
        assert_eq!(format_rate(100), "1×");
        assert_eq!(format_rate(125), "1.25×");
        assert_eq!(format_rate(150), "1.5×");
        assert_eq!(format_rate(200), "2×");
        assert_eq!(format_rate(250), "2.5×");
        assert_eq!(format_rate(300), "3×");

        assert_eq!(
            Preferences::default().playback_rates(false, 250),
            vec![50, 75, 100, 125, 150, 200, 250, 300]
        );
    }
    #[test]
    fn older_partial_settings_keep_valid_values_and_default_invalid_fields() {
        let defaults = Preferences::default();
        assert!(!defaults.system_notifications);
        assert!(!defaults.badges.notification_preview);
        assert!(!defaults.wifi_only_download);
        assert!(!defaults.watch_later_auto_remove);
        assert!(defaults.auto_check_updates);
        assert_eq!(
            defaults.update_channel,
            UpdateChannel::installed(env!("CARGO_PKG_VERSION"))
        );

        let prefs = Preferences::decode(json!({
            "muted": true,
            "remember": false,
            "rate_percent": 65535,
            "quality": {"fixed": "Unknown"},
            "skip_seconds": 0,
            "continuous": "yes",
            "opening": null,
            "ending": "new-policy",
            "caption_position": "unknown",
            "caption_scale": 999,
            "card_density": "unknown",
            "wifi_only_download": "yes",
            "watch_later_auto_remove": "yes",
            "auto_check_updates": "no",
            "update_channel": "nightly"
        }))
        .unwrap();
        assert!(prefs.muted);
        assert!(!prefs.remember());
        assert_eq!(prefs.rate_percent, 100);
        assert_eq!(prefs.skip_seconds, 10);
        assert_eq!(prefs.opening, Policy::Manual);
        assert_eq!(prefs.ending, Policy::Manual);
        assert!(!prefs.segments().enabled);
        assert_eq!(prefs.quality, VideoQualityPreference::Automatic);
        assert_eq!(prefs.end_behavior, None);
        assert_eq!(prefs.card_density, CardDensity::Standard);
        assert!(!prefs.wifi_only_download);
        assert!(!prefs.watch_later_auto_remove);
        assert!(prefs.auto_check_updates);
        assert_eq!(
            prefs.update_channel,
            UpdateChannel::installed(env!("CARGO_PKG_VERSION"))
        );
        let legacy = Preferences::decode(json!({"muted": true})).unwrap();
        assert!(legacy.muted);
        assert!(!legacy.wifi_only_download);
        assert!(!legacy.watch_later_auto_remove);
        assert!(legacy.auto_check_updates);
        assert_eq!(
            legacy.update_channel,
            UpdateChannel::installed(env!("CARGO_PKG_VERSION"))
        );
        let continuous = Preferences::decode(json!({"continuous": true})).unwrap();
        assert_eq!(continuous.end_behavior, Some(EndBehavior::Advance));
        let reset = Preferences::default()
            .encode(json!({"continuous": true}))
            .unwrap();
        assert_eq!(Preferences::decode(reset).unwrap().end_behavior, None);
        assert_eq!(prefs.caption_position, CaptionPosition::Bottom);
        assert_eq!(prefs.caption_scale, 100);
        assert_eq!(Preferences::decode(Value::Null).unwrap(), defaults);
    }

    #[test]
    fn decode_and_super_resolution_preferences_round_trip_and_resolve_by_content_kind() {
        let defaults = Preferences::default();
        assert_eq!(defaults.hardware_decode, HardwareDecode::Auto);
        assert_eq!(defaults.super_resolution, SuperResolutionMode::Off);
        assert_eq!(
            SuperResolutionMode::Performance.resolve(true),
            SuperResolution::Anime4kS
        );
        assert_eq!(
            SuperResolutionMode::Quality.resolve(true),
            SuperResolution::Anime4kM
        );
        assert_eq!(
            SuperResolutionMode::Performance.resolve(false),
            SuperResolution::Fsrcnnx
        );
        assert_eq!(
            SuperResolutionMode::Quality.resolve(false),
            SuperResolution::ArtCnnC4F16
        );
        assert_eq!(
            super_resolution_wire(SuperResolutionMode::Quality.resolve(true)),
            "anime4k_m"
        );
        assert_eq!(
            super_resolution_wire(SuperResolutionMode::Quality.resolve(false)),
            "art_cnn_c4f16"
        );
        assert_eq!(hardware_decode_wire(HardwareDecode::Off), "software");
        assert_eq!(hardware_decode_wire(HardwareDecode::AutoCopy), "compatible");

        let stored = Preferences::decode(json!({
            "hardware_decode": "off",
            "super_resolution": "quality"
        }))
        .unwrap();
        assert_eq!(stored.hardware_decode, HardwareDecode::Off);
        assert_eq!(stored.super_resolution, SuperResolutionMode::Quality);
        let saved = stored.encode(Value::Null).unwrap();
        assert_eq!(Preferences::decode(saved).unwrap(), stored);

        let fallback = Preferences::decode(json!({
            "hardware_decode": "invalid",
            "super_resolution": "invalid"
        }))
        .unwrap();
        assert_eq!(fallback.hardware_decode, HardwareDecode::Auto);
        assert_eq!(fallback.super_resolution, SuperResolutionMode::Off);
    }

    #[test]
    fn legacy_shortcuts_fields_are_ignored_on_decode_and_deserialize() {
        let legacy = json!({
            "muted": true,
            "shortcuts": {
                "mute": "shift-x",
                "search": null,
                "unknown_action": "z"
            }
        });
        let decoded = Preferences::decode(legacy.clone()).unwrap();
        assert!(decoded.muted);
        let deserialized: Preferences = serde_json::from_value(legacy).unwrap();
        assert!(deserialized.muted);
        let malformed = Preferences::decode(json!({
            "muted": true,
            "shortcuts": ["invalid"]
        }))
        .unwrap();
        assert!(malformed.muted);
        let saved = decoded.encode(Value::Null).unwrap();
        assert!(saved.get("shortcuts").is_none());
    }

    #[test]
    fn invalid_sidebar_widths_leave_other_choices_intact() {
        let prefs = Preferences::decode(
            json!({"sidebars":{"navigation":8,"detail":375,"fullscreen":6000}}),
        )
        .unwrap();
        assert_eq!(
            prefs.sidebars,
            SidebarWidths {
                detail: Some(375),
                ..Default::default()
            }
        );
    }

    #[test]
    fn quick_favorites_are_opt_in_and_scoped_to_the_main_account() {
        use std::num::NonZeroU64;
        let main = NonZeroU64::new(10).unwrap();
        let other = NonZeroU64::new(20).unwrap();
        let folder = NonZeroU64::new(30).unwrap();
        let mut prefs = Preferences::default();
        prefs.video.default_folders.insert(main, folder);
        assert_eq!(prefs.video.target(main), None);
        prefs.video.quick_favorite = true;
        let saved = Preferences::decode(prefs.encode(Value::Null).unwrap()).unwrap();
        assert_eq!(saved.video.target(main), Some(folder));
        assert_eq!(saved.video.target(other), None);
    }

    #[test]
    fn legacy_network_keeps_only_the_proxy() {
        let old = json!({"network":{"http2":false, "retry_count":0, "retry_delay_ms":9000, "cache_max_bytes":0,"proxy":"direct"}});
        let prefs = Preferences::decode(old.clone()).unwrap();
        assert_eq!(
            prefs.network.requests(),
            app_core::NetworkPrefs {
                proxy: app_core::network::ProxyMode::Direct,
                ..Default::default()
            }
        );
        assert_eq!(
            prefs.encode(old).unwrap()["network"],
            json!({"proxy":"direct"})
        );
        let invalid = Preferences::decode(json!({"network":{"proxy":"ftp://host"}})).unwrap();
        assert_eq!(invalid.network, Network::default());
    }

    #[test]
    fn preferences_round_trip_without_removing_other_settings() {
        let mut prefs = Preferences {
            sidebars: SidebarWidths {
                navigation: Some(127),
                detail: Some(390),
                fullscreen: Some(422),
            },
            rates: Some(vec![100, 175]),
            rate_percent: 175,
            end_behavior: Some(EndBehavior::RepeatList),
            caption_position: CaptionPosition::Raised,
            caption_scale: 120,
            fullscreen_caption_scale: Some(140),
            caption_style: subtitles::CaptionStyle {
                weight: 700,
                outline: 0,
                opacity: 35,
                side_margin: 8,
                bottom_margin: 2,
            },
            skip_seconds: 15,
            opening: Policy::SkipOnce,
            ending: Policy::ShowOnly,
            quality: VideoQualityPreference::Fixed(VideoQuality::P1080),
            muted: true,
            system_notifications: true,
            wifi_only_download: true,
            watch_later_auto_remove: true,
            auto_check_updates: false,
            update_channel: UpdateChannel::Preview,
            ..Preferences::default()
        };
        prefs.badges.notification_preview = true;
        let document = prefs.encode(json!({"unrelated":{"value":42}})).unwrap();
        assert_eq!(document["unrelated"]["value"], 42);
        assert_eq!(document["version"], VERSION);
        assert_eq!(document["wifi_only_download"], true);
        assert_eq!(document["watch_later_auto_remove"], true);
        assert_eq!(Preferences::decode(document).unwrap(), prefs);
        for card_density in CardDensity::ALL {
            let density = Preferences {
                card_density,
                ..Preferences::default()
            };
            let saved = density.encode(Value::Null).unwrap();
            assert_eq!(Preferences::decode(saved).unwrap(), density);
        }
    }

    #[test]
    fn newer_or_malformed_documents_cannot_be_overwritten() {
        let future = json!({"version":VERSION+1,"muted":true});
        assert!(Preferences::decode(future.clone()).is_err());
        assert!(Preferences::default().encode(future).is_err());
        assert!(Preferences::decode(json!({"version":"invalid"})).is_err());
        assert!(Preferences::default().encode(json!([1, 2])).is_err());
    }

    #[test]
    fn tablet_layout_state_round_trips_and_recovers_from_invalid_values() -> Result<(), RequestError>
    {
        use ui_model::split_sidebar::{SplitSidebar, Tab};

        let mut memory = SidebarMemory::default();
        let multi_tabs = [Tab::Related, Tab::Parts, Tab::Comments, Tab::Danmaku];
        let mut split = SplitSidebar::new(Tab::Parts);
        split.dock(Tab::Comments, 1. / 3., &multi_tabs);
        memory.save(&multi_tabs, split);

        let mut prefs = Preferences {
            muted: true,
            history_mode: HistoryMode::Paused,
            ..Preferences::default()
        };
        let mut layout = prefs.layout();
        layout.sidebars.navigation = Some(SidebarWidths::RAIL_DEFAULT);
        layout.sidebars.detail = Some(380);
        layout.sidebars.fullscreen = Some(420);
        layout
            .playback_layouts
            .set_theater(PlaybackSurface::Video, true);
        layout.theater_sidebar_open = true;
        layout.split_sidebar = memory;
        prefs.apply_layout(layout);

        assert!(prefs.muted);
        assert_eq!(prefs.history_mode, HistoryMode::Paused);
        let encoded = prefs.encode(Value::Null)?;
        let decoded = Preferences::decode(encoded)?;
        assert_eq!(decoded.playback_layouts, layout.playback_layouts);
        assert!(decoded.theater_sidebar_open);
        assert_eq!(decoded.split_sidebar.restore(&multi_tabs), Some(split));
        assert_eq!(decoded.sidebars, layout.sidebars);

        let partial = Preferences::decode(json!({
            "muted": true,
            "playback_layouts": { "video": "invalid", "live": "theater" },
            "theater_sidebar_open": "yes",
            "split_sidebar": {
                "multi": { "top": "parts", "bottom": "parts", "ratio": 42.0 }
            }
        }))?;
        assert!(partial.muted);
        assert_eq!(partial.playback_layouts, PlaybackLayouts::default());
        assert!(!partial.theater_sidebar_open);
        assert_eq!(
            partial.split_sidebar.restore(&multi_tabs),
            Some(SplitSidebar {
                top: Tab::Parts,
                bottom: None,
                ratio: 0.75,
            })
        );
        Ok(())
    }
}
