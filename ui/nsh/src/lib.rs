mod cloud;
mod features;
pub mod host;
pub mod kit;
mod layouts;
pub mod policy;
mod sidebar;
pub mod stage;
pub mod theme;
mod updates;

use features::{library, sleep_timer};
use kit::{picker, status::Notice, style};
pub use stage::{MediaStage, VIDEO_COMPONENT};
pub use theme::tokens;

use std::{
    any::Any,
    future::Future,
    pin::Pin,
    sync::{Arc, RwLock},
};

use app_core::{RequestError, network::Priority, streams::Codec};
#[cfg(target_arch = "wasm32")]
pub(crate) use media_core::time::{Instant as MediaInstant, now as media_now};
use nsh_client::{Client, preferences::navigation::Primary};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use nsh_core::time::{Instant as MediaInstant, now as media_now};
use nsh_core::{
    platform::{Lifecycle, Os},
    prelude::*,
};
use serde::Deserialize;
use serde_json::{Value, json};

use policy::UiFamily;
use style::*;

// The host lists playable formats in its preferred order. A missing or
// unrecognised capability response retains the startup AVC fallback.
fn codec_order(available: &[Value]) -> Vec<Codec> {
    let mut ordered = Vec::new();
    for mime in available {
        let codec = match mime.as_str() {
            Some("video/avc") => Codec::Avc,
            Some("video/hevc") => Codec::Hevc,
            Some("video/av01") => Codec::Av1,
            _ => continue,
        };
        if !ordered.contains(&codec) {
            ordered.push(codec);
        }
    }
    if ordered.is_empty() {
        ordered.push(Codec::Avc);
    }
    ordered
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    pub secure_storage: bool,
    pub offline: bool,
    pub background_download: bool,
    pub download_notification_permission: bool,
    pub online_audio: bool,
    pub background_audio: bool,
    pub system_media: bool,
    pub audio_disconnect: bool,
    pub playback_tuning: bool,
    pub caption_drag: bool,
    pub flv: bool,
    pub system_menu: bool,
    pub pip: bool,
    pub incoming: bool,
    pub foreground_links: bool,
    pub clipboard: bool,
    pub qr_scan: bool,
    pub voice_search: bool,
    pub screenshot: bool,
    pub app_update: bool,
    pub auto_update_check: bool,
    pub update_check: bool,
    pub fullscreen_input: bool,
    pub cast: bool,
    pub network_proxy: bool,
    pub media_export: bool,
    pub embedded_webview: bool,
    pub error_log: bool,
    pub clear_app_data: bool,
    pub local_backup: bool,
    pub card_overflow_button: bool,
    pub pause_on_link_open: bool,
    pub live_card_preview: bool,
    pub command_modifier: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebFormFactor {
    Auto,
    Phone,
    Tablet,
}

fn build_web_platform(
    form_factor: WebFormFactor,
    secure_storage: bool,
    local_backup: bool,
) -> Value {
    let mut obj = json!({
        "tv": false,
        "secure_storage": secure_storage,
        "offline": false,
        "background_download": false,
        "download_notification_permission": false,
        "online_audio": true,
        "background_audio": false,
        "system_media": false,
        "audio_disconnect": false,
        "playback_tuning": false,
        "caption_drag": true,
        "flv": false,
        "system_menu": false,
        "pip": false,
        "multi_window": false,
        "can_rotate": false,
        "incoming": false,
        "foreground_links": false,
        "clipboard": true,
        "qr_scan": false,
        "voice_search": false,
        "screenshot": false,
        "app_update": false,
        "auto_update_check": false,
        "update_check": false,
        "fullscreen_input": false,
        "cast": false,
        "network_proxy": false,
        "media_export": false,
        "embedded_webview": false,
        "error_log": false,
        "clear_app_data": false,
        "local_backup": local_backup,
        "card_overflow_button": true,
        "pause_on_link_open": true,
        "live_card_preview": false,
    });
    if let Some(map) = obj.as_object_mut() {
        match form_factor {
            WebFormFactor::Phone => {
                map.insert("device_kind".into(), json!("phone"));
                map.insert("smallest_width_dp".into(), json!(390.0));
                map.insert("responsive_window".into(), json!(false));
            }
            WebFormFactor::Tablet => {
                map.insert("device_kind".into(), json!("tablet"));
                map.insert("smallest_width_dp".into(), json!(800.0));
                map.insert("responsive_window".into(), json!(false));
            }
            WebFormFactor::Auto => {
                map.insert("device_kind".into(), json!("handheld"));
                map.insert("responsive_window".into(), json!(true));
            }
        }
    }
    obj
}

pub fn web_client_platform(form_factor: WebFormFactor, secure_storage: bool) -> Value {
    build_web_platform(form_factor, secure_storage, true)
}

pub fn web_demo_platform(form_factor: WebFormFactor) -> Value {
    build_web_platform(form_factor, true, false)
}

#[derive(Clone, Deserialize)]
struct Platform {
    tv: bool,
    #[serde(default)]
    secure_storage: bool,
    #[serde(default)]
    device_kind: Option<String>,
    #[serde(default)]
    smallest_width_dp: Option<f32>,
    #[serde(default)]
    responsive_window: bool,
    #[serde(default)]
    report_home: bool,
    #[cfg(feature = "screenshots")]
    screenshot_route: Option<String>,
    #[cfg(feature = "screenshots")]
    screenshot_signed_in: Option<bool>,
    #[serde(default)]
    offline: bool,
    #[serde(default)]
    background_download: bool,
    #[serde(default)]
    download_notification_permission: Option<bool>,
    #[serde(default)]
    online_audio: bool,
    #[serde(default)]
    background_audio: bool,
    #[serde(default)]
    system_media: bool,
    #[serde(default)]
    audio_disconnect: bool,
    #[serde(default)]
    playback_tuning: bool,
    #[serde(default)]
    caption_drag: bool,
    #[serde(default)]
    flv: bool,
    #[serde(default)]
    system_menu: bool,
    #[serde(default)]
    pip: bool,
    #[serde(default)]
    multi_window: bool,
    #[serde(default)]
    can_rotate: Option<bool>,
    #[serde(default)]
    incoming: bool,
    #[serde(default)]
    foreground_links: bool,
    #[serde(default)]
    clipboard: bool,
    #[serde(default)]
    qr_scan: bool,
    #[serde(default)]
    voice_search: bool,
    #[serde(default)]
    screenshot: bool,
    #[serde(default)]
    app_update: bool,
    #[serde(default)]
    auto_update_check: bool,
    #[serde(default)]
    update_check: Option<bool>,
    #[serde(default)]
    fullscreen_input: bool,
    #[serde(default)]
    offline_replay: bool,
    #[serde(default)]
    cast: Option<bool>,
    #[serde(default)]
    network_proxy: Option<bool>,
    #[serde(default)]
    media_export: Option<bool>,
    #[serde(default)]
    embedded_webview: Option<bool>,
    #[serde(default)]
    error_log: Option<bool>,
    #[serde(default)]
    clear_app_data: Option<bool>,
    #[serde(default)]
    local_backup: Option<bool>,
    #[serde(default)]
    card_overflow_button: Option<bool>,
    #[serde(default)]
    pause_on_link_open: Option<bool>,
    #[serde(default)]
    live_card_preview: Option<bool>,
    #[serde(default)]
    command_modifier: Option<bool>,
}

impl Platform {
    fn device(&self) -> policy::DeviceKind {
        policy::DeviceKind::from_platform(
            self.device_kind.as_deref(),
            self.tv,
            self.fullscreen_input,
            try_os() == Some(Os::Ios),
        )
    }

    fn capabilities(&self, client: &Client) -> Capabilities {
        let os = try_os();
        let is_android = os == Some(Os::Android);
        let is_ios = os == Some(Os::Ios);
        let is_web = os == Some(Os::Web);
        let tv = self.device().is_tv();
        let offline = self.offline && !tv;
        let update_check = self.update_check.unwrap_or(true);
        Capabilities {
            secure_storage: self.secure_storage,
            offline,
            background_download: self.background_download && offline,
            download_notification_permission: self
                .download_notification_permission
                .unwrap_or(is_android),
            online_audio: self.online_audio && !tv,
            background_audio: self.background_audio && !tv,
            system_media: self.system_media,
            audio_disconnect: self.audio_disconnect,
            playback_tuning: self.playback_tuning,
            caption_drag: self.caption_drag,
            flv: self.flv,
            system_menu: self.system_menu,
            pip: self.pip,
            incoming: self.incoming,
            foreground_links: self.foreground_links,
            clipboard: self.clipboard,
            qr_scan: self.qr_scan && !tv,
            voice_search: self.voice_search && tv,
            screenshot: self.screenshot && !tv,
            app_update: self.app_update && update_check,
            auto_update_check: self.auto_update_check && update_check,
            update_check,
            fullscreen_input: self.fullscreen_input,
            cast: self.cast.unwrap_or(!tv),
            network_proxy: self.network_proxy.unwrap_or(!tv),
            media_export: self.media_export.unwrap_or(!tv) && client.has_media_exporter(),
            embedded_webview: self.embedded_webview.unwrap_or(!tv && !is_web),
            error_log: self.error_log.unwrap_or(!tv),
            clear_app_data: self.clear_app_data.unwrap_or(!tv),
            local_backup: self.local_backup.unwrap_or(!tv),
            card_overflow_button: self.card_overflow_button.unwrap_or(!tv && !is_android),
            pause_on_link_open: self.pause_on_link_open.unwrap_or(!is_android),
            live_card_preview: self.live_card_preview.unwrap_or(is_android && !tv),
            command_modifier: self.command_modifier.unwrap_or(is_ios),
        }
    }
}

fn resolve_incoming_glass_fill() -> u32 {
    match try_os() {
        Some(Os::Ios) if os_version().0 >= 26 => 0x060e1b24,
        Some(Os::Android) if os_version().0 >= 33 => 0x060e1b45,
        _ => 0x091324ad,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OrientationMode {
    Unlocked,
    Locked,
}

impl OrientationMode {
    pub(crate) const fn is_locked(self) -> bool {
        matches!(self, Self::Locked)
    }
}

#[derive(Clone, Copy)]
struct Shell {
    client: Stored<Client>,
    initial_page: Stored<Option<&'static str>>,
    #[cfg(feature = "screenshots")]
    screenshot_route: Stored<Option<String>>,
    caps: Capabilities,
    command_modifier_override: Option<bool>,
    owner: Owner,
    can_rotate: Signal<bool>,
    orientation: Signal<OrientationMode>,
    orientation_epoch: Stored<u64>,
    manual_rotate: Stored<bool>,
    search_cache: Stored<features::search::Cache>,
    watched_epoch: Signal<u64>,
    in_pip: Signal<bool>,
    tv: bool,
    family: UiFamily,
    ui_ctx: Memo<policy::UiContext>,
    sidebars: sidebar::Sidebars,
    keys: Signal<bool>,
    codecs: Stored<Vec<Codec>>,
    cdn_sample: Stored<Option<app_core::streams::CdnSample>>,
    session: Stored<i64>,
    sleep: sleep_timer::Clock,
    identity_epoch: Signal<u64>,
    cloud: cloud::Cloud,
    updates: updates::Updates,
    creator_change: Signal<Option<library::CreatorChange>>,
    platform_blocks: Stored<std::collections::HashSet<std::num::NonZeroU64>>,
    block_load: Task,
    preferences: Signal<nsh_client::preferences::Preferences>,
    web: features::web::WebOverlay,
}

fn spawn_in(owner: Owner, job: impl Future<Output = ()> + 'static) {
    owner.run(|| spawn(job));
}

#[derive(Clone, Copy)]
struct Task {
    owner: Owner,
    current: Stored<Option<Spawned<()>>>,
}

impl Task {
    fn new() -> Self {
        Self {
            owner: Owner::current(),
            current: stored(None),
        }
    }

    fn cancel(self) {
        if let Some(old) = self.current.replace(None) {
            old.cancel();
        }
    }

    fn start(self, job: impl Future<Output = ()> + 'static) {
        self.cancel();
        self.start_inner(Box::pin(job));
    }

    fn start_inner(self, job: Pin<Box<dyn Future<Output = ()>>>) {
        let running = self.owner.run(|| spawn(job));
        self.current.replace(Some(running));
    }
}

impl From<Shell> for kit::InputContext {
    fn from(shell: Shell) -> Self {
        Self {
            ui_ctx: shell.ui_ctx,
            keys: shell.keys,
            fullscreen_input: shell.caps.fullscreen_input,
        }
    }
}

type LoadResult = Result<Box<dyn Any + Send>, RequestError>;
type Load = Box<dyn FnOnce(&app_core::Application) -> LoadResult + Send>;

impl Shell {
    fn supports_clipboard_links(self) -> bool {
        self.caps.incoming && self.caps.clipboard && self.caps.foreground_links && !self.tv
    }

    fn policy(self) -> policy::UiContext {
        self.ui_ctx.get()
    }

    fn policy_untracked(self) -> policy::UiContext {
        self.ui_ctx.get_untracked()
    }

    fn supports_keyboard_navigation(self) -> bool {
        self.family != UiFamily::Phone
    }

    fn supports_shortcuts(self) -> bool {
        self.family != UiFamily::Phone && !self.tv
    }

    pub(crate) fn incoming_glass_fill(self) -> u32 {
        resolve_incoming_glass_fill()
    }

    pub(crate) fn command_modifier(self) -> bool {
        self.command_modifier_override
            .unwrap_or_else(|| try_os() == Some(Os::Ios))
    }

    pub(crate) fn open_web(self, req: features::web::WebRequest) {
        self.web.open(self, req);
    }

    pub(crate) fn open_external_url(
        self,
        url: impl Into<String>,
        on_error: Option<features::web::ErrorHook>,
    ) {
        self.web.open_external(url.into(), on_error);
    }

    fn supports_playback_wheel(self) -> bool {
        self.family != UiFamily::Phone
    }

    fn on_key(self, handler: impl Fn(&str) + 'static) {
        if !self.supports_keyboard_navigation() {
            return;
        }
        host::on_event(host::KEY, move |event| {
            if self.web.visible_untracked() {
                return;
            }
            if let Some(key) = event.as_str() {
                handler(key);
            }
        });
    }

    fn on_shortcut(self, handler: impl Fn(&str) + 'static) {
        if !self.supports_shortcuts() {
            return;
        }
        host::on_event(host::SHORTCUT, move |event| {
            if self.web.visible_untracked() {
                return;
            }
            if let Some(key) = event.as_str() {
                handler(key);
            }
        });
    }
    fn note_key_input(self) {
        if self.supports_keyboard_navigation() {
            self.keys.set(true);
        }
    }

    /// Update input mode for a raw host key event, ignoring system Back, Escape,
    /// and media-only keys so Touch devices never flash focus rings on dismiss.
    fn note_key_event(self, key: &str) {
        if self.supports_keyboard_navigation() && key_activates_focus_mode(key) {
            self.keys.set(true);
        }
    }

    fn note_touch_input(self) {
        kit::InputContext::from(self).note_touch();
    }

    // The host exports this string to system media controls. Never reuse
    // the in-app label for a session without local recording.
    fn media_options(
        self,
        source: &mut Value,
        records_progress: bool,
        title: impl FnOnce() -> String,
    ) -> bool {
        let (publish, media, step) = self.preferences.with_untracked(|p| {
            (
                p.publish_media_title(records_progress),
                p.system_media,
                p.skip_seconds,
            )
        });
        source["title"] = Value::String(if publish { title() } else { "GiliGili".into() });
        source["systemMedia"] = media.enabled.into();
        source["pauseOnDisconnect"] =
            (self.family == UiFamily::Phone || media.pause_on_disconnect).into();
        source["skipSeconds"] = step.into();
        publish
    }

    fn can_balance_volume(self) -> bool {
        playback_tuning_caps(self.caps.playback_tuning, self.tv).0
    }

    fn can_tune_buffers(self) -> bool {
        playback_tuning_caps(self.caps.playback_tuning, self.tv).1
    }

    fn vod_tuning_options(self, source: &mut Value, media: &nsh_client::playback::Source) {
        self.preferences.with_untracked(|p| {
            apply_vod_tuning(
                source,
                self.can_balance_volume(),
                self.can_tune_buffers(),
                media,
                p,
            );
        });
    }

    fn live_tuning_options(self, source: &mut Value) {
        self.preferences.with_untracked(|p| {
            apply_live_tuning(source, self.can_tune_buffers(), p);
        });
    }

    fn supports(self, item: Primary) -> bool {
        match item {
            Primary::Search | Primary::Downloads | Primary::History => false,
            Primary::Notifications => !self.tv,
            Primary::Account => self.caps.secure_storage,
            _ => true,
        }
    }

    fn supports_phone(self, item: Primary) -> bool {
        match item {
            Primary::Downloads => self.caps.offline,
            Primary::WatchLater | Primary::Favorites => self.caps.secure_storage,
            _ => true,
        }
    }

    fn picture_in_picture(self, denied: impl FnOnce() + 'static) {
        if !self.caps.pip || self.in_pip.get_untracked() {
            return;
        }
        spawn(async move {
            if !matches!(
                host::call(host::PIP, Value::Bool(true)).await,
                Ok(Value::Bool(true))
            ) {
                denied();
            }
        });
    }

    fn orientation_locked(self) -> bool {
        self.orientation.get().is_locked()
    }

    fn orientation_locked_untracked(self) -> bool {
        self.orientation.get_untracked().is_locked()
    }

    fn bump_orientation_epoch(self) -> u64 {
        self.orientation_epoch.with(|epoch| {
            *epoch += 1;
            *epoch
        })
    }

    fn rotate_screen(self, denied: impl FnOnce() + 'static) {
        if !self.can_rotate.get_untracked()
            || self.in_pip.get_untracked()
            || self.policy_untracked().multi_window
        {
            return;
        }
        self.manual_rotate.replace(true);
        spawn(async move {
            if !matches!(
                host::call(host::ROTATE, Value::String("toggle".into())).await,
                Ok(Value::Bool(true))
            ) {
                self.manual_rotate.replace(false);
                denied();
            }
        });
    }

    fn take_manual_rotation(self) -> bool {
        self.manual_rotate.replace(false)
    }

    fn clear_manual_rotation(self) {
        self.manual_rotate.replace(false);
    }

    fn set_orientation_locked(
        self,
        lock: bool,
        changed: impl FnOnce(bool) + 'static,
        denied: impl FnOnce() + 'static,
    ) {
        if lock
            && (!self.can_rotate.get_untracked()
                || self.in_pip.get_untracked()
                || self.policy_untracked().multi_window)
        {
            denied();
            return;
        }
        if !lock && !self.orientation_locked_untracked() {
            return;
        }
        let epoch = self.bump_orientation_epoch();
        let command = if lock { "lock" } else { "unlock" };
        spawn(async move {
            let ok = matches!(
                host::call(host::ROTATE, Value::String(command.into())).await,
                Ok(Value::Bool(true))
            );
            if self.orientation_epoch.get() != epoch {
                return;
            }
            if ok {
                let next = if lock {
                    OrientationMode::Locked
                } else {
                    OrientationMode::Unlocked
                };
                self.orientation.set(next);
                changed(lock);
            } else {
                denied();
            }
        });
    }

    fn toggle_orientation_lock(
        self,
        changed: impl FnOnce(bool) + 'static,
        denied: impl FnOnce() + 'static,
    ) {
        self.set_orientation_locked(!self.orientation_locked_untracked(), changed, denied);
    }

    fn release_orientation(self) {
        let was_locked = self.orientation.get_untracked().is_locked();
        self.manual_rotate.replace(false);
        self.bump_orientation_epoch();
        self.orientation.set(OrientationMode::Unlocked);
        if was_locked || self.can_rotate.get_untracked() {
            host::post(host::ROTATE, Value::String("release".into()));
        }
    }

    fn return_portrait_orientation(self) {
        self.manual_rotate.replace(false);
        self.bump_orientation_epoch();
        self.orientation.set(OrientationMode::Unlocked);
        if self.can_rotate.get_untracked() {
            host::post(host::ROTATE, Value::String("return_portrait".into()));
        }
    }

    fn next_session(self) -> i64 {
        self.session.with(|current| {
            *current += 1;
            *current
        })
    }

    fn load<T: Send + 'static>(
        self,
        task: Task,
        priority: Priority,
        load: impl FnOnce(&app_core::Application) -> Result<T, RequestError> + Send + 'static,
        done: impl FnOnce(Result<T, RequestError>) + 'static,
    ) {
        self.load_any(
            task,
            priority,
            Box::new(move |app| load(app).map(|value| Box::new(value) as Box<dyn Any + Send>)),
            Box::new(move |result| {
                done(result.and_then(|value| {
                    value
                        .downcast::<T>()
                        .map(|value| *value)
                        .map_err(|_| RequestError::InvalidResponse("加载结果类型不匹配".into()))
                }))
            }),
        );
    }

    fn load_any(
        self,
        task: Task,
        priority: Priority,
        load: Load,
        done: Box<dyn FnOnce(LoadResult)>,
    ) {
        let client = self.client.get();
        task.start(async move {
            let result = client.read(priority, load).await;
            done(result);
        });
    }

    fn load_local<T: Send + 'static>(
        self,
        task: Task,
        load: impl FnOnce(&app_core::Application) -> Result<T, RequestError> + Send + 'static,
        done: impl FnOnce(Result<T, RequestError>) + 'static,
    ) {
        self.load_local_any(
            task,
            Box::new(move |app| load(app).map(|value| Box::new(value) as Box<dyn Any + Send>)),
            Box::new(move |result| {
                done(result.and_then(|value| {
                    value
                        .downcast::<T>()
                        .map(|value| *value)
                        .map_err(|_| RequestError::InvalidResponse("加载结果类型不匹配".into()))
                }))
            }),
        );
    }

    fn load_local_any(self, task: Task, load: Load, done: Box<dyn FnOnce(LoadResult)>) {
        let client = self.client.get();
        task.start(async move {
            let result = client.read_local(load).await;
            done(result);
        });
    }
}

fn playback_tuning_caps(playback_tuning: bool, tv: bool) -> (bool, bool) {
    (playback_tuning, playback_tuning && !tv)
}

fn apply_vod_tuning(
    props: &mut Value,
    balance_volume: bool,
    tune_buffers: bool,
    source: &nsh_client::playback::Source,
    prefs: &nsh_client::preferences::Preferences,
) {
    if balance_volume {
        props["volumeGainDb"] = serde_json::json!(source.volume_gain(prefs.volume_balance));
    }
    if tune_buffers {
        props["buffer"] = serde_json::json!(prefs.vod_buffer);
    }
}

fn apply_live_tuning(
    props: &mut Value,
    tune_buffers: bool,
    prefs: &nsh_client::preferences::Preferences,
) {
    if tune_buffers {
        props["buffer"] = serde_json::json!(prefs.live_buffer);
    }
}

// Position::index can synchronously reconcile the list and read its length.
// Resolve it before borrowing the backing data, even in a binding.
fn list_item<T: Clone + 'static>(items: Signal<Vec<T>>, at: Position) -> Option<T> {
    let index = at.index();
    items.with(|items| items.get(index).cloned())
}

