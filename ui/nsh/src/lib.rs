mod cloud;
mod features;
pub mod kit;
mod layouts;
pub mod policy;
mod sidebar;
pub mod theme;

use features::{library, sleep_timer};
use kit::{picker, status::Notice, style};
pub use theme::tokens;

use std::{future::Future, path::PathBuf};

use app_core::{RequestError, network::Priority, streams::Codec};
use mobile_client::{Client, preferences::navigation::Primary};
use nsh_core::{platform::Lifecycle, prelude::*};
use serde::Deserialize;
use serde_json::Value;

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

#[derive(Clone, Deserialize)]
struct Platform {
    tv: bool,
    secure_storage: bool,
    #[serde(default)]
    device_kind: Option<String>,
    #[serde(default)]
    smallest_width_dp: Option<f32>,
    #[serde(default)]
    report_home: bool,
    #[serde(default)]
    offline: bool,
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
    can_rotate: Option<bool>,
    #[serde(default)]
    incoming: bool,
    #[serde(default)]
    clipboard: bool,
    #[serde(default)]
    fullscreen_input: bool,
}

impl Platform {
    fn device(&self) -> policy::DeviceKind {
        policy::DeviceKind::from_platform(
            self.device_kind.as_deref(),
            self.tv,
            self.fullscreen_input,
            try_os() == Some(nsh_core::platform::Os::Ios),
        )
    }
}

#[derive(Deserialize)]
struct Launch {
    files: PathBuf,
    cache: PathBuf,
    #[serde(flatten)]
    platform: Platform,
}

#[derive(Clone, Copy)]
struct Shell {
    client: Stored<Client>,
    initial_page: Stored<Option<&'static str>>,
    offline: bool,
    online_audio: bool,
    background_audio: bool,
    system_media: bool,
    audio_disconnect: bool,
    playback_tuning: bool,
    caption_drag: bool,
    owner: Owner,
    flv: bool,
    system_menu: bool,
    pip: bool,
    can_rotate: Signal<bool>,
    incoming: bool,
    clipboard: bool,
    fullscreen_input: bool,
    in_pip: Signal<bool>,
    tv: bool,
    family: UiFamily,
    device_kind: policy::DeviceKind,
    ui_ctx: Memo<policy::UiContext>,
    sidebars: sidebar::Sidebars,
    keys: Signal<bool>,
    codecs: Stored<Vec<Codec>>,
    cdn_sample: Stored<Option<app_core::streams::CdnSample>>,
    session: Stored<i64>,
    sleep: sleep_timer::Clock,
    secure_storage: bool,
    identity_epoch: Signal<u64>,
    cloud: cloud::Cloud,
    creator_change: Signal<Option<library::CreatorChange>>,
    platform_blocks: Stored<std::collections::HashSet<std::num::NonZeroU64>>,
    block_load: Task,
    saved: Signal<Option<(app_core::links::Bvid, mobile_client::saved::State)>>,
    preferences: Signal<mobile_client::preferences::Preferences>,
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
        let running = self.owner.run(|| spawn(job));
        self.current.replace(Some(running));
    }
}

impl From<Shell> for kit::InputContext {
    fn from(shell: Shell) -> Self {
        Self {
            ui_ctx: shell.ui_ctx,
            keys: shell.keys,
            fullscreen_input: shell.fullscreen_input,
        }
    }
}

impl Shell {
    #[allow(dead_code)]
    fn policy(self) -> policy::UiContext {
        self.ui_ctx.get()
    }

    #[allow(dead_code)]
    fn policy_untracked(self) -> policy::UiContext {
        self.ui_ctx.get_untracked()
    }

    #[allow(dead_code)]
    fn input_mode(self) -> policy::InputMode {
        self.device_kind.input_mode(self.keys.get())
    }

    #[allow(dead_code)]
    fn note_key_input(self) {
        self.keys.set(true);
    }

    /// Update input mode for a raw host key event, ignoring system Back, Escape,
    /// and media-only keys so Touch devices never flash focus rings on dismiss.
    fn note_key_event(self, key: &str) {
        if key_activates_focus_mode(key) {
            self.keys.set(true);
        }
    }

