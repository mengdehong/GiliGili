mod chat;
mod input;
mod messages;
#[cfg(target_os = "linux")]
mod notification;
mod render;

use app_core::accounts::PlaybackAccount;
use std::{num::NonZeroU64, time::Duration};

use app_core::{
    RequestError,
    accounts::Purpose,
    links::LinkTarget,
    streams::{LiveRoom, LiveRoomInfo},
};
use gpui_kit::{
    Context, Entity, EventEmitter, FocusHandle, ScrollHandle, Subscription, Task, Window,
    component::input::Input, div, prelude::*, px, rgb,
};
use media_core::playback::{PictureFit, VideoOptions};

use crate::{
    MainView,
    account_view::AccountChanges,
    detail::{
        VideoFrame,
        input::{FullscreenMode, PressedKeys},
        pip::PlayerWindow,
    },
    media_session::{self, Command as MediaCommand},
    preferences::media::{MediaChange, MediaPrefs},
    shutdown,
    ui::{self, Palette},
    volume_control,
};
use media_core::playback::{Command, Phase, Player, Status, Update};

use self::{chat::Chat, messages::Messages};

const RECONNECT_LIMIT: u8 = 2;

pub fn room_from_url(url: &url::Url) -> Option<NonZeroU64> {
    if url.host_str()? != "live.bilibili.com" {
        return None;
    }
    let room = url.path().trim_matches('/');
    room.strip_prefix("blanc/").unwrap_or(room).parse().ok()
}

enum State {
    Idle,
    Loading {
        paused: bool,
        retry: u8,
        _task: Task<()>,
    },
    Active(Active),
    Offline,
    Failed(RequestError),
    Dismissed,
}

struct Active {
    player: Box<dyn Player>,
    media_track: media_session::Track,
    status: Status,
    paused: bool,
    _updates: Task<()>,
}

struct AvailableStreams {
    quality: u32,
    qualities: Vec<(u32, String)>,
    hosts: Vec<String>,
}

#[derive(Default)]
enum CdnChoice {
    #[default]
    Default,
    Automatic,
    Host(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Stream,
    Picture,
    Display,
    Timer,
    Info,
    Share,
}

pub struct LiveView {
    room: NonZeroU64,
    info: Option<LiveRoomInfo>,
    state: State,
    focus: FocusHandle,
    scroll: ScrollHandle,
    frame: Entity<VideoFrame>,
    player_window: PlayerWindow<Self>,
    fullscreen: Option<FullscreenMode>,
    pressed_keys: PressedKeys,
    controls_locked: bool,
    controls_visible: bool,
    controls_hovered: bool,
    controls_timer: Option<Task<()>>,
    long_controls: bool,
    fullscreen_button_focus: FocusHandle,
    fullscreen_focus: Option<FocusHandle>,
    hint: crate::ui::player::Hint,
    volume_input: volume_control::VolumeInput,
    screenshot: Option<Task<()>>,
    fit: PictureFit,
    streams: Option<AvailableStreams>,
    quality: Option<u32>,
    cdn: CdnChoice,
    audio_only: bool,
    panel: Option<Panel>,
    feedback: Option<String>,
    messages: Messages,
    chat: Chat,
    #[cfg(target_os = "linux")]
    media_notification: Option<async_channel::Sender<()>>,
    prefs: MediaPrefs,
    accounts: LiveAccounts,
    volume_slider: Entity<gpui_kit::component::slider::SliderState>,
    palette: Palette,
    width: f32,
    height: f32,
    chat_width: Option<f32>,
    timer: Entity<shutdown::Timer>,
    _volume_events: Subscription,
    _timer_events: Subscription,
    _input_events: [Subscription; 2],
}

#[derive(Clone, Copy)]
struct LiveAccounts {
    main: u64,
    playback: u64,
    history: u64,
}

impl LiveAccounts {
    fn current(cx: &gpui_kit::App) -> Self {
        Self {
            main: AccountChanges::revision(cx, Purpose::Main),
            playback: AccountChanges::revision(cx, Purpose::Playback),
            history: AccountChanges::revision(cx, Purpose::History),
        }
    }
}

impl EventEmitter<MediaChange> for LiveView {}

impl LiveView {
    pub fn new(
        room: NonZeroU64,
        prefs: MediaPrefs,
        timer: Entity<shutdown::Timer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (volume_slider, volume_events) =
            volume_control::attach(prefs.volume, window, cx, Self::adjust_volume);
        let timer_events = cx.observe(&timer, |_, _, cx| cx.notify());
        let focus = cx.focus_handle().tab_stop(true);
        let input_events = [
            cx.on_blur(&focus, window, |view, _, _| view.player_focus_lost()),
            cx.observe_window_activation(window, |view, window, _| {
                if !window.is_window_active() {
                    view.player_focus_lost();
                }
            }),
        ];
        Self {
            room,
            info: None,
            state: State::Idle,
            focus,
            scroll: ScrollHandle::new(),
            frame: cx.new(|_| VideoFrame::default()),
            player_window: PlayerWindow::default(),
            fullscreen: None,
            pressed_keys: PressedKeys::default(),
            controls_locked: false,
            controls_visible: false,
            controls_hovered: false,
            controls_timer: None,
            long_controls: false,
            fullscreen_button_focus: cx.focus_handle().tab_stop(true),
            fullscreen_focus: None,
            hint: Default::default(),
            volume_input: volume_control::VolumeInput::default(),
            screenshot: None,
            fit: PictureFit::Auto,
            streams: None,
            quality: None,
            cdn: CdnChoice::Default,
            audio_only: false,
            panel: None,
            feedback: None,
            messages: Messages::default(),
            chat: Chat::new(window, cx),
            #[cfg(target_os = "linux")]
            media_notification: None,
            prefs,
            accounts: LiveAccounts::current(cx),
            volume_slider,
            palette: Palette::LIGHT,
            width: f32::from(window.viewport_size().width),
            height: f32::from(window.viewport_size().height),
            chat_width: None,
            timer,
            _volume_events: volume_events,
            _timer_events: timer_events,
            _input_events: input_events,
        }
    }