fn key_activates_focus_mode(key: &str) -> bool {
    let normalized = key.trim().to_ascii_lowercase();
    !matches!(
        normalized.as_str(),
        "" | "back"
            | "escape"
            | "esc"
            | "goback"
            | "browserback"
            | "media_play_pause"
            | "mediaplaypause"
            | "media_play"
            | "media_pause"
            | "media_next"
            | "media_previous"
            | "volume_up"
            | "volume_down"
            | "volume_mute"
    )
}

fn step_key(key: &str, horizontal: bool) -> &str {
    match (key, horizontal) {
        ("tab", true) => "right",
        ("shiftTab", true) => "left",
        ("tab", false) => "down",
        ("shiftTab", false) => "up",
        _ => key,
    }
}

fn describe(error: &RequestError) -> String {
    match error {
        RequestError::Network(reason) => reason.explanation().to_string(),
        RequestError::SignIn(_) => "此内容需要登录后查看".into(),
        RequestError::PermissionDenied => "没有权限查看此内容".into(),
        RequestError::PlaybackRestricted(reason) => reason.explanation().to_owned(),
        RequestError::Unavailable(_) => "暂时无法查看此内容".into(),
        RequestError::InvalidResponse(_) => "暂时无法读取内容，请稍后重试".into(),
        RequestError::Cooldown { .. } | RequestError::RiskControl => error.to_string(),
        RequestError::Retryable(_) => "请求暂时失败，请稍后重试".into(),
    }
}

