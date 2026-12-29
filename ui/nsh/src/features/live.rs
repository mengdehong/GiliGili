mod chat;
mod interactions;
mod large_screen;
mod phone;
use crate::policy::UiFamily;

use std::{
    num::NonZeroU64,
    rc::Rc,
    time::{Duration, Instant},
};

use media_core::playback::PictureFit;
use mobile_client::live::{self, Playback, Transport};
use nsh_core::{TouchEvent, TouchPhase};
use serde_json::json;

use super::*;
use crate::features::output::{
    self, Channel, LevelDrag, Levels, PinchAction, PinchGesture, fit_index, in_edge_guard,
    level_zone,
};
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
    system_light: Option<u8>,
    background_audio: bool,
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
    system_light: Option<u8>,
    background_audio: bool,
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
            system_light: raw.system_light,
            background_audio: raw.background_audio,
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
            system_light: None,
            background_audio: false,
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
    AutoFallback,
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

    fn auto_fallback_transport(&self, flv_supported: bool) -> Option<Transport> {
        match self {
            Self::Active {
                playback,
                transport: Transport::Flv,
                origin: RouteOrigin::Automatic,
                ..
            } => playback
                .transports()
                .contains(&Transport::Hls)
                .then_some(Transport::Hls),
            Self::Active {
                playback,
                transport: Transport::Hls,
                origin: RouteOrigin::Automatic,
                ..
            } => (flv_supported && playback.transports().contains(&Transport::Flv))
                .then_some(Transport::Flv),
            Self::Active { .. } | Self::Loading { .. } | Self::Failed { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LiveMenuKind {
    Quality,
    Volume,
    AudioDelay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LiveOverlay {
    None,
    Locked,
    SleepTimer,
    Statistics,
    ChatTranscript,
    Shields,
    Medals,
    MessageActions,
    ReportDanmaku,
    Share,
    ShareDm,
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
            Self::SleepTimer
            | Self::ChatTranscript
            | Self::Shields
            | Self::Medals
            | Self::MessageActions
            | Self::ReportDanmaku
            | Self::Share
            | Self::ShareDm
            | Self::MoreTools
            | Self::Menu { .. } => true,
        }
    }

    fn blocks_wheel(self) -> bool {
        match self {
            Self::None => false,
            Self::Locked
            | Self::SleepTimer
            | Self::Statistics
            | Self::ChatTranscript
            | Self::Shields
            | Self::Medals
            | Self::MessageActions
            | Self::ReportDanmaku
            | Self::Share
            | Self::ShareDm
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
            | Self::Shields
            | Self::Medals
            | Self::MessageActions
            | Self::ReportDanmaku
            | Self::Share
            | Self::ShareDm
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
            | Self::ChatTranscript
            | Self::Shields
            | Self::Medals
            | Self::MessageActions
            | Self::ReportDanmaku
            | Self::Share
            | Self::ShareDm => false,
        }
    }

    fn allows_hud(self, use_popover: bool) -> bool {
        match self {
            Self::None => true,
            Self::MoreTools | Self::Menu { .. } => use_popover,
            Self::Locked
            | Self::SleepTimer
            | Self::Statistics
            | Self::ChatTranscript
            | Self::Shields
            | Self::Medals
            | Self::MessageActions
            | Self::ReportDanmaku
            | Self::Share
            | Self::ShareDm => false,
        }
    }

    fn shows_chat_preview(self) -> bool {
        match self {
            Self::None => true,
            Self::Locked
            | Self::SleepTimer
            | Self::Statistics
            | Self::ChatTranscript
            | Self::Shields
            | Self::Medals
            | Self::MessageActions
            | Self::ReportDanmaku
            | Self::Share
            | Self::ShareDm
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
            | Self::Shields
            | Self::Medals
            | Self::MessageActions
            | Self::ReportDanmaku
            | Self::Share
            | Self::ShareDm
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
            | Self::Shields
            | Self::Medals
            | Self::MessageActions
            | Self::ReportDanmaku
            | Self::Share
            | Self::ShareDm
            | Self::Menu { .. } => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Setting {
    AudioOnly(bool),
    Automatic,
    ResetBrightness,
    Volume(u16),
    Quality(u32),
    Format(Transport, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MoreAction {
    Navigate(Tool),
    AudioOnly,
    Medals,
    Shields,
    AudioDelay,
    ChatTranscript,
    Statistics,
    Timer,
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
    OrientationLock,
    Lock,
}

impl Tool {
    fn in_bar(self) -> bool {
        !matches!(
            self,
            Self::Picture | Self::Rotate | Self::OrientationLock | Self::Lock
        )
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
enum LiveTouchGesture {
    Idle {
        suppress_click: bool,
    },
    Pending {
        id: u32,
        x: f32,
        y: f32,
        vertical: Option<LevelDrag>,
    },
    Vertical {
        id: u32,
        y: f32,
        vertical: Option<LevelDrag>,
    },
    Pinch(PinchGesture),
    PinchCooldown,
}

impl LiveTouchGesture {
    fn pointer_id(self) -> Option<u32> {
        match self {
            Self::Idle { .. } | Self::Pinch(_) | Self::PinchCooldown => None,
            Self::Pending { id, .. } | Self::Vertical { id, .. } => Some(id),
        }
    }

    fn update(&mut self, x: f32, y: f32) {
        if let Self::Pending {
            id,
            x: ox,
            y: oy,
            vertical,
        } = *self
        {
            let dx = x - ox;
            let dy = y - oy;
            if dx.abs().max(dy.abs()) >= 14. {
                *self = if dx.abs() > dy.abs() * 1.2 {
                    Self::Vertical {
                        id,
                        y: oy,
                        vertical: None,
                    }
                } else {
                    Self::Vertical {
                        id,
                        y: oy,
                        vertical,
                    }
                };
            }
        }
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
    info_request: Task,
    stall: Task,
    policy: Stored<QualityState>,
    stream: Signal<LiveStreamState>,
    overlay: Signal<LiveOverlay>,
    title: Signal<String>,
    info: Signal<String>,
    quality: Signal<String>,
    audio_only: Signal<bool>,
    background_audio: Signal<bool>,
    trace_target: Signal<Option<live::TraceTarget>>,
    trace_task: Task,
    full: Signal<bool>,
    picture_fit: Signal<PictureFit>,
    stage_size: Signal<[f32; 2]>,
    gesture: Stored<LiveTouchGesture>,
    pinch_by_touch: Stored<bool>,
    chat: chat::Chat,
    danmaku_overlay: Signal<Value>,
    danmaku_floor: Stored<u64>,
    danmaku_session: Stored<Option<i64>>,
    danmaku_was_active: Stored<bool>,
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
    audio_delay_save: Task,
    audio_delay_dirty: Stored<Option<i32>>,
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
        info_request: Task::new(),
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
        audio_only: signal(false),
        background_audio: signal(false),
        trace_target: signal(None),
        trace_task: Task::new(),
        full: signal(false),
        picture_fit: signal(PictureFit::Auto),
        stage_size: signal([0., 0.]),
        gesture: stored(LiveTouchGesture::Idle {
            suppress_click: false,
        }),
        pinch_by_touch: stored(false),
        chat: chat::Chat::new(shell, overlay),
        danmaku_overlay: signal(Value::Null),
        danmaku_floor: stored(0),
        danmaku_session: stored(None),
        danmaku_was_active: stored(false),
        hint: signal(String::new()),
        clear_hint: Task::new(),
        levels: Levels::new(shell, saved.muted, None),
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
                    list.push(Tool::OrientationLock);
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
        audio_delay_save: Task::new(),
        audio_delay_dirty: stored(None),
    };
    shell.sleep.bind(move |_| r.pause_for_timer());
    effect(move || {
        if !shell.can_rotate.get()
            && matches!(
                r.focus.get_untracked(),
                Tool::Rotate | Tool::OrientationLock
            )
        {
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
        if lifecycle() == Lifecycle::Background || shell.in_pip.get() {
            untracked(|| {
                r.cancel_touch_gesture();
                r.levels.flush_volume();
            });
            if r.overlay.get().dismisses_on_background_or_pip() {
                untracked(|| r.set_overlay(LiveOverlay::None));
            }
        }
    });
    let trace_key = computed(move || {
        let remember = shell.preferences.with(|p| p.remember());
        let playing = r.stream.with(|state| {
            state.status().is_some_and(|s| {
                s.playing && !matches!(s.phase, LiveNativePhase::Paused | LiveNativePhase::Ended)
            })
        });
        let continuing =
            lifecycle() == Lifecycle::Active || shell.in_pip.get() || r.background_audio.get();
        let target = live::should_trace(
            shell.tv,
            playing,
            remember,
            continuing,
            r.trace_target.get(),
        )?;
        Some((target, shell.identity_epoch.get()))
    });
    effect(move || {
        let key = trace_key.get();
        untracked(|| r.sync_trace(key));
    });
    effect(move || {
        r.sync_live_danmaku();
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
    shell.on_shortcut(move |key| {
        use ui_model::shortcuts::Shortcut;
        let current_overlay = r.overlay.get_untracked();
        if shell.in_pip.get_untracked()
            || current_overlay.blocks_shortcuts()
            || lifecycle() == Lifecycle::Background
        {
            return;
        }
        let action = mobile_client::preferences::keyboard::resolve(key);
        if current_overlay == LiveOverlay::Locked
            && !action.is_some_and(Shortcut::allowed_while_locked)
        {
            r.lock.reveal();
            return;
        }
        match action {
            Some(Shortcut::Stats) if current_overlay == LiveOverlay::Statistics => r.back(),
            _ if current_overlay == LiveOverlay::Statistics => {}
            Some(Shortcut::AudioOnly) if !shell.tv => {
                r.set_audio_only(!r.audio_only.get_untracked())
            }
            Some(Shortcut::Fullscreen) if !shell.tv && !r.audio_only.get_untracked() => {
                r.set_full(!r.full.get_untracked())
            }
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
    shell.on_key(move |key| {
        r.key(step_key(key, r.overlay.get_untracked().repeat_step_keys()));
    });
    r.render()
}

#[derive(Clone, PartialEq, Eq)]
enum StageOverlay {
    None,
    Loading,
    Buffering,
    Paused,
    Retry(String),
    Notice(String),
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
            LiveOverlay::Menu {
                kind: LiveMenuKind::Volume,
                ..
            } if !matches!(
                next,
                LiveOverlay::Menu {
                    kind: LiveMenuKind::Volume,
                    ..
                }
            ) =>
            {
                self.levels.flush_volume();
            }
            LiveOverlay::None
            | LiveOverlay::ChatTranscript
            | LiveOverlay::Shields
            | LiveOverlay::Medals
            | LiveOverlay::MessageActions
            | LiveOverlay::ReportDanmaku
            | LiveOverlay::Share
            | LiveOverlay::ShareDm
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
            LiveOverlay::Shields
            | LiveOverlay::Medals
            | LiveOverlay::MessageActions
            | LiveOverlay::ReportDanmaku
            | LiveOverlay::Share
            | LiveOverlay::ShareDm => {
                self.hide.cancel();
                self.levels.clear();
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

    fn sync_trace(self, key: Option<(live::TraceTarget, u64)>) {
        self.trace_task.cancel();
        let Some((target, _epoch)) = key else {
            return;
        };
        let client = self.shell.client.get();
        self.trace_task.start(async move {
            let mut trace = match client
                .read(Priority::Background, move |app| {
                    live::begin_trace(app, target, true)
                })
                .await
            {
                Ok(Some(trace)) => trace,
                Ok(None) => return,
                Err(e) => {
                    log::warn!("live watch trace begin failed ({})", e.diagnostic());
                    return;
                }
            };
            loop {
                let next = client
                    .read(Priority::Background, move |app| trace.step(app))
                    .await;
                match next {
                    Ok(Some((updated, interval))) => {
                        trace = updated;
                        timer(interval).await;
                    }
                    Ok(None) => break,
                    Err(e) => {
                        log::warn!("live watch trace heartbeat failed ({})", e.diagnostic());
                        break;
                    }
                }
            }
        });
    }

    fn set_audio_only(self, enabled: bool) {
        if self.shell.tv || self.audio_only.get_untracked() == enabled {
            return;
        }
        if enabled {
            self.set_full(false);
            self.set_locked(false);
            self.levels.light.set(None);
            self.cancel_touch_gesture();
            self.stall.cancel();
            self.policy.with(QualityState::cancel_downgrade);
        }
        self.audio_only.set(enabled);
        self.background_audio.set(false);
        let play = self
            .stream
            .with_untracked(LiveStreamState::should_play_on_switch);
        self.load(play);
        self.notify(if enabled {
            "已切换为仅听直播".into()
        } else {
            "已恢复直播画面".into()
        });
    }

    fn toggle_background_audio(self) {
        if self.shell.tv || !self.shell.background_audio || !self.audio_only.get_untracked() {
            return;
        }
        if let Some(id) = self.stream.with_untracked(LiveStreamState::session_id)
            && self.stream.with_untracked(|state| {
                state
                    .status()
                    .is_some_and(|s| s.background_audio || s.playing)
            })
        {
            self.video.command("backgroundAudio", json!(id));
        } else {
            self.notify("开始播放后可开启后台播放".into());
        }
        self.reveal();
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
            timer(Duration::from_millis(1500)).await;
            self.hint.set(String::new());
        });
    }

    fn load(self, play: bool) {
        self.load_with_transport(play, self.stream.with_untracked(LiveStreamState::transport));
    }

    fn apply_room_metadata(self, info: &app_core::streams::LiveRoomInfo) {
        if !info.title.is_empty() {
            self.title.set(info.title.clone());
        }
        let summary = [
            info.area_name.clone(),
            info.popularity.map(|v| format!("{} 人气", number(v))),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("   ·   ");
        if !summary.is_empty() {
            self.info.set(summary);
        }
        self.chat.apply_room_info(info);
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
            | LiveOverlay::Shields
            | LiveOverlay::Medals
            | LiveOverlay::MessageActions
            | LiveOverlay::ReportDanmaku
            | LiveOverlay::Share
            | LiveOverlay::ShareDm
            | LiveOverlay::Menu { .. } => {}
        }
        self.levels.clear();
        self.stall.cancel();
        self.policy.with(QualityState::cancel_downgrade);
        let policy = self.policy.with(|state| state.committed());
        let audio_only = self.audio_only.get_untracked() && !self.shell.tv;
        self.hide.cancel();
        self.clear_hint.cancel();
        self.hint.set(String::new());
        self.visible.set(true);
        self.stream
            .set(LiveStreamState::loading(preferred_transport));
        self.source.set(Value::Null);
        let room = self.room.get_untracked();
        let shell = self.shell;
        self.chat.prefetch_account(self);
        if room.get() >= 100_000 && self.chat.room.get_untracked() != Some(room) {
            self.chat.room.set(Some(room));
        }
        let codecs = shell
            .preferences
            .with_untracked(|p| p.codecs(&shell.codecs.get()));
        let flv = shell.flv;
        shell.load(
            self.info_request,
            Priority::Interactive,
            move |app| live::room_info(app, room),
            move |result| {
                if let Ok(info) = result {
                    self.apply_room_metadata(&info);
                    if info.anchor.is_some() {
                        self.chat.anchor(self, &info);
                    }
                }
            },
        );
        shell.load(
            self.request,
            Priority::Playback,
            move |app| live::room_with_mode(app, room, policy, &codecs, flv, audio_only),
            move |result| match result {
                Err(e) => {
                    log::warn!("live room unavailable ({})", e.diagnostic());
                    self.trace_target.set(None);
                    self.fail_stream(describe(&e));
                }
                Ok(data) => {
                    let info = data.info;
                    let trace_target = live::TraceTarget::from_info(&info);
                    self.chat.anchor(self, &info);
                    self.apply_room_metadata(&info);
                    let Some(catalog) = data.playback else {
                        self.chat.room.set(None);
                        self.trace_target.set(None);
                        self.fail_stream("主播暂未开播".into());
                        return;
                    };
                    self.trace_target.set(trace_target);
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
        if self.audio_only.get_untracked()
            || self.overlay.get_untracked().blocks_downgrade()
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
        let audio_only = self.audio_only.get_untracked() && !shell.tv;
        let hardware_decode = if audio_only {
            media_core::playback::HardwareDecode::Auto
        } else {
            shell.preferences.with_untracked(|p| p.hardware_decode)
        };
        let mut props = json!({
            "id": id, "video": source.urls, "audio": [], "videoMimeType": source.mime,
            "referer": source.referer, "userAgent": shell.client.get().user_agent(),
            "live": true, "playing": play, "audioOnly": audio_only,
            "hardwareDecode": mobile_client::preferences::hardware_decode_wire(hardware_decode),
            "superResolution": "off",
            "hdr": !audio_only,
            "muted": self.levels.muted.get_untracked(),
        });
        shell.media_options(&mut props, true, || self.title.get_untracked());
        shell.live_tuning_options(&mut props);
        self.source.set(props);
        log::info!(
            "live source id={id} format={} quality={}",
            format_label(format),
            source.quality
        );
        self.reveal();
    }

    fn event(self, event: &NativeEvent) {
        if event.name.as_ref() == "systemBrightness" {
            self.levels.follow_system_light();
            return;
        }
        if event.name.as_ref() == "backgroundUnavailable" {
            self.background_audio.set(false);
            self.notify("当前无法开启后台仅听".into());
            return;
        }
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
        let Ok(raw) = RawStatus::deserialize(&event.data) else {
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
                && let Some(fallback) = self
                    .stream
                    .with_untracked(|state| state.auto_fallback_transport(self.shell.flv))
            {
                self.start(
                    playback,
                    fallback,
                    0,
                    RouteOrigin::AutoFallback,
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
            self.trace_target.set(None);
        }
        self.background_audio.set(next.background_audio);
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
        if !self.shell.supports_playback_wheel()
            || self.shell.in_pip.get_untracked()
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

    fn show_audio_delay(self, parent: Option<MoreAction>) {
        self.menu_title.set(SharedString::from("音画同步"));
        self.menu_rows.replace(Vec::new());
        self.settings.replace(Vec::new());
        self.menu_focus.set(0);
        self.set_overlay(LiveOverlay::Menu {
            kind: LiveMenuKind::AudioDelay,
            parent,
        });
    }

    fn set_audio_delay(self, ms: i32) {
        let next = media_core::playback::normalize_audio_delay_ms(ms);
        if self.shell.preferences.with_untracked(|p| p.audio_delay_ms) == next {
            return;
        }
        self.shell.preferences.update(|p| p.audio_delay_ms = next);
        self.audio_delay_dirty.replace(Some(next));
        let client = self.shell.client.get();
        self.audio_delay_save.start(async move {
            timer(Duration::from_millis(250)).await;
            if self.audio_delay_dirty.get() == Some(next) {
                self.audio_delay_dirty.replace(None);
                let _ = client.set_audio_delay_ms(next).await;
            }
        });
    }

    fn step_audio_delay(self, delta: i32) {
        let current = self.shell.preferences.with_untracked(|p| p.audio_delay_ms);
        self.set_audio_delay(current.saturating_add(delta));
    }

    fn flush_audio_delay(self) {
        self.audio_delay_save.cancel();
        if let Some(ms) = self.audio_delay_dirty.replace(None) {
            let client = self.shell.client.get();
            self.shell.owner.run(|| {
                spawn(async move {
                    let _ = client.set_audio_delay_ms(ms).await;
                });
            });
        }
    }

    fn show_sound(self, parent: Option<MoreAction>) {
        let current = self.levels.volume.get_untracked().level;
        let steps = self.levels.choices();
        let reset_light = self.levels.light.get_untracked().is_some()
            && !self.audio_only.get_untracked()
            && !self.shell.tv;
        let mut rows = Vec::with_capacity(steps.len() + usize::from(reset_light));
        let mut settings = Vec::with_capacity(steps.len() + usize::from(reset_light));
        if reset_light {
            rows.push(("亮度恢复跟随系统".into(), String::new(), false));
            settings.push(Setting::ResetBrightness);
        }
        rows.extend(
            steps
                .iter()
                .map(|&v| (Levels::label(v), String::new(), v == current)),
        );
        settings.extend(steps.into_iter().map(Setting::Volume));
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
                let audio_only = self.audio_only.get_untracked();
                if !self.shell.tv {
                    if audio_only {
                        settings.push(Setting::AudioOnly(false));
                        rows.push(("恢复直播画面".into(), "画面".into(), false));
                    } else {
                        settings.push(Setting::AudioOnly(true));
                        rows.push(("仅听直播".into(), "纯音频".into(), false));
                    }
                }
                if !audio_only {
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
                }
                let mut transports = catalog.transports();
                if self.shell.flv {
                    transports.sort_by_key(|format| *format != Transport::Flv);
                }
                let mut line_number = 0usize;
                for format in transports {
                    if format == Transport::Flv && !self.shell.flv {
                        continue;
                    }
                    let Ok(source) = catalog.source(format) else {
                        continue;
                    };
                    for line in source.lines() {
                        line_number += 1;
                        settings.push(Setting::Format(format, line));
                        rows.push((
                            format!("线路 {line_number}"),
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

        if !shell.tv {
            push(
                ToolEntry::toggle(
                    "live-more-audio-only",
                    HEADSET,
                    "仅听直播",
                    self.audio_only.get_untracked(),
                ),
                Some(MoreAction::AudioOnly),
            );
            let medal_summary = self.chat.interactions.medals.with_untracked(|m| {
                m.wearing()
                    .map(|item| format!("{} Lv.{}", item.name, item.level))
            });
            push(
                ToolEntry::submenu("live-more-medals", MEDAL, "粉丝勋章", medal_summary),
                Some(MoreAction::Medals),
            );
        }
        let shield_summary = {
            let count = self.chat.interactions.shields.with_untracked(|s| s.count());
            (count > 0).then(|| format!("{count} 条"))
        };
        push(
            ToolEntry::submenu("live-more-shields", SHIELD, "屏蔽直播消息", shield_summary),
            Some(MoreAction::Shields),
        );
        if shell.tv && self.chat.enabled.get_untracked() && self.expanded() {
            push(
                ToolEntry::action("live-more-transcript", LIST, "最近消息"),
                Some(MoreAction::ChatTranscript),
            );
        }
        push(ToolEntry::divider(), None);
        if !self.audio_only.get_untracked() {
            let delay = shell
                .preferences
                .with_untracked(|p| media_core::playback::format_audio_delay_ms(p.audio_delay_ms));
            push(
                ToolEntry::submenu("live-more-audio-delay", SOUND, "音画同步", Some(delay)),
                Some(MoreAction::AudioDelay),
            );
        }
        push(
            ToolEntry::submenu("live-more-timer", TIMER, "定时暂停", shell.sleep.summary()),
            Some(MoreAction::Timer),
        );
        push(
            ToolEntry::action("live-more-stats", STATS, "播放统计"),
            Some(MoreAction::Statistics),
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
            MoreAction::AudioOnly => self.set_audio_only(!self.audio_only.get_untracked()),
            MoreAction::Medals => self.chat.interactions.open_medals(self),
            MoreAction::Shields => {
                self.chat.interactions.shield_focus.set(0);
                self.set_overlay(LiveOverlay::Shields);
            }
            MoreAction::AudioDelay => self.show_audio_delay(parent),
            MoreAction::ChatTranscript => self.set_overlay(LiveOverlay::ChatTranscript),
            MoreAction::Statistics => self.activate(Tool::Statistics),
            MoreAction::Timer => self.activate(Tool::Timer),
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
            Setting::AudioOnly(enabled) => self.set_audio_only(enabled),
            Setting::ResetBrightness => {
                self.levels.light.set(None);
                self.notify("亮度已恢复跟随系统".into());
                self.reveal();
            }
            Setting::Volume(level) => {
                self.levels.set_level(level);
                self.levels.flush_volume();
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
            && !self.audio_only.get_untracked()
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
            LiveOverlay::Statistics
            | LiveOverlay::Shields
            | LiveOverlay::Medals
            | LiveOverlay::MessageActions
            | LiveOverlay::Share
            | LiveOverlay::ShareDm => {
                self.set_overlay(LiveOverlay::None);
                self.reveal();
            }
            LiveOverlay::ReportDanmaku => {
                self.set_overlay(LiveOverlay::MessageActions);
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
            LiveOverlay::Menu { kind, parent } => {
                if kind == LiveMenuKind::AudioDelay {
                    self.flush_audio_delay();
                }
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
                } else if self.chat.close_details() {
                } else if self.full.get_untracked() {
                    self.set_full(false);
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
        self.levels.flush_volume();
        self.flush_audio_delay();
        self.request.cancel();
        self.info_request.cancel();
        self.trace_task.cancel();
        self.trace_target.set(None);
        self.policy.with(QualityState::cancel_downgrade);
        self.stall.cancel();
        self.hide.cancel();
        self.clear_hint.cancel();
        self.chat.reset();
        self.audio_only.set(false);
        self.background_audio.set(false);
        self.cancel_touch_gesture();
        self.levels.light.set(None);
        self.levels.clear();
        self.set_overlay(LiveOverlay::None);
        self.video.command("stop", Value::Null);
        self.source.set(Value::Null);
        self.shell.release_orientation();
        host_post("giligili.fullscreen", Value::Bool(false));
    }

    fn activate(self, tool: Tool) {
        self.reveal();
        match tool {
            Tool::Rotate => self
                .shell
                .rotate_screen(move || self.notify("当前窗口无法旋转".into())),
            Tool::OrientationLock => self.shell.toggle_orientation_lock(
                |_| {},
                move || self.notify("当前窗口无法锁定方向".into()),
            ),
            Tool::Lock if self.audio_only.get_untracked() => {
                self.notify("仅听直播模式无需锁定控件".into())
            }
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
            Tool::Picture if self.audio_only.get_untracked() => {
                self.notify("仅听直播模式不支持画中画".into())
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
                self.chat.key(self, key, || {
                    self.set_overlay(LiveOverlay::None);
                    self.reveal();
                });
            }
            LiveOverlay::Shields => {
                self.chat.interactions.key_shields(self, key);
            }
            LiveOverlay::Medals => {
                if matches!(key, "back" | "left") {
                    self.back();
                }
            }
            LiveOverlay::MessageActions => {
                self.chat.interactions.key_message_actions(self, key);
            }
            LiveOverlay::ReportDanmaku => {
                self.chat.interactions.key_report(self, key);
            }
            LiveOverlay::Share | LiveOverlay::ShareDm => {
                if key == "back" {
                    self.back();
                }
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
                if kind == LiveMenuKind::AudioDelay {
                    use media_core::playback::{AUDIO_DELAY_COARSE_STEP_MS, AUDIO_DELAY_STEP_MS};
                    let at = self.menu_focus.get_untracked();
                    match key {
                        "up" | "shiftTab" => self.menu_focus.set(0),
                        "down" | "tab" => self.menu_focus.set(1),
                        "left" if at == 0 => self.step_audio_delay(-AUDIO_DELAY_STEP_MS),
                        "right" if at == 0 => self.step_audio_delay(AUDIO_DELAY_STEP_MS),
                        "pageUp" => self.step_audio_delay(-AUDIO_DELAY_COARSE_STEP_MS),
                        "pageDown" => self.step_audio_delay(AUDIO_DELAY_COARSE_STEP_MS),
                        "ok" if at == 1 => {
                            self.set_audio_delay(0);
                            self.notify("音画同步已重置".into());
                        }
                        "ok" | "menu" | "back" => self.back(),
                        _ => {}
                    }
                    return;
                }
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

    fn stage_overlay(self) -> StageOverlay {
        let hint = self.hint.get();
        if !hint.is_empty() {
            return StageOverlay::Notice(hint);
        }
        if self.is_loading() {
            return StageOverlay::Loading;
        }
        self.stream.with(|state| match state {
            LiveStreamState::Loading { .. } | LiveStreamState::Failed { .. } => StageOverlay::None,
            LiveStreamState::Active { status, .. } => match status.phase {
                LiveNativePhase::Paused => StageOverlay::Paused,
                LiveNativePhase::Ended => StageOverlay::Notice("直播已结束".into()),
                LiveNativePhase::Buffering => StageOverlay::Buffering,
                LiveNativePhase::Loading
                | LiveNativePhase::Ready
                | LiveNativePhase::Error { .. } => {
                    if !status.first_frame && status.retries > 0 {
                        StageOverlay::Retry(format!("正在连接备用线路 · 第 {} 次", status.retries))
                    } else if !status.first_frame {
                        StageOverlay::Loading
                    } else {
                        StageOverlay::None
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
                floating_pill_button(ctx, tokens::icons::UNLOCK, "锁定控件", focused, press)
                    .test_id("lock-controls")
                    .into_element()
            }
            Tool::Rotate => floating_pill_button(ctx, ROTATE, "切换横竖屏", focused, press)
                .test_id("rotate-screen")
                .into_element(),
            Tool::OrientationLock => crate::kit::player_chrome::orientation_lock_button(
                ctx,
                focused,
                move || self.shell.orientation_locked(),
                press,
            )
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
                move || {
                    HudAction::new(
                        CHAT,
                        if self.expanded() {
                            "直播弹幕"
                        } else {
                            "直播消息"
                        },
                    )
                },
                focused,
                move || self.chat.enabled.get(),
                press,
            )
            .test_id("live-chat-toggle")
            .into_element(),
            Tool::Timer | Tool::Statistics => view().into_element(),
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
                                .with_motion(tokens::icons::ToggleMotion::Pulse)
                        } else {
                            HudAction::new(PLAY_SOLID, "回到直播")
                                .with_motion(tokens::icons::ToggleMotion::Pulse)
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
            Tool::Quality => hud_chip(
                ctx,
                move || {
                    if self.audio_only.get() {
                        "仅听".to_owned()
                    } else {
                        self.quality.get()
                    }
                },
                focused,
                move || self.audio_only.get(),
                press,
            )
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
        if kind == LiveMenuKind::AudioDelay {
            use media_core::playback::{
                AUDIO_DELAY_COARSE_STEP_MS, AUDIO_DELAY_MAX_MS, AUDIO_DELAY_MIN_MS,
                AUDIO_DELAY_STEP_MS, format_audio_delay_ms, normalize_audio_delay_ms,
            };
            let steps = ((AUDIO_DELAY_MAX_MS - AUDIO_DELAY_MIN_MS) / AUDIO_DELAY_STEP_MS) as u16;
            let current = move || self.shell.preferences.with(|p| p.audio_delay_ms);
            let step_buttons = (!self.shell.tv).then(|| {
                let btn = |id: &'static str, label: &'static str, delta: i32| {
                    kit::controls::button(
                        ctx,
                        None,
                        label,
                        kit::controls::ButtonVariant::Ghost,
                        || false,
                        || false,
                        move || {
                            let cur = current();
                            normalize_audio_delay_ms(cur.saturating_add(delta)) != cur
                        },
                        move || {
                            self.shell.note_touch_input();
                            self.step_audio_delay(delta);
                        },
                    )
                    .test_id(id)
                    .h(px(32.))
                };
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(4.))
                    .px(px(12.))
                    .pb(px(6.))
                    .child(btn(
                        "live-audio-delay-minus-100",
                        "-100",
                        -AUDIO_DELAY_COARSE_STEP_MS,
                    ))
                    .child(btn(
                        "live-audio-delay-minus-25",
                        "-25",
                        -AUDIO_DELAY_STEP_MS,
                    ))
                    .child(btn("live-audio-delay-plus-25", "+25", AUDIO_DELAY_STEP_MS))
                    .child(btn(
                        "live-audio-delay-plus-100",
                        "+100",
                        AUDIO_DELAY_COARSE_STEP_MS,
                    ))
            });
            let body = view()
                .px(px(4.))
                .child(
                    crate::kit::sheet::step_slider(
                        ctx,
                        "音画同步",
                        steps,
                        move || {
                            ((current() - AUDIO_DELAY_MIN_MS) / AUDIO_DELAY_STEP_MS)
                                .clamp(0, i32::from(steps)) as u16
                        },
                        move || format_audio_delay_ms(current()),
                        move || self.menu_focus.get() == 0,
                        move |step| {
                            self.shell.note_touch_input();
                            self.set_audio_delay(
                                AUDIO_DELAY_MIN_MS + i32::from(step) * AUDIO_DELAY_STEP_MS,
                            );
                        },
                    )
                    .test_id("live-audio-delay"),
                )
                .children(step_buttons)
                .child(
                    view().px(px(12.)).pb(px(6.)).child(
                        text("声音偏慢调负值 (−)，声音偏快调正值 (+)")
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                            .text_color(tokens::MUTED),
                    ),
                )
                .child(
                    sheet_row(
                        ctx,
                        None,
                        "恢复同步",
                        Some(SharedString::from("0 ms")),
                        move || self.menu_focus.get() == 1,
                        || false,
                        false,
                        true,
                        move || {
                            self.shell.note_touch_input();
                            self.set_audio_delay(0);
                            self.notify("音画同步已重置".into());
                        },
                    )
                    .test_id("live-audio-delay-reset"),
                );
            let rows = if self.shell.tv { 4 } else { 5 };
            return if popup {
                self.menu_popover(title, self.more_button, rows, kind, has_parent, body)
            } else {
                let mut config = SheetConfig::new("live-options", title).translucent();
                if has_parent {
                    config = config.with_back();
                }
                adaptive_sheet(ctx, config, move || self.back(), body)
            };
        }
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
                let first_quality = move || {
                    self.settings.with(|v| {
                        matches!(
                            v.get(at.index()),
                            Some(Setting::Quality(..) | Setting::Automatic)
                        ) && !matches!(
                            v.get(at.index().saturating_sub(1)),
                            Some(Setting::Quality(..) | Setting::Automatic)
                        )
                    })
                };
                let first_mode = move || {
                    self.settings
                        .with(|v| matches!(v.get(at.index()), Some(Setting::AudioOnly(..))))
                };
                return crate::kit::sheet::styled_row(
                    ctx,
                    None,
                    move || entry().map_or_else(String::new, |e| e.0),
                    move || {
                        if first_format() {
                            "线路"
                        } else if first_quality() {
                            "画质"
                        } else if first_mode() {
                            "模式"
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
        self.info_request.cancel();
        self.trace_task.cancel();
        self.trace_target.set(None);
        self.audio_only.set(false);
        self.background_audio.set(false);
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
            || (ctx.floating_player_only()
                && !self.audio_only.get()
                && keyboard_height().0 <= ctx.safe_area.bottom)
            || (!self.split()
                && ctx.safe_height() < 420.
                && keyboard_height().0 <= ctx.safe_area.bottom)
    }

    fn danmaku_active(self) -> bool {
        self.expanded()
            && self.chat.enabled.get()
            && self.chat.room.get().is_some()
            && !self.audio_only.get()
            && !self.shell.in_pip.get()
            && lifecycle() != Lifecycle::Background
    }

    fn sync_live_danmaku(self) {
        let active = self.danmaku_active();
        let session = self.stream.with(LiveStreamState::session_id);
        let playing = self.stream.with(LiveStreamState::is_playing);
        let actor = self.chat.actor.get();
        let prefs = self.shell.preferences.with(|p| p.danmaku.clone());
        let latest = self.chat.latest_danmaku_seq();

        let Some(id) = session.filter(|_| active) else {
            self.danmaku_was_active.replace(false);
            self.danmaku_session.replace(None);
            self.danmaku_floor.replace(latest);
            if self.danmaku_overlay.with_untracked(|v| !v.is_null()) {
                self.danmaku_overlay.set(Value::Null);
            }
            return;
        };

        let session_changed = self.danmaku_session.get() != Some(id);
        let just_activated = !self.danmaku_was_active.get();
        if session_changed || just_activated {
            self.danmaku_was_active.replace(true);
            self.danmaku_session.replace(Some(id));
            self.danmaku_floor.replace(latest);
        }
        let floor = self.danmaku_floor.get();
        let comments = if playing {
            self.chat.live_danmaku_since(floor, actor, 48)
        } else {
            self.danmaku_floor.replace(latest);
            Vec::new()
        };
        if let Ok(json) = mobile_client::overlay::live_frame(id, &comments, &prefs, true) {
            let next = Value::String(json);
            if self
                .danmaku_overlay
                .with_untracked(|current| *current != next)
            {
                self.danmaku_overlay.set(next);
            }
        }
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

    fn active_fit(self) -> usize {
        if self.shell.in_pip.get() || self.audio_only.get() {
            fit_index(PictureFit::Auto)
        } else {
            fit_index(self.picture_fit.get())
        }
    }

    fn set_full(self, yes: bool) {
        self.cancel_touch_gesture();
        self.full.set(yes);
        if !yes {
            self.shell.release_orientation();
        } else if !self.audio_only.get_untracked() {
            let aspect = self.stream.with_untracked(|state| {
                state
                    .status()
                    .filter(|s| s.width > 0 && s.height > 0)
                    .map_or(media_core::playback::ASPECT_RATIO, |s| {
                        s.width as f32 / s.height as f32
                    })
            });
            if self
                .shell
                .policy_untracked()
                .auto_landscape_fullscreen(self.shell.can_rotate.get_untracked(), aspect)
            {
                host_post("giligili.rotate", Value::String("landscape".into()));
            }
        }
        self.reveal();
    }

    fn can_stage_touch(self) -> bool {
        self.shell.policy_untracked().touch_gestures_enabled()
            && !self.audio_only.get_untracked()
            && !self.shell.in_pip.get_untracked()
            && !self.stream.with_untracked(LiveStreamState::is_failed)
            && self.overlay.get_untracked() == LiveOverlay::None
    }

    fn suppress_click(self) -> bool {
        match self.gesture.get() {
            LiveTouchGesture::Idle {
                suppress_click: true,
            } => {
                self.gesture.replace(LiveTouchGesture::Idle {
                    suppress_click: false,
                });
                true
            }
            LiveTouchGesture::Pinch(_) | LiveTouchGesture::PinchCooldown => true,
            LiveTouchGesture::Idle {
                suppress_click: false,
            }
            | LiveTouchGesture::Pending { .. }
            | LiveTouchGesture::Vertical { .. } => false,
        }
    }

    fn cancel_touch_gesture(self) {
        let suppress_click = match self.gesture.get() {
            LiveTouchGesture::Idle { suppress_click } => suppress_click,
            LiveTouchGesture::Pending { .. }
            | LiveTouchGesture::Vertical { .. }
            | LiveTouchGesture::Pinch(_)
            | LiveTouchGesture::PinchCooldown => false,
        };
        if let LiveTouchGesture::Vertical {
            vertical: Some(drag),
            ..
        } = self
            .gesture
            .replace(LiveTouchGesture::Idle { suppress_click })
        {
            match drag.channel() {
                Channel::Volume => {
                    self.levels.preview_level(drag.initial());
                }
                Channel::Brightness => self.levels.light.set(drag.previous_light()),
            }
            self.levels.clear();
        }
    }

    fn start_level(self, fraction: f32, height: f32) -> Option<LevelDrag> {
        if !self.can_stage_touch() {
            return None;
        }
        let previous_light = self.levels.light.get_untracked();
        let (channel, initial) = match level_zone(fraction)? {
            Channel::Volume => (Channel::Volume, self.levels.volume.get_untracked().level),
            Channel::Brightness => {
                let value = previous_light.or_else(|| {
                    self.stream
                        .with_untracked(|state| state.status().and_then(|s| s.system_light))
                })?;
                (Channel::Brightness, u16::from(value.clamp(5, 100)))
            }
        };
        Some(LevelDrag::new(channel, initial, previous_light, height))
    }

    fn handle_pinch(self, action: PinchAction) {
        if !self.can_stage_touch() {
            return;
        }
        self.shell.note_touch_input();
        let expanded = untracked(|| self.expanded());
        let full = self.full.get_untracked();
        if !full && !expanded {
            if action == PinchAction::Spread {
                crate::kit::trigger_haptic(
                    self.shell.policy_untracked(),
                    Haptic::Impact(HapticImpact::Light),
                );
                self.set_full(true);
            }
            return;
        }
        match action {
            PinchAction::Spread => {
                if self.picture_fit.get_untracked() != PictureFit::Crop {
                    self.picture_fit.set(PictureFit::Crop);
                    crate::kit::trigger_haptic(
                        self.shell.policy_untracked(),
                        Haptic::Impact(HapticImpact::Light),
                    );
                    self.notify("画面比例  ·  铺满全屏".into());
                } else {
                    self.notify("已是铺满画面".into());
                }
            }
            PinchAction::Pinch => {
                if self.picture_fit.get_untracked() != PictureFit::Auto {
                    self.picture_fit.set(PictureFit::Auto);
                    crate::kit::trigger_haptic(
                        self.shell.policy_untracked(),
                        Haptic::Impact(HapticImpact::Light),
                    );
                    self.notify("画面比例  ·  完整画面".into());
                } else if full {
                    crate::kit::trigger_haptic(
                        self.shell.policy_untracked(),
                        Haptic::Impact(HapticImpact::Light),
                    );
                    self.set_full(false);
                }
            }
        }
    }

    fn pinch_end_fallback(self, scale: f32) {
        if self.pinch_by_touch.replace(false) {
            return;
        }
        if let Some(action) = output::pinch_action_from_scale(scale) {
            self.handle_pinch(action);
        }
    }

    fn stage_touch(self, event: &TouchEvent) {
        if event.points.len() >= 2 {
            self.pinch_by_touch.replace(true);
            if event.phase == TouchPhase::Cancel {
                self.cancel_touch_gesture();
                self.gesture.replace(LiveTouchGesture::Idle {
                    suppress_click: true,
                });
                return;
            }
            if event.phase == TouchPhase::End {
                let remaining = event.points.iter().filter(|p| !p.changed).count();
                if remaining == 0 {
                    self.cancel_touch_gesture();
                    self.gesture.replace(LiveTouchGesture::Idle {
                        suppress_click: true,
                    });
                } else if remaining == 1 {
                    self.cancel_touch_gesture();
                    self.gesture.replace(LiveTouchGesture::PinchCooldown);
                }
                return;
            }
            if !self.can_stage_touch() {
                self.cancel_touch_gesture();
                self.gesture.replace(LiveTouchGesture::PinchCooldown);
                return;
            }
            match self.gesture.get() {
                LiveTouchGesture::Pinch(mut pinch) => {
                    if event.phase == TouchPhase::Move {
                        let action = pinch.update(&event.points);
                        self.gesture.replace(LiveTouchGesture::Pinch(pinch));
                        if let Some(action) = action {
                            self.handle_pinch(action);
                            self.gesture.replace(LiveTouchGesture::PinchCooldown);
                        }
                    }
                }
                LiveTouchGesture::PinchCooldown => {}
                _ => {
                    self.cancel_touch_gesture();
                    self.levels.clear();
                    let pinch = PinchGesture::start(&event.points[0], &event.points[1]);
                    self.gesture.replace(LiveTouchGesture::Pinch(pinch));
                }
            }
            return;
        }
        let [point] = event.points.as_slice() else {
            self.cancel_touch_gesture();
            self.gesture.replace(LiveTouchGesture::Idle {
                suppress_click: true,
            });
            return;
        };
        if matches!(
            self.gesture.get(),
            LiveTouchGesture::Pinch(_) | LiveTouchGesture::PinchCooldown
        ) && event.phase != TouchPhase::Start
        {
            if matches!(event.phase, TouchPhase::End | TouchPhase::Cancel) {
                self.gesture.replace(LiveTouchGesture::Idle {
                    suppress_click: true,
                });
            }
            return;
        }
        if event.phase == TouchPhase::Cancel {
            self.cancel_touch_gesture();
            self.gesture.replace(LiveTouchGesture::Idle {
                suppress_click: true,
            });
            return;
        }
        if event.phase == TouchPhase::Start {
            self.pinch_by_touch.replace(false);
            if !self.can_stage_touch()
                || (self.shell.policy_untracked().is_touch()
                    && in_edge_guard(
                        point.page.x.0,
                        self.shell.ui_ctx.get_untracked().viewport.width.0,
                    ))
            {
                self.gesture.replace(LiveTouchGesture::Idle {
                    suppress_click: false,
                });
                return;
            }
            self.cancel_touch_gesture();
            self.levels.clear();
            let [mut width, mut height] = self.stage_size.get_untracked();
            if width <= 1. || height <= 1. {
                let ctx = self.shell.ui_ctx.get_untracked();
                width = (ctx.viewport.width.0 - untracked(|| self.sidebar())).max(1.);
                height = untracked(|| self.stage_height()).max(1.);
            }
            let fraction = point.location.x.0 / width;
            let vertical = self.start_level(fraction, height);
            self.gesture.replace(LiveTouchGesture::Pending {
                id: point.id,
                x: point.page.x.0,
                y: point.page.y.0,
                vertical,
            });
        }
        let mut gesture = self.gesture.get();
        let Some(gesture_id) = gesture.pointer_id() else {
            return;
        };
        if gesture_id != point.id {
            self.cancel_touch_gesture();
            return;
        }
        gesture.update(point.page.x.0, point.page.y.0);
        let moved = !matches!(gesture, LiveTouchGesture::Pending { .. });
        if let LiveTouchGesture::Vertical {
            y,
            vertical: Some(drag),
            ..
        } = &mut gesture
        {
            let dy = point.page.y.0 - *y;
            let (next, hit_edge) = drag.step(dy);
            if !self.levels.dragging(drag.channel()) {
                self.shell.keys.set(false);
                self.clear_hint.cancel();
                self.hint.set(String::new());
            }
            if hit_edge {
                crate::kit::trigger_haptic(self.shell.policy_untracked(), Haptic::Selection);
            }
            match drag.channel() {
                Channel::Volume => {
                    self.levels.preview_level(next);
                }
                Channel::Brightness => {
                    self.levels.light.set(if next == drag.initial() {
                        drag.previous_light()
                    } else {
                        Some(next as u8)
                    });
                }
            }
            if drag.channel() == Channel::Brightness && self.levels.light.get_untracked().is_none()
            {
                self.levels.clear();
            } else {
                self.levels.preview(drag.channel());
            }
        }
        if event.phase == TouchPhase::End {
            self.gesture.replace(LiveTouchGesture::Idle {
                suppress_click: moved,
            });
            if let LiveTouchGesture::Vertical {
                vertical: Some(drag),
                ..
            } = gesture
            {
                if drag.channel() == Channel::Volume {
                    self.levels.commit_volume();
                }
                self.levels.finish_touch();
            }
        } else {
            self.gesture.replace(gesture);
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
                self.set_full(!self.full.get_untracked());
            },
        )
        .test_id("live-fullscreen")
    }

    fn audio_only_overlay(self) -> View {
        let ctx = self.shell.ui_ctx;
        let state_text = move || {
            if self.is_loading() {
                "仅听直播".to_owned()
            } else if self.stream.with(LiveStreamState::is_playing) {
                if self.background_audio.get() {
                    "仅听直播 · 后台播放已开启".to_owned()
                } else {
                    "仅听直播 · 正在收听".to_owned()
                }
            } else {
                "仅听直播 · 已暂停".to_owned()
            }
        };
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::BoxNone)
            .test_id("live-audio-only")
            .items_center()
            .justify_center()
            .px(px(tokens::space::LG))
            .child(
                view()
                    .items_center()
                    .justify_center()
                    .gap(px(tokens::space::SM))
                    .px(px(tokens::space::LG))
                    .py(px(tokens::space::MD))
                    .rounded(px(tokens::radius::MD))
                    .bg(tokens::player::floating_btn_bg())
                    .border_1()
                    .border_color(tokens::hairline_strong)
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(tokens::space::XS))
                            .child(dynamic(move || {
                                if self.is_loading() {
                                    ui_nsh_widgets::controls::loading_spinner(18., || {
                                        tokens::ACCENT.rgba()
                                    })
                                    .into_element()
                                } else {
                                    ui_nsh_widgets::icons::icon(BROADCAST, 20., || {
                                        tokens::ACCENT.rgba()
                                    })
                                    .into_element()
                                }
                            }))
                            .child(
                                text(state_text)
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).body)
                                    })
                                    .text_color(rgb(tokens::player::INK))
                                    .font_weight(FontWeight::MEDIUM)
                                    .number_of_lines(1),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(tokens::space::SM))
                            .child(
                                crate::kit::controls::pill_button(
                                    ctx,
                                    Some(LIVE),
                                    "恢复画面",
                                    || false,
                                    || true,
                                    move || {
                                        self.shell.note_touch_input();
                                        self.set_audio_only(false);
                                    },
                                )
                                .test_id("live-restore-video"),
                            )
                            .child(when(
                                move || self.shell.background_audio,
                                move || {
                                    crate::kit::controls::pill_button(
                                        ctx,
                                        Some(SOUND),
                                        move || {
                                            if self.background_audio.get() {
                                                "后台已开"
                                            } else {
                                                "后台播放"
                                            }
                                        },
                                        || false,
                                        move || self.background_audio.get(),
                                        move || {
                                            self.shell.note_touch_input();
                                            self.toggle_background_audio();
                                        },
                                    )
                                    .test_id("live-background-audio")
                                },
                            )),
                    ),
            )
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
                            .prop("prepareSurface", move || json!(!self.audio_only.get()))
                            .prop("volume", move || json!(self.levels.volume.get().fraction()))
                            .prop("audioDelayMs", move || {
                                json!(self.shell.preferences.with(|p| p.audio_delay_ms))
                            })
                            .prop("windowBrightness", move || {
                                let override_level = !ctx.get().is_tv()
                                    && !self.audio_only.get()
                                    && !self.shell.in_pip.get();
                                json!(if override_level {
                                    self.levels.light.get().unwrap_or_default()
                                } else {
                                    0
                                })
                            })
                            .prop("pictureFit", move || json!(self.active_fit()))
                            .prop("overlay", self.danmaku_overlay)
                            .prop("danmaku", move || Value::Bool(self.danmaku_active()))
                            .element_ref(&self.video)
                            .absolute()
                            .inset_0()
                            .prop("source", self.source)
                            .on_native_event(move |e: &NativeEvent| self.event(e)),
                    )
                    .child(when(
                        move || !self.shell.in_pip.get() && self.audio_only.get(),
                        move || {
                            view()
                                .absolute()
                                .inset_0()
                                .bg(rgb(0x151920))
                                .pointer_events(PointerEvents::None)
                        },
                    ))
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
                                    .transcript(self, move || {
                                        self.set_overlay(LiveOverlay::None);
                                        self.reveal();
                                    })
                                    .into_element()
                            } else {
                                self.chat.panel(self, true).into_element()
                            }),
                            LiveOverlay::Shields => {
                                Some(self.chat.interactions.shields_sheet(self).into_element())
                            }
                            LiveOverlay::Medals => {
                                Some(self.chat.interactions.medals_sheet(self).into_element())
                            }
                            LiveOverlay::MessageActions => Some(
                                self.chat
                                    .interactions
                                    .message_actions_sheet(self)
                                    .into_element(),
                            ),
                            LiveOverlay::ReportDanmaku => {
                                Some(self.chat.interactions.report_sheet(self).into_element())
                            }
                            LiveOverlay::Share => Some(self.chat.share_sheet(self).into_element()),
                            LiveOverlay::ShareDm => {
                                let id = self.room.get_untracked();
                                let card = app_core::messages::ShareCard {
                                    title: self.title.get_untracked(),
                                    description: self.info.get_untracked(),
                                    cover: None,
                                    url: format!("https://live.bilibili.com/{id}"),
                                    source: app_core::messages::ShareSource::Live,
                                };
                                Some(
                                    crate::features::feed::notifications::share_modal(
                                        self.shell,
                                        card,
                                        move || {
                                            self.set_overlay(LiveOverlay::None);
                                            self.reveal();
                                        },
                                        move |msg| self.notify(msg.to_owned()),
                                    )
                                    .into_element(),
                                )
                            }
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
                    let s = state.status()?;
                    (s.width > 0 && s.height > 0).then(|| format!("{} × {}", s.width, s.height))
                })
                .unwrap_or_default()
        })
        .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
        .text_color(rgb(tokens::player::MUTED))
        .number_of_lines(1)
    }

    fn chrome(self) -> View {
        let ctx = self.shell.ui_ctx;
        let stage_overlay = computed(move || self.stage_overlay());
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
                    .on_layout(move |b: &Bounds<Points>| {
                        self.stage_size.set([b.size.width.0, b.size.height.0]);
                    })
                    .when(self.shell.supports_playback_wheel(), |v| {
                        v.on_wheel(move |e: &WheelEvent| self.wheel(e))
                    })
                    .on_context_menu(move |_: &ContextMenuEvent| {
                        if self.overlay.get_untracked() != LiveOverlay::Locked
                            && !self.shell.in_pip.get_untracked()
                        {
                            self.shell.note_touch_input();
                            self.open_more_tools(None);
                        }
                    })
                    .on_press(move |e: &PressEvent| {
                        if self.suppress_click() {
                            return;
                        }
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
                    .on_touch(move |e: &TouchEvent| self.stage_touch(e))
                    .on_pinch_end(move |e: &GestureEvent| self.pinch_end_fallback(e.value))
                    .child(dynamic(move || {
                        if self.audio_only.get() || self.stream.with(LiveStreamState::is_failed) {
                            return None;
                        }
                        match stage_overlay.get() {
                            StageOverlay::None => None,
                            StageOverlay::Loading => Some(
                                ui_nsh_widgets::player::waiting_spinner(
                                    ctx.get().is_tv(),
                                    "加载中",
                                )
                                .into_element(),
                            ),
                            StageOverlay::Buffering => Some(
                                ui_nsh_widgets::player::waiting_spinner(
                                    ctx.get().is_tv(),
                                    "缓冲中",
                                )
                                .into_element(),
                            ),
                            StageOverlay::Paused => Some(
                                view()
                                    .test_id("live-paused-icon")
                                    .role(AccessibilityRole::Button)
                                    .label("继续直播")
                                    .size(move || {
                                        px(if ctx.get().is_tv() {
                                            64.
                                        } else {
                                            tokens::MIN_TOUCH_TARGET
                                        })
                                    })
                                    .rounded(px(tokens::radius::PILL))
                                    .when(ctx.get().is_tv(), |v| {
                                        v.bg(tokens::player::floating_btn_bg())
                                            .border_1()
                                            .border_color(tokens::hairline_strong)
                                    })
                                    .when(!ctx.get().is_tv(), |v| {
                                        v.bg(rgb(tokens::player::SCRIM)
                                            .opacity(tokens::player::COVER_ICON_BG_ALPHA))
                                    })
                                    .items_center()
                                    .justify_center()
                                    .active(|s| s.opacity(0.76))
                                    .on_press(move || {
                                        self.shell.note_touch_input();
                                        self.activate(Tool::Play);
                                    })
                                    .child(ui_nsh_widgets::icons::icon(
                                        PLAY_SOLID,
                                        if ctx.get().is_tv() { 26. } else { 22. },
                                        || rgb(tokens::player::INK),
                                    ))
                                    .into_element(),
                            ),
                            StageOverlay::Retry(message) => Some(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(tokens::space::SM))
                                    .px(px(tokens::space::LG))
                                    .py(px(tokens::space::SM + 2.))
                                    .bg(tokens::player::floating_btn_bg())
                                    .border_1()
                                    .border_color(tokens::hairline_strong)
                                    .rounded(px(tokens::radius::MD))
                                    .child(ui_nsh_widgets::controls::loading_spinner(15., || {
                                        rgb(tokens::player::INK)
                                    }))
                                    .child(
                                        text(message)
                                            .text_size(move || {
                                                px(TypeScale::for_distance(ctx.get().distance).body)
                                            })
                                            .text_color(rgb(tokens::player::INK))
                                            .number_of_lines(2),
                                    )
                                    .into_element(),
                            ),
                            StageOverlay::Notice(message) if !ctx.get().is_tv() => Some(
                                ui_nsh_widgets::player::hud_notice(message, ctx).into_element(),
                            ),
                            StageOverlay::Notice(message) => Some(
                                view()
                                    .px(px(tokens::space::LG))
                                    .py(px(tokens::space::SM + 2.))
                                    .bg(tokens::player::floating_btn_bg())
                                    .border_1()
                                    .border_color(tokens::hairline_strong)
                                    .rounded(px(tokens::radius::MD))
                                    .child(
                                        text(message)
                                            .text_size(move || {
                                                px(TypeScale::for_distance(ctx.get().distance).body)
                                            })
                                            .text_color(rgb(tokens::player::INK))
                                            .number_of_lines(2),
                                    )
                                    .into_element(),
                            ),
                        }
                    })),
            )
            .child(when(
                move || self.audio_only.get() && !self.stream.with(LiveStreamState::is_failed),
                move || self.audio_only_overlay(),
            ))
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
                        && self.chat.has_fullscreen_notice()
                },
                move || {
                    self.chat.fullscreen_notice(ctx, self.visible, move || {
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
                                .child(dynamic(move || {
                                    let policy = ctx.get();
                                    let height = if policy.is_tv() {
                                        96.
                                    } else {
                                        72. + policy.safe_area.top
                                    };
                                    top_scrim(height)
                                }))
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
                                        .child(when(
                                            move || {
                                                self.expanded()
                                                    && self.chat.enabled.get()
                                                    && !ctx.get().is_tv()
                                            },
                                            move || {
                                                hud_chip(
                                                    ctx,
                                                    "互动消息",
                                                    || false,
                                                    move || {
                                                        self.overlay.get()
                                                            == LiveOverlay::ChatTranscript
                                                    },
                                                    move || {
                                                        self.shell.note_touch_input();
                                                        self.set_overlay(
                                                            LiveOverlay::ChatTranscript,
                                                        );
                                                    },
                                                )
                                                .test_id("live-chat")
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
                                .child(dynamic(move || {
                                    let policy = ctx.get();
                                    let height = if policy.is_tv() {
                                        88.
                                    } else {
                                        68. + policy.safe_area.bottom
                                    };
                                    bottom_scrim(height)
                                }))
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
                move || {
                    stage_side(false)
                        .gap(px(tokens::space::SM))
                        .child(self.control(Tool::Rotate))
                        .child(self.control(Tool::OrientationLock))
                },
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

        let automatic_hls = LiveStreamState::Active {
            session_id: 1,
            playback: playback.clone(),
            transport: Transport::Hls,
            line: 0,
            origin: RouteOrigin::Automatic,
            status: LiveStatus::initial(1, true),
        };
        assert_eq!(
            automatic_hls.auto_fallback_transport(true),
            Some(Transport::Flv)
        );
        assert_eq!(automatic_hls.auto_fallback_transport(false), None);

        let automatic_flv = LiveStreamState::Active {
            session_id: 4,
            playback: playback.clone(),
            transport: Transport::Flv,
            line: 0,
            origin: RouteOrigin::Automatic,
            status: LiveStatus::initial(4, true),
        };
        assert_eq!(
            automatic_flv.auto_fallback_transport(true),
            Some(Transport::Hls)
        );

        let manual = LiveStreamState::Active {
            session_id: 2,
            playback: playback.clone(),
            transport: Transport::Hls,
            line: 0,
            origin: RouteOrigin::Manual,
            status: LiveStatus::initial(2, true),
        };
        assert_eq!(manual.auto_fallback_transport(true), None);

        let already_fallback = LiveStreamState::Active {
            session_id: 3,
            playback,
            transport: Transport::Flv,
            line: 0,
            origin: RouteOrigin::AutoFallback,
            status: LiveStatus::initial(3, true),
        };
        assert_eq!(already_fallback.auto_fallback_transport(true), None);
    }

    #[test]
    fn live_overlay_variants_keep_typed_menu_and_consistent_gating() {
        let quality = LiveOverlay::Menu {
            kind: LiveMenuKind::Quality,
            parent: None,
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
        for modal in [
            LiveOverlay::Shields,
            LiveOverlay::Medals,
            LiveOverlay::MessageActions,
            LiveOverlay::ReportDanmaku,
        ] {
            assert!(modal.blocks_shortcuts());
            assert!(modal.blocks_wheel());
            assert!(modal.blocks_auto_hide());
            assert!(!modal.allows_hud(true));
            assert!(!modal.shows_chat_preview());
            assert!(!modal.repeat_step_keys());
        }
    }

    #[test]
    fn live_status_deserializes_background_audio_contract() {
        let status = LiveStatus::from(RawStatus {
            id: 9,
            phase: "ready".into(),
            requested: true,
            playing: true,
            background_audio: true,
            ..RawStatus::default()
        });
        assert!(status.background_audio);
        assert!(status.playing);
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
        assert_eq!(failed.auto_fallback_transport(true), None);
    }

    #[component]
    fn LiveWheelFixture() -> impl IntoElement {
        crate::with_shell(|shell| {
            let room_id = NonZeroU64::new(42).unwrap();
            let overlay = signal(LiveOverlay::None);
            let mut status = LiveStatus::initial(1, true);
            status.first_frame = true;
            status.foreground = true;
            let r = Room {
                audio_only: signal(false),
                background_audio: signal(false),
                trace_target: signal(None),
                trace_task: Task::new(),
                shell,
                on_back: stored(Rc::new(|| {})),
                change: stored(Rc::new(|_| {})),
                room: signal(room_id),
                original: room_id,
                request: Task::new(),
                info_request: Task::new(),
                stall: Task::new(),
                policy: stored(QualityState::new(live::Quality::default())),
                stream: signal(LiveStreamState::Active {
                    session_id: 1,
                    playback: Rc::new(sample_playback(10000)),
                    transport: Transport::Hls,
                    line: 0,
                    origin: RouteOrigin::Manual,
                    status,
                }),
                overlay,
                title: signal("测试直播间".into()),
                info: signal(String::new()),
                quality: signal("原画".into()),
                full: signal(true),
                picture_fit: signal(PictureFit::Auto),
                stage_size: signal([0., 0.]),
                gesture: stored(LiveTouchGesture::Idle {
                    suppress_click: false,
                }),
                pinch_by_touch: stored(false),
                chat: chat::Chat::new(shell, overlay),
                danmaku_overlay: signal(Value::Null),
                danmaku_floor: stored(0),
                danmaku_session: stored(None),
                danmaku_was_active: stored(false),
                hint: signal(String::new()),
                clear_hint: Task::new(),
                levels: Levels::new(shell, false, None),
                statistics: statistics::Statistics::new(shell),
                sleep_menu: sleep_timer::Menu::new(shell, false),
                video: element_ref(),
                source: signal(json!({"id": 1})),
                tools: computed(move || vec![Tool::Play, Tool::Sound, Tool::Lock]),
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
                audio_delay_save: Task::new(),
                audio_delay_dirty: stored(None),
            };
            r.chat
                .seed_follow(mobile_client::catalog::engagement::Follow {
                    actor: NonZeroU64::MIN,
                    owner: NonZeroU64::new(2).unwrap(),
                    following: false,
                    blocked: false,
                });
            on_host_event("giligili.testLock", move |_| {
                r.set_locked(true);
                r.lock.hide_hint();
            });
            on_host_event("giligili.testResetVolume", move |_| {
                r.levels.set_level(100);
                r.levels.flush_volume();
            });
            shell.on_shortcut(move |key| {
                if key == "l" {
                    r.activate(Tool::Lock);
                }
            });
            shell.on_key(move |key| {
                r.key(key);
            });
            r.render()
        })
    }

    fn open_live_fixture(
        storage: &mobile_client::IsolatedProcessGuard,
        width: u16,
    ) -> Result<(tempfile::TempDir, nsh_testing::Headless), String> {
        use nsh_core::platform::Os;
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};

        let private = tempfile::tempdir().map_err(|e| e.to_string())?;
        let root = windowed_root::<LiveWheelFixture>()
            .app_id("io.github.giligili.live-wheel")
            .capabilities_json(r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.testLock","giligili.testResetVolume"]}"#);
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(f32::from(width)),
            height: px(760.),
        };
        cfg.support_dir = Some(private.path().join("runtime"));
        cfg.data_dir = Some(private.path().join("state"));
        cfg.host.send(
            "giligili.environment",
            json!({
                "tv": false,
                "device_kind": "handheld",
                "smallest_width_dp": width,
                "secure_storage": false,
                "offline_replay": true,
                "files": storage.files(),
                "cache": storage.cache()
            }),
        )?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        cfg.host
            .handle("giligili.fullscreen", |call| call.resolve(Value::Null));
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.wait_for("id:live-stage")?;
        Ok((private, ui))
    }

    fn live_volume(ui: &nsh_testing::Headless) -> Result<f64, String> {
        ui.screen()
            .native_component("id:live-player")?
            .and_then(|player| player.props.get("volume")?.as_f64())
            .ok_or_else(|| "missing live volume".to_owned())
    }

    fn wait_live_volume_saved(ui: &mut nsh_testing::Headless, expected: u16) -> Result<(), String> {
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if mobile_client::preferences::Preferences::load()
                .is_ok_and(|p| p.volume_level == expected)
            {
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                let actual = mobile_client::preferences::Preferences::load()
                    .map(|p| p.volume_level)
                    .ok();
                return Err(format!(
                    "expected persisted live volume {expected}, got {actual:?}"
                ));
            }
            let _ = ui.wait_until("pump", Duration::from_millis(25), |_| false);
        }
    }

    fn reset_live_volume(ui: &mut nsh_testing::Headless) -> Result<(), String> {
        ui.send_host_event("giligili.testResetVolume", json!(true))?;
        wait_live_volume_saved(ui, 100)
    }

    #[test]
    fn phone_live_follow_recovers_when_account_changed() -> Result<(), String> {
        let storage = crate::fixture_root();
        let (_private, mut ui) = open_live_fixture(&storage, 412)?;
        ui.press("id:live-fullscreen")?;
        ui.wait_for("id:live-follow")?;
        ui.press("id:live-follow")?;
        ui.wait_for("text:无法更改关注状态，请检查主账号")?;
        assert!(ui.shows("＋ 关注"));
        assert!(!ui.shows("处理中"));
        Ok(())
    }

    #[test]
    fn phone_live_ignores_wheel_and_keyboard_while_tablet_keeps_wheel() -> Result<(), String> {
        use nsh_core::geometry::point;

        let storage = crate::fixture_root();
        let (_phone_dir, mut phone) = open_live_fixture(&storage, 412)?;
        assert_eq!(live_volume(&phone)?, 1.);
        phone.wheel("id:live-stage", point(px(0.), px(24.)))?;
        assert_eq!(live_volume(&phone)?, 1.);
        assert!(phone.screen().id("id:player-level").is_err());

        phone.send_host_event("giligili.shortcut", json!("l"))?;
        assert!(phone.screen().id("id:locked-stage").is_err());
        phone.send_host_event("giligili.key", json!("menu"))?;
        assert!(phone.screen().id("id:more-tools").is_err());

        phone.send_host_event("giligili.testLock", json!(true))?;
        phone.wait_for("id:locked-stage")?;
        assert!(phone.screen().id("id:unlock-controls").is_err());
        phone.wheel("id:locked-stage", point(px(0.), px(24.)))?;
        assert!(phone.screen().id("id:unlock-controls").is_err());

        let (_tablet_dir, mut tablet) = open_live_fixture(&storage, 800)?;
        assert_eq!(live_volume(&tablet)?, 1.);
        tablet.wheel("id:live-stage", point(px(0.), px(24.)))?;
        assert!(live_volume(&tablet)? < 1.);
        tablet.wait_for("id:player-level")?;

        tablet.send_host_event("giligili.testLock", json!(true))?;
        tablet.wait_for("id:locked-stage")?;
        assert!(tablet.screen().id("id:unlock-controls").is_err());
        tablet.wheel("id:locked-stage", point(px(0.), px(24.)))?;
        tablet.wait_for("id:unlock-controls")?;
        reset_live_volume(&mut tablet)?;
        Ok(())
    }

    #[test]
    fn live_touch_pinch_and_vertical_levels_work_on_phone_and_tablet() -> Result<(), String> {
        use nsh_core::geometry::point;
        use nsh_testing::{Headless, TouchAction, TouchPointer};

        fn prop_f64(ui: &Headless, name: &str) -> Result<f64, String> {
            ui.screen()
                .native_component("id:live-player")?
                .and_then(|player| player.props.get(name)?.as_f64())
                .ok_or_else(|| format!("missing live {name}"))
        }

        fn pinch(ui: &mut Headless, spread: bool) -> Result<(), String> {
            let stage = "id:live-stage";
            let bounds = ui
                .screen()
                .layout(stage)?
                .ok_or("missing live-stage")?
                .bounds;
            let cx = bounds.size.width.0 * 0.5;
            let cy = bounds.size.height.0 * 0.5;
            let (start, end) = if spread { (40., 120.) } else { (120., 40.) };
            ui.touch(&[
                TouchPointer::new(
                    1,
                    vec![
                        TouchAction::Down {
                            target: stage.into(),
                            position: Some(point(px(cx - start), px(cy))),
                        },
                        TouchAction::Move {
                            position: point(px(cx - end), px(cy)),
                        },
                        TouchAction::Up,
                    ],
                ),
                TouchPointer::new(
                    2,
                    vec![
                        TouchAction::Down {
                            target: stage.into(),
                            position: Some(point(px(cx + start), px(cy))),
                        },
                        TouchAction::Move {
                            position: point(px(cx + end), px(cy)),
                        },
                        TouchAction::Up,
                    ],
                ),
            ])
        }

        fn vertical_drag(
            ui: &mut Headless,
            x_fraction: f32,
            dy: f32,
            end: TouchAction,
        ) -> Result<(), String> {
            let stage = "id:live-stage";
            let bounds = ui
                .screen()
                .layout(stage)?
                .ok_or("missing live-stage")?
                .bounds;
            let x = bounds.size.width.0 * x_fraction;
            let y = bounds.size.height.0 * 0.5;
            ui.touch(&[TouchPointer::new(
                1,
                vec![
                    TouchAction::Down {
                        target: stage.into(),
                        position: Some(point(px(x), px(y))),
                    },
                    TouchAction::Move {
                        position: point(px(x), px(y + dy)),
                    },
                    end,
                ],
            )])
        }

        let auto_fit = fit_index(PictureFit::Auto) as f64;
        let crop_fit = fit_index(PictureFit::Crop) as f64;

        let storage = crate::fixture_root();
        let (_dir, mut ui) = open_live_fixture(&storage, 412)?;
        ui.native_event(
            "id:live-player",
            "status",
            json!({
                "id": 1,
                "phase": "ready",
                "requested": true,
                "playing": true,
                "foreground": true,
                "firstFrame": true,
                "systemLight": 60,
                "width": 1920,
                "height": 1080
            }),
        )?;
        assert_eq!(prop_f64(&ui, "pictureFit")?, auto_fit);

        pinch(&mut ui, false)?;
        assert_eq!(prop_f64(&ui, "pictureFit")?, auto_fit);
        assert!(ui.screen().id("id:live-follow").is_ok());

        pinch(&mut ui, true)?;
        assert_eq!(prop_f64(&ui, "pictureFit")?, auto_fit);

        pinch(&mut ui, true)?;
        assert_eq!(prop_f64(&ui, "pictureFit")?, crop_fit);
        pinch(&mut ui, false)?;
        assert_eq!(prop_f64(&ui, "pictureFit")?, auto_fit);
        pinch(&mut ui, false)?;
        assert_eq!(prop_f64(&ui, "pictureFit")?, auto_fit);

        vertical_drag(&mut ui, 0.8, 80., TouchAction::Cancel)?;
        assert_eq!(prop_f64(&ui, "volume")?, 1.);
        let bounds = ui
            .screen()
            .layout("id:live-stage")?
            .ok_or("missing live-stage")?
            .bounds;
        let rx = bounds.size.width.0 * 0.8;
        let ry = bounds.size.height.0 * 0.5;
        ui.touch(&[TouchPointer::new(
            1,
            vec![
                TouchAction::Down {
                    target: "id:live-stage".into(),
                    position: Some(point(px(rx), px(ry))),
                },
                TouchAction::Move {
                    position: point(px(rx), px(ry + 80.)),
                },
            ],
        )])?;
        let volume = prop_f64(&ui, "volume")?;
        assert!(volume < 1. && volume > 0.);
        ui.wait_for("id:player-level")?;
        ui.touch(&[TouchPointer::new(1, vec![TouchAction::Up])])?;

        vertical_drag(&mut ui, 0.2, -70., TouchAction::Cancel)?;
        assert_eq!(prop_f64(&ui, "windowBrightness")?, 0.);
        vertical_drag(&mut ui, 0.2, -70., TouchAction::Up)?;
        let brightness = prop_f64(&ui, "windowBrightness")?;
        assert!(brightness > 60. && brightness <= 100.);

        vertical_drag(&mut ui, 0.5, -90., TouchAction::Up)?;
        assert_eq!(prop_f64(&ui, "volume")?, volume);
        assert_eq!(prop_f64(&ui, "windowBrightness")?, brightness);

        ui.native_event("id:live-player", "systemBrightness", json!({"level": 35}))?;
        ui.native_event(
            "id:live-player",
            "status",
            json!({
                "id": 1,
                "phase": "ready",
                "requested": true,
                "playing": true,
                "foreground": true,
                "firstFrame": true,
                "systemLight": 35,
                "width": 1920,
                "height": 1080
            }),
        )?;
        assert_eq!(prop_f64(&ui, "windowBrightness")?, 0.);
        assert_eq!(prop_f64(&ui, "volume")?, volume);

        ui.send_host_event("giligili.testLock", json!(true))?;
        ui.wait_for("id:locked-stage")?;
        assert_eq!(prop_f64(&ui, "pictureFit")?, auto_fit);
        reset_live_volume(&mut ui)?;
        Ok(())
    }

    #[test]
    fn live_remembers_volume_across_reopen_and_ignores_cancelled_drag() -> Result<(), String> {
        use nsh_core::geometry::point;
        use nsh_testing::{TouchAction, TouchPointer};

        let drag_volume =
            |ui: &mut nsh_testing::Headless, dy: f32, end: TouchAction| -> Result<(), String> {
                let bounds = ui
                    .screen()
                    .layout("id:live-stage")?
                    .ok_or("missing live-stage")?
                    .bounds;
                let x = bounds.size.width.0 * 0.8;
                let y = bounds.size.height.0 * 0.5;
                ui.touch(&[TouchPointer::new(
                    1,
                    vec![
                        TouchAction::Down {
                            target: "id:live-stage".into(),
                            position: Some(point(px(x), px(y))),
                        },
                        TouchAction::Move {
                            position: point(px(x), px(y + dy)),
                        },
                        end,
                    ],
                )])
            };

        let storage = crate::fixture_root();
        let expected = {
            let (_dir, mut phone) = open_live_fixture(&storage, 412)?;
            assert_eq!(live_volume(&phone)?, 1.);

            drag_volume(&mut phone, 80., TouchAction::Cancel)?;
            assert_eq!(live_volume(&phone)?, 1.);
            assert_eq!(
                mobile_client::preferences::Preferences::load()
                    .map_err(|e| e.to_string())?
                    .volume_level,
                100
            );

            drag_volume(&mut phone, 80., TouchAction::Up)?;
            let lowered = live_volume(&phone)?;
            assert!(lowered > 0. && lowered < 1.);
            let expected_level = (lowered * 100.).round() as u16;
            wait_live_volume_saved(&mut phone, expected_level)?;
            lowered
        };

        {
            let (_dir, mut reopened) = open_live_fixture(&storage, 800)?;
            assert_eq!(live_volume(&reopened)?, expected);
            reset_live_volume(&mut reopened)?;
        }

        Ok(())
    }

    #[component]
    fn LiveAudioDelayFixture() -> impl IntoElement {
        crate::with_shell(|shell| {
            let room_id = NonZeroU64::new(42).unwrap();
            let overlay = signal(LiveOverlay::None);
            let mut status = LiveStatus::initial(1, true);
            status.first_frame = true;
            status.foreground = true;
            let r = Room {
                audio_only: signal(false),
                background_audio: signal(false),
                trace_target: signal(None),
                trace_task: Task::new(),
                shell,
                on_back: stored(Rc::new(|| {})),
                change: stored(Rc::new(|_| {})),
                room: signal(room_id),
                original: room_id,
                request: Task::new(),
                info_request: Task::new(),
                stall: Task::new(),
                policy: stored(QualityState::new(live::Quality::default())),
                stream: signal(LiveStreamState::Active {
                    session_id: 1,
                    playback: Rc::new(sample_playback(10000)),
                    transport: Transport::Hls,
                    line: 0,
                    origin: RouteOrigin::Manual,
                    status,
                }),
                overlay,
                title: signal("测试直播间".into()),
                info: signal(String::new()),
                quality: signal("原画".into()),
                full: signal(false),
                picture_fit: signal(PictureFit::Auto),
                stage_size: signal([0., 0.]),
                gesture: stored(LiveTouchGesture::Idle {
                    suppress_click: false,
                }),
                pinch_by_touch: stored(false),
                chat: chat::Chat::new(shell, overlay),
                danmaku_overlay: signal(Value::Null),
                danmaku_floor: stored(0),
                danmaku_session: stored(None),
                danmaku_was_active: stored(false),
                hint: signal(String::new()),
                clear_hint: Task::new(),
                levels: Levels::new(shell, false, None),
                statistics: statistics::Statistics::new(shell),
                sleep_menu: sleep_timer::Menu::new(shell, false),
                video: element_ref(),
                source: signal(json!({"id": 1})),
                tools: computed(move || {
                    vec![
                        Tool::Play,
                        Tool::Refresh,
                        Tool::Chat,
                        Tool::Quality,
                        Tool::Sound,
                        Tool::More,
                    ]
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
                audio_delay_save: Task::new(),
                audio_delay_dirty: stored(None),
            };
            shell.on_key(move |key| {
                r.key(key);
            });
            r.render()
        })
    }

    fn live_audio_delay(ui: &nsh_testing::Headless) -> Result<i64, String> {
        ui.screen()
            .native_component("id:live-player")?
            .and_then(|player| player.props.get("audioDelayMs")?.as_i64())
            .ok_or_else(|| "missing live audioDelayMs".to_owned())
    }

    #[test]
    fn tv_live_audio_delay_updates_native_prop_resets_and_restores_focus() -> Result<(), String> {
        use nsh_core::platform::Os;
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};

        let storage = crate::fixture_root();
        let open = |tv: bool, width: f32| -> Result<(tempfile::TempDir, Headless), String> {
            let private = tempfile::tempdir().map_err(|e| e.to_string())?;
            let root = windowed_root::<LiveAudioDelayFixture>()
                .app_id("io.github.giligili.live-delay")
                .capabilities_json(r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.shortcut","giligili.codecs","giligili.fullscreen"]}"#);
            let mut cfg = EngineConfig::new(root);
            cfg.environment.os = Os::Android;
            cfg.viewport = Size {
                width: px(width),
                height: px(540.),
            };
            cfg.support_dir = Some(private.path().join("runtime"));
            cfg.data_dir = Some(private.path().join("state"));
            cfg.host.send(
                "giligili.environment",
                json!({
                    "tv": tv,
                    "device_kind": if tv { "android_tv" } else { "handheld" },
                    "smallest_width_dp": width as u16,
                    "secure_storage": false,
                    "offline_replay": true,
                    "files": storage.files(),
                    "cache": storage.cache()
                }),
            )?;
            cfg.host
                .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
            cfg.host
                .handle("giligili.fullscreen", |call| call.resolve(Value::Null));
            let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
            ui.first_render()?;
            ui.wait_for("id:live-stage")?;
            Ok((private, ui))
        };

        let (_tablet_dir, mut tablet) = open(false, 840.)?;
        assert_eq!(live_audio_delay(&tablet)?, 0);
        tablet.send_host_event("giligili.key", json!("menu"))?;
        assert!(tablet.screen().id("id:live-more-sound").is_err());
        tablet.wait_for("id:live-more-audio-delay")?;
        tablet.press("id:live-more-audio-delay")?;
        tablet.wait_for("id:live-audio-delay")?;
        tablet.press("id:live-audio-delay-minus-25")?;
        assert_eq!(live_audio_delay(&tablet)?, -25);
        tablet.press("id:live-audio-delay-minus-100")?;
        assert_eq!(live_audio_delay(&tablet)?, -125);
        tablet.press("id:live-audio-delay-plus-100")?;
        assert_eq!(live_audio_delay(&tablet)?, -25);
        tablet.press("id:live-audio-delay-reset")?;
        assert_eq!(live_audio_delay(&tablet)?, 0);
        tablet.send_host_event("giligili.key", json!("back"))?;
        tablet.wait_for("id:live-more-audio-delay")?;

        let (_tv_dir, mut tv) = open(true, 960.)?;
        assert_eq!(live_audio_delay(&tv)?, 0);
        tv.send_host_event("giligili.key", json!("menu"))?;
        tv.wait_for("id:live-more-audio-delay")?;
        tv.press("id:live-more-audio-delay")?;
        tv.wait_for("id:live-audio-delay")?;

        tv.send_host_event("giligili.key", json!("left"))?;
        assert_eq!(live_audio_delay(&tv)?, -25);
        tv.send_host_event("giligili.key", json!("pageUp"))?;
        assert_eq!(live_audio_delay(&tv)?, -125);
        tv.send_host_event("giligili.key", json!("right"))?;
        assert_eq!(live_audio_delay(&tv)?, -100);
        tv.send_host_event("giligili.key", json!("pageDown"))?;
        assert_eq!(live_audio_delay(&tv)?, 0);
        tv.send_host_event("giligili.key", json!("left"))?;
        assert_eq!(live_audio_delay(&tv)?, -25);

        tv.send_host_event("giligili.key", json!("down"))?;
        tv.send_host_event("giligili.key", json!("ok"))?;
        assert_eq!(live_audio_delay(&tv)?, 0);

        tv.send_host_event("giligili.key", json!("back"))?;
        tv.wait_for("id:live-more-audio-delay")?;
        assert!(
            tv.screen()
                .accessibility_state("id:live-more-audio-delay")?
                .selected
        );
        tv.send_host_event("giligili.key", json!("back"))?;
        assert!(tv.screen().id("id:live-more-audio-delay").is_err());
        Ok(())
    }

    #[component]
    fn LiveDanmakuFixture() -> impl IntoElement {
        crate::with_shell(|shell| {
            let room_id = NonZeroU64::new(42).unwrap();
            let overlay = signal(LiveOverlay::None);
            let mut status = LiveStatus::initial(7, true);
            status.first_frame = true;
            status.foreground = true;
            status.playing = true;
            let chat = chat::Chat::new(shell, overlay);
            chat.room.set(Some(room_id));
            chat.actor.set(NonZeroU64::new(999));
            chat.push_test_row(1, "进全屏前的旧消息", None);
            let r = Room {
                audio_only: signal(false),
                background_audio: signal(false),
                trace_target: signal(None),
                trace_task: Task::new(),
                shell,
                on_back: stored(Rc::new(|| {})),
                change: stored(Rc::new(|_| {})),
                room: signal(room_id),
                original: room_id,
                request: Task::new(),
                info_request: Task::new(),
                stall: Task::new(),
                policy: stored(QualityState::new(live::Quality::default())),
                stream: signal(LiveStreamState::Active {
                    session_id: 7,
                    playback: Rc::new(sample_playback(10000)),
                    transport: Transport::Hls,
                    line: 0,
                    origin: RouteOrigin::Manual,
                    status,
                }),
                overlay,
                title: signal("测试直播间".into()),
                info: signal(String::new()),
                quality: signal("原画".into()),
                full: signal(false),
                picture_fit: signal(PictureFit::Auto),
                stage_size: signal([0., 0.]),
                gesture: stored(LiveTouchGesture::Idle {
                    suppress_click: false,
                }),
                pinch_by_touch: stored(false),
                chat,
                danmaku_overlay: signal(Value::Null),
                danmaku_floor: stored(0),
                danmaku_session: stored(None),
                danmaku_was_active: stored(false),
                hint: signal(String::new()),
                clear_hint: Task::new(),
                levels: Levels::new(shell, false, None),
                statistics: statistics::Statistics::new(shell),
                sleep_menu: sleep_timer::Menu::new(shell, false),
                video: element_ref(),
                source: signal(json!({"id": 7})),
                tools: computed(move || {
                    vec![
                        Tool::Play,
                        Tool::Refresh,
                        Tool::Chat,
                        Tool::Quality,
                        Tool::Sound,
                        Tool::More,
                    ]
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
                audio_delay_save: Task::new(),
                audio_delay_dirty: stored(None),
            };
            effect(move || {
                r.sync_live_danmaku();
            });
            on_back_press(move || {
                r.back();
                true
            });
            on_host_event("giligili.testChat", move |event| {
                let Some(kind) = event.as_str() else { return };
                match kind {
                    "old" => r.chat.push_test_row(1, "进全屏前的旧消息", None),
                    "history" => r.chat.push_test_history_row(1, "历史补拉弹幕", None),
                    "other" => r.chat.push_test_row(2, "全屏新弹幕", None),
                    "own" => r
                        .chat
                        .push_test_row(3, "自己发的弹幕", NonZeroU64::new(999)),
                    _ => {}
                }
            });
            r.render()
        })
    }

    #[test]
    fn phone_fullscreen_live_plays_new_chat_as_danmaku_without_bottom_left_popup()
    -> Result<(), String> {
        use nsh_core::platform::Os;
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};

        let private = crate::fixture_root();
        let root = windowed_root::<LiveDanmakuFixture>()
            .app_id("io.github.giligili.live-danmaku")
            .capabilities_json(r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.key","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.testChat"]}"#);
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(390.),
            height: px(844.),
        };
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        cfg.host.send(
            "giligili.environment",
            json!({
                "tv": false,
                "device_kind": "handheld",
                "smallest_width_dp": 390,
                "secure_storage": false,
                "offline_replay": true,
                "files": private.files(),
                "cache": private.cache()
            }),
        )?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        cfg.host
            .handle("giligili.fullscreen", |call| call.resolve(Value::Null));
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.wait_for("id:live-fullscreen")?;

        let read_player = |ui: &Headless| -> Result<(bool, Option<serde_json::Value>), String> {
            let player = ui
                .screen()
                .native_component("id:live-player")?
                .ok_or_else(|| "missing live-player".to_owned())?;
            let enabled = player
                .props
                .get("danmaku")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let overlay = player
                .props
                .get("overlay")
                .and_then(Value::as_str)
                .map(|raw| serde_json::from_str(raw).map_err(|e| e.to_string()))
                .transpose()?;
            Ok((enabled, overlay))
        };

        let (enabled, overlay) = read_player(&ui)?;
        assert!(
            !enabled,
            "portrait docked mode must not enable video danmaku"
        );
        assert!(overlay.is_none());
        ui.send_host_event("giligili.testChat", json!("old"))?;

        ui.press("id:live-fullscreen")?;
        let (enabled, overlay) = read_player(&ui)?;
        assert!(enabled, "fullscreen must enable video danmaku");
        let initial = overlay.ok_or_else(|| "missing live overlay json".to_owned())?;
        assert_eq!(initial["id"], 7);
        assert_eq!(initial["live"], true);
        assert_eq!(initial["danmaku"].as_array().map(Vec::len), Some(0));
        assert!(
            ui.screen().id("id:live-chat-notice").is_err(),
            "normal live chat must not render a floating notice card"
        );

        ui.send_host_event("giligili.testChat", json!("other"))?;
        ui.send_host_event("giligili.testChat", json!("own"))?;
        let (_, overlay) = read_player(&ui)?;
        let payload = overlay.ok_or_else(|| "missing updated live overlay".to_owned())?;
        let items = payload["danmaku"]
            .as_array()
            .ok_or_else(|| "missing danmaku array".to_owned())?;
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["text"], "全屏新弹幕");
        assert_eq!(items[0]["own"], false);
        assert_eq!(items[1]["text"], "自己发的弹幕");
        assert_eq!(items[1]["own"], true);
        assert!(items[1]["seq"].as_u64() > items[0]["seq"].as_u64());
        assert!(ui.screen().id("id:live-chat-notice").is_err());

        ui.press("id:live-chat")?;
        ui.wait_for("id:live-input")?;
        ui.back()?;
        ui.wait_for("id:live-chat-toggle")?;

        ui.press("id:live-chat-toggle")?;
        let (enabled, overlay) = read_player(&ui)?;
        assert!(!enabled);
        assert!(overlay.is_none());
        Ok(())
    }

    #[test]
    fn floating_player_only_live_expands_and_collapses_chat() -> Result<(), String> {
        use nsh_core::platform::Os;
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};

        let private = crate::fixture_root();
        let root = windowed_root::<LiveDanmakuFixture>()
            .app_id("io.github.giligili.live-floating")
            .capabilities_json(r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.multiWindow","giligili.key","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.testChat"]}"#);
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(390.),
            height: px(844.),
        };
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        cfg.host.send(
            "giligili.environment",
            json!({
                "tv": false,
                "device_kind": "handheld",
                "smallest_width_dp": 390,
                "secure_storage": false,
                "offline_replay": true,
                "files": private.files(),
                "cache": private.cache()
            }),
        )?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        cfg.host
            .handle("giligili.fullscreen", |call| call.resolve(Value::Null));
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.wait_for("id:live-fullscreen")?;

        let danmaku_enabled = |ui: &Headless| -> Result<bool, String> {
            let player = ui
                .screen()
                .native_component("id:live-player")?
                .ok_or_else(|| "missing live-player".to_owned())?;
            Ok(player
                .props
                .get("danmaku")
                .and_then(Value::as_bool)
                .unwrap_or(false))
        };

        assert!(!danmaku_enabled(&ui)?);
        assert!(ui.screen().id("id:live-chat").is_err());

        ui.send_host_event("giligili.multiWindow", json!(true))?;
        ui.set_viewport(Size {
            width: px(450.),
            height: px(450.),
        })?;
        assert!(danmaku_enabled(&ui)?);
        assert!(ui.screen().id("id:live-chat").is_ok());

        ui.set_viewport(Size {
            width: px(300.),
            height: px(560.),
        })?;
        assert!(!danmaku_enabled(&ui)?);
        assert!(ui.screen().id("id:live-chat").is_err());

        ui.send_host_event("giligili.multiWindow", json!(false))?;
        ui.set_viewport(Size {
            width: px(390.),
            height: px(844.),
        })?;
        assert!(!danmaku_enabled(&ui)?);
        assert!(ui.screen().id("id:live-chat").is_err());
        Ok(())
    }

    #[test]
    fn floating_live_focus_loss_keeps_chat_and_ignores_history_in_overlay() -> Result<(), String> {
        use nsh_core::platform::{Lifecycle, Os};
        use nsh_engine::EngineConfig;
        use nsh_testing::{Headless, windowed_root};

        let private = crate::fixture_root();
        let root = windowed_root::<LiveDanmakuFixture>()
            .app_id("io.github.giligili.live-floating-focus")
            .capabilities_json(r#"{"host":["giligili.environment","giligili.getEnvironment","giligili.multiWindow","giligili.key","giligili.shortcut","giligili.codecs","giligili.fullscreen","giligili.testChat"]}"#);
        let mut cfg = EngineConfig::new(root);
        cfg.environment.os = Os::Android;
        cfg.viewport = Size {
            width: px(390.),
            height: px(844.),
        };
        cfg.support_dir = Some(private.runtime());
        cfg.data_dir = Some(private.state());
        cfg.host.send(
            "giligili.environment",
            json!({
                "tv": false,
                "device_kind": "handheld",
                "smallest_width_dp": 390,
                "secure_storage": false,
                "offline_replay": true,
                "files": private.files(),
                "cache": private.cache()
            }),
        )?;
        cfg.host
            .handle("giligili.codecs", |call| call.resolve(json!(["video/avc"])));
        cfg.host
            .handle("giligili.fullscreen", |call| call.resolve(Value::Null));
        let mut ui = Headless::start(cfg).map_err(|e| e.to_string())?;
        ui.first_render()?;
        ui.wait_for("id:live-fullscreen")?;

        let read_overlay = |ui: &Headless| -> Result<(bool, Option<serde_json::Value>), String> {
            let player = ui
                .screen()
                .native_component("id:live-player")?
                .ok_or_else(|| "missing live-player".to_owned())?;
            let enabled = player
                .props
                .get("danmaku")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let overlay = player
                .props
                .get("overlay")
                .and_then(Value::as_str)
                .map(|raw| serde_json::from_str(raw).map_err(|e| e.to_string()))
                .transpose()?;
            Ok((enabled, overlay))
        };

        ui.send_host_event("giligili.multiWindow", json!(true))?;
        ui.set_viewport(Size {
            width: px(450.),
            height: px(450.),
        })?;
        ui.send_host_event("giligili.testChat", json!("other"))?;
        let (enabled, before) = read_overlay(&ui)?;
        assert!(enabled);
        let before_items = before
            .as_ref()
            .and_then(|v| v["danmaku"].as_array())
            .ok_or_else(|| "missing initial overlay items".to_owned())?;
        assert_eq!(before_items.len(), 1);
        let seq_before = before_items[0]["seq"].as_u64();

        ui.set_environment("inactive", |env| env.lifecycle = Lifecycle::Inactive)?;
        ui.set_environment("active", |env| env.lifecycle = Lifecycle::Active)?;
        let (enabled, after_focus) = read_overlay(&ui)?;
        assert!(enabled);
        let after_items = after_focus
            .as_ref()
            .and_then(|v| v["danmaku"].as_array())
            .ok_or_else(|| "missing overlay items after focus return".to_owned())?;
        assert_eq!(after_items.len(), 1);
        assert_eq!(after_items[0]["seq"].as_u64(), seq_before);

        ui.set_environment("background", |env| env.lifecycle = Lifecycle::Background)?;
        let (enabled, bg_overlay) = read_overlay(&ui)?;
        assert!(!enabled);
        assert!(bg_overlay.is_none());

        ui.set_environment("foreground", |env| env.lifecycle = Lifecycle::Active)?;
        ui.send_host_event("giligili.testChat", json!("history"))?;
        let (enabled, after_history) = read_overlay(&ui)?;
        assert!(enabled);
        assert_eq!(
            after_history
                .as_ref()
                .and_then(|v| v["danmaku"].as_array())
                .map(Vec::len),
            Some(0)
        );

        ui.send_host_event("giligili.testChat", json!("own"))?;
        let (_, after_live) = read_overlay(&ui)?;
        let live_items = after_live
            .as_ref()
            .and_then(|v| v["danmaku"].as_array())
            .ok_or_else(|| "missing live items".to_owned())?;
        assert_eq!(live_items.len(), 1);
        assert_eq!(live_items[0]["text"], "自己发的弹幕");
        Ok(())
    }
}
