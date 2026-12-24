pub mod appearance;
pub mod feed;
pub mod keyboard;
pub mod navigation;
pub mod subtitles;
pub use ui_model::grid::{CardDensity, GridKind};

use app_core::{
    RequestError,
    feed::preferences::FeedPrefs,
    segments::{self, Policy},
    streams::{
        AudioQuality, AudioQualityPreference, Codec, LiveQualityPreference, VideoQualityPreference,
    },
};
use media_core::{
    playback::{
        Buffer, DEFAULT_RATES, HoldRate, PlayerOptions, ProgressStyle, SubtitlePolicy, Volume,
        normalize_rates,
    },
    playlist::EndBehavior,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

const VERSION: u64 = 1;
pub const BUFFER_MIB: [u16; 6] = [8, 16, 32, 64, 96, 128];
pub const BUFFER_SECONDS: [u16; 11] = [3, 5, 8, 10, 12, 16, 20, 30, 45, 60, 90];
pub const SKIP_SECONDS: [u16; 4] = [5, 10, 15, 30];
pub const CAPTION_SCALES: [u16; 4] = [80, 100, 120, 140];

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardList {
    Browse,
    Search,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardWidths {
    browse: Option<u16>,
    search: Option<u16>,
}

impl CardWidths {
    pub fn get(self, list: CardList) -> Option<u16> {
        match list {
            CardList::Browse => self.browse,
            CardList::Search => self.search,
        }
    }

    pub fn set(&mut self, list: CardList, value: &str) -> Result<(), &'static str> {
        let value = value.trim();
        let width = if value.is_empty() {
            None
        } else {
            let parsed = value
                .parse::<u16>()
                .ok()
                .filter(|w| CardDensity::WIDTH_RANGE.contains(w));
            Some(parsed.ok_or("请输入 160 到 520 之间的整数。")?)
        };
        match list {
            CardList::Browse => self.browse = width,
            CardList::Search => self.search = width,
        }
        Ok(())
    }

    pub fn custom(self) -> bool {
        self.browse.is_some() || self.search.is_some()
    }

    fn normalize(&mut self) {
        self.browse = self.browse.filter(|w| CardDensity::WIDTH_RANGE.contains(w));
        self.search = self.search.filter(|w| CardDensity::WIDTH_RANGE.contains(w));
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SidebarWidths {
    pub navigation: Option<u16>,
    pub detail: Option<u16>,
    pub fullscreen: Option<u16>,
}

impl SidebarWidths {
    pub const RAIL_MIN: u16 = 104;
    pub const RAIL_DEFAULT: u16 = 110;
    pub const RAIL_MAX: u16 = 144;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridWidth {
    adaptive: bool,
    fill: bool,
    custom: std::num::NonZeroU16,
}

impl Default for GridWidth {
    fn default() -> Self {
        Self {
            adaptive: true,
            fill: false,
            custom: std::num::NonZeroU16::new(1100).unwrap_or(std::num::NonZeroU16::MIN),
        }
    }
}

impl GridWidth {
    pub fn resolve(self, kind: GridKind, maximum: f32) -> Option<f32> {
        if kind != GridKind::Shared && self.adaptive {
            None
        } else if self.fill {
            Some(maximum)
        } else {
            Some(f32::from(self.custom.get()))
        }
    }

    pub fn resized(mut self, kind: GridKind, value: Option<(f32, bool)>) -> Self {
        match value {
            Some((width, fill)) => {
                self.adaptive = false;
                self.fill = fill;
                if !fill && let Some(width) = std::num::NonZeroU16::new(width.round() as u16) {
                    self.custom = width;
                }
            }
            None if kind == GridKind::Shared => {
                self.fill = !self.fill;
                self.adaptive = false;
            }
            None => self.adaptive = !self.adaptive,
        }
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GridWidths {
    pub shared: GridWidth,
    pub posters: GridWidth,
}

impl GridWidths {
    pub fn get(self, kind: GridKind) -> GridWidth {
        if kind == GridKind::Posters {
            self.posters
        } else {
            self.shared
        }
    }

    pub fn set(&mut self, kind: GridKind, width: GridWidth) {
        if kind == GridKind::Posters {
            self.posters = width
        } else {
            self.shared = width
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
    pub dynamics: app_core::dynamics::Filters,
    pub feed: FeedPrefs,
    pub navigation: navigation::Navigation,
    pub shortcuts: keyboard::Bindings,
    pub network: app_core::NetworkPrefs,
    pub appearance: appearance::Appearance,
    pub visuals: appearance::Local,
    pub card_density: CardDensity,
    pub card_widths: CardWidths,
    pub sidebars: SidebarWidths,
    pub grid_widths: GridWidths,
    pub autoplay: bool,
    pub enter_fullscreen: bool,
    pub exit_fullscreen: bool,
    pub progress_style: ProgressStyle,
    pub volume_balance: bool,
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
    pub rates: Vec<u16>,
    pub rate_percent: u16,
    pub hold_rate: HoldRate,
    pub quality: VideoQualityPreference,
    pub audio_quality: AudioQualityPreference,
    pub live_quality: LiveQualityPreference,
    pub preferred_codec: Option<Codec>,
    #[serde(rename = "remember")]
    pub history_mode: HistoryMode,
    pub watch_sync: bool,
    pub skip_seconds: u16,
    pub sponsor: crate::sponsor::Options,
    pub opening: Policy,
    pub ending: Policy,
    pub end_behavior: Option<EndBehavior>,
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
            dynamics: Default::default(),
            feed: FeedPrefs::default(),
            navigation: navigation::Navigation::default(),
            shortcuts: Default::default(),
            network: app_core::NetworkPrefs {
                cache_max_bytes: crate::maintenance::DEFAULT_CACHE_LIMIT,
                ..Default::default()
            },
            appearance: Default::default(),
            visuals: Default::default(),
            card_density: CardDensity::default(),
            card_widths: CardWidths::default(),
            sidebars: SidebarWidths::default(),
            grid_widths: GridWidths::default(),
            autoplay: player.autoplay,
            enter_fullscreen: player.enter_fullscreen,
            exit_fullscreen: player.exit_fullscreen,
            progress_style: player.progress_style,
            volume_balance: Volume::default().balance,
            vod_buffer: Buffer::VOD,
            live_buffer: Buffer::LIVE,
            muted: false,
            system_media: Default::default(),
            danmaku: crate::comments::Comments::default(),
            subtitle_policy: SubtitlePolicy::default(),
            caption_position: CaptionPosition::default(),
            drag_captions: player.subtitles.draggable,
            caption_scale: 100,
            fullscreen_caption_scale: None,
            caption_style: Default::default(),
            rates: player.rates,
            rate_percent: player.video.rate,
            hold_rate: player.hold_rate,
            quality: VideoQualityPreference::Automatic,
            audio_quality: AudioQualityPreference::Fixed(AudioQuality::Kbps192.code()),
            live_quality: LiveQualityPreference::Automatic,
            preferred_codec: None,
            history_mode: HistoryMode::default(),
            watch_sync: false,
            skip_seconds: 10,
            sponsor: Default::default(),
            opening: Policy::Manual,
            ending: Policy::Manual,
            end_behavior: player.end_behavior,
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

    pub fn codecs(&self, supported: &[Codec]) -> Vec<Codec> {
        let mut order = supported.to_vec();
        if let Some(codec) = self.preferred_codec {
            order.sort_by_key(|&candidate| candidate != codec);
        }
        order
    }

    pub fn streams(&self, supported: &[Codec]) -> crate::playback::StreamOptions {
        crate::playback::StreamOptions {
            video: self.quality,
            audio: self.audio_quality,
            codecs: self.codecs(supported),
        }
    }

    pub fn set_rates(&mut self, value: &str) -> Result<(), &'static str> {
        if value.trim().is_empty() {
            self.rates = DEFAULT_RATES.to_vec();
            return Ok(());
        }
        let mut rates = Vec::new();
        for token in value
            .split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | '、'))
            .filter(|v| !v.is_empty())
        {
            let Some(rate) = token
                .trim_end_matches(['x', 'X', '×'])
                .parse::<f64>()
                .ok()
                .filter(|v| (0.25..=4.).contains(v))
            else {
                return Err("请输入 0.25 到 4 之间的倍速");
            };
            rates.push((rate * 100.).round() as u16);
        }
        normalize_rates(&mut rates);
        if rates.len() < 2 {
            return Err("请至少保留一个 1× 以外的倍速");
        }
        self.rates = rates;
        Ok(())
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

    pub fn card_width(&self, list: CardList) -> u16 {
        self.card_widths.get(list).unwrap_or_else(|| {
            let (browse, search) = self.card_density.widths();
            match list {
                CardList::Browse => browse,
                CardList::Search => search,
            }
        })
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
        self.network.retry_count = self
            .network
            .retry_count
            .min(app_core::NetworkPrefs::MAX_RETRY_COUNT);
        self.network.retry_delay_ms = self
            .network
            .retry_delay_ms
            .min(app_core::NetworkPrefs::MAX_RETRY_DELAY_MS);
        self.network.cache_max_bytes = self
            .network
            .cache_max_bytes
            .min(app_core::NetworkPrefs::MAX_CACHE_BYTES);
        self.appearance.normalize(self.visuals);
        self.navigation.normalize();
        self.shortcuts.normalize();
        self.comments.normalize();
        use ui_model::design;
        self.sidebars.navigation = self
            .sidebars
            .navigation
            .filter(|w| (SidebarWidths::RAIL_MIN..=SidebarWidths::RAIL_MAX).contains(w));
        self.sidebars.detail = self.sidebars.detail.filter(|&w| {
            (design::PLAYER_SIDEBAR_MIN..=design::PLAYER_SIDEBAR_MAX).contains(&f32::from(w))
        });
        self.sidebars.fullscreen = self
            .sidebars
            .fullscreen
            .filter(|w| (design::PLAYER_DRAWER_MIN..=design::PLAYER_DRAWER_MAX).contains(w));
        self.feed.filters.min_like_percent = self.feed.filters.min_like_percent.min(100);
        if let AudioQualityPreference::Fixed(code) = self.audio_quality
            && AudioQuality::from_code(code).is_none()
        {
            self.audio_quality = Self::default().audio_quality;
        }
        normalize_rates(&mut self.rates);
        if self.rates.len() < 2 {
            self.rates = DEFAULT_RATES.to_vec();
        }
        if !self.rates.contains(&self.rate_percent) {
            self.rate_percent = Self::default().rate_percent;
        }
        if let HoldRate::Fixed(rate) = self.hold_rate
            && !self.rates.contains(&rate)
            && !matches!(rate, 200 | 400)
        {
            self.hold_rate = Self::default().hold_rate;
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
        self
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
            shortcuts: field(&map, "shortcuts", default.shortcuts),
            network: match map.get("network").and_then(Value::as_object) {
                None => default.network,
                Some(network) => app_core::NetworkPrefs {
                    proxy: field(network, "proxy", default.network.proxy),
                    http2: field(network, "http2", default.network.http2),
                    retry_delay_ms: field(
                        network,
                        "retry_delay_ms",
                        default.network.retry_delay_ms,
                    ),
                    retry_count: field(network, "retry_count", default.network.retry_count),
                    cache_max_bytes: field(
                        network,
                        "cache_max_bytes",
                        default.network.cache_max_bytes,
                    ),
                },
            },
            appearance: field(&map, "appearance", default.appearance),
            visuals: field(&map, "visuals", default.visuals),
            card_density: field(&map, "card_density", default.card_density),
            card_widths: field(&map, "card_widths", default.card_widths),
            sidebars: field(&map, "sidebars", default.sidebars),
            grid_widths: field(&map, "grid_widths", default.grid_widths),
            autoplay: field(&map, "autoplay", default.autoplay),
            enter_fullscreen: field(&map, "enter_fullscreen", default.enter_fullscreen),
            exit_fullscreen: field(&map, "exit_fullscreen", default.exit_fullscreen),
            progress_style: field(&map, "progress_style", default.progress_style),
            volume_balance: field(&map, "volume_balance", default.volume_balance),
            vod_buffer: field(&map, "vod_buffer", default.vod_buffer),
            live_buffer: field(&map, "live_buffer", default.live_buffer),
            muted: field(&map, "muted", default.muted),
            badges: field(&map, "badges", default.badges),
            system_media: field(&map, "system_media", default.system_media),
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
            audio_quality: field(&map, "audio_quality", default.audio_quality),
            live_quality: field(&map, "live_quality", default.live_quality),
            preferred_codec: field(&map, "preferred_codec", default.preferred_codec),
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

    pub fn load() -> Result<Self, RequestError> {
        use app_core::Repositories;
        let mut prefs =
            Self::decode(storage::settings::load::<Value>().map_err(|_| file_error())?)?;
        prefs.search = storage::Repositories
            .history()
            .ok()
            .and_then(|store| crate::search::hints::Options::read(store.as_ref()).ok());
        if prefs.search.is_none() {
            log::warn!("search preferences unavailable");
        }
        Ok(prefs)
    }

    pub(crate) fn save(&self) -> Result<(), RequestError> {
        let existing = storage::settings::load::<Value>().map_err(|_| file_error())?;
        let document = self.encode(existing)?;
        storage::settings::save(&document).map_err(|_| file_error())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::streams::VideoQuality;
    use serde_json::json;

    #[test]
    fn output_defaults_and_invalid_buffer_dimensions_are_isolated() {
        let defaults = Preferences::default();
        assert_eq!(defaults.volume_balance, Volume::default().balance);
        assert_eq!(defaults.vod_buffer, Buffer::VOD);
        assert_eq!(defaults.live_buffer, Buffer::LIVE);
        let stored = Preferences::decode(json!({
            "volume_balance": false,
            "vod_buffer": {"mib": 512, "seconds": 30},
            "live_buffer": {"mib": 16, "seconds": 0}
        }))
        .unwrap();
        assert!(!stored.volume_balance);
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
    fn density_round_trips_and_a_bad_preset_only_resets_the_grid() {
        for card_density in CardDensity::ALL {
            let prefs = Preferences {
                card_density,
                ..Preferences::default()
            };
            let saved = prefs.encode(Value::Null).unwrap();
            assert_eq!(Preferences::decode(saved).unwrap(), prefs);
        }
        let prefs = Preferences::decode(json!({"card_density":"unknown","muted":true})).unwrap();
        assert_eq!(prefs.card_density, CardDensity::Standard);
        assert!(prefs.muted);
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
    fn rate_editor_rejects_unsupported_input_and_keeps_normal_speed() {
        let mut prefs = Preferences::default();
        for text in ["4.01", "0.24", "NaN", "1.0", "1.5,broken"] {
            assert!(prefs.set_rates(text).is_err());
            assert_eq!(prefs.rates, DEFAULT_RATES);
        }
        prefs.set_rates("4×， 1.35、0.25,1.35x").unwrap();
        prefs.rate_percent = 135;
        prefs.hold_rate = HoldRate::Fixed(400);
        let mut saved = Preferences::decode(prefs.encode(Value::Null).unwrap()).unwrap();
        assert_eq!(saved.rates, [25, 100, 135, 400]);
        assert_eq!(saved.rate_percent, 135);
        saved.set_rates("").unwrap();
        let reset = saved.normalized();
        assert_eq!(reset.rates, DEFAULT_RATES);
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
        assert_eq!(options.normalized().held_rate(100), 200);
    }
    #[test]
    fn older_partial_settings_keep_valid_values_and_default_invalid_fields() {
        let prefs = Preferences::decode(json!({"muted":true,"remember":false,"rate_percent":65535,
            "quality":{"fixed":"Unknown"},"skip_seconds":0,"continuous":"yes",
            "opening":null,"ending":"new-policy","caption_position":"unknown","caption_scale":999}))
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
        let continuous = Preferences::decode(json!({"continuous": true})).unwrap();
        assert_eq!(continuous.end_behavior, Some(EndBehavior::Advance));
        let reset = Preferences::default()
            .encode(json!({"continuous": true}))
            .unwrap();
        assert_eq!(Preferences::decode(reset).unwrap().end_behavior, None);
        assert_eq!(prefs.caption_position, CaptionPosition::Bottom);
        assert_eq!(prefs.caption_scale, 100);
        assert_eq!(
            Preferences::decode(Value::Null).unwrap(),
            Preferences::default()
        );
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
    fn network_decode_keeps_the_mobile_limit_and_valid_overrides() {
        let legacy = Preferences::decode(json!({"network":{"http2":false, "retry_count":99, "retry_delay_ms":9000,"proxy":"ftp://host"}})).unwrap();
        assert_eq!(legacy.network.cache_max_bytes, 64 << 20);
        assert_eq!(
            legacy.network.retry_count,
            app_core::NetworkPrefs::MAX_RETRY_COUNT
        );
        assert_eq!(
            legacy.network.retry_delay_ms,
            app_core::NetworkPrefs::MAX_RETRY_DELAY_MS
        );
        assert_eq!(legacy.network.proxy, app_core::network::ProxyMode::System);
        assert!(!legacy.network.http2);
        assert_eq!(
            Preferences::decode(legacy.encode(Value::Null).unwrap()).unwrap(),
            legacy
        );
    }

    #[test]
    fn preferences_round_trip_without_removing_other_settings() {
        let prefs = Preferences {
            sidebars: SidebarWidths {
                navigation: Some(127),
                detail: Some(390),
                fullscreen: Some(422),
            },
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
            skip_seconds: 30,
            opening: Policy::SkipOnce,
            ending: Policy::ShowOnly,
            quality: VideoQualityPreference::Fixed(VideoQuality::P1080),
            muted: true,
            ..Preferences::default()
        };
        let document = prefs.encode(json!({"unrelated":{"value":42}})).unwrap();
        assert_eq!(document["unrelated"]["value"], 42);
        assert_eq!(document["version"], VERSION);
        assert_eq!(Preferences::decode(document).unwrap(), prefs);
    }

    #[test]
    fn newer_or_malformed_documents_cannot_be_overwritten() {
        let future = json!({"version":VERSION+1,"muted":true});
        assert!(Preferences::decode(future.clone()).is_err());
        assert!(Preferences::default().encode(future).is_err());
        assert!(Preferences::decode(json!({"version":"invalid"})).is_err());
        assert!(Preferences::default().encode(json!([1, 2])).is_err());
    }
}