fn map_network(net: nsh_core::platform::Network) -> nsh_client::NetworkState {
    use nsh_client::NetworkKind as Kind;
    use nsh_core::platform::NetworkKind as NshKind;
    let kind = match net.kind {
        NshKind::None => Kind::Offline,
        NshKind::Wifi => Kind::Wifi,
        NshKind::Cellular => Kind::Cellular,
        NshKind::Wired => Kind::Wired,
        NshKind::Other => Kind::Other,
        _ => Kind::Unknown,
    };
    nsh_client::NetworkState::new(kind, net.expensive)
}

struct VisibleClient(Client);

impl Drop for VisibleClient {
    fn drop(&mut self) {
        self.0.set_visible(false);
    }
}

pub struct BootstrapRequest {
    pub params: Value,
    pub offline: bool,
    pub offline_replay: bool,
}

pub type BootstrapFuture = Pin<Box<dyn Future<Output = Result<Client, String>>>>;
type BootstrapFn = dyn Fn(BootstrapRequest) -> BootstrapFuture + Send + Sync;

static BOOTSTRAP: RwLock<Option<Arc<BootstrapFn>>> = RwLock::new(None);

#[cfg(target_arch = "wasm32")]
fn install_wasm_clock() {
    fn nsh_now_ms() -> f64 {
        static ORIGIN: std::sync::OnceLock<nsh_core::time::Instant> = std::sync::OnceLock::new();
        let origin = *ORIGIN.get_or_init(nsh_core::time::now);
        nsh_core::time::now().duration_since(origin).as_secs_f64() * 1000.0
    }
    media_core::time::set_clock(nsh_now_ms, nsh_core::time::unix_ms);
}

