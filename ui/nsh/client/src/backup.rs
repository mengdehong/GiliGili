use crate::{Client, Preferences};
use app_core::{RequestError, backup::WebDavPrefs};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use app_core::backup::MAX_MOBILE_SETTINGS_BYTES as MAX_BYTES;

const PORTABLE: &[&str] = &[
    "appearance",
    "navigation",
    "card_density",
    "card_widths",
    "sidebars",
    "grid_widths",
    "playback_layouts",
    "theater_sidebar_open",
    "theater_sidebar_tab",
    "split_sidebar",
    "feed",
    "comments",
    "dynamics",
    "danmaku",
    "network",
    "sponsor",
    "autoplay",
    "enter_fullscreen",
    "exit_fullscreen",
    "progress_style",
    "volume_balance",
    "volume_level",
    "vod_buffer",
    "live_buffer",
    "muted",
    "subtitle_policy",
    "caption_position",
    "drag_captions",
    "caption_scale",
    "fullscreen_caption_scale",
    "caption_style",
    "rates",
    "rate_percent",
    "hold_rate",
    "quality",
    "cellular_quality",
    "audio_quality",
    "live_quality",
    "preferred_codec",
    "hardware_decode",
    "super_resolution",
    "skip_seconds",
    "opening",
    "ending",
    "end_behavior",
    "watch_later_auto_remove",
    "wifi_only_download",
];

#[derive(Serialize, Deserialize)]
enum Format {
    #[serde(rename = "giligili-mobile-settings-v1")]
    Mobile,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    format: Format,
    settings: Map<String, Value>,
}

fn invalid() -> RequestError {
    RequestError::Unavailable("请选择兼容的 GiliGili 移动端设置备份。".into())
}

fn object(settings: &Preferences) -> Result<Map<String, Value>, RequestError> {
    match serde_json::to_value(settings).map_err(|_| invalid())? {
        Value::Object(map) => Ok(map),
        _ => Err(invalid()),
    }
}

fn filter(map: &mut Map<String, Value>) {
    map.retain(|k, _| PORTABLE.contains(&k.as_str()));
    if let Some(Value::Object(comments)) = map.get_mut("comments") {
        comments.remove("record_sent");
    }
    if let Some(Value::Object(danmaku)) = map.get_mut("danmaku") {
        danmaku.remove("sync_rules");
    }
}

pub fn export(settings: &Preferences) -> Result<String, RequestError> {
    let mut map = object(settings)?;
    filter(&mut map);
    let text = serde_json::to_string_pretty(&Document {
        format: Format::Mobile,
        settings: map,
    })
    .map_err(|_| invalid())?;
    if text.len() > MAX_BYTES {
        return Err(RequestError::Unavailable(
            "设置超过 1 MiB，无法导出。".into(),
        ));
    }
    Ok(text)
}

pub fn restore(bytes: &[u8], current: &Preferences) -> Result<Preferences, RequestError> {
    if bytes.len() > MAX_BYTES {
        return Err(invalid());
    }
    let mut doc: Document = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    filter(&mut doc.settings);
    if !doc.settings.contains_key("navigation") || !doc.settings.contains_key("quality") {
        return Err(invalid());
    }
    let mut map = object(current)?;
    map.extend(doc.settings);
    let mut result: Preferences =
        serde_json::from_value(Value::Object(map)).map_err(|_| invalid())?;
    let filters = &result.feed.filters;
    let limit = crate::preferences::feed::MAX_INPUT as usize;
    for words in [
        &filters.titles,
        &filters.owners,
        &filters.categories,
        &result.comments.keywords,
        &result.dynamics.keywords,
    ] {
        if words.len() > limit
            || words.join(",").chars().count() > limit
            || words.iter().any(|w| w.trim().is_empty())
        {
            return Err(invalid());
        }
    }
    for pattern in [&filters.title_pattern, &filters.owner_pattern] {
        if pattern
            .as_ref()
            .is_some_and(|r| r.as_str().chars().count() > limit)
        {
            return Err(invalid());
        }
    }
    result.search = current.search;
    result.history_mode = current.history_mode;
    result.danmaku.set_sync_rules(current.danmaku.sync_rules());
    result.comments.record_sent = current.comments.record_sent;
    Ok(result.normalized())
}

