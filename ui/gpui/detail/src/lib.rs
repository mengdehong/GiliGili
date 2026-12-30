#[cfg(feature = "playback-test")]
pub mod playback_test;
mod audio;
mod cast;
mod chrome;
mod commands;
mod danmaku;
mod episodes;
mod fullscreen;
mod fullscreen_header;
mod gestures;
mod guide;
mod history;
mod input;
mod interactive;
mod layout;
mod media;
mod mode;
mod offline;
mod options;
mod overlay;
pub use ui_kit::ui::player::rate_label;
mod pgc;
mod pip;
mod player_sidebar;
mod progress;
mod screenshot;
mod scroll_mini_player;
mod seek;
mod segments;
mod startup;
mod subtitles;
mod suspended;
pub use subtitles::caption as subtitle_caption;
mod timeline;
mod video;
mod watch;
mod watched;

use ui_core::network::{Priority, ReadExecutor};
use ui_core::time::Instant;
use std::{
    num::{NonZeroU32, NonZeroU64},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, ClipboardItem, Context, Div, ElementId, Entity,
    EventEmitter, FocusHandle, MouseButton, ObjectFit, Pixels, ScrollAnchor, ScrollEvent, ScrollHandle,
    SharedString, Size, Subscription, Task, UniformListScrollHandle, Window, WindowVisibility,
    base::{ElementExt, SelectableText, TextSelection},
    component::{
        WindowExt,
        menu::{ContextMenuExt, PopupMenuItem},
        slider::{SliderEvent, SliderState, SliderValue},
        text::TextView,
    },
    div, img,
    prelude::*,
    px, relative, rgb,
};

use app_core::{
    Application, Episode, RequestError, VideoCard, VideoDetail,
    accounts::Purpose,
    comments::{Content, Subject, SubjectKind},
    history::{PlaybackSettings, ResumePoint, WatchProgress, WatchedMedia},
    links::{Bvid, CommentAnchor, VideoId, VideoLink},
    network::NetworkFailure,
    pgc::SeasonLink,
    streams::CatalogRequest,
};

use media_core::{
    playback::{Phase, PlayerOptions, Start, StartupStage, StartupTrace, Status},
    source::Source,
};
use media_output::{Command, Player, Update};
use ui_comments::{CommentsPresentation, CommentsView, HistoryComments};
use ui_core::{
    accounts::{AccountChanges, VideoIdentity},
    actions::{OpenContentLink, SearchText},
    content_links,
    incognito::Incognito,
    media_session::{
        self, Command as MediaCommand, MenuAction, MenuControls, MenuItemState, TrackCommand,
    },
    playback::{
        Departure, FrameOutput, PlaybackSurface, PlaybackTitlePlacement, Presentation, ResumeScope,
        PlaybackWindow, SuspendedPlayback, VideoOpen, update_in_owner_window,
    },
    preferences::{
        CommentPrefs, FeedWidth, InteractionPrefs, Settings, VideoPrefs,
        feed::Filters,
        media::{MediaChange, MediaPrefs},
    },
    services::{CurrentSettings, LocalHistory, WatchedCleared, application, playback_backend},
    snapshot::Load,
    watch_sync,
};
use ui_downloads::{DownloadPanel, cache_cover};
use ui_kit::ui::{
    self, Palette,
    player::{
        self,
        frame::{VideoFrame, render_frame},
        input::{FullscreenMode, PressedKeys},
        pip::PlayerWindow,
        shutdown,
        volume::VolumeControl,
    },
    scroll_latch::{ScrollFrame, ScrollLatch, WheelLatch},
    theme::player as player_color,
};

use overlay::PlayerLayout;
pub use commands::VideoCommand;
pub use danmaku::DanmakuPreferences;
use danmaku::DanmakuState;
use episodes::{EpisodeQueue, SidebarRow, SidebarTab};
pub use fullscreen::PlayerContinuation;
use fullscreen::{Fullscreen, HoldTrigger, SpeedHold};
use gestures::PendingStageClick;
use history::HistoryPoster;
pub use history::{DetachedDetail, DetailSnapshot, DetailVisit, SavedPlayback};
use input::{HeldKey, PlaybackScroll, SeekJump};
use interactive::InteractiveState;
use layout::NarrowContentTab;
use media::{MediaState, ResolvedPlayback};
use mode::{LayoutChoice, PlaybackKind, PlaybackMode};
use offline::LocalInfo;
pub use pgc::{SeasonEvent, SeasonPlayback};
use seek::SeekInput;
use segments::Segments;
use startup::{PrefetchedCatalog, fetch_catalog, resolve_catalog, traced};
use subtitles::Subtitles;
use timeline::Timeline;
use video::VideoTools;
use watched::{PlaybackItem, WatchedPlayback};

const SAVE_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
enum StartPosition {
    Beginning,
    Link(Duration),
    Resume(Duration),
}

impl StartPosition {
    fn time(self) -> Option<Duration> {
        match self {
            Self::Beginning => None,
            Self::Link(position) | Self::Resume(position) => Some(position),
        }
    }
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct PlaybackStart {
    cid: NonZeroU64,
    part: NonZeroU32,
    position: StartPosition,
}

pub enum Deactivation {
    Continued(Presentation),
    Suspended,
    Stopped,
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct RestartPlayback {
    start: Start,
    selection: Option<PlaybackStart>,
    private: bool,
    controls: Option<history::RestartControls>,
}

impl PlaybackStart {
    fn resolve(
        detail: &VideoDetail,
        link: &VideoLink,
        saved: Option<ResumePoint>,
    ) -> Result<Self, String> {
        if !detail.interactive
            && let Some(saved) = saved
            && link.start.is_none()
            && link.part.is_none_or(|number| number == saved.part)
            && let Ok(part) = detail.part(Some(saved.part))
            && part.cid == saved.cid
        {
            return Ok(Self {
                cid: part.cid,
                part: part.number,
                position: match app_core::history::resumable_position(saved.position) {
                    Some(position) => StartPosition::Resume(position),
                    None => StartPosition::Beginning,
                },
            });
        }
        let part = detail.part(link.part)?;
        Ok(Self {
            cid: part.cid,
            part: part.number,
            position: link.start.map_or(StartPosition::Beginning, StartPosition::Link),
        })
    }
}

const PLAYBACK_ACCOUNT_HINT: &str = "可仅将账号用于「视频取流」，推荐和观看记录可保持游客模式。";

#[derive(Clone)]
struct ReadyVideo {
    detail: Arc<VideoDetail>,
    start: Result<PlaybackStart, String>,
    saved: Result<Option<ResumePoint>, String>,
    saved_revision: u64,
    metadata_saved: Option<NonZeroU32>,
}

impl ReadyVideo {
    fn new(detail: VideoDetail, link: &VideoLink, private: bool, cx: &gpui_kit::App) -> Self {
        let saved = if private {
            Ok(None)
        } else {
            Self::video_position(&detail, link, cx)
        };
        let start = PlaybackStart::resolve(&detail, link, saved.as_ref().ok().copied().flatten());
        Self {
            detail: Arc::new(detail),
            start,
            saved,
            metadata_saved: None,
            saved_revision: AccountChanges::revision(cx, Purpose::History),
        }
    }

    fn video_position(
        detail: &VideoDetail,
        link: &VideoLink,
        cx: &App,
    ) -> Result<Option<ResumePoint>, String> {
        if detail.parts.len() < 2 || cx.global::<Incognito>().is_enabled() || detail.interactive {
            return Self::read_position(&detail.bvid, cx);
        }
        let store = cx.global::<LocalHistory>().store()?;
        let identity = LocalHistory::playback_identity(&ui_core::services::application(cx));
        app_core::list::EpisodeHistory::parts(detail, identity, store)
            .map(|history| history.part_resume(detail, link.part))
            .map_err(|error| error.to_string())
    }

    fn read_position(bvid: &Bvid, cx: &gpui_kit::App) -> Result<Option<ResumePoint>, String> {
        if cx.global::<Incognito>().is_enabled() {
            return Ok(None);
        }
        watch::local_position(bvid, cx).map_err(|error| format!("无法读取本地播放进度。{error}"))
    }

    fn select_start(&mut self, link: &VideoLink) {
        self.start = self.start_for(link);
    }

    fn start_for(&self, link: &VideoLink) -> Result<PlaybackStart, String> {
        PlaybackStart::resolve(&self.detail, link, self.saved.as_ref().ok().copied().flatten())
    }

    fn prepare_save(&mut self, progress: WatchProgress) -> Option<app_core::history::PlaybackRecord> {
        let Ok(start) = self.start else { return None };
        let position = position_of(progress);
        let point = ResumePoint { cid: start.cid, part: start.part, position };
        if progress != WatchProgress::Completed
            && let Ok(saved) = self.saved
            && if position.is_zero() {
                saved.is_none_or(|saved| saved.cid != point.cid)
            } else {
                saved == Some(point)
            }
        {
            return None;
        }
        self.saved = Ok((!position.is_zero()).then_some(point));
        Some(match progress {
            WatchProgress::At(_) => app_core::history::PlaybackRecord::GuestResume(point),
            WatchProgress::Completed => {
                app_core::history::PlaybackRecord::GuestCompletion { cid: start.cid, part: start.part }
            }
        })
    }
}

struct Checkpoint {
    latest: Option<WatchProgress>,
    next_save: Instant,
}

impl Checkpoint {
    fn new() -> Self {
        Self {
            latest: None,
            next_save: Instant::now() + SAVE_INTERVAL,
        }
    }

    fn position(&self) -> Option<Duration> {
        self.latest.map(position_of)
    }