#[cfg(not(target_arch = "wasm32"))]
fn install_wasm_clock() {}

pub fn set_bootstrap(f: impl Fn(BootstrapRequest) -> BootstrapFuture + Send + Sync + 'static) {
    install_wasm_clock();
    let mut guard = BOOTSTRAP.write().unwrap_or_else(|e| e.into_inner());
    *guard = Some(Arc::new(f));
}

async fn run_bootstrap(req: BootstrapRequest) -> Result<Client, String> {
    let custom = BOOTSTRAP.read().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(loader) = custom {
        return loader(req).await;
    }
    #[cfg(test)]
    {
        mobile_client::open_from_launch(req.params, req.offline, req.offline_replay).await
    }
    #[cfg(not(test))]
    {
        let _ = req;
        Err("未配置客户端启动器".into())
    }
}

async fn bootstrap(params: Value) -> Result<(Client, Platform), String> {
    let platform: Platform =
        serde_json::from_value(params.clone()).map_err(|_| "无法获取应用目录".to_owned())?;
    let offline = platform.offline && !platform.device().is_tv();
    let client = run_bootstrap(BootstrapRequest {
        params,
        offline,
        offline_replay: platform.offline_replay,
    })
    .await?;
    #[cfg(feature = "screenshots")]
    let platform = {
        let mut platform = platform;
        features::feed::screenshots::check_account(&client, &mut platform).await;
        platform
    };
    Ok((client, platform))
}

