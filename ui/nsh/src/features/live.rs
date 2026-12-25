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
struct Status {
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

impl Status {
    fn is_audio_output_error(&self) -> bool {
        self.phase == "error" && self.error_category == "audio_output"
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Setting {
    Automatic,
    Volume(u16),
    Quality(u32),
    Format(Transport, usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MoreAction {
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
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
    error: Signal<Option<String>>,
    loading: Signal<bool>,
    playback: Stored<Option<Playback>>,
    title: Signal<String>,
    info: Signal<String>,
    active: Signal<Option<Transport>>,
    line: Stored<usize>,
    alternate: Stored<bool>,
    quality: Signal<String>,
    full: Signal<bool>,
    chat: chat::Chat,
    hint: Signal<String>,
    clear_hint: Task,
    levels: Levels,
    statistics: statistics::Statistics,
    sleep_menu: sleep_timer::Menu,
    pause_on_open: Stored<bool>,
    status: Signal<Status>,
    video: ElementRef,
    source: Signal<Value>,
    tools: Memo<Vec<Tool>>,
    focus: Signal<Tool>,
    lock: control_lock::ControlLock,
    visible: Signal<bool>,
    hide: Task,
    menu: Signal<bool>,
    menu_title: Signal<SharedString>,
    quality_button: ElementRef,
    volume_button: ElementRef,
    more_button: ElementRef,
    menu_rows: Stored<Vec<(String, String, bool)>>,
    menu_focus: Signal<usize>,
    menu_list: ElementRef,
    settings: Stored<Vec<Setting>>,
    more_open: Signal<bool>,
    more_entries: Signal<Vec<ToolEntry>>,
    more_actions: Stored<Vec<Option<MoreAction>>>,
    more_focus: Signal<usize>,
    more_parent: Stored<Option<MoreAction>>,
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
        error: signal(None),
        loading: signal(true),
        playback: stored(None),
        title: signal("直播间".into()),
        info: signal(String::new()),
        active: signal(None),
        line: stored(0),
        alternate: stored(false),
        quality: signal("画质".into()),
        full: signal(false),
        chat: chat::Chat::new(shell),
        hint: signal(String::new()),
        clear_hint: Task::new(),
        levels: Levels::new(saved.muted, None, None),
        statistics: statistics::Statistics::new(shell),
        sleep_menu: sleep_timer::Menu::new(shell, false),
        pause_on_open: stored(false),
        status: signal(Status::default()),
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
        menu: signal(false),
        quality_button: element_ref(),
        volume_button: element_ref(),
        more_button: element_ref(),
        menu_title: signal(SharedString::from("画质与线路")),
        menu_rows: stored(Vec::new()),
        menu_focus: signal(0),
        menu_list: element_ref(),
        settings: stored(vec![]),
        more_open: signal(false),
        more_entries: signal(Vec::new()),
        more_actions: stored(Vec::new()),
        more_focus: signal(0),
        more_parent: stored(None),
    };
    shell.sleep.bind(move |_| r.pause_for_timer());
    effect(move || {
        if !r.menu.get() {
            r.more_parent.replace(None);
        }
    });
    effect(move || {
        if !shell.can_rotate.get() && r.focus.get_untracked() == Tool::Rotate {
            r.focus.set(Tool::Play);
        }
    });
    effect(move || {
        if r.lock.active.get() && (r.error.with(Option::is_some) || shell.in_pip.get()) {
            untracked(|| r.set_locked(false));
        }
    });
    effect(move || {
        if (lifecycle() == Lifecycle::Background || shell.in_pip.get()) && r.more_open.get() {
            r.more_open.set(false);
        }
    });
    spawn(async move {
        host_post("giligili.fullscreen", Value::Bool(true));
        r.load(saved.autoplay);
    });
    // Register departure cleanup unconditionally (fixes non-incoming / tvOS leak).
    on_leave(Rc::new(move || r.leave()));
    on_back_press(move || {
        r.back();
        true
    });
    on_host_event("giligili.shortcut", move |event| {
        use ui_model::shortcuts::Shortcut;
        if shell.in_pip.get_untracked()
            || r.sleep_menu.active()
            || r.menu.get_untracked()
            || r.more_open.get_untracked()
            || r.chat.reading.get_untracked()
            || lifecycle() == Lifecycle::Background
        {
            return;
        }
        let Some(key) = event.as_str() else { return };
        let action = shell
            .preferences
            .with_untracked(|p| p.shortcuts.resolve(key));
        if r.lock.active.get_untracked() && !action.is_some_and(Shortcut::allowed_while_locked) {
            r.lock.reveal();
            return;
        }
        match action {
            Some(Shortcut::Stats) if r.statistics.visible.get_untracked() => r.back(),
            _ if r.statistics.visible.get_untracked() => {}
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
            r.key(step_key(
                key,
                !r.menu.get_untracked()
                    && !r.more_open.get_untracked()
                    && !r.chat.reading.get_untracked()
                    && !r.statistics.visible.get_untracked()
                    && !r.sleep_menu.active(),
            ));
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
    fn pause_for_timer(self) {
        self.sleep_menu.dismiss();
        self.set_locked(false);
        self.stall.cancel();
        if self.status.with_untracked(|s| s.id == 0) {
            self.pause_on_open.replace(true);
        } else {
            self.request.cancel();
            self.policy.with(QualityState::cancel_downgrade);
            self.video.command("pause", Value::Null);
        }
        self.notify("定时结束，已暂停".into());
        self.reveal();
    }

    fn timer_done(self, message: Option<String>) {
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
        self.statistics.close();
        self.more_open.set(false);
        self.levels.clear();
        self.stall.cancel();
        self.policy.with(QualityState::cancel_downgrade);
        let policy = self.policy.with(|state| state.committed());
        self.hide.cancel();
        self.clear_hint.cancel();
        self.hint.set(String::new());
        self.visible.set(true);
        self.error.set(None);
        self.loading.set(true);
        self.alternate.replace(false);
        self.status.set(Status::default());
        self.source.set(Value::Null);
        self.playback.replace(None);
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
            move |result| {
                self.loading.set(false);
                match result {
                    Err(e) => {
                        log::warn!("live room unavailable ({})", e.diagnostic());
                        self.error.set(Some(describe(&e)));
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
                            self.error.set(Some("主播暂未开播".into()));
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
                        let format = self
                            .active
                            .get_untracked()
                            .filter(|v| catalog.transports().contains(v))
                            .or_else(|| catalog.preferred(shell.flv));
                        self.playback.replace(Some(catalog));
                        match format {
                            Some(format) => self.start(format, 0, play),
                            None => self
                                .error
                                .set(Some("该画质没有适合此设备的直播线路".into())),
                        }
                    }
                }
            },
        );
    }

    fn lower_quality(self, id: i64) {
        let shell = self.shell;
        if self.menu.get_untracked()
            || self.more_open.get_untracked()
            || shell.in_pip.get_untracked()
            || !self
                .status
                .with_untracked(|s| s.id == id && s.requested && !s.playing)
        {
            return;
        }
        let Some(next) = self.playback.with(|catalog| {
            let stream = catalog.as_ref()?;
            self.policy.with(|state| state.begin_downgrade(id, stream))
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
                let allow_commit = !self.menu.get_untracked()
                    && !self.more_open.get_untracked()
                    && !shell.in_pip.get_untracked()
                    && self.status.with_untracked(|s| s.id == id && s.requested);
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
                self.playback.replace(Some(stream));
                self.alternate.replace(false);
                self.start(format, 0, true);
            },
        );
    }

    fn start(self, format: Transport, line: usize, play: bool) {
        self.stall.cancel();
        self.policy.with(QualityState::cancel_downgrade);
        let source = self
            .playback
            .with(|catalog| catalog.as_ref()?.source(format).ok()?.prefer_line(line));
        let Some(source) = source else {
            self.error.set(Some("当前线路暂时不可用".into()));
            return;
        };
        let shell = self.shell;
        let id = shell.next_session();
        let play = !self.pause_on_open.replace(false) && play;
        self.statistics.close();
        self.active.set(Some(format));
        self.line.replace(line);
        self.error.set(None);
        self.status.set(Status {
            id,
            phase: if play { "loading" } else { "paused" }.into(),
            requested: play,
            ..Status::default()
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
                self.status.with_untracked(|s| s.id),
                false,
                |_| Default::default(),
            );
            return;
        }
        if event.name.as_ref() != "status" {
            return;
        }
        let Ok(next) = serde_json::from_value::<Status>(event.data.clone()) else {
            return;
        };
        let old = self.status.get_untracked();
        if next.id == 0 || next.id != old.id {
            return;
        }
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
                next.phase,
                next.playing
            );
        }
        if next.phase == "error" {
            // `audio_output` skips decoder downgrade and HLS->FLV alternate retries!
            if next.is_audio_output_error() {
                self.stall.cancel();
                let msg = next
                    .error
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| AUDIO_OUTPUT_FALLBACK.to_owned());
                self.error.set(Some(msg));
                self.status.set(next);
                self.reveal();
                return;
            }
            if next.error_category == "decoder"
                && !self.shell.in_pip.get_untracked()
                && !self.menu.get_untracked()
                && let Some(lower) = self.playback.with(|p| {
                    self.policy
                        .with(|state| state.committed().lower(p.as_ref()?))
                })
            {
                self.policy.with(|state| state.set(lower));
                self.load(true);
                self.notify("无法解码，正在尝试较低画质".into());
                return;
            }
            let alternate = self.shell.flv
                && self.active.get_untracked() == Some(Transport::Hls)
                && !self.alternate.get()
                && self.playback.with(|p| {
                    p.as_ref()
                        .is_some_and(|p| p.transports().contains(&Transport::Flv))
                });
            if alternate && !self.shell.in_pip.get_untracked() {
                self.alternate.replace(true);
                self.start(Transport::Flv, 0, old.requested);
                return;
            }
            self.error.set(Some(
                next.error
                    .clone()
                    .unwrap_or_else(|| "直播加载失败，请切换线路".into()),
            ));
        }
        if next.phase == "ended" {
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
            && next.phase == "buffering"
            && !self.menu.get_untracked()
            && !self.more_open.get_untracked()
            && !self.shell.in_pip.get_untracked()
            && let Some(delay) = self.policy.with(|state| state.grace(Instant::now()))
        {
            let id = next.id;
            self.stall.start(async move {
                timer(delay).await;
                self.lower_quality(id);
            });
        }
        self.status.set(next);
        if changed {
            self.reveal();
        }
    }

    fn wheel(self, event: &WheelEvent) {
        if self.statistics.visible.get_untracked()
            || self.sleep_menu.active()
            || self.shell.in_pip.get_untracked()
            || self.menu.get_untracked()
            || self.more_open.get_untracked()
            || self.chat.reading.get_untracked()
            || !self
                .status
                .with_untracked(|s| s.first_frame && s.foreground && s.phase != "error")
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
        title: &'static str,
        rows: Vec<(String, String, bool)>,
        settings: Vec<Setting>,
    ) {
        let initial = rows.iter().position(|r| r.2).unwrap_or(0);
        self.menu_title.set(SharedString::from(title));
        self.menu_rows.replace(rows);
        self.settings.replace(settings);
        self.menu_focus.set(initial);
        self.more_open.set(false);
        self.levels.clear();
        self.hide.cancel();
        if self.use_popover() {
            self.visible.set(true);
        }
        self.menu.set(true);
    }

    fn show_sound(self) {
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
        self.open_menu(title, rows, settings);
    }

    fn show_picker(self) {
        let mut settings = vec![];
        let mut rows = vec![];
        self.playback.with(|catalog| {
            if let Some(catalog) = catalog {
                let committed = self.policy.with(|state| state.committed());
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
                            self.active.get_untracked() == Some(format) && self.line.get() == line,
                        ));
                    }
                }
            }
        });
        if rows.is_empty() {
            self.notify("暂时没有可切换的画质或线路".into());
            return;
        }
        self.open_menu("画质与线路", rows, settings);
    }