pub fn reset(current: &Preferences) -> Preferences {
    let mut danmaku = crate::comments::Comments::default();
    danmaku.set_sync_rules(current.danmaku.sync_rules());
    Preferences {
        danmaku,
        search: current.search,
        history_mode: current.history_mode,
        watch_sync: current.watch_sync,
        system_media: current.system_media,
        badges: current.badges,
        video: current.video.clone(),
        comments: app_core::comments::Preferences {
            record_sent: current.comments.record_sent,
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn server(address: &str, username: &str, password: &str) -> Result<WebDavPrefs, &'static str> {
    let url = url::Url::parse(address.trim()).map_err(|_| WebDavPrefs::INVALID_ADDRESS)?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("请在独立的用户名和密码栏中填写凭据。");
    }
    if username.contains(':')
        || username
            .chars()
            .chain(password.chars())
            .any(char::is_control)
    {
        return Err("请检查 WebDAV 用户名或密码。");
    }
    let prefs = WebDavPrefs {
        address: address.trim().to_owned(),
        username: username.trim().to_owned(),
        password: password.to_owned(),
        ..Default::default()
    };
    prefs
        .directory_url()
        .map_err(|_| WebDavPrefs::INVALID_ADDRESS)?;
    Ok(prefs)
}

#[derive(Clone, Copy)]
pub enum Operation {
    Check,
    Upload,
    Download,
}

impl Client {
    pub async fn webdav(
        &self,
        operation: Operation,
        server: WebDavPrefs,
        settings: Preferences,
    ) -> Result<Option<Preferences>, RequestError> {
        self.read(app_core::network::Priority::Background, move |app| {
            let api = app.settings_transfer();
            let failed = RequestError::Retryable;
            match operation {
                Operation::Check => api.check(&server).map_err(failed)?,
                Operation::Upload => api
                    .upload(&server, export(&settings)?.as_bytes())
                    .map_err(failed)?,
                Operation::Download => {
                    let bytes = api.download(&server).map_err(failed)?;
                    return restore(&bytes, &settings).map(Some);
                }
            }
            Ok(None)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::HistoryMode;

    fn private() -> Preferences {
        let mut p = Preferences {
            history_mode: HistoryMode::Paused,
            watch_sync: true,
            search: Some(crate::search::hints::Options {
                recording: false,
                suggestions: false,
                hot: true,
                discovery: false,
                default_word: true,
            }),
            ..Default::default()
        };
        p.comments.record_sent = false;
        p.interactions.check_visibility = true;
        p.danmaku.set_sync_rules(true);
        p.video
            .default_folders
            .insert(123.try_into().unwrap(), 456.try_into().unwrap());
        p.network.proxy = app_core::network::ProxyMode::Direct;
        p.sponsor.set_enabled(true);
        p.sponsor.set_minimum("4").unwrap();
        p.system_media.hide_metadata = true;
        p
    }

    #[test]
    fn backup_carries_filters_and_playback_without_private_or_connection_state() {
        let mut source = private();
        source.dynamics.keywords.push("review".into());
        source.skip_seconds = 15;
        source.enter_fullscreen = true;
        source.exit_fullscreen = false;
        source.progress_style = media_core::playback::ProgressStyle::Thin;
        source.volume_balance = false;
        source.volume_level = 65;
        source.audio_delay_ms = -200;
        source.vod_buffer.seconds = 30;
        source.live_buffer.mib = 16;
        source.playback_layouts.video = crate::preferences::PlaybackLayout::Theater;
        source.theater_sidebar_open = true;
        source.theater_sidebar_tab = crate::preferences::PlayerSidebarTab::Comments;
        source.watch_later_auto_remove = true;
        source.wifi_only_download = true;
        source.cellular_quality =
            app_core::streams::VideoQualityPreference::Fixed(app_core::streams::VideoQuality::P720);
        source.hardware_decode = media_core::playback::HardwareDecode::Off;
        source.super_resolution = crate::preferences::SuperResolutionMode::Quality;
        let tabs = [
            ui_model::split_sidebar::Tab::Related,
            ui_model::split_sidebar::Tab::Comments,
        ];
        let mut split = ui_model::split_sidebar::SplitSidebar::new(tabs[0]);
        split.dock(tabs[1], 0.6, &tabs);
        source.split_sidebar.save(&tabs, split);
        let text = export(&source).unwrap();
        let doc: Document = serde_json::from_str(&text).unwrap();
        for key in [
            "record_sent",
            "interactions",
            "default_folders",
            "cache_max_bytes",
            "http2",
            "retry_count",
            "retry_delay_ms",
            "sync_rules",
            "watch_sync",
            "remember",
            "search",
            "shortcuts",
            "audio_delay_ms",
        ] {
            assert!(!doc.settings.contains_key(key), "{key}");
            assert!(doc.settings["comments"].get(key).is_none());
            assert!(doc.settings["danmaku"].get(key).is_none());
            assert!(doc.settings["network"].get(key).is_none());
        }
        let current = Preferences::default();
        let copy = restore(text.as_bytes(), &current).unwrap();
        assert_eq!(copy.skip_seconds, 15);
        assert!(copy.enter_fullscreen && !copy.exit_fullscreen);
        assert_eq!(copy.progress_style, source.progress_style);
        assert!(!copy.volume_balance);
        assert_eq!(copy.volume_level, 65);
        assert_eq!(reset(&source).volume_level, 100);
        assert_eq!(copy.audio_delay_ms, 0);
        assert_eq!(reset(&source).audio_delay_ms, 0);
        assert_eq!(copy.vod_buffer, source.vod_buffer);
        assert_eq!(copy.live_buffer, source.live_buffer);
        assert_eq!(copy.playback_layouts, source.playback_layouts);
        assert_eq!(copy.theater_sidebar_open, source.theater_sidebar_open);
        assert_eq!(copy.theater_sidebar_tab, source.theater_sidebar_tab);
        assert!(copy.watch_later_auto_remove);
        assert!(!reset(&copy).watch_later_auto_remove);
        assert!(copy.wifi_only_download);
        assert_eq!(
            copy.cellular_quality,
            app_core::streams::VideoQualityPreference::Fixed(app_core::streams::VideoQuality::P720)
        );
        assert!(!reset(&copy).wifi_only_download);
        assert_eq!(
            reset(&copy).cellular_quality,
            app_core::streams::VideoQualityPreference::Automatic
        );
        assert_eq!(
            copy.hardware_decode,
            media_core::playback::HardwareDecode::Off
        );
        assert_eq!(
            copy.super_resolution,
            crate::preferences::SuperResolutionMode::Quality
        );
        assert_eq!(
            reset(&copy).hardware_decode,
            media_core::playback::HardwareDecode::Auto
        );
        assert_eq!(
            reset(&copy).super_resolution,
            crate::preferences::SuperResolutionMode::Off
        );
        assert_eq!(copy.split_sidebar, source.split_sidebar);
        assert_eq!(copy.dynamics, source.dynamics);
        assert_eq!(copy.video, current.video);
        assert_eq!(copy.network, source.network);
        assert_eq!(copy.sponsor, source.sponsor);
        assert_eq!(copy.search, None);
        assert!(!copy.watch_sync);
    }

    #[test]
    fn imports_and_defaults_preserve_session_privacy_and_account_associations() {
        let current = private();
        let mut doc: Value =
            serde_json::from_str(&export(&Preferences::default()).unwrap()).unwrap();
        doc["settings"]["network"] = serde_json::json!({
            "proxy":"direct", "http2":false, "retry_count":7, "retry_delay_ms":1, "cache_max_bytes":0
        });
        doc["settings"]["comments"]["record_sent"] = true.into();
        doc["settings"]["remember"] = true.into();
        doc["settings"]["watch_sync"] = false.into();
        doc["settings"]["system_media"] = serde_json::json!({"hide_metadata": false});
        doc["settings"]["video"] = serde_json::json!({});
        doc["settings"]["shortcuts"] = serde_json::json!({"mute": "shift-x", "search": null});
        let next = restore(doc.to_string().as_bytes(), &current).unwrap();
        assert_eq!(next.network, current.network);
        for p in [next, reset(&current)] {
            assert_eq!(p.search, current.search);
            assert_eq!(p.video, current.video);
            assert_eq!(p.history_mode, HistoryMode::Paused);
            assert!(p.watch_sync);
            assert!(p.system_media.hide_metadata);
            assert!(p.danmaku.sync_rules());
            assert!(!p.comments.record_sent);
        }
    }

    #[test]
    fn foreign_invalid_and_oversized_documents_are_rejected() {
        let p = Preferences::default();
        let text = export(&p).unwrap();
        for bytes in [
            b"{}".to_vec(),
            text.replace("-v1", "-v2").into_bytes(),
            vec![b' '; MAX_BYTES + 1],
        ] {
            assert!(restore(&bytes, &p).is_err());
        }
        let mut doc: Value = serde_json::from_str(&text).unwrap();
        doc["settings"]["comments"]["keywords"] = serde_json::json!(["a".repeat(241)]);
        assert!(restore(doc.to_string().as_bytes(), &p).is_err());
        let mut doc: Value = serde_json::from_str(&text).unwrap();
        doc["settings"]["feed"]["filters"]["owners"] = serde_json::json!(["a".repeat(241)]);
        assert!(restore(doc.to_string().as_bytes(), &p).is_err());
        let mut doc: Value = serde_json::from_str(&text).unwrap();
        doc["settings"]["feed"]["filters"]["owner_pattern"] = serde_json::json!("a".repeat(241));
        assert!(restore(doc.to_string().as_bytes(), &p).is_err());
        doc["settings"]["comments"] = false.into();
        assert!(restore(doc.to_string().as_bytes(), &p).is_err());
    }

    #[test]
    fn webdav_accepts_directories_and_separate_credentials_only() {
        assert!(server("https://example.org/dav", "u", "p").is_ok());
        for url in [
            "file:///tmp",
            "https://u:p@example.org/",
            "https://example.org/?key=x",
        ] {
            assert!(server(url, "", "").is_err());
        }
        assert!(server("https://example.org", "bad:name", "").is_err());
    }
}