    fn player_focus_lost(&mut self) {
        if !self.player_window.in_pip() {
            self.pressed_keys.clear();
        }
    }

    pub fn activate(&mut self, prefs: MediaPrefs, window: &mut Window, cx: &mut Context<Self>) {
        self.prefs = prefs;
        self.accounts = LiveAccounts::current(cx);
        self.volume_slider.update(cx, |slider, cx| {
            slider.set_value(volume_control::fraction(self.player_volume()), window, cx);
        });
        window.focus(&self.focus, cx);
        if matches!(self.state, State::Idle) {
            self.load(window, cx);
        }
    }

    pub fn accounts_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = LiveAccounts::current(cx);
        let previous = std::mem::replace(&mut self.accounts, next);
        let room = self.info.as_ref().map(|info| info.id);
        if previous.main != next.main {
            self.chat.reset(Some(window), cx);
            self.refresh_live_cues();
            if let Some(room) = room {
                self.start_chat(room, window, cx);
            }
        } else if previous.history != next.history {
            if let Some(room) = room {
                self.refresh_history(room, window, cx);
            }
        }
        if previous.playback != next.playback {
            self.messages = Messages::default();
            self.load(window, cx);
        }
        cx.notify();
    }

    pub fn set_layout(
        &mut self,
        width: f32,
        height: f32,
        palette: Palette,
        cx: &mut Context<Self>,
    ) {
        if self.width != width || self.height != height || self.palette != palette {
            self.width = width;
            self.height = height;
            self.palette = palette;
            cx.notify();
        }
    }

    pub fn stop(&mut self, mut window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.player_window.remove(cx);
        self.fullscreen = None;
        self.controls_locked = false;
        self.controls_visible = false;
        self.controls_hovered = false;
        self.controls_timer.take();
        self.fullscreen_focus = None;
        self.hint.clear();
        self.volume_input = volume_control::VolumeInput::default();
        self.screenshot.take();
        self.state = State::Idle;
        self.streams = None;
        self.panel = None;
        self.feedback = None;
        self.messages = Messages::default();
        self.chat.reset(window.as_deref_mut(), cx);
        #[cfg(target_os = "linux")]
        self.media_notification.take();
        if let Some(window) = window {
            self.frame
                .update(cx, |frame, cx| frame.replace(None, window, cx));
        }
    }

    pub fn pause_for_timer(&mut self, cx: &mut Context<Self>) {
        self.set_paused(true, cx);
    }

    fn title(&self) -> String {
        self.info.as_ref().map_or_else(
            || format!("直播间 {}", self.room),
            |info| info.title.clone(),
        )
    }

    fn url(&self) -> String {
        let id = self.info.as_ref().map_or(self.room, |info| info.id);
        format!("https://live.bilibili.com/{id}")
    }

    fn active(&self) -> Option<&Active> {
        match &self.state {
            State::Active(active) => Some(active),
            _ => None,
        }
    }

    fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = self.active() {
            self.set_paused(!active.paused, cx);
        }
    }

    fn media_command(&mut self, command: MediaCommand, _: &mut Window, cx: &mut Context<Self>) {
        match command {
            MediaCommand::Play => self.set_paused(false, cx),
            MediaCommand::Pause => self.set_paused(true, cx),
            MediaCommand::Toggle => self.toggle_pause(cx),
            MediaCommand::SeekBy(_) | MediaCommand::SeekTo(_) => {}
        }
    }

    fn set_paused(&mut self, value: bool, cx: &mut Context<Self>) {
        match &mut self.state {
            State::Loading { paused, .. } => *paused = value,
            State::Active(active) => {
                active.paused = value;
                active.player.send(Command::SetPaused(value));
            }
            _ => return,
        }
        if value {
            self.stop_trace();
        }
        cx.notify();
    }

    fn player_volume(&self) -> media_core::playback::Volume {
        self.volume_input.effective(self.prefs.volume)
    }

    fn step_player_volume(&mut self, delta: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fraction) = self.volume_input.stepped(self.prefs.volume, delta) else {
            return;
        };
        self.volume_slider
            .update(cx, |slider, cx| slider.set_value(fraction, window, cx));
        self.adjust_volume(fraction, true, cx);
    }

    fn toggle_player_mute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let previous = self.player_volume().level;
        self.volume_input.muted = !self.volume_input.muted;
        let volume = self.player_volume();
        self.volume_slider.update(cx, |slider, cx| {
            slider.set_value(volume_control::fraction(volume), window, cx);
        });
        self.apply_player_volume(previous, cx);
    }

    fn adjust_volume(&mut self, fraction: f32, commit: bool, cx: &mut Context<Self>) {
        let previous = self.player_volume().level;
        self.volume_input.muted = false;
        let level = (fraction.clamp(0., 1.) * f32::from(self.prefs.volume.limit)).round() as u16;
        self.prefs.volume.level = level;
        self.apply_player_volume(previous, cx);
        if commit {
            cx.emit(MediaChange::Volume(level));
        }
    }

    fn apply_player_volume(&mut self, previous: u16, cx: &mut Context<Self>) {
        let level = self.player_volume().level;
        if previous != level {
            if let Some(active) = self.active() {
                active.player.send(Command::SetVolume(level));
            }
            cx.notify();
        }
    }

    fn selected_host(&self) -> Option<&str> {
        match &self.cdn {
            CdnChoice::Default => self.prefs.live_cdn.as_deref(),
            CdnChoice::Automatic => None,
            CdnChoice::Host(host) => Some(host),
        }
    }

    fn has_notice(&self) -> bool {
        matches!(self.state, State::Offline | State::Failed(_))
    }

    fn dismiss_notice(&mut self, cx: &mut Context<Self>) {
        if self.has_notice() {
            self.state = State::Dismissed;
            cx.notify();
        }
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paused = match &self.state {
            State::Active(active) => active.paused,
            State::Loading { paused, .. } => *paused,
            _ => false,
        };
        self.request(paused, 0, window, cx);
    }

    fn request(&mut self, paused: bool, retry: u8, window: &mut Window, cx: &mut Context<Self>) {
        let api = crate::application(cx);
        let room = self.info.as_ref().map_or(self.room, |info| info.id);
        let prefs = self.prefs.clone();
        self.stop_trace();
        let quality = self.quality;
        let audio_only = self.audio_only;
        self.feedback = None;
        self.frame
            .update(cx, |frame, cx| frame.replace(None, window, cx));
        self.state = State::Loading {
            paused,
            retry,
            _task: cx.spawn_in(window, async move |view, cx| {
                if retry > 0 {
                    cx.background_executor()
                        .timer(Duration::from_secs(u64::from(retry)))
                        .await;
                }
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let account = api.playback_account()?;
                        let quality = quality.unwrap_or_else(|| prefs.stream_profile().live.code());
                        let room = api.streams().live_room(
                            room,
                            quality,
                            audio_only,
                            account.cookie.as_ref(),
                        )?;
                        Ok::<_, RequestError>((room, account))
                    })
                    .await;
                let _ = view.update_in(cx, |view, window, cx| {
                    let State::Loading { paused, retry, .. } = view.state else {
                        return;
                    };
                    let started = result.and_then(|(room, account)| {
                        view.start(room, account, paused, retry, window, cx)
                    });
                    if let Err(error) = started {
                        view.failed(error, paused, retry, window, cx);
                    }
                    cx.notify();
                });
            }),
        };
        cx.notify();
    }

    fn start(
        &mut self,
        room: LiveRoom,
        account: PlaybackAccount,
        paused: bool,
        retry: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), RequestError> {
        let id = room.info.id;
        self.info = Some(room.info);
        self.start_chat(id, window, cx);
        let Some(mut stream) = room.stream else {
            self.state = State::Offline;
            self.streams = None;
            self.messages = Messages::default();
            return Ok(());
        };
        self.streams = Some(AvailableStreams {
            quality: stream.quality,
            qualities: std::mem::take(&mut stream.qualities),
            hosts: stream.cdn_hosts(),
        });
        let mut output = self
            .prefs
            .output(true, media_core::playback::SuperResolution::Off);
        output.volume = self.player_volume();
        let options = media_core::playback::Options {
            start: media_core::playback::Start {
                position: None,
                paused,
            },
            mode: media_core::playback::Mode::Live {
                audio_only: self.audio_only,
            },
            video: VideoOptions::default(),
            output,
            #[cfg(target_os = "linux")]
            target: window.video_target(),
        };
        let mode = options.mode;
        let title = self.title();
        let backend = crate::playback_backend(cx);
        let (player, mut updates) = backend
            .start(
                media_core::source::Source::Online(stream.into_media(self.selected_host())),
                title.clone(),
                options,
                crate::application(cx).catalog().user_agent(),
            )
            .map_err(|error| RequestError::Unavailable(format!("无法启动播放器（{error}）。")))?;
        let media_track = media_session::Track::new(
            title,
            mode,
            player.as_ref(),
            window,
            cx,
            Self::media_command,
        );
        self.state = State::Active(Active {
            player,
            media_track,
            status: Status::default(),
            paused,
            _updates: cx.spawn_in(window, async move |view, cx| {
                while let Some(update) = updates.next().await {
                    let advanced = view.update_in(cx, |view, window, cx| {
                        view.update_playback(update, retry, window, cx)
                    });
                    if !matches!(advanced, Ok(true)) {
                        break;
                    }
                }
            }),
        });
        self.start_messages(id, account, window, cx);
        Ok(())
    }

    pub(crate) fn focus_player(&self, window: &Window, cx: &mut Context<Self>) {
        if let State::Active(active) = &self.state {
            active.media_track.focus(window, cx);
        }
    }

    fn update_playback(
        &mut self,
        update: Update,
        retry: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let State::Active(active) = &mut self.state else {
            return false;
        };
        if let Some(frame) = update.frame.map(crate::playback::render_frame) {
            self.frame
                .update(cx, |entity, cx| entity.replace(Some(frame), window, cx));
        }
        if let Some(status) = update.status {
            let error = match &status.phase {
                Phase::Failed(message) => Some(message.clone()),
                Phase::Ended => Some("直播连接已结束。".into()),
                _ => None,
            };
            if let Some(error) = error {
                let paused = active.paused;
                self.failed(RequestError::Retryable(error), paused, retry, window, cx);
                return false;
            }
            active.media_track.publish(&status, None, true);
            active.status = status;
            self.sync_trace(window, cx);
        }
        cx.notify();
        true
    }

    fn failed(
        &mut self,
        error: RequestError,
        paused: bool,
        retry: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_trace();
        if error.can_retry() && retry < RECONNECT_LIMIT {
            self.request(paused, retry + 1, window, cx);
        } else {
            self.frame
                .update(cx, |frame, cx| frame.replace(None, window, cx));
            self.state = State::Failed(error);
            cx.notify();
        }
    }
}

impl MainView {
    pub(crate) fn submit_live_room(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.live_input.read(cx).value();
        let text = text.trim();
        let room = text
            .parse()
            .ok()
            .or_else(|| match LinkTarget::parse(text)? {
                LinkTarget::Page(url) => room_from_url(&url),
                _ => None,
            });
        self.live_input_invalid = room.is_none();
        if let Some(room) = room {
            self.open_live(room, window, cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn live_room_entry(&self, palette: Palette, cx: &Context<Self>) -> gpui_kit::Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div().w(px(320.)).child(
                            Input::new(&self.live_input).accessibility_id("live-room-number"),
                        ),
                    )
                    .child(ui::button("open-live-room", "打开直播间", true).on_click(
                        cx.listener(|view, _, window, cx| view.submit_live_room(window, cx)),
                    )),
            )
            .children(self.live_input_invalid.then(|| {
                div()
                    .text_sm()
                    .text_color(rgb(palette.accent))
                    .child("请输入有效的直播间号或直播链接")
            }))
    }
}