pub fn incoming_links() -> nsh_core::url_scheme::AppLinks {
    use nsh_core::url_scheme::{AppLinks, WebLink};
    let web = nsh_client::incoming::web_hosts()
        .filter_map(|host| WebLink::new(host, std::iter::empty::<String>()).ok())
        .collect();
    AppLinks::new(Vec::new(), web)
}

pub fn webview_hosts() -> &'static [&'static str] {
    nsh_client::web::HOSTS
}

#[component]
pub fn App() -> impl IntoElement {
    install_wasm_clock();
    with_shell(features::feed::page)
}

fn startup_error(
    ctx: Memo<policy::UiContext>,
    message: impl IntoReactive<SharedString>,
    retry: impl Fn() + Copy + 'static,
) -> View {
    host::on_event(host::KEY, move |key| {
        if key.as_str() == Some("ok") {
            retry()
        }
    });
    Notice::Error.action(ctx, message, "重试", || true, retry)
}

fn with_shell(page: fn(Shell) -> View) -> impl IntoElement {
    install_wasm_clock();
    let ready = signal_with(None, SignalEquals::Never);
    let open = Task::new();
    let pull = Task::new();
    let timeout = Task::new();
    let environment = stored(None);
    let missing = signal(false);

    let start = move || {
        let Some(params) = environment.get() else {
            return;
        };
        open.start(async move {
            ready.set(Some(bootstrap(params).await));
        });
    };

    // Both native hosts enqueue the launch event before running the app.
    // Accept it once. Reattaching a window must not replace private roots.
    let accept_environment = move |value: Value| {
        if environment.with(|prior| prior.is_none()) {
            environment.replace(Some(value));
            missing.set(false);
            pull.cancel();
            timeout.cancel();
            start();
        }
    };

    let pull_environment = move |delay: std::time::Duration| {
        if environment.with(|prior| prior.is_some()) {
            return;
        }
        pull.start(async move {
            if !delay.is_zero() {
                timer(delay).await;
            }
            if environment.with(|prior| prior.is_some()) {
                return;
            }
            if let Ok(value) = host::call(host::GET_ENVIRONMENT, Value::Null).await
                && value.is_object()
            {
                accept_environment(value);
            }
        });
    };

    let arm_timeout = move || {
        if environment.with(|prior| prior.is_some()) {
            return;
        }
        missing.set(false);
        timeout.start(async move {
            timer(std::time::Duration::from_secs(3)).await;
            if environment.with(|prior| prior.is_none()) {
                missing.set(true);
            }
        });
    };

    let retry_missing = move || {
        arm_timeout();
        pull_environment(std::time::Duration::ZERO);
    };

    arm_timeout();
    pull_environment(std::time::Duration::from_millis(300));
    let mounted = stored(false);
    effect(move || {
        let active = lifecycle() == Lifecycle::Active;
        if mounted.replace(true) && active && environment.with(|prior| prior.is_none()) {
            pull_environment(std::time::Duration::ZERO);
        }
    });
    host::on_event(host::ENVIRONMENT, move |value| {
        accept_environment(value.clone());
    });
    let startup = move || {
        let platform = environment
            .get()
            .and_then(|value| serde_json::from_value::<Platform>(value).ok());
        let device = platform
            .as_ref()
            .map_or(policy::DeviceKind::Handheld, Platform::device);
        policy::reactive_context(
            device,
            signal(device.is_tv()),
            platform.and_then(|p| p.smallest_width_dp),
        )
    };
    view()
        .size_full()
        .bg(BG)
        .child(dynamic(move || match ready.get() {
            Some(Ok((client, platform))) => untracked(|| {
                let device_kind = platform.device();
                let caps = platform.capabilities(&client);
                let command_modifier_override = platform.command_modifier;
                let smallest_width_dp = platform.smallest_width_dp;
                let responsive_window = platform.responsive_window;
                let report_home = platform.report_home;
                #[cfg(feature = "screenshots")]
                let screenshot_route = platform.screenshot_route;
                let initial_multi_window = platform.multi_window;
                let initial_rotation = platform.can_rotate;
                let tv = device_kind.is_tv();
                let keys = signal(tv);
                let form_sw = signal(smallest_width_dp);
                let form_responsive = signal(responsive_window);
                if !tv {
                    host::on_event(host::FORM_FACTOR, move |value| match value.as_str() {
                        Some("phone") => {
                            form_responsive.set(false);
                            form_sw.set(Some(390.0));
                        }
                        Some("tablet") => {
                            form_responsive.set(false);
                            form_sw.set(Some(800.0));
                        }
                        Some("auto") => {
                            form_responsive.set(true);
                            form_sw.set(None);
                        }
                        _ => {}
                    });
                }
                let base = if responsive_window {
                    let sw_memo = computed(move || {
                        if form_responsive.get() {
                            None
                        } else {
                            form_sw.get()
                        }
                    });
                    policy::reactive_window_context(device_kind, keys, sw_memo)
                } else {
                    let static_base =
                        policy::reactive_context(device_kind, keys, smallest_width_dp);
                    let sw_memo = computed(move || {
                        if form_responsive.get() {
                            None
                        } else {
                            form_sw.get()
                        }
                    });
                    let dynamic_base = policy::reactive_window_context(device_kind, keys, sw_memo);
                    computed(move || {
                        if !form_responsive.get() && form_sw.get() == smallest_width_dp {
                            static_base.get()
                        } else {
                            dynamic_base.get()
                        }
                    })
                };
                let preferences = signal(client.preferences());
                if !tv {
                    theme::local::install(client.clone(), preferences);
                    let theme_client = client.clone();
                    host::on_event(host::THEME, move |value| {
                        use nsh_client::preferences::appearance::AppearanceMode;
                        let mode = match value.as_str() {
                            Some("light") => AppearanceMode::Light,
                            Some("dark") => AppearanceMode::Dark,
                            Some("system") => AppearanceMode::System,
                            _ => return,
                        };
                        let expected = preferences.get_untracked();
                        if expected.appearance.mode == mode {
                            return;
                        }
                        let mut next = expected.clone();
                        next.appearance.mode = mode;
                        preferences.set(next.clone());
                        let client = theme_client.clone();
                        spawn(async move {
                            let _ = client.update_preferences(expected, next).await;
                        });
                    });
                }
                theme::install(preferences, tv);
                let multi_window = signal(!tv && initial_multi_window);
                let can_rotate = signal(!tv && initial_rotation == Some(true));
                let orientation = signal(OrientationMode::Unlocked);
                let orientation_epoch = stored(0u64);
                if !tv {
                    host::on_event(host::MULTI_WINDOW, move |value| {
                        if let Some(active) = value.as_bool() {
                            multi_window.set(active);
                            if active {
                                orientation_epoch.with(|e| *e += 1);
                                orientation.set(OrientationMode::Unlocked);
                            }
                        }
                    });
                }
                if !tv && initial_rotation.is_some() {
                    host::on_event(host::CAN_ROTATE, move |value| {
                        let allowed = value.as_bool() == Some(true);
                        can_rotate.set(allowed);
                        if !allowed {
                            orientation_epoch.with(|e| *e += 1);
                            orientation.set(OrientationMode::Unlocked);
                        }
                    });
                }
                let in_pip = signal(false);
                if caps.pip {
                    host::on_event(host::PIP_MODE, move |value| {
                        if let Some(active) = value.as_bool() {
                            in_pip.set(active);
                            if active {
                                orientation_epoch.with(|e| *e += 1);
                                orientation.set(OrientationMode::Unlocked);
                            }
                        }
                    });
                }
                if caps.background_download {
                    client.set_background_downloads(true);
                    let mut updates = client.background_download_stream();
                    spawn(async move {
                        while let Some(progress) = updates.next_change().await {
                            host::post(host::BACKGROUND_DOWNLOAD, serde_json::json!(progress));
                        }
                    });
                    let control_client = client.clone();
                    host::on_event(host::BACKGROUND_DOWNLOAD_CONTROL, move |value| {
                        if matches!(value.as_str(), Some("pause" | "expire")) {
                            control_client.suspend_background_downloads();
                        }
                    });
                }
                let guard = stored(VisibleClient(client.clone()));
                let route = computed(|| map_network(network()));
                effect(move || guard.with(|client| client.0.set_network(route.get())));
                let visible = computed(|| lifecycle() != Lifecycle::Background);
                effect(move || guard.with(|client| client.0.set_visible(visible.get())));
                let codecs = stored(vec![Codec::Avc]);
                spawn(async move {
                    if let Ok(Value::Array(available)) = host::call(host::CODECS, Value::Null).await
                    {
                        codecs.replace(codec_order(&available));
                    }
                });
                if caps.offline {
                    let dl_client = client.clone();
                    spawn(async move {
                        next_frame().await;
                        dl_client.start_downloads();
                    });
                }
                let active_family = computed(move || base.get().family());
                let mount_shell = move |family: UiFamily| {
                    let sidebars = sidebar::Sidebars::new();
                    let ui_ctx = computed(move || {
                        let mut ctx = base.get();
                        ctx.multi_window = multi_window.get();
                        ctx.card_overflow_button = caps.card_overflow_button;
                        if ctx.is_tablet() {
                            ctx.sidebars = sidebars.widths(preferences);
                        }
                        ctx
                    });
                    let shell = Shell {
                        owner: Owner::current(),
                        initial_page: stored(report_home.then_some("load")),
                        #[cfg(feature = "screenshots")]
                        screenshot_route: stored(screenshot_route.clone()),
                        caps,
                        command_modifier_override,
                        preferences,
                        sidebars,
                        sleep: sleep_timer::Clock::new(),
                        can_rotate,
                        orientation,
                        orientation_epoch,
                        manual_rotate: stored(false),
                        search_cache: stored(features::search::Cache::default()),
                        watched_epoch: signal(0u64),
                        in_pip,
                        client: stored(client.clone()),
                        tv,
                        family,
                        ui_ctx,
                        keys,
                        codecs,
                        cdn_sample: stored(None),
                        session: stored(0),
                        identity_epoch: signal(0),
                        cloud: cloud::Cloud::new(),
                        updates: updates::Updates::new(),
                        creator_change: signal_with(None, SignalEquals::Never),
                        platform_blocks: stored(Default::default()),
                        block_load: Task::new(),
                        web: features::web::WebOverlay::new(),
                    };
                    let recording = computed(move || preferences.with(|p| p.remember()));
                    effect(move || {
                        let epoch = shell.identity_epoch.get();
                        recording.get();
                        shell.cdn_sample.replace(None);
                        if epoch > 0 {
                            untracked(|| shell.web.on_identity_changed(shell));
                        }
                    });
                    host::on_event(host::KEY, move |event| {
                        if let Some(key) = event.as_str() {
                            let _ = shell.web.key(key);
                        }
                    });
                    let content = page(shell).into_element();
                    shell.observe_cloud();
                    shell.observe_updates();
                    content
                };
                if !tv {
                    view()
                        .size_full()
                        .child(dynamic(move || {
                            let family = active_family.get();
                            untracked(|| mount_shell(family))
                        }))
                        .into_element()
                } else {
                    mount_shell(active_family.get_untracked())
                }
            }),
            Some(Err(reason)) => startup_error(startup(), reason, start).into_element(),
            None if missing.get() => {
                startup_error(startup(), "未收到启动配置，请重新打开应用", retry_missing)
                    .into_element()
            }
            None => Notice::Loading
                .panel(startup(), "正在打开 GiliGili", None)
                .into_element(),
        }))
}