    fn update(&mut self, previous: &Status, current: &Status) -> Option<WatchProgress> {
        let position = current.confirmed_position?;
        if current.phase == Phase::Ended {
            self.latest = Some(WatchProgress::Completed);
            return (previous.phase != Phase::Ended || previous.confirmed_position.is_none())
                .then_some(WatchProgress::Completed);
        }
        if position.is_zero() && current.seek_revision == 0 {
            return None;
        }
        let progress = WatchProgress::At(position);
        self.latest = Some(progress);
        let now = Instant::now();
        if now >= self.next_save
            || (current.phase == Phase::Paused
                && (previous.phase != Phase::Paused
                    || previous.confirmed_position != current.confirmed_position))
            || (position.is_zero() && previous.seek_revision != current.seek_revision)
        {
            self.next_save = now + SAVE_INTERVAL;
            Some(progress)
        } else {
            None
        }
    }
}

fn trace_playback(info: &media_core::playback::PlaybackInfo, danmaku_enabled: bool) {
    use std::{
        ffi::OsStr,
        io::Write as _,
        sync::{Mutex, OnceLock},
    };

    static ENABLED: OnceLock<bool> = OnceLock::new();
    if !*ENABLED
        .get_or_init(|| std::env::var_os("GILIGILI_TRACE_STARTUP").as_deref() == Some(OsStr::new("1")))
    {
        return;
    }
    let Some(video) = info.video.as_ref() else {
        return;
    };
    let (Some([width, height]), Some(codec)) = (video.resolution, video.codec.as_deref()) else {
        return;
    };
    let line = format!(
        "giligili.playback resolution={width}x{height} codec={codec} danmaku={}",
        if danmaku_enabled { "on" } else { "off" }
    );
    static LAST: OnceLock<Mutex<String>> = OnceLock::new();
    let mut last = LAST
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if *last != line {
        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(stderr, "{line}");
        let _ = stderr.flush();
        *last = line;
    }
}

fn status_presentation_changed(previous: &Status, next: &Status) -> bool {
    previous.phase != next.phase
        || previous.duration != next.duration
        || previous.seekable != next.seekable
        || previous.seek_revision != next.seek_revision
        || previous.confirmed_position.is_some() != next.confirmed_position.is_some()
        || previous.display_size != next.display_size
        || previous.info != next.info
        || previous.subtitle_revision != next.subtitle_revision
        || previous.subtitle_error != next.subtitle_error
        || previous.speed != next.speed
        || previous.super_resolution != next.super_resolution
        || previous.supports_super_resolution != next.supports_super_resolution
}

fn position_of(progress: WatchProgress) -> Duration {
    match progress {
        WatchProgress::At(position) => position,
        WatchProgress::Completed => Duration::ZERO,
    }
}

enum Progress {
    Following,
    Dragging(f64),
    Seeking { position: f64, revision: u64 },
}

impl Progress {
    fn position(&self, current: f64) -> f64 {
        match *self {
            Self::Following => current,
            Self::Dragging(position) | Self::Seeking { position, .. } => position,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StartOrigin {
    New,
    Reload,
    Restore,
}

#[derive(Clone, Copy)]
enum PlaybackLoad {
    New { start: Start, merge_resume: bool, private: bool },
    Reload { start: Start, private: bool },
    Restore { start: Start, merge_resume: bool, private: bool },
    AccountSwitch(Start),
    Refresh(Start),
}

#[derive(Clone, Copy)]
struct ResolvedLoad {
    start: Start,
    retry: Option<Start>,
    merge_resume: bool,
    private: bool,
    resume_notice: bool,
}

impl PlaybackLoad {
    fn resolve(
        self,
        failed_retry: Option<Start>,
        session_private: bool,
        global_incognito: bool,
    ) -> ResolvedLoad {
        let (start, retry, merge_resume, force_private, resume_notice) = match self {
            Self::AccountSwitch(start) | Self::Refresh(start) => {
                (start, Some(start), false, false, false)
            }
            Self::Reload { start, private } => {
                (failed_retry.unwrap_or(start), failed_retry, false, private, false)
            }
            Self::New { start, merge_resume, private } => (
                failed_retry.unwrap_or(start),
                failed_retry,
                merge_resume && failed_retry.is_none(),
                private,
                failed_retry.is_none(),
            ),
            Self::Restore { start, merge_resume, private } => (
                failed_retry.unwrap_or(start),
                failed_retry,
                merge_resume && failed_retry.is_none(),
                private,
                false,
            ),
        };
        let private = force_private || global_incognito || (retry.is_some() && session_private);
        ResolvedLoad { start, retry, merge_resume, private, resume_notice }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ActiveVisibility {
    #[default]
    Normal,
    AutoPausedWhileHidden,
}

#[derive(Clone, Copy)]
pub(crate) enum DeferredResume {
    Idle,
    Autoplay,
    Restart(RestartPlayback),
}

enum StartNotice {
    Resume(Duration),
    QualitySwitch(SharedString),
}

pub(crate) struct ActivePlayback {
    pub(crate) player: Box<dyn Player>,
    pub(crate) media_track: Box<media_session::Track>,
    pub(crate) status: Box<Status>,
    pub(crate) progress: Progress,
    pub(crate) checkpoint: Checkpoint,
    pub(crate) initial: Start,
    start_notice: Option<StartNotice>,
    _updates: Task<()>,
}

pub(crate) enum PlaybackSession {
    Idle,
    PendingAutoplay,
    PendingRestart(RestartPlayback),
    HistoryDeferred {
        resume: DeferredResume,
        waiting_for_queue: bool,
    },
    Resolving {
        start: Start,
        _task: Task<()>,
    },
    Active {
        active: Box<ActivePlayback>,
        visibility: ActiveVisibility,
    },
    SuspendedHot {
        active: Box<ActivePlayback>,
        restart: RestartPlayback,
    },
    Failed {
        error: RequestError,
        retry: Option<Start>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ContentAccess {
    Automatic,
    Requested,
}

impl PlaybackSession {
    fn load_failed(error: RequestError, retry: Option<Start>, start: Start, private: bool) -> Self {
        Self::Failed { error, retry: retry.or(private.then_some(start)) }
    }

    pub(crate) fn failed(error: RequestError) -> Self {
        Self::Failed { error, retry: None }
    }

    pub(crate) fn active(&self) -> Option<&ActivePlayback> {
        match self {
            Self::Active { active, .. } => Some(active),
            Self::Idle
            | Self::PendingAutoplay
            | Self::PendingRestart(_)
            | Self::HistoryDeferred { .. }
            | Self::Resolving { .. }
            | Self::SuspendedHot { .. }
            | Self::Failed { .. } => None,
        }
    }

    pub(crate) fn active_mut(&mut self) -> Option<&mut ActivePlayback> {
        match self {
            Self::Active { active, .. } => Some(active),
            Self::Idle
            | Self::PendingAutoplay
            | Self::PendingRestart(_)
            | Self::HistoryDeferred { .. }
            | Self::Resolving { .. }
            | Self::SuspendedHot { .. }
            | Self::Failed { .. } => None,
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active().is_some()
    }

    pub(crate) fn is_resolving(&self) -> bool {
        match self {
            Self::Resolving { .. } => true,
            Self::Idle
            | Self::PendingAutoplay
            | Self::PendingRestart(_)
            | Self::HistoryDeferred { .. }
            | Self::Active { .. }
            | Self::SuspendedHot { .. }
            | Self::Failed { .. } => false,
        }
    }

    pub(crate) fn is_resolving_or_active(&self) -> bool {
        match self {
            Self::Resolving { .. } | Self::Active { .. } => true,
            Self::Idle
            | Self::PendingAutoplay
            | Self::PendingRestart(_)
            | Self::HistoryDeferred { .. }
            | Self::SuspendedHot { .. }
            | Self::Failed { .. } => false,
        }
    }

    pub(crate) fn is_failed(&self) -> bool {
        match self {
            Self::Failed { .. } => true,
            Self::Idle
            | Self::PendingAutoplay
            | Self::PendingRestart(_)
            | Self::HistoryDeferred { .. }
            | Self::Resolving { .. }
            | Self::Active { .. }
            | Self::SuspendedHot { .. } => false,
        }
    }

    pub(crate) fn is_history_deferred(&self) -> bool {
        match self {
            Self::HistoryDeferred { .. } => true,
            Self::Idle
            | Self::PendingAutoplay
            | Self::PendingRestart(_)
            | Self::Resolving { .. }
            | Self::Active { .. }
            | Self::SuspendedHot { .. }
            | Self::Failed { .. } => false,
        }
    }

    pub(crate) fn is_inactive_unstarted(&self) -> bool {
        match self {
            Self::Idle | Self::PendingAutoplay | Self::PendingRestart(_) => true,
            Self::HistoryDeferred { .. }
            | Self::Resolving { .. }
            | Self::Active { .. }
            | Self::SuspendedHot { .. }
            | Self::Failed { .. } => false,
        }
    }

    pub(crate) fn is_paused_while_hidden(&self) -> bool {
        match self {
            Self::Active {
                visibility: ActiveVisibility::AutoPausedWhileHidden,
                ..
            } => true,
            Self::Active { visibility: ActiveVisibility::Normal, .. }
            | Self::Idle
            | Self::PendingAutoplay
            | Self::PendingRestart(_)
            | Self::HistoryDeferred { .. }
            | Self::Resolving { .. }
            | Self::SuspendedHot { .. }
            | Self::Failed { .. } => false,
        }
    }

    pub(crate) fn clear_paused_while_hidden(&mut self) {
        if let Self::Active { visibility, .. } = self {
            *visibility = ActiveVisibility::Normal;
        }
    }

    pub(crate) fn pending_restart(&self) -> Option<RestartPlayback> {
        match self {
            Self::PendingRestart(restart)
            | Self::HistoryDeferred { resume: DeferredResume::Restart(restart), .. }
            | Self::SuspendedHot { restart, .. } => Some(*restart),
            Self::Idle
            | Self::PendingAutoplay
            | Self::HistoryDeferred {
                resume: DeferredResume::Idle | DeferredResume::Autoplay,
                ..
            }
            | Self::Resolving { .. }
            | Self::Active { .. }
            | Self::Failed { .. } => None,
        }
    }

    pub(crate) fn take_pending_restart(&mut self) -> Option<RestartPlayback> {
        match *self {
            Self::PendingRestart(restart) => {
                *self = Self::Idle;
                Some(restart)
            }
            Self::Idle
            | Self::PendingAutoplay
            | Self::HistoryDeferred { .. }
            | Self::Resolving { .. }
            | Self::Active { .. }
            | Self::SuspendedHot { .. }
            | Self::Failed { .. } => None,
        }
    }

    pub(crate) fn take_pending_autoplay(&mut self) -> bool {
        match self {
            Self::PendingAutoplay => {
                *self = Self::Idle;
                true
            }
            Self::Idle
            | Self::PendingRestart(_)
            | Self::HistoryDeferred { .. }
            | Self::Resolving { .. }
            | Self::Active { .. }
            | Self::SuspendedHot { .. }
            | Self::Failed { .. } => false,
        }
    }

    pub(crate) fn wants_load_autoplay(&self) -> bool {
        match self {
            Self::PendingAutoplay | Self::PendingRestart(_) => true,
            Self::Idle
            | Self::HistoryDeferred { .. }
            | Self::Resolving { .. }
            | Self::Active { .. }
            | Self::SuspendedHot { .. }
            | Self::Failed { .. } => false,
        }
    }

    pub(crate) fn activate_history(&mut self) -> bool {
        match *self {
            Self::HistoryDeferred { resume, .. } => {
                *self = match resume {
                    DeferredResume::Idle => Self::Idle,
                    DeferredResume::Autoplay => Self::PendingAutoplay,
                    DeferredResume::Restart(restart) => Self::PendingRestart(restart),
                };
                true
            }
            Self::Idle
            | Self::PendingAutoplay
            | Self::PendingRestart(_)
            | Self::Resolving { .. }
            | Self::Active { .. }
            | Self::SuspendedHot { .. }
            | Self::Failed { .. } => false,
        }
    }

    pub(crate) fn request_play_from_history(&mut self) -> bool {
        match self {
            Self::HistoryDeferred { resume, .. } => {
                *resume = match *resume {
                    DeferredResume::Restart(mut restart) => {
                        restart.start.paused = false;
                        DeferredResume::Restart(restart)
                    }
                    DeferredResume::Idle | DeferredResume::Autoplay => DeferredResume::Autoplay,
                };
                true
            }
            Self::Idle
            | Self::PendingAutoplay
            | Self::PendingRestart(_)
            | Self::Resolving { .. }
            | Self::Active { .. }
            | Self::SuspendedHot { .. }
            | Self::Failed { .. } => false,
        }
    }

    pub(crate) fn set_waiting_for_queue(&mut self, waiting: bool) {
        if let Self::HistoryDeferred { waiting_for_queue, .. } = self {
            *waiting_for_queue = waiting;
        }
    }

    pub(crate) fn take_waiting_for_queue(&mut self) -> bool {
        match self {
            Self::HistoryDeferred { waiting_for_queue, .. } if *waiting_for_queue => {
                *waiting_for_queue = false;
                true
            }
            Self::Idle
            | Self::PendingAutoplay
            | Self::PendingRestart(_)
            | Self::HistoryDeferred { .. }
            | Self::Resolving { .. }
            | Self::Active { .. }
            | Self::SuspendedHot { .. }
            | Self::Failed { .. } => false,
        }
    }

    pub(crate) fn clear_deferred_start(&mut self) {
        match self {
            Self::PendingAutoplay | Self::PendingRestart(_) | Self::HistoryDeferred { .. } => {
                *self = Self::Idle;
            }
            Self::Idle
            | Self::Resolving { .. }
            | Self::Active { .. }
            | Self::SuspendedHot { .. }
            | Self::Failed { .. } => {}
        }
    }
}

pub struct OpenRelated {
    pub card: VideoCard,
    pub action: RelatedAction,
}

#[derive(Clone, Copy)]
pub enum RelatedAction {
    Open,
    Play,
    ContinueInPlayer,
}

const COVER_FADE: Duration = Duration::from_millis(130);

fn detail_preview(
    link: &VideoLink,
    episode: Option<&Episode>,
    card: Option<VideoCard>,
) -> (Option<VideoCard>, Option<NonZeroU64>) {
    let episode = episode.filter(|episode| episode.link.id == link.id && episode.link.part == link.part);
    let card = card
        .filter(|card| link.id.bvid().as_deref() == Some(&card.bvid))
        .or_else(|| {
            let episode = episode?;
            let mut card = content_links::video_card_preview(
                link,
                &episode.title,
                "",
                None,
                episode.cover.as_deref(),
            )?;
            card.duration = episode.duration;
            Some(card)
        });
    (card, episode.and_then(|episode| episode.cid))
}

enum DetailMetadata {
    Video(Box<VideoDetail>, Option<PrefetchedCatalog>),
    Season(app_core::pgc::Season),
}

pub struct DetailView {
    shortcut_hints: ui_kit::ui::keycaps::ShortcutHints,
    list_hints: ui_kit::ui::keycaps::FixedHints,
    api: Application,
    mode: PlaybackMode,
    title_placement: PlaybackTitlePlacement,
    surface: PlaybackSurface,
    card: Option<VideoCard>,
    focus: FocusHandle,
    interaction_anchor: ScrollAnchor,
    episodes_anchor: ScrollAnchor,
    sidebar_anchor: ScrollAnchor,
    sidebar_panel: player::CachedPanel<Self>,
    player_sidebar_panel: player::CachedPanel<Self>,
    lower_sidebar_panel: player::CachedPanel<Self>,
    sidebar_scroll: ScrollHandle,
    sidebar_scroll_latch: ScrollLatch<ElementId>,
    episodes_focus: FocusHandle,
    sidebar_cursor: Option<SidebarRow>,
    reveal_related_row: std::rc::Rc<std::cell::Cell<bool>>,
    episode_scroll: UniformListScrollHandle,
    detail: Load<ReadyVideo>,
    media: MediaState,
    media_prefs: MediaPrefs,
    download_panel: Option<Entity<DownloadPanel>>,
    download_focus: FocusHandle,
    episode_queue: EpisodeQueue,
    sidebar_tab: Option<SidebarTab>,
    playback_scope: Option<ResumeScope>,
    history_poster: Option<HistoryPoster>,
    opening_cover: Option<Arc<gpui_kit::RenderImage>>,
    cover_fade: Option<Task<()>>,
    history_comments: Option<Arc<HistoryComments>>,
    playback: PlaybackSession,
    watch: watch::PlaybackWatch,
    review: app_core::watch_sync::ReviewGuard,
    protected_review: bool,
    save_seq: u64,
    resume_notice: Option<overlay::ResumeNotice>,
    watched: WatchedPlayback,
    startup_trace: Option<StartupTrace>,
    settings: PlaybackSettings,
    options: PlayerOptions,
    picture: options::Picture,
    current_rate: Option<u16>,
    repeat_current: Option<bool>,
    speed_hold: SpeedHold,
    pending_stage_click: Option<PendingStageClick>,
    held_key: HeldKey,
    pressed_keys: PressedKeys,
    speed_wheel: chrome::SpeedWheel,
    playback_scroll: PlaybackScroll,
    volume: VolumeControl,
    fullscreen: Fullscreen,
    overlay: player::overlay::ControlsOverlay,
    hint: ui::player::Hint,
    layout: LayoutChoice,
    player_window: PlayerWindow<Self>,
    cast: cast::Cast,
    control_menu: player::menu::ControlMenu<chrome::ControlPanel>,
    keyboard_picker: Option<chrome::KeyboardPicker>,
    settings_error: Option<String>,
    frame: Entity<VideoFrame>,
    slider: Entity<SliderState>,
    controls: Entity<chrome::ControlStrip>,
    controls_focus: FocusHandle,
    progress_meter: Entity<progress::ProgressMeter>,
    subtitle_overlay: Entity<subtitles::SubtitleOverlay>,
    timeline_preview: Entity<timeline::TimelinePreview>,
    fullscreen_focus: FocusHandle,
    player_sidebar: player_sidebar::Sidebar,
    player_sidebar_focus: FocusHandle,
    player_related_scroll: ScrollHandle,
    player_intro_latch: ScrollLatch<ElementId>,
    control_picker_focus: FocusHandle,
    timer: Entity<shutdown::Timer>,
    seek_input: SeekInput,
    timeline: Timeline,
    segments: Segments,
    danmaku: DanmakuState,
    subtitles: Subtitles,
    interaction: InteractiveState,
    #[cfg(feature = "playback-test")]
    probe: Option<playback_test::Sample>,
    #[cfg(feature = "memory-soak")]
    pub on_detail_paint: Option<Box<dyn FnOnce()>>,
    seek_revision: u64,
    metadata_request: Option<Task<()>>,
    prefetched_catalog: Option<PrefetchedCatalog>,
    next_episode: Option<startup::NextEpisode>,
    scroll: ScrollHandle,
    page_scroll_latch: ScrollLatch<ElementId>,
    scroll_mini_player: scroll_mini_player::ScrollMiniPlayer,
    comments: Option<Entity<CommentsView>>,
    narrow_content_tab: NarrowContentTab,
    narrow_tabs_focus: FocusHandle,
    comment_link: Option<(VideoId, CommentAnchor)>,
    comment_prefs: CommentPrefs,
    comment_width: FeedWidth,
    comment_resize: ui::width::WidthResize<()>,
    interactions: InteractionPrefs,
    video_prefs: VideoPrefs,
    related_filters: Filters,
    recommendations: ui_core::feed::BrowseIdentity,
    metadata_identity: ui_core::feed::BrowseIdentity,
    tools: VideoTools,
    content_width: f32,
    content_height: f32,
    sidebar_width: Option<f32>,
    palette: Palette,
    _slider_events: Subscription,
    _shutdown_events: Subscription,
    _watched_events: [Subscription; 7],
    _sponsor: Subscription,
    _input_events: [Subscription; 8],
}

pub struct CommentWidthChanged(pub FeedWidth);
impl EventEmitter<CommentWidthChanged> for DetailView {}
impl EventEmitter<SearchText> for DetailView {}
impl EventEmitter<OpenRelated> for DetailView {}
impl EventEmitter<DanmakuPreferences> for DetailView {}
impl EventEmitter<MediaChange> for DetailView {}
impl EventEmitter<SeasonEvent> for DetailView {}

impl DetailView {
    pub fn new(
        link: VideoLink,
        mut open: VideoOpen,
        timer: Entity<shutdown::Timer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let card = open
            .card
            .or_else(|| ui_core::feed::VideoIntent::card(&link.id, window, cx));
        let (card, hint) =
            detail_preview(&link, open.playlist.as_ref().map(|list| list.current()), card);
        open.card = card;
        let origin = open.list_origin;
        let pages = open.pages.take();
        let mut view = Self::build(PlaybackMode::vod(link), open, timer, window, cx);
        if let Some(origin) = origin {
            view.open_playlist(origin, pages, cx);
        }
        if view.options.autoplay {
            view.playback = PlaybackSession::PendingAutoplay;
        }
        view.fetch_detail_with_hint(hint, window, cx);
        view
    }

    pub fn local(
        path: PathBuf,
        timer: Entity<shutdown::Timer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let view = Self::build(
            PlaybackMode::LocalFile { path, info: LocalInfo::new(cx) },
            VideoOpen { play_now: true, ..Default::default() },
            timer,
            window,
            cx,
        );
        cx.defer_in(window, |view, window, cx| {
            if view.playback.take_pending_autoplay() {
                view.play(window, cx);
            }
        });
        view
    }

    pub fn season(
        (season, mut link): (SeasonPlayback, VideoLink),
        start: Option<Duration>,
        open: ui_core::content_links::SeasonOpen,
        timer: Entity<shutdown::Timer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        link.start = start.or(season.work.viewing.start);
        let mut view = Self::build(
            PlaybackMode::Season { link, playback: season },
            VideoOpen {
                play_now: start.is_some()
                    || matches!(
                        open,
                        content_links::SeasonOpen::Resume(_) | content_links::SeasonOpen::Advance
                    ),
                ..Default::default()
            },
            timer,
            window,
            cx,
        );
        view.prepare_season_episode(cx);
        if matches!(open, ui_core::content_links::SeasonOpen::Episodes) {
            view.sidebar_tab = Some(SidebarTab::Season);
            if view.is_theater(window) && view.player_sidebar_episode_tab().is_some() {
                view.player_sidebar.show_episodes();
                view.focus_player_sidebar(window, cx);
            }
        }
        view.refresh_season_follow(false, cx);
        if matches!(view.playback, PlaybackSession::PendingAutoplay)
            || (view.options.autoplay && !matches!(open, ui_core::content_links::SeasonOpen::Episodes))
        {
            view.playback = PlaybackSession::PendingAutoplay;
            cx.defer_in(window, |view, window, cx| {
                if view.playback.take_pending_autoplay() {
                    view.play(window, cx);
                }
            });
        }
        view
    }

    fn build(
        mode: PlaybackMode,
        VideoOpen { card, playlist, anchor, play_now, audio_only, .. }: VideoOpen,
        timer: Entity<shutdown::Timer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let slider = cx.new(|_| SliderState::new().max(1.).step(0.));
        let progress_focus = cx.focus_handle().tab_stop(true);
        let owner = cx.weak_entity();
        let controls = cx.new(|cx| chrome::ControlStrip::new(owner, &slider, &progress_focus, cx));
        let subtitle_overlay = cx.new(|_| subtitles::SubtitleOverlay::default());
        let timeline_preview = cx.new(timeline::TimelinePreview::new);
        let controls_focus = cx.focus_handle();
        let slider_events = cx.subscribe_in(&slider, window, |view, _, event, window, cx| {
            if window.last_input_was_touch()
                && matches!(event, SliderEvent::Release(_))
                && !view
                    .playback
                    .active()
                    .is_some_and(|active| matches!(active.progress, Progress::Dragging(_)))
            {
                return;
            }
            view.scrub(event, cx);
            view.warm_finished_recommendations(cx);
            view.refresh_controls(window, cx);
            view.sync_progress(true, window, cx);
            if matches!(event, SliderEvent::Release(SliderValue::Single(_)))
                && !window.last_input_was_keyboard()
            {
                window.focus(&view.focus, cx);
            }
        });
        let focus = cx.focus_handle().tab_stop(true);
        window.focus(&focus, cx);
        let control_picker_focus = cx.focus_handle();
        let input_events = [
            cx.subscribe_in(&subtitle_overlay, window, |view, _, _, window, cx| {
                window.focus(&view.focus, cx);
                view.refresh_controls(window, cx);
            }),
            cx.on_release(|view, cx| view.overlay.cursor.restore(cx)),
            cx.on_focus_in(&controls_focus, window, |view, window, cx| {
                view.refresh_controls(window, cx);
            }),
            cx.on_focus_out(&controls_focus, window, |view, _, window, cx| {
                view.refresh_controls(window, cx);
            }),
            cx.on_focus_out(&control_picker_focus, window, |view, _, window, cx| {
                if view.keyboard_picker.is_some()
                    || view.control_menu.active() == Some(chrome::ControlPanel::DanmakuStyle)
                {
                    view.close_control_panel();
                    view.show_controls(window, cx);
                    cx.notify();
                }
            }),
            cx.on_focus_out(&focus, window, |view, _, _, cx| view.player_focus_lost(cx)),
            cx.observe_window_activation(window, |view, window, cx| {
                if view.surface == PlaybackSurface::Page {
                    view.sync_online_viewers(window.is_visible() && window.is_window_active(), cx);
                }
                if !window.is_window_active() {
                    if view.player_sidebar.cancel_drag() {
                        cx.notify();
                    }
                    if view.keyboard_picker.is_some()
                        || view.control_menu.active() == Some(chrome::ControlPanel::DanmakuStyle)
                    {
                        view.close_control_panel();
                        cx.notify();
                    }
                    view.player_focus_lost(cx);
                }
                view.refresh_controls(window, cx);
            }),
            cx.observe_window_bounds(window, |view, window, cx| {
                view.sync_fullscreen(window);
                view.sync_menu_controls(window, cx);
            }),
        ];
        let comment_link = anchor
            .zip(mode.video_link())
            .map(|(anchor, link)| (link.id.clone(), anchor));
        let media_prefs = cx.global::<CurrentSettings>().0.media.clone();
        let sidebar_tab = media_prefs.theater_sidebar_tab;
        let layout = if audio_only {
            LayoutChoice::Selected(ui_core::preferences::media::PlaybackLayout::Standard)
        } else {
            mode.opening_layout(media_prefs.layouts)
        };
        let media = MediaState::new(audio_only);
        let volume = VolumeControl::new(media_prefs.volume, window, cx, Self::on_volume_action);
        let shutdown_events = cx.observe(&timer, |_, _, cx| cx.notify());
        let sponsor = cx.observe(&ui_core::sponsor::connection(cx), Self::sponsor_changed);
        let cloud_history = watch_sync::global(cx).clone();
        cx.observe_global::<ui_core::feed::WatchLater>(|_, cx| cx.notify())
            .detach();
        let watched_events = [
            cx.observe_global::<ui_core::danmaku::RuleSync>(Self::cloud_rules_changed),
            cx.observe_global::<ui_core::feed::PlatformBlocks>(|view, cx| {
                view.episode_queue.cancel_related();
                view.reset_related_videos();
                cx.notify();
            }),
            cx.observe_global::<ui_core::services::ReclaimCaches>(|view, _| view.next_episode = None),
            cx.observe_global::<Incognito>(Self::browse_context_changed),
            cx.observe_global::<AccountChanges>(Self::browse_context_changed),
            cx.observe_global::<WatchedCleared>(Self::watched_context_changed),
            cx.observe(&cloud_history, |view, _, cx| view.episode_sync_changed(cx)),
        ];
        let scroll = ScrollHandle::new();
        let sidebar_scroll = ScrollHandle::new();
        let mut view = Self {
            api: application(cx),
            mode,
            opening_cover: card
                .as_ref()
                .and_then(|card| ui::decoded_poster(card.cover.as_deref()?, cx)),
            cover_fade: None,
            title_placement: PlaybackTitlePlacement::Page,
            surface: PlaybackSurface::Page,
            card,
            focus,
            interaction_anchor: ScrollAnchor::for_handle(scroll.clone()),
            episodes_anchor: ScrollAnchor::for_handle(scroll.clone()),
            sidebar_anchor: ScrollAnchor::for_handle(sidebar_scroll.clone()),
            sidebar_panel: player::CachedPanel::new(cx, Self::page_sidebar),
            player_sidebar_panel: player::CachedPanel::new(cx, |view, window, cx| {
                view.player_sidebar_content(view.player_sidebar.top, window, cx)
            }),
            lower_sidebar_panel: player::CachedPanel::new(cx, |view, window, cx| {
                view.player_sidebar
                    .lower
                    .map_or_else(div, |pane| view.player_sidebar_content(pane, window, cx))
            }),
            sidebar_scroll,
            sidebar_scroll_latch: ScrollLatch::default(),
            episodes_focus: cx.focus_handle().tab_stop(true),
            sidebar_cursor: None,
            reveal_related_row: Default::default(),
            episode_scroll: UniformListScrollHandle::new(),
            detail: Load::Loading,
            media,
            media_prefs,
            download_panel: None,
            download_focus: cx.focus_handle().tab_stop(true),
            episode_queue: EpisodeQueue::new(playlist, play_now),
            sidebar_tab: None,
            playback_scope: None,
            history_poster: None,
            history_comments: None,
            playback: if play_now {
                PlaybackSession::PendingAutoplay
            } else {
                PlaybackSession::Idle
            },
            watch: watch::PlaybackWatch::default(),
            review: Default::default(),
            protected_review: false,
            save_seq: 0,
            resume_notice: None,
            watched: WatchedPlayback::default(),
            startup_trace: None,
            settings: PlaybackSettings::default(),
            options: PlayerOptions::default(),
            picture: options::Picture::default(),
            current_rate: None,
            repeat_current: None,
            speed_hold: SpeedHold::default(),
            pending_stage_click: None,
            held_key: HeldKey::default(),
            pressed_keys: PressedKeys::default(),
            speed_wheel: chrome::SpeedWheel::default(),
            playback_scroll: PlaybackScroll::default(),
            volume,
            fullscreen: Fullscreen::default(),
            overlay: player::overlay::ControlsOverlay::default(),
            hint: ui::player::Hint::default(),
            layout,
            player_window: PlayerWindow::default(),
            cast: cast::Cast::default(),
            shortcut_hints: Default::default(),
            list_hints: Default::default(),
            control_menu: player::menu::ControlMenu::default(),
            keyboard_picker: None,
            settings_error: None,
            frame: cx.new(|_| VideoFrame::default()),
            slider,
            controls,
            controls_focus,
            progress_meter: cx.new(|_| progress::ProgressMeter::default()),
            subtitle_overlay,
            timeline_preview,
            fullscreen_focus: cx.focus_handle().tab_stop(true),
            player_sidebar: player_sidebar::Sidebar::from_tab(sidebar_tab),
            player_sidebar_focus: cx.focus_handle(),
            player_related_scroll: ScrollHandle::new(),
            player_intro_latch: ScrollLatch::default(),
            control_picker_focus,
            timer,
            seek_input: SeekInput::new(window, cx),
            timeline: Timeline::default(),
            segments: Segments::default(),
            danmaku: DanmakuState::new(Default::default(), cx),
            subtitles: Subtitles::default(),
            interaction: InteractiveState::default(),
            #[cfg(feature = "playback-test")]
            probe: None,
            #[cfg(feature = "memory-soak")]
            on_detail_paint: None,
            seek_revision: 0,
            metadata_request: None,
            prefetched_catalog: None,
            next_episode: None,
            scroll,
            page_scroll_latch: ScrollLatch::new(WheelLatch::KeepOuterUnderPointer),
            scroll_mini_player: scroll_mini_player::ScrollMiniPlayer::default(),
            comments: None,
            narrow_content_tab: NarrowContentTab::default(),
            narrow_tabs_focus: cx.focus_handle(),
            comment_link,
            comment_prefs: CommentPrefs::default(),
            comment_width: cx.global::<CurrentSettings>().0.player_comment_width,
            comment_resize: Default::default(),
            interactions: InteractionPrefs::default(),
            video_prefs: VideoPrefs::default(),
            related_filters: Filters::default(),
            recommendations: ui_core::feed::BrowseIdentity::recommendations(cx),
            metadata_identity: ui_core::feed::BrowseIdentity::playback(cx),
            tools: VideoTools::default(),
            content_height: 720.,
            content_width: f32::from(window.viewport_size().width),
            sidebar_width: None,
            palette: Palette::LIGHT,
            _slider_events: slider_events,
            _shutdown_events: shutdown_events,
            _watched_events: watched_events,
            _sponsor: sponsor,
            _input_events: input_events,
        };
        view.refresh_settings(cx);
        view.refresh_options(cx);
        view.fullscreen.on_start = ui_core::playback::AutoFullscreen::new(view.options.enter_fullscreen);
        view.init_file_information(cx);
        view
    }

    fn fetch_detail(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.fetch_detail_with_hint(None, window, cx);
    }

    fn fetch_detail_with_hint(
        &mut self,
        hint: Option<NonZeroU64>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.playback_kind().is_online() {
            return;
        }
        let Some(link) = self.mode.video_link().cloned() else {
            return;
        };
        self.playback.activate_history();
        self.narrow_content_tab = NarrowContentTab::Comments;
        self.detail = Load::Loading;
        self.prefetched_catalog = None;
        self.reset_session_controls();
        self.tools = VideoTools::default();
        let autoplay = matches!(self.playback, PlaybackSession::PendingAutoplay);
        let trace = autoplay.then(StartupTrace::begin).flatten();
        self.startup_trace = trace;
        if self.playback.wants_load_autoplay() {
            self.prepare_player(window, cx);
        }
        let api = self.api.clone();
        let id = link.id.clone();
        let start = link.start;
        let season_visit = self.mode.season_to_restore();
        let next = self.next_episode.take().filter(|next| next.matches(&link));
        let prepared = ui_core::feed::VideoIntent::detail(&id, window, cx);
        ui_core::feed::VideoIntent::clear(cx);
        let hint = hint
            .filter(|_| {
                autoplay
                    && (start.is_some() || link.part.is_some() || !cx.global::<Incognito>().is_enabled())
            })
            .and_then(|cid| {
                let bvid = self.card.as_ref()?.bvid.clone();
                let cid = if start.is_some() || link.part.is_some() {
                    cid
                } else {
                    ReadyVideo::read_position(&bvid, cx)
                        .ok()?
                        .map_or(cid, |saved| saved.cid)
                };
                Some((bvid, cid))
            });
        let handle = window.window_handle();
        let executor = cx.background_executor().clone();
        let metadata = cx.background_executor().spawn_read(Priority::Playback, async move {
            let account = api.playback_account()?;
            if let Some(season) = season_visit {
                return api
                    .seasons()
                    .playback_season(season.episode, &account)
                    .map(DetailMetadata::Season);
            }
            if let Some(next) = next
                && let Some(startup::PreparedEpisode { detail: Some(detail), catalog }) =
                    next.resolve().await
                && catalog.request.account == account
                && detail.matches_id(&id)
            {
                return Ok(DetailMetadata::Video(Box::new(detail), Some(catalog)));
            }
            let prefetched = hint.map(|(bvid, cid)| {
                PrefetchedCatalog::spawn(
                    CatalogRequest {
                        bvid,
                        cid,
                        episode: None,
                        episode_restriction: None,
                        account: account.clone(),
                        translation: None,
                    },
                    api.clone(),
                    trace,
                    &executor,
                    Priority::Playback,
                )
            });
            let prepared = match prepared {
                Some(task) => task
                    .await
                    .filter(|(reader, detail)| reader == &account && detail.matches_id(&id)),
                None => None,
            };
            let detail = traced(
                trace,
                StartupStage::DetailRequested,
                StartupStage::DetailResolved,
                StartupStage::DetailFailed,
                || {
                    if let Some((_, detail)) = prepared {
                        return Ok(detail);
                    }
                    api.catalog().detail_for_playback(
                        &id,
                        account.cookie.as_ref(),
                        account.authenticated,
                    )
                },
            )?;
            let season = detail
                .redirected_episode
                .map(|episode| api.seasons().playback_season(SeasonLink::Episode(episode), &account))
                .transpose()?;
            Ok(match season {
                Some(season) => DetailMetadata::Season(season),
                None => DetailMetadata::Video(Box::new(detail), prefetched),
            })
        });
        self.metadata_request = Some(cx.spawn(async move |view, cx| {
            let detail = metadata.await;
            let autoplay = view
                .update(cx, |view, cx| {
                    match detail {
                        Ok(DetailMetadata::Season(work)) => {
                            if let Some((mut season, mut link)) = SeasonPlayback::new(work) {
                                if let Some(visit) = view.mode.season_to_restore() {
                                    season.queue.set_order(visit.order);
                                }
                                link.start = start;
                                view.mode = PlaybackMode::Season { link, playback: season };
                                view.prepare_season_episode(cx);
                                view.refresh_season_follow(false, cx);
                            } else {
                                view.detail = Load::Failed(RequestError::Unavailable(
                                    "哔哩哔哩未提供所选分集的播放地址。".into(),
                                ));
                            }
                        }
                        Ok(DetailMetadata::Video(detail, prefetched)) => {
                            let video = ReadyVideo::new(*detail, &link, view.restart_is_private(), cx);
                            if matches!(view.playback, PlaybackSession::PendingAutoplay)
                                && !video.detail.interactive
                                && let Ok(start) = video.start
                            {
                                view.prefetched_catalog = prefetched.filter(|prefetch| {
                                    prefetch.request.bvid == video.detail.bvid
                                        && prefetch.request.cid == start.cid
                                });
                            }
                            view.detail = Load::Ready(video);
                            view.update_lists(cx);
                            view.refresh_video_relation(cx);
                        }
                        Err(error) => view.detail = Load::Failed(error),
                    }
                    let ready = matches!(view.detail, Load::Ready(_));
                    if ready {
                        view.layout.resolve(view.playback_kind());
                    }
                    if !ready || matches!(&view.detail, Load::Ready(video) if video.start.is_err()) {
                        view.end_startup(StartupStage::PlaybackFailed);
                    }
                    cx.notify();
                    ready && view.playback.wants_load_autoplay()
                })
                .unwrap_or(false);
            if autoplay {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        if !view.restart_if_ready(window, cx) && view.playback.take_pending_autoplay() {
                            view.play(window, cx);
                        }
                    });
                });
            }
        }));
        cx.notify();
    }

    fn play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.playback.request_play_from_history() {
            self.activate(window, cx);
            return;
        }
        self.play_from(Start::default(), StartOrigin::New, false, window, cx);
    }

    fn play_from(
        &mut self,
        mut start: Start,
        origin: StartOrigin,
        private: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.playback.is_resolving_or_active() {
            return;
        }
        self.playback_scope = Some(ResumeScope::read(cx));
        if matches!(self.playback, PlaybackSession::Failed { retry: None, .. })
            && self.watch.is_private()
            || matches!(&self.detail, Load::Ready(video)
                if video.saved_revision != AccountChanges::revision(cx, Purpose::History))
        {
            self.refresh_position(cx);
        }
        if let Some(path) = self.mode.file_path() {
            let title = local_title(path);
            let source = Source::File(path.to_owned());
            let retry = match self.playback {
                PlaybackSession::Failed { retry, .. } => retry,
                PlaybackSession::Idle
                | PlaybackSession::PendingAutoplay
                | PlaybackSession::PendingRestart(_)
                | PlaybackSession::HistoryDeferred { .. }
                | PlaybackSession::Resolving { .. }
                | PlaybackSession::Active { .. }
                | PlaybackSession::SuspendedHot { .. } => None,
            };
            let start = retry.unwrap_or(start);
            let item = PlaybackItem::file(path);
            self.watch.begin_session(
                private
                    || cx.global::<Incognito>().is_enabled()
                    || (retry.is_some() && self.watch.is_private()),
            );
            if self.surface == PlaybackSurface::Page {
                window.focus(&self.focus, cx);
            }
            self.watched.select(item);
            self.start_player(source, title, start, None, window, cx);
            return;
        }
        let Load::Ready(video) = &self.detail else {
            return;
        };
        let Ok(selection) = video.start else {
            return;
        };
        let bvid = video.detail.bvid.clone();
        let resume_target = self.resume_target();
        if let Some(link) = self.mode.video_link_mut()
            && (resume_target || link.start == Some(Duration::ZERO))
        {
            link.start = None;
        }
        if video.detail.interactive {
            self.play_interactive(bvid, selection.cid, private, window, cx);
        } else {
            let selection_position = match selection.position {
                StartPosition::Link(position) if resume_target => {
                    app_core::history::resumable_position(position)
                }
                StartPosition::Resume(position) => app_core::history::resumable_position(position),
                position => position.time(),
            };
            let merge_resume =
                start.position.is_none() && !matches!(selection.position, StartPosition::Link(_));
            start.position = start.position.or(selection_position);
            let load = match origin {
                StartOrigin::New => PlaybackLoad::New { start, merge_resume, private },
                StartOrigin::Reload => PlaybackLoad::Reload { start, private },
                StartOrigin::Restore => PlaybackLoad::Restore { start, merge_resume, private },
            };
            self.load_media(bvid, selection.cid, load, window, cx);
        }
    }

    fn play_media(
        &mut self,
        bvid: Bvid,
        cid: NonZeroU64,
        start: Start,
        private: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.load_media(bvid, cid, PlaybackLoad::Reload { start, private }, window, cx);
    }

    fn load_media(
        &mut self,
        bvid: Bvid,
        cid: NonZeroU64,
        load: PlaybackLoad,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let refreshing = matches!(load, PlaybackLoad::Refresh(_));
        if !refreshing {
            self.media.recovery = Default::default();
        }
        let prefetched = self.prefetched_catalog.take().filter(|_| !refreshing);
        let next = self
            .next_episode
            .take()
            .filter(|next| !refreshing && self.mode.video_link().is_some_and(|link| next.matches(link)));
        let Load::Ready(video) = &self.detail else {
            return;
        };
        let title = video.detail.title.clone();
        let aid = video.detail.aid;
        let episode = self.mode.season().and_then(SeasonPlayback::playback_episode);
        let episode_restriction = self.mode.season().and_then(|season| season.episode().restriction);
        let local = if self.playback_kind().is_offline() {
            let Some(entry) = self.cached_entry(cx).cloned() else {
                self.playback =
                    PlaybackSession::failed(RequestError::Unavailable("本集缓存已删除。".into()));
                cx.notify();
                return;
            };
            Some(entry)
        } else {
            None
        };
        let switching = matches!(load, PlaybackLoad::AccountSwitch(_));
        let restoring = matches!(load, PlaybackLoad::Restore { .. });
        let failed_retry = match self.playback {
            PlaybackSession::Failed { retry, .. } => retry,
            PlaybackSession::Idle
            | PlaybackSession::PendingAutoplay
            | PlaybackSession::PendingRestart(_)
            | PlaybackSession::HistoryDeferred { .. }
            | PlaybackSession::Resolving { .. }
            | PlaybackSession::Active { .. }
            | PlaybackSession::SuspendedHot { .. } => None,
        };
        let resolved =
            load.resolve(failed_retry, self.watch.is_private(), cx.global::<Incognito>().is_enabled());
        let (start, retry, merge_resume, allow_resume_notice) =
            (resolved.start, resolved.retry, resolved.merge_resume, resolved.resume_notice);
        let watch_plan = (self.playback_kind().supports_online_history_sync()
            && !video.detail.interactive
            && !resolved.private)
            .then(|| {
                watch::Plan::new(
                    &video.detail,
                    cid,
                    self.mode.season(),
                    self.mode.video_link().is_some_and(|link| link.part.is_some()),
                    merge_resume,
                    cx,
                )
            });
        let resume_online = self.playback_kind().is_online()
            && retry.is_none()
            && !matches!(load, PlaybackLoad::Reload { .. })
            && cx.global::<Incognito>().is_enabled()
            && !video.detail.interactive
            && start.position.is_none();
        let parts = &video.detail.parts;
        let part_candidates = if resume_online
            && episode.is_none()
            && self.mode.video_link().is_some_and(|link| link.part.is_none())
            && parts.len() > 1
        {
            parts.iter().map(|part| (part.cid, part.number)).collect()
        } else {
            Vec::new()
        };
        let lookup_part = !part_candidates.is_empty();
        let watch_revision = watch_plan
            .as_ref()
            .map(watch::Plan::revision)
            .or_else(|| resume_online.then(|| AccountChanges::revision(cx, Purpose::History)));
        let resolve_context = lookup_part || watch_plan.as_ref().is_some_and(watch::Plan::can_merge);
        self.watch.detach_tracking(cx);
        self.cancel_player_input(cx);
        if !restoring {
            self.volume.reset_input();
        }
        if switching {
            self.fullscreen.on_start.cancel();
        }
        self.cancel_segment_preview();
        self.release_segment_effects();
        self.save_watched(true, cx);
        self.watched.break_continuity();
        if switching || retry.is_some() {
            self.hold_frame(window, cx);
        } else {
            self.frame.update(cx, |frame, cx| frame.clear(Some(window), cx));
            self.slider.update(cx, |slider, cx| slider.set_value(0., window, cx));
        }
        self.playback = PlaybackSession::Idle;
        if self.surface == PlaybackSurface::Page
            && !self.player_sidebar_open()
            && !player::input::editing_input(window)
        {
            window.focus(&self.focus, cx);
        }
        let api = self.api.clone();
        let profile = self.media_prefs.stream.clone();
        if retry.is_none() && !restoring {
            self.media.clear_streams();
        }
        self.watch.begin_session(resolved.private);
        if switching || refreshing {
            self.media.cancel_translation();
        }
        let translation = self.media.selected_translation();
        let trace = self.startup_trace.or_else(StartupTrace::begin);
        self.startup_trace = trace;
        self.prepare_player(window, cx);
        let request_bvid = bvid.clone();
        let history_flush = LocalHistory::pending_flush(cx);
        let executor = cx.background_executor().clone();
        let media = cx.background_executor().spawn_read(Priority::Playback, async move {
            match local {
                Some(entry) => {
                    let item = entry.key();
                    api.offline()
                        .media(&entry)
                        .map(|media| {
                            (ResolvedPlayback::Local(Box::new(media)), item.bvid, item.cid, None, None)
                        })
                        .map_err(|error| RequestError::Retryable(format!("无法读取缓存媒体。{error}")))
                }
                None => {
                    let account = api.playback_account()?;
                    let request_for =
                        |account: app_core::accounts::PlaybackAccount, cid| CatalogRequest {
                            bvid: request_bvid.clone(),
                            cid,
                            episode,
                            episode_restriction,
                            translation: translation
                                .as_ref()
                                .filter(|(uid, _)| *uid == account.uid)
                                .map(|(_, language)| language.clone()),
                            account,
                        };
                    let prefetched = match next {
                        Some(next) => next.resolve().await.map(|prepared| prepared.catalog),
                        None => prefetched,
                    };
                    let prefetched = prefetched.or_else(|| {
                        resolve_context.then(|| {
                            PrefetchedCatalog::spawn(
                                request_for(account.clone(), cid),
                                api.clone(),
                                trace,
                                &executor,
                                Priority::Playback,
                            )
                        })
                    });
                    let watch = match watch_plan {
                        Some(plan) => {
                            history_flush.await;
                            plan.resolve(&api, &executor).await
                        }
                        None => None,
                    };
                    let history = resume_online
                        .then(|| api.playback_account_for(Purpose::History).ok())
                        .flatten()
                        .filter(|account| account.authenticated);
                    let last_part = if lookup_part {
                        history
                            .as_ref()
                            .and_then(|account| account.cookie.as_ref())
                            .and_then(|cookie| {
                                api.subtitles()
                                    .last_watched_part(&request_bvid, cid, cookie)
                                    .ok()
                                    .flatten()
                            })
                            .and_then(|last_cid| {
                                part_candidates.into_iter().find(|&(part_cid, _)| part_cid == last_cid)
                            })
                    } else {
                        None
                    };
                    if let Some(trace) = trace {
                        trace.mark(StartupStage::ResumeResolved);
                    }
                    let selected = watch.as_ref().and_then(|watch| watch.resume).map_or_else(
                        || last_part.map_or(cid, |(cid, _)| cid),
                        |selection| selection.cid,
                    );
                    let account = if resolve_context {
                        api.playback_account()?
                    } else {
                        account
                    };
                    let request = request_for(account, selected);
                    let mut catalog = resolve_catalog(prefetched, &request, trace, || {
                        fetch_catalog(&request, &api, trace)
                    })
                    .await?;
                    if resume_online
                        && !history.is_some_and(|account| account.uid == catalog.account_uid)
                    {
                        catalog.resume_position = None;
                    }
                    Ok((
                        ResolvedPlayback::Online(Box::new(catalog), profile),
                        request.bvid,
                        request.cid,
                        last_part,
                        watch,
                    ))
                }
            }
        });
        if !refreshing && !resume_online && !resolve_context {
            self.prefetch_danmaku_target(start.position.unwrap_or_default(), cx);
        }
        if !refreshing && !resolve_context && self.playback_kind() != PlaybackKind::OfflineAudio {
            self.load_playback_context(&bvid, aid, cid, episode.is_some(), cx);
        }
        let mut owner = PlaybackWindow::new(window, cx);
        let task = cx.spawn_in(window, async move |view, cx| {
            let media = if refreshing {
                media
                    .within(cx.background_executor(), media_core::playback::stream::VOD_TIMEOUT)
                    .await
                    .unwrap_or(Err(RequestError::Network(NetworkFailure::Timeout)))
            } else {
                media.await
            };
            if let Some(trace) = trace {
                trace.mark(StartupStage::MediaReceived);
            }
            owner.reattach(cx).await;
            let _ = update_in_owner_window(&view, cx, |view, window, cx| {
                match media {
                    Ok((media, bvid, cid, last_part, mut watch)) => {
                        let account_changed = watch_revision.is_some_and(|revision| {
                            revision != AccountChanges::revision(cx, Purpose::History)
                        });
                        if account_changed
                            || watch
                                .as_ref()
                                .is_some_and(|decision| !decision.tracking.load_is_current(cx))
                        {
                            if merge_resume || resume_online {
                                let private = view.watch.is_private();
                                view.playback = PlaybackSession::Idle;
                                view.refresh_position(cx);
                                view.play_from(
                                    Start { position: None, ..start },
                                    if restoring {
                                        StartOrigin::Restore
                                    } else {
                                        StartOrigin::New
                                    },
                                    private,
                                    window,
                                    cx,
                                );
                                return;
                            }
                            watch = None;
                        }
                        if view.watch.is_private() || cx.global::<Incognito>().is_enabled() {
                            watch = None;
                        }
                        let mut start = start;
                        let watch_resume = watch.as_ref().and_then(|decision| decision.resume);
                        if let Some(selection) = watch_resume {
                            start.position = selection.position.time();
                        }
                        if let ResolvedPlayback::Online(catalog, _) = &media {
                            if episode.is_some() {
                                view.set_pgc_segments(catalog.pgc_segments.clone());
                            }
                            if resume_online {
                                start.position = catalog
                                    .resume_position
                                    .and_then(app_core::history::resumable_position);
                            }
                            start.position = catalog.access.start_position(start.position);
                        }
                        let selected_part = watch_resume
                            .map(|selection| (selection.cid, selection.part))
                            .or(last_part);
                        if let Some((cid, part)) = selected_part
                            && let Load::Ready(video) = &mut view.detail
                        {
                            video.start = Ok(PlaybackStart {
                                cid,
                                part,
                                position: start
                                    .position
                                    .and_then(app_core::history::resumable_position)
                                    .map_or(StartPosition::Beginning, StartPosition::Resume),
                            });
                            if episode.is_none() {
                                view.update_lists(cx);
                            }
                        }
                        if resolve_context {
                            view.load_playback_context(&bvid, aid, cid, episode.is_some(), cx);
                        }
                        let source = view.media.resolve(
                            media,
                            &cx.global::<CurrentSettings>().0.media,
                            &view.api,
                        );
                        if watch.as_ref().is_some_and(|decision| decision.conflict) {
                            window.push_notification(
                                "本机和 B 站的观看进度都有更新，本次从本机进度继续。",
                                cx,
                            );
                        }
                        let notice = (allow_resume_notice
                            && view.playback_kind().is_online()
                            && (view.resume_target()
                                || view.mode.video_link().is_some_and(|link| link.start.is_none())))
                        .then(|| start.position.and_then(app_core::history::resumable_position))
                        .flatten()
                        .map(StartNotice::Resume);
                        view.watch.attach(watch.map(|decision| decision.tracking), cx);
                        view.watched
                            .select(PlaybackItem::Versioned(WatchedMedia::Part { bvid, cid }));
                        view.start_player(source, title, start, notice, window, cx);
                    }
                    Err(mut error) => {
                        view.end_startup(StartupStage::PlaybackFailed);
                        view.clear_timeline(cx);
                        if switching {
                            view.media.clear_streams();
                        }
                        if refreshing
                            && let RequestError::Retryable(message)
                            | RequestError::InvalidResponse(message) = &mut error
                        {
                            *message = "无法获取播放地址，请稍后刷新。".into();
                        }
                        view.playback =
                            PlaybackSession::load_failed(error, retry, start, view.watch.is_private());
                    }
                };
                cx.notify();
            });
        });
        self.playback = PlaybackSession::Resolving { start, _task: task };
        cx.notify();
    }

    fn load_playback_context(
        &mut self,
        bvid: &Bvid,
        aid: Option<NonZeroU64>,
        cid: NonZeroU64,
        episodic: bool,
        cx: &mut Context<Self>,
    ) {
        self.load_subtitle_tracks(bvid, aid, cid, cx);
        if self.playback_kind().is_offline() {
            self.load_cached_timeline(cx);
        } else if self.playback_kind().supports_online_timeline() {
            self.select_segment_video(bvid.clone(), cid, episodic, cx);
            self.load_timeline(bvid.clone(), cid, aid, cx);
        }
    }

    fn system_media_metadata(&self, title: String) -> media_session::Metadata {
        if let Some(season) = self.mode.season() {
            let episode = season.episode();
            return media_session::Metadata {
                title: format!("{} · {}", season.work.title, episode.title).into(),
                artist: None,
                cover_url: episode
                    .cover
                    .as_deref()
                    .or(season.work.cover.as_deref())
                    .map(Into::into),
            };
        }
        let detail = match &self.detail {
            Load::Ready(video) if !self.playback_kind().is_local_file() => Some(&video.detail),
            _ => None,
        };
        media_session::Metadata {
            title: title.into(),
            artist: detail.map(|detail| detail.owner.as_str().into()),
            cover_url: detail.and_then(|detail| detail.cover.as_deref()).map(Into::into),
        }
    }

    fn player_options(
        &self,
        start: Start,
        window: &Window,
        cx: &Context<Self>,
    ) -> media_output::Options {
        let mut output = self.media_prefs.output(false, self.super_resolution(cx));
        output.volume = self.player_volume();
        let mode = media_core::playback::Mode::vod(self.media.audio_only);
        let mode_switch = self
            .playback
            .active()
            .is_some_and(|active| active.media_track.mode() != mode);
        media_output::Options {
            start,
            mode,
            video: self.video_options(),
            output,
            target: window.video_target(),
            window_id: window.window_handle().window_id().as_u64(),
            mode_switch,
            startup_trace: self.startup_trace,
        }
    }

    fn prepare_player(&self, window: &Window, cx: &Context<Self>) {
        if self.playback_kind().is_online() && !self.media.audio_only {
            let options = self.player_options(Start::default(), window, cx);
            if let Err(error) =
                playback_backend(cx).prepare_video(options, self.api.catalog().user_agent())
            {
                eprintln!("无法预先初始化视频播放器（{error}）");
            }
        }
    }

    fn hold_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.media.audio_only {
            self.frame.update(cx, |frame, cx| frame.clear(Some(window), cx));
        } else if let Some(active) = self.playback.active() {
            if self.cover_fade.take().is_some() {
                self.opening_cover = None;
            }
            self.frame
                .update(cx, |frame, cx| frame.hold(active.status.display_size, cx));
        }
    }

    fn start_player(
        &mut self,
        source: Source,
        title: String,
        start: media_core::playback::Start,
        start_notice: Option<StartNotice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_player_input(cx);
        if self.media.audio_only {
            self.danmaku.release_overlay(cx);
        } else if self.playback_kind().supports_danmaku_controls() {
            self.start_danmaku(start.position.unwrap_or_default(), cx);
        }
        self.startup_trace = self.startup_trace.or_else(StartupTrace::begin);
        let options = self.player_options(start, window, cx);
        let mode = options.mode;
        let previous_checkpoint = self.playback.active().and_then(|active| active.checkpoint.latest);
        self.cancel_segment_preview();
        self.release_segment_effects();
        self.watched.start(start);
        self.hold_frame(window, cx);
        if !options.mode_switch {
            self.playback = PlaybackSession::Idle;
        }
        let online = matches!(source, Source::Online(_));
        self.playback = match playback_backend(cx).start(
            source,
            title.clone(),
            options,
            application(cx).catalog().user_agent(),
        ) {
            Ok((player, mut updates)) => {
                if online && let Some(deadline) = self.media.recovery.deadline() {
                    updates.limit_recovery(deadline);
                }
                if !self.media.audio_only {
                    if !self.player_window.in_pip() {
                        VideoFrame::bind_display(&self.frame, player.as_ref(), window, cx);
                    }
                    #[cfg(feature = "playback-test")]
                    if let Some(sample) = &mut self.probe {
                        sample.player_started = true;
                        player.output_gate().set_video_visible(true);
                    }
                    self.subtitles.restore(player.as_ref());
                }
                let mut checkpoint = Checkpoint::new();
                checkpoint.latest = previous_checkpoint;
                let media_track = media_session::Track::new(
                    self.system_media_metadata(title),
                    self.surface == PlaybackSurface::Page,
                    mode,
                    player.as_ref(),
                    window,
                    cx,
                    Self::media_command,
                )
                .with_online_playback(online, cx);
                let mut owner = PlaybackWindow::new(window, cx);
                let track_id = media_track.id();
                PlaybackSession::Active {
                    active: Box::new(ActivePlayback {
                        player,
                        media_track: Box::new(media_track),
                        status: Box::default(),
                        progress: Progress::Following,
                        checkpoint,
                        initial: start,
                        start_notice,
                        _updates: cx.spawn_in(window, async move |view, cx| {
                            while let Some(update) = updates.next().await {
                                let received = if owner.is_detached()
                                    && view
                                        .read_with(cx, |view, _| !view.needs_playback_window(&update))
                                        .unwrap_or(false)
                                {
                                    view.update(cx, |view, cx| view.receive(update, None, cx))
                                } else {
                                    owner.reattach(cx).await;
                                    update_in_owner_window(&view, cx, |view, window, cx| {
                                        view.receive(update, Some(window), cx);
                                    })
                                };
                                if received.is_err() {
                                    return;
                                }
                            }
                            let _ = view.update(cx, |view, _| match &mut view.playback {
                                PlaybackSession::Active { active, .. }
                                | PlaybackSession::SuspendedHot { active, .. }
                                    if active.media_track.id() == track_id =>
                                {
                                    active.media_track.release_resources();
                                }
                                PlaybackSession::Active { .. }
                                | PlaybackSession::SuspendedHot { .. }
                                | PlaybackSession::Idle
                                | PlaybackSession::PendingAutoplay
                                | PlaybackSession::PendingRestart(_)
                                | PlaybackSession::HistoryDeferred { .. }
                                | PlaybackSession::Resolving { .. }
                                | PlaybackSession::Failed { .. } => {}
                            });
                        }),
                    }),
                    visibility: ActiveVisibility::Normal,
                }
            }
            Err(error) => {
                self.end_startup(StartupStage::PlaybackFailed);
                self.clear_timeline(cx);
                PlaybackSession::Failed {
                    error: RequestError::Retryable(format!("无法启动播放器（{error}）。")),
                    retry: Some(start),
                }
            }
        };
        cx.notify();
    }

    fn end_startup(&mut self, stage: StartupStage) -> Option<StartupTrace> {
        let trace = self.startup_trace.take()?;
        trace.mark(stage);
        Some(trace)
    }

    #[cfg(any(feature = "memory-soak", feature = "playback-test"))]
    pub fn sample_status(&self) -> Option<&media_core::playback::Status> {
        self.playback.active().map(|active| active.status.as_ref())
    }

    #[cfg(feature = "memory-soak")]
    pub fn force_video_visible(
        &mut self,
        visible: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.frame.update(cx, |frame, cx| {
            frame.force_video_visible(visible, window, cx);
        });
    }

    #[cfg(feature = "memory-soak")]
    pub fn received_frame_count(&self, cx: &App) -> u64 {
        self.frame.read(cx).received_frame_count()
    }

    #[cfg(feature = "memory-soak")]
    pub fn probe_show_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_controls(window, cx);
    }

    #[cfg(feature = "memory-soak")]
    pub fn probe_subtitle_cue(
        &mut self,
        text: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let revision = self.subtitles.enable_probe_track();
        let Some(mut status) = self.playback.active().map(|active| (*active.status).clone()) else {
            return;
        };
        status.subtitle_revision = revision;
        status.subtitle_text = text.map(str::to_owned);
        self.receive(Update { status: Some(status), frame: None }, Some(window), cx);
    }

    #[cfg(feature = "memory-soak")]
    pub fn probe_scrub_drag(&mut self, fraction: f32, window: &mut Window, cx: &mut Context<Self>) {
        let fraction = fraction.clamp(0., 1.);
        self.slider.update(cx, |slider, cx| {
            slider.set_value(fraction, window, cx);
            cx.emit(SliderEvent::Change(SliderValue::Single(fraction)));
        });
    }

    #[cfg(feature = "memory-soak")]
    pub fn probe_scrub_release(&mut self, fraction: f32, window: &mut Window, cx: &mut Context<Self>) {
        let fraction = fraction.clamp(0., 1.);
        self.slider.update(cx, |slider, cx| {
            slider.set_value(fraction, window, cx);
            cx.emit(SliderEvent::Release(SliderValue::Single(fraction)));
        });
    }

    pub fn focus_player(&self, window: &Window, cx: &mut Context<Self>) {
        if let Some(active) = self.playback.active() {
            active.media_track.focus(window, cx);
        }
    }

    #[cfg(target_os = "linux")]
    pub fn set_video_window(&self, window: Option<&Window>, cx: &App) {
        if let Some(active) = self.playback.active()
            && !self.media.audio_only
            && !self.player_window.in_pip()
        {
            VideoFrame::set_window(&self.frame, active.player.as_ref(), window, cx);
        }
    }

    pub fn keyboard_focus(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn can_focus_player(&self) -> bool {
        !self.player_window.in_pip()
    }

    pub fn is_theater(&self, window: &Window) -> bool {
        self.layout.is_theater() && self.theater_available(window)
    }

    fn theater_available(&self, window: &Window) -> bool {
        self.surface == PlaybackSurface::Page
            && !self.is_player_fullscreen(window)
            && !self.media.audio_only
            && !self.player_window.in_pip()
            && (self.playback_kind().is_local_file()
                || self.layout.is_theater()
                || matches!(&self.detail, Load::Ready(video) if video.start.is_ok()))
    }

    fn toggle_theater(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_control_panel();
        if self.tools.panel_open() {
            self.dismiss_video_panel(window, cx);
        }
        self.layout.toggle();
        if self.layout.is_theater() {
            self.player_sidebar.request_theater_restore();
        }
        self.overlay.suspend(cx);
        self.show_controls(window, cx);
        player::overlay::restore_after_shortcut(window, cx);
        self.scroll.set_offset(Default::default());
        if !window.last_input_was_keyboard() {
            window.focus(&self.focus, cx);
        }
        self.sync_menu_controls(window, cx);
        cx.notify();
    }

    pub fn set_layout(
        &mut self,
        width: f32,
        height: f32,
        title_placement: PlaybackTitlePlacement,
        palette: Palette,
        settings: &Settings,
        cx: &mut Context<Self>,
    ) {
        if self.content_width != width
            || self.content_height != height
            || self.title_placement != title_placement
            || self.palette != palette
            || self.comment_width != settings.player_comment_width
            || self.comment_prefs != settings.comments
            || self.interactions != settings.interactions
            || self.video_prefs != settings.video
        {
            self.content_width = width;
            self.content_height = height;
            self.title_placement = title_placement;
            self.palette = palette;
            self.comment_prefs = settings.comments.clone();
            self.comment_width = settings.player_comment_width;
            self.interactions = settings.interactions;
            self.video_prefs = settings.video.clone();
            cx.notify();
        }
    }

    pub fn set_related_filters(&mut self, filters: &Filters) {
        let changed = !self.related_filters.related_eq(filters);
        self.related_filters = filters.clone();
        if changed {
            self.episode_queue.cancel_related();
            self.reset_related_videos();
        }
    }

    pub fn has_external_presentation(&self) -> bool {
        self.player_window.in_pip()
            || self.media.audio_only
                && matches!(
                    self.playback,
                    PlaybackSession::PendingAutoplay
                        | PlaybackSession::Resolving { .. }
                        | PlaybackSession::Active { .. }
                )
    }

    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.surface = PlaybackSurface::Page;
        if self.layout.is_theater() {
            self.player_sidebar.request_theater_restore();
        }
        if let Some(active) = self.playback.active() {
            active.media_track.set_on_playback_page(true);
        }
        if self.playback.is_history_deferred()
            && self.mode.cached().is_some()
            && ui_downloads::global(cx).read(cx).opening()
        {
            self.playback.set_waiting_for_queue(true);
            return;
        }
        let history = self.playback.activate_history();
        self.refresh_settings(cx);
        self.refresh_options(cx);
        self.refresh_video_relation(cx);
        self.refresh_season_follow(false, cx);
        self.refresh_episode_history(cx);
        self.request_episode_history(cx);
        if let Some(comments) = &self.comments {
            comments.update(cx, |comments, cx| comments.activate(cx));
        }
        if self.playback_kind().is_offline() && self.playback.is_inactive_unstarted() {
            self.load_cached(cx);
        } else if history && self.playback_kind().is_online() && matches!(self.detail, Load::Loading) {
            self.fetch_detail(window, cx);
        } else if !history && self.playback.is_inactive_unstarted() {
            self.refresh_position(cx);
        }
        if !self.danmaku_composer_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        if !self.restart_if_ready(window, cx)
            && history
            && (self.playback_kind().is_local_file() || matches!(self.detail, Load::Ready(_)))
            && self.playback.take_pending_autoplay()
        {
            self.play(window, cx);
        }
        self.sync_playback_resources(window, cx);
        self.sync_menu_controls(window, cx);
        if window.is_window_active() {
            self.focus_player(window, cx);
        }
        cx.notify();
    }

    pub fn deactivate(
        &mut self,
        departure: Departure,
        can_suspend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Deactivation {
        self.playback.set_waiting_for_queue(false);
        self.comment_resize.cancel();
        let embeddable = match &self.playback {
            PlaybackSession::Resolving { .. } => true,
            PlaybackSession::Active { active, .. } => {
                !matches!(active.status.phase, Phase::Ended | Phase::Failed(_))
            }
            PlaybackSession::Idle
            | PlaybackSession::PendingAutoplay
            | PlaybackSession::PendingRestart(_)
            | PlaybackSession::HistoryDeferred { .. }
            | PlaybackSession::SuspendedHot { .. }
            | PlaybackSession::Failed { .. } => false,
        };
        let presentation = departure
            .presentation(self.has_external_presentation(), embeddable && !self.previewing_segment());
        self.save_watched(true, cx);
        self.surface = PlaybackSurface::on_departure(presentation);
        if let Some(active) = self.playback.active() {
            active.media_track.set_on_playback_page(false);
        }
        self.overlay.reset(cx);
        self.close_control_panel();
        self.sync_online_viewers(false, cx);
        if let Some(presentation) = presentation {
            self.cancel_player_input(cx);
            self.fullscreen = Fullscreen::default();
            self.player_sidebar.close();
            self.hint.clear();
            self.sync_playback_resources(window, cx);
            self.sync_menu_controls(window, cx);
            if presentation == Presentation::Embedded {
                self.end_cast(cx);
            }
            return Deactivation::Continued(presentation);
        }
        self.next_episode = None;
        let restart = self.restart_playback(cx);
        if can_suspend
            && let Some(restart) = restart
            && self.suspend_for_history(restart, window, cx)
        {
            return Deactivation::Suspended;
        }
        if let Some(restart) = restart {
            self.stop_with_pending_restart(restart, Some(window), cx);
        } else {
            self.stop(Some(window), cx);
        }
        Deactivation::Stopped
    }

    fn detach_player_surface(&mut self, window: Option<&Window>, cx: &mut Context<Self>) {
        self.end_cast(cx);
        self.stop_player_window(window, cx);
        self.download_panel = None;
        self.cancel_player_input(cx);
        self.volume.reset_input();
        self.fullscreen = Fullscreen::default();
        self.player_sidebar.close();
        self.overlay.reset(cx);
        self.hint.clear();
        self.close_control_panel();
    }

    pub fn stop_background(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.surface = PlaybackSurface::Hidden;
        self.stop(window, cx);
    }

    pub fn stop(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.save_watched(true, cx);
        self.watched = WatchedPlayback::default();
        self.stop_player(PlaybackSession::Idle, window, cx);
    }

    fn stop_for_restart(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.save_watched(true, cx);
        self.watched.break_continuity();
        self.stop_player(PlaybackSession::Idle, window, cx);
    }

    fn stop_with_pending_restart(
        &mut self,
        restart: RestartPlayback,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.save_watched(true, cx);
        self.watched.break_continuity();
        self.stop_player(PlaybackSession::PendingRestart(restart), window, cx);
    }

    fn stop_player(
        &mut self,
        next: PlaybackSession,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.resume_notice = None;
        self.detach_player_surface(window.as_deref(), cx);
        self.cover_fade = None;
        self.opening_cover = None;
        self.clear_history_poster(window.as_deref_mut(), cx);
        self.episode_queue.cancel_related();
        self.next_episode = None;
        self.interaction = InteractiveState::default();
        self.clear_timeline(cx);
        self.clear_segments();
        self.danmaku.reset(cx);
        self.subtitles = Subtitles::default();
        self.clear_subtitle_overlay(cx);
        let position = match std::mem::replace(&mut self.playback, next) {
            PlaybackSession::Active { active, .. } | PlaybackSession::SuspendedHot { active, .. } => {
                active.checkpoint.latest
            }
            PlaybackSession::Idle
            | PlaybackSession::PendingAutoplay
            | PlaybackSession::PendingRestart(_)
            | PlaybackSession::HistoryDeferred { .. }
            | PlaybackSession::Resolving { .. }
            | PlaybackSession::Failed { .. } => None,
        };
        self.prefetched_catalog = None;
        self.end_startup(StartupStage::PlaybackCancelled);
        self.media.clear_streams();
        self.media.reset_picture();
        self.frame.update(cx, |frame, cx| {
            frame.end_first_paint(StartupStage::PlaybackCancelled);
            frame.clear(window, cx);
        });
        if let Some(position) = position {
            self.save_position(position, cx);
        }
        self.review = Default::default();
        self.protected_review = false;
        if self.watch.take_and_flush(cx)
            || matches!(&self.detail, Load::Ready(video)
            if video.saved_revision != AccountChanges::revision(cx, Purpose::History))
        {
            self.refresh_position(cx);
        } else if let Load::Ready(video) = &mut self.detail
            && let Some(link) = self.mode.video_link()
        {
            video.select_start(link);
        }
        cx.notify();
    }

    fn refresh_position(&mut self, cx: &mut Context<Self>) {
        if self.restart_is_private() {
            return;
        }
        let cached_position = self.playback_kind().is_offline().then(|| self.read_cached_position(cx));
        if let Load::Ready(video) = &mut self.detail
            && let Some(link) = self.mode.video_link()
        {
            video.saved =
                cached_position.map_or_else(|| ReadyVideo::video_position(&video.detail, link, cx), Ok);
            video.saved_revision = AccountChanges::revision(cx, Purpose::History);
            video.select_start(link);
            if self.playback_kind() == PlaybackKind::Vod {
                self.update_lists(cx);
            }
        }
    }

    pub fn incognito_changed(&mut self, cx: &mut Context<Self>) {
        let enabled = cx.global::<Incognito>().is_enabled();
        match self.playback {
            PlaybackSession::Idle
            | PlaybackSession::PendingAutoplay
            | PlaybackSession::PendingRestart(_)
            | PlaybackSession::HistoryDeferred { .. }
            | PlaybackSession::Failed { retry: None, .. } => self.refresh_position(cx),
            PlaybackSession::Resolving { .. }
            | PlaybackSession::Active { .. }
            | PlaybackSession::SuspendedHot { .. }
            | PlaybackSession::Failed { retry: Some(_), .. } => {
                if enabled {
                    self.watch.mark_private();
                }
            }
        }
        cx.notify();
    }

    fn save_position(&mut self, progress: WatchProgress, cx: &mut Context<Self>) {
        if self.media.access().is_limited()
            || self.watch.is_private()
            || cx.global::<Incognito>().is_enabled()
        {
            return;
        }
        if self.playback_kind().is_offline() {
            if let Some(error) = self.save_cached_position(position_of(progress), cx) {
                eprintln!("{error}");
            }
            return;
        }
        let Load::Ready(video) = &mut self.detail else {
            return;
        };
        if video.detail.interactive {
            return;
        }
        let metadata = match &video.start {
            Ok(start)
                if video.metadata_saved != Some(start.part)
                    && !matches!(progress, WatchProgress::At(position) if position.is_zero()) =>
            {
                let season = self.mode.season().and_then(|season| {
                    (season.episode().cid == Some(start.cid))
                        .then(|| season.work.entry(season.episode().id))
                        .flatten()
                        .map(|entry| (start.cid, entry))
                });
                Some((Arc::clone(&video.detail), start.part, season))
            }
            _ => None,
        };
        let (record, error_prefix, updates_saved) = if self.protected_review {
            let Ok(start) = video.start else {
                return;
            };
            if video.saved_revision != AccountChanges::revision(cx, Purpose::History) {
                return;
            }
            let identity = LocalHistory::playback_identity(&self.api);
            let review = app_core::history::LocalWatch {
                part: start.part,
                point: app_core::history::WatchPoint { cid: start.cid, progress },
            };
            (
                Some(app_core::history::PlaybackRecord::Review { identity, watch: review }),
                "无法保存回看进度。",
                false,
            )
        } else if let Some(watch) = self.watch.tracking_mut() {
            let (record, resume_point) = watch.prepare_save(progress);
            video.saved = Ok(resume_point);
            (record, "无法保存本地播放进度。", true)
        } else {
            (video.prepare_save(progress), "无法保存本地播放进度。", true)
        };
        if let Some((_, part, _)) = &metadata {
            video.metadata_saved = Some(*part);
        }
        let has_rows = self.mode.season().is_some() || self.episode_queue.has_history_rows();
        let need_refresh =
            has_rows && (progress == WatchProgress::Completed || !self.playback.is_active());
        let need_notify = has_rows && !need_refresh;
        if metadata.is_none() && record.is_none() {
            if need_refresh {
                self.refresh_episode_history(cx);
            } else if need_notify {
                cx.notify();
            }
            return;
        }
        let bvid = video.detail.bvid.clone();
        let bvid_for_check = bvid.clone();
        let metadata_part = metadata.as_ref().map(|(_, part, _)| *part);
        self.save_seq = self.save_seq.wrapping_add(1);
        let seq = self.save_seq;
        let done = cx.global::<LocalHistory>().enqueue_write(move |store| match record {
            Some(record) => {
                let meta = metadata.as_ref().map(|(detail, part, _)| (detail.as_ref(), *part));
                let season = metadata.as_ref().and_then(|(_, _, season)| *season);
                store
                    .save_progress(&bvid, meta, season, record)
                    .map_err(|error| error.to_string())
            }
            None => {
                if let Some((detail, part, season)) = metadata {
                    store
                        .save_metadata(detail.as_ref(), part)
                        .map_err(|error| error.to_string())?;
                    if let Some((cid, entry)) = season
                        && let Err(error) = store.save_season_entry(&bvid, cid, entry)
                    {
                        eprintln!("保存季度观看信息失败。{error}");
                    }
                }
                Ok(())
            }
        });
        if need_notify {
            cx.notify();
        }
        cx.spawn(async move |view, cx| {
            let Ok(result) = done.recv().await else {
                return;
            };
            match result {
                Ok(()) => {
                    if need_refresh {
                        let _ = view.update(cx, |view, cx| view.refresh_episode_history(cx));
                    }
                }
                Err(error) => {
                    let message = format!("{error_prefix}{error}");
                    eprintln!("{message}");
                    let _ = view.update(cx, |view, cx| {
                        if let Load::Ready(video) = &mut view.detail
                            && video.detail.bvid == bvid_for_check
                        {
                            if let Some(part) = metadata_part
                                && video.metadata_saved == Some(part)
                            {
                                video.metadata_saved = None;
                            }
                            if updates_saved && view.save_seq == seq {
                                if let Some(watch) = view.watch.tracking_mut() {
                                    watch.rollback_saved(progress);
                                }
                                video.saved = Err(message);
                                cx.notify();
                            }
                        }
                    });
                }
            }
        })
        .detach();
    }

    fn needs_playback_window(&self, update: &Update) -> bool {
        self.interaction.active_cid().is_some()
            || update.status.as_ref().is_some_and(|status| match status.phase {
                Phase::Failed(_) => status.exhausted_routes.is_some(),
                Phase::Ended => !self.repeating(),
                _ => false,
            })
    }

    fn receive(&mut self, update: Update, mut window: Option<&mut Window>, cx: &mut Context<Self>) {
        if let PlaybackSession::SuspendedHot { restart, .. } = &self.playback {
            if update
                .status
                .as_ref()
                .is_some_and(|status| matches!(status.phase, Phase::Ended | Phase::Failed(_)))
            {
                let restart = *restart;
                SuspendedPlayback::forget(cx.entity_id(), cx);
                self.stop_with_pending_restart(restart, window, cx);
            }
            return;
        }
        let previewing = self.previewing_segment();
        let access = self.media.access();
        let limited = access.is_limited();
        let failed = update.status.as_ref().filter(|s| matches!(s.phase, Phase::Failed(_)));
        let mut retry = failed.and_then(|_| self.selection_start());
        if let (Some(routes), Some(start), Some(window)) =
            (failed.and_then(|s| s.exhausted_routes), &mut retry, window.as_deref_mut())
        {
            start.paused = routes.paused || self.playback.is_paused_while_hidden();
            if self.recover_routes(routes.track, *start, window, cx) {
                return;
            }
        }
        if !self.playback.is_active() {
            return;
        }
        #[cfg(feature = "playback-test")]
        if let Some(sample) = &mut self.probe {
            sample.record(&update);
        }
        let mut first_frame = false;
        if let Some(frame) = update.frame.filter(|_| !self.media.audio_only)
            && let Some(window) = window.as_deref_mut()
        {
            first_frame = self.frame.read(cx).current.is_none();
            if first_frame {
                self.clear_history_poster(Some(window), cx);
                if self.opening_cover.is_some() && !cx.reduce_motion() && !self.media.audio_only {
                    self.cover_fade = Some(cx.spawn(async move |view, cx| {
                        cx.background_executor().timer(COVER_FADE).await;
                        let _ = view.update(cx, |view, cx| {
                            view.opening_cover = None;
                            view.cover_fade = None;
                            cx.notify();
                        });
                    }));
                } else {
                    self.opening_cover = None;
                }
            }
            let trace = self.end_startup(StartupStage::FirstFrameReceived);
            let owner = cx.entity_id();
            self.frame.update(cx, |surface, cx| {
                surface.replace(Some(frame), window, cx);
                if first_frame || trace.is_some() {
                    surface.track_first_paint(trace, owner);
                }
            });
            if first_frame {
                if let Some(source) = ui_core::format::PartialSource::from_access(access)
                    && !source.is_supporter_preview()
                {
                    self.player_hint(source.notice(), window, cx);
                }
                self.load_timeline_after_draw(window, cx);
            }
            if first_frame && update.status.is_none() {
                self.sync_menu_controls(window, cx);
                cx.notify();
            }
        }
        let Some(current) = update.status else {
            return;
        };
        self.bind_watched(cx);
        let interaction_before = self.interaction.presentation(self.playback_position());
        let manual_segment_before = self.manual_segment();
        let reviewing = self.reviewing();
        let seek_before = self.seek_revision;
        let danmaku_enabled = self.danmaku_enabled();
        let Some(active) = self.playback.active_mut() else {
            return;
        };
        let status = &mut active.status;
        let progress = &mut active.progress;
        let checkpoint = &mut active.checkpoint;
        let awaiting_seek = matches!(*progress, Progress::Seeking { revision, .. }
                if current.seek_revision < revision);
        let confirmed = current.confirmed_position.is_some() && !awaiting_seek;
        self.media.recovery.observe(&current, Instant::now());
        if confirmed
            && current.phase == Phase::Playing
            && let Some(info) = &current.info
        {
            self.api.remember_vod_routes(info);
            trace_playback(info, danmaku_enabled);
        }
        self.watched.observe(
            &current,
            awaiting_seek
                || previewing
                || matches!(access, app_core::streams::PlaybackAccess::Partial { .. }),
        );
        let eligible = confirmed && !previewing && !limited;
        self.review.observe(
            Instant::now(),
            &current.phase,
            current.confirmed_position.filter(|_| eligible),
            current.seek_revision,
            current.speed,
        );
        self.protected_review = reviewing && !self.review.committed();
        self.watch.observe(&current, eligible && !self.protected_review, cx);
        let finished = confirmed
            && current.phase == Phase::Ended
            && (status.phase != Phase::Ended || status.confirmed_position.is_none());
        let started = self.fullscreen.on_start.take_on_start(&current.phase);
        let phase = current.phase.clone();
        let phase_changed = status.phase != phase;
        let show_resume = eligible
            && matches!(phase, Phase::Paused | Phase::Playing)
            && (status.confirmed_position.is_none() || status.phase == Phase::Loading);
        let transport_changed = status_presentation_changed(status, &current)
            || self.media.audio_only
                && (status.position as u64 != current.position as u64
                    || audio::buffered_until(status) != audio::buffered_until(&current));
        let pip_progress_changed = self.player_window.in_pip()
            && (status.position != current.position || status.duration != current.duration);
        let stats_changed = self.control_menu.active() == Some(chrome::ControlPanel::Info)
            && (status.stats != current.stats || status.interpolation != current.interpolation);
        let interaction_status =
            (confirmed && self.interaction.active_cid().is_some()).then(|| current.clone());
        let position = if let Phase::Failed(message) = current.phase {
            let position = checkpoint.latest;
            self.frame.update(cx, |surface, cx| {
                surface.end_first_paint(StartupStage::PlaybackFailed);
                surface.hold(status.display_size, cx);
            });
            self.playback = PlaybackSession::Failed { error: RequestError::Retryable(message), retry };
            self.clear_timeline(cx);
            if let Some(position) = position
                && let Load::Ready(video) = &mut self.detail
                && let Ok(start) = &mut video.start
            {
                let position = position_of(position);
                start.position = match app_core::history::resumable_position(position) {
                    Some(position) => StartPosition::Resume(position),
                    None => StartPosition::Beginning,
                };
            }
            position
        } else {
            let position = (confirmed && !previewing && !limited)
                .then(|| checkpoint.update(status, &current))
                .flatten();
            **status = current;
            if matches!(*progress, Progress::Seeking { revision, .. } if status.seek_revision >= revision)
            {
                *progress = Progress::Following;
            }
            position
        };
        if let Some(window) = window.as_deref() {
            self.sync_playback_resources(window, cx);
        } else if let Some(active) = self.playback.active_mut() {
            active.media_track.sync_resources(&active.status, None, cx);
        }
        if show_resume
            && let Some(active) = self.playback.active_mut()
            && let Some(StartNotice::Resume(position)) = active.start_notice
        {
            active.start_notice = None;
            self.resume_notice = Some(overlay::ResumeNotice::new(position, cx));
            cx.notify();
        }
        if let Some(position) = position {
            self.save_position(position, cx);
        }
        self.save_watched(finished || matches!(phase, Phase::Failed(_)), cx);
        if matches!(phase, Phase::Failed(_)) {
            self.watch.flush(cx);
            self.end_startup(StartupStage::PlaybackFailed);
            self.cancel_player_input(cx);
            self.cancel_segment_preview();
            self.release_segment_effects();
            self.timer.update(cx, |timer, cx| timer.cancel_waiting(cx));
        } else if self.media.audio_only && !matches!(phase, Phase::Loading) {
            self.startup_trace = None;
        }
        let video_visible = !self.media.audio_only && self.frame.read(cx).visible();
        let mut danmaku_changed = false;
        if let Some(window) = window.as_deref_mut() {
            if matches!(phase, Phase::Paused | Phase::Ended) {
                self.load_timeline_after_draw(window, cx);
            }
            if confirmed && !finished && video_visible {
                danmaku_changed = self.refresh_playback_danmaku(window, cx);
            }
            if started
                && !self.media.audio_only
                && !self.is_player_fullscreen(window)
                && self.player_window.allows_auto_fullscreen(self.surface, window)
            {
                self.toggle_fullscreen(window, cx);
            }
            if phase_changed {
                self.show_controls(window, cx);
            }
        }
        if self.options.pause_hidden
            && !self.media.audio_only
            && window
                .as_deref()
                .is_none_or(|window| window.visibility() == WindowVisibility::Hidden)
        {
            self.visibility_changed(WindowVisibility::Hidden, cx);
        }
        if finished {
            if self.control_menu.active() == Some(chrome::ControlPanel::Source) {
                self.close_control_panel();
            }
            self.cancel_player_input(cx);
        }
        let branching = interaction_status
            .zip(window.as_deref_mut())
            .is_some_and(|(status, window)| self.handle_interaction_status(&status, window, cx));
        if branching {
            self.cancel_segment_preview();
            self.release_segment_effects();
        } else {
            self.update_segments();
        }
        if window.is_some() {
            self.warm_finished_recommendations(cx);
            self.prepare_next_episode(cx);
        }
        if finished && !branching && !previewing {
            let stopped = self.timer.update(cx, |timer, cx| timer.finish_waiting(cx))
                || limited
                || !self.finish_episode(window.as_deref_mut(), cx);
            if stopped && let Some(window) = window.as_deref_mut() {
                self.exit_fullscreen_on_completion(window, cx);
            }
        }
        if let Some(active) = self.playback.active() {
            let position = active.status.confirmed_position.filter(|_| confirmed);
            active.media_track.publish(
                &active.status,
                position,
                !self.interaction_waiting(),
                window.as_deref().map(|window| self.menu_controls(window, cx)),
                self.media_episode_neighbors(),
            );
        }
        let Some(window) = window else {
            return;
        };
        let seeking = self.seek_revision != seek_before;
        let controls_changed = self.follow_subtitle_position()
            || first_frame
            || transport_changed
            || stats_changed
            || seeking
            || danmaku_changed
            || self.previewing_segment() != previewing
            || self.manual_segment() != manual_segment_before
            || self.interaction.presentation(self.playback_position()) != interaction_before;
        if video_visible {
            self.sync_progress(transport_changed || seeking, window, cx);
            if !controls_changed {
                self.sync_subtitle_overlay(window, cx);
            }
        }
        if controls_changed {
            cx.notify();
        } else if pip_progress_changed && video_visible {
            self.player_window.refresh(cx);
        }
    }

    fn playback_position(&self) -> f64 {
        self.playback.active().map_or(0., |active| active.status.position)
    }

    fn scrub(&mut self, event: &SliderEvent, cx: &mut Context<Self>) {
        if self.interaction_waiting() {
            return;
        }
        let Some(active) = self.playback.active_mut() else {
            if matches!(event, SliderEvent::Release(_)) {
                self.set_timeline_drag(None, cx);
            }
            return;
        };
        match event {
            SliderEvent::Change(SliderValue::Single(value)) => {
                let was_dragging = matches!(active.progress, Progress::Dragging(_));
                let was_ended = active.status.phase == Phase::Ended;
                let fraction = value.clamp(0., 1.);
                let duration = active.status.duration;
                let previewing_before = self.previewing_segment();
                let manual_before = self.manual_segment();
                self.playback_scroll.seek_origin = None;
                if let Some(active) = self.playback.active_mut() {
                    active.progress = Progress::Dragging(f64::from(fraction) * duration);
                }
                self.cancel_segment_preview();
                self.moving_segment_position();
                self.set_timeline_drag(Some(fraction), cx);
                if !was_dragging && (was_ended || previewing_before || manual_before.is_some()) {
                    cx.notify();
                }
            }
            SliderEvent::Release(SliderValue::Single(value)) => {
                let duration = active.status.duration;
                let position = f64::from(*value) * duration;
                self.set_timeline_drag(None, cx);
                let previous_revision = self.seek_revision;
                self.seek_to(position);
                if self.seek_revision != previous_revision
                    && let Some(active) = self.playback.active()
                    && let Progress::Seeking { position, .. } = active.progress
                    && position < duration
                    && let Ok(position) = Duration::try_from_secs_f64(position)
                {
                    self.prefetch_danmaku_target(position, cx);
                }
                cx.notify();
            }
            _ => {}
        }
    }

    fn replay(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) -> bool {
        if self.interaction_waiting() {
            return false;
        }
        let Some(active) = self.playback.active_mut() else {
            return false;
        };
        self.playback_scroll.seek_origin = None;
        self.episode_queue.cancel_related();
        if self.interaction.active_cid().is_some() {
            let Some(window) = window else {
                return false;
            };
            self.interaction = InteractiveState::default();
            self.playback = PlaybackSession::Idle;
            self.play(window, cx);
            return true;
        }
        if cx.global::<Incognito>().is_enabled() {
            self.watch.mark_private();
        } else if self.watch.is_private() {
            self.watch.begin_session(false);
        }
        self.watched.break_continuity();
        self.seek_revision += 1;
        let revision = self.seek_revision;
        active.progress = Progress::Seeking { position: 0., revision };
        active.player.send(Command::Replay { revision });
        cx.notify();
        true
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.interaction_waiting() {
            return;
        }
        match &mut self.playback {
            PlaybackSession::Active { active, .. } => match active.status.phase {
                Phase::Ended => {
                    self.replay(Some(window), cx);
                }
                Phase::Playing | Phase::Paused | Phase::Buffering => {
                    active.player.send(Command::TogglePause);
                }
                Phase::Loading | Phase::Failed(_) => {}
            },
            PlaybackSession::Idle
            | PlaybackSession::PendingAutoplay
            | PlaybackSession::PendingRestart(_)
            | PlaybackSession::HistoryDeferred { .. } => self.play(window, cx),
            PlaybackSession::Failed { error, .. } if error.can_retry() => self.play(window, cx),
            PlaybackSession::Failed { .. }
            | PlaybackSession::Resolving { .. }
            | PlaybackSession::SuspendedHot { .. } => {}
        }
    }

    fn media_command(&mut self, command: TrackCommand, window: &mut Window, cx: &mut Context<Self>) {
        let command = match command {
            TrackCommand::System(command) => command,
            TrackCommand::OutputDisconnected => {
                self.playback.clear_paused_while_hidden();
                if let Some(active) = self.playback.active()
                    && matches!(active.status.phase, Phase::Loading | Phase::Playing | Phase::Buffering)
                {
                    active.player.send(Command::SetPaused(true));
                }
                return;
            }
            TrackCommand::Menu(MenuAction::PlayPause) => MediaCommand::Toggle,
            TrackCommand::Menu(action) => {
                self.run_media_menu(action, window, cx);
                return;
            }
        };
        if self.interaction_waiting() {
            return;
        }
        let Some((phase, seekable)) = self
            .playback
            .active()
            .map(|active| (active.status.phase.clone(), active.status.seekable))
        else {
            return;
        };
        match command {
            MediaCommand::Play if phase == Phase::Ended => self.toggle(window, cx),
            MediaCommand::Play => {
                if let Some(active) = self.playback.active() {
                    active.player.send(Command::SetPaused(false));
                }
            }
            MediaCommand::Pause => {
                self.playback.clear_paused_while_hidden();
                if let Some(active) = self.playback.active() {
                    active.player.send(Command::SetPaused(true));
                }
            }
            MediaCommand::Toggle => {
                if matches!(phase, Phase::Playing | Phase::Buffering) {
                    self.playback.clear_paused_while_hidden();
                }
                self.toggle(window, cx);
            }
            MediaCommand::Previous | MediaCommand::Next => {
                use app_core::system_media::{TrackButton, TrackButtonAction};
                use input::Direction::{Backward, Forward};
                let (button, direction, seconds) = if matches!(command, MediaCommand::Next) {
                    (TrackButton::Next, Forward, self.settings.seek_seconds)
                } else {
                    (TrackButton::Previous, Backward, -self.settings.seek_seconds)
                };
                let preference = cx.global::<CurrentSettings>().0.media.system_media.track_buttons;
                match preference.action(button, self.media_episode_neighbors(), seekable) {
                    Some(TrackButtonAction::Episode) => self.step_episode(direction, window, cx),
                    Some(TrackButtonAction::Seek) => self.seek(seconds, cx),
                    None => {}
                }
            }
            MediaCommand::SeekBy(seconds) => {
                self.seek_relative(seconds, cx);
            }
            MediaCommand::SeekTo(position) => {
                self.seek_to(position);
                cx.notify();
            }
        }
    }

    fn menu_controls(&self, window: &Window, cx: &App) -> MenuControls {
        let frame_ready = self.frame.read(cx).current.is_some();
        #[cfg(target_os = "macos")]
        let in_pip = self.player_window.in_pip();
        let video = !self.media.audio_only;
        MenuControls {
            muted: self.player_volume().level == 0,
            pip: self.player_window.menu_state(
                video
                    && frame_ready
                    && self.surface != PlaybackSurface::Embedded
                    && !self.is_player_fullscreen(window),
            ),
            #[cfg(target_os = "macos")]
            danmaku: (self.playback_kind().supports_danmaku_controls() && video)
                .then_some(self.danmaku.is_enabled()),
            #[cfg(target_os = "macos")]
            captions: self.captions_menu_state(),
            #[cfg(target_os = "macos")]
            rate: Some(self.video_options().rate),
            #[cfg(target_os = "macos")]
            pinned: self.player_window.is_pinned(),
            #[cfg(target_os = "macos")]
            theater: (video && self.theater_available(window)).then_some(self.layout.is_theater()),
            #[cfg(target_os = "macos")]
            repeat: self.repeat_menu_state(),
            #[cfg(target_os = "macos")]
            copy_time_link: self.share_position().is_some(),
            #[cfg(target_os = "macos")]
            video: video.then(|| media_session::VideoMenuControls {
                screenshot: frame_ready,
                rotate: true,
                stats: self.surface == PlaybackSurface::Page && !in_pip && !self.controls_locked(window),
            }),
        }
    }

    fn sync_playback_resources(&mut self, window: &Window, cx: &App) {
        if let Some(active) = self.playback.active_mut() {
            let video_window = self.player_window.video_window(window, self.surface);
            active.media_track.sync_resources(&active.status, video_window, cx);
        }
    }

    fn sync_menu_controls(&self, window: &Window, cx: &App) {
        if let Some(active) = self.playback.active() {
            let state = self.menu_controls(window, cx);
            active.media_track.update_menu_controls(|controls| *controls = state);
        }
    }

    fn run_media_menu(&mut self, action: MenuAction, window: &mut Window, cx: &mut Context<Self>) {
        if !self.playback.is_active()
            || self.interaction_waiting()
            || self.menu_controls(window, cx).item(action) == MenuItemState::Unavailable
        {
            return;
        }
        match action {
            MenuAction::Mute => {
                self.on_volume_action(player::volume::VolumeAction::ToggleMute, window, cx)
            }
            MenuAction::PictureInPicture if self.player_window.in_pip() => self.player_window.leave(cx),
            MenuAction::PictureInPicture => self.enter_pip(window, cx),
            #[cfg(target_os = "macos")]
            MenuAction::Danmaku => self.toggle_danmaku(cx),
            #[cfg(target_os = "macos")]
            MenuAction::Captions => self.toggle_captions(cx),
            #[cfg(target_os = "macos")]
            MenuAction::Rate(rate) => self.set_shortcut_rate(rate, cx),
            #[cfg(target_os = "macos")]
            MenuAction::Pin => self.toggle_player_pin(window, cx),
            #[cfg(target_os = "macos")]
            MenuAction::Theater => self.toggle_theater(window, cx),
            #[cfg(target_os = "macos")]
            MenuAction::Repeat => self.toggle_repeat(cx),
            #[cfg(target_os = "macos")]
            MenuAction::Screenshot => self.save_screenshot(window, cx),
            #[cfg(target_os = "macos")]
            MenuAction::Rotate => self.rotate_counterclockwise(cx),
            #[cfg(target_os = "macos")]
            MenuAction::CopyTimeLink => {
                self.copy_time_link(window, cx);
            }
            #[cfg(target_os = "macos")]
            MenuAction::Stats => self.toggle_stats(window, cx),
            MenuAction::PlayPause => {}
        }
    }

    fn seek(&mut self, seconds: i32, cx: &mut Context<Self>) {
        self.seek_relative(f64::from(seconds), cx);
    }

    fn seek_relative(&mut self, seconds: f64, cx: &mut Context<Self>) -> Option<SeekJump> {
        let active = self.playback.active()?;
        let position = match active.progress {
            Progress::Seeking { position, .. } => position,
            Progress::Following | Progress::Dragging(_) => active.status.position,
        };
        let target = self.seek_to(position + seconds);
        cx.notify();
        target.map(|to| SeekJump { from: position, to })
    }

    fn seek_to(&mut self, position: f64) -> Option<f64> {
        self.resume_notice = None;
        self.playback_scroll.seek_origin = None;
        if self.interaction_waiting() {
            return None;
        }
        self.cancel_segment_preview();
        self.moving_segment_position();
        if let Some(active) = self.playback.active_mut()
            && active.status.duration > 0.
        {
            self.episode_queue.cancel_related();
            self.watched.break_continuity();
            let position = position.clamp(0., active.status.duration);
            self.seek_revision += 1;
            let revision = self.seek_revision;
            active.progress = Progress::Seeking { position, revision };
            active.player.send(Command::SeekTo { position, revision });
            return Some(position);
        }
        None
    }
}

impl DetailView {
    fn comments_enabled(&self) -> bool {
        let kind = self.playback_kind();
        kind.supports_automatic_comments()
            && if kind == PlaybackKind::Vod {
                self.comment_prefs.show_video
            } else {
                self.comment_prefs.show_bangumi
            }
    }

    fn detail_loading(&self) -> bool {
        !self.playback_kind().is_local_file() && matches!(self.detail, Load::Loading)
    }

    fn starting_video(&self, cx: &App) -> bool {
        !self.media.audio_only
            && match &self.playback {
                PlaybackSession::PendingAutoplay => match &self.detail {
                    Load::Ready(video) => video.start.is_ok(),
                    Load::Loading => true,
                    Load::Failed(_) => false,
                },
                PlaybackSession::Resolving { .. } => true,
                PlaybackSession::Active { active, .. } => {
                    active.status.phase != Phase::Ended && self.frame.read(cx).waiting_for_first_paint()
                }
                PlaybackSession::Idle
                | PlaybackSession::PendingRestart(_)
                | PlaybackSession::HistoryDeferred { .. }
                | PlaybackSession::SuspendedHot { .. }
                | PlaybackSession::Failed { .. } => false,
            }
    }

    fn comments_for_video(
        &mut self,
        width: f32,
        frame: &ScrollFrame<ElementId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<CommentsView>> {
        let comments = self.video_comments(ContentAccess::Automatic, window, cx)?;
        comments.update(cx, |comments, cx| {
            comments.set_presentation(CommentsPresentation::Page, cx);
            comments.set_page_scroll_frame(frame.clone());
            comments.set_layout(width, self.palette, &self.comment_prefs, self.interactions, cx);
        });
        Some(comments)
    }

    fn video_comment_target(&self) -> Option<(Subject, Option<CommentAnchor>)> {
        if !self.playback_kind().supports_comments() {
            return None;
        }
        let link = self.mode.video_link()?;
        let anchor = self
            .comment_link
            .as_ref()
            .filter(|(video, _)| video == &link.id)
            .map(|(_, anchor)| *anchor);
        if !self.comments_enabled() && anchor.is_none() {
            return None;
        }
        let Load::Ready(video) = &self.detail else {
            return None;
        };
        let subject = Subject { kind: SubjectKind::Video, oid: video.detail.aid? };
        Some((subject, anchor))
    }

    fn video_comment_count(&self, cx: &App) -> Option<u64> {
        let (subject, _) = self.video_comment_target()?;
        let comments = self.comments.as_ref()?.read(cx);
        comments.total_count().filter(|_| comments.subject() == Some(subject))
    }

    fn video_comments(
        &mut self,
        access: ContentAccess,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<CommentsView>> {
        let (subject, anchor) = self.video_comment_target()?;
        let Load::Ready(video) = &self.detail else {
            return None;
        };
        if self
            .comments
            .as_ref()
            .is_none_or(|view| view.read(cx).subject() != Some(subject))
        {
            let automatic = matches!(access, ContentAccess::Automatic);
            if automatic
                && self.history_comments.is_none()
                && (self.playback.is_history_deferred()
                    || (anchor.is_none() && !self.tools.load_secondary_content))
            {
                return None;
            }
            let history = self.history_comments.take();
            let content = Content {
                subject,
                title: video.detail.title.clone(),
                owner: video.detail.owner_id,
                description: video.detail.description.clone(),
                emotes: Default::default(),
                episodes: Vec::new(),
            };
            let url = VideoLink {
                id: VideoId::Bv(video.detail.bvid.clone()),
                part: None,
                start: None,
            }
            .to_url();
            let owner = cx.weak_entity();
            let view = cx.new(|cx| {
                let mut comments = match &history {
                    Some(history) => CommentsView::inline_history(
                        content,
                        url,
                        anchor,
                        self.scroll.clone(),
                        history,
                        window,
                        cx,
                    ),
                    None => CommentsView::inline(content, url, anchor, self.scroll.clone(), window, cx),
                };
                if history.is_some() && (!self.playback.is_history_deferred() || !automatic) {
                    comments.activate(cx);
                }
                let player = owner.clone();
                comments.set_timestamp_handler(move |seconds, window, cx| {
                    let _ = player.update(cx, |view, cx| view.seek_to_timestamp(seconds, window, cx));
                });
                comments.set_section_heading(move |count, window, cx| {
                    let view = owner.upgrade()?;
                    let view = view.read(cx);
                    (view.narrow_content_tab.visible(
                        view.narrow_page(window, cx),
                        true,
                        view.has_page_related(),
                    ) == Some(NarrowContentTab::Comments))
                    .then(|| view.narrow_content_tabs(count, owner.clone()).into_any_element())
                });
                comments.as_player_pane(self.focus.clone())
            });
            let mut count = view.read(cx).total_count();
            cx.observe(&view, move |view, comments, cx| {
                let next = comments.read(cx).total_count();
                if count != next {
                    count = next;
                    if view.player_sidebar_open() || view.narrow_content_tab == NarrowContentTab::Related
                    {
                        cx.notify();
                    }
                }
            })
            .detach();
            if anchor.is_some() && history.is_none() {
                self.narrow_content_tab = NarrowContentTab::Comments;
                let view = view.downgrade();
                window.on_next_frame(move |window, cx| {
                    let _ = view.update(cx, |comments, cx| comments.scroll_to_top(window, cx));
                });
            }
            self.comments = Some(view);
        }
        self.comments.clone()
    }

    fn description(
        &self,
        description: &str,
        palette: Palette,
        compact: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let text = div()
            .when(compact, |text| text.text_size(ui::rem(13.)))
            .when(!compact, |text| text.text_sm())
            .when_else(
                self.is_anime(),
                |text| {
                    text.font_weight(gpui_kit::FontWeight::NORMAL)
                        .line_height(relative(1.65))
                        .text_color(rgb(palette.ink).opacity(0.82))
                },
                |text| {
                    text.line_height(relative(if compact { 1.55 } else { 1.6 }))
                        .text_color(rgb(palette.ink).opacity(if compact { 0.88 } else { 1. }))
                },
            );
        if description.is_empty() {
            return text.child("暂无简介").into_any_element();
        }

        let view = cx.weak_entity();
        let open_link = view.clone();
        let body = if let Some(markup) = content_links::description_markup(description) {
            TextView::html("description-text", markup)
                .selectable(true)
                .on_link_click(move |link, _, window, cx| {
                    if let Some(seconds) =
                        link.strip_prefix("#time-").and_then(|value| value.parse().ok())
                    {
                        let _ =
                            open_link.update(cx, |view, cx| view.seek_to_timestamp(seconds, window, cx));
                    } else if let Some(url) = content_links::parse(link) {
                        window.dispatch_action(Box::new(OpenContentLink(url)), cx);
                    }
                })
                .into_any_element()
        } else {
            SelectableText::new("description-text", description.to_owned()).into_any_element()
        };
        text.id("video-description")
            .child(body)
            .context_menu(move |menu, window, cx| {
                let selected = TextSelection::selected_text(window, cx);
                let query = selected.trim();
                if query.is_empty() {
                    return menu;
                }

                let view = view.clone();
                let query = query.to_owned();
                menu.item(PopupMenuItem::new("复制").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected.clone()));
                }))
                .item(PopupMenuItem::new("站内搜索").on_click(move |_, _, cx| {
                    let _ = view.update(cx, |_, cx| cx.emit(SearchText(query.clone())));
                }))
            })
            .into_any_element()
    }