    fn open_more_tools(self) {
        let shell = self.shell;
        self.hide.cancel();
        self.levels.clear();
        self.menu.set(false);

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
        let first = self
            .more_parent
            .replace(None)
            .and_then(|parent| actions.iter().position(|action| *action == Some(parent)))
            .or_else(|| entries.iter().position(ToolEntry::is_focusable))
            .unwrap_or(0);
        self.more_actions.replace(actions);
        self.more_entries.set(entries);
        self.more_focus.set(first);
        if self.use_popover() {
            self.visible.set(true);
        }
        self.more_open.set(true);
    }

    fn choose_more(self, index: usize) {
        let Some(Some(action)) = self.more_actions.with(|a| a.get(index).copied()) else {
            return;
        };
        self.more_open.set(false);
        self.run_more_action(action);
    }

    fn run_more_action(self, action: MoreAction) {
        match action {
            MoreAction::Navigate(t) => self.activate(t),
            MoreAction::Quality => self.show_picker(),
            MoreAction::Sound => self.show_sound(),
            MoreAction::ChatToggle => self.activate(Tool::Chat),
            MoreAction::ChatTranscript => self.chat.open(),
            MoreAction::Refresh => self.activate(Tool::Refresh),
            MoreAction::Statistics => self.activate(Tool::Statistics),
            MoreAction::Timer => self.activate(Tool::Timer),
            MoreAction::Picture => self.activate(Tool::Picture),
            MoreAction::Lock => self.activate(Tool::Lock),
        }
        if self.shell.family == UiFamily::LargeScreen && self.menu.get_untracked() {
            self.more_parent.replace(Some(action));
        }
    }