#[cfg(test)]
pub(crate) fn fixture_root() -> mobile_client::IsolatedProcessGuard {
    mobile_client::IsolatedProcessGuard::new().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codec_order_preserves_host_priority() {
        let values = ["video/hevc", "video/vp9", "video/avc", "video/hevc"].map(Value::from);
        assert_eq!(codec_order(&values), [Codec::Hevc, Codec::Avc]);
        assert_eq!(codec_order(&[Value::Null]), [Codec::Avc]);
        assert_eq!(codec_order(&["video/av01".into()]), [Codec::Av1]);
    }

    #[test]
    fn back_escape_and_media_keys_do_not_activate_focus_mode() {
        for key in [
            "",
            "back",
            "Back",
            "escape",
            "Escape",
            "esc",
            "GoBack",
            "BrowserBack",
            "media_play_pause",
            "volume_up",
        ] {
            assert!(
                !key_activates_focus_mode(key),
                "expected {key:?} not to flip Touch -> PointerKeyboard"
            );
        }
        for key in [
            "up", "down", "left", "right", "tab", "shiftTab", "ok", "search",
        ] {
            assert!(
                key_activates_focus_mode(key),
                "expected {key:?} to activate keyboard focus mode"
            );
        }

        let mut keyboard_active = false;
        let mut input_after = |key: &str| {
            if key_activates_focus_mode(key) {
                keyboard_active = true;
            }
            policy::DeviceKind::Handheld.input_mode(keyboard_active)
        };
        assert_eq!(input_after("back"), policy::InputMode::Touch);
        assert_eq!(input_after("Escape"), policy::InputMode::Touch);
        assert_eq!(input_after("GoBack"), policy::InputMode::Touch);
        assert_eq!(input_after("BrowserBack"), policy::InputMode::Touch);
        assert_eq!(input_after("down"), policy::InputMode::PointerKeyboard);
    }

    #[test]
    fn shell_orientation_toggle_lock_unlock_and_cleanup() {
        use std::sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        };
        use std::time::Duration;

        #[component]
        fn OrientationHarness() -> impl IntoElement {
            with_shell(|shell| {
                let status = signal(SharedString::from("idle"));
                view()
                    .size_full()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        view()
                            .size(px(44.))
                            .test_id("act-rotate")
                            .on_press(move || {
                                shell.rotate_screen(move || status.set("denied".into()))
                            }),
                    )
                    .child(kit::player_chrome::orientation_lock_button(
                        shell.ui_ctx,
                        || false,
                        move || shell.orientation_locked(),
                        move || {
                            shell.toggle_orientation_lock(
                                move |locked| {
                                    status.set(if locked { "locked" } else { "unlocked" }.into())
                                },
                                move || status.set("lock-denied".into()),
                            )
                        },
                    ))
                    .child(
                        view()
                            .size(px(44.))
                            .test_id("act-release")
                            .on_press(move || {
                                shell.release_orientation();
                            }),
                    )
                    .child(
                        text(move || {
                            format!(
                                "can={} locked={} status={}",
                                shell.can_rotate.get(),
                                shell.orientation_locked(),
                                status.get()
                            )
                        })
                        .test_id("orientation-state"),
                    )
            })
        }

        let dir = fixture_root();
        let root = nsh_testing::windowed_root::<OrientationHarness>()
            .app_id("io.github.giligili.orientation.test")
            .capabilities_json(r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.codecs","giligili.rotate","giligili.canRotate","giligili.pipMode","giligili.multiWindow"]}"#);
        let mut cfg = nsh_engine::EngineConfig::new(root);
        cfg.environment.os = nsh_core::platform::Os::Android;
        cfg.viewport = Size {
            width: px(800.),
            height: px(1280.),
        };
        cfg.support_dir = Some(dir.runtime());
        cfg.data_dir = Some(dir.state());
        cfg.host
            .send(
                "giligili.environment",
                serde_json::json!({
                    "tv": false,
                    "smallest_width_dp": 800,
                    "can_rotate": true,
                    "pip": true,
                    "secure_storage": false,
                    "offline_replay": true,
                    "files": dir.files(),
                    "cache": dir.cache()
                }),
            )
            .unwrap();
        cfg.host.handle("giligili.codecs", |call| {
            call.resolve(serde_json::json!(["video/avc"]))
        });
        let calls: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let accept = Arc::new(AtomicBool::new(true));
        let recorded = calls.clone();
        let allow = accept.clone();
        cfg.host.handle("giligili.rotate", move |call| {
            let mode = call.data().as_str().unwrap_or_default().to_owned();
            recorded.lock().unwrap().push(mode.clone());
            let ok = mode == "release" || mode == "unlock" || allow.load(Ordering::Relaxed);
            call.resolve(Value::Bool(ok));
        });

        let mut ui = nsh_testing::Headless::start(cfg).unwrap();
        ui.first_render().unwrap();
        ui.wait_for_within(
            "text:can=true locked=false status=idle",
            Duration::from_secs(5),
        )
        .unwrap();

        ui.press("id:act-rotate").unwrap();
        ui.wait_until("toggle recorded", Duration::from_secs(2), |_| {
            calls.lock().unwrap().as_slice() == ["toggle"]
        })
        .unwrap();

        accept.store(false, Ordering::Relaxed);
        ui.press("id:lock-orientation").unwrap();
        ui.wait_for_within(
            "text:can=true locked=false status=lock-denied",
            Duration::from_secs(2),
        )
        .unwrap();
        assert!(
            !ui.screen()
                .accessibility_state("id:lock-orientation")
                .unwrap()
                .selected
        );

        accept.store(true, Ordering::Relaxed);
        ui.press("id:lock-orientation").unwrap();
        ui.wait_for_within(
            "text:can=true locked=true status=locked",
            Duration::from_secs(2),
        )
        .unwrap();
        assert!(
            ui.screen()
                .accessibility_state("id:lock-orientation")
                .unwrap()
                .selected
        );

        ui.press("id:lock-orientation").unwrap();
        ui.wait_for_within(
            "text:can=true locked=false status=unlocked",
            Duration::from_secs(2),
        )
        .unwrap();
        assert!(
            !ui.screen()
                .accessibility_state("id:lock-orientation")
                .unwrap()
                .selected
        );

        ui.press("id:lock-orientation").unwrap();
        ui.wait_for_within(
            "text:can=true locked=true status=locked",
            Duration::from_secs(2),
        )
        .unwrap();
        ui.press("id:act-release").unwrap();
        ui.wait_for_within(
            "text:can=true locked=false status=locked",
            Duration::from_secs(2),
        )
        .unwrap();

        ui.press("id:lock-orientation").unwrap();
        ui.wait_for_within(
            "text:can=true locked=true status=locked",
            Duration::from_secs(2),
        )
        .unwrap();
        ui.send_host_event("giligili.canRotate", serde_json::json!(false))
            .unwrap();
        ui.wait_for_within(
            "text:can=false locked=false status=locked",
            Duration::from_secs(2),
        )
        .unwrap();

        ui.send_host_event("giligili.canRotate", serde_json::json!(true))
            .unwrap();
        ui.wait_for_within(
            "text:can=true locked=false status=locked",
            Duration::from_secs(2),
        )
        .unwrap();
        ui.press("id:lock-orientation").unwrap();
        ui.wait_for_within(
            "text:can=true locked=true status=locked",
            Duration::from_secs(2),
        )
        .unwrap();
        ui.send_host_event("giligili.pipMode", serde_json::json!(true))
            .unwrap();
        ui.wait_for_within(
            "text:can=true locked=false status=locked",
            Duration::from_secs(2),
        )
        .unwrap();

        ui.send_host_event("giligili.pipMode", serde_json::json!(false))
            .unwrap();
        ui.press("id:lock-orientation").unwrap();
        ui.wait_for_within(
            "text:can=true locked=true status=locked",
            Duration::from_secs(2),
        )
        .unwrap();
        ui.send_host_event("giligili.multiWindow", serde_json::json!(true))
            .unwrap();
        ui.wait_for_within(
            "text:can=true locked=false status=locked",
            Duration::from_secs(2),
        )
        .unwrap();
        ui.press("id:lock-orientation").unwrap();
        ui.wait_for_within(
            "text:can=true locked=false status=lock-denied",
            Duration::from_secs(2),
        )
        .unwrap();
        ui.send_host_event("giligili.multiWindow", serde_json::json!(false))
            .unwrap();

        let recorded = calls.lock().unwrap().clone();
        assert_eq!(
            recorded,
            vec![
                "toggle", "lock", "lock", "unlock", "lock", "release", "lock", "lock", "lock"
            ]
        );
    }

    #[test]
    fn playback_tuning_propagates_volume_balance_to_phone_tablet_tv_and_buffers_off_tv() {
        use media_core::{
            playback::Buffer,
            source::{LocalMedia, LocalTracks, TrackVolume},
        };
        use nsh_client::{playback::Source, preferences::Preferences};
        use std::path::PathBuf;

        let sample_media = Source::local(
            LocalMedia {
                tracks: LocalTracks::Audio(PathBuf::from("/tmp/sample.m4a")),
                volume: Some(TrackVolume {
                    measured_i: -10.0,
                    target_i: -16.0,
                    measured_tp: -1.0,
                    target_tp: -1.0,
                }),
            },
            std::time::Duration::ZERO,
        )
        .unwrap();
        let expected_gain = sample_media.volume_gain(true);
        assert!(expected_gain < 0.);

        let mut prefs = Preferences::default();
        assert!(prefs.volume_balance);
        prefs.vod_buffer = Buffer {
            mib: 64,
            seconds: 30,
        };
        prefs.live_buffer = Buffer {
            mib: 16,
            seconds: 10,
        };

        let (phone_vol, phone_buf) = playback_tuning_caps(true, false);
        assert!(phone_vol && phone_buf);
        let mut phone_vod = serde_json::json!({});
        apply_vod_tuning(&mut phone_vod, phone_vol, phone_buf, &sample_media, &prefs);
        assert_eq!(phone_vod["volumeGainDb"], expected_gain);
        assert_eq!(phone_vod["buffer"], serde_json::json!(prefs.vod_buffer));
        let mut phone_live = serde_json::json!({});
        apply_live_tuning(&mut phone_live, phone_buf, &prefs);
        assert!(phone_live.get("volumeGainDb").is_none());
        assert_eq!(phone_live["buffer"], serde_json::json!(prefs.live_buffer));

        let (tv_vol, tv_buf) = playback_tuning_caps(true, true);
        assert!(tv_vol && !tv_buf);
        let mut tv_vod = serde_json::json!({});
        apply_vod_tuning(&mut tv_vod, tv_vol, tv_buf, &sample_media, &prefs);
        assert_eq!(tv_vod["volumeGainDb"], expected_gain);
        assert!(tv_vod.get("buffer").is_none());
        let mut tv_live = serde_json::json!({});
        apply_live_tuning(&mut tv_live, tv_buf, &prefs);
        assert!(tv_live.get("volumeGainDb").is_none());
        assert!(tv_live.get("buffer").is_none());

        prefs.volume_balance = false;
        let mut tv_vod_off = serde_json::json!({});
        apply_vod_tuning(&mut tv_vod_off, tv_vol, tv_buf, &sample_media, &prefs);
        assert_eq!(tv_vod_off["volumeGainDb"], 0.);

        let (off_vol, off_buf) = playback_tuning_caps(false, false);
        assert!(!off_vol && !off_buf);
        let mut off_vod = serde_json::json!({});
        apply_vod_tuning(&mut off_vod, off_vol, off_buf, &sample_media, &prefs);
        assert!(off_vod.get("volumeGainDb").is_none());
        assert!(off_vod.get("buffer").is_none());
        let mut off_live = serde_json::json!({});
        apply_live_tuning(&mut off_live, off_buf, &prefs);
        assert!(off_live.get("buffer").is_none());
    }
}