    fn seek_to_timestamp(&mut self, seconds: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.seek_to_time(Duration::from_secs(seconds), window, cx);
        self.scroll.set_offset(Default::default());
        if self.can_focus_player() {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn seek_to_time(&mut self, position: Duration, window: &mut Window, cx: &mut Context<Self>) {
        if self.playback.active().is_some_and(|active| active.status.duration > 0.) {
            self.seek_to(position.as_secs_f64());
        } else if let Some(link) = self.share_link(self.selected_part(), Some(position)) {
            self.open_episode(link, window, cx);
        }
    }

    fn player_cover(&self) -> Option<&String> {
        let detail = match &self.detail {
            Load::Ready(video) => Some(&video.detail),
            _ => None,
        };
        self.card
            .as_ref()
            .filter(|card| detail.is_none_or(|detail| card.bvid == detail.bvid))
            .and_then(|card| card.cover.as_ref())
            .or_else(|| detail?.cover.as_ref())
    }

    fn player_poster(&self, cover: Option<&String>, fullscreen: bool) -> Div {
        if let Some(poster) = &self.history_poster {
            return div()
                .absolute()
                .inset_0()
                .child(img(poster.image.clone()).size_full().object_fit(if fullscreen {
                    ObjectFit::Cover
                } else {
                    ObjectFit::Contain
                }));
        }
        if let Some(image) = &self.opening_cover {
            return player::poster(img(image.clone()).size_full().object_fit(ObjectFit::Cover));
        }
        player::poster(self.player_cover_image(cover))
    }

    fn player_cover_image(&self, cover: Option<&String>) -> Div {
        match self.mode.cached() {
            Some(cached) => cache_cover(cached.cover.clone(), ObjectFit::Cover),
            None => ui::player_cover(cover),
        }
    }

    fn positioned_frame(
        &self,
        player: &dyn Player,
        status: &Status,
        layout: PlayerLayout,
        window: &Window,
        cx: &App,
    ) -> (Div, Size<Pixels>) {
        let (frame, picture) = render_frame(
            player,
            self.video_options().fit,
            status.display_size,
            &self.frame,
            layout.stage(),
            FrameOutput::Window(window),
            cx,
        );
        (
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(frame)
                .children(self.overlay.brightness.shade()),
            picture,
        )
    }

    fn loading_label(&self, default: &'static str) -> &'static str {
        if self.media.recovery.deadline().is_some() {
            "正在重新连接…"
        } else {
            default
        }
    }

    fn player(
        &mut self,
        layout: PlayerLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(choices) = self.interaction_controls(layout, window, cx) else {
            return self.player_stage(layout, false, window, cx);
        };
        match layout {
            PlayerLayout::Inline(_) => div()
                .w_full()
                .flex()
                .flex_col()
                .child(self.player_stage(layout, true, window, cx))
                .child(choices.mt(ui::rem(10.))),
            PlayerLayout::Expanded(mut expanded) => {
                let owner = cx.entity();
                interactive::expanded_with_choices(
                    expanded.stage[1],
                    choices,
                    move |size, window, cx| {
                        expanded.stage = [size.width.into(), size.height.into()];
                        owner.update(cx, |view, cx| {
                            view.player_stage(PlayerLayout::Expanded(expanded), true, window, cx)
                        })
                    },
                )
            }
        }
        .into_any_element()
    }

    fn player_stage(
        &mut self,
        layout: PlayerLayout,
        showing_choices: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size = layout.stage();
        let fullscreen_layout = layout.fullscreen();
        let fullscreen = fullscreen_layout.is_some();
        let theater = self.is_theater(window);
        let embedded = !fullscreen && !theater;
        let frame = if embedded {
            player::frame(self.palette.player()).w(px(size[0]))
        } else if fullscreen {
            div().relative().size_full()
        } else {
            div().relative().size_full().bg(rgb(player_color::STRIP))
        };
        if self.player_window.shows_placeholder() {
            return ui::theme::PlayerTheme::scope(frame.child(self.pip_placeholder(cx)), cx);
        }
        let start = match &self.detail {
            Load::Ready(video) => video.start.as_ref().ok().copied(),
            _ => None,
        };
        if start.is_none() && !self.playback_kind().is_local_file() {
            let stage = self.opening_stage(layout, window, cx).id("player-stage");
            return ui::theme::PlayerTheme::scope(frame.child(stage), cx);
        }
        let cover = self.player_cover();
        let card = div()
            .relative()
            .id(("player-surface", usize::from(fullscreen)))
            .hover_listener_mode(gpui_kit::HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(|view, hovered, window, cx| {
                view.overlay.cursor.hovered = *hovered;
                if *hovered && !window.last_input_was_touch() {
                    view.show_controls(window, cx);
                } else {
                    view.refresh_controls(window, cx);
                }
            }))
            .on_mouse_move(cx.listener(|view, event, window, cx| {
                view.move_subtitle(event, cx);
                view.show_controls(window, cx);
            }))
            .capture_any_mouse_up(cx.listener(|view, event: &gpui_kit::MouseUpEvent, window, cx| {
                if event.button == MouseButton::Left && view.subtitle_dragging(cx) {
                    view.finish_subtitle_drag(cx);
                    view.refresh_controls(window, cx);
                }
            }));
        let controls_width = fullscreen_layout
            .filter(|_| !self.media.audio_only)
            .map_or(size[0], |layout| layout.dock_width());
        self.controls
            .update(cx, |controls, _| controls.layout(controls_width, size[1], fullscreen));
        self.sync_progress(false, window, cx);
        let stage = player::stage(size[1], embedded)
            .id("player-stage")
            .when(embedded && !self.media.audio_only, |stage| {
                stage.on_prepaint(self.scroll_mini_player.observe_stage(&self.scroll))
            })
            .when(
                embedded && window.last_input_was_keyboard() && self.focus.is_focused(window),
                |stage| stage.border_1().border_color(rgb(self.palette.accent).opacity(0.7)),
            )
            .capture_any_mouse_down(cx.listener(|view, event: &gpui_kit::MouseDownEvent, window, cx| {
                if event.button == MouseButton::Left {
                    view.capture_stage_press(window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _, window, cx| window.focus(&view.focus, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, _, _, _| view.overlay.clear_stage_press()),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, _, _, _| view.overlay.clear_stage_press()),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|view, _, window, cx| {
                    if !view.media.audio_only {
                        view.toggle_fullscreen(window, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .when(fullscreen, |stage| {
                stage.on_scroll(cx.listener(move |view, event: &ScrollEvent, window, cx| {
                    if view.player_scroll(event, size, window, cx) {
                        if event.source.is_trackpad() {
                            window.prevent_default();
                        }
                        cx.stop_propagation();
                    }
                }))
            });
        let held = self
            .frame
            .read(cx)
            .held(self.video_options().fit, size, FrameOutput::Window(window));
        let holding = held.is_some();
        let stage = stage.children(held).when(self.playback.is_failed(), |stage| {
            stage
                .children((!holding && cover.is_some()).then(|| self.player_poster(cover, fullscreen)))
                .child(div().absolute().inset_0().bg(gpui_kit::rgba(player_color::OVERLAY)))
        });
        let content = match &self.playback {
            PlaybackSession::Idle
            | PlaybackSession::PendingAutoplay
            | PlaybackSession::PendingRestart(_)
            | PlaybackSession::HistoryDeferred { .. }
            | PlaybackSession::SuspendedHot { .. } => {
                let hint = match start.map(|start| (start.position, start.part)) {
                    Some((StartPosition::Link(position), _))
                        if self.resume_target()
                            && app_core::history::resumable_position(position).is_some() =>
                    {
                        Some(format!("继续播放 · {}", timestamp(position.as_secs_f64())))
                    }
                    Some((StartPosition::Resume(position), _))
                        if app_core::history::resumable_position(position).is_some()
                            && !self.playback_kind().uses_numbered_resume_hint() =>
                    {
                        Some(format!("继续播放 · {}", timestamp(position.as_secs_f64())))
                    }
                    Some((StartPosition::Resume(position), part))
                        if app_core::history::resumable_position(position).is_some() =>
                    {
                        Some(format!("继续播放第 {} P · {}", part, timestamp(position.as_secs_f64())))
                    }
                    _ if self.media.audio_only => Some("播放音频".into()),
                    _ => None,
                };
                stage
                    .children((!holding).then(|| self.player_poster(cover, fullscreen)))
                    .child(self.stage_clicks(cx))
                    .child(self.poster_play(hint, cx))
                    .into_any_element()
            }
            PlaybackSession::Resolving { .. } => stage
                .children(
                    (!holding && (cover.is_some() || self.history_poster.is_some()))
                        .then(|| self.player_poster(cover, fullscreen)),
                )
                .child(if self.media.recovery.deadline().is_some() {
                    player::Waiting::from_label(Some("正在重新连接…"))
                } else {
                    player::Waiting::loading()
                })
                .into_any_element(),
            PlaybackSession::Active { active, .. }
                if active.status.phase == Phase::Ended
                    && matches!(active.progress, Progress::Following)
                    && !self.media.audio_only
                    && !self.interaction_waiting()
                    && !self.previewing_segment() =>
            {
                let frame = if self.frame.read(cx).current.is_some() {
                    self.positioned_frame(active.player.as_ref(), &active.status, layout, window, cx)
                        .0
                } else {
                    self.player_poster(cover, fullscreen)
                };
                stage
                    .child(frame)
                    .child(self.playback_finished(layout, cx))
                    .into_any_element()
            }
            PlaybackSession::Active { active, .. } => {
                let waiting = player::Waiting::video(
                    &active.status.phase,
                    self.frame.read(cx).waiting_for_first_paint(),
                    match &active.start_notice {
                        Some(StartNotice::QualitySwitch(label)) => Some(label),
                        _ => None,
                    },
                );
                let (video, picture) =
                    self.positioned_frame(active.player.as_ref(), &active.status, layout, window, cx);
                let danmaku_interaction = (self.controls_locked(window) || self.controls_shown(window))
                    .then(|| cx.weak_entity());
                let danmaku = self
                    .danmaku_overlay(
                        &active.status,
                        &active.progress,
                        fullscreen,
                        picture,
                        danmaku_interaction,
                        cx,
                    )
                    .map(|overlay| div().absolute().inset_0().child(overlay));
                stage
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|view, _, window, cx| {
                            if !window.last_input_was_touch() && !view.overlay.stage_press_suppressed() {
                                view.begin_speed_hold(HoldTrigger::Pointer, window, cx);
                            }
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|view, _, _, cx| {
                            view.release_speed_hold_from(HoldTrigger::Pointer, cx);
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|view, _, _, cx| {
                            view.release_speed_hold_from(HoldTrigger::Pointer, cx);
                        }),
                    )
                    .children(
                        (!holding
                            && self.frame.read(cx).current.is_none()
                            && (cover.is_some() || self.history_poster.is_some()))
                        .then(|| self.player_poster(cover, fullscreen)),
                    )
                    .child(video)
                    .children(self.cover_fade.as_ref().map(|_| {
                        self.player_poster(cover, fullscreen).with_animation(
                            "opening-cover",
                            Animation::new(COVER_FADE)
                                .with_easing(gpui_kit::base::animation::ease_out_cubic),
                            |poster, progress| poster.opacity(1. - progress),
                        )
                    }))
                    .child(self.stage_clicks(cx))
                    .children(danmaku)
                    .child(waiting)
                    .children(self.speed_hold.applied().then(|| {
                        div()
                            .absolute()
                            .top_4()
                            .left_0()
                            .right_0()
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .rounded_md()
                                    .px_3()
                                    .py_2()
                                    .bg(gpui_kit::rgba(player_color::OVERLAY))
                                    .text_color(rgb(player_color::INK))
                                    .child(format!("长按 {}", rate_label(self.hold_rate()))),
                            )
                    }))
                    .into_any_element()
            }
            PlaybackSession::Failed {
                error:
                    error @ (RequestError::Network(_)
                    | RequestError::Cooldown { .. }
                    | RequestError::Retryable(_)
                    | RequestError::InvalidResponse(_)),
                ..
            } => {
                let message = match error {
                    RequestError::Network(NetworkFailure::Timeout) => {
                        media_core::playback::stream::CONNECTION_TIMEOUT_MESSAGE.to_owned()
                    }
                    _ => error.to_string(),
                };
                let notice = if self.playback_kind().is_online() {
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .px_4()
                        .text_center()
                        .text_sm()
                        .text_color(rgb(player_color::INK))
                        .child(message)
                } else {
                    ui::status(Palette::DARK, ui::Notice::Error, "播放失败", Some(&message)).child(
                        ui::button("retry-play", "重试", true)
                            .on_click(cx.listener(|this, _, window, cx| this.play(window, cx))),
                    )
                };
                stage.child(notice.size_full()).into_any_element()
            }
            PlaybackSession::Failed {
                error:
                    error @ (RequestError::Unavailable(_)
                    | RequestError::PermissionDenied
                    | RequestError::RiskControl),
                ..
            } => stage
                .child(
                    ui::notice(Palette::DARK, error.to_string().trim_end_matches('。'), None)
                        .children(self.official_episode_button())
                        .size_full(),
                )
                .into_any_element(),
            PlaybackSession::Failed {
                error: RequestError::PlaybackRestricted(restriction),
                ..
            } => {
                let restriction = self.episode_restriction(*restriction);
                stage
                    .child(
                        ui::notice(
                            Palette::DARK,
                            restriction.explanation().trim_end_matches('。'),
                            matches!(
                                restriction,
                                app_core::streams::PlaybackRestriction::Membership
                                    | app_core::streams::PlaybackRestriction::EarlyAccess
                            )
                            .then_some(PLAYBACK_ACCOUNT_HINT),
                        )
                        .children(self.preview_account_action(restriction, cx))
                        .children(self.official_episode_button())
                        .size_full(),
                    )
                    .into_any_element()
            }
            PlaybackSession::Failed { error: RequestError::SignIn(_), .. } => stage
                .child(
                    ui::status(
                        Palette::DARK,
                        ui::Notice::SignIn,
                        "登录后播放",
                        Some(PLAYBACK_ACCOUNT_HINT),
                    )
                    .child(ui_account::login_button("login-play", Purpose::Playback, cx, Self::play))
                    .children(self.official_episode_button())
                    .size_full(),
                )
                .into_any_element(),
        };
        let card = card
            .child(self.stage_menu(content, window, cx))
            .children(self.access_banner(cx));
        let card = card.children(shutdown::Timer::badge(&self.timer, cx).map(|badge| {
            div()
                .absolute()
                .top_2()
                .right_2()
                .child(badge.bg(gpui_kit::rgba(player_color::OVERLAY)))
        }));
        let cast_panel = self.cast_panel(cx);
        let foreground_clear = !showing_choices && cast_panel.is_none();
        let content = card
            .when(fullscreen, |card| card.size_full())
            .child(self.vod_overlay(layout, foreground_clear, window, cx))
            .children(self.viewer_overlay(fullscreen))
            .children(self.hint.render(self.palette.player().accent, window, cx).map(|hint| {
                hint.when(fullscreen, |hint| hint.top(ui::rem(player::FULLSCREEN_HEADER_HEIGHT)))
            }))
            .children(self.danmaku_feedback(cx))
            .children(cast_panel);
        ui::theme::PlayerTheme::scope(
            frame
                .child(content)
                .children((!fullscreen).then(|| self.player_window_notice()).flatten()),
            cx,
        )
    }
}

fn local_title(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn join_metadata(fields: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    let text = fields
        .into_iter()
        .flatten()
        .filter(|field| !field.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    (!text.is_empty()).then_some(text)
}

fn sidebar_time_width(last: Option<Duration>) -> impl Fn(&Window) -> gpui_kit::Pixels {
    let width = std::cell::OnceCell::new();
    move |window| {
        *width.get_or_init(|| {
            let sample = timestamp(last.unwrap_or_default().as_secs_f64())
                .replace(|c: char| c.is_ascii_digit(), "8");
            let mut font = window.text_style().font();
            font.features = ui::tabular_numbers();
            let run = gpui_kit::TextRun { len: sample.len(), font, ..Default::default() };
            let size = gpui_kit::rems(0.75).to_pixels(window.rem_size());
            let measured = window.text_system().shape_line(sample.into(), size, &[run], None).width;
            let minimum = if last.is_some_and(|at| at.as_secs() >= 3600) {
                52.
            } else {
                38.
            };
            measured.max(ui::rem(minimum).to_pixels(window.rem_size())).ceil()
        })
    }
}

fn timestamp(seconds: f64) -> String {
    ui_core::format::clock(seconds.max(0.) as u64)
}

#[cfg(test)]
mod tests {
    use super::{ContentAccess, NarrowContentTab};

    #[test]
    fn sidebar_timestamps_fit_the_column_at_each_zoom_and_duration() {
        use gpui_kit::{TestAppContext, TestDispatcher, TextRun, px, rems};
        use std::time::Duration;
        use super::{sidebar_time_width, timestamp, ui};

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let cx = app.add_empty_window();
        cx.update(|window, _| {
            for scale in [0.5, 1., 1.25, 1.5, 1.75, 2.] {
                window.set_rem_size(ui::BASE_REM_SIZE * scale);
                for seconds in [0, 3599, 3600, 35999, 36000, 359999] {
                    let column = sidebar_time_width(Some(Duration::from_secs(seconds)))(window);
                    let label = timestamp(seconds as f64);
                    let mut font = window.text_style().font();
                    font.features = ui::tabular_numbers();
                    let run = TextRun { len: label.len(), font, ..Default::default() };
                    let size = rems(0.75).to_pixels(window.rem_size());
                    let actual = window.text_system().shape_line(label.into(), size, &[run], None);
                    assert!(column >= actual.width, "{seconds}s at {scale}");
                    assert!(column >= px(38. * scale));
                }
            }
        });
    }

    #[test]
    fn playlist_hint_requires_the_requested_video_and_part_even_with_a_card() {
        use super::*;
        let link = VideoLink {
            id: VideoId::Av(NonZeroU64::MIN),
            part: None,
            start: None,
        };
        let mut episode = Episode {
            link: link.clone(),
            title: "列表标题".into(),
            cid: Some(NonZeroU64::MIN),
            duration: None,
            cover: None,
        };
        let card = content_links::video_card_preview(&link, "卡片标题", "作者", None, None);
        let (card, cid) = detail_preview(&link, Some(&episode), card);
        assert_eq!(card.unwrap().owner, "作者");
        assert_eq!(cid, episode.cid);
        episode.link.part = Some(std::num::NonZeroU32::MIN);
        let (card, cid) = detail_preview(&link, Some(&episode), None);
        assert!(card.is_none() && cid.is_none());
        episode.link.part = None;
        episode.link.id = VideoId::Av(NonZeroU64::new(2).unwrap());
        let wrong = content_links::video_card_preview(&episode.link, "错误标题", "", None, None);
        let (card, cid) = detail_preview(&link, Some(&episode), wrong);
        assert!(card.is_none() && cid.is_none());
    }

    #[test]
    fn playback_clock_and_volume_acknowledgements_leave_the_page_unchanged() {
        use super::{Status, status_presentation_changed};
        let previous = Status::default();
        let mut next = previous.clone();
        next.position = 12.;
        next.volume = Some(42);
        next.subtitle_text = Some("第一句字幕".into());
        assert!(!status_presentation_changed(&previous, &next));
        next.subtitle_text = Some("第二句字幕".into());
        assert!(!status_presentation_changed(&previous, &next));
        next.subtitle_text = None;
        assert!(!status_presentation_changed(&previous, &next));
        next.subtitle_revision = 1;
        assert!(status_presentation_changed(&previous, &next));
        let mut with_error = previous.clone();
        with_error.subtitle_error = Some("字幕加载失败".into());
        assert!(status_presentation_changed(&previous, &with_error));
        next.subtitle_revision = 0;
        next.duration = 80.;
        assert!(status_presentation_changed(&previous, &next));
    }

    #[test]
    fn narrow_recommendations_wait_for_video_unless_explicitly_selected() {
        let comments = NarrowContentTab::Comments;
        let related = NarrowContentTab::Related;
        assert_eq!(comments.recommendations(true), None);
        assert_eq!(related.recommendations(true), Some(ContentAccess::Requested));
        for selected in [comments, related] {
            assert_eq!(selected.recommendations(false), Some(ContentAccess::Automatic));
        }
    }

    #[test]
    fn narrow_content_defaults_to_comments_and_preserves_selection_across_resize() {
        assert_eq!(
            NarrowContentTab::default().visible(true, true, true),
            Some(NarrowContentTab::Comments)
        );
        let selected = NarrowContentTab::Related;
        assert_eq!(selected.visible(true, true, true), Some(selected));
        assert_eq!(selected.visible(false, true, true), None);
        assert_eq!(selected.visible(true, true, true), Some(selected));
    }

    #[test]
    fn a_single_available_section_does_not_show_tabs() {
        for tab in [NarrowContentTab::Comments, NarrowContentTab::Related] {
            assert_eq!(tab.visible(true, false, true), None);
            assert_eq!(tab.visible(true, true, false), None);
            assert_eq!(tab.visible(true, false, false), None);
        }
    }

    #[test]
    fn playback_session_history_activation_and_queue_wait_transitions() {
        use super::{DeferredResume, Duration, PlaybackSession, RestartPlayback, Start};

        let restart = RestartPlayback {
            start: Start {
                position: Some(Duration::from_secs(42)),
                paused: true,
            },
            selection: None,
            private: true,
            controls: None,
        };
        let mut session = PlaybackSession::HistoryDeferred {
            resume: DeferredResume::Restart(restart),
            waiting_for_queue: false,
        };
        assert!(session.is_history_deferred());
        assert_eq!(session.pending_restart().map(|r| r.private), Some(true));
        assert!(!session.wants_load_autoplay());
        assert!(session.take_pending_restart().is_none());

        session.set_waiting_for_queue(true);
        assert!(session.take_waiting_for_queue());
        assert!(!session.take_waiting_for_queue());

        assert!(session.request_play_from_history());
        assert_eq!(session.pending_restart().map(|r| r.start.paused), Some(false));

        assert!(session.activate_history());
        assert!(!session.is_history_deferred());
        assert!(session.wants_load_autoplay());
        let taken = session.take_pending_restart().expect("pending restart");
        assert!(!taken.start.paused);
        assert_eq!(taken.start.position, Some(Duration::from_secs(42)));
        assert!(matches!(session, PlaybackSession::Idle));
        assert!(!session.activate_history());
    }

    #[test]
    fn playback_session_deferred_autoplay_and_clear_are_mutually_exclusive() {
        use super::{DeferredResume, PlaybackSession};

        let mut session = PlaybackSession::HistoryDeferred {
            resume: DeferredResume::Idle,
            waiting_for_queue: false,
        };
        assert!(session.request_play_from_history());
        assert!(session.activate_history());
        assert!(matches!(session, PlaybackSession::PendingAutoplay));
        assert!(session.wants_load_autoplay());
        assert!(session.take_pending_autoplay());
        assert!(matches!(session, PlaybackSession::Idle));
        assert!(!session.take_pending_autoplay());

        let mut session = PlaybackSession::PendingAutoplay;
        session.clear_deferred_start();
        assert!(matches!(session, PlaybackSession::Idle));

        let mut resolving = PlaybackSession::Resolving {
            start: super::Start::default(),
            _task: super::Task::ready(()),
        };
        assert!(resolving.is_resolving());
        assert!(resolving.is_resolving_or_active());
        assert!(!resolving.is_active());
        resolving.clear_deferred_start();
        assert!(resolving.is_resolving());
    }

    #[test]
    fn private_reload_and_history_restore_stay_private_when_global_incognito_is_off() {
        use super::{Duration, PlaybackLoad, Start};

        let start = Start {
            position: Some(Duration::from_secs(42)),
            paused: false,
        };

        let reload = PlaybackLoad::Reload { start, private: true }.resolve(None, false, false);
        assert!(reload.private);
        assert!(!reload.merge_resume);
        assert!(!reload.resume_notice);
        assert_eq!(reload.start.position, start.position);
        assert_eq!(reload.start.paused, start.paused);

        let restore = PlaybackLoad::Restore { start, merge_resume: true, private: true }
            .resolve(None, false, false);
        assert!(restore.private);
        assert!(restore.merge_resume);
        assert!(!restore.resume_notice);

        for load in [reload, restore] {
            let failure = super::PlaybackSession::load_failed(
                super::RequestError::Retryable(String::new()),
                load.retry,
                load.start,
                load.private,
            );
            let super::PlaybackSession::Failed { retry, .. } = failure else {
                unreachable!()
            };
            let next = PlaybackLoad::New {
                start: Start::default(),
                merge_resume: true,
                private: false,
            }
            .resolve(retry, load.private, false);
            assert!(next.private);
            assert!(!next.resume_notice);
            assert_eq!(next.start.position, start.position);
        }

        let retry = PlaybackLoad::New {
            start: Start::default(),
            merge_resume: true,
            private: false,
        }
        .resolve(Some(start), true, false);
        assert!(retry.private);
        assert!(!retry.merge_resume);
        assert!(!retry.resume_notice);
        assert_eq!(retry.start.position, start.position);
        assert_eq!(retry.start.paused, start.paused);

        let switch = PlaybackLoad::AccountSwitch(start).resolve(None, true, false);
        assert!(switch.private);
        assert!(!switch.resume_notice);

        let refresh = PlaybackLoad::Refresh(start).resolve(None, true, false);
        assert!(refresh.private);
        assert!(!refresh.resume_notice);

        let standard =
            PlaybackLoad::New { start, merge_resume: true, private: false }.resolve(None, true, false);
        assert!(!standard.private);
        assert!(standard.merge_resume);
        assert!(standard.resume_notice);
    }

    #[test]
    fn playback_start_skips_short_saved_resume_positions() {
        use super::{Duration, NonZeroU32, NonZeroU64, PlaybackStart, StartPosition};
        use app_core::{
            VideoDetail, VideoPart,
            history::ResumePoint,
            links::{Bvid, VideoId, VideoLink},
        };

        let bvid = Bvid::parse("BV1B7411m7LV").unwrap();
        let cid = NonZeroU64::new(100).unwrap();
        let part = NonZeroU32::MIN;
        let detail = VideoDetail {
            supporter: app_core::SupporterAccess::Unspecified,
            bvid: bvid.clone(),
            aid: None,
            title: "Test".into(),
            description: String::new(),
            owner: String::new(),
            owner_id: None,
            owner_avatar: None,
            published_at: None,
            cover: None,
            stats: None,
            staff: Vec::new(),
            warning: None,
            parts: vec![VideoPart {
                cid,
                number: part,
                title: "P1".into(),
                duration: Some(Duration::from_secs(120)),
            }],
            collection: None,
            interactive: false,
            redirected_episode: None,
            playback: Ok(()),
        };
        let link = VideoLink { id: VideoId::Bv(bvid), part: None, start: None };

        for short in [Duration::from_millis(500), Duration::from_secs(4)] {
            let start =
                PlaybackStart::resolve(&detail, &link, Some(ResumePoint { cid, part, position: short }))
                    .unwrap();
            assert!(matches!(start.position, StartPosition::Beginning));
        }

        let resumed = PlaybackStart::resolve(
            &detail,
            &link,
            Some(ResumePoint { cid, part, position: Duration::from_secs(5) }),
        )
        .unwrap();
        assert!(matches!(resumed.position, StartPosition::Resume(pos) if pos == Duration::from_secs(5)));

        let explicit = VideoLink { start: Some(Duration::from_secs(2)), ..link };
        let linked = PlaybackStart::resolve(&detail, &explicit, None).unwrap();
        assert!(matches!(linked.position, StartPosition::Link(pos) if pos == Duration::from_secs(2)));
    }
}