    fn choose(self, index: usize) {
        let Some(setting) = self.settings.with(|s| s.get(index).copied()) else {
            return;
        };
        self.menu.set(false);
        let play = self
            .status
            .with_untracked(|s| s.requested || s.phase == "error");
        match setting {
            Setting::Volume(level) => {
                self.levels.set_level(level);
                self.levels.flash_volume();
                self.reveal();
            }
            Setting::Automatic => {
                self.policy
                    .with(|state| state.set(live::Quality::default()));
                self.active.set(None);
                self.load(play);
            }
            Setting::Quality(q) => {
                self.policy.with(|state| state.set(live::Quality::fixed(q)));
                self.load(play);
            }
            Setting::Format(format, line) => {
                self.request.cancel();
                if let Some(q) = self.playback.with(|p| p.as_ref().map(Playback::quality)) {
                    self.policy.with(|state| state.set(live::Quality::fixed(q)));
                }
                self.alternate.replace(true);
                self.start(format, line, play);
            }
        }
    }

    fn set_locked(self, locked: bool) {
        if self.lock.active.get_untracked() == locked {
            return;
        }
        self.hide.cancel();
        self.levels.clear();
        self.more_open.set(false);
        self.focus.set(Tool::Play);
        self.visible.set(false);
        self.lock.set(locked);
        if !locked {
            self.reveal();
        }
    }

