mod audio;
mod caption_drag;
mod captions;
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
mod picture;
mod popover;
mod recovery;
mod sequence;
pub(super) use sequence::Playlist;
mod session;
mod story;
mod time;
mod timeline;
mod transcript;

use std::{
    num::NonZeroU32,
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use app_core::{offline::Kind, streams::PlaybackAccess};
use media_core::{
    playback::{Mode, Picture},
    playlist::{EndBehavior, Order},
};
use mobile_client::{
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
use crate::policy::UiFamily;

#[derive(Default, Clone, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Status {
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
    dropped_frames: u64,
    candidate: u32,
    released: bool,
    error: Option<String>,
}

impl Status {
    fn output_ready(&self) -> bool {
        self.first_frame || self.audio_ready
    }

    fn playback_phase(&self) -> media_core::playback::Phase {
        use media_core::playback::Phase;
        match self.phase.as_str() {
            "ended" => Phase::Ended,
            "error" => Phase::Loading,
            _ if self.released => Phase::Paused,
            "loading" | "buffering" => Phase::Buffering,
            _ if self.playing => Phase::Playing,
            _ => Phase::Paused,
        }
    }

    fn is_audio_output_error(&self) -> bool {
        self.phase == "error" && self.error_category == "audio_output"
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
            Self::NeedsVideo => ("本集无法仅听音频，可播放视频或跳过本集".into(), "播放视频"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Video,
    Audio,
    Speed,
    Time,
    Markers,
    End,
    Order,
    Sound,
    Fit,
    Caption(captions::Panel),
    Comments(Option<Control>),
}

impl Menu {
    fn title(self) -> &'static str {
        match self {
            Self::Video => "画质与编码",
            Self::Audio => "音轨",
            Self::Speed => "播放速度",
            Self::Time => "时间与分享",
            Self::Markers => "片段标记",
            Self::End => "本次播放 · 播完后",
            Self::Order => "播放顺序",
            Self::Sound => "播放器音量",
            Self::Fit => "画面比例与方向",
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
enum MoreToolAction {
    Video,
    AudioOnly,
    Speed,
    Captions,
    Danmaku,
    Sound,
    Fit,
    EndBehavior,
    TimeShare,
    Markers,
    Timer,
    Statistics,
    Lock,
    ExitFullscreen,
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
    Expand,
    Fit,
    Picture,
    Background,
    Statistics,
    Timer,
    Rotate,
    Lock,
}

impl Tool {
    const ALL: [Tool; 23] = [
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
        Self::Expand,
        Self::Fit,
        Self::Picture,
        Self::Background,
        Self::Statistics,
        Self::Timer,
        Self::Rotate,
        Self::Lock,
    ];
}

const COMPACT_WIDTH: f32 = 540.;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Toolbar {
    compact: bool,
    tv: bool,
    phone: bool,
    small: bool,
    offline: bool,
    audio_only: bool,
    background_audio: bool,
    pip: bool,
    rotate: bool,
    full: bool,
    has_next: bool,
    wide: bool,
    has_episodes: bool,
    has_related: bool,
    has_comments: bool,
}

impl Toolbar {
    fn visible(self, tool: Tool) -> bool {
        match tool {
            Tool::Episodes => return self.full && self.has_episodes,
            Tool::Related => {
                return self.full && !self.phone && !self.has_episodes && self.has_related;
            }
            Tool::Comments => return self.full && !self.phone && self.has_comments,
            _ => {}
        }
        match tool {
            Tool::Play | Tool::More => true,
            Tool::Next => self.has_next && !self.phone && !self.compact,
            Tool::DanmakuList => self.full && !self.phone && (!self.offline || !self.audio_only),
            Tool::DanmakuSettings => self.wide && !self.phone && !self.audio_only,
            Tool::Expand => !self.tv || !self.full,
            Tool::Sound => !self.compact || self.audio_only,
            Tool::Rate => !self.compact || self.offline || self.audio_only || self.tv,
            Tool::Rewind | Tool::Forward => {
                !self.tv && !self.phone && !self.small && (self.full || self.audio_only)
            }
            Tool::Video => !self.offline,
            Tool::Danmaku => !self.audio_only,
            Tool::Subtitles => !self.audio_only && !self.compact,
            Tool::Picture => !self.tv && self.pip && !self.audio_only,
            Tool::Background => !self.tv && self.background_audio && self.audio_only,
            Tool::Rotate => !self.tv && self.rotate && self.full && !self.audio_only,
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

#[derive(Clone, Copy)]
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
    pause_by: Option<Instant>,
}

impl Transfer {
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
    volume: media_core::playback::Volume,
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
    pub opened_from_drawer: bool,
    pub returning: Option<Checkpoint>,
    pub drawer: Option<DrawerBookmark>,
}

type ExitCallback = Stored<Option<Rc<dyn Fn()>>>;

#[derive(Clone, Copy)]
pub(super) struct Player {
    shell: Shell,
    playlist: Playlist,
    replace: Stored<Rc<dyn Fn(mobile_client::catalog::Target)>>,
    detail: Stored<Arc<Detail>>,
    offline: Option<Kind>,
    mode: Signal<Mode>,
    catalog: Stored<Option<Playback>>,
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
    quality: Signal<String>,
    access: Signal<PlaybackAccess>,
    error: Signal<Option<PlaybackError>>,
    id: Stored<i64>,
    status: Signal<Status>,
    progress: Stored<Option<(u64, bool)>>,
    resume_check: Task,
    watch: Stored<Option<mobile_client::watch::Tracker>>,
    rates: Stored<Vec<u16>>,
    speed: Signal<f64>,
    picture: Signal<Picture>,
    source_aspect: Signal<f32>,
    hold: hold::Hold,
    video: ElementRef,
    pub part: Signal<NonZeroU32>,
    pub full: Signal<bool>,
    pub(in crate::features) theater: Signal<bool>,
    width: Signal<f32>,
    pub downloading: Signal<bool>,
    tools: Signal<bool>,
    lock: control_lock::ControlLock,
    controls_height: Signal<f32>,
    hide: Task,
    tool: Signal<Option<Tool>>,
    levels: crate::features::output::Levels,
    statistics: statistics::Statistics,
    sleep_menu: sleep_timer::Menu,
    time: time::Tools,
    pause_on_open: Stored<bool>,
    pending_seek: Stored<Option<PendingSeek>>,
    credits: credits::Credits,
    menu: Signal<Option<Menu>>,
    menu_labels: Stored<Vec<String>>,
    stream_actions: Stored<Vec<audio::Item>>,
    checked: Stored<usize>,
    item: Signal<usize>,
    triggers: popover::Triggers,
    menu_list: ElementRef,
    menu_reveal: Task,
    more_open: Signal<bool>,
    more_quick_actions: Signal<Vec<kit::player_chrome::QuickActionTile>>,
    more_quick_ids: Stored<Vec<MoreToolAction>>,
    more_entries: Signal<Vec<kit::player_chrome::ToolEntry>>,
    more_actions: Stored<Vec<Option<MoreToolAction>>>,
    more_focus: Signal<usize>,
    more_parent: Stored<Option<MoreToolAction>>,
    pub(in crate::features) inline_focused: Signal<bool>,
    pub(in crate::features) drawer: Signal<Option<FullscreenDrawerTab>>,
    exit_detail: ExitCallback,
    pub(in crate::features) compose: ExitCallback,
    pub(in crate::features) reactions: ExitCallback,
    danmaku: Signal<Comments>,
    hint: Signal<Option<String>>,
    clear_hint: Task,
    scrub: Signal<Option<u64>>,
    guide: timeline::Guide,
    story: story::Story,
}

impl Player {
    pub(super) fn drawer_bookmark(
        self,
        row: impl FnOnce(FullscreenDrawerTab) -> Option<usize>,
    ) -> Option<DrawerBookmark> {
        let tab = self.drawer.get_untracked()?;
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
            move || self.full.get() && (self.offline != Some(Kind::Audio) || queued),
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

    pub fn stage(self) -> View {
        let width = self.width;
        let height = signal(1.0_f32);
        let ctx = self.shell.ui_ctx;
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
                native("giligili.video")
                    .test_id("native-player")
                    .element_ref(&self.video)
                    .absolute()
                    .inset_0()
                    .prop("volume", move || {
                        if self.credits.muted.get() {
                            json!(0.)
                        } else {
                            json!(self.levels.volume.get().fraction())
                        }
                    })
                    .prop("windowBrightness", move || {
                        let override_level =
                            !ctx.get().is_tv() && !self.audio_only() && !self.shell.in_pip.get();
                        json!(if override_level {
                            self.levels.light.get().unwrap_or_default()
                        } else {
                            0
                        })
                    })
                    .prop("source", self.source)
                    .prop("pictureFit", move || json!(self.active_fit()))
                    .prop("pictureTransform", move || {
                        json!(self.active_picture().matrix())
                    })
                    .prop("overlay", self.layers.data)
                    .prop("subjects", self.layers.subjects.key)
                    .prop("danmaku", move || {
                        Value::Bool(
                            !self.audio_only()
                                && self.danmaku.get().enabled()
                                && !self.shell.in_pip.get()
                                && !self.showing_story(),
                        )
                    })
                    .prop("subtitles", move || {
                        Value::Bool(self.captions.active.get().is_some())
                    })
                    .prop("captionLayout", move || {
                        let shown = self.tools.get()
                            && self.drawer.get().is_none()
                            && !self.shell.in_pip.get()
                            && !self.showing_story();
                        let top = if !shown {
                            self.hold.reserved()
                        } else if self.full.get() {
                            64.
                        } else {
                            51.
                        };
                        let bottom = if shown {
                            (self.controls_height.get() - 26.).max(0.)
                        } else {
                            0.
                        };
                        let h = height.get().max(1.);
                        let position = self.captions.position.get();
                        let custom = self.caption_preview.get()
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
                    .on_native_event(move |e: &NativeEvent| self.status(e)),
            )
            .child(when(
                move || self.audio_only(),
                move || self.audio_artwork(height),
            ))
            .child(when(
                move || !self.shell.in_pip.get() && !self.showing_story(),
                move || {
                    when(self.lock.active, move || {
                        self.lock.layer(self.shell, move || self.set_locked(false))
                    })
                    .otherwise(move || match self.shell.family {
                        UiFamily::Phone => self.phone(height),
                        UiFamily::LargeScreen => self.large_screen(height),
                    })
                },
            ))
    }

    pub(super) fn menu_open(self) -> bool {
        (self.triggers.settings.get()
            || self.menu.get().is_some()
            || self.more_open.get()
            || self.drawer.get().is_some()
            || self.statistics.visible.get()
            || self.sleep_menu.showing())
            && !self.shell.in_pip.get()
    }

    pub(super) fn sleep_layer(self) -> impl IntoElement {
        self.sleep_menu
            .layer(move |message| self.timer_done(message))
    }

    pub(super) fn menu_layer(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        dynamic(move || {
            if self.shell.in_pip.get() {
                return None;
            }
            if self.triggers.settings.get() {
                let before = stored(self.shell.preferences.with_untracked(|p| p.danmaku.clone()));
                return Some(view().absolute().inset_0().child(super::settings::page_for(
                    self.shell,
                    None,
                    move || {
                        let after = self.shell.preferences.with_untracked(|p| p.danmaku.clone());
                        if before.get() != after {
                            self.edit_comment(|p| p.apply_defaults(&before.get(), after));
                        }
                        self.triggers.settings.set(false);
                        self.reveal();
                    },
                )));
            }
            if self.statistics.visible.get() {
                return Some(
                    self.statistics
                        .panel(ctx, self.audio_only(), move || self.hide_statistics()),
                );
            }
            if self.more_open.get() {
                return Some(kit::player_chrome::tools_menu(
                    ctx,
                    "更多播放工具",
                    self.use_popover().then_some(self.triggers.more),
                    self.more_quick_actions,
                    self.more_entries,
                    self.more_focus,
                    move || self.close_more_tools(),
                    move |index| self.choose_more_quick(index),
                    move |index| self.choose_more_tool(index),
                ));
            }
            let menu = self.menu.get()?;
            if menu == Menu::Time
                && let Some(layer) = self.time_overlay()
            {
                return Some(layer);
            }
            let tool = self.popover_tool(menu);
            Some(untracked(|| self.popup_sheet(menu, tool)))
        })
    }
}

/// Both TV top title bar and bottom HUD hide whenever any fullscreen overlay/drawer is open.
pub(super) const fn tv_overlay_visible(tools_visible: bool, overlay_open: bool) -> bool {
    tools_visible && !overlay_open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tv_fullscreen_hides_both_bars_when_drawer_open() {
        assert!(tv_overlay_visible(true, false));
        assert!(!tv_overlay_visible(true, true));
        assert!(!tv_overlay_visible(false, false));
        assert!(!tv_overlay_visible(false, true));
    }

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
        assert_eq!(bar.step(Some(Tool::Episodes), true), Some(Tool::Danmaku));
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
        assert_eq!(count, 10);
        assert_eq!(
            tv_full.step(Some(Tool::Comments), true),
            Some(Tool::DanmakuList)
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
        assert!(
            !Toolbar {
                phone: true,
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
    fn phone_inline_toolbar_has_minimal_five_bottom_controls_plus_more() {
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
        assert!(phone.visible(Tool::Expand));
        assert!(phone.visible(Tool::More));
        assert!(!phone.visible(Tool::Rate));
        assert!(!phone.visible(Tool::Subtitles));
        assert!(phone.visible(Tool::Picture));
        assert!(!phone.visible(Tool::Rewind));
        assert!(!phone.visible(Tool::Forward));
        assert!(!phone.visible(Tool::Fit));
        assert!(!phone.visible(Tool::Statistics));
        assert!(!phone.visible(Tool::Timer));
        assert!(!phone.visible(Tool::Lock));
    }

    #[test]
    fn keyboard_skips_hidden_controls_on_tablet_and_phone_fullscreen() {
        use Tool::*;
        let tablet_full = Toolbar {
            full: true,
            rotate: true,
            ..Toolbar::default()
        };
        assert_eq!(tablet_full.step(Some(Expand), true), Some(Rotate));
        assert_eq!(tablet_full.step(Some(Rotate), true), Some(Lock));
        assert_eq!(tablet_full.step(None, false), Some(Lock));

        let audio = Toolbar {
            offline: true,
            audio_only: true,
            pip: true,
            background_audio: true,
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
        assert!(!audio.visible(Danmaku));
        assert!(!audio.visible(Picture));
        assert!(audio.visible(Background));
    }

    #[test]
    fn audio_output_error_is_detected_and_formats_actionable_notice() {
        let status = Status {
            phase: "error".into(),
            error_category: "audio_output".into(),
            error: Some("音频输出设备暂不可用，请检查输出设备后重试。".into()),
            ..Status::default()
        };
        assert!(status.is_audio_output_error());
        let (msg, action) = PlaybackError::AudioOutput(status.error.unwrap()).notice();
        assert!(msg.contains("音频输出设备"));
        assert_eq!(action, "重试");
    }
}