    #[allow(dead_code)]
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
    ) {
        let (publish, media, step) = self.preferences.with_untracked(|p| {
            (
                p.publish_media_title(records_progress),
                p.system_media,
                p.skip_seconds,
            )
        });
        source["title"] = Value::String(if publish { title() } else { "GiliGili".into() });
        source["systemMedia"] = media.enabled.into();
        source["pauseOnDisconnect"] = media.pause_on_disconnect.into();
        source["skipSeconds"] = step.into();
    }

    fn can_tune_playback(self) -> bool {
        self.playback_tuning && self.policy_untracked().is_tablet()
    }

    fn supports(self, item: Primary) -> bool {
        match item {
            Primary::Search | Primary::Downloads | Primary::History => false,
            Primary::Account => self.secure_storage,
            _ => true,
        }
    }

    fn picture_in_picture(self, denied: impl FnOnce() + 'static) {
        if !self.pip || self.in_pip.get_untracked() {
            return;
        }
        spawn(async move {
            if !matches!(
                host_call("giligili.pip", Value::Bool(true)).await,
                Ok(Value::Bool(true))
            ) {
                denied();
            }
        });
    }

    fn rotate_screen(self, denied: impl FnOnce() + 'static) {
        if !self.can_rotate.get_untracked() || self.in_pip.get_untracked() {
            return;
        }
        spawn(async move {
            if !matches!(
                host_call("giligili.rotate", Value::Bool(true)).await,
                Ok(Value::Bool(true))
            ) {
                denied();
            }
        });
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
        let client = self.client.get();
        task.start(async move {
            let result = client.read(priority, load).await;
            done(result);
        });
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

struct VisibleClient(Client);

impl Drop for VisibleClient {
    fn drop(&mut self) {
        self.0.set_visible(false);
    }
}

async fn bootstrap(params: Value) -> Result<(Client, Platform), String> {
    let launch: Launch = serde_json::from_value(params).map_err(|_| "无法获取应用目录")?;
    let client = Client::open(launch.files, launch.cache, launch.platform.offline)
        .await
        .map_err(|e| describe(&e))?;
    Ok((client, launch.platform))
}

/// HTTPS host claims shared by the Android root and headless input tests.
pub fn incoming_links() -> nsh_core::url_scheme::AppLinks {
    use nsh_core::url_scheme::{AppLinks, WebLink};
    let web = mobile_client::incoming::web_hosts()
        .filter_map(|host| WebLink::new(host, std::iter::empty::<String>()).ok())
        .collect();
    AppLinks::new(Vec::new(), web)
}

#[component]
pub fn App() -> impl IntoElement {
    with_shell(features::feed::page)
}

fn startup_error(
    ctx: Memo<policy::UiContext>,
    message: impl IntoReactive<SharedString>,
    retry: impl Fn() + Copy + 'static,
) -> View {
    on_host_event("giligili.key", move |key| {
        if key.as_str() == Some("ok") {
            retry()
        }
    });
    Notice::Error.action(ctx, message, "重试", || true, retry)
}

fn with_shell(page: fn(Shell) -> View) -> impl IntoElement {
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
            if let Ok(value) = host_call("giligili.getEnvironment", Value::Null).await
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
    on_host_event("giligili.environment", move |value| {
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
                let Platform {
                    tv: _,
                    device_kind: _,
                    smallest_width_dp,
                    report_home,
                    secure_storage,
                    offline,
                    online_audio,
                    background_audio,
                    system_media,
                    audio_disconnect,
                    playback_tuning,
                    caption_drag,
                    flv,
                    system_menu,
                    pip,
                    can_rotate: initial_rotation,
                    incoming,
                    clipboard,
                    fullscreen_input,
                } = platform;
                let tv = device_kind.is_tv();
                let keys = signal(tv);
                let base = policy::reactive_context(device_kind, keys, smallest_width_dp);
                let preferences = signal(client.preferences());
                theme::install(preferences);
                if !tv {
                    theme::local::install(client.clone(), preferences);
                }
                let sidebars = sidebar::Sidebars::new();
                let ui_ctx = computed(move || {
                    let mut ctx = base.get();
                    if !ctx.is_phone() {
                        ctx.sidebars = sidebars.widths(preferences);
                    }
                    ctx
                });
                let can_rotate = signal(!tv && initial_rotation == Some(true));
                if !tv && initial_rotation.is_some() {
                    on_host_event("giligili.canRotate", move |value| {
                        can_rotate.set(value.as_bool() == Some(true));
                    });
                }
                let in_pip = signal(false);
                if pip {
                    on_host_event("giligili.pipMode", move |value| {
                        if let Some(active) = value.as_bool() {
                            in_pip.set(active);
                        }
                    });
                }
                let guard = stored(VisibleClient(client.clone()));
                let visible = computed(|| lifecycle() != Lifecycle::Background);
                effect(move || guard.with(|client| client.0.set_visible(visible.get())));
                let shell = Shell {
                    owner: Owner::current(),
                    initial_page: stored(report_home.then_some("load")),
                    preferences,
                    sidebars,
                    sleep: sleep_timer::Clock::new(),
                    offline,
                    online_audio,
                    background_audio: background_audio && !tv,
                    system_media,
                    audio_disconnect,
                    playback_tuning,
                    caption_drag,
                    flv,
                    system_menu,
                    pip,
                    can_rotate,
                    incoming,
                    clipboard,
                    fullscreen_input,
                    in_pip,
                    client: stored(client),
                    tv,
                    family: ui_ctx.get_untracked().family(),
                    device_kind,
                    ui_ctx,
                    keys,
                    codecs: stored(vec![Codec::Avc]),
                    cdn_sample: stored(None),
                    session: stored(0),
                    secure_storage,
                    identity_epoch: signal(0),
                    cloud: cloud::Cloud::new(),
                    creator_change: signal_with(None, SignalEquals::Never),
                    platform_blocks: stored(Default::default()),
                    block_load: Task::new(),
                    saved: signal_with(None, SignalEquals::Never),
                };
                let recording = computed(move || preferences.with(|p| p.remember()));
                effect(move || {
                    shell.identity_epoch.get();
                    recording.get();
                    shell.cdn_sample.replace(None);
                });
                spawn(async move {
                    if let Ok(Value::Array(available)) =
                        host_call("giligili.codecs", Value::Null).await
                    {
                        shell.codecs.replace(codec_order(&available));
                    }
                });
                shell.observe_cloud();
                page(shell).into_element()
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
fn fixture_storage() -> &'static std::path::Path {
    static ROOT: std::sync::LazyLock<tempfile::TempDir> =
        std::sync::LazyLock::new(|| tempfile::tempdir().unwrap());
    ROOT.path()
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
}
