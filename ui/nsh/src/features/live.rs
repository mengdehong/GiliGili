mod chat;
mod large_screen;
mod phone;
use crate::policy::UiFamily;

use std::{
    num::NonZeroU64,
    rc::Rc,
    time::{Duration, Instant},
};

use mobile_client::live::{self, Playback, Transport};
use serde_json::json;

use super::*;
use crate::features::output::{self, Levels};
use crate::kit::{
    player_chrome::{
        HudAction, ToolEntry, bottom_scrim, floating_pill_button, hud_action, hud_bar_container,
        hud_chip, hud_icon_button, hud_switch, more_tools_key, status_overlay, tools_menu,
        top_scrim,
    },
    sheet::{SheetConfig, adaptive_sheet, sheet_key, sheet_row},
};
use crate::tokens::TypeScale;

const AUDIO_OUTPUT_FALLBACK: &str = "音频输出设备暂不可用，请检查输出设备后重试。";

#[derive(Default, Clone, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawStatus {
    id: i64,
    phase: String,
    requested: bool,
    playing: bool,
    foreground: bool,
    first_frame: bool,
    first_frame_ms: i64,
    retries: u32,
    width: u32,
    height: u32,
    error_category: String,
    error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LiveErrorKind {
    AudioOutput,
    Decoder,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum LiveNativePhase {
    Loading,
    Buffering,
    Ready,
    Paused,
    Ended,
    Error {
        kind: LiveErrorKind,
        message: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LiveStatus {
    id: i64,
    phase: LiveNativePhase,
    requested: bool,
    playing: bool,
    foreground: bool,
    first_frame: bool,
    first_frame_ms: i64,
    retries: u32,
    width: u32,
    height: u32,
}

impl From<RawStatus> for LiveStatus {
    fn from(raw: RawStatus) -> Self {
        let phase = match raw.phase.as_str() {
            "error" => LiveNativePhase::Error {
                kind: match raw.error_category.as_str() {
                    "audio_output" => LiveErrorKind::AudioOutput,
                    "decoder" => LiveErrorKind::Decoder,
                    _ => LiveErrorKind::Other,
                },
                message: raw.error,
            },
            "ended" => LiveNativePhase::Ended,
            "paused" => LiveNativePhase::Paused,
            "buffering" => LiveNativePhase::Buffering,
            "ready" => LiveNativePhase::Ready,
            _ => LiveNativePhase::Loading,
        };
        Self {
            id: raw.id,
            phase,
            requested: raw.requested,
            playing: raw.playing,
            foreground: raw.foreground,
            first_frame: raw.first_frame,
            first_frame_ms: raw.first_frame_ms,
            retries: raw.retries,
            width: raw.width,
            height: raw.height,
        }
    }
}

impl LiveStatus {
    fn initial(id: i64, play: bool) -> Self {
        Self {
            id,
            phase: if play {
                LiveNativePhase::Loading
            } else {
                LiveNativePhase::Paused
            },
            requested: play,
            playing: false,
            foreground: false,
            first_frame: false,
            first_frame_ms: 0,
            retries: 0,
            width: 0,
            height: 0,
        }
    }

    #[cfg(test)]
    fn is_audio_output_error(&self) -> bool {
        matches!(
            self.phase,
            LiveNativePhase::Error {
                kind: LiveErrorKind::AudioOutput,
                ..
            }
        )
    }

    fn is_error(&self) -> bool {
        matches!(self.phase, LiveNativePhase::Error { .. })
    }

    fn phase_label(&self) -> &'static str {
        match self.phase {
            LiveNativePhase::Loading => "loading",
            LiveNativePhase::Buffering => "buffering",
            LiveNativePhase::Ready => "ready",
            LiveNativePhase::Paused => "paused",
            LiveNativePhase::Ended => "ended",
            LiveNativePhase::Error { .. } => "error",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RouteOrigin {
    Automatic,
    AutoFlvFallback,
    Manual,
}

#[derive(Clone)]
enum LiveStreamState {
    Loading {
        pause_on_open: bool,
        preferred_transport: Option<Transport>,
    },
    Active {
        session_id: i64,
        playback: Rc<Playback>,
        transport: Transport,
        line: usize,
        origin: RouteOrigin,
        status: LiveStatus,
    },
    Failed {
        playback: Option<Rc<Playback>>,
        transport: Option<Transport>,
        line: usize,
        origin: RouteOrigin,
        message: String,
    },
}

impl PartialEq for LiveStreamState {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Loading {
                    pause_on_open: a,
                    preferred_transport: at,
                },
                Self::Loading {
                    pause_on_open: b,
                    preferred_transport: bt,
                },
            ) => a == b && at == bt,
            (
                Self::Active {
                    session_id: aid,
                    playback: ap,
                    transport: at,
                    line: al,
                    origin: ao,
                    status: as_,
                },
                Self::Active {
                    session_id: bid,
                    playback: bp,
                    transport: bt,
                    line: bl,
                    origin: bo,
                    status: bs,
                },
            ) => aid == bid && Rc::ptr_eq(ap, bp) && at == bt && al == bl && ao == bo && as_ == bs,
            (
                Self::Failed {
                    playback: ap,
                    transport: at,
                    line: al,
                    origin: ao,
                    message: am,
                },
                Self::Failed {
                    playback: bp,
                    transport: bt,
                    line: bl,
                    origin: bo,
                    message: bm,
                },
            ) => {
                let same_playback = match (ap, bp) {
                    (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                    (None, None) => true,
                    (Some(_), None) | (None, Some(_)) => false,
                };
                same_playback && at == bt && al == bl && ao == bo && am == bm
            }
            _ => false,
        }
    }
}

impl LiveStreamState {
    fn loading(preferred_transport: Option<Transport>) -> Self {
        Self::Loading {
            pause_on_open: false,
            preferred_transport,
        }
    }

    fn is_loading(&self) -> bool {
        matches!(self, Self::Loading { .. })
    }

    fn is_failed(&self) -> bool {
        matches!(self, Self::Failed { .. })
    }

    fn error_message(&self) -> Option<String> {
        match self {
            Self::Failed { message, .. } => Some(message.clone()),
            Self::Loading { .. } | Self::Active { .. } => None,
        }
    }

    fn playback(&self) -> Option<Rc<Playback>> {
        match self {
            Self::Loading { .. } => None,
            Self::Active { playback, .. } => Some(playback.clone()),
            Self::Failed { playback, .. } => playback.clone(),
        }
    }

    fn session_id(&self) -> Option<i64> {
        match self {
            Self::Active { session_id, .. } => Some(*session_id),
            Self::Loading { .. } | Self::Failed { .. } => None,
        }
    }

    fn transport(&self) -> Option<Transport> {
        match self {
            Self::Loading {
                preferred_transport,
                ..
            } => *preferred_transport,
            Self::Active { transport, .. } => Some(*transport),
            Self::Failed { transport, .. } => *transport,
        }
    }

    fn line(&self) -> usize {
        match self {
            Self::Loading { .. } => 0,
            Self::Active { line, .. } | Self::Failed { line, .. } => *line,
        }
    }

    fn status(&self) -> Option<&LiveStatus> {
        match self {
            Self::Active { status, .. } => Some(status),
            Self::Loading { .. } | Self::Failed { .. } => None,
        }
    }

    fn is_playing(&self) -> bool {
        self.status().is_some_and(|s| s.playing)
    }

    fn is_ended(&self) -> bool {
        self.status()
            .is_some_and(|s| matches!(s.phase, LiveNativePhase::Ended))
    }

    fn play_active(&self) -> bool {
        self.status()
            .is_some_and(|s| s.requested && !matches!(s.phase, LiveNativePhase::Ended))
    }

    fn should_play_on_switch(&self) -> bool {
        match self {
            Self::Failed { .. } => true,
            Self::Active { status, .. } => status.requested || status.is_error(),
            Self::Loading { pause_on_open, .. } => !pause_on_open,
        }
    }

    fn can_auto_fallback_flv(&self, flv_supported: bool) -> bool {
        match self {
            Self::Active {
                playback,
                transport: Transport::Hls,
                origin: RouteOrigin::Automatic,
                ..
            } => flv_supported && playback.transports().contains(&Transport::Flv),
            Self::Active { .. } | Self::Loading { .. } | Self::Failed { .. } => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LiveMenuKind {
    Quality,
    Volume,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LiveOverlay {
    None,
    Locked,
    SleepTimer,
    Statistics,
    ChatTranscript,
    MoreTools,
    Menu {
        kind: LiveMenuKind,
        parent: Option<MoreAction>,
    },
}

impl LiveOverlay {
    fn blocks_shortcuts(self) -> bool {
        match self {
            Self::None | Self::Locked | Self::Statistics => false,
            Self::SleepTimer | Self::ChatTranscript | Self::MoreTools | Self::Menu { .. } => true,
        }
    }

    fn blocks_wheel(self) -> bool {
        match self {
            Self::None => false,
            Self::Locked
            | Self::SleepTimer
            | Self::Statistics
            | Self::ChatTranscript
            | Self::MoreTools
            | Self::Menu { .. } => true,
        }
    }

    fn blocks_auto_hide(self) -> bool {
        match self {
            Self::None => false,
            Self::Locked
            | Self::SleepTimer
            | Self::Statistics
            | Self::ChatTranscript
            | Self::MoreTools
            | Self::Menu { .. } => true,
        }
    }

    fn blocks_downgrade(self) -> bool {
        match self {
            Self::Menu { .. } | Self::MoreTools => true,
            Self::None
            | Self::Locked
            | Self::SleepTimer
            | Self::Statistics
            | Self::ChatTranscript => false,
        }
    }

    fn allows_hud(self, use_popover: bool) -> bool {
        match self {
            Self::None => true,
            Self::MoreTools | Self::Menu { .. } => use_popover,
            Self::Locked | Self::SleepTimer | Self::Statistics | Self::ChatTranscript => false,
        }
    }

    fn shows_chat_preview(self) -> bool {
        match self {
            Self::None => true,
            Self::Locked
            | Self::SleepTimer
            | Self::Statistics
            | Self::ChatTranscript
            | Self::MoreTools
            | Self::Menu { .. } => false,
        }
    }

    fn repeat_step_keys(self) -> bool {
        match self {
            Self::None | Self::Locked => true,
            Self::SleepTimer
            | Self::Statistics
            | Self::ChatTranscript
            | Self::MoreTools
            | Self::Menu { .. } => false,
        }
    }

    fn dismisses_on_background_or_pip(self) -> bool {
        match self {
            Self::MoreTools | Self::SleepTimer => true,
            Self::None
            | Self::Locked
            | Self::Statistics
            | Self::ChatTranscript
            | Self::Menu { .. } => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Setting {
    Automatic,
    Volume(u16),
    Quality(u32),
    Format(Transport, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MoreAction {
    Navigate(Tool),
    Quality,
    Sound,
    ChatToggle,
    ChatTranscript,
    Refresh,
    Statistics,
    Timer,
    Picture,
    Lock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    Previous,
    Play,
    Next,
    Sound,
    Quality,
    Chat,
    More,
    Refresh,
    Statistics,
    Timer,
    Picture,
    Rotate,
    Lock,
}

impl Tool {
    fn in_bar(self) -> bool {
        !matches!(self, Self::Picture | Self::Rotate | Self::Lock)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QualityState {
    Committed(live::Quality),
    Downgrading {
        committed: live::Quality,
        target: live::Quality,
        session: i64,
        previous_quality: u32,
    },
}

impl QualityState {
    fn new(policy: live::Quality) -> Self {
        Self::Committed(policy)
    }

    fn committed(self) -> live::Quality {
        match self {
            Self::Committed(policy)
            | Self::Downgrading {
                committed: policy, ..
            } => policy,
        }
    }

    fn pending_target(self) -> Option<live::Quality> {
        match self {
            Self::Committed(_) => None,
            Self::Downgrading { target, .. } => Some(target),
        }
    }

    fn set(&mut self, policy: live::Quality) {
        *self = Self::Committed(policy);
    }

    fn cancel_downgrade(&mut self) {
        *self = Self::Committed(self.committed());
    }

    fn grace(&mut self, now: Instant) -> Option<Duration> {
        match self {
            Self::Committed(policy) => policy.grace(now),
            Self::Downgrading { .. } => None,
        }
    }

    fn begin_downgrade(&mut self, session: i64, stream: &Playback) -> Option<live::Quality> {
        let Self::Committed(committed) = *self else {
            return None;
        };
        let target = committed.lower(stream)?;
        *self = Self::Downgrading {
            committed,
            target,
            session,
            previous_quality: stream.quality(),
        };
        self.pending_target()
    }

    fn finish_downgrade<T>(
        &mut self,
        session: i64,
        allow_commit: bool,
        candidate: Option<(T, live::Quality, u32)>,
    ) -> Option<T> {
        let Self::Downgrading {
            committed,
            session: pending_session,
            previous_quality,
            ..
        } = *self
        else {
            return None;
        };
        if pending_session != session {
            return None;
        }
        if !allow_commit {
            *self = Self::Committed(committed);
            return None;
        }
        let Some((resolved, next_policy, next_quality)) = candidate else {
            *self = Self::Committed(committed);
            return None;
        };
        if next_quality >= previous_quality {
            *self = Self::Committed(committed);
            return None;
        }
        *self = Self::Committed(next_policy);
        Some(resolved)
    }
}

#[derive(Clone, Copy)]
struct Room {
    shell: Shell,
    on_back: Stored<Rc<dyn Fn()>>,
    change: Stored<Rc<dyn Fn(bool)>>,
    room: Signal<NonZeroU64>,
    original: NonZeroU64,
    request: Task,
    stall: Task,
    policy: Stored<QualityState>,
    stream: Signal<LiveStreamState>,
    overlay: Signal<LiveOverlay>,
    title: Signal<String>,
    info: Signal<String>,
    quality: Signal<String>,
    full: Signal<bool>,
    chat: chat::Chat,
    hint: Signal<String>,
    clear_hint: Task,
    levels: Levels,
    statistics: statistics::Statistics,
    sleep_menu: sleep_timer::Menu,
    video: ElementRef,
    source: Signal<Value>,
    tools: Memo<Vec<Tool>>,
    focus: Signal<Tool>,
    lock: control_lock::ControlLock,
    visible: Signal<bool>,
    hide: Task,
    menu_title: Signal<SharedString>,
    quality_button: ElementRef,
    volume_button: ElementRef,
    more_button: ElementRef,
    menu_rows: Stored<Vec<(String, String, bool)>>,
    menu_focus: Signal<usize>,
    menu_list: ElementRef,
    settings: Stored<Vec<Setting>>,
    more_entries: Signal<Vec<ToolEntry>>,
    more_actions: Stored<Vec<Option<MoreAction>>>,
    more_focus: Signal<usize>,
}

pub(super) fn page(
    shell: Shell,
    on_back: impl Fn() + 'static,
    on_leave: impl FnOnce(Rc<dyn Fn()>),
    room: NonZeroU64,
    has_prev: bool,
    has_next: bool,
    change: impl Fn(bool) + 'static,
) -> View {
    let saved = shell.preferences.get_untracked();
    let on_back: Stored<Rc<dyn Fn()>> = stored(Rc::new(on_back));
    let overlay = signal(LiveOverlay::None);
    let r = Room {
        shell,
        on_back,
        change: stored(Rc::new(change)),
        room: signal(room),
        original: room,
        request: Task::new(),
        stall: Task::new(),
        policy: stored(QualityState::new(
            saved
                .live_quality
                .code()
                .map(live::Quality::fixed)
                .unwrap_or_default(),
        )),
        stream: signal(LiveStreamState::loading(None)),
        overlay,
        title: signal("直播间".into()),
        info: signal(String::new()),
        quality: signal("画质".into()),
        full: signal(false),
        chat: chat::Chat::new(shell, overlay),
        hint: signal(String::new()),
        clear_hint: Task::new(),
        levels: Levels::new(saved.muted, None, None),
        statistics: statistics::Statistics::new(shell),
        sleep_menu: sleep_timer::Menu::new(shell, false),
        video: element_ref(),
        source: signal(Value::Null),
        tools: computed(move || {
            let policy = shell.policy();
            let mut list = Vec::with_capacity(10);
            if has_prev {
                list.push(Tool::Previous);
            }
            list.push(Tool::Play);
            if has_next {
                list.push(Tool::Next);
            }
            match shell.family {
                UiFamily::LargeScreen => list.extend([
                    Tool::Refresh,
                    Tool::Chat,
                    Tool::Quality,
                    Tool::Sound,
                    Tool::More,
                ]),
                UiFamily::Phone => {
                    list.extend([Tool::Sound, Tool::Quality, Tool::Chat, Tool::More])
                }
            }
            if !policy.is_tv() {
                if shell.pip {
                    list.push(Tool::Picture);
                }
                if shell.can_rotate.get() {
                    list.push(Tool::Rotate);
                }
                list.push(Tool::Lock);
            }
            list
        }),
        focus: signal(Tool::Play),
        lock: control_lock::ControlLock::new(false),
        visible: signal(true),
        hide: Task::new(),
        quality_button: element_ref(),
        volume_button: element_ref(),
        more_button: element_ref(),
        menu_title: signal(SharedString::from("画质与线路")),
        menu_rows: stored(Vec::new()),
        menu_focus: signal(0),
        menu_list: element_ref(),
        settings: stored(vec![]),
        more_entries: signal(Vec::new()),
        more_actions: stored(Vec::new()),
        more_focus: signal(0),
    };
    shell.sleep.bind(move |_| r.pause_for_timer());
    effect(move || {
        if !shell.can_rotate.get() && r.focus.get_untracked() == Tool::Rotate {
            r.focus.set(Tool::Play);
        }
    });
    effect(move || {
        if r.overlay.get() == LiveOverlay::Locked
            && (r.stream.with(LiveStreamState::is_failed) || shell.in_pip.get())
        {
            untracked(|| r.set_locked(false));
        }
    });
    effect(move || {
        if (lifecycle() == Lifecycle::Background || shell.in_pip.get())
            && r.overlay.get().dismisses_on_background_or_pip()
        {
            untracked(|| r.set_overlay(LiveOverlay::None));
        }
    });
    spawn(async move {
        host_post("giligili.fullscreen", Value::Bool(true));
        r.load(saved.autoplay);
    });
    on_leave(Rc::new(move || r.leave()));
    on_back_press(move || {
        r.back();
        true
    });
    on_host_event("giligili.shortcut", move |event| {
        use ui_model::shortcuts::Shortcut;
        let current_overlay = r.overlay.get_untracked();
        if shell.in_pip.get_untracked()
            || current_overlay.blocks_shortcuts()
            || lifecycle() == Lifecycle::Background
        {
            return;
        }
        let Some(key) = event.as_str() else { return };
        let action = shell
            .preferences
            .with_untracked(|p| p.shortcuts.resolve(key));
        if current_overlay == LiveOverlay::Locked
            && !action.is_some_and(Shortcut::allowed_while_locked)
        {
            r.lock.reveal();
            return;
        }
        match action {
            Some(Shortcut::Stats) if current_overlay == LiveOverlay::Statistics => r.back(),
            _ if current_overlay == LiveOverlay::Statistics => {}
            Some(Shortcut::Fullscreen) if !shell.tv => r.full.update(|v| *v = !*v),
            Some(Shortcut::Lock) => r.activate(Tool::Lock),
            Some(Shortcut::Stats) => r.activate(Tool::Statistics),
            Some(Shortcut::Mute) => r.activate(Tool::Sound),
            Some(Shortcut::Danmaku) => r.activate(Tool::Chat),
            Some(Shortcut::Quality) => r.activate(Tool::Quality),
            Some(Shortcut::RefreshPage) => r.activate(Tool::Refresh),
            Some(Shortcut::Pip) if shell.pip => r.activate(Tool::Picture),
            Some(Shortcut::PreviousEpisode) => r.activate(Tool::Previous),
            Some(Shortcut::NextEpisode) => r.activate(Tool::Next),
            _ => {}
        }
    });
    on_host_event("giligili.key", move |event| {
        if let Some(key) = event.as_str() {
            r.key(step_key(key, r.overlay.get_untracked().repeat_step_keys()));
        }
    });
    r.render()
}

fn format_label(transport: Transport) -> &'static str {
    match transport {
        Transport::Hls => "HLS",
        Transport::Flv => "FLV",
    }
}

impl Room {
    pub(super) fn is_loading(self) -> bool {
        self.stream.with(LiveStreamState::is_loading)
    }

    pub(super) fn error_message(self) -> Option<String> {
        self.stream.with(LiveStreamState::error_message)
    }

    fn set_overlay(self, next: LiveOverlay) {
        let current = self.overlay.get_untracked();
        if current == next {
            return;
        }
        match current {
            LiveOverlay::Locked => self.lock.set(false),
            LiveOverlay::SleepTimer => self.sleep_menu.dismiss(),
            LiveOverlay::Statistics => self.statistics.close(),
            LiveOverlay::None
            | LiveOverlay::ChatTranscript
            | LiveOverlay::MoreTools
            | LiveOverlay::Menu { .. } => {}
        }
        self.overlay.set(next);
        match next {
            LiveOverlay::None => {}
            LiveOverlay::Locked => {
                self.hide.cancel();
                self.levels.clear();
                self.focus.set(Tool::Play);
                self.visible.set(false);
                self.lock.set(true);
            }
            LiveOverlay::SleepTimer => {
                self.hide.cancel();
                self.levels.clear();
                self.sleep_menu.show();
            }
            LiveOverlay::Statistics => {
                self.hide.cancel();
                self.levels.clear();
                self.statistics.open(self.video);
            }
            LiveOverlay::ChatTranscript => {
                self.hide.cancel();
                self.levels.clear();
                self.chat.open();
            }
            LiveOverlay::MoreTools | LiveOverlay::Menu { .. } => {
                self.hide.cancel();
                self.levels.clear();
                if self.use_popover() {
                    self.visible.set(true);
                }
            }
        }
    }

    fn fail_stream(self, message: String) {
        self.stream.update(|state| match state {
            LiveStreamState::Loading {
                preferred_transport,
                ..
            } => {
                *state = LiveStreamState::Failed {
                    playback: None,
                    transport: *preferred_transport,
                    line: 0,
                    origin: RouteOrigin::Automatic,
                    message,
                };
            }
            LiveStreamState::Active {
                playback,
                transport,
                line,
                origin,
                ..
            } => {
                *state = LiveStreamState::Failed {
                    playback: Some(playback.clone()),
                    transport: Some(*transport),
                    line: *line,
                    origin: *origin,
                    message,
                };
            }
            LiveStreamState::Failed {
                message: existing, ..
            } => {
                *existing = message;
            }
        });
    }

    fn pause_for_timer(self) {
        self.set_overlay(LiveOverlay::None);
        self.stall.cancel();
        let active_session = self.stream.with_untracked(LiveStreamState::session_id);
        if active_session.is_none() {
            self.stream.update(|state| {
                if let LiveStreamState::Loading { pause_on_open, .. } = state {
                    *pause_on_open = true;
                }
            });
        } else {
            self.request.cancel();
            self.policy.with(QualityState::cancel_downgrade);
            self.video.command("pause", Value::Null);
        }
        self.notify("定时结束，已暂停".into());
        self.reveal();
    }

    fn timer_done(self, message: Option<String>) {
        if self.overlay.get_untracked() == LiveOverlay::SleepTimer {
            self.set_overlay(LiveOverlay::None);
        }
        self.reveal();
        if let Some(message) = message {
            self.notify(message);
        }
    }

    fn notify(self, message: String) {
        self.hint.set(message);
        self.clear_hint.start(async move {
            timer(Duration::from_secs(4)).await;
            self.hint.set(String::new());
        });
    }

    fn load(self, play: bool) {
        self.load_with_transport(play, self.stream.with_untracked(LiveStreamState::transport));
    }

    fn load_with_transport(self, play: bool, preferred_transport: Option<Transport>) {
        match self.overlay.get_untracked() {
            LiveOverlay::Statistics | LiveOverlay::MoreTools => {
                self.set_overlay(LiveOverlay::None);
            }
            LiveOverlay::None
            | LiveOverlay::Locked
            | LiveOverlay::SleepTimer
            | LiveOverlay::ChatTranscript
            | LiveOverlay::Menu { .. } => {}
        }
        self.levels.clear();
        self.stall.cancel();
        self.policy.with(QualityState::cancel_downgrade);
        let policy = self.policy.with(|state| state.committed());
        self.hide.cancel();
        self.clear_hint.cancel();
        self.hint.set(String::new());
        self.visible.set(true);
        self.stream
            .set(LiveStreamState::loading(preferred_transport));
        self.source.set(Value::Null);
        let room = self.room.get_untracked();
        let shell = self.shell;
        let codecs = shell
            .preferences
            .with_untracked(|p| p.codecs(&shell.codecs.get()));
        let flv = shell.flv;
        shell.load(
            self.request,
            Priority::Playback,
            move |app| live::room(app, room, policy, &codecs, flv),
            move |result| match result {
                Err(e) => {
                    log::warn!("live room unavailable ({})", e.diagnostic());
                    self.fail_stream(describe(&e));
                }
                Ok(data) => {
                    let info = data.info;
                    if !shell.tv {
                        self.chat.anchor(shell, &info);
                    }
                    self.title.set(if info.title.is_empty() {
                        "直播间".into()
                    } else {
                        info.title
                    });
                    self.info.set(
                        [
                            info.area_name,
                            info.popularity.map(|v| format!("{} 人气", number(v))),
                        ]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join("   ·   "),
                    );
                    let Some(catalog) = data.playback else {
                        self.chat.room.set(None);
                        self.fail_stream("主播暂未开播".into());
                        return;
                    };
                    if self.chat.room.get_untracked() != Some(info.id) {
                        self.chat.room.set(Some(info.id));
                    }
                    let actual = catalog.label();
                    self.policy.with(|state| state.set(data.policy));
                    if data.policy.requested() != policy.requested() {
                        self.notify(format!("已选择设备支持的画质 · {actual}"));
                    } else if policy
                        .requested()
                        .is_some_and(|requested| requested != catalog.quality())
                    {
                        self.notify(format!("所选画质不可用，已切至{actual}"));
                    }
                    self.quality.set(actual);
                    let format = preferred_transport
                        .filter(|v| catalog.transports().contains(v))
                        .or_else(|| catalog.preferred(shell.flv));
                    let playback = Rc::new(catalog);
                    match format {
                        Some(format) => {
                            self.start(playback, format, 0, RouteOrigin::Automatic, play)
                        }
                        None => {
                            self.stream.set(LiveStreamState::Failed {
                                playback: Some(playback),
                                transport: None,
                                line: 0,
                                origin: RouteOrigin::Automatic,
                                message: "该画质没有适合此设备的直播线路".into(),
                            });
                        }
                    }
                }
            },
        );
    }

    fn lower_quality(self, id: i64) {
        let shell = self.shell;
        if self.overlay.get_untracked().blocks_downgrade()
            || shell.in_pip.get_untracked()
            || !self.stream.with_untracked(|state| {
                matches!(
                    state,
                    LiveStreamState::Active {
                        session_id,
                        status,
                        ..
                    } if *session_id == id && status.requested && !status.playing
                )
            })
        {
            return;
        }
        let Some(next) = self.stream.with_untracked(|state| {
            let playback = state.playback()?;
            self.policy
                .with(|policy| policy.begin_downgrade(id, playback.as_ref()))
        }) else {
            return;
        };
        let room = self.room.get_untracked();
        let codecs = shell
            .preferences
            .with_untracked(|p| p.codecs(&shell.codecs.get()));
        let flv = shell.flv;
        shell.load(
            self.request,
            Priority::Playback,
            move |app| live::room(app, room, next, &codecs, flv),
            move |result| {
                let allow_commit = !self.overlay.get_untracked().blocks_downgrade()
                    && !shell.in_pip.get_untracked()
                    && self.stream.with_untracked(|state| {
                        matches!(
                            state,
                            LiveStreamState::Active {
                                session_id,
                                status,
                                ..
                            } if *session_id == id && status.requested
                        )
                    });
                let candidate = result.ok().and_then(
                    |live::Room {
                         playback, policy, ..
                     }| {
                        let stream = playback?;
                        let format = stream.preferred(shell.flv)?;
                        let quality = stream.quality();
                        Some(((stream, format), policy, quality))
                    },
                );
                let Some((stream, format)) = self
                    .policy
                    .with(|state| state.finish_downgrade(id, allow_commit, candidate))
                else {
                    return;
                };
                let actual = stream.label();
                self.notify(format!("直播频繁缓冲，已切至{actual}"));
                self.quality.set(actual);
                self.start(Rc::new(stream), format, 0, RouteOrigin::Automatic, true);
            },
        );
    }

    fn start(
        self,
        playback: Rc<Playback>,
        format: Transport,
        line: usize,
        origin: RouteOrigin,
        play: bool,
    ) {
        self.stall.cancel();
        self.policy.with(QualityState::cancel_downgrade);
        let source = playback
            .source(format)
            .ok()
            .and_then(|source| source.prefer_line(line));
        let Some(source) = source else {
            self.stream.set(LiveStreamState::Failed {
                playback: Some(playback),
                transport: Some(format),
                line,
                origin,
                message: "当前线路暂时不可用".into(),
            });
            return;
        };
        let shell = self.shell;
        let id = shell.next_session();
        let paused_while_loading = self.stream.with_untracked(|state| match state {
            LiveStreamState::Loading { pause_on_open, .. } => *pause_on_open,
            LiveStreamState::Active { .. } | LiveStreamState::Failed { .. } => false,
        });
        let play = !paused_while_loading && play;
        if self.overlay.get_untracked() == LiveOverlay::Statistics {
            self.set_overlay(LiveOverlay::None);
        }
        self.stream.set(LiveStreamState::Active {
            session_id: id,
            playback,
            transport: format,
            line,
            origin,
            status: LiveStatus::initial(id, play),
        });
        let mut props = json!({
            "id": id, "video": source.urls, "audio": [], "videoMimeType": source.mime,
            "referer": source.referer, "userAgent": shell.client.get().user_agent(),
            "live": true, "playing": play,
            "muted": self.levels.muted.get_untracked(),
        });
        shell.media_options(&mut props, true, || self.title.get_untracked());
        if shell.can_tune_playback() {
            props["buffer"] = shell.preferences.with_untracked(|p| json!(p.live_buffer));
        }
        self.source.set(props);
        log::info!(
            "live source id={id} format={} quality={}",
            format_label(format),
            source.quality
        );
        self.reveal();
    }

    fn event(self, event: &NativeEvent) {
        if event.name.as_ref() == "statistics" {
            self.statistics.receive(
                &event.data,
                self.stream
                    .with_untracked(LiveStreamState::session_id)
                    .unwrap_or(0),
                false,
                |_| Default::default(),
            );
            return;
        }
        if event.name.as_ref() != "status" {
            return;
        }
        let Ok(raw) = serde_json::from_value::<RawStatus>(event.data.clone()) else {
            return;
        };
        let next = LiveStatus::from(raw);
        let Some((playback, transport, line, origin, old)) =
            self.stream.with_untracked(|state| match state {
                LiveStreamState::Active {
                    session_id,
                    playback,
                    transport,
                    line,
                    origin,
                    status,
                } if *session_id == next.id && next.id != 0 => {
                    Some((playback.clone(), *transport, *line, *origin, status.clone()))
                }
                LiveStreamState::Active { .. }
                | LiveStreamState::Loading { .. }
                | LiveStreamState::Failed { .. } => None,
            })
        else {
            return;
        };
        if next.first_frame && !old.first_frame {
            log::info!(
                "live frame id={} ms={} size={}x{}",
                next.id,
                next.first_frame_ms,
                next.width,
                next.height
            );
        }
        if old.first_frame && old.width == 0 && next.width > 0 {
            log::info!(
                "live size id={} size={}x{}",
                next.id,
                next.width,
                next.height
            );
        }
        if next.phase != old.phase || next.playing != old.playing {
            log::info!(
                "live media id={} {} playing={}",
                next.id,
                next.phase_label(),
                next.playing
            );
        }
        if let LiveNativePhase::Error { kind, ref message } = next.phase {
            match kind {
                LiveErrorKind::AudioOutput => {
                    self.stall.cancel();
                    let msg = message
                        .clone()
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| AUDIO_OUTPUT_FALLBACK.to_owned());
                    self.fail_stream(msg);
                    self.reveal();
                    return;
                }
                LiveErrorKind::Decoder => {
                    if !self.shell.in_pip.get_untracked()
                        && !matches!(self.overlay.get_untracked(), LiveOverlay::Menu { .. })
                        && let Some(lower) = self
                            .policy
                            .with(|state| state.committed().lower(playback.as_ref()))
                    {
                        self.policy.with(|state| state.set(lower));
                        self.load(true);
                        self.notify("无法解码，正在尝试较低画质".into());
                        return;
                    }
                }
                LiveErrorKind::Other => {}
            }
            if !self.shell.in_pip.get_untracked()
                && self
                    .stream
                    .with_untracked(|state| state.can_auto_fallback_flv(self.shell.flv))
            {
                self.start(
                    playback,
                    Transport::Flv,
                    0,
                    RouteOrigin::AutoFlvFallback,
                    old.requested,
                );
                return;
            }
            let msg = message
                .clone()
                .unwrap_or_else(|| "直播加载失败，请切换线路".into());
            self.fail_stream(msg);
            self.reveal();
            return;
        }
        if matches!(next.phase, LiveNativePhase::Ended) {
            self.set_locked(false);
            self.chat.room.set(None);
        }
        let changed = next.playing != old.playing || next.phase != old.phase;
        if changed || !next.requested {
            self.stall.cancel();
        }
        if old.playing
            && next.requested
            && !next.playing
            && matches!(next.phase, LiveNativePhase::Buffering)
            && !self.overlay.get_untracked().blocks_downgrade()
            && !self.shell.in_pip.get_untracked()
            && let Some(delay) = self.policy.with(|state| state.grace(Instant::now()))
        {
            let id = next.id;
            self.stall.start(async move {
                timer(delay).await;
                self.lower_quality(id);
            });
        }
        self.stream.set(LiveStreamState::Active {
            session_id: next.id,
            playback,
            transport,
            line,
            origin,
            status: next,
        });
        if changed {
            self.reveal();
        }
    }

    fn wheel(self, event: &WheelEvent) {
        if self.shell.in_pip.get_untracked()
            || self.overlay.get_untracked().blocks_wheel()
            || !self.stream.with_untracked(|state| {
                state
                    .status()
                    .is_some_and(|s| s.first_frame && s.foreground && !s.is_error())
            })
        {
            return;
        }
        let size = window();
        if let Some(media_core::playback::ScrollAction::Volume(delta)) =
            output::wheel_action(event, [size.width.0, size.height.0])
        {
            self.shell.note_touch_input();
            self.levels.adjust(delta);
        }
    }

    fn open_menu(
        self,
        kind: LiveMenuKind,
        parent: Option<MoreAction>,
        title: &'static str,
        rows: Vec<(String, String, bool)>,
        settings: Vec<Setting>,
    ) {
        let initial = rows.iter().position(|r| r.2).unwrap_or(0);
        self.menu_title.set(SharedString::from(title));
        self.menu_rows.replace(rows);
        self.settings.replace(settings);
        self.menu_focus.set(initial);
        self.set_overlay(LiveOverlay::Menu { kind, parent });
    }

    fn show_sound(self, parent: Option<MoreAction>) {
        let current = self.levels.volume.get_untracked().level;
        let steps = self.levels.choices();
        let rows = steps
            .iter()
            .map(|&v| (Levels::label(v), String::new(), v == current))
            .collect();
        let settings = steps.into_iter().map(Setting::Volume).collect();
        let title = if self.levels.muted.get_untracked() {
            "播放器音量 · 已静音"
        } else {
            "播放器音量"
        };
        self.open_menu(LiveMenuKind::Volume, parent, title, rows, settings);
    }

    fn show_picker(self, parent: Option<MoreAction>) {
        let mut settings = vec![];
        let mut rows = vec![];
        self.stream.with_untracked(|state| {
            if let Some(catalog) = state.playback() {
                let committed = self.policy.with(|policy| policy.committed());
                let active_transport = state.transport();
                let active_line = state.line();
                for (id, label) in catalog.qualities() {
                    settings.push(Setting::Quality(*id));
                    rows.push((
                        label.clone(),
                        "画质".into(),
                        !committed.automatic() && *id == catalog.quality(),
                    ));
                }
                settings.push(Setting::Automatic);
                rows.push(("自动".into(), "画质与兼容性".into(), committed.automatic()));
                for format in catalog.transports() {
                    if format == Transport::Flv && !self.shell.flv {
                        continue;
                    }
                    let Ok(source) = catalog.source(format) else {
                        continue;
                    };
                    for (order, line) in source.lines().into_iter().enumerate() {
                        settings.push(Setting::Format(format, line));
                        rows.push((
                            format!("{}   CDN {}", format_label(format), order + 1),
                            "线路".into(),
                            active_transport == Some(format) && active_line == line,
                        ));
                    }
                }
            }
        });
        if rows.is_empty() {
            self.notify("暂时没有可切换的画质或线路".into());
            return;
        }
        self.open_menu(LiveMenuKind::Quality, parent, "画质与线路", rows, settings);
    }

    fn open_more_tools(self, focus_action: Option<MoreAction>) {
        let shell = self.shell;

        let mut entries = Vec::new();
        let mut actions = Vec::new();
        let mut push = |entry: ToolEntry, act: Option<MoreAction>| {
            entries.push(entry);
            actions.push(act);
        };

        push(
            ToolEntry::submenu(
                "live-more-quality",
                SETTINGS,
                "画质与线路",
                Some(self.quality.get_untracked()),
            ),
            Some(MoreAction::Quality),
        );
        let vol = if self.levels.silent() {
            "静音".into()
        } else {
            format!("{}%", self.levels.volume.get_untracked().level)
        };
        push(
            ToolEntry::submenu(
                "live-more-sound",
                if self.levels.silent() { MUTE } else { SOUND },
                "播放器音量",
                Some(vol),
            ),
            Some(MoreAction::Sound),
        );
        push(
            ToolEntry::toggle(
                "live-more-chat",
                CHAT,
                "直播消息",
                self.chat.enabled.get_untracked(),
            ),
            Some(MoreAction::ChatToggle),
        );
        if self.chat.enabled.get_untracked() && self.expanded() {
            push(
                ToolEntry::action("live-more-transcript", LIST, "最近消息"),
                Some(MoreAction::ChatTranscript),
            );
        }
        push(ToolEntry::divider(), None);
        push(
            ToolEntry::action("live-more-refresh", REFRESH, "重新连接直播"),
            Some(MoreAction::Refresh),
        );
        if shell.pip {
            push(
                ToolEntry::action("live-more-pip", PICTURE, "画中画"),
                Some(MoreAction::Picture),
            );
        }
        push(
            ToolEntry::submenu("live-more-timer", CLOCK, "定时暂停", shell.sleep.summary()),
            Some(MoreAction::Timer),
        );
        push(
            ToolEntry::action("live-more-stats", STATS, "播放统计"),
            Some(MoreAction::Statistics),
        );
        push(
            ToolEntry::action("live-more-lock", tokens::icons::LOCK, "锁定控件"),
            Some(MoreAction::Lock),
        );

        if shell.family == UiFamily::Phone {
            for (tool, id, icon, name) in [
                (Tool::Previous, "live-more-prev", PREV, "上一个直播间"),
                (Tool::Next, "live-more-next", NEXT, "下一个直播间"),
            ] {
                if self.tools.with_untracked(|items| items.contains(&tool)) {
                    push(
                        ToolEntry::action(id, icon, name),
                        Some(MoreAction::Navigate(tool)),
                    )
                }
            }
        }
        if !shell.tv && shell.can_rotate.get_untracked() {
            push(
                ToolEntry::action("live-more-rotate", ROTATE, "旋转屏幕"),
                Some(MoreAction::Navigate(Tool::Rotate)),
            )
        }
        let first = focus_action
            .and_then(|parent| actions.iter().position(|action| *action == Some(parent)))
            .or_else(|| entries.iter().position(ToolEntry::is_focusable))
            .unwrap_or(0);
        self.more_actions.replace(actions);
        self.more_entries.set(entries);
        self.more_focus.set(first);
        self.set_overlay(LiveOverlay::MoreTools);
    }

    fn choose_more(self, index: usize) {
        let Some(Some(action)) = self.more_actions.with(|a| a.get(index).copied()) else {
            return;
        };
        self.set_overlay(LiveOverlay::None);
        self.run_more_action(action);
    }

    fn run_more_action(self, action: MoreAction) {
        let parent = (self.shell.family == UiFamily::LargeScreen).then_some(action);
        match action {
            MoreAction::Navigate(t) => self.activate(t),
            MoreAction::Quality => self.show_picker(parent),
            MoreAction::Sound => self.show_sound(parent),
            MoreAction::ChatToggle => self.activate(Tool::Chat),
            MoreAction::ChatTranscript => self.set_overlay(LiveOverlay::ChatTranscript),
            MoreAction::Refresh => self.activate(Tool::Refresh),
            MoreAction::Statistics => self.activate(Tool::Statistics),
            MoreAction::Timer => self.activate(Tool::Timer),
            MoreAction::Picture => self.activate(Tool::Picture),
            MoreAction::Lock => self.activate(Tool::Lock),
        }
    }

    fn choose(self, index: usize) {
        let Some(setting) = self.settings.with(|s| s.get(index).copied()) else {
            return;
        };
        self.set_overlay(LiveOverlay::None);
        let play = self
            .stream
            .with_untracked(LiveStreamState::should_play_on_switch);
        match setting {
            Setting::Volume(level) => {
                self.levels.set_level(level);
                self.levels.flash_volume();
                self.reveal();
            }
            Setting::Automatic => {
                self.policy
                    .with(|state| state.set(live::Quality::default()));
                self.load_with_transport(play, None);
            }
            Setting::Quality(q) => {
                self.policy.with(|state| state.set(live::Quality::fixed(q)));
                self.load(play);
            }
            Setting::Format(format, line) => {
                self.request.cancel();
                let Some(playback) = self.stream.with_untracked(LiveStreamState::playback) else {
                    self.fail_stream("当前线路暂时不可用".into());
                    return;
                };
                self.policy
                    .with(|state| state.set(live::Quality::fixed(playback.quality())));
                self.start(playback, format, line, RouteOrigin::Manual, play);
            }
        }
    }

    fn set_locked(self, locked: bool) {
        let is_locked = self.overlay.get_untracked() == LiveOverlay::Locked;
        if is_locked == locked {
            return;
        }
        if locked {
            self.set_overlay(LiveOverlay::Locked);
        } else {
            self.set_overlay(LiveOverlay::None);
            self.reveal();
        }
    }

    fn reveal(self) {
        if self.overlay.get_untracked() == LiveOverlay::Locked {
            return;
        }
        self.hide.cancel();
        self.visible.set(true);
        if self.stream.with_untracked(LiveStreamState::is_playing)
            && !self.overlay.get_untracked().blocks_auto_hide()
        {
            self.hide.start(async move {
                timer(Duration::from_millis(3500)).await;
                self.visible.set(false);
                self.focus.set(Tool::Play);
            });
        }
    }

    fn back(self) {
        if self.shell.in_pip.get_untracked() {
            return;
        }
        match self.overlay.get_untracked() {
            LiveOverlay::Locked => self.set_locked(false),
            LiveOverlay::SleepTimer => self.sleep_menu.back(|message| self.timer_done(message)),
            LiveOverlay::Statistics => {
                self.set_overlay(LiveOverlay::None);
                self.reveal();
            }
            LiveOverlay::ChatTranscript => {
                if self.chat.close_popup() {
                    self.reveal();
                } else {
                    self.set_overlay(LiveOverlay::None);
                    self.reveal();
                }
            }
            LiveOverlay::MoreTools => {
                self.set_overlay(LiveOverlay::None);
                self.reveal();
            }
            LiveOverlay::Menu { parent, .. } => {
                if let Some(parent) = parent {
                    self.open_more_tools(Some(parent));
                } else {
                    self.set_overlay(LiveOverlay::None);
                    self.reveal();
                }
            }
            LiveOverlay::None => {
                if self.chat.close_popup() {
                    self.reveal();
                } else if self.full.get_untracked() {
                    self.full.set(false);
                    self.reveal();
                } else {
                    if self.room.get_untracked() != self.original {
                        self.switch_room(self.original);
                        return;
                    }
                    self.leave();
                    self.on_back.with(|f| f());
                }
            }
        }
    }

    fn leave(self) {
        self.request.cancel();
        self.policy.with(QualityState::cancel_downgrade);
        self.stall.cancel();
        self.hide.cancel();
        self.clear_hint.cancel();
        self.chat.room.set(None);
        self.levels.clear();
        self.set_overlay(LiveOverlay::None);
        self.video.command("stop", Value::Null);
        self.source.set(Value::Null);
        host_post("giligili.fullscreen", Value::Bool(false));
    }

    fn activate(self, tool: Tool) {
        self.reveal();
        match tool {
            Tool::Rotate => self
                .shell
                .rotate_screen(move || self.notify("当前窗口无法旋转".into())),
            Tool::Lock => self.set_locked(self.overlay.get_untracked() != LiveOverlay::Locked),
            Tool::Previous => self.change.with(|change| change(false)),
            Tool::Next => self.change.with(|change| change(true)),
            Tool::Play
                if self
                    .stream
                    .with_untracked(|state| state.is_failed() || state.is_ended()) =>
            {
                self.load(true)
            }
            Tool::Play => self.video.command("toggle", Value::Null),
            Tool::Sound => {
                if let Some(mute) = self.levels.toggle() {
                    self.video.command("mute", Value::Bool(mute));
                }
                self.levels.flash_volume();
            }
            Tool::Quality => self.show_picker(None),
            Tool::More => self.open_more_tools(None),
            Tool::Timer => self.set_overlay(LiveOverlay::SleepTimer),
            Tool::Statistics => {
                if self
                    .stream
                    .with_untracked(LiveStreamState::session_id)
                    .is_none()
                {
                    self.notify("正在获取片源".into());
                    return;
                }
                self.set_overlay(LiveOverlay::Statistics);
            }
            Tool::Refresh => self.load(true),
            Tool::Chat => {
                self.chat.enabled.update(|enabled| *enabled = !*enabled);
            }
            Tool::Picture
                if !self.stream.with_untracked(|state| {
                    state.status().is_some_and(|s| s.playing && s.first_frame)
                }) =>
            {
                self.notify("开始播放后可进入画中画".into())
            }
            Tool::Picture => self
                .shell
                .picture_in_picture(move || self.notify("暂时无法进入画中画".into())),
        }
    }

    fn key(self, key: &str) {
        if self.shell.in_pip.get_untracked() {
            return;
        }
        self.shell.note_key_event(key);
        match self.overlay.get_untracked() {
            LiveOverlay::Locked => {
                if !self.lock.intercept(key, || self.set_locked(false)) {
                    match key {
                        "toggle" => self.activate(Tool::Play),
                        "play" | "pause" => self.video.command(key, Value::Null),
                        _ => {}
                    }
                }
            }
            LiveOverlay::SleepTimer => {
                self.sleep_menu.key(key, |message| self.timer_done(message));
            }
            LiveOverlay::Statistics => {
                self.statistics.key(key, move || self.back());
            }
            LiveOverlay::ChatTranscript => {
                if key == "back" && self.chat.close_popup() {
                    return;
                }
                self.chat.key(key, || {
                    self.set_overlay(LiveOverlay::None);
                    self.reveal();
                });
            }
            LiveOverlay::MoreTools => {
                let entries = self.more_entries.get_untracked();
                more_tools_key(
                    key,
                    &entries,
                    self.more_focus,
                    || {
                        self.set_overlay(LiveOverlay::None);
                        self.reveal();
                    },
                    |i| self.choose_more(i),
                );
            }
            LiveOverlay::Menu { kind, .. } => {
                if (self.use_popover() || !self.shell.tv) && kind == LiveMenuKind::Volume {
                    match key {
                        "left" | "right" => {
                            let current = self.levels.volume.get_untracked().level;
                            self.levels.set_level(if key == "left" {
                                current.saturating_sub(5)
                            } else {
                                (current + 5).min(100)
                            });
                        }
                        "ok" | "menu" | "back" => self.back(),
                        _ => {}
                    }
                    return;
                }
                let count = self.menu_rows.with(|r| r.len());
                if sheet_key(
                    key,
                    self.menu_focus,
                    count,
                    || self.back(),
                    |i| self.choose(i),
                ) {
                    let next = self.menu_focus.get_untracked();
                    self.menu_list
                        .scroll_to_index(next as u32, Percentage(0.5), px(0.), false);
                }
            }
            LiveOverlay::None => match key {
                "back" => self.back(),
                "menu"
                    if self.visible.get_untracked()
                        && self.focus.get_untracked() == Tool::Sound =>
                {
                    self.show_sound(None)
                }
                "menu" => self.open_more_tools(None),
                "pageDown" | "down" => self.change.with(|change| change(true)),
                "pageUp" | "up" => self.change.with(|change| change(false)),
                "left" | "right" => {
                    let current = self.focus.get_untracked();
                    self.focus.set(self.tools.with_untracked(|tools| {
                        let index = tools.iter().position(|t| *t == current).unwrap_or(0);
                        tools[if key == "left" {
                            index.saturating_sub(1)
                        } else {
                            (index + 1).min(tools.len() - 1)
                        }]
                    }));
                    self.reveal();
                }
                "ok" if !self.visible.get_untracked() => self.reveal(),
                "ok" => self.activate(self.focus.get_untracked()),
                "toggle" => self.activate(Tool::Play),
                "play" if self.stream.with_untracked(LiveStreamState::is_failed) => self.load(true),
                "play" | "pause" => self.video.command(key, Value::Null),
                _ => {}
            },
        }
    }

    fn status_message(self) -> String {
        if self.is_loading() {
            return "正在打开直播间…".into();
        }
        let hint = self.hint.get();
        if !hint.is_empty() {
            return hint;
        }
        self.stream.with(|state| match state {
            LiveStreamState::Loading { .. } | LiveStreamState::Failed { .. } => String::new(),
            LiveStreamState::Active {
                transport, status, ..
            } => match status.phase {
                LiveNativePhase::Paused => "已暂停，继续播放将回到直播".into(),
                LiveNativePhase::Ended => "直播已结束".into(),
                LiveNativePhase::Buffering => "正在缓冲…".into(),
                LiveNativePhase::Loading
                | LiveNativePhase::Ready
                | LiveNativePhase::Error { .. } => {
                    if !status.first_frame && status.retries > 0 {
                        format!("正在连接备用线路 · 第 {} 次", status.retries)
                    } else if !status.first_frame && *transport == Transport::Flv {
                        "正在连接 FLV 直播…".into()
                    } else if !status.first_frame {
                        "正在连接直播…".into()
                    } else {
                        String::new()
                    }
                }
            },
        })
    }

    fn control(self, tool: Tool) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focus.get() == tool && self.overlay.get() == LiveOverlay::None;
        let press = move || {
            self.shell.note_touch_input();
            self.focus.set(tool);
            if self.use_popover() {
                match (tool, self.overlay.get_untracked()) {
                    (
                        Tool::Sound,
                        LiveOverlay::Menu {
                            kind: LiveMenuKind::Volume,
                            ..
                        },
                    )
                    | (Tool::More, LiveOverlay::MoreTools)
                    | (
                        Tool::Quality,
                        LiveOverlay::Menu {
                            kind: LiveMenuKind::Quality,
                            ..
                        },
                    ) => {
                        self.back();
                        return;
                    }
                    _ => {}
                }
            }
            if tool == Tool::Sound && !self.shell.tv {
                self.show_sound(None);
            } else {
                self.activate(tool);
            }
        };
        match tool {
            Tool::Lock => {
                floating_pill_button(ctx, tokens::icons::LOCK, "锁定控件", focused, press)
                    .test_id("lock-controls")
                    .into_element()
            }
            Tool::Rotate => floating_pill_button(ctx, ROTATE, "旋转屏幕", focused, press)
                .test_id("rotate-screen")
                .into_element(),
            Tool::Previous => {
                hud_icon_button(ctx, PREV, "上一个直播间", focused, || false, press).into_element()
            }
            Tool::Next => {
                hud_icon_button(ctx, NEXT, "下一个直播间", focused, || false, press).into_element()
            }
            Tool::Refresh => hud_icon_button(ctx, REFRESH, "重新连接", focused, || false, press)
                .test_id("live-refresh")
                .into_element(),
            Tool::Chat => hud_switch(
                ctx,
                || HudAction::new(CHAT, "直播消息"),
                focused,
                move || self.chat.enabled.get(),
                press,
            )
            .test_id("live-chat-toggle")
            .into_element(),
            Tool::Timer => hud_icon_button(
                ctx,
                CLOCK,
                "定时暂停",
                focused,
                move || self.shell.sleep.active(),
                press,
            )
            .test_id("live-timer")
            .into_element(),
            Tool::Statistics => hud_icon_button(ctx, STATS, "播放统计", focused, || false, press)
                .test_id("live-statistics")
                .into_element(),
            Tool::Picture => hud_icon_button(ctx, PICTURE, "画中画", focused, || false, press)
                .test_id("live-pip")
                .into_element(),
            Tool::More => hud_icon_button(
                ctx,
                SETTINGS,
                "更多工具",
                focused,
                move || self.overlay.get() == LiveOverlay::MoreTools,
                press,
            )
            .element_ref(&self.more_button)
            .test_id("live-more")
            .into_element(),
            Tool::Play => {
                let playing = computed(move || self.stream.with(LiveStreamState::play_active));
                hud_action(
                    ctx,
                    move || {
                        if playing.get() {
                            HudAction::new(PAUSE, "暂停直播")
                        } else {
                            HudAction::new(PLAY, "回到直播")
                        }
                    },
                    focused,
                    || false,
                    press,
                )
                .bind_test_id(move || {
                    if playing.get() {
                        "live-pause".to_owned()
                    } else {
                        "live-play".to_owned()
                    }
                })
                .into_element()
            }
            Tool::Sound => {
                let muted = computed(move || self.levels.silent());
                hud_switch(
                    ctx,
                    move || HudAction::audio(muted.get()),
                    focused,
                    move || muted.get(),
                    press,
                )
                .bind_test_id(move || {
                    if muted.get() {
                        "live-unmute".to_owned()
                    } else {
                        "live-mute".to_owned()
                    }
                })
                .element_ref(&self.volume_button)
                .on_long_press(move || self.activate(Tool::Sound))
                .into_element()
            }
            Tool::Quality => hud_chip(ctx, move || self.quality.get(), focused, || false, press)
                .max_w(move || px(if ctx.get().is_tv() { 144. } else { 92. }))
                .element_ref(&self.quality_button)
                .test_id("live-quality")
                .into_element(),
        }
    }

    fn menu_sheet(self, kind: LiveMenuKind, parent: Option<MoreAction>) -> View {
        let ctx = self.shell.ui_ctx;
        let title = self.menu_title.get_untracked();
        let rows = self.menu_rows;
        let popup = self.use_popover();
        let has_parent = parent.is_some();
        if (popup || !self.shell.tv) && kind == LiveMenuKind::Volume {
            let slider = crate::kit::sheet::percent_slider(
                ctx,
                "播放器音量",
                move || self.levels.volume.get().level,
                || true,
                move |v| {
                    self.shell.note_touch_input();
                    self.levels.set_level(v);
                },
            )
            .test_id("live-volume");
            if self.shell.tv {
                return self.menu_popover(title, self.volume_button, 2, kind, has_parent, slider);
            }
            let body = view().child(slider).child(crate::kit::sheet::option_row(
                ctx,
                None,
                "静音",
                "",
                || false,
                move || self.levels.silent(),
                false,
                || true,
                move || {
                    self.shell.note_touch_input();
                    self.activate(Tool::Sound);
                },
            ));
            return if popup {
                self.menu_popover(title, self.volume_button, 3, kind, has_parent, body)
            } else {
                adaptive_sheet(
                    ctx,
                    SheetConfig::new("live-options", title).translucent(),
                    move || self.back(),
                    body,
                )
            };
        }
        let body = list(rows.with(|r| r.len()), move |at| {
            let entry = move || rows.with(|r| r.get(at.index()).cloned());
            let detail =
                entry().and_then(|(_, d, _)| (!d.is_empty()).then(|| SharedString::from(d)));
            if !self.shell.tv {
                let first_format = move || {
                    self.settings.with(|v| {
                        matches!(v.get(at.index()), Some(Setting::Format(..)))
                            && !matches!(
                                v.get(at.index().saturating_sub(1)),
                                Some(Setting::Format(..))
                            )
                    })
                };
                return crate::kit::sheet::styled_row(
                    ctx,
                    None,
                    move || entry().map_or_else(String::new, |e| e.0),
                    move || {
                        if first_format() {
                            "线路"
                        } else if at.index() == 0 {
                            "画质"
                        } else {
                            ""
                        }
                    },
                    move || self.menu_focus.get() == at.index(),
                    move || entry().is_some_and(|e| e.2),
                    false,
                    || true,
                    move || {
                        self.shell.note_touch_input();
                        self.choose(at.index());
                    },
                    true,
                    false,
                )
                .when(popup, |v| {
                    v.h(px(36.)).min_h(|| px(36.)).px(px(6.)).gap(px(6.))
                })
                .child(when(first_format, move || {
                    view()
                        .absolute()
                        .top(px(0.))
                        .left(px(0.))
                        .right(px(0.))
                        .h(move || px(1. / pixel_ratio().max(1.)))
                        .bg(tokens::hairline_strong)
                }));
            }
            sheet_row(
                ctx,
                None,
                move || entry().map_or_else(String::new, |(t, _, _)| t),
                detail,
                move || self.menu_focus.get() == at.index(),
                move || entry().is_some_and(|(_, _, c)| c),
                false,
                true,
                move || {
                    self.shell.note_touch_input();
                    self.choose(at.index());
                },
            )
        })
        .flex_1()
        .element_ref(&self.menu_list)
        .initial_scroll_index(if self.shell.tv {
            self.menu_focus.get_untracked()
        } else {
            0
        })
        .content_padding(px(if popup { 0. } else { 8. }))
        .estimated_item_size(px(if popup && !self.shell.tv {
            36.
        } else {
            ctx.get_untracked().sheet_row_height()
        }));

        if popup {
            self.menu_popover(
                title,
                self.quality_button,
                rows.with(|r| r.len()) + 1,
                kind,
                has_parent,
                body,
            )
        } else {
            let mut config = SheetConfig::new("live-options", title).translucent();
            if has_parent {
                config = config.with_back();
            }
            adaptive_sheet(ctx, config, move || self.back(), body)
        }
    }

    fn switch_room(self, id: NonZeroU64) {
        self.chat.reset();
        self.room.set(id);
        self.video.command("stop", Value::Null);
        self.title.set("直播间".into());
        self.info.set(String::new());
        self.load_with_transport(true, None);
    }

    fn dock(self) -> Option<f32> {
        let ctx = self.shell.ui_ctx.get();
        ui_nsh_widgets::live::sidebar(
            ctx.safe_width(),
            self.shell.family == UiFamily::LargeScreen && ctx.is_landscape(),
        )
    }

    fn split(self) -> bool {
        self.dock().is_some()
    }

    fn expanded(self) -> bool {
        let ctx = self.shell.ui_ctx.get();
        self.shell.tv
            || self.full.get()
            || self.shell.in_pip.get()
            || self.overlay.get() == LiveOverlay::Locked
            || (!self.split()
                && ctx.safe_height() < 420.
                && keyboard_height().0 <= ctx.safe_area.bottom)
    }

    fn sidebar(self) -> f32 {
        if !self.expanded() && self.split() {
            self.dock().unwrap_or_default()
        } else {
            0.
        }
    }

    fn stage_height(self) -> f32 {
        let ctx = self.shell.ui_ctx.get();
        if self.expanded() || self.split() {
            ctx.viewport.height.0
        } else {
            (ctx.safe_width() * 9. / 16.).min(ctx.safe_height() * 0.55) + ctx.safe_area.top
        }
    }

    fn expand_button(self) -> View {
        hud_action(
            self.shell.ui_ctx,
            move || {
                if self.full.get() {
                    HudAction::new(SMALL, "退出全屏")
                } else {
                    HudAction::new(BIG, "全屏")
                }
            },
            || false,
            || false,
            move || {
                self.shell.note_touch_input();
                self.full.update(|v| *v = !*v);
                self.reveal();
            },
        )
        .test_id("live-fullscreen")
    }

    fn render(self) -> View {
        let ctx = self.shell.ui_ctx;
        crate::kit::transition::page(self.shell.ui_ctx)
            .absolute()
            .inset_0()
            .bg(rgb(tokens::player::CANVAS))
            .test_id("live-room")
            .child(
                view()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .right(move || px(self.sidebar()))
                    .h(move || px(self.stage_height()))
                    .child(
                        native("giligili.video")
                            .test_id("live-player")
                            .prop("volume", move || json!(self.levels.volume.get().fraction()))
                            .element_ref(&self.video)
                            .absolute()
                            .inset_0()
                            .prop("source", self.source)
                            .on_native_event(move |e: &NativeEvent| self.event(e)),
                    )
                    .child(when(
                        move || !self.shell.in_pip.get(),
                        move || {
                            when(
                                move || self.overlay.get() == LiveOverlay::Locked,
                                move || self.lock.layer(self.shell, move || self.set_locked(false)),
                            )
                            .otherwise(move || self.chrome())
                        },
                    )),
            )
            .child(when(
                move || !self.expanded() && self.overlay.get() != LiveOverlay::Locked,
                move || self.chat.panel(self, false),
            ))
            .child(when(
                move || !self.shell.in_pip.get() && self.overlay.get() != LiveOverlay::Locked,
                move || {
                    view()
                        .absolute()
                        .inset_0()
                        .pointer_events(PointerEvents::BoxNone)
                        .child(dynamic(move || match self.overlay.get() {
                            LiveOverlay::None | LiveOverlay::Locked => None,
                            LiveOverlay::MoreTools => Some(
                                tools_menu(
                                    ctx,
                                    "直播工具",
                                    self.use_popover().then_some(self.more_button),
                                    signal(Vec::new()),
                                    self.more_entries,
                                    self.more_focus,
                                    move || {
                                        self.set_overlay(LiveOverlay::None);
                                        self.reveal();
                                    },
                                    |_| {},
                                    move |i| self.choose_more(i),
                                )
                                .into_element(),
                            ),
                            LiveOverlay::Menu { kind, parent } => {
                                Some(self.menu_sheet(kind, parent).into_element())
                            }
                            LiveOverlay::ChatTranscript => Some(if self.shell.tv {
                                self.chat
                                    .transcript(ctx, move || {
                                        self.set_overlay(LiveOverlay::None);
                                        self.reveal();
                                    })
                                    .into_element()
                            } else {
                                self.chat.panel(self, true).into_element()
                            }),
                            LiveOverlay::SleepTimer => Some(
                                self.sleep_menu
                                    .layer(move |message| self.timer_done(message))
                                    .into_element(),
                            ),
                            LiveOverlay::Statistics => Some(
                                self.statistics
                                    .panel(ctx, false, move || self.back())
                                    .into_element(),
                            ),
                        }))
                },
            ))
    }

    fn stream_info(self) -> Text {
        let ctx = self.shell.ui_ctx;
        text(move || {
            self.stream
                .with(|state| {
                    let format = state.transport()?;
                    let label = format_label(format);
                    Some(match state.status() {
                        Some(s) if s.width > 0 && s.height > 0 => {
                            format!("{label} · {} × {}", s.width, s.height)
                        }
                        _ => label.to_owned(),
                    })
                })
                .unwrap_or_default()
        })
        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
        .text_color(rgb(tokens::player::MUTED))
        .number_of_lines(1)
    }

    fn chrome(self) -> View {
        let ctx = self.shell.ui_ctx;
        let message = computed(move || self.status_message());
        view()
            .absolute()
            .inset_0()
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .test_id("live-stage")
                    .on_wheel(move |e: &WheelEvent| self.wheel(e))
                    .on_context_menu(move |_: &ContextMenuEvent| {
                        if self.overlay.get_untracked() != LiveOverlay::Locked
                            && !self.shell.in_pip.get_untracked()
                        {
                            self.shell.note_touch_input();
                            self.open_more_tools(None);
                        }
                    })
                    .on_press(move |e: &PressEvent| {
                        self.shell.note_touch_input();
                        if e.clicks == 2 {
                            self.activate(Tool::Play);
                        } else if self.visible.get_untracked()
                            && self.stream.with_untracked(LiveStreamState::is_playing)
                        {
                            self.hide.cancel();
                            self.visible.set(false);
                        } else {
                            self.reveal();
                        }
                    })
                    .child(when(
                        move || {
                            !self.stream.with(LiveStreamState::is_failed)
                                && !message.get().is_empty()
                        },
                        move || {
                            view()
                                .px(px(tokens::space::LG))
                                .py(px(tokens::space::SM + 2.))
                                .bg(tokens::player::floating_btn_bg())
                                .border_1()
                                .border_color(tokens::hairline_strong)
                                .rounded_full()
                                .child(
                                    text(move || message.get())
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance).body)
                                        })
                                        .text_color(rgb(tokens::player::INK))
                                        .number_of_lines(2),
                                )
                        },
                    )),
            )
            .child(dynamic(move || {
                let err = self.error_message()?;
                Some(status_overlay(
                    ctx,
                    err,
                    Some("重试"),
                    Some(Rc::new(move || self.load(true))),
                ))
            }))
            .child(when(
                move || {
                    self.expanded()
                        && self.chat.enabled.get()
                        && self.chat.room.get().is_some()
                        && self.overlay.get().shows_chat_preview()
                },
                move || {
                    self.chat.preview(ctx, self.visible, move || {
                        self.set_overlay(LiveOverlay::ChatTranscript);
                    })
                },
            ))
            .child(when(
                move || self.visible.get() && self.overlay.get().allows_hud(self.use_popover()),
                move || {
                    view()
                        .absolute()
                        .inset_0()
                        .pointer_events(PointerEvents::BoxNone)
                        .justify_between()
                        // Overscan-safe top bar (omits mouse `<` arrow on TV).
                        .child(
                            view()
                                .w_full()
                                .pt(move || px(ctx.get().fullscreen_hud_insets().top))
                                .child(top_scrim(118.))
                                .child(
                                    hud_bar_container(ctx, true)
                                        .child(when(
                                            move || !ctx.get().is_tv(),
                                            move || {
                                                hud_icon_button(
                                                    ctx,
                                                    BACK,
                                                    "退出直播",
                                                    || false,
                                                    || false,
                                                    move || {
                                                        self.shell.note_touch_input();
                                                        self.back();
                                                    },
                                                )
                                            },
                                        ))
                                        .child(
                                            view()
                                                .flex_1()
                                                .min_w_0()
                                                .gap(px(2.))
                                                .py(px(tokens::space::XS))
                                                .child(
                                                    text(move || self.title.get())
                                                        .text_size(move || {
                                                            px(TypeScale::for_distance(
                                                                ctx.get().distance,
                                                            )
                                                            .section)
                                                        })
                                                        .text_color(rgb(tokens::player::INK))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .number_of_lines(1),
                                                )
                                                .child(when(
                                                    move || {
                                                        self.expanded()
                                                            && !self.info.get().is_empty()
                                                    },
                                                    move || {
                                                        text(move || self.info.get())
                                                            .text_size(move || {
                                                                px(TypeScale::for_distance(
                                                                    ctx.get().distance,
                                                                )
                                                                .meta)
                                                            })
                                                            .text_color(rgb(tokens::player::MUTED))
                                                            .number_of_lines(1)
                                                    },
                                                )),
                                        )
                                        .child(when(
                                            move || self.stream.with(LiveStreamState::is_playing),
                                            move || {
                                                view()
                                                    .px(px(tokens::space::SM))
                                                    .py(px(2.))
                                                    .rounded(px(tokens::radius::XS))
                                                    .child(
                                                        text("● 直播中")
                                                            .text_size(px(12.))
                                                            .text_color(rgb(0xff929b)),
                                                    )
                                            },
                                        ))
                                        .child(self.shell.sleep.badge(ctx))
                                        .child(when(
                                            move || self.shell.pip && !ctx.get().is_tv(),
                                            move || self.control(Tool::Picture),
                                        )),
                                ),
                        )
                        .child(
                            view()
                                .w_full()
                                .pb(move || px(ctx.get().fullscreen_hud_insets().bottom))
                                .pl(move || px(ctx.get().fullscreen_hud_insets().left))
                                .pr(move || px(ctx.get().fullscreen_hud_insets().right))
                                .child(bottom_scrim(116.))
                                .child(match self.shell.family {
                                    UiFamily::Phone => self.phone_controls(),
                                    UiFamily::LargeScreen => self.large_controls(),
                                }),
                        )
                },
            ))
            // Touch/Tablet edge Lock (left) and Rotate (right) inside cutout-safe insets.
            .child(when(
                move || self.expanded() && self.visible.get() && !ctx.get().is_tv(),
                move || stage_side(true).child(self.control(Tool::Lock)),
            ))
            .child(when(
                move || self.expanded() && self.visible.get() && self.shell.can_rotate.get(),
                move || stage_side(false).child(self.control(Tool::Rotate)),
            ))
            .child(dynamic(move || self.levels.indicator()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_audio_output_error_is_recognized_separately_from_decoder_and_io() {
        let audio_err = LiveStatus::from(RawStatus {
            phase: "error".into(),
            error_category: "audio_output".into(),
            error: Some(AUDIO_OUTPUT_FALLBACK.into()),
            ..RawStatus::default()
        });
        assert!(audio_err.is_audio_output_error());

        let decoder_err = LiveStatus::from(RawStatus {
            phase: "error".into(),
            error_category: "decoder".into(),
            ..RawStatus::default()
        });
        assert!(!decoder_err.is_audio_output_error());
        assert_eq!(
            decoder_err.phase,
            LiveNativePhase::Error {
                kind: LiveErrorKind::Decoder,
                message: None,
            }
        );
    }

    #[test]
    fn live_stream_state_separates_auto_flv_fallback_from_manual_route() {
        use app_core::streams::{Codec, LiveStream};
        use media_core::source::{Media, MediaCandidate};

        let playback = Rc::new(Playback::from_stream(
            LiveStream::new(
                10000,
                vec![(10000, "原画".into())],
                Media {
                    audio_key: None,
                    volume: None,
                    candidates: vec![
                        MediaCandidate {
                            url: "https://a.invalid/main.m3u8".into(),
                            audio: None,
                        },
                        MediaCandidate {
                            url: "https://a.invalid/main.flv".into(),
                            audio: None,
                        },
                    ],
                    referer: "https://live.bilibili.com/42".into(),
                },
            ),
            &[Codec::Avc],
        ));

        let automatic = LiveStreamState::Active {
            session_id: 1,
            playback: playback.clone(),
            transport: Transport::Hls,
            line: 0,
            origin: RouteOrigin::Automatic,
            status: LiveStatus::initial(1, true),
        };
        assert!(automatic.can_auto_fallback_flv(true));
        assert!(!automatic.can_auto_fallback_flv(false));

        let manual = LiveStreamState::Active {
            session_id: 2,
            playback: playback.clone(),
            transport: Transport::Hls,
            line: 0,
            origin: RouteOrigin::Manual,
            status: LiveStatus::initial(2, true),
        };
        assert!(!manual.can_auto_fallback_flv(true));

        let already_fallback = LiveStreamState::Active {
            session_id: 3,
            playback,
            transport: Transport::Flv,
            line: 0,
            origin: RouteOrigin::AutoFlvFallback,
            status: LiveStatus::initial(3, true),
        };
        assert!(!already_fallback.can_auto_fallback_flv(true));
    }

    #[test]
    fn live_overlay_variants_keep_typed_menu_and_consistent_gating() {
        let quality = LiveOverlay::Menu {
            kind: LiveMenuKind::Quality,
            parent: Some(MoreAction::Quality),
        };
        let volume = LiveOverlay::Menu {
            kind: LiveMenuKind::Volume,
            parent: None,
        };
        assert_ne!(quality, volume);
        assert!(quality.blocks_downgrade());
        assert!(LiveOverlay::MoreTools.blocks_downgrade());
        assert!(!LiveOverlay::Statistics.blocks_downgrade());
        assert!(LiveOverlay::ChatTranscript.blocks_auto_hide());
        assert!(LiveOverlay::ChatTranscript.blocks_shortcuts());
        assert!(!LiveOverlay::None.blocks_auto_hide());
        assert!(LiveOverlay::MoreTools.allows_hud(true));
        assert!(!LiveOverlay::MoreTools.allows_hud(false));
        assert!(!LiveOverlay::ChatTranscript.allows_hud(true));
    }

    fn sample_playback(quality: u32) -> Playback {
        use app_core::streams::{Codec, LiveStream};
        use media_core::source::{Media, MediaCandidate};

        Playback::from_stream(
            LiveStream::new(
                quality,
                vec![
                    (10000, "原画".into()),
                    (250, "超清".into()),
                    (80, "流畅".into()),
                ],
                Media {
                    audio_key: None,
                    volume: None,
                    candidates: vec![MediaCandidate {
                        url: "https://a.invalid/main.m3u8".into(),
                        audio: None,
                    }],
                    referer: "https://live.bilibili.com/42".into(),
                },
            ),
            &[Codec::Avc],
        )
    }

    #[test]
    fn live_quality_downgrade_keeps_committed_policy_until_lower_stream_succeeds() {
        let stream_10k = sample_playback(10000);
        let initial = live::Quality::default();
        let mut state = QualityState::new(initial);

        let target = state.begin_downgrade(7, &stream_10k).unwrap();
        assert_eq!(target.requested(), Some(250));
        assert_eq!(state.committed(), initial);
        assert_eq!(state.pending_target(), Some(target));
        assert_eq!(state.grace(Instant::now()), None);
        assert_eq!(state.begin_downgrade(7, &stream_10k), None);

        assert!(state.finish_downgrade::<()>(7, true, None).is_none());
        assert_eq!(state.committed(), initial);
        assert_eq!(state.pending_target(), None);
        assert!(state.grace(Instant::now()).is_some());

        let retried = state.begin_downgrade(7, &stream_10k).unwrap();
        assert_eq!(retried.requested(), Some(250));
    }

    #[test]
    fn live_quality_downgrade_rolls_back_on_non_lower_quality_and_disallowed_commit() {
        let stream_10k = sample_playback(10000);
        let initial = live::Quality::default();
        let mut state = QualityState::new(initial);

        let target = state.begin_downgrade(11, &stream_10k).unwrap();
        assert!(
            state
                .finish_downgrade(11, true, Some(((), target, 10000)))
                .is_none()
        );
        assert_eq!(state.committed(), initial);
        assert_eq!(state.pending_target(), None);

        let target = state.begin_downgrade(11, &stream_10k).unwrap();
        assert_eq!(target.requested(), Some(250));
        assert!(
            state
                .finish_downgrade(11, false, Some(((), target, 250)))
                .is_none()
        );
        assert_eq!(state.committed(), initial);

        let target = state.begin_downgrade(11, &stream_10k).unwrap();
        assert_eq!(target.requested(), Some(250));
        assert_eq!(
            state.finish_downgrade(11, true, Some((Transport::Hls, target, 250))),
            Some(Transport::Hls)
        );
        assert_eq!(state.committed(), target);
        assert_eq!(state.pending_target(), None);

        let stream_250 = sample_playback(250);
        let second = state.begin_downgrade(12, &stream_250).unwrap();
        assert_eq!(second.requested(), Some(80));
    }

    #[test]
    fn live_quality_downgrade_ignores_stale_session_and_manual_override() {
        let stream_10k = sample_playback(10000);
        let initial = live::Quality::default();
        let mut state = QualityState::new(initial);

        let target = state.begin_downgrade(20, &stream_10k).unwrap();
        assert!(
            state
                .finish_downgrade(19, true, Some(((), target, 250)))
                .is_none()
        );
        assert_eq!(state.pending_target(), Some(target));

        let manual = live::Quality::fixed(400);
        state.set(manual);
        assert!(
            state
                .finish_downgrade(20, true, Some(((), target, 250)))
                .is_none()
        );
        assert_eq!(state.committed(), manual);
    }

    #[test]
    fn live_leave_or_pause_during_downgrade_cancels_pending_and_preserves_policy() {
        let stream_10k = sample_playback(10000);
        let initial = live::Quality::default();
        let mut state = QualityState::new(initial);

        let target = state.begin_downgrade(31, &stream_10k).unwrap();
        assert_eq!(state.pending_target(), Some(target));

        state.cancel_downgrade();
        assert_eq!(state.committed(), initial);
        assert_eq!(state.pending_target(), None);
        assert!(
            state
                .finish_downgrade(31, true, Some((Transport::Hls, target, 250)))
                .is_none()
        );
        assert_eq!(state.committed(), initial);

        let loading_paused = LiveStreamState::Loading {
            pause_on_open: true,
            preferred_transport: Some(Transport::Hls),
        };
        assert!(!loading_paused.should_play_on_switch());
        let failed = LiveStreamState::Failed {
            playback: None,
            transport: Some(Transport::Hls),
            line: 0,
            origin: RouteOrigin::Manual,
            message: "network".into(),
        };
        assert!(failed.should_play_on_switch());
        assert!(!failed.can_auto_fallback_flv(true));
    }
}
