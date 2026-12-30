mod audio;
mod caption_drag;
mod captions;
mod cast;
mod chrome_touch;
mod chrome_tv;
mod comments;
mod controls;
mod credits;
mod hold;
mod inline;
mod keyboard;
mod large_screen;
mod layers;
mod levels;
mod options;
mod phone;
mod phone_menu;
mod picture;
mod popover;
mod recovery;
mod sequence;
pub(super) use sequence::Playlist;
mod session;
mod speed;
mod story;
mod time;
mod timeline;
mod transcript;

use nsh_core::time::{Instant, now};
use std::{
    cell::RefCell,
    num::NonZeroU32,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

use app_core::{offline::Kind, streams::PlaybackAccess};
use media_core::{
    playback::{Mode, Picture},
    playlist::{EndBehavior, Order},
};
use nsh_client::{
    captions::Selection as CaptionChoice,
    catalog::{Card, Clip, Detail},
    comments::{Comments, Control},
    playback::{Choices, Playback, Source},
    playlist::{Move, Trail},
    preferences::{CaptionPosition, subtitles::Scales as CaptionScales},
};
use nsh_core::{TouchEvent, TouchPhase};
use serde_json::json;

use super::*;
use crate::{policy::UiFamily, stage::MediaStage};

#[derive(Default, Clone, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RawStatus {
    id: i64,
    phase: String,
    foreground: bool,
    requested: bool,
    video_failure: bool,
    error_category: String,
    system_light: Option<u8>,
    first_frame: bool,
    audio_ready: bool,
    background_audio: bool,
    first_frame_ms: i64,
    playing: bool,
    position_ms: u64,
    external_seek_revision: u64,
    buffered_ms: u64,
    duration_ms: u64,
    speed: f64,
    width: u32,
    height: u32,
    pixel_ratio: f32,
    decoder: String,
    rendered_frames: u64,
    dropped_frames: u64,
    candidate: u32,
    released: bool,
    error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NativeErrorCategory {
    AudioOutput,
    Decoder,
    Io,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum NativeState {
    Loading,
    Buffering,
    Playing,
    Paused,
    Ended {
        released: bool,
    },
    Released,
    Error {
        category: NativeErrorCategory,
        video_failure: bool,
        message: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct NativeStatus {
    id: i64,
    state: NativeState,
    foreground: bool,
    requested: bool,
    system_light: Option<u8>,
    first_frame: bool,
    audio_ready: bool,
    background_audio: bool,
    first_frame_ms: i64,
    playing: bool,
    position_ms: u64,
    external_seek_revision: u64,
    buffered_ms: u64,
    duration_ms: u64,
    speed: f64,
    width: u32,
    height: u32,
    pixel_ratio: f32,
    decoder: String,
    rendered_frames: u64,
    dropped_frames: u64,
    candidate: u32,
}

impl From<RawStatus> for NativeStatus {
    fn from(raw: RawStatus) -> Self {
        let state = match raw.phase.as_str() {
            "error" => NativeState::Error {
                category: match raw.error_category.as_str() {
                    "audio_output" => NativeErrorCategory::AudioOutput,
                    "decoder" => NativeErrorCategory::Decoder,
                    "io" => NativeErrorCategory::Io,
                    _ => NativeErrorCategory::Other,
                },
                video_failure: raw.video_failure,
                message: raw.error,
            },
            "ended" => NativeState::Ended {
                released: raw.released,
            },
            _ if raw.released => NativeState::Released,
            "buffering" => NativeState::Buffering,
            "ready" => {
                if raw.playing {
                    NativeState::Playing
                } else {
                    NativeState::Paused
                }
            }
            "paused" => NativeState::Paused,
            _ => NativeState::Loading,
        };
        Self {
            id: raw.id,
            state,
            foreground: raw.foreground,
            requested: raw.requested,
            system_light: raw.system_light,
            first_frame: raw.first_frame,
            audio_ready: raw.audio_ready,
            background_audio: raw.background_audio,
            first_frame_ms: raw.first_frame_ms,
            playing: raw.playing,
            position_ms: raw.position_ms,
            external_seek_revision: raw.external_seek_revision,
            buffered_ms: raw.buffered_ms,
            duration_ms: raw.duration_ms,
            speed: raw.speed,
            width: raw.width,
            height: raw.height,
            pixel_ratio: raw.pixel_ratio,
            decoder: raw.decoder,
            rendered_frames: raw.rendered_frames,
            dropped_frames: raw.dropped_frames,
            candidate: raw.candidate,
        }
    }
}

impl NativeStatus {
    fn initial(id: i64, position_ms: u64, requested: bool) -> Self {
        Self {
            id,
            state: NativeState::Loading,
            foreground: false,
            requested,
            system_light: None,
            first_frame: false,
            audio_ready: false,
            background_audio: false,
            first_frame_ms: 0,
            playing: false,
            position_ms,
            external_seek_revision: 0,
            buffered_ms: 0,
            duration_ms: 0,
            speed: 0.,
            width: 0,
            height: 0,
            pixel_ratio: 0.,
            decoder: String::new(),
            rendered_frames: 0,
            dropped_frames: 0,
            candidate: 0,
        }
    }

    fn playing_audio_in_foreground(&self) -> bool {
        self.foreground && self.audio_ready && self.state == NativeState::Playing
    }

    fn output_ready(&self) -> bool {
        self.first_frame || self.audio_ready || self.rendered_frames > 0
    }

    fn is_ready(&self) -> bool {
        match self.state {
            NativeState::Playing | NativeState::Paused => true,
            NativeState::Loading
            | NativeState::Buffering
            | NativeState::Ended { .. }
            | NativeState::Released
            | NativeState::Error { .. } => false,
        }
    }

    fn is_released(&self) -> bool {
        matches!(
            self.state,
            NativeState::Released | NativeState::Ended { released: true }
        )
    }

    fn is_ended(&self) -> bool {
        matches!(self.state, NativeState::Ended { .. })
    }

    fn is_error(&self) -> bool {
        matches!(self.state, NativeState::Error { .. })
    }

    fn phase_label(&self) -> &'static str {
        match self.state {
            NativeState::Loading => "loading",
            NativeState::Buffering => "buffering",
            NativeState::Playing => "playing",
            NativeState::Paused => "paused",
            NativeState::Ended { .. } => "ended",
            NativeState::Released => "released",
            NativeState::Error { .. } => "error",
        }
    }

    fn playback_phase(&self) -> media_core::playback::Phase {
        use media_core::playback::Phase;
        match self.state {
            NativeState::Ended { .. } => Phase::Ended,
            NativeState::Error { .. } => Phase::Loading,
            NativeState::Released | NativeState::Paused => Phase::Paused,
            NativeState::Loading | NativeState::Buffering => Phase::Buffering,
            NativeState::Playing => Phase::Playing,
        }
    }

    #[cfg(test)]
    fn is_audio_output_error(&self) -> bool {
        matches!(
            self.state,
            NativeState::Error {
                category: NativeErrorCategory::AudioOutput,
                ..
            }
        )
    }

    #[cfg(test)]
    fn error_message(&self) -> Option<&str> {
        match &self.state {
            NativeState::Error { message, .. } => message.as_deref(),
            NativeState::Loading
            | NativeState::Buffering
            | NativeState::Playing
            | NativeState::Paused
            | NativeState::Ended { .. }
            | NativeState::Released => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum Presentation {
    Inline { focused: bool },
    Theater,
    Fullscreen { return_to_theater: bool },
}

impl Presentation {
    pub(in crate::features) fn is_fullscreen(self) -> bool {
        matches!(self, Self::Fullscreen { .. })
    }

    pub(in crate::features) fn is_theater(self) -> bool {
        matches!(
            self,
            Self::Theater
                | Self::Fullscreen {
                    return_to_theater: true
                }
        )
    }

    pub(in crate::features) fn inline_focused(self) -> bool {
        matches!(self, Self::Inline { focused: true })
    }

    fn enter_fullscreen(self) -> Self {
        match self {
            Self::Fullscreen { return_to_theater } => Self::Fullscreen { return_to_theater },
            Self::Theater => Self::Fullscreen {
                return_to_theater: true,
            },
            Self::Inline { .. } => Self::Fullscreen {
                return_to_theater: false,
            },
        }
    }

    fn exit_fullscreen(self) -> Self {
        match self {
            Self::Fullscreen {
                return_to_theater: true,
            } => Self::Theater,
            Self::Fullscreen {
                return_to_theater: false,
            } => Self::Inline { focused: true },
            Self::Theater => Self::Theater,
            Self::Inline { focused } => Self::Inline { focused },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlayerSurface {
    None,
    LockShield,
    Settings,
    Story,
    SleepTimer,
    Statistics,
    Cast,
    MoreTools,
    Drawer(FullscreenDrawerTab),
    Menu {
        kind: Menu,
        parent: Option<MoreToolAction>,
    },
    Transcript {
        restore_full: bool,
    },
}

impl PlayerSurface {
    fn is_menu_open(self) -> bool {
        match self {
            Self::Settings
            | Self::SleepTimer
            | Self::Statistics
            | Self::Cast
            | Self::MoreTools
            | Self::Drawer(_)
            | Self::Menu { .. } => true,
            Self::None | Self::LockShield | Self::Story | Self::Transcript { .. } => false,
        }
    }

    fn is_selecting(self) -> bool {
        match self {
            Self::Settings
            | Self::Story
            | Self::SleepTimer
            | Self::Statistics
            | Self::Cast
            | Self::MoreTools
            | Self::Drawer(_)
            | Self::Menu { .. }
            | Self::Transcript { .. } => true,
            Self::None | Self::LockShield => false,
        }
    }

    fn blocks_auto_hide(self) -> bool {
        match self {
            Self::LockShield
            | Self::Settings
            | Self::Story
            | Self::SleepTimer
            | Self::Statistics
            | Self::Cast
            | Self::MoreTools
            | Self::Drawer(_)
            | Self::Menu { .. } => true,
            Self::None | Self::Transcript { .. } => false,
        }
    }

    fn blocks_recovery(self) -> bool {
        match self {
            Self::Menu { .. } | Self::Story | Self::Settings => true,
            Self::None
            | Self::LockShield
            | Self::SleepTimer
            | Self::Statistics
            | Self::Cast
            | Self::MoreTools
            | Self::Drawer(_)
            | Self::Transcript { .. } => false,
        }
    }

    fn blocks_hold(self) -> bool {
        match self {
            Self::None => false,
            Self::LockShield
            | Self::Settings
            | Self::Story
            | Self::SleepTimer
            | Self::Statistics
            | Self::Cast
            | Self::MoreTools
            | Self::Drawer(_)
            | Self::Menu { .. }
            | Self::Transcript { .. } => true,
        }
    }

    fn hides_progress_meter(self) -> bool {
        match self {
            Self::None | Self::Transcript { .. } => false,
            Self::LockShield
            | Self::Settings
            | Self::Story
            | Self::SleepTimer
            | Self::Statistics
            | Self::Cast
            | Self::MoreTools
            | Self::Drawer(_)
            | Self::Menu { .. } => true,
        }
    }

    fn dismisses_on_background_or_pip(self) -> bool {
        match self {
            Self::MoreTools
            | Self::Drawer(_)
            | Self::SleepTimer
            | Self::Cast
            | Self::Menu {
                kind: Menu::Time, ..
            } => true,
            Self::None
            | Self::LockShield
            | Self::Settings
            | Self::Story
            | Self::Statistics
            | Self::Menu { .. }
            | Self::Transcript { .. } => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChromeMode {
    Hidden,
    Pinned,
    AutoHide,
}

#[derive(Clone, Copy)]
struct ChromeVisibility {
    mode: Signal<ChromeMode>,
    timer: Task,
}

impl ChromeVisibility {
    fn new(visible: bool) -> Self {
        Self {
            mode: signal(if visible {
                ChromeMode::Pinned
            } else {
                ChromeMode::Hidden
            }),
            timer: Task::new(),
        }
    }

    fn is_visible(self) -> bool {
        !matches!(self.mode.get(), ChromeMode::Hidden)
    }

    fn is_visible_untracked(self) -> bool {
        !matches!(self.mode.get_untracked(), ChromeMode::Hidden)
    }

    fn cancel_timer(self) {
        self.timer.cancel();
        if self.mode.get_untracked() == ChromeMode::AutoHide {
            self.mode.set(ChromeMode::Pinned);
        }
    }

    fn hide(self) {
        self.timer.cancel();
        self.mode.set(ChromeMode::Hidden);
    }

    fn pin(self) {
        self.timer.cancel();
        self.mode.set(ChromeMode::Pinned);
    }

    fn auto_hide(self, delay: Duration, can_hide: impl FnOnce() -> bool + 'static) {
        self.timer.cancel();
        self.mode.set(ChromeMode::AutoHide);
        self.timer.start(async move {
            timer(delay).await;
            if self.mode.get_untracked() == ChromeMode::AutoHide && can_hide() {
                self.mode.set(ChromeMode::Hidden);
            }
        });
    }
}

#[derive(Clone)]
enum SessionState {
    Idle,
    CheckingResume {
        pause_on_open: bool,
    },
    Resolving {
        clip: Clip,
        position_ms: u64,
        autoplay: bool,
        pause_on_open: bool,
    },
    Active {
        session_id: i64,
        clip: Clip,
        catalog: Option<Rc<RefCell<Playback>>>,
        native: NativeStatus,
        pending_seek: Option<PendingSeek>,
    },
    Failed {
        clip: Clip,
        position_ms: u64,
        catalog: Option<Rc<RefCell<Playback>>>,
        native: Option<NativeStatus>,
        error: PlaybackError,
    },
}

fn clips_equal(a: &Clip, b: &Clip) -> bool {
    a.number() == b.number()
        && match (a.scene(), b.scene()) {
            (Some(sa), Some(sb)) => std::ptr::eq(sa, sb),
            (None, None) => true,
            (Some(_), None) | (None, Some(_)) => false,
        }
}

impl PartialEq for SessionState {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Idle, Self::Idle) => true,
            (
                Self::CheckingResume { pause_on_open: a },
                Self::CheckingResume { pause_on_open: b },
            ) => a == b,
            (
                Self::Resolving {
                    clip: ac,
                    position_ms: ap,
                    autoplay: aa,
                    pause_on_open: ao,
                },
                Self::Resolving {
                    clip: bc,
                    position_ms: bp,
                    autoplay: ba,
                    pause_on_open: bo,
                },
            ) => clips_equal(ac, bc) && ap == bp && aa == ba && ao == bo,
            (
                Self::Active {
                    session_id: aid,
                    clip: ac,
                    catalog: acat,
                    native: an,
                    pending_seek: as_,
                },
                Self::Active {
                    session_id: bid,
                    clip: bc,
                    catalog: bcat,
                    native: bn,
                    pending_seek: bs,
                },
            ) => {
                let same_cat = match (acat, bcat) {
                    (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                    (None, None) => true,
                    (Some(_), None) | (None, Some(_)) => false,
                };
                aid == bid && clips_equal(ac, bc) && same_cat && an == bn && as_ == bs
            }
            (
                Self::Failed {
                    clip: ac,
                    position_ms: ap,
                    catalog: acat,
                    native: an,
                    error: ae,
                },
                Self::Failed {
                    clip: bc,
                    position_ms: bp,
                    catalog: bcat,
                    native: bn,
                    error: be,
                },
            ) => {
                let same_cat = match (acat, bcat) {
                    (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                    (None, None) => true,
                    (Some(_), None) | (None, Some(_)) => false,
                };
                clips_equal(ac, bc) && ap == bp && same_cat && an == bn && ae == be
            }
            _ => false,
        }
    }
}

impl SessionState {
    fn session_id(&self) -> Option<i64> {
        match self {
            Self::Active { session_id, .. } => Some(*session_id),
            Self::Idle
            | Self::CheckingResume { .. }
            | Self::Resolving { .. }
            | Self::Failed { .. } => None,
        }
    }

    fn catalog(&self) -> Option<Rc<RefCell<Playback>>> {
        match self {
            Self::Active { catalog, .. } | Self::Failed { catalog, .. } => catalog.clone(),
            Self::Idle | Self::CheckingResume { .. } | Self::Resolving { .. } => None,
        }
    }

    fn error(&self) -> Option<PlaybackError> {
        match self {
            Self::Failed { error, .. } => Some(error.clone()),
            Self::Idle
            | Self::CheckingResume { .. }
            | Self::Resolving { .. }
            | Self::Active { .. } => None,
        }
    }

    fn is_failed(&self) -> bool {
        matches!(self, Self::Failed { .. })
    }

    fn native(&self) -> Option<&NativeStatus> {
        match self {
            Self::Active { native, .. } => Some(native),
            Self::Failed { native, .. } => native.as_ref(),
            Self::Idle | Self::CheckingResume { .. } | Self::Resolving { .. } => None,
        }
    }

    fn pending_seek(&self) -> Option<PendingSeek> {
        match self {
            Self::Active { pending_seek, .. } => *pending_seek,
            Self::Idle
            | Self::CheckingResume { .. }
            | Self::Resolving { .. }
            | Self::Failed { .. } => None,
        }
    }

    fn position_ms(&self) -> u64 {
        match self {
            Self::Idle | Self::CheckingResume { .. } => 0,
            Self::Resolving { position_ms, .. } | Self::Failed { position_ms, .. } => *position_ms,
            Self::Active { native, .. } => native.position_ms,
        }
    }

    fn duration_ms(&self) -> u64 {
        self.native().map_or(0, |s| s.duration_ms)
    }

    fn is_playing(&self) -> bool {
        self.native().is_some_and(|s| s.playing)
    }

    fn is_requested(&self) -> bool {
        match self {
            Self::Idle | Self::CheckingResume { .. } | Self::Failed { .. } => false,
            Self::Resolving {
                autoplay,
                pause_on_open,
                ..
            } => *autoplay && !*pause_on_open,
            Self::Active { native, .. } => native.requested,
        }
    }

    fn pause_on_open(&self) -> bool {
        match self {
            Self::CheckingResume { pause_on_open } | Self::Resolving { pause_on_open, .. } => {
                *pause_on_open
            }
            Self::Idle | Self::Active { .. } | Self::Failed { .. } => false,
        }
    }

    fn active_clip(&self) -> Option<Clip> {
        match self {
            Self::Idle | Self::CheckingResume { .. } => None,
            Self::Resolving { clip, .. }
            | Self::Active { clip, .. }
            | Self::Failed { clip, .. } => Some(clip.clone()),
        }
    }

    fn request_pause_before_open(&mut self) -> bool {
        match self {
            Self::CheckingResume { pause_on_open } => {
                *pause_on_open = true;
                true
            }
            Self::Resolving {
                autoplay,
                pause_on_open,
                ..
            } => {
                *pause_on_open = true;
                *autoplay = false;
                true
            }
            Self::Idle => {
                *self = Self::CheckingResume {
                    pause_on_open: true,
                };
                true
            }
            Self::Active { .. } | Self::Failed { .. } => false,
        }
    }

    fn request_play_before_open(&mut self, toggle: bool) -> bool {
        match self {
            Self::CheckingResume { pause_on_open } => {
                *pause_on_open = toggle && !*pause_on_open;
                true
            }
            Self::Resolving {
                autoplay,
                pause_on_open,
                ..
            } => {
                let next_play = if toggle { !*autoplay } else { true };
                *autoplay = next_play;
                *pause_on_open = !next_play;
                true
            }
            Self::Idle | Self::Active { .. } | Self::Failed { .. } => false,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum PlaybackError {
    Retry(String),
    AudioOutput(String),
    NeedsVideo,
}

impl PlaybackError {
    fn notice(self) -> (String, &'static str) {
        match self {
            Self::Retry(message) => (message, "重新加载"),
            Self::AudioOutput(message) => (message, "重试"),
            Self::NeedsVideo => ("本集没有独立音轨，可播放视频或跳过本集".into(), "播放视频"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Video,
    Audio,
    VideoRoutes,
    AudioRoutes,
    Translation,
    Speed,
    Time,
    Markers,
    End,
    Order,
    Sound,
    AudioDelay,
    Fit,
    SuperResolution,
    Caption(captions::Panel),
    Comments(Option<Control>),
}

impl Menu {
    fn title(self) -> &'static str {
        match self {
            Self::Video => "画质",
            Self::Audio => "音轨",
            Self::VideoRoutes => "视频线路",
            Self::AudioRoutes => "音频线路",
            Self::Translation => "原声翻译",
            Self::Speed => "播放速度",
            Self::Time => "时间与分享",
            Self::Markers => "片段标记",
            Self::End => "本次播放 · 播完后",
            Self::Order => "播放顺序",
            Self::Sound => "播放器音量",
            Self::AudioDelay => "音画同步",
            Self::Fit => "画面比例与方向",
            Self::SuperResolution => "本次播放 · 超分辨率",
            Self::Caption(panel) => panel.title(),
            Self::Comments(None) => "本次播放 · 弹幕",
            Self::Comments(Some(control)) => control.label(),
        }
    }
}

/// Non-intrusive in-fullscreen right drawer tabs on TV (and desktop/tablet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum FullscreenDrawerTab {
    Episodes,
    Related,
    Comments,
    Danmaku,
}

impl FullscreenDrawerTab {
    pub(in crate::features) fn label(self) -> &'static str {
        match self {
            Self::Episodes => "选集",
            Self::Related => "推荐",
            Self::Comments => "评论",
            Self::Danmaku => "弹幕列表",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::features) enum MoreToolAction {
    Lock,
    Rotate,
    OrientationLock,
    Picture,
    Episodes,
    Video,
    AudioOnly,
    AutoQuality,
    AudioTracks,
    VideoRoutes,
    AudioRoutes,
    Translation,
    Speed,
    Captions,
    Danmaku,
    DanmakuList,
    AudioDelay,
    Fit,
    SuperResolution,
    Screenshot,
    Cast,
    EndBehavior,
    TimeShare,
    Markers,
    Timer,
    Statistics,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Play,
    Next,
    Rewind,
    Forward,
    Episodes,
    Related,
    Comments,
    DanmakuList,
    Danmaku,
    DanmakuSettings,
    Video,
    Rate,
    Subtitles,
    Sound,
    More,
    Fullscreen,
    Picture,
    Statistics,
    Timer,
    Rotate,
    OrientationLock,
    Lock,
}

impl Tool {
    const ALL: [Tool; 22] = [
        Self::Play,
        Self::Next,
        Self::Rewind,
        Self::Forward,
        Self::Episodes,
        Self::Related,
        Self::Comments,
        Self::DanmakuList,
        Self::Danmaku,
        Self::DanmakuSettings,
        Self::Video,
        Self::Rate,
        Self::Subtitles,
        Self::Sound,
        Self::More,
        Self::Fullscreen,
        Self::Picture,
        Self::Statistics,
        Self::Timer,
        Self::Rotate,
        Self::OrientationLock,
        Self::Lock,
    ];
}

const COMPACT_WIDTH: f32 = 540.;
const QUALITY_WIDTH: f32 = 72.;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Toolbar {
    portrait: bool,
    compact: bool,
    quality_in_more: bool,
    episodes_in_more: bool,
    tv: bool,
    phone: bool,
    small: bool,
    offline: bool,
    audio_only: bool,
    pip: bool,
    rotate: bool,
    full: bool,
    floating_player_only: bool,
    has_next: bool,
    wide: bool,
    has_captions: bool,
    has_episodes: bool,
    has_related: bool,
    has_comments: bool,
}

impl Toolbar {
    fn visible(self, tool: Tool) -> bool {
        if self.portrait {
            return matches!(
                tool,
                Tool::Play
                    | Tool::More
                    | Tool::Fullscreen
                    | Tool::Rate
                    | Tool::Danmaku
                    | Tool::Sound
            );
        }
        match tool {
            Tool::Episodes => return self.full && self.has_episodes && !self.episodes_in_more,
            Tool::Related => {
                return self.full && !self.phone && !self.has_episodes && self.has_related;
            }
            Tool::Comments => return self.full && !self.phone && self.has_comments,
            _ => {}
        }
        match tool {
            Tool::Play | Tool::More | Tool::Sound => true,
            Tool::Fullscreen => {
                !self.tv && !self.audio_only && (!self.floating_player_only || self.full)
            }
            Tool::Next => self.has_next && !self.phone && !self.compact,
            Tool::DanmakuList => {
                !self.tv
                    && self.full
                    && (!self.phone || !self.compact)
                    && (!self.offline || !self.audio_only)
            }
            Tool::DanmakuSettings => self.wide && !self.phone && !self.audio_only,
            Tool::Rate => !self.compact || self.offline || self.audio_only || self.tv,
            Tool::Rewind | Tool::Forward => {
                !self.tv && !self.phone && !self.small && (self.full || self.audio_only)
            }
            Tool::Video => !self.offline && !self.quality_in_more,
            Tool::Danmaku => !self.audio_only,
            Tool::Subtitles => !self.audio_only && !self.compact && (self.tv || self.has_captions),
            Tool::Picture => !self.tv && self.pip && !self.audio_only,
            Tool::Rotate | Tool::OrientationLock => {
                !self.tv && self.rotate && self.full && !self.audio_only
            }
            Tool::Lock => !self.tv && self.full && !self.audio_only,
            _ => false,
        }
    }

    fn step(self, current: Option<Tool>, forward: bool) -> Option<Tool> {
        let mut tools = Tool::ALL.iter().copied().filter(|&tool| self.visible(tool));
        if forward {
            tools.find(|&tool| current.is_none_or(|from| (tool as usize) > from as usize))
        } else {
            tools.rfind(|&tool| current.is_none_or(|from| (tool as usize) < from as usize))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingSeek {
    target: u64,
    requested: Instant,
}

impl PendingSeek {
    fn projected(self, reported: u64, now: Instant) -> u64 {
        if now.saturating_duration_since(self.requested) < Duration::from_millis(1800)
            && self.target.abs_diff(reported) > 400
        {
            self.target
        } else {
            reported
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Intent {
    Play,
    Pause,
    Advance,
}

#[derive(Clone)]
pub(super) struct Transfer {
    state: Checkpoint,
    pub full: bool,
    locked: bool,
    intent: Intent,
    // While the new page loads, neither player may own the alarm.
    pause_by: Option<crate::MediaInstant>,
}

impl Transfer {
    pub(super) fn advancing(&self) -> bool {
        self.intent == Intent::Advance
    }

    pub(super) fn manual(state: Checkpoint, clock: sleep_timer::Clock, full: bool) -> Self {
        Self {
            state,
            full,
            locked: false,
            intent: Intent::Play,
            pause_by: clock.deadline(),
        }
    }
}

#[derive(Clone)]
pub(super) struct Checkpoint {
    theater: bool,
    clip: Clip,
    story: story::Bookmark,
    position: Duration,
    muted: bool,
    light: Option<u8>,
    speed: f64,
    picture: Picture,
    behavior: Option<EndBehavior>,
    trail: Trail,
    danmaku: Comments,
    choices: Option<Choices>,
    subtitle: CaptionChoice,
    caption_position: CaptionPosition,
    caption_scales: CaptionScales,
    delay: i32,
}

#[derive(Clone, Copy)]
pub(super) struct DrawerBookmark {
    pub tab: FullscreenDrawerTab,
    pub row: usize,
    trigger: Option<Tool>,
}

pub(super) struct Launch {
    pub playlist: Playlist,
    pub start_audio: bool,
    pub transfer: Option<Transfer>,
    pub opened_from_drawer: bool,
    pub returning: Option<Checkpoint>,
    pub drawer: Option<DrawerBookmark>,
}

type ExitCallback = Stored<Option<Rc<dyn Fn()>>>;
type WatchLaterCompleteCallback = Stored<Option<Rc<dyn Fn(bool)>>>;
type ReplaceCallback = Stored<Rc<dyn Fn(nsh_client::catalog::Target, Option<Transfer>)>>;

#[derive(Clone, Copy)]
pub(super) struct Player {
    shell: Shell,
    playlist: Playlist,
    replace: ReplaceCallback,
    detail: Stored<Arc<Detail>>,
    offline: Option<Kind>,
    mode: Signal<Mode>,
    session: Signal<SessionState>,
    presentation: Signal<Presentation>,
    pub(in crate::features) theater_only: bool,
    surface: Signal<PlayerSurface>,
    chrome: ChromeVisibility,
    restore_choices: Stored<Option<Choices>>,
    on_start: Stored<media_core::playback::AutoFullscreen>,
    auto_transfer: Stored<bool>,
    behavior: Signal<Option<EndBehavior>>,
    before_repeat: Stored<Option<EndBehavior>>,
    trail: Stored<Trail>,
    related: Signal<Vec<Card>>,
    pub(super) order_changed: Signal<Option<Order>>,
    locator_open: Memo<bool>,
    captions: captions::State,
    caption_bounds: Stored<Option<caption_drag::CaptionBounds>>,
    caption_preview: Signal<Option<u8>>,
    layers: layers::Layers,
    reader: transcript::Reader,
    stall: Task,
    request: Task,
    source: Signal<Value>,
    artwork: Task,
    quality: Signal<String>,
    access: Signal<PlaybackAccess>,
    progress: Stored<Option<(u64, bool)>>,
    resume_check: Task,
    review: Stored<app_core::watch_sync::ReviewGuard>,
    reviewing: Stored<bool>,
    resume_notice: Signal<Option<u64>>,
    notice_timer: Task,
    watch: Stored<Option<nsh_client::watch::Tracker>>,
    rates: Stored<Vec<u16>>,
    speed: Signal<f64>,
    picture: Signal<Picture>,
    sr_override: Signal<Option<nsh_client::preferences::SuperResolutionMode>>,
    source_aspect: Signal<f32>,
    portrait: phone::Portrait,
    hold: hold::Hold,
    video: ElementRef,
    pub part: Signal<NonZeroU32>,
    width: Signal<f32>,
    pub downloading: Signal<bool>,
    lock: control_lock::ControlLock,
    controls_height: Signal<f32>,
    tool: Signal<Option<Tool>>,
    levels: crate::features::output::Levels,
    statistics: statistics::Statistics,
    sleep_menu: sleep_timer::Menu,
    time: time::Tools,
    credits: credits::Credits,
    menu_labels: Stored<Vec<String>>,
    stream_actions: Stored<Vec<audio::Item>>,
    checked: Stored<Option<usize>>,
    item: Signal<usize>,
    triggers: popover::Triggers,
    menu_list: ElementRef,
    menu_reveal: Task,
    more_quick_actions: Signal<Vec<kit::player_chrome::QuickActionTile>>,
    more_quick_ids: Stored<Vec<MoreToolAction>>,
    more_entries: Signal<Vec<kit::player_chrome::ToolEntry>>,
    more_actions: Stored<Vec<Option<MoreToolAction>>>,
    more_focus: Signal<usize>,
    audio_delay_save: Task,
    audio_delay_dirty: Stored<Option<i32>>,
    exit_detail: ExitCallback,
    watch_later_complete: WatchLaterCompleteCallback,
    watch_later_auto_removed: Stored<bool>,
    pub(in crate::features) compose: ExitCallback,
    pub(in crate::features) reactions: ExitCallback,
    pub(in crate::features) theater_toggle: ExitCallback,
    pub(in crate::features) sidebar_open: Signal<bool>,
    pub(in crate::features) open_subtitles: Stored<Option<Rc<dyn Fn() -> bool>>>,
    danmaku: Signal<Comments>,
    hint: Signal<Option<String>>,
    clear_hint: Task,
    scrub: Signal<Option<u64>>,
    guide: timeline::Guide,
    watched: timeline::Watched,
    cast: cast::CastState,
    translation_task: Task,
    story: story::Story,
}

impl Player {
    #[cfg(feature = "screenshots")]
    pub(super) fn screenshot_status(self) -> &'static str {
        self.session.with_untracked(|state| match state {
            SessionState::Failed { .. } => "error",
            SessionState::Active { native, .. }
                if native.is_ready() && (native.first_frame || native.rendered_frames > 0) =>
            {
                "ready"
            }
            _ => "loading",
        })
    }

    pub(in crate::features) fn is_fullscreen(self) -> bool {
        self.presentation.get().is_fullscreen()
    }

    pub(in crate::features) fn is_fullscreen_untracked(self) -> bool {
        self.presentation.get_untracked().is_fullscreen()
    }

    pub(in crate::features) fn is_theater(self) -> bool {
        self.presentation.get().is_theater()
    }

    pub(in crate::features) fn is_theater_untracked(self) -> bool {
        self.presentation.get_untracked().is_theater()
    }

    pub(in crate::features) fn controls_height(self) -> f32 {
        self.controls_height.get()
    }

    pub(in crate::features) fn is_resolving(self) -> bool {
        self.session.with(|state| {
            matches!(
                state,
                SessionState::CheckingResume { .. } | SessionState::Resolving { .. }
            )
        })
    }

    pub(in crate::features) fn set_theater(self, yes: bool) {
        let next = match (self.presentation.get_untracked(), yes) {
            (Presentation::Fullscreen { .. }, true) => {
                self.set_full(false);
                Presentation::Theater
            }
            (Presentation::Fullscreen { .. }, false) => Presentation::Fullscreen {
                return_to_theater: false,
            },
            (Presentation::Inline { .. } | Presentation::Theater, true) => Presentation::Theater,
            (Presentation::Inline { .. } | Presentation::Theater, false) => {
                Presentation::Inline { focused: true }
            }
        };
        self.presentation.set(next);
    }

    pub(super) fn inline_focused(self) -> bool {
        self.presentation.get().inline_focused()
    }

    pub(in crate::features) fn drawer_tab(self) -> Option<FullscreenDrawerTab> {
        match self.surface.get() {
            PlayerSurface::Drawer(tab) => Some(tab),
            PlayerSurface::None
            | PlayerSurface::LockShield
            | PlayerSurface::Settings
            | PlayerSurface::Story
            | PlayerSurface::SleepTimer
            | PlayerSurface::Statistics
            | PlayerSurface::Cast
            | PlayerSurface::MoreTools
            | PlayerSurface::Menu { .. }
            | PlayerSurface::Transcript { .. } => None,
        }
    }

    pub(in crate::features) fn drawer_tab_untracked(self) -> Option<FullscreenDrawerTab> {
        match self.surface.get_untracked() {
            PlayerSurface::Drawer(tab) => Some(tab),
            PlayerSurface::None
            | PlayerSurface::LockShield
            | PlayerSurface::Settings
            | PlayerSurface::Story
            | PlayerSurface::SleepTimer
            | PlayerSurface::Statistics
            | PlayerSurface::Cast
            | PlayerSurface::MoreTools
            | PlayerSurface::Menu { .. }
            | PlayerSurface::Transcript { .. } => None,
        }
    }

    pub(in crate::features) fn open_drawer(self, tab: FullscreenDrawerTab) {
        self.set_surface(PlayerSurface::Drawer(tab));
    }

    fn active_menu(self) -> Option<Menu> {
        match self.surface.get() {
            PlayerSurface::Menu { kind, .. } => Some(kind),
            PlayerSurface::None
            | PlayerSurface::LockShield
            | PlayerSurface::Settings
            | PlayerSurface::Story
            | PlayerSurface::SleepTimer
            | PlayerSurface::Statistics
            | PlayerSurface::Cast
            | PlayerSurface::MoreTools
            | PlayerSurface::Drawer(_)
            | PlayerSurface::Transcript { .. } => None,
        }
    }

    fn active_menu_untracked(self) -> Option<Menu> {
        match self.surface.get_untracked() {
            PlayerSurface::Menu { kind, .. } => Some(kind),
            PlayerSurface::None
            | PlayerSurface::LockShield
            | PlayerSurface::Settings
            | PlayerSurface::Story
            | PlayerSurface::SleepTimer
            | PlayerSurface::Statistics
            | PlayerSurface::Cast
            | PlayerSurface::MoreTools
            | PlayerSurface::Drawer(_)
            | PlayerSurface::Transcript { .. } => None,
        }
    }

    fn menu_parent_untracked(self) -> Option<MoreToolAction> {
        match self.surface.get_untracked() {
            PlayerSurface::Menu { parent, .. } => parent,
            PlayerSurface::None
            | PlayerSurface::LockShield
            | PlayerSurface::Settings
            | PlayerSurface::Story
            | PlayerSurface::SleepTimer
            | PlayerSurface::Statistics
            | PlayerSurface::Cast
            | PlayerSurface::MoreTools
            | PlayerSurface::Drawer(_)
            | PlayerSurface::Transcript { .. } => None,
        }
    }

    fn more_open(self) -> bool {
        self.surface.get() == PlayerSurface::MoreTools
    }

    fn more_open_untracked(self) -> bool {
        self.surface.get_untracked() == PlayerSurface::MoreTools
    }

    fn is_locked(self) -> bool {
        self.surface.get() == PlayerSurface::LockShield
    }

    pub(in crate::features) fn is_locked_untracked(self) -> bool {
        self.surface.get_untracked() == PlayerSurface::LockShield
    }

    fn session_id(self) -> Option<i64> {
        self.session.with_untracked(SessionState::session_id)
    }

    pub(in crate::features) fn stream_access(self) -> Option<PlaybackAccess> {
        let access = self.access.get();
        self.session
            .with_untracked(SessionState::catalog)
            .map(|_| access)
    }

    fn with_catalog<R>(self, f: impl FnOnce(Option<&Playback>) -> R) -> R {
        let catalog = self.session.with_untracked(SessionState::catalog);
        match catalog {
            Some(playback) => f(Some(&playback.borrow())),
            None => f(None),
        }
    }

    fn with_catalog_mut<R>(self, f: impl FnOnce(Option<&mut Playback>) -> R) -> R {
        let catalog = self.session.with_untracked(SessionState::catalog);
        match catalog {
            Some(playback) => f(Some(&mut playback.borrow_mut())),
            None => f(None),
        }
    }

    fn has_error(self) -> bool {
        self.session.with(SessionState::is_failed)
    }

    pub(in crate::features) fn has_error_untracked(self) -> bool {
        self.session.with_untracked(SessionState::is_failed)
    }

    fn error_snapshot(self) -> Option<PlaybackError> {
        self.session.with(SessionState::error)
    }

    fn with_native<R>(self, f: impl FnOnce(Option<&NativeStatus>) -> R) -> R {
        self.session.with(|state| f(state.native()))
    }

    fn with_native_untracked<R>(self, f: impl FnOnce(Option<&NativeStatus>) -> R) -> R {
        self.session.with_untracked(|state| f(state.native()))
    }

    fn duration_ms(self) -> u64 {
        self.session.with(SessionState::duration_ms)
    }

    fn duration_ms_untracked(self) -> u64 {
        self.session.with_untracked(SessionState::duration_ms)
    }

    fn is_playing(self) -> bool {
        self.session.with(SessionState::is_playing)
    }

    fn is_playing_untracked(self) -> bool {
        self.session.with_untracked(SessionState::is_playing)
    }

    pub(super) fn drawer_bookmark(
        self,
        row: impl FnOnce(FullscreenDrawerTab) -> Option<usize>,
    ) -> Option<DrawerBookmark> {
        let tab = self.drawer_tab_untracked()?;
        Some(DrawerBookmark {
            tab,
            row: row(tab)?,
            trigger: self.tool.get_untracked(),
        })
    }

    fn drawer_buttons(self, activate: impl Fn(Tool) + Copy + 'static) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        let queued = self.playlist.queued();
        when(
            move || self.is_fullscreen() && (self.offline != Some(Kind::Audio) || queued),
            move || {
                let bar = self.toolbar();
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .children(
                        [
                            (
                                Tool::Episodes,
                                if queued { "队列" } else { "选集" },
                                "player-drawer-episodes",
                            ),
                            (Tool::Related, "推荐", "player-drawer-related"),
                            (Tool::Comments, "评论", "player-drawer-comments"),
                            (Tool::DanmakuList, "弹幕列表", "player-drawer-danmaku"),
                        ]
                        .into_iter()
                        .filter(move |(tool, _, _)| bar.visible(*tool))
                        .map(move |(tool, title, id)| {
                            kit::hud_chip(
                                ctx,
                                title,
                                move || self.tool.get() == Some(tool),
                                || false,
                                move || activate(tool),
                            )
                            .test_id(id)
                        }),
                    )
            },
        )
    }

    pub fn stage(self, reactions: impl Fn() -> View + Copy + 'static) -> View {
        let width = self.width;
        let height = signal(1.0_f32);
        let ctx = self.shell.ui_ctx;
        let video = self.video_insets(height);
        view()
            .size_full()
            .bg(rgb(tokens::player::CANVAS))
            .overflow_hidden()
            .test_id("player")
            .on_layout(move |bounds: &Bounds<Points>| {
                width.set(bounds.size.width.0);
                height.set(bounds.size.height.0.max(1.));
                if let Some(tool) = self.tool.get_untracked()
                    && !self.toolbar().visible(tool)
                {
                    self.tool.set(Some(Tool::Play));
                }
            })
            .child(
                MediaStage::new("native-player")
                    .prepare_surface(move || json!(!self.audio_only()))
                    .handle(&self.video)
                    .volume(move || {
                        if self.credits.muted.get() {
                            json!(0.)
                        } else {
                            json!(self.levels.volume.get().fraction())
                        }
                    })
                    .audio_delay_ms(move || {
                        json!(self.shell.preferences.with(|p| p.audio_delay_ms))
                    })
                    .window_brightness(move || {
                        let override_level =
                            !ctx.get().is_tv() && !self.audio_only() && !self.shell.in_pip.get();
                        json!(if override_level {
                            self.levels.light.get().unwrap_or_default()
                        } else {
                            0
                        })
                    })
                    .source(self.source)
                    .picture_fit(move || json!(self.active_fit()))
                    .picture_transform(move || json!(self.active_picture().matrix()))
                    .overlay(self.layers.data)
                    .subjects(self.layers.subjects.key)
                    .danmaku(move || {
                        Value::Bool(
                            !self.audio_only()
                                && self.danmaku.get().enabled()
                                && !self.shell.in_pip.get()
                                && !self.showing_story(),
                        )
                    })
                    .subtitles(move || Value::Bool(self.captions.active.get().is_some()))
                    .caption_layout(move || {
                        let shown = self.chrome.is_visible()
                            && !self.portrait_fullscreen()
                            && self.drawer_tab().is_none()
                            && !self.shell.in_pip.get()
                            && !self.showing_story();
                        let top = if !shown {
                            self.hold.reserved()
                        } else if self.is_fullscreen() {
                            64.
                        } else {
                            51.
                        };
                        let bottom = if shown {
                            (self.controls_height.get() - 26.).max(0.)
                        } else {
                            0.
                        };
                        let (above, below) = video.get();
                        let h = (height.get() - above - below).max(1.);
                        let position = self.captions.position.get();
                        let custom = self
                            .caption_preview
                            .get()
                            .map(CaptionPosition::Custom)
                            .unwrap_or(position)
                            .fraction();
                        json!({
                            "position": if custom.is_some() { CaptionPosition::Bottom } else { position },
                            "custom": custom,
                            "draggable": self.drag_captions(),
                            "top": top / h,
                            "bottom": bottom / h,
                        })
                    })
                    .on_event(move |e: &NativeEvent| self.status(e))
                    .build()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(move || px(video.get().0))
                    .bottom(move || px(video.get().1)),
            )
            .child(when(
                move || self.audio_only(),
                move || self.audio_artwork(height),
            ))
            .child(when(
                move || !self.shell.in_pip.get() && !self.showing_story(),
                move || {
                    when(
                        move || self.is_locked(),
                        move || self.lock.layer(self.shell, move || self.set_locked(false)),
                    )
                    .otherwise(move || match self.shell.family {
                        UiFamily::Phone => self.phone(height, reactions),
                        UiFamily::LargeScreen => self.large_screen(height),
                    })
                },
            ))
    }

    pub(super) fn menu_open(self) -> bool {
        self.surface.get().is_menu_open() && !self.shell.in_pip.get()
    }

    pub(super) fn sleep_layer(self) -> impl IntoElement {
        dynamic(move || {
            (self.surface.get() == PlayerSurface::SleepTimer && !self.shell.in_pip.get()).then(
                || {
                    self.sleep_menu
                        .layer(move |message| self.timer_done(message))
                },
            )
        })
    }

    pub(super) fn menu_layer(
        self,
        layout: Memo<crate::layouts::detail::Layout>,
    ) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        dynamic(move || {
            if self.shell.in_pip.get() {
                return None;
            }
            match self.surface.get() {
                PlayerSurface::None
                | PlayerSurface::LockShield
                | PlayerSurface::Story
                | PlayerSurface::SleepTimer
                | PlayerSurface::Drawer(_)
                | PlayerSurface::Transcript { .. } => None,
                PlayerSurface::Settings => {
                    let before =
                        stored(self.shell.preferences.with_untracked(|p| p.danmaku.clone()));
                    Some(view().absolute().inset_0().child(super::settings::page_for(
                        self.shell,
                        None,
                        move || {
                            let after =
                                self.shell.preferences.with_untracked(|p| p.danmaku.clone());
                            if before.get() != after {
                                self.edit_comment(|p| p.apply_defaults(&before.get(), after));
                            }
                            self.set_surface(PlayerSurface::None);
                            self.reveal();
                        },
                    )))
                }
                PlayerSurface::Statistics => Some(self.statistics.panel(
                    ctx,
                    self.audio_only(),
                    move || self.hide_statistics(),
                )),
                PlayerSurface::Cast => Some(self.cast_panel()),
                PlayerSurface::MoreTools if self.shell.family == UiFamily::Phone => {
                    Some(self.phone_tools())
                }
                PlayerSurface::MoreTools => Some(kit::player_chrome::tools_menu(
                    ctx,
                    "更多播放工具",
                    self.use_popover().then_some(self.triggers.more),
                    self.more_quick_actions,
                    self.more_entries,
                    self.more_focus,
                    move || self.close_more_tools(),
                    move |index| self.choose_more_quick(index),
                    move |index| self.choose_more_tool(index),
                )),
                PlayerSurface::Menu {
                    kind: Menu::Speed, ..
                } if !self.shell.tv => Some(untracked(|| self.speed_panel(layout))),
                PlayerSurface::Menu { kind: menu, .. } => {
                    if menu == Menu::Time
                        && let Some(layer) = self.time_overlay()
                    {
                        return Some(layer);
                    }
                    if menu == Menu::Markers
                        && let Some(layer) = self.markers_panel()
                    {
                        return Some(layer);
                    }
                    if self.phone_grid(menu) {
                        self.width.get();
                        ctx.get();
                        if menu == Menu::Video {
                            self.quality.get();
                        } else if matches!(menu, Menu::Caption(_)) {
                            self.captions_loading();
                        }
                    }
                    let tool = self.popover_tool(menu);
                    Some(untracked(|| self.popup_sheet(menu, tool)))
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_landscape_fullscreen_exposes_episodes_when_multi_episode() {
        let multi = Toolbar {
            phone: true,
            full: true,
            has_episodes: true,
            ..Toolbar::default()
        };
        assert!(multi.visible(Tool::Episodes));

        let single = Toolbar {
            phone: true,
            full: true,
            has_episodes: false,
            ..Toolbar::default()
        };
        assert!(!single.visible(Tool::Episodes));

        let inline_multi = Toolbar {
            phone: true,
            full: false,
            has_episodes: true,
            ..Toolbar::default()
        };
        assert!(!inline_multi.visible(Tool::Episodes));
    }

    #[test]
    fn tablet_fullscreen_offers_browsing_without_crowding_the_phone_toolbar() {
        let mut bar = Toolbar {
            full: true,
            has_related: true,
            has_comments: true,
            ..Toolbar::default()
        };
        assert_eq!(bar.step(Some(Tool::Forward), true), Some(Tool::Related));
        assert_eq!(bar.step(Some(Tool::Related), true), Some(Tool::Comments));
        bar.has_episodes = true;
        assert_eq!(bar.step(Some(Tool::Forward), true), Some(Tool::Episodes));
        assert_eq!(bar.step(Some(Tool::Episodes), true), Some(Tool::Comments));
        bar.phone = true;
        assert_eq!(
            bar.step(Some(Tool::Episodes), true),
            Some(Tool::DanmakuList)
        );
        bar.compact = true;
        assert_eq!(bar.step(Some(Tool::Episodes), true), Some(Tool::Danmaku));
        bar.compact = false;
        bar.phone = false;
        bar.full = false;
        assert!(!bar.visible(Tool::Rewind));
        assert!(!bar.visible(Tool::Forward));
        assert_eq!(bar.step(Some(Tool::Forward), true), Some(Tool::Danmaku));
    }

    #[test]
    fn tv_fullscreen_toolbar_omits_lock_and_skip_buttons_and_exposes_drawers() {
        let tv_full = Toolbar {
            tv: true,
            full: true,
            has_episodes: true,
            has_related: true,
            has_comments: true,
            ..Toolbar::default()
        };
        assert!(!tv_full.visible(Tool::Lock));
        assert!(!tv_full.visible(Tool::Rewind));
        assert!(!tv_full.visible(Tool::Forward));
        assert!(!tv_full.visible(Tool::DanmakuList));
        assert!(tv_full.visible(Tool::Play));
        assert!(tv_full.visible(Tool::Episodes));
        assert!(tv_full.visible(Tool::Comments));
        assert!(tv_full.visible(Tool::Danmaku));
        assert!(tv_full.visible(Tool::Video));
        assert!(tv_full.visible(Tool::Rate));
        assert!(tv_full.visible(Tool::More));
        let count = Tool::ALL
            .into_iter()
            .filter(|&t| tv_full.visible(t))
            .count();
        assert!(tv_full.visible(Tool::Sound));
        assert!(tv_full.visible(Tool::Subtitles));
        assert_eq!(count, 9);
        assert_eq!(
            tv_full.step(Some(Tool::Comments), true),
            Some(Tool::Danmaku)
        );
        let wide = Toolbar {
            wide: true,
            has_next: true,
            ..tv_full
        };
        assert_eq!(wide.step(Some(Tool::Play), true), Some(Tool::Next));
        assert_eq!(
            wide.step(Some(Tool::Danmaku), true),
            Some(Tool::DanmakuSettings)
        );
        assert!(!wide.visible(Tool::DanmakuList));
        assert!(
            Toolbar {
                tv: false,
                phone: true,
                compact: false,
                ..wide
            }
            .visible(Tool::DanmakuList)
        );
        assert!(
            !Toolbar {
                tv: false,
                phone: true,
                compact: true,
                ..wide
            }
            .visible(Tool::DanmakuList)
        );
        assert!(
            !Toolbar {
                phone: true,
                full: false,
                compact: false,
                ..wide
            }
            .visible(Tool::DanmakuList)
        );
        assert!(
            !Toolbar {
                compact: true,
                ..wide
            }
            .visible(Tool::Next)
        );
    }

    #[test]
    fn phone_inline_toolbar_keeps_playback_and_more() {
        let phone = Toolbar {
            phone: true,
            compact: true,
            full: false,
            pip: true,
            ..Toolbar::default()
        };
        assert!(phone.visible(Tool::Play));
        assert!(phone.visible(Tool::Danmaku));
        assert!(phone.visible(Tool::Video));
        assert!(phone.visible(Tool::Sound));
        assert!(phone.visible(Tool::More));
        assert!(!phone.visible(Tool::Rate));
        assert!(!phone.visible(Tool::Subtitles));
        assert!(phone.visible(Tool::Picture));
        assert!(!phone.visible(Tool::Rewind));
        assert!(!phone.visible(Tool::Forward));
        assert!(!phone.visible(Tool::Statistics));
        assert!(!phone.visible(Tool::Timer));
        assert!(!phone.visible(Tool::Lock));
    }

    #[test]
    fn floating_player_only_toolbar_hides_enter_fullscreen_until_fullscreen_active() {
        let normal = Toolbar {
            phone: true,
            full: false,
            floating_player_only: false,
            ..Toolbar::default()
        };
        assert!(normal.visible(Tool::Fullscreen));

        let floating = Toolbar {
            phone: true,
            full: false,
            floating_player_only: true,
            ..Toolbar::default()
        };
        assert!(!floating.visible(Tool::Fullscreen));
        assert_eq!(floating.step(Some(Tool::More), true), None);

        let floating_full = Toolbar {
            phone: true,
            full: true,
            floating_player_only: true,
            ..Toolbar::default()
        };
        assert!(floating_full.visible(Tool::Fullscreen));
    }

    #[test]
    fn keyboard_skips_hidden_controls_on_tablet_and_phone_fullscreen() {
        use Tool::*;
        let tablet_full = Toolbar {
            full: true,
            rotate: true,
            ..Toolbar::default()
        };
        assert_eq!(tablet_full.step(Some(More), true), Some(Fullscreen));
        assert_eq!(tablet_full.step(Some(Fullscreen), true), Some(Rotate));
        assert_eq!(tablet_full.step(Some(Rotate), true), Some(OrientationLock));
        assert_eq!(tablet_full.step(Some(OrientationLock), true), Some(Lock));
        assert_eq!(tablet_full.step(None, false), Some(Lock));
        assert!(
            !Toolbar {
                rotate: false,
                ..tablet_full
            }
            .visible(OrientationLock)
        );
        assert!(
            !Toolbar {
                full: false,
                ..tablet_full
            }
            .visible(OrientationLock)
        );
        assert!(
            !Toolbar {
                tv: true,
                ..tablet_full
            }
            .visible(OrientationLock)
        );
        assert!(
            !Toolbar {
                audio_only: true,
                ..tablet_full
            }
            .visible(OrientationLock)
        );

        let audio = Toolbar {
            offline: true,
            audio_only: true,
            pip: true,
            ..Toolbar::default()
        };
        let cached = Toolbar {
            offline: true,
            full: true,
            ..Toolbar::default()
        };
        assert!(cached.visible(DanmakuList));
        assert!(
            !Toolbar {
                audio_only: true,
                ..cached
            }
            .visible(DanmakuList)
        );
        assert!(!audio.visible(Video));
        assert!(!audio.visible(Fullscreen));
        assert!(!audio.visible(Danmaku));
        assert!(!audio.visible(Picture));
        assert!(audio.visible(Sound));
    }

    #[test]
    fn audio_output_error_is_detected_and_formats_actionable_notice() {
        let status = NativeStatus::from(RawStatus {
            phase: "error".into(),
            error_category: "audio_output".into(),
            error: Some("音频输出设备暂不可用，请检查输出设备后重试。".into()),
            ..RawStatus::default()
        });
        assert!(status.is_audio_output_error());
        let (msg, action) =
            PlaybackError::AudioOutput(status.error_message().unwrap().to_owned()).notice();
        assert!(msg.contains("音频输出设备"));
        assert_eq!(action, "重试");
    }

    #[test]
    fn player_surface_predicates_are_consistent_across_all_variants() {
        assert!(!PlayerSurface::None.is_menu_open());
        assert!(!PlayerSurface::None.is_selecting());
        assert!(!PlayerSurface::None.blocks_hold());
        assert!(!PlayerSurface::None.hides_progress_meter());

        assert!(PlayerSurface::LockShield.blocks_hold());
        assert!(PlayerSurface::LockShield.hides_progress_meter());
        assert!(!PlayerSurface::LockShield.is_selecting());
        assert!(!PlayerSurface::LockShield.dismisses_on_background_or_pip());

        assert!(PlayerSurface::SleepTimer.is_menu_open());
        assert!(PlayerSurface::SleepTimer.is_selecting());
        assert!(PlayerSurface::SleepTimer.blocks_auto_hide());
        assert!(PlayerSurface::SleepTimer.dismisses_on_background_or_pip());

        assert!(PlayerSurface::MoreTools.is_menu_open());
        assert!(PlayerSurface::MoreTools.is_selecting());
        assert!(PlayerSurface::MoreTools.dismisses_on_background_or_pip());

        let time_menu = PlayerSurface::Menu {
            kind: Menu::Time,
            parent: Some(MoreToolAction::TimeShare),
        };
        assert!(time_menu.is_menu_open());
        assert!(time_menu.is_selecting());
        assert!(time_menu.blocks_recovery());
        assert!(time_menu.dismisses_on_background_or_pip());

        let speed_menu = PlayerSurface::Menu {
            kind: Menu::Speed,
            parent: None,
        };
        assert!(speed_menu.is_menu_open());
        assert!(!speed_menu.dismisses_on_background_or_pip());

        let audio_delay_menu = PlayerSurface::Menu {
            kind: Menu::AudioDelay,
            parent: Some(MoreToolAction::AudioDelay),
        };
        assert_eq!(Menu::AudioDelay.title(), "音画同步");
        assert!(audio_delay_menu.is_menu_open());
        assert!(audio_delay_menu.is_selecting());
        assert!(audio_delay_menu.blocks_auto_hide());
        assert!(!audio_delay_menu.dismisses_on_background_or_pip());

        let drawer = PlayerSurface::Drawer(FullscreenDrawerTab::Episodes);
        assert!(drawer.is_menu_open());
        assert!(drawer.is_selecting());
        assert!(drawer.dismisses_on_background_or_pip());

        let transcript = PlayerSurface::Transcript { restore_full: true };
        assert!(transcript.is_selecting());
        assert!(transcript.blocks_hold());
        assert!(!transcript.hides_progress_meter());
        assert!(!transcript.dismisses_on_background_or_pip());

        assert!(PlayerSurface::Story.blocks_recovery());
        assert!(PlayerSurface::Story.blocks_hold());
        assert!(PlayerSurface::Story.is_selecting());
        assert!(!PlayerSurface::Story.is_menu_open());
    }

    #[test]
    fn native_status_boundary_parsing_maps_phases_and_errors_exhaustively() {
        let ready_playing = NativeStatus::from(RawStatus {
            id: 7,
            phase: "ready".into(),
            playing: true,
            first_frame: true,
            ..RawStatus::default()
        });
        assert_eq!(ready_playing.state, NativeState::Playing);
        assert!(ready_playing.is_ready());
        assert!(!ready_playing.is_released());
        assert!(ready_playing.output_ready());

        let ready_paused = NativeStatus::from(RawStatus {
            id: 7,
            phase: "ready".into(),
            playing: false,
            ..RawStatus::default()
        });
        assert_eq!(ready_paused.state, NativeState::Paused);
        assert!(ready_paused.is_ready());
        assert!(!ready_paused.output_ready());

        let painted_early = NativeStatus::from(RawStatus {
            id: 7,
            phase: "loading".into(),
            first_frame: false,
            rendered_frames: 1,
            ..RawStatus::default()
        });
        assert!(painted_early.output_ready());

        let buffering = NativeStatus::from(RawStatus {
            phase: "buffering".into(),
            ..RawStatus::default()
        });
        assert_eq!(buffering.state, NativeState::Buffering);
        assert!(!buffering.is_ready());

        let ended_released = NativeStatus::from(RawStatus {
            phase: "ended".into(),
            released: true,
            ..RawStatus::default()
        });
        assert_eq!(ended_released.state, NativeState::Ended { released: true });
        assert!(ended_released.is_released());
        assert!(!ended_released.is_ready());

        let released = NativeStatus::from(RawStatus {
            phase: "ready".into(),
            released: true,
            ..RawStatus::default()
        });
        assert_eq!(released.state, NativeState::Released);
        assert!(released.is_released());

        let decoder_err = NativeStatus::from(RawStatus {
            phase: "error".into(),
            error_category: "decoder".into(),
            video_failure: true,
            error: Some("decode failed".into()),
            ..RawStatus::default()
        });
        assert!(matches!(
            decoder_err.state,
            NativeState::Error {
                category: NativeErrorCategory::Decoder,
                video_failure: true,
                ..
            }
        ));
        assert!(!decoder_err.is_audio_output_error());
        assert_eq!(decoder_err.error_message(), Some("decode failed"));
    }

    #[test]
    fn session_state_transitions_eliminate_zero_id_sentinel() {
        let mut state = SessionState::Idle;
        assert_eq!(state.session_id(), None);
        assert!(!state.is_failed());
        assert!(state.request_pause_before_open());
        assert!(state.pause_on_open());

        state = SessionState::CheckingResume {
            pause_on_open: false,
        };
        assert_eq!(state.session_id(), None);
        assert!(state.request_pause_before_open());
        assert!(state.pause_on_open());

        state = SessionState::Resolving {
            clip: Clip::from(NonZeroU32::MIN),
            position_ms: 12_000,
            autoplay: true,
            pause_on_open: false,
        };
        assert_eq!(state.session_id(), None);
        assert_eq!(state.position_ms(), 12_000);
        assert!(state.is_requested());
        assert!(state.request_pause_before_open());
        assert!(!state.is_requested());

        state = SessionState::Active {
            session_id: 42,
            clip: Clip::from(NonZeroU32::MIN),
            catalog: None,
            native: NativeStatus::initial(42, 12_000, true),
            pending_seek: Some(PendingSeek {
                target: 12_000,
                requested: now(),
            }),
        };
        assert_eq!(state.session_id(), Some(42));
        assert!(state.pending_seek().is_some());
        assert!(!state.request_pause_before_open());

        state = SessionState::Failed {
            clip: Clip::from(NonZeroU32::MIN),
            position_ms: 12_000,
            catalog: None,
            native: None,
            error: PlaybackError::Retry("network".into()),
        };
        assert_eq!(state.session_id(), None);
        assert!(state.is_failed());
        assert!(!state.request_pause_before_open());
        assert_eq!(state.position_ms(), 12_000);
    }

    #[test]
    fn rapid_clip_replacement_play_toggle_and_seek_projection_never_lock_up() {
        let mut state = SessionState::CheckingResume {
            pause_on_open: false,
        };
        assert!(state.request_pause_before_open());
        assert!(state.pause_on_open());
        assert!(state.request_play_before_open(false));
        assert!(!state.pause_on_open());
        assert!(state.request_play_before_open(true));
        assert!(state.pause_on_open());
        assert!(state.request_play_before_open(true));
        assert!(!state.pause_on_open());

        state = SessionState::Resolving {
            clip: Clip::from(NonZeroU32::MIN),
            position_ms: 0,
            autoplay: true,
            pause_on_open: false,
        };
        assert!(state.is_requested());
        assert!(state.request_pause_before_open());
        assert!(!state.is_requested());
        assert!(state.request_play_before_open(true));
        assert!(state.is_requested());
        assert!(!state.pause_on_open());

        state = SessionState::Idle;
        assert!(!state.pause_on_open());
        state = SessionState::Resolving {
            clip: Clip::from(NonZeroU32::new(2).unwrap()),
            position_ms: 0,
            autoplay: true,
            pause_on_open: false,
        };
        assert!(state.is_requested());
        assert!(!state.pause_on_open());

        let now = now();
        let mut seek = PendingSeek {
            target: 30_000,
            requested: now,
        };
        assert_eq!(
            seek.projected(5_000, now + Duration::from_millis(100)),
            30_000
        );
        seek = PendingSeek {
            target: 90_000,
            requested: now + Duration::from_millis(120),
        };
        assert_eq!(
            seek.projected(30_000, now + Duration::from_millis(200)),
            90_000
        );
        assert_eq!(
            seek.projected(89_700, now + Duration::from_millis(250)),
            89_700
        );
        assert_eq!(seek.projected(40_000, now + Duration::from_secs(4)), 40_000);
    }
}