    fn reveal(self) {
        if self.lock.active.get_untracked() {
            return;
        }
        self.hide.cancel();
        self.visible.set(true);
        if self.status.with_untracked(|s| s.playing)
            && !self.menu.get_untracked()
            && !self.more_open.get_untracked()
            && !self.statistics.visible.get_untracked()
            && !self.sleep_menu.active()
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
        if self.lock.active.get_untracked() {
            self.set_locked(false);
        } else if self.sleep_menu.active() {
            self.sleep_menu.back(|message| self.timer_done(message));
        } else if self.statistics.visible.get_untracked() {
            self.statistics.close();
            self.reveal();
        } else if self.chat.close_popup() {
            self.reveal();
        } else if self.chat.reading.get_untracked() {
            self.chat.reading.set(false);
            self.reveal();
        } else if self.more_open.get_untracked() {
            self.more_open.set(false);
            self.reveal();
        } else if self.menu.get_untracked() {
            if self.more_parent.get().is_some() {
                self.open_more_tools();
            } else {
                self.menu.set(false);
                self.reveal();
            }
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

    /// Explicitly stop the native decoder, clear `source` to `Null`, and cancel tasks on exit.
    fn leave(self) {
        self.request.cancel();
        self.policy.with(QualityState::cancel_downgrade);
        self.stall.cancel();
        self.hide.cancel();
        self.clear_hint.cancel();
        self.chat.room.set(None);
        self.statistics.close();
        self.sleep_menu.dismiss();
        self.levels.clear();
        self.more_open.set(false);
        self.menu.set(false);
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
            Tool::Lock => self.set_locked(!self.lock.active.get_untracked()),
            Tool::Previous => self.change.with(|change| change(false)),
            Tool::Next => self.change.with(|change| change(true)),
            Tool::Play
                if self.error.get_untracked().is_some()
                    || self.status.with_untracked(|s| s.phase == "ended") =>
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
            Tool::Quality => self.show_picker(),
            Tool::More => self.open_more_tools(),
            Tool::Timer => {
                self.hide.cancel();
                self.levels.clear();
                self.sleep_menu.show();
            }
            Tool::Statistics => {
                if self.status.with_untracked(|s| s.id == 0) {
                    self.notify("正在获取片源".into());
                    return;
                }
                self.hide.cancel();
                self.levels.clear();
                self.statistics.open(self.video);
            }
            Tool::Refresh => self.load(true),
            Tool::Chat => {
                self.chat.enabled.update(|enabled| *enabled = !*enabled);
            }
            Tool::Picture if !self.status.with_untracked(|s| s.playing && s.first_frame) => {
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
        if self.lock.intercept(key, || self.set_locked(false)) {
            return;
        }
        if self.sleep_menu.active() {
            self.sleep_menu.key(key, |message| self.timer_done(message));
            return;
        }
        if self.statistics.visible.get_untracked() {
            self.statistics.key(key, move || self.back());
            return;
        }
        if self.chat.reading.get_untracked() {
            if key == "back" && self.chat.close_popup() {
                return;
            }
            self.chat.key(key);
            if !self.chat.reading.get_untracked() {
                self.reveal();
            }
            return;
        }
        if self.more_open.get_untracked() {
            let entries = self.more_entries.get_untracked();
            more_tools_key(
                key,
                &entries,
                self.more_focus,
                || {
                    self.more_open.set(false);
                    self.reveal();
                },
                |i| self.choose_more(i),
            );
            return;
        }
        if self.menu.get_untracked() {
            if (self.use_popover() || !self.shell.tv) && self.volume_menu() {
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
            return;
        }
        match key {
            "back" => self.back(),
            "menu" if self.visible.get_untracked() && self.focus.get_untracked() == Tool::Sound => {
                self.show_sound()
            }
            "menu" => self.open_more_tools(),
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
            "play" if self.error.get_untracked().is_some() => self.load(true),
            "play" | "pause" => self.video.command(key, Value::Null),
            _ => {}
        }
    }

    fn status_message(self) -> String {
        if self.loading.get() {
            return "正在打开直播间…".into();
        }
        let hint = self.hint.get();
        if !hint.is_empty() {
            return hint;
        }
        self.status.with(|s| match s.phase.as_str() {
            "paused" => "已暂停，继续播放将回到直播".into(),
            "ended" => "直播已结束".into(),
            "buffering" => "正在缓冲…".into(),
            _ if !s.first_frame && s.retries > 0 => {
                format!("正在连接备用线路 · 第 {} 次", s.retries)
            }
            _ if !s.first_frame && self.active.get() == Some(Transport::Flv) => {
                "正在连接 FLV 直播…".into()
            }
            _ if !s.first_frame => "正在连接直播…".into(),
            _ => String::new(),
        })
    }

    fn control(self, tool: Tool) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.focus.get() == tool && !self.menu.get() && !self.more_open.get();
        let press = move || {
            self.shell.note_touch_input();
            self.focus.set(tool);
            if self.use_popover()
                && ((tool == Tool::Sound && self.menu.get_untracked() && self.volume_menu())
                    || (tool == Tool::More && self.more_open.get_untracked())
                    || (tool == Tool::Quality && self.menu.get_untracked() && !self.volume_menu()))
            {
                self.back();
                return;
            }
            if tool == Tool::Sound && !self.shell.tv {
                self.show_sound();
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
                move || self.more_open.get(),
                press,
            )
            .element_ref(&self.more_button)
            .test_id("live-more")
            .into_element(),
            Tool::Play => {
                let playing = computed(move || {
                    self.status.with(|s| s.requested && s.phase != "ended")
                        && self.error.get().is_none()
                });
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

    fn menu_sheet(self) -> View {
        let ctx = self.shell.ui_ctx;
        let title = self.menu_title.get_untracked();
        let rows = self.menu_rows;
        let popup = self.use_popover();
        let volume = self.volume_menu();
        if (popup || !self.shell.tv) && volume {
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
                return self.menu_popover(title, self.volume_button, 2, slider);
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
                move || self.activate(Tool::Sound),
            ));
            return if popup {
                self.menu_popover(title, self.volume_button, 3, body)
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
                    move || self.choose(at.index()),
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
            self.menu_popover(title, self.quality_button, rows.with(|r| r.len()) + 1, body)
        } else {
            let mut config = SheetConfig::new("live-options", title).translucent();
            if self.more_parent.get().is_some() {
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
        self.active.set(None);
        self.load(true);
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
        self.shell.tv
            || self.full.get()
            || self.shell.in_pip.get()
            || self.lock.active.get()
            || (!self.split() && self.shell.ui_ctx.get().safe_height() < 420.)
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
                            when(self.lock.active, move || {
                                self.lock.layer(self.shell, move || self.set_locked(false))
                            })
                            .otherwise(move || self.chrome())
                        },
                    )),
            )
            .child(when(
                move || !self.expanded() && !self.lock.active.get(),
                move || self.chat.panel(self, false),
            ))
            .child(when(
                move || !self.shell.in_pip.get() && !self.lock.active.get(),
                move || {
                    view()
                        .absolute()
                        .inset_0()
                        .pointer_events(PointerEvents::BoxNone)
                        .child(dynamic(move || {
                            self.more_open.get().then(|| {
                                tools_menu(
                                    ctx,
                                    "直播工具",
                                    self.use_popover().then_some(self.more_button),
                                    signal(Vec::new()),
                                    self.more_entries,
                                    self.more_focus,
                                    move || {
                                        self.more_open.set(false);
                                        self.reveal();
                                    },
                                    |_| {},
                                    move |i| self.choose_more(i),
                                )
                            })
                        }))
                        .child(dynamic(move || self.menu.get().then(|| self.menu_sheet())))
                        .child(when(self.chat.reading, move || {
                            if self.shell.tv {
                                self.chat.transcript(ctx)
                            } else {
                                self.chat.panel(self, true)
                            }
                        }))
                        .child(
                            self.sleep_menu
                                .layer(move |message| self.timer_done(message)),
                        )
                        .child(when(self.statistics.visible, move || {
                            self.statistics.panel(ctx, false, move || self.back())
                        }))
                },
            ))
    }

    fn stream_info(self) -> Text {
        let ctx = self.shell.ui_ctx;
        text(move || {
            self.active.get().map_or_else(String::new, |format| {
                self.status.with(|s| {
                    if s.width > 0 && s.height > 0 {
                        format!("{} · {} × {}", format_label(format), s.width, s.height)
                    } else {
                        format_label(format).to_owned()
                    }
                })
            })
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
                    .on_press(move |e: &PressEvent| {
                        self.shell.note_touch_input();
                        if e.clicks == 2 {
                            self.activate(Tool::Play);
                        } else if self.visible.get_untracked()
                            && self.status.with_untracked(|s| s.playing)
                        {
                            self.hide.cancel();
                            self.visible.set(false);
                        } else {
                            self.reveal();
                        }
                    })
                    .child(when(
                        move || self.error.with(Option::is_none) && !message.get().is_empty(),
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
            // Actionable error overlay (including `audio_output` error with manual Retry CTA).
            .child(dynamic(move || {
                let err = self.error.get()?;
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
                        && !self.menu.get()
                        && !self.more_open.get()
                        && !self.chat.reading.get()
                },
                move || self.chat.preview(ctx, self.visible),
            ))
            .child(when(
                move || {
                    self.visible.get()
                        && (self.use_popover() || (!self.menu.get() && !self.more_open.get()))
                        && !self.chat.reading.get()
                        && !self.statistics.visible.get()
                        && !self.sleep_menu.showing()
                },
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
                                            move || self.status.with(|s| s.playing),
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
        let audio_err = Status {
            phase: "error".into(),
            error_category: "audio_output".into(),
            error: Some(AUDIO_OUTPUT_FALLBACK.into()),
            ..Status::default()
        };
        assert!(audio_err.is_audio_output_error());

        let decoder_err = Status {
            phase: "error".into(),
            error_category: "decoder".into(),
            ..Status::default()
        };
        assert!(!decoder_err.is_audio_output_error());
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
}
